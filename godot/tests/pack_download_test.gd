# SPDX-License-Identifier: GPL-3.0-or-later

## The game's own pack downloads (`TOOLS-85`) through the window and the Rust bridge, with a fake
## list and a fake transfer in place of the network: a new pack is installed, enabled and in use
## without a restart; a wrong hash or size, a failed transfer, a cancel and a closed window leave
## no pack and no stray file; a changed pack asks first; `Not now` is remembered. Writes packs,
## archives and a stand-in Trash, so it refuses to run outside an isolated test profile.
extends SceneTree

const GameSettings = preload("res://scripts/core/game_settings.gd")
const ModPackConfig = preload("res://scripts/core/mod_pack_config.gd")
const PackDownload = preload("res://scripts/ui/pack_download.gd")
const PackManager = preload("res://scripts/ui/pack_manager.gd")
const PackWindow = preload("res://scripts/ui/pack_window.gd")

const MODS := "user://mods"
const PROPS := "download-props"
const SONGS := "download-songs"
const ASSET := "user://mods/download-props/assets/prop.bench/"
const NOTE := ASSET + "tex.png"

var _failures := 0
# Archive version -> what export_pack returned, per pack id.
var _archives := {}
# The list the fake rule reads, and how the fake transfer behaves.
var _list := ""
var _mode := "good"
var _transfers := PackedStringArray()
var _trashed := []

func _initialize() -> void:
	call_deferred("_run")

func _expect(value: bool, message: String) -> void:
	if not value:
		_failures += 1
		push_error(message)

func _run() -> void:
	# run.sh points user:// at a throwaway metrum-godot-tests profile; never touch a real one.
	if not OS.get_user_data_dir().to_lower().contains("godot-tests"):
		push_error("pack_download_test must run in the isolated profile from ./run.sh --test")
		quit(1)
		return
	for folder in [MODS, "user://trash-test"]:
		DirAccess.make_dir_recursive_absolute(folder)
	_export_fixtures()
	ModPackConfig.save_enabled_pack_ids([])
	_test_redirects()
	await _test_failures_leave_nothing()
	await _test_install_and_enable()
	await _test_changed_pack_asks()
	await _test_not_now()
	await _test_main_menu()
	await _test_mods_page()

	root.get_node("Music")._exit_tree()
	for path in [MODS.path_join(PROPS), MODS.path_join(SONGS), "user://trash-test", "user://exports"]:
		_remove_tree(path)
	# The audio server releases a stopped playback on a later mix.
	await create_timer(0.3).timeout
	if _failures == 0:
		print("PASS pack_download_test")
	quit(0 if _failures == 0 else 1)

func _test_redirects() -> void:
	var from := "https://a.test/packs/x.zip"
	for case in [["https://b.test/y.zip", "https://b.test/y.zip"], ["/y.zip", "https://a.test/y.zip"], ["//b.test/y.zip", "https://b.test/y.zip"],
			["http://a.test/packs/x.zip", ""], ["ftp://a.test/x", ""], ["file:///etc/passwd", ""]]:
		_expect(PackDownload.redirect_target(from, case[0]) == case[1], "redirect to %s: %s" % [case[0], PackDownload.redirect_target(from, case[0])])

