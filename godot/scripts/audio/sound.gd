# SPDX-License-Identifier: GPL-3.0-or-later

## Plays the game's sound events (`SOUND-01`), an autoload named `Sound`.
##
## Code fires an event by its id (`Sound.play("ui.click")`) and never names a file: the files are
## SoundBank's folders, so a sound is changed by changing the folder. The sound workshop, a
## folder outside the repository, overrides the shipped sounds and is watched while the game
## runs: a file bounced into it from a DAW is heard the next time its event plays, and a running
## loop restarts with it. Its path is, in order, METRUM_SOUND_WORKSHOP, the `sound` setting
## `workshop_dir` (the console's `sound workshop <path>` saves it), or WORKSHOP_DEFAULT.
##
## Nothing fails quietly: an event that is missing or whose file cannot be read is written to the
## debug log once (the `events` channel), and the bank's problems are listed by `sound problems`.
## Every bus in SoundBank.BUSES is made at start if default_bus_layout.tres lacks it.
##
## The active camera listens. Its ground pivot is used only for picking and zoom. A
## positional event (`play_at`) is heard from its world point; how far it carries grows with the
## camera's distance, and zoomed out every positional event is quieter. Every Button's press
## plays `ui.click`, unless the button has the meta `no_click_sound` or the press also changed
## the tool or simulation speed. A keyboard move between controls plays `ui.move`.
## The ambience layers are mixed by `Ambience`.
extends Node

## Emitted after the workshop was read again, with the ids whose files or settings changed.
signal bank_reloaded(changed: PackedStringArray)
## Emitted whenever an event starts, for the sound playground's live list.
signal event_played(id: String, variant: String)

const SoundBank := preload("res://scripts/audio/sound_bank.gd")
const Ambience := preload("res://scripts/audio/ambience.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")

const WORKSHOP_ENVIRONMENT := "METRUM_SOUND_WORKSHOP"
const WORKSHOP_DEFAULT := "user://sound_workshop"
## A changed workshop is read only once it has held still for a whole poll, so a file still
## being written by the DAW is not read half done.
const WATCH_INTERVAL_S := 0.5
const WORKSHOP_README := "README.txt"
## A world action fades out over this multiple of the reference distance.
const POSITIONAL_REACH := 4.0
## Positional events lose this much per doubling of the camera distance past ZOOM_QUIET_FROM_M.
const ZOOM_QUIET_DB_PER_DOUBLING := 3.0
const ZOOM_QUIET_FROM_M := 200.0
const NO_CLICK_META := &"no_click_sound"
## A button's own hover event, instead of `ui.hover`.
const HOVER_META := &"hover_sound"

var bank := SoundBank.new()

var _workshop_dir := ""
var _streams := {}                 # path -> AudioStream
var _voices := {}                  # id -> Array[AudioStreamPlayer], oldest first
var _last_start_ms := {}           # id -> Time.get_ticks_msec() of the last start
var _last_variant := {}            # id -> index of the variant last played
var _reported := {}                # message -> true, so a problem is logged once
var _stamps := {}                 # id -> _stamp() of the event when it was last read
var _signature := ""
var _pending_signature := ""
var _watch_elapsed := 0.0
var _repeat_id := ""
var _repeat_interval_s := 0.0
var _repeat_elapsed := 0.0
var _rng := RandomNumberGenerator.new()
var _voices_3d := {}               # id -> Array[AudioStreamPlayer3D], oldest first
var _focus := Vector3.ZERO
var _camera_distance := ZOOM_QUIET_FROM_M
var _ui_action_frame := -1
var ambience: Node
var _last_input_was_key := false
var _input_manager: Node

func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	_rng.randomize()
	_ensure_buses()
	_workshop_dir = _resolve_workshop_dir()
	_prepare_workshop()
	_reload(true)
	GameSettings.apply_sound_volumes()
	ambience = Ambience.new()
	ambience.name = "Ambience"
	add_child(ambience)
	ambience.setup(self)
	get_tree().node_added.connect(_on_node_added)
	get_viewport().gui_focus_changed.connect(_on_focus_changed)

## Lets go of every stream, so none is left held by a player when the game quits.
func _exit_tree() -> void:
	stop()
	for list: Array in _voices.values() + _voices_3d.values():
		for player: Node in list:
			player.set("stream", null)
	_streams.clear()

func workshop_dir() -> String:
	return _workshop_dir

