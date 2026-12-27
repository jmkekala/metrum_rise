# SPDX-License-Identifier: GPL-3.0-or-later

## Sound events from folders (`SOUND-01`): a folder of WAV files is one event with each file a
## variant, its id is its path with dots, its bus comes from its top folder unless event.cfg says
## otherwise, a workshop event replaces the shipped one of the same id, and anything that cannot
## be used is named in the bank's problems. The `Sound` autoload plays workshop files read
## straight from disk, refuses a missing event, and hears a rewritten file after the workshop
## has held still for a poll. The shipped sounds carry no placeholder and are all credited.
extends SceneTree

const SoundBank := preload("res://scripts/audio/sound_bank.gd")
const SoundScript := preload("res://scripts/audio/sound.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const SoundOptions := preload("res://scripts/ui/sound_options.gd")
const VehicleSounds := preload("res://scripts/audio/vehicle_sounds.gd")
const WalkerSounds := preload("res://scripts/audio/walker_sounds.gd")

## Stands in for the InputManager's simulation speed (0 while paused).
class GroundNamed:
	var kind := ""
	func get_step_ground(_at: Vector3) -> String: return kind

class FakeInput extends Node:
	var speed := 1.0
	func simulation_speed() -> float:
		return speed

const ROOT := "user://sound_bank_test"

var _failures := 0

func _initialize() -> void:
	var root := ProjectSettings.globalize_path(ROOT)
	_remove_tree(root)
	var shipped := root.path_join("shipped")
	var workshop := root.path_join("workshop")
	_write_wav(shipped.path_join("ui/click/shipped.wav"), 100)
	_write_wav(shipped.path_join("world/bulldoze/crunch.wav"), 100)
	_write_wav(workshop.path_join("ui/click/b.wav"), 200)
	_write_wav(workshop.path_join("ui/click/a.wav"), 200)
	_write_wav(workshop.path_join("ambience/forest/near/wind.wav"), 400)
	_write_text(workshop.path_join("ambience/forest/near/event.cfg"),
		"[event]\nvolume_db=-6.0\nloop=true\npitch_semitones=1\nbus=\"World\"\nmax_voices=0\nfluff=1\n")
	_write_text(workshop.path_join("ambience/forest/near/source.txt"), "placeholder")
	_write_text(workshop.path_join("ui/click/notes.mp3"), "not audio")
	_write_wav(workshop.path_join("Bad Name/x.wav"), 10)
	_write_wav(workshop.path_join("loose.wav"), 10)

	_test_scan(workshop, shipped)
	_test_save_settings(workshop, shipped)
	_test_shipped_sounds_are_credited()
	_run_autoload_test(root, workshop)

## The autoload's players can only play once it is in the tree, a frame after start.
func _run_autoload_test(test_root: String, workshop: String) -> void:
	await process_frame
	_test_autoload(workshop)
	_test_volumes()
	_test_sound_options()
	await _test_speed_sounds(workshop)
	_test_building_mix(workshop)
	_test_landscape_mix(workshop)
	_test_vehicle_voices()
	_test_engine_routing(workshop)
	_test_street_listener(workshop)
	_test_paused_traffic_is_silent()
	_test_footsteps()
	_test_nearest_agent_rows()
	# The audio server releases a stopped playback on a later mix.
	await create_timer(0.3).timeout
	_remove_tree(test_root)
	quit(1 if _failures > 0 else 0)

func _test_scan(workshop: String, shipped: String) -> void:
	var bank := SoundBank.new()
	bank.scan(workshop, shipped)
	_expect(bank.ids() == PackedStringArray(["ambience.forest.near", "ui.click", "world.bulldoze"]),
		"ids are folder paths with dots: %s" % [bank.ids()])
	var click: Dictionary = bank.events.get("ui.click", {})
	_expect(click.get("origin") == "workshop", "a workshop event replaces the shipped one")
	_expect(click.get("variants", []).size() == 2 and String(click.variants[0]).ends_with("a.wav"),
		"every audio file is a variant, sorted: %s" % [click.get("variants")])
	_expect(click.get("settings", {}).get("bus") == "UI", "ui/ plays on the UI bus")
	_expect(bank.events["world.bulldoze"].settings.bus == "World", "other top folders play on World")
	_expect(bank.events["world.bulldoze"].origin == "shipped", "a shipped event without a workshop copy stays")
	var forest: Dictionary = bank.events["ambience.forest.near"]
	_expect(forest.settings.volume_db == -6.0 and forest.settings.loop and forest.settings.pitch_semitones == 1.0,
		"event.cfg sets volume, loop and detune: %s" % [forest.settings])
	_expect(forest.settings.bus == "World", "event.cfg may move an event to another bus")
	_expect(forest.settings.max_voices == 1, "max_voices is at least 1")
	_expect(forest.placeholder and not click.placeholder, "source.txt marks a placeholder")
	var text := "\n".join(bank.problems)
	for needle in ["notes.mp3", "Bad Name", "fluff", "belong to no event"]:
		_expect(needle in text, "the problems name '%s': %s" % [needle, text])
	var missing := SoundBank.new()
	missing.scan(workshop.path_join("nowhere"), shipped)
	_expect("does not exist" in "\n".join(missing.problems), "a missing workshop folder is a problem")
	# The project keeps the .import of a sound that was taken out.
	_write_text(workshop.path_join("ui/gone/old_1.wav.import"), "[remap]\n")
	var after := SoundBank.new()
	after.scan(workshop, shipped)
	_expect(not after.events.has("ui.gone") or after.events["ui.gone"].files.is_empty(), "a sound taken out does not play from its .import")
	DirAccess.remove_absolute(workshop.path_join("ui/gone/old_1.wav.import"))
	DirAccess.remove_absolute(workshop.path_join("ui/gone"))

func _test_save_settings(workshop: String, shipped: String) -> void:
	var bank := SoundBank.new()
	bank.scan(workshop, shipped)
	var settings: Dictionary = bank.events["ui.click"].settings.duplicate()
	settings.volume_db = -3.0
	_expect(bank.save_settings("ui.click", settings).is_empty(), "a workshop event's settings save")
	var again := SoundBank.new()
	again.scan(workshop, shipped)
	_expect(again.events["ui.click"].settings.volume_db == -3.0, "saved settings are read back")
	var cfg := FileAccess.get_file_as_string(workshop.path_join("ui/click/event.cfg"))
	_expect("volume_db" in cfg and not "bus" in cfg, "only values off the default are written: %s" % cfg)
	_expect(not bank.save_settings("world.bulldoze", settings).is_empty(), "a shipped event's settings do not save")
	settings.volume_db = 0.0
	bank.save_settings("ui.click", settings)
	_expect(not FileAccess.file_exists(workshop.path_join("ui/click/event.cfg")), "all-default settings remove event.cfg")

## Every shipped sound is someone's own work: no placeholder marker, and each event is named in
## the sounds folder's credits.txt.
func _test_shipped_sounds_are_credited() -> void:
	var bank := SoundBank.new()
	bank.scan("", SoundBank.SHIPPED_ROOT)
	var credits := FileAccess.get_file_as_string(SoundBank.SHIPPED_ROOT.path_join("credits.txt"))
	for id in bank.ids():
		_expect(not bank.events[id].placeholder, "shipped event %s is not a placeholder" % id)
		_expect(id in credits, "shipped event %s is credited in credits.txt" % id)

func _test_autoload(workshop: String) -> void:
	var sound: Node = root.get_node_or_null("Sound")
	_expect(sound != null, "the Sound autoload runs")
	if sound == null:
		return
	for bus in SoundBank.BUSES:
		_expect(AudioServer.get_bus_index(bus) != -1, "bus %s exists" % bus)
	_expect(sound.set_workshop_dir(workshop).is_empty(), "the workshop folder is taken")
	_expect(sound.play("ui.click"), "a workshop WAV plays")
	_expect(sound.is_playing("ui.click"), "the event is heard")
	_expect(not sound.play("ui.nothing"), "a missing event does not play")
	_expect(sound.play("ambience.forest.near") and sound.is_playing("ambience.forest.near"), "a loop plays")
	var changed := []
	sound.bank_reloaded.connect(func(ids: PackedStringArray) -> void: changed.append_array(ids))
	_write_wav(workshop.path_join("ambience/forest/near/wind.wav"), 800)
	sound._process(SoundScript.WATCH_INTERVAL_S)
	_expect(changed.is_empty(), "a change is not read while it may still be written")
	sound._process(SoundScript.WATCH_INTERVAL_S)
	_expect(changed.has("ambience.forest.near") and not changed.has("ui.click"),
		"a rewritten file is read once the workshop holds still: %s" % [changed])
	_expect(sound.is_playing("ambience.forest.near"), "the loop keeps playing with the new file")
	sound.stop()
	_expect(not sound.is_playing("ambience.forest.near"), "stop silences every event")
	_test_hover(sound)

## The pointer over a button plays its hover sound, its own when it names one; a disabled button is
## silent, and one moved to another parent is still connected once.
func _test_hover(sound: Node) -> void:
	var button := Button.new()
	root.add_child(button)
	root.remove_child(button)
	root.add_child(button)
	_expect(button.mouse_entered.get_connections().size() == 1 and button.pressed.get_connections().size() == 1,
		"a moved button is connected once")
	button.disabled = true
	button.mouse_entered.emit()
	_expect(not sound.is_playing("ui.hover"), "a disabled button is silent under the pointer")
	button.disabled = false
	button.mouse_entered.emit()
	_expect(sound.is_playing("ui.hover"), "a button is heard under the pointer")
	button.set_meta(SoundScript.HOVER_META, "ui.hover_rock")
	button.mouse_entered.emit()
	_expect(sound.is_playing("ui.hover_rock"), "a button's own hover sound plays")
	button.free()
	sound.stop()

## A bus volume in percent is a square curve on the bus, 0 mutes it, and it is saved.
func _test_volumes() -> void:
	var ui := AudioServer.get_bus_index("UI")
	GameSettings.apply_sound_volume("UI", 50)
	_expect(is_equal_approx(AudioServer.get_bus_volume_db(ui), linear_to_db(0.25)) and not AudioServer.is_bus_mute(ui),
		"50 %% is a quarter of the power: %.2f dB" % AudioServer.get_bus_volume_db(ui))
	GameSettings.apply_sound_volume("UI", 0)
	_expect(AudioServer.is_bus_mute(ui), "0 % mutes the bus")
	_expect(GameSettings.save_sound_volume("UI", 40) == OK and GameSettings.get_sound_volume("UI") == 40,
		"a volume is saved")
	GameSettings.save_sound_volume("UI", GameSettings.DEFAULT_SOUND_VOLUME)
	GameSettings.apply_sound_volumes()
	_expect(is_zero_approx(AudioServer.get_bus_volume_db(ui)) and not AudioServer.is_bus_mute(ui), "100 % is full level")

## A slider is heard at once; Cancel (refresh) puts the saved volume back, Apply saves it.
func _test_sound_options() -> void:
	var panel := SoundOptions.new()
	root.add_child(panel)
	var ambience := AudioServer.get_bus_index("Ambience")
	panel._sliders["Ambience"].value = 20
	_expect(panel.has_pending_changes(), "a moved slider is a pending change")
	_expect(is_equal_approx(AudioServer.get_bus_volume_db(ambience), linear_to_db(0.04)), "the slider is heard at once")
	panel.refresh()
	_expect(not panel.has_pending_changes() and is_zero_approx(AudioServer.get_bus_volume_db(ambience)),
		"refresh puts the saved volume back")
	panel._sliders["Ambience"].value = 60
	_expect(panel.apply_changes() == OK and GameSettings.get_sound_volume("Ambience") == 60, "Apply saves the volume")
	panel.reset_defaults()
	panel.apply_changes()
	_expect(GameSettings.get_sound_volume("Ambience") == GameSettings.DEFAULT_SOUND_VOLUME, "reset brings back full volume")
	panel.free()

## Use the real clock controller without creating its terrain, tools or full HUD.
func _test_speed_sounds(workshop: String) -> void:
	var sound: Node = root.get_node("Sound")
	for cue in ["speed_up", "speed_down", "pause", "resume"]:
		_write_wav(workshop.path_join("ui/%s/test.wav" % cue), 1000)
	sound.reload()
	var sim := SimulationNode.new()
	root.add_child(sim)
	var input := Node.new()
	input.name = "InputManager"
	root.add_child(input)
	input.set_script(load("res://scripts/core/input_manager.gd"))
	input.set_process(false)
	input.simulation_node = sim
	sound._on_node_added(input)
	var heard := []
	var record := func(id: String, _file: String): heard.append(id)
	sound.event_played.connect(record)
	var faster := Button.new()
	faster.pressed.connect(input.step_simulation_speed.bind(1))
	root.add_child(faster)
	input._toggle_pause()
	faster.pressed.emit()
	await process_frame
	_expect(heard == ["ui.resume", "ui.speed_up"], "resume then faster, without a second click: %s" % [heard])
	heard.clear()
	var key := InputEventKey.new()
	key.pressed = true
	key.keycode = KEY_COMMA
	input._unhandled_input(key)
	key.keycode = KEY_SPACE
	input._unhandled_input(key)
	_expect(heard == ["ui.speed_down", "ui.pause"], "comma and space use the same clock sounds")
	heard.clear()
	input.step_simulation_speed(-1)
	input.set_simulation_speed(33.0)
	input.set_simulation_speed(1.0, false)
	input.set_simulation_speed(0.0, false)
	_expect(heard.is_empty(), "unchanged, rejected and load-time speeds stay quiet")
	sound.event_played.disconnect(record)
	sound.stop()
	faster.free()
	input.free()
	sim.free()

## The native query has already measured and mixed the nearby walls.
func _test_building_mix(workshop: String) -> void:
	var sound: Node = root.get_node("Sound")
	_write_wav(workshop.path_join("ambience/homes/near/air.wav"), 22050)
	_write_text(workshop.path_join("ambience/homes/near/event.cfg"), "[event]\nloop=true\nvolume_db=-28.0\n")
	sound.reload()
	var mix: Node = sound.ambience
	mix._rebuild_layers(PackedStringArray())
	var id := "ambience.homes.near"
	var player: AudioStreamPlayer = mix._players[id]
	mix._sample[3] = 0.5
	mix._distance = 500.0
	mix._mix(2.0)
	_expect(absf(player.volume_db - (-28.0 + linear_to_db(0.5))) < 0.01,
		"a wall near the camera has the same gain with a distant orbit point")
	mix._sample[3] = 0.0
	mix._mix(0.1)
	_expect(mix._gains[id] > 0.0 and mix._gains[id] < 0.5, "a passing building fades smoothly")
	mix._mix(2.0)
	_expect(player.stream_paused, "an out-of-range building goes silent")
	mix._sample[3] = 1.0
	mix._mix(0.1)
	_expect(not player.stream_paused, "approaching again resumes the loop")
	mix._stop_layers()

## The shore is heard where water meets land, open water away from it, birds on a dry day.
func _test_landscape_mix(workshop: String) -> void:
	var sound: Node = root.get_node("Sound")
	for layer in ["shore/near", "water/near", "forest/birds"]:
		_write_wav(workshop.path_join("ambience/%s/air.wav" % layer), 22050)
		_write_text(workshop.path_join("ambience/%s/event.cfg" % layer), "[event]\nloop=true\n")
	sound.reload()
	var mix: Node = sound.ambience
	mix._rebuild_layers(PackedStringArray())
	mix._distance = 50.0
	var heard := func(forest: float, water: float, birds: float) -> Array:
		mix._sample[0] = forest
		mix._sample[1] = water
		mix._birds = birds
		mix._mix(20.0)
		return ["shore.near", "water.near", "forest.birds"].map(
			func(id: String) -> float: return snappedf(mix._gains["ambience." + id], 0.01))
	_expect(heard.call(0.0, 0.0, 1.0) == [0.0, 0.0, 0.0], "dry open land is silent")
	_expect(heard.call(0.0, 0.5, 1.0) == [0.0, 0.0, 0.0], "water far from the focus makes no shore")
	mix._hear_shore(Vector4(1.0, 0.0, 0.5, 0.5), 65.0, Vector2.RIGHT)
	_expect(heard.call(0.0, 0.2, 1.0)[0] > 0.9 and absf(mix._panner.pan) < 0.1, "at the water's edge the shore is all around")
	mix._hear_shore(Vector4(1.0, 0.0, 30.0, 0.4), 65.0, Vector2.RIGHT)
	var off: float = heard.call(0.0, 0.2, 1.0)[0]
	_expect(off > 0.1 and off < 0.4 and mix._panner.pan > 0.6, "30 m off it is quiet and to its side (%.2f, %.2f)" % [off, mix._panner.pan])
	mix._hear_shore(Vector4(1.0, 0.0, 30.0, 0.1), 65.0, Vector2.LEFT)
	_expect(heard.call(0.0, 0.2, 1.0)[0] < off and mix._panner.pan < -0.6, "a brook is quieter, and turning round swaps the side")
	mix._hear_shore(Vector4(0.0, 0.0, 0.0, 1.0), 65.0, Vector2.RIGHT)
	_expect(heard.call(0.0, 1.0, 1.0) == [0.0, 1.0, 0.0], "out on the lake only open water is heard")
	mix._hear_shore(Vector4(0.0, 0.0, -1.0, 0.0), 65.0, Vector2.RIGHT)
	_expect(heard.call(1.0, 0.0, 1.0) == [0.0, 0.0, 1.0], "birds sing in a forest")
	_expect(heard.call(1.0, 0.0, 0.0) == [0.0, 0.0, 0.0], "a layer of birds follows their level")
	_expect(mix.birds_level(30.0, 0.0) == 1.0 and mix.birds_level(-10.0, 0.0) == 0.0
		and mix.birds_level(30.0, 1.0) == 0.0, "birds sing by day and stop for the night and the rain")
	mix._stop_layers()

## Each voice keeps following its own car when the nearest-first order changes; a car that
## leaves frees its voice, and a new car takes a free one.
func _test_vehicle_voices() -> void:
	var pool := VehicleSounds.new()
	root.add_child(pool)
	pool._follow(_cars([Vector3(0, 0, 0), Vector3(50, 0, 0)]), 0.05)
	var first := _voice_at(pool, Vector3(0, 0, 0))
	var second := _voice_at(pool, Vector3(50, 0, 0))
	_expect(first >= 0 and second >= 0 and first != second, "two cars take two voices")
	pool._follow(_cars([Vector3(51, 0, 0), Vector3(1, 0, 0)]), 0.05)
	_expect(_voice_at(pool, Vector3(1, 0, 0)) == first and _voice_at(pool, Vector3(51, 0, 0)) == second,
		"each voice keeps its car when the order swaps")
	# 1 m in 0.05 s is 20 m/s; the speed eases halfway there from its first guess each update.
	_expect(pool._voices[first].speed > VehicleSounds.TOP_SPEED * 0.4 and pool._voices[first].speed < 20.0,
		"a voice's speed moves toward its car's: %.1f m/s" % pool._voices[first].speed)
	pool._follow(_cars([Vector3(2, 0, 0), Vector3(200, 0, 0)]), 0.05)
	_expect(_voice_at(pool, Vector3(2, 0, 0)) == first and _voice_at(pool, Vector3(200, 0, 0)) >= 0
		and _voice_at(pool, Vector3(51, 0, 0)) < 0, "a car that left frees its voice; a new car takes one")
	var following := 0
	for voice in pool._voices:
		following += 1 if voice.has_car else 0
	_expect(following == 2, "as many voices follow as there are cars: %d" % following)
	pool.free()

## Rows as nearest_agent_rows gives them: transform, custom data (x, y, z, w), bucket key.
func _cars(origins: Array[Vector3], custom := Vector4.ZERO) -> PackedFloat32Array:
	var out := PackedFloat32Array()
	for at in origins:
		out.append_array(PackedFloat32Array([1, 0, 0, at.x, 0, 1, 0, at.y, 0, 0, 1, at.z,
			custom.x, custom.y, custom.z, custom.w, 7]))
	return out

## A truck stays a truck when its tier changes or it crosses a car. A reloaded engine
## replaces just that stream, and a missing truck loop uses the car sound.
func _test_engine_routing(workshop: String) -> void:
	var sound: Node = root.get_node("Sound")
	_write_wav(workshop.path_join("world/car/engine.wav"), 2205)
	sound.reload()
	# The shipped truck engine would answer otherwise.
	sound.bank.events.erase("world.truck")
	var pool := VehicleSounds.new()
	root.add_child(pool)
	pool.set_models([{"is_truck": false}, {"is_truck": true}], 4)
	var rows := _cars([Vector3.ZERO, Vector3.RIGHT])
	rows[16] = 0
	pool._follow(rows, 0.05)
	var car := pool._voices[0].player
	var truck := pool._voices[1].player
	var original := car.stream
	_expect(original != null and truck.stream == original, "no truck file uses the car engine")
	_write_wav(workshop.path_join("world/truck/engine.wav"), 4410)
	_write_text(workshop.path_join("world/truck/event.cfg"), "[event]\nvolume_db=-14.0\nloop=true\n")
	sound._process(SoundScript.WATCH_INTERVAL_S)
	sound._process(SoundScript.WATCH_INTERVAL_S)
	_expect(car.stream == original and truck.stream == sound.loop_stream("world.truck")
		and truck.stream != original and pool._voices[1].base_db == -14.0,
		"adding a truck loop updates a live truck and leaves the car alone")
	rows[16] = 4
	rows[33] = 3
	pool._follow(rows, 0.05)
	_expect(_voice_at(pool, Vector3.ZERO) == 1 and _voice_at(pool, Vector3.RIGHT) == 0,
		"crossing vehicles keep the right engines across detail tiers")
	pool.set_models([], 4)
	pool._follow(rows, 0.05)
	_expect(car.stream == original and truck.stream == original,
		"procedural cars use the car loop after a catalogue change")
	pool.free()

## A centred vehicle stays in front of the listener in either view. Moving the focus
## past a nearby pedestrian must not amplify a step or suppress it as a distant one.
func _test_street_listener(workshop: String) -> void:
	var sound: Node = root.get_node("Sound")
	_write_wav(workshop.path_join("world/footstep/step.wav"), 1100)
	_write_text(workshop.path_join("world/footstep/event.cfg"), "[event]\nvolume_db=-20.0\n")
	sound.reload()
	var camera := CameraNode.new()
	root.add_child(camera)
	camera.current = true
	var walkers := WalkerSounds.new()
	root.add_child(walkers)
	for pitch in [-0.1, -1.5]:
		camera.set_view_state(PackedFloat32Array([0, 0, 0, 0, pitch, 10, 0]))
		sound._update_view()
		_expect(sound.listener_position().is_equal_approx(camera.global_position)
			and is_equal_approx(sound.listener_position().length(), 10.0),
			"the listener stays at the camera at pitch %s" % pitch)
		_expect(sound.pointer_ground().y == 0.0, "pointer picking stays on the focus plane")
	camera.set_view_state(PackedFloat32Array([0, 0, 0, 0, -0.1, 50, 0]))
	sound._update_view()
	var eye: Vector3 = sound.listener_position()
	walkers._play_near("world.footstep", Vector3(0, 0, 40), eye, sound.camera_height())
	_expect(sound.is_playing("world.footstep"), "a step near the eye plays with the focus 50 m away")
	if sound.is_playing("world.footstep"):
		var step: AudioStreamPlayer3D = sound._voices_3d["world.footstep"].back()
		_expect(step.max_db == -20.0 and step.unit_size == 12.0, "close steps respect their configured level")
		sound.stop("world.footstep")
	walkers._play_near("world.footstep", Vector3.ZERO, eye, sound.camera_height())
	_expect(not sound.is_playing("world.footstep"), "a step beyond 45 m stays silent")
	walkers.free()
	camera.free()
	sound._update_view()

## Paused, a car that was driving fades to silence instead of droning on.
func _test_paused_traffic_is_silent() -> void:
	var sound: Node = root.get_node("Sound")
	var fake := FakeInput.new()
	root.add_child(fake)
	sound._input_manager = fake
	var pool := VehicleSounds.new()
	root.add_child(pool)
	pool._follow(_cars([Vector3(0, 0, 0)]), 0.05)
	pool._place()
	pool._last_update_us = Time.get_ticks_usec()
	pool._process(1.0)
	var driving: float = pool._voices[0].gain
	var engine := pool._voices[0].player
	_expect(engine.max_db == engine.volume_db and engine.unit_size == 12.0,
		"nearby engines respect the speed and fade gain")
	fake.speed = 0.0
	_expect(sound.simulation_paused(), "speed 0 is paused")
	for i in 10:
		pool._process(0.5)
	_expect(driving > 0.1 and pool._voices[0].gain < 0.001,
		"a paused car falls silent: %.3f -> %.4f" % [driving, pool._voices[0].gain])
	fake.speed = 1.0
	pool._last_update_us = 0
	pool._process(0.5)
	_expect(pool._voices[0].gain < 0.001, "a pool no frame feeds stays silent")
	sound._input_manager = null
	pool.free()
	fake.free()

## A walker steps at phase 0 and 0.5 of its walk cycle; a standing one makes no step.
func _test_footsteps() -> void:
	var pool := WalkerSounds.new()
	root.add_child(pool)
	var at := Vector3(5, 0, 5)
	pool.steps(_cars([at], Vector4(0.30, 0, 0, 0)))
	_expect(pool.steps(_cars([at + Vector3(0.3, 0, 0)], Vector4(0.45, 0, 0, 0))).is_empty(),
		"no step between the step phases")
	_expect(pool.steps(_cars([at + Vector3(0.6, 0, 0)], Vector4(0.55, 0, 0, 0))).size() == 1,
		"a step as the phase passes 0.5")
	_expect(pool.steps(_cars([at + Vector3(0.9, 0, 0)], Vector4(0.95, 0, 0, 0))).is_empty()
		and pool.steps(_cars([at + Vector3(1.2, 0, 0)], Vector4(0.05, 0, 0, 0))).size() == 1,
		"a step as the phase wraps past 0")
	_expect(pool.steps(_cars([at + Vector3(1.2, 0, 0)], Vector4(0.05, 0, 0, 0))).is_empty(),
		"a standing walker makes no step")
	_expect(pool.steps(_cars([Vector3(40, 0, 40)], Vector4(0.6, 0, 0, 0))).is_empty(),
		"a walker newly followed makes no step at once")
	pool.free()
	var ground := GroundNamed.new()
	for case: Array in [["road", false, ""], ["gravel", false, "_gravel"], ["verge", true, "_grass"],
			["mesic_forest", true, "_forest"], ["mesic_forest", false, "_grass"], ["open_mire", false, "_grass"]]:
		ground.kind = case[0]
		_expect(WalkerSounds.step_event(ground, Vector3.ZERO, case[1]) == "world.footstep" + case[2],
			"the step on %s, %s trees" % [case[0], "among" if case[1] else "without"])

## The Rust query hands back whole rows, nearest first, each with its bucket key.
func _test_nearest_agent_rows() -> void:
	var simulation: Object = ClassDB.instantiate("SimulationNode")
	if simulation == null:
		_expect(false, "SimulationNode can be made")
		return
	var far := _cars([Vector3(30, 0, 0)], Vector4(0.25, 1, 4, 64))
	var near := _cars([Vector3(2, 0, 0)], Vector4(0.75, 2, 8, 128))
	far.resize(16)
	near.resize(16)
	var rows: PackedFloat32Array = simulation.nearest_agent_rows({3: far, 9: near}, Vector3.ZERO, 50.0, 4)
	_expect(rows.size() == 34, "two rows of 17 floats: %d" % rows.size())
	if rows.size() == 34:
		_expect(rows[3] == 2.0 and rows[12] == 0.75 and rows[14] == 8.0 and rows[16] == 9.0,
			"the nearest comes first with its custom data and key")
		_expect(rows[17 + 3] == 30.0 and rows[17 + 15] == 64.0 and rows[17 + 16] == 3.0, "then the farther")
	var none: PackedFloat32Array = simulation.nearest_agent_rows({3: far}, Vector3.ZERO, 10.0, 4)
	_expect(none.is_empty(), "nothing beyond the radius")
	simulation.free()

func _voice_at(pool: Node, at: Vector3) -> int:
	for v in pool._voices.size():
		if pool._voices[v].has_car and pool._voices[v].position.is_equal_approx(at):
			return v
	return -1

## A mono 16-bit 22,050 Hz WAV of `samples` samples of a quiet ramp.
func _write_wav(path: String, samples: int) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var data := PackedByteArray()
	data.resize(samples * 2)
	for i in samples:
		data.encode_s16(i * 2, (i % 64) * 64)
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_buffer("RIFF".to_ascii_buffer())
	file.store_32(36 + data.size())
	file.store_buffer("WAVEfmt ".to_ascii_buffer())
	file.store_32(16)
	file.store_16(1)
	file.store_16(1)
	file.store_32(22050)
	file.store_32(22050 * 2)
	file.store_16(2)
	file.store_16(16)
	file.store_buffer("data".to_ascii_buffer())
	file.store_32(data.size())
	file.store_buffer(data)

func _write_text(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)

func _remove_tree(path: String) -> void:
	if not DirAccess.dir_exists_absolute(path):
		return
	var access := DirAccess.open(path)
	for name in access.get_files():
		DirAccess.remove_absolute(path.path_join(name))
	for name in access.get_directories():
		_remove_tree(path.path_join(name))
	DirAccess.remove_absolute(path)

func _expect(condition: bool, label: String) -> void:
	if condition:
		print("ok   %s" % label)
	else:
		_failures += 1
		printerr("FAIL %s" % label)