# Every way a download can end without a pack, then the same window tries again and succeeds.
func _test_failures_leave_nothing() -> void:
	_list = _line(PROPS, "1.0.0")
	for failure in [["short", "bytes, not the"], ["altered", "SHA-256 is"], ["lost", "The connection was lost."]]:
		_mode = failure[0]
		var window = _open()
		_button(window, "Primary").pressed.emit()
		await _until(func(): return _button(window, "Primary").text == "TRY AGAIN")
		_expect(_text(window).contains(failure[1]), "%s says why: %s" % [_mode, _text(window)])
		_expect_nothing(_mode)
		window.queue_free()
		await process_frame

	# Cancel in the transfer, and while the pack is unpacked.
	for stage in ["hang", "good"]:
		_mode = stage
		var window = _open()
		_button(window, "Primary").pressed.emit()
		await _until(func(): return FileAccess.file_exists(PackDownload.PARTIAL) if stage == "hang" else window.download.job != null and window.download.job.unpacking)
		_expect(_button(window, "Secondary").text == "CANCEL", "a running download can be cancelled")
		_button(window, "Secondary").pressed.emit()
		await _until(func(): return _button(window, "Secondary").text == "NOT NOW" and _button(window, "Secondary").visible)
		_expect_nothing("cancel, " + stage)
		window.queue_free()
		await process_frame

	# The window goes away meanwhile, as at a quit.
	for stage in ["hang", "good"]:
		_mode = stage
		var window = _open()
		_button(window, "Primary").pressed.emit()
		await _until(func(): return FileAccess.file_exists(PackDownload.PARTIAL) if stage == "hang" else window.download.job != null and window.download.job.unpacking)
		window.free()
		_expect(not FileAccess.file_exists(PackDownload.PARTIAL), "a closed window removes its file at once, " + stage)
		await create_timer(0.5).timeout
		_expect_nothing("closed window, " + stage)

	# A crash leaves the file; the next start of the game removes it.
	_write(PackDownload.PARTIAL, "cut short")
	PackDownload.sweep()
	_expect_nothing("a crash's leftover")

func _test_install_and_enable() -> void:
	var before := _registered()
	_list = _line(PROPS, "1.0.0") + _line(SONGS, "1.0.0")
	_transfers.clear()
	_mode = "lost"
	var window = _open()
	var total := String.humanize_size(_bytes(PROPS, "1.0.0") + _bytes(SONGS, "1.0.0"))
	_expect(_button(window, "Primary").text == "DOWNLOAD " + total, "the button shows the total: " + _button(window, "Primary").text)
	_tick(window, PROPS).button_pressed = false
	_expect(_button(window, "Primary").text == "DOWNLOAD " + String.humanize_size(_bytes(SONGS, "1.0.0")), "an unticked pack leaves the total")
	_tick(window, PROPS).button_pressed = true
	_expect(_transfers.is_empty(), "nothing is transferred before Download is pressed")
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _button(window, "Primary").text == "TRY AGAIN")
	_mode = "good"
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _text(window).begins_with("Installed:"))
	_expect(_transfers == PackedStringArray([PROPS, PROPS, SONGS]), "one pack after another: %s" % [_transfers])
	_expect(FileAccess.file_exists(NOTE) and FileAccess.file_exists(MODS.path_join(SONGS).path_join("music/Hum.mp3")), "both packs are installed")
	var enabled := ModPackConfig.load_enabled_pack_ids()
	_expect(PROPS in enabled and SONGS in enabled, "new packs are enabled: %s" % [enabled])
	_expect(_leftovers().is_empty(), "no stray file: %s" % [_leftovers()])
	_button(window, "Primary").pressed.emit()
	await process_frame
	_expect(_work().offers(true).is_empty(), "installed packs are not offered again")
	# In use without a restart: the songs at once, the assets by the next city's simulation.
	var music := root.get_node("Music")
	await _until(func(): return music.available())
	_expect(music.available() and music.song().title == "Hum", "the new song plays without a restart: %s" % [music.song()])
	var after := _registered()
	_expect(before.is_empty() and after == PackedStringArray([PROPS + ":prop.bench"]), "a new simulation reads the new pack: %s, %s" % [before, after])