## Points the workshop at `path` (a native folder), saves it for the next start and reads it.
## Returns an empty string, or why the folder was not taken.
func set_workshop_dir(path: String) -> String:
	var native := _native_dir(path)
	if native.is_empty():
		return "No folder given."
	if not DirAccess.dir_exists_absolute(native):
		var err := DirAccess.make_dir_recursive_absolute(native)
		if err != OK:
			return "The folder %s could not be made (%s)." % [native, error_string(err)]
	var err := GameSettings.set_value(GameSettings.SECTION_SOUND, GameSettings.KEY_SOUND_WORKSHOP, native)
	if err != OK:
		return "The folder was not saved in the settings (%s)." % error_string(err)
	_workshop_dir = native
	_prepare_workshop()
	_reload(true)
	return ""

## Starts the event `id`, `gain_db` louder and on `bus` instead of its own when one is given.
## Returns false, and logs why once, if it cannot be played.
func play(id: String, gain_db := 0.0, bus := "") -> bool:
	var event: Dictionary = bank.events.get(id, {})
	if event.is_empty():
		_report("sound: there is no sound event '%s' (add a folder %s in the workshop)" % [id, id.replace(".", "/")])
		return false
	var settings: Dictionary = event.settings
	var now := Time.get_ticks_msec()
	if settings.cooldown_ms > 0 and now - int(_last_start_ms.get(id, -1_000_000)) < settings.cooldown_ms:
		return true
	var index := _pick_variant(id, event.variants.size(), settings.loop)
	var path: String = event.variants[index]
	var stream := _stream(path, settings.loop)
	if stream == null:
		return false
	var player := _free_voice(id, settings)
	player.stream = stream
	player.bus = bus if not bus.is_empty() else String(settings.bus)
	player.volume_db = settings.volume_db + gain_db
	var detune: float = settings.pitch_semitones
	player.pitch_scale = pow(2.0, _rng.randf_range(-detune, detune) / 12.0) if detune > 0.0 else 1.0
	player.play()
	_last_start_ms[id] = now
	_last_variant[id] = index
	event_played.emit(id, path.get_file())
	return true

## Starts the event `id` heard from the world point `position`: panned by where it is from the
## camera and quieter the farther it is and the more the camera is zoomed out. `gain_db` is added
## to its level (a caller's own fade). Tools track the orbit zoom. A physical source such
## as a step can instead give a fixed reference distance in metres.
func play_at(id: String, position: Vector3, gain_db := 0.0, reference_m := 0.0) -> bool:
	var event: Dictionary = bank.events.get(id, {})
	if event.is_empty():
		_report("sound: there is no sound event '%s' (add a folder %s in the workshop)" % [id, id.replace(".", "/")])
		return false
	var settings: Dictionary = event.settings
	var now := Time.get_ticks_msec()
	if settings.cooldown_ms > 0 and now - int(_last_start_ms.get(id, -1_000_000)) < settings.cooldown_ms:
		return true
	var index := _pick_variant(id, event.variants.size(), false)
	var path: String = event.variants[index]
	var stream := _stream(path, false)
	if stream == null:
		return false
	var player := _free_voice_3d(id, settings)
	player.stream = stream
	player.bus = settings.bus
	player.global_position = position
	var distance := reference_m if reference_m > 0.0 else _camera_distance
	player.unit_size = maxf(distance, 10.0)
	player.max_distance = maxf(distance * POSITIONAL_REACH, 200.0)
	var doublings := log(maxf(distance, ZOOM_QUIET_FROM_M) / ZOOM_QUIET_FROM_M) / log(2.0)
	player.volume_db = settings.volume_db - doublings * ZOOM_QUIET_DB_PER_DOUBLING + gain_db
	# Inverse distance boosts sources inside unit_size up to an absolute ceiling.
	# Keep the event level (including any fade) as the ceiling for this play.
	player.max_db = player.volume_db
	var detune: float = settings.pitch_semitones
	player.pitch_scale = pow(2.0, _rng.randf_range(-detune, detune) / 12.0) if detune > 0.0 else 1.0
	player.play()
	_last_start_ms[id] = now
	_last_variant[id] = index
	event_played.emit(id, path.get_file())
	return true

## `play_at` on the ground under the mouse pointer, or at the focus when the pointer is off the
## ground plane (tools whose action has no point of its own).
func play_at_pointer(id: String) -> bool:
	return play_at(id, pointer_ground())

## Where the mouse pointer meets the horizontal plane through the camera's focus.
func pointer_ground() -> Vector3:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return _focus
	var mouse := get_viewport().get_mouse_position()
	var hit: Variant = Plane(Vector3.UP, _focus.y).intersects_ray(
		camera.project_ray_origin(mouse), camera.project_ray_normal(mouse))
	return hit if hit != null else _focus

