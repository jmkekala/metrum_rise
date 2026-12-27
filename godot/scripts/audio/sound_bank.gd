# SPDX-License-Identifier: GPL-3.0-or-later

## The game's sound events, read from folders (`SOUND-01`).
##
## A sound event is a folder that holds audio files; every audio file in it is a variant, picked
## at random when the event plays. The folder's path below a sounds root is the event's id, with
## dots for slashes: `ui/click/` is `ui.click`, `ambience/forest/near/` is `ambience.forest.near`.
## An optional `event.cfg` in the folder sets how it plays (see DEFAULTS); without one the event
## plays at full volume on the bus its top folder names (BUS_BY_TOP_FOLDER).
##
## Two roots are read: the shipped sounds under SHIPPED_ROOT, and the sound workshop, a folder
## outside the repository where sounds are made and tried (`Sound` sets its path). A workshop
## event replaces the shipped event with the same id as a whole, so a sound in progress is heard
## in the game without touching the shipped one. A `source.txt` beside the audio files marks the
## event as a placeholder made from someone else's recording: it is played, but must never be
## shipped (sound_bank_test.gd checks the shipped root has none).
##
## Only plain data and paths are kept here; `Sound` loads and plays the audio.
extends RefCounted

const SHIPPED_ROOT := "res://assets/sounds"
const AUDIO_EXTENSIONS := ["wav", "ogg"]
const SETTINGS_FILE := "event.cfg"
const SETTINGS_SECTION := "event"
const PLACEHOLDER_FILE := "source.txt"
const BUSES := ["UI", "Ambience", "World", "Music"]
const BUS_BY_TOP_FOLDER := {"ui": "UI", "ambience": "Ambience", "music": "Music"}
const DEFAULT_BUS := "World"
## How an event plays unless its event.cfg says otherwise. volume_db is the level of every
## variant; pitch_semitones the largest random detune either way; loop plays the event until it
## is stopped; max_voices the copies heard at once (a new one takes over the oldest);
## cooldown_ms the shortest time between two starts (a start inside it is dropped).
const DEFAULTS := {
	"volume_db": 0.0,
	"pitch_semitones": 0.0,
	"loop": false,
	"max_voices": 4,
	"cooldown_ms": 0,
}
const ID_PART := "^[a-z0-9_-]+$"

## Every event found, by id: {id, dir, origin ("shipped" or "workshop"), variants (sorted
## paths), settings (DEFAULTS plus bus, from event.cfg), placeholder (bool)}.
var events := {}
## What could not be read, as one line each, for the sound playground and the debug log.
var problems := PackedStringArray()

var _id_regex := RegEx.create_from_string(ID_PART)

## Reads `shipped_root` and then `workshop_dir` (a native path, or empty for none), which replaces
## the events of the same id.
func scan(workshop_dir: String, shipped_root := SHIPPED_ROOT) -> void:
	events.clear()
	problems.clear()
	_scan_root(shipped_root, "shipped")
	if not workshop_dir.is_empty():
		if DirAccess.dir_exists_absolute(workshop_dir):
			_scan_root(workshop_dir, "workshop")
		else:
			problems.append("The sound workshop folder %s does not exist." % workshop_dir)

func ids() -> PackedStringArray:
	var out := PackedStringArray(events.keys())
	out.sort()
	return out

## A summary of every file under `dir` (paths, sizes and change times) that changes whenever a
## file is added, removed or rewritten; `Sound` polls it to reload the workshop.
static func signature(dir: String) -> String:
	if dir.is_empty() or not DirAccess.dir_exists_absolute(dir):
		return ""
	var parts := PackedStringArray()
	_collect_signature(dir, parts)
	parts.sort()
	return "\n".join(parts)

static func _collect_signature(dir: String, parts: PackedStringArray) -> void:
	var access := DirAccess.open(dir)
	if access == null:
		return
	for name in access.get_files():
		var path := dir.path_join(name)
		var file := FileAccess.open(path, FileAccess.READ)
		var size := file.get_length() if file != null else -1
		parts.append("%s|%d|%d" % [path, size, FileAccess.get_modified_time(path)])
	for name in access.get_directories():
		if not name.begins_with("."):
			_collect_signature(dir.path_join(name), parts)

func _scan_root(root: String, origin: String) -> void:
	if root.is_empty() or not DirAccess.dir_exists_absolute(root):
		return
	_scan_dir(root, "", origin)

