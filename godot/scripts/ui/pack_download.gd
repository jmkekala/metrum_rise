# SPDX-License-Identifier: GPL-3.0-or-later

## Downloads and installs the packs of the game's own list (`TOOLS-85`); pack_window.gd shows it.
## Rust holds the list with its SHA-256 sums and says what to offer; this script moves the bytes
## into one temporary file, lets the import's own steps check and install them, and enables a new
## pack. One pack at a time; nothing contacts the server before `fetch`.
extends "res://scripts/ui/pack_installer.gd"

const GameSettings = preload("res://scripts/core/game_settings.gd")
const ModPackConfig = preload("res://scripts/core/mod_pack_config.gd")

## Where a download lies until it is installed or given up.
const PARTIAL := "user://pack-download.part"
## What `fetch` returns after a cancel.
const CANCELLED := "Cancelled."
const MAX_REDIRECTS := 5
## A transfer that brings nothing for this long has failed.
const STALL_MS := 30000
const CHUNK_BYTES := 1 << 20

## One transfer, and what `cancel` needs to undo it.
class Job extends RefCounted:
	var url := ""
	var path := ""
	var bytes := 0
	## Bytes on the disk so far.
	var received := 0
	## The bytes are here; the pack is being checked and unpacked.
	var unpacking := false
	var cancelled := false
	# The staged pack not yet installed. A worker thread writes it while `cancel` may run.
	var _staging := ""
	var _lock := Mutex.new()

	## Notes the staged pack; false when the job was cancelled meanwhile.
	func keep(staging: String) -> bool:
		_lock.lock()
		if not cancelled:
			_staging = staging
		var kept := not cancelled
		_lock.unlock()
		return kept

	## Takes the staged pack over, which the caller installs or discards.
	func take() -> String:
		_lock.lock()
		var staging := _staging
		_staging = ""
		_lock.unlock()
		return staging

	## Ends the job; returns a staged pack to discard.
	func cancel() -> String:
		_lock.lock()
		cancelled = true
		_lock.unlock()
		return take()

## Brings `job.url` into the file `job.path`, keeping `job.received` up to date and ending soon
## after `job.cancelled`. Returns why it failed, or "". Replaceable for tests, which need no network.
var transfer: Callable = _http_transfer
## What the Rust rule offers for the mods folder and the declined versions. Replaceable for tests.
var list_offers: Callable = func(mods: String, declined: Dictionary) -> Dictionary:
	return AssetAuthoringFiles.pack_offers(mods, declined)
## The transfer under way, for its progress; null between two.
var job: Job

## Removes the file a crash during a download left. Once, at the start of a player's game.
static func sweep() -> void:
	if FileAccess.file_exists(PARTIAL):
		DirAccess.remove_absolute(PARTIAL)

## The packs to offer, dictionaries as `AssetAuthoringFiles.pack_offers` gives them. With
## `declined_too` also those the player said no to.
func offers(declined_too: bool) -> Array:
	var found: Dictionary = list_offers.call(MODS, {} if declined_too else GameSettings.get_declined_packs())
	if found.has("error"):
		push_warning("The list of packs to download cannot be read: %s" % found.error)
		return []
	return found.offers

## Remembers that the player does not want `packs` at their listed versions.
func decline(packs: Array) -> void:
	if packs.is_empty():
		return
	var declined := GameSettings.get_declined_packs()
	for offer: Dictionary in packs:
		declined[offer.id] = offer.version
	GameSettings.save_declined_packs(declined)

## Whether the installed copy `offer` would replace has changes of the player's, or none can be
## told: it keeps no checksums, as a copy made in the editor.
func changed_by_player(offer: Dictionary) -> bool:
	if str(offer.installed).is_empty():
		return false
	var mods := ProjectSettings.globalize_path(MODS)
	var pack_id := str(offer.id)
	var report := await BackgroundTask.run(host.get_tree(), func(): return AssetAuthoringFiles.verify_installed_pack(mods, pack_id))
	return report.has("error") or not (report.changed.is_empty() and report.missing.is_empty()
		and report.extra.is_empty() and str(report.invalid).is_empty())

## Downloads, checks, installs and, when it is new, enables one offered pack. Returns why it did
## not, `CANCELLED` after a cancel, or "". However it ends, no temporary file or folder stays.
func fetch(offer: Dictionary) -> String:
	var own := Job.new()
	own.url = offer.url
	own.path = ProjectSettings.globalize_path(PARTIAL)
	own.bytes = int(offer.bytes)
	job = own
	var error: String = await transfer.call(own)
	if error.is_empty() and not own.cancelled:
		error = await _install_archive(offer, own)
	if own.cancelled:
		error = CANCELLED
	_remove_partial()
	job = null
	return error

## Ends the running `fetch`, which returns `CANCELLED`, and removes what it left.
func cancel() -> void:
	if job == null:
		return
	discard(job.cancel())
	_remove_partial()