## Sample agents from the same eye that Godot uses for 3D panning.
func listener_position() -> Vector3:
	var camera := get_viewport().get_camera_3d()
	return camera.global_position if camera != null else Vector3.ZERO

## Vertical clearance above the focus plane, for skipping distant pedestrians.
func camera_height() -> float:
	return maxf(listener_position().y - _focus.y, 0.0)

## Whether the city's clock is stopped (paused): traffic and walkers fall silent.
func simulation_paused() -> bool:
	if not is_instance_valid(_input_manager) or not _input_manager.has_method("simulation_speed"):
		return false
	return _input_manager.simulation_speed() <= 0.0

## The camera's distance from its focus, as last seen.
func camera_distance() -> float:
	return _camera_distance

## Plays `ui.tool_select` for a tool change; a button press in the same frame plays no click.
func tool_selected() -> void:
	_ui_action_frame = Engine.get_process_frames()
	play("ui.tool_select")

## Something drawn, no button, is pressed: sounds as a button does.
func pressed() -> void:
	_on_button_pressed.call_deferred()

## A looping stream of the ambience event `id` (its first variant), for `Ambience`.
func loop_stream(id: String) -> AudioStream:
	var event: Dictionary = bank.events.get(id, {})
	if event.is_empty() or event.variants.is_empty():
		return null
	return _stream(event.variants[0], true)

## The recording `file` of the event `id`, to play once elsewhere: `event_played` names it.
func variant_stream(id: String, file: String) -> AudioStream:
	for path: String in bank.events.get(id, {}).get("variants", []):
		if path.get_file() == file:
			return _stream(path, false)
	return null

## Stops every voice of `id`, or of every event when `id` is empty.
func stop(id := "") -> void:
	for pool: Dictionary in [_voices, _voices_3d]:
		for key in pool.keys():
			if id.is_empty() or key == id:
				for player: Node in pool[key]:
					player.call("stop")
	if id.is_empty() or id == _repeat_id:
		_repeat_id = ""

func is_playing(id: String) -> bool:
	for player: Node in _voices.get(id, []) + _voices_3d.get(id, []):
		if player.get("playing"):
			return true
	return false

## Plays `id` again every `interval_s` seconds until `stop`: for hearing a sound in the game
## while it is being changed in the DAW.
func repeat(id: String, interval_s: float) -> bool:
	if not play(id):
		return false
	_repeat_id = id
	_repeat_interval_s = maxf(interval_s, 0.05)
	_repeat_elapsed = 0.0
	return true

func repeating_id() -> String:
	return _repeat_id

## Reads the workshop again now.
func reload() -> void:
	_reload(true)

func _process(delta: float) -> void:
	_update_view()
	if not _repeat_id.is_empty():
		_repeat_elapsed += delta
		if _repeat_elapsed >= _repeat_interval_s:
			_repeat_elapsed = 0.0
			play(_repeat_id)
	_watch_elapsed += delta
	if _watch_elapsed < WATCH_INTERVAL_S:
		return
	_watch_elapsed = 0.0
	var current := SoundBank.signature(_workshop_dir)
	if current == _signature:
		_pending_signature = ""
	elif current == _pending_signature:
		_reload(false)
	else:
		_pending_signature = current

func _reload(force: bool) -> void:
	var before := _stamps
	_stamps = {}
	_signature = SoundBank.signature(_workshop_dir)
	_pending_signature = ""
	bank.scan(_workshop_dir)
	# A problem still there after the change is logged again, so the log shows it is not fixed.
	_reported.clear()
	for problem in bank.problems:
		_report("sound: " + problem)
	var changed := PackedStringArray()
	for id in bank.ids():
		_stamps[id] = _stamp(bank.events[id])
		if force or before.get(id, "") != _stamps[id]:
			changed.append(id)
	for id in before.keys():
		if not bank.events.has(id):
			changed.append(id)
			stop(id)
	# A rewritten file keeps its path, so every cached stream of the workshop is dropped.
	for path in _streams.keys():
		if not String(path).begins_with("res://"):
			_streams.erase(path)
	for id in changed:
		if bank.events.has(id) and bank.events[id].settings.loop and is_playing(id):
			stop(id)
			play(id)
	if not force:
		MetrumDebug.log("events", "sound: workshop read again, %d event(s) changed" % changed.size())
	bank_reloaded.emit(changed)