func _scan_dir(dir: String, relative: String, origin: String) -> void:
	var access := DirAccess.open(dir)
	if access == null:
		problems.append("Could not open the folder %s." % dir)
		return
	var variants := PackedStringArray()
	var has_settings := false
	var placeholder := false
	for name in access.get_files():
		# An exported game lists imported files under their .import and .remap names.
		var file_name := name.trim_suffix(".remap").trim_suffix(".import")
		# Run from the project, the .import of a sound taken out stays behind and would still play it.
		if name.ends_with(".import") and OS.has_feature("editor") and not FileAccess.file_exists(dir.path_join(file_name)):
			continue
		if file_name == SETTINGS_FILE:
			has_settings = true
		elif file_name == PLACEHOLDER_FILE:
			placeholder = true
		elif file_name.get_extension().to_lower() in AUDIO_EXTENSIONS:
			var path := dir.path_join(file_name)
			if not variants.has(path):
				variants.append(path)
		elif not file_name.begins_with(".") and not name.ends_with(".import") and file_name.get_extension() != "uid" and file_name.get_extension() != "txt" and file_name.get_extension() != "md":
			problems.append("%s: %s is not a WAV or Ogg file, so it is not played." % [_display(relative), file_name])
	if not variants.is_empty():
		_add_event(dir, relative, origin, variants, has_settings, placeholder)
	elif has_settings:
		problems.append("%s: event.cfg is there but no WAV or Ogg file." % _display(relative))
	for name in access.get_directories():
		# Hidden folders, and `_` folders (sources and renders in progress), hold no events.
		if name.begins_with(".") or name.begins_with("_"):
			continue
		if not _id_regex.search(name):
			problems.append("%s: the folder name '%s' may only use a-z, 0-9, _ and -." % [_display(relative), name])
			continue
		_scan_dir(dir.path_join(name), name if relative.is_empty() else relative.path_join(name), origin)

func _add_event(dir: String, relative: String, origin: String, variants: PackedStringArray, has_settings: bool, placeholder: bool) -> void:
	if relative.is_empty():
		problems.append("Sounds directly in %s belong to no event: put them in a folder such as ui/click." % dir)
		return
	variants.sort()
	var id := relative.replace("/", ".")
	var settings := DEFAULTS.duplicate()
	settings["bus"] = BUS_BY_TOP_FOLDER.get(relative.get_slice("/", 0), DEFAULT_BUS)
	if has_settings:
		_read_settings(dir.path_join(SETTINGS_FILE), id, settings)
	events[id] = {
		"id": id,
		"dir": dir,
		"origin": origin,
		"variants": variants,
		"settings": settings,
		"placeholder": placeholder,
	}

func _read_settings(path: String, id: String, settings: Dictionary) -> void:
	var cfg := ConfigFile.new()
	var err := cfg.load(path)
	if err != OK:
		problems.append("%s: event.cfg could not be read (%s)." % [id, error_string(err)])
		return
	for key in cfg.get_section_keys(SETTINGS_SECTION) if cfg.has_section(SETTINGS_SECTION) else PackedStringArray():
		if not settings.has(key):
			problems.append("%s: event.cfg has an unknown setting '%s'." % [id, key])
			continue
		var value: Variant = cfg.get_value(SETTINGS_SECTION, key)
		if key == "bus":
			if not String(value) in BUSES:
				problems.append("%s: the bus '%s' does not exist; use one of %s." % [id, value, ", ".join(BUSES)])
				continue
			settings[key] = String(value)
		elif typeof(value) not in [TYPE_INT, TYPE_FLOAT, TYPE_BOOL]:
			problems.append("%s: %s in event.cfg must be a number." % [id, key])
		elif typeof(DEFAULTS[key]) == TYPE_BOOL:
			settings[key] = bool(value)
		elif typeof(DEFAULTS[key]) == TYPE_INT:
			settings[key] = int(value)
		else:
			settings[key] = float(value)
	settings["max_voices"] = maxi(1, settings["max_voices"])
	settings["cooldown_ms"] = maxi(0, settings["cooldown_ms"])
	settings["pitch_semitones"] = clampf(settings["pitch_semitones"], 0.0, 24.0)

## Writes `settings` to the event's event.cfg, keeping only values that differ from the default.
## Only workshop events are written: a shipped sound changes through the workshop.
func save_settings(id: String, settings: Dictionary) -> String:
	if not events.has(id):
		return "There is no sound event '%s'." % id
	var event: Dictionary = events[id]
	if event.origin != "workshop":
		return "%s is a shipped sound; copy it to the workshop to change it." % id
	var cfg := ConfigFile.new()
	var default_bus: String = BUS_BY_TOP_FOLDER.get(id.get_slice(".", 0), DEFAULT_BUS)
	for key in DEFAULTS.keys() + ["bus"]:
		var fallback: Variant = default_bus if key == "bus" else DEFAULTS[key]
		var value: Variant = settings.get(key, fallback)
		if value != fallback:
			cfg.set_value(SETTINGS_SECTION, key, value)
	var path: String = String(event.dir).path_join(SETTINGS_FILE)
	if not cfg.has_section(SETTINGS_SECTION):
		if FileAccess.file_exists(path):
			DirAccess.remove_absolute(path)
		event.settings = settings.duplicate()
		return ""
	var err := cfg.save(path)
	if err != OK:
		return "%s: event.cfg could not be written (%s)." % [id, error_string(err)]
	event.settings = settings.duplicate()
	return ""

func _display(relative: String) -> String:
	return relative.replace("/", ".") if not relative.is_empty() else "(sounds root)"