func _test_changed_pack_asks() -> void:
	_list = _line(PROPS, "1.1.0")
	_transfers.clear()
	# Changed and disabled: kept as it is when the player says so, which answers this version.
	_write(NOTE, "mine")
	ModPackConfig.save_enabled_pack_ids([SONGS])
	var window = _open()
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _button(window, "Primary").text == "REPLACE")
	_expect(_text(window).contains("You have changed"), "a changed pack asks first: " + _text(window))
	_button(window, "Secondary").pressed.emit()
	await _gone(window)
	_expect(_transfers.is_empty() and FileAccess.get_file_as_string(NOTE) == "mine", "a kept pack is not downloaded")
	_expect(_work().offers(false).is_empty() and _work().offers(true).size() == 1, "keeping it is remembered")
	GameSettings.save_declined_packs({})

	# A Trash that fails changes nothing.
	window = _open()
	window.download.trash_operation = func(_path: String) -> int: return FAILED
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _button(window, "Primary").text == "REPLACE")
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _button(window, "Primary").text == "TRY AGAIN")
	_expect(FileAccess.get_file_as_string(NOTE) == "mine" and _leftovers().is_empty(), "without a Trash the copy stays: %s" % [_leftovers()])
	# Replaced: the copy is in the Trash, and the pack stays disabled.
	window.download.trash_operation = _trash
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _text(window).begins_with("Installed:"))
	_expect(_trashed.size() == 1 and FileAccess.get_file_as_string("user://trash-test/1/assets/prop.bench/tex.png") == "mine", "the changed copy is in the Trash")
	_expect(AssetAuthoringFiles.pack_settings(MODS, PROPS).version == "1.1.0", "the newer version is installed")
	_expect(not PROPS in ModPackConfig.load_enabled_pack_ids(), "a replaced pack keeps its state")
	window.queue_free()
	await process_frame

	# Untouched, it is replaced without a question.
	_list = _line(PROPS, "1.2.0")
	window = _open()
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _text(window).begins_with("Installed:") or _button(window, "Primary").text == "REPLACE")
	_expect(_text(window).begins_with("Installed:"), "an untouched pack asks nothing: " + _text(window))
	window.queue_free()
	await process_frame

func _test_not_now() -> void:
	_remove_tree(MODS.path_join(PROPS))
	_list = _line(PROPS, "1.0.0")
	var window = _open()
	_press(KEY_ESCAPE)
	await _gone(window)
	_expect(_work().offers(false).size() == 1, "Esc puts the question off only")
	window = _open()
	_button(window, "Secondary").pressed.emit()
	await process_frame
	_expect(not is_instance_valid(window), "Not now closes the window")
	_expect(_work().offers(false).is_empty(), "Not now is remembered")
	_expect(_work().offers(true).size() == 1, "a declined pack stays in Options")
	_list = _line(PROPS, "1.1.0")
	_expect(_work().offers(false).size() == 1, "a newer version is offered again")
	GameSettings.save_declined_packs({})

# The real menu with the game's real list: only the window; nothing is downloaded.
func _test_main_menu() -> void:
	# Loaded at run time: the menu names the LaunchState autoload, which a test script cannot see
	# while it compiles.
	var script: GDScript = load("res://scripts/core/main_menu.gd")
	var launch := root.get_node("LaunchState")
	_expect(not launch.offer_packs, "a test's launch offers nothing")
	var menu: Control = script.new()
	root.add_child(menu)
	_expect(menu.get_node_or_null("PackWindow") == null, "the menu of a test opens no window")
	menu.free()
	launch.offer_packs = true
	menu = script.new()
	root.add_child(menu)
	var window = menu.get_node_or_null("PackWindow")
	_expect(window != null and window._ticks.size() == 2, "a player's menu offers the game's packs")
	_expect(_text(window).contains("Options > Mods"), "the menu's window says where to find it later: " + _text(window))
	_press(KEY_ESCAPE)
	await _gone(window)
	_expect(GameSettings.get_declined_packs().is_empty(), "Esc in the menu declines nothing")
	menu.free()
	menu = script.new()
	root.add_child(menu)
	_expect(menu.get_node_or_null("PackWindow") == null, "the next menu of the same start does not ask again")
	menu.free()
	# The next start asks again after Esc.
	launch.offer_packs = true
	menu = script.new()
	root.add_child(menu)
	_expect(menu.get_node_or_null("PackWindow") != null, "the next start asks again after Esc")
	menu.free()
	launch.offer_packs = false

