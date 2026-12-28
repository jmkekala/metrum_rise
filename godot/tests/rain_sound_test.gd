# SPDX-License-Identifier: GPL-3.0-or-later

## Check the rain mixer and optionally record its Ambience output.
extends SceneTree

var mixer := preload("res://scripts/audio/rain_sounds.gd").new()
var failures := 0


class Stopped extends Node:
	func simulation_speed() -> float: return 0.0


func _initialize() -> void:
	_run.call_deferred()


func _check(ok: bool, label: String) -> void:
	if not ok:
		push_error(label)
		failures += 1


func _run() -> void:
	root.add_child(mixer)
	var folder := OS.get_environment("RAIN_LISTEN")
	if folder != "":
		for scene in ["walking", "car", "forest", "downpour"]:
			await _record(folder, scene)
		mixer.rain(5, 0, "open", 0)
	else:
		mixer.rain(1, 0, "open", 0)
		_check(mixer._players[0].stream == null, "dry start")
		mixer.rain(1, 0.1, "open", 0)
		_check(mixer._sound.is_playing("weather.rain.ground_drop"), "separate drop")
		mixer.stop_shower()
		_check(not mixer.is_heard() and not mixer._sound.is_playing("weather.rain.ground_drop"), "After rain")
		mixer.rain(1, 0.6, "open", 1)
		_check(mixer._levels.z > mixer._levels.y, "leaf cover")
		mixer.rain(0.1, 0.6, "car", 0)
		_check(mixer._levels.z > 0 and mixer._levels.w > 0, "crossfade")
		for player in mixer._players:
			_check(player.playing and player.bus == "Ambience" and player.stream.get_length() >= 25, "bed")
		mixer.rain(2, 1, "under", 0)
		var tunnel := mixer._levels.x
		mixer.rain(2, 1, "high", 0)
		_check(mixer._levels.x < tunnel and tunnel < 0.2 and mixer._levels.w == 0, "shelter")
		var prior: Node = mixer._sound._input_manager
		var clock := Stopped.new()
		mixer._sound._input_manager = clock
		mixer.rain(1, 1, "open", 0)
		_check(mixer._levels == Vector4.ZERO, "pause")
		mixer._sound._input_manager = prior
		clock.free()
		mixer.rain(1, 1, "open", 0)
		mixer.rain(0.5, 0, "open", 0)
		_check(mixer._players[1].playing, "tail")
		mixer.rain(3, 0, "open", 0)
		for player in mixer._players:
			_check(not player.playing, "dry stop")
	await create_timer(0.45).timeout
	print("rain_sound_test: ", "PASS" if failures == 0 else "FAIL")
	quit(failures)


func _record(folder: String, scene: String) -> void:
	mixer.rain(5, 0, "open", 0)
	await create_timer(0.3).timeout
	mixer._rng.seed = 8123
	mixer._sound._rng.seed = 36
	var capture := AudioEffectCapture.new()
	capture.buffer_length = 2
	var bus := AudioServer.get_bus_index("Ambience")
	AudioServer.add_bus_effect(bus, capture)
	var rate := int(AudioServer.get_mix_rate())
	var pcm := PackedVector2Array()
	while pcm.size() < rate * 12:
		await process_frame
		var frames := capture.get_frames_available()
		if frames > 0:
			mixer.rain(float(frames) / rate, 1.0 if scene == "downpour" else 0.6,
				"car" if scene == "car" else "open", float(scene == "forest"))
			pcm.append_array(capture.get_buffer(frames))
	AudioServer.remove_bus_effect(bus, AudioServer.get_bus_effect_count(bus) - 1)
	_check(capture.get_discarded_frames() == 0, "capture gaps")
	var data := PackedByteArray()
	data.resize(rate * 12 * 4)
	for i in rate * 12:
		data.encode_s16(i * 4, roundi(pcm[i].x * 32767))
		data.encode_s16(i * 4 + 2, roundi(pcm[i].y * 32767))
	var wav := AudioStreamWAV.new()
	wav.format = AudioStreamWAV.FORMAT_16_BITS
	wav.stereo = true
	wav.mix_rate = rate
	wav.data = data
	_check(wav.save_to_wav(folder.path_join("rain_" + scene + ".wav")) == OK, scene)