## The event's settings and the size and change time of each of its files.
func _stamp(event: Dictionary) -> String:
	var parts := PackedStringArray([var_to_str(event.settings), event.origin])
	for path: String in event.variants:
		if path.begins_with("res://"):
			parts.append(path)
		else:
			var file := FileAccess.open(path, FileAccess.READ)
			parts.append("%s|%d|%d" % [path, file.get_length() if file != null else -1, FileAccess.get_modified_time(path)])
	return "\n".join(parts)

func _pick_variant(id: String, count: int, loop: bool) -> int:
	if count <= 1:
		return 0
	if loop:
		return int(_last_variant.get(id, 0)) % count
	var last := int(_last_variant.get(id, -1))
	var index := _rng.randi_range(0, count - 2)
	return index + 1 if index >= last and last >= 0 else index

func _stream(path: String, loop: bool) -> AudioStream:
	var key := "%s|%s" % [path, loop]
	if _streams.has(key):
		return _streams[key]
	var stream: AudioStream
	if path.begins_with("res://"):
		stream = load(path) as AudioStream
		if stream != null:
			stream = stream.duplicate()
	elif path.get_extension().to_lower() == "wav":
		stream = AudioStreamWAV.load_from_file(path)
	else:
		stream = AudioStreamOggVorbis.load_from_file(path)
	if stream == null:
		_report("sound: %s could not be read as audio (16- or 24-bit WAV, or Ogg Vorbis, are read)" % path)
		return null
	if stream is AudioStreamWAV:
		var wav := stream as AudioStreamWAV
		wav.loop_mode = AudioStreamWAV.LOOP_FORWARD if loop else AudioStreamWAV.LOOP_DISABLED
		wav.loop_begin = 0
		wav.loop_end = int(round(wav.get_length() * wav.mix_rate)) if loop else 0
	elif stream is AudioStreamOggVorbis:
		(stream as AudioStreamOggVorbis).loop = loop
	_streams[key] = stream
	return stream

func _free_voice(id: String, settings: Dictionary) -> AudioStreamPlayer:
	var list: Array = _voices.get(id, [])
	_voices[id] = list
	for player: AudioStreamPlayer in list:
		if not player.playing:
			list.erase(player)
			list.append(player)
			return player
	if list.size() >= int(settings.max_voices):
		var oldest: AudioStreamPlayer = list.pop_front()
		oldest.stop()
		list.append(oldest)
		return oldest
	var player := AudioStreamPlayer.new()
	player.name = "Voice_%s_%d" % [id.replace(".", "_"), list.size()]
	add_child(player)
	list.append(player)
	return player

func _free_voice_3d(id: String, settings: Dictionary) -> AudioStreamPlayer3D:
	var list: Array = _voices_3d.get(id, [])
	_voices_3d[id] = list
	for player: AudioStreamPlayer3D in list:
		if not player.playing:
			list.erase(player)
			list.append(player)
			return player
	if list.size() >= int(settings.max_voices):
		var oldest: AudioStreamPlayer3D = list.pop_front()
		oldest.stop()
		list.append(oldest)
		return oldest
	var player := AudioStreamPlayer3D.new()
	player.name = "Voice3D_%s_%d" % [id.replace(".", "_"), list.size()]
	player.attenuation_model = AudioStreamPlayer3D.ATTENUATION_INVERSE_DISTANCE
	player.doppler_tracking = AudioStreamPlayer3D.DOPPLER_TRACKING_DISABLED
	add_child(player)
	list.append(player)
	return player

# Let Godot track the active camera directly, including late agent-follow movements.
# A listener at the pivot would put a centred agent at zero distance.
func _update_view() -> void:
	var camera := get_viewport().get_camera_3d()
	if camera != null and camera.has_method("get_view_state"):
		var view: PackedFloat32Array = camera.get_view_state()
		if view.size() >= 6:
			_focus = Vector3(view[0], view[1], view[2])
			_camera_distance = maxf(view[5], 1.0)
			return
	_focus = Vector3.ZERO
	_camera_distance = ZOOM_QUIET_FROM_M

func _input(event: InputEvent) -> void:
	if event is InputEventKey or event is InputEventJoypadButton or event is InputEventJoypadMotion:
		_last_input_was_key = true
	elif event is InputEventMouseButton:
		_last_input_was_key = false

## Moving the keyboard focus between controls plays `ui.move`; a click that moves it does not.
func _on_focus_changed(_control: Control) -> void:
	if _last_input_was_key:
		play("ui.move")