func _install_archive(offer: Dictionary, own: Job) -> String:
	var file := FileAccess.open(own.path, FileAccess.READ)
	if file == null:
		return "The download could not be read back from the disk."
	var size := file.get_length()
	file.close()
	if size != own.bytes:
		return "The download is %d bytes, not the %d the game expects. It was not installed." % [size, own.bytes]
	own.unpacking = true
	var work := stage_work(own.path, offer.sha256)
	var mods := ProjectSettings.globalize_path(MODS)
	var staged := await BackgroundTask.run(host.get_tree(), func() -> Dictionary:
		var result: Dictionary = work.call()
		# Cancelled meanwhile, also by a quit that runs no more frames: nobody else removes it.
		if not own.keep(result.get("staging", "")) and not str(result.get("staging", "")).is_empty():
			AssetAuthoringFiles.discard_import(mods, result.staging)
		return result)
	if own.cancelled:
		return CANCELLED
	if staged.has("error"):
		return str(staged.error)
	var staging := own.take()
	if str(staged.installed) != "identical":
		var error := install(staged)
		if not error.is_empty():
			if not str(staged.staging).is_empty():
				discard(staging)
			return error
	var replaced := str(staged.installed) == "different"
	if not replaced and ModPackConfig.enable_pack(offer.id) != OK:
		return "The pack is installed, but the list of enabled packs could not be saved. Enable it in Options > Mods."
	installed.emit(offer.id, replaced)
	_play_new_songs(offer.id)
	return ""

# The music player reads its packs when it starts (`SOUND-03`), so it starts over with the new one.
func _play_new_songs(pack_id: String) -> void:
	var music := host.get_node_or_null("/root/Music")
	if music != null and FileAccess.file_exists(MODS.path_join(pack_id).path_join("music.toml")) \
			and pack_id in ModPackConfig.load_enabled_pack_ids():
		music.start()

# A file that is still open on Windows stays until the next start's `sweep`.
func _remove_partial() -> void:
	sweep()

# Godot's own request, a hop at a time: it would follow a redirect away from HTTPS.
func _http_transfer(own: Job) -> String:
	var url := own.url
	for hop in MAX_REDIRECTS + 1:
		if not url.begins_with("https://"):
			return "The download's address is not HTTPS: %s" % url
		var answer := await _request(url, own)
		if own.cancelled:
			return CANCELLED
		if not answer.error.is_empty() or answer.location.is_empty():
			return answer.error
		url = redirect_target(url, answer.location)
		if url.is_empty():
			return "The server sent the download on to an address without HTTPS: %s" % answer.location
	return "The server sent the download on too many times."

## Where a redirect from `url` to `location` leads; empty when that is not HTTPS.
static func redirect_target(url: String, location: String) -> String:
	if location.begins_with("//"):
		location = "https:" + location
	elif location.begins_with("/"):
		location = url.substr(0, url.find("/", "https://".length())) + location
	return location if location.begins_with("https://") else ""

# One request into the job's file: `error`, and `location` when the server redirects.
func _request(url: String, own: Job) -> Dictionary:
	var request := HTTPRequest.new()
	# On its own thread: on the menu's frames it would read one chunk a frame.
	request.use_threads = true
	request.download_chunk_size = CHUNK_BYTES
	request.accept_gzip = false
	request.max_redirects = 0
	request.body_size_limit = own.bytes
	request.download_file = own.path
	host.add_child(request)
	var answer := []
	request.request_completed.connect(func(result: int, code: int, headers: PackedStringArray, _body: PackedByteArray):
		answer.assign([result, code, headers]))
	var error := request.request(url)
	var tree := host.get_tree()
	var last_news := Time.get_ticks_msec()
	var stalled := false
	while error == OK and answer.is_empty() and not own.cancelled and not stalled:
		await tree.process_frame
		if not is_instance_valid(request):
			return {"error": CANCELLED, "location": ""}
		if request.get_downloaded_bytes() > own.received:
			own.received = request.get_downloaded_bytes()
			last_news = Time.get_ticks_msec()
		stalled = Time.get_ticks_msec() - last_news > STALL_MS
	# Closes the file, so that it can be read or removed.
	request.cancel_request()
	request.queue_free()
	if error != OK:
		return {"error": "The download could not be started (%s)." % error_string(error), "location": ""}
	if answer.is_empty():
		return {"error": "The server stopped answering." if stalled else CANCELLED, "location": ""}
	return _outcome(answer[0], answer[1], answer[2])

static func _outcome(result: int, code: int, headers: PackedStringArray) -> Dictionary:
	var outcome := {"error": "", "location": ""}
	match result:
		HTTPRequest.RESULT_SUCCESS:
			if code != 200:
				outcome.error = "The server answered with error %d." % code
		HTTPRequest.RESULT_REDIRECT_LIMIT_REACHED:
			for header in headers:
				if header.to_lower().begins_with("location:"):
					outcome.location = header.substr("location:".length()).strip_edges()
			if outcome.location.is_empty():
				outcome.error = "The server answered with error %d." % code
		HTTPRequest.RESULT_CANT_CONNECT, HTTPRequest.RESULT_CANT_RESOLVE:
			outcome.error = "The server cannot be reached. Check the internet connection."
		HTTPRequest.RESULT_TLS_HANDSHAKE_ERROR:
			outcome.error = "No secure connection to the server could be made."
		HTTPRequest.RESULT_CONNECTION_ERROR, HTTPRequest.RESULT_NO_RESPONSE, HTTPRequest.RESULT_CHUNKED_BODY_SIZE_MISMATCH:
			outcome.error = "The connection was lost."
		HTTPRequest.RESULT_BODY_SIZE_LIMIT_EXCEEDED:
			outcome.error = "The file on the server is larger than the game expects."
		HTTPRequest.RESULT_DOWNLOAD_FILE_CANT_OPEN, HTTPRequest.RESULT_DOWNLOAD_FILE_WRITE_ERROR:
			outcome.error = "The download could not be written to the disk. Is it full?"
		_:
			outcome.error = "The download failed (error %d)." % result
	return outcome