func _test_mods_page() -> void:
	_list = _line(PROPS, "1.2.0")
	_mode = "good"
	var manager = PackManager.new()
	root.add_child(manager)
	_fake(manager.download)
	manager.refresh()
	var button: Button = manager.find_child("DownloadPacks", true, false)
	_expect(button.visible, "the Mods page offers the downloads")
	# An unapplied change stays through a download.
	manager._checks[SONGS].button_pressed = false
	button.pressed.emit()
	var window = manager.get_node("PackWindow")
	_expect(not _text(window).contains("Options > Mods"), "opened from Options, it does not point there")
	_button(window, "Primary").pressed.emit()
	await _until(func(): return _text(window).begins_with("Installed:"))
	_expect(manager._checks[PROPS].button_pressed and not manager._checks[SONGS].button_pressed, "the new pack is listed enabled, the unapplied change kept")
	_expect(manager.has_pending_changes(), "only the player's own change is pending")
	manager._checks[SONGS].button_pressed = true
	_expect(not manager.has_pending_changes(), "the download left no change to apply")
	_expect(not button.visible, "nothing is left to download")
	# In a running city an enabled pack is not replaced.
	_button(window, "Primary").pressed.emit()
	await process_frame
	_list = _line(PROPS, "1.3.0")
	manager.in_game = true
	button.pressed.emit()
	window = manager.get_node("PackWindow")
	_expect(_tick(window, PROPS).disabled and _button(window, "Primary").disabled, "a pack of the running city cannot be replaced")
	manager.free()
	await process_frame

# What a city's simulation registers from the enabled packs.
func _registered() -> PackedStringArray:
	var simulation := SimulationNode.new()
	simulation.load_asset_packs(ProjectSettings.globalize_path(MODS), PackedStringArray(ModPackConfig.load_enabled_pack_ids()))
	var ids: PackedStringArray = simulation.get_registered_asset_ids()
	simulation.free()
	return ids

func _work() -> PackDownload:
	var work := PackDownload.new(root)
	_fake(work)
	return work

func _fake(work: PackDownload) -> void:
	work.transfer = _transfer
	work.trash_operation = _trash
	work.list_offers = func(mods: String, declined: Dictionary) -> Dictionary:
		return AssetAuthoringFiles.pack_offers_for_test(_list, mods, declined)

func _open():
	return PackWindow.open(root, _work(), true)

# The server: `url` is the archive's path behind a stand-in host.
func _transfer(job: PackDownload.Job) -> String:
	var archive := job.url.trim_prefix("https://packs.test")
	_transfers.append(archive.get_file().rsplit("-", true, 1)[0])
	var bytes := FileAccess.get_file_as_bytes(archive)
	match _mode:
		"short":
			bytes = bytes.slice(0, -1)
		"altered":
			bytes[bytes.size() / 2] ^= 1
		"lost", "hang":
			bytes = bytes.slice(0, bytes.size() / 2)
	FileAccess.open(job.path, FileAccess.WRITE).store_buffer(bytes)
	job.received = bytes.size()
	while _mode == "hang" and not job.cancelled:
		await process_frame
	return "The connection was lost." if _mode == "lost" else ""

func _trash(path: String) -> int:
	_trashed.append(path)
	return DirAccess.rename_absolute(path, ProjectSettings.globalize_path("user://trash-test/%d" % _trashed.size()))