func _on_node_added(node: Node) -> void:
	if node is BaseButton:
		# A button moved to another parent enters the tree again, still connected.
		var hover := _on_button_hovered.bind(node)
		if not node.mouse_entered.is_connected(hover):
			node.mouse_entered.connect(hover)
		if not node.has_meta(NO_CLICK_META) and not node.pressed.is_connected(_on_button_pressed):
			node.pressed.connect(_on_button_pressed, CONNECT_DEFERRED)
	elif node.name == &"InputManager" and node.has_signal("tool_changed"):
		node.tool_changed.connect(_on_tool_changed)
		if node.has_signal("simulation_speed_changed"):
			node.simulation_speed_changed.connect(_on_speed_changed)
		_input_manager = node

func _on_tool_changed(tool: int) -> void:
	# Tool 0 is none: putting a tool away is quiet.
	if tool != 0:
		tool_selected()

func _on_speed_changed(previous: float, current: float) -> void:
	var id := "ui.speed_up" if current > previous else "ui.speed_down"
	if current == 0.0:
		id = "ui.pause"
	elif previous == 0.0:
		id = "ui.resume"
	if bank.events.has(id) and play(id):
		_ui_action_frame = Engine.get_process_frames()

func _on_button_hovered(button: BaseButton) -> void:
	if not button.disabled:
		play(button.get_meta(HOVER_META, "ui.hover"))

## Deferred so a tool or speed change from this press can play its own sound first. It takes no
## button: a press may free the one it came from before this runs.
func _on_button_pressed() -> void:
	if Engine.get_process_frames() == _ui_action_frame:
		return
	play("ui.click")

func _ensure_buses() -> void:
	for bus_name: String in SoundBank.BUSES:
		if AudioServer.get_bus_index(bus_name) == -1:
			var index := AudioServer.bus_count
			AudioServer.add_bus(index)
			AudioServer.set_bus_name(index, bus_name)
			AudioServer.set_bus_send(index, "Master")

func _resolve_workshop_dir() -> String:
	var from_env := OS.get_environment(WORKSHOP_ENVIRONMENT).strip_edges()
	if not from_env.is_empty():
		return _native_dir(from_env)
	var saved := String(GameSettings.get_value(GameSettings.SECTION_SOUND, GameSettings.KEY_SOUND_WORKSHOP, ""))
	if not saved.strip_edges().is_empty():
		return saved
	return ProjectSettings.globalize_path(WORKSHOP_DEFAULT)

## A native folder path from `path`, which may start with ~ or be a user:// path.
static func _native_dir(path: String) -> String:
	var trimmed := path.strip_edges()
	if trimmed == "~" or trimmed.begins_with("~/"):
		trimmed = OS.get_environment("HOME") + trimmed.substr(1)
	return ProjectSettings.globalize_path(trimmed).simplify_path() if not trimmed.is_empty() else ""

## Makes the workshop folder, with a short README on how it works, if it is not there yet.
func _prepare_workshop() -> void:
	if not DirAccess.dir_exists_absolute(_workshop_dir):
		var err := DirAccess.make_dir_recursive_absolute(_workshop_dir)
		if err != OK:
			_report("sound: the workshop folder %s could not be made (%s)" % [_workshop_dir, error_string(err)])
			return
	var readme := _workshop_dir.path_join(WORKSHOP_README)
	if FileAccess.file_exists(readme):
		return
	var file := FileAccess.open(readme, FileAccess.WRITE)
	if file == null:
		return
	file.store_string("\n".join([
		"Metrum Rise sound workshop",
		"",
		"Each folder holding WAV or Ogg files is one sound event; every file in it is a variant.",
		"The folder path is the event id: ui/click/ is ui.click. Sounds here replace the game's own.",
		"Files are read again while the game runs: bounce over a file and the next play uses it.",
		"",
		"Optional event.cfg in an event folder:",
		"  [event]",
		"  volume_db=-6.0        level of every variant",
		"  pitch_semitones=1.0   random detune either way",
		"  bus=\"UI\"              UI, Ambience, World or Music",
		"  loop=true             play until stopped",
		"  max_voices=4          copies heard at once",
		"  cooldown_ms=40        shortest time between two starts",
		"",
		"A source.txt in an event folder marks it as a placeholder (someone else's recording).",
		"Placeholders play here but are never moved into the game.",
		"",
	]))

func _report(message: String) -> void:
	if _reported.has(message):
		return
	_reported[message] = true
	MetrumDebug.log("events", message)