# The two packs as share archives: the props at 1.0.0 to 1.3.0, then gone from the mods folder.
func _export_fixtures() -> void:
	var exports := ProjectSettings.globalize_path("user://exports")
	DirAccess.make_dir_recursive_absolute(exports)
	for id in [PROPS, SONGS]:
		_remove_tree(MODS.path_join(id))
		_expect(AssetAuthoringFiles.create_pack(MODS, id, id, "Tester").is_empty(), "fixture pack created")
	_write(ASSET + "asset.toml", "asset_id = \"prop.bench\"\ndisplay_name = \"Bench\"\n[prop]\ncategory = \"test\"\nbounding_size_m = [1.0, 1.0, 1.0]\nsnap_mode = \"free\"\nterrain_behavior = \"flat_ground\"\n[[lods]]\nfile = \"model.gltf\"\ndistance_min_m = 0.0\n")
	_write(ASSET + "model.gltf", "{\"asset\":{\"version\":\"2.0\"},\"images\":[{\"uri\":\"tex.png\"}]}")
	_write(NOTE, "png")
	_write(MODS.path_join(SONGS).path_join("music.toml"), "format = 1\n[[song]]\ntitle = \"Hum\"\nartist = \"Nobody\"\nlicense = \"CC0 1.0\"\ncredit = \"Hum by Nobody\"\nfile = \"Hum.mp3\"\n")
	# 20 s of silence: MPEG-1 layer 3 frames of 417 bytes, 1152 samples each.
	var frame := PackedByteArray([0xFF, 0xFB, 0x90, 0x64])
	frame.resize(417)
	var song := PackedByteArray()
	for index in 766:
		song.append_array(frame)
	DirAccess.make_dir_recursive_absolute(MODS.path_join(SONGS).path_join("music"))
	FileAccess.open(MODS.path_join(SONGS).path_join("music/Hum.mp3"), FileAccess.WRITE).store_buffer(song)
	for id in [PROPS, SONGS]:
		_archives[id] = {}
		for version in ["1.0.0", "1.1.0", "1.2.0", "1.3.0"]:
			var settings := AssetAuthoringFiles.pack_settings(MODS, id)
			settings.version = version
			_expect(AssetAuthoringFiles.update_pack(MODS, id, settings).is_empty(), "fixture version %s" % version)
			_archives[id][version] = AssetAuthoringFiles.export_pack(ProjectSettings.globalize_path(MODS), id, exports, "")
			_expect(not _archives[id][version].has("error"), "fixture archive exported: %s" % [_archives[id][version]])
		_remove_tree(MODS.path_join(id))

func _line(id: String, version: String) -> String:
	var archive: Dictionary = _archives[id][version]
	return "%s %s https://packs.test%s %s %d The %s\n" % [id, version, archive.path, archive.sha256, _bytes(id, version), id]

func _bytes(id: String, version: String) -> int:
	return FileAccess.get_file_as_bytes(_archives[id][version].path).size()

func _expect_nothing(after: String) -> void:
	_expect(not DirAccess.dir_exists_absolute(MODS.path_join(PROPS)), "no pack after: " + after)
	_expect(_leftovers().is_empty(), "no stray file after %s: %s" % [after, _leftovers()])
	_expect(ModPackConfig.load_enabled_pack_ids().is_empty(), "nothing enabled after: " + after)

# Hidden staging folders, which the static DirAccess listings skip, and the temporary file.
func _leftovers() -> Array:
	var dir := DirAccess.open(MODS)
	dir.include_hidden = true
	var found := Array(dir.get_directories()).filter(func(name): return name.begins_with("."))
	if FileAccess.file_exists(PackDownload.PARTIAL):
		found.append(PackDownload.PARTIAL)
	return found

func _button(window: Node, node_name: String) -> Button:
	return window.find_child(node_name, true, false)

func _tick(window: Node, pack_id: String) -> CheckBox:
	return window._ticks[pack_id]

func _text(window: Node) -> String:
	return window._text.text

func _press(key: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = key
	event.pressed = true
	Input.parse_input_event(event)

func _until(condition: Callable) -> void:
	var limit := Time.get_ticks_msec() + 30000
	while Time.get_ticks_msec() < limit:
		if condition.call(): return
		await process_frame
	_expect(false, "timed out waiting for the download window")

func _gone(window: Node) -> void:
	var id := window.get_instance_id()
	await _until(func(): return not is_instance_id_valid(id))

func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	FileAccess.open(path, FileAccess.WRITE).store_string(text)

func _remove_tree(path: String) -> void:
	if not DirAccess.dir_exists_absolute(path): return
	for directory in DirAccess.get_directories_at(path): _remove_tree(path.path_join(directory))
	for file in DirAccess.get_files_at(path): DirAccess.remove_absolute(path.path_join(file))
	DirAccess.remove_absolute(path)
