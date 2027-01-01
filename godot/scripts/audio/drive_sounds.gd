# SPDX-License-Identifier: GPL-3.0-or-later

## The driven vehicle's sound (docs/sound.md "The driven vehicle"): engine, tyres, wind, knocks, and
## the echo of what stands beside the road.
##
## The engine is a set of loops recorded at fixed revs, under power and rolling, named by the revs
## (`world.drive.car_on.3300`). The two nearest the gearbox's revs play together, bent to them. All
## of it runs through its own bus, whose reverb follows the walls and trees that drive_obstacles.gd
## finds round the car. A second copy goes through the echo's bus into the first: so the walls can
## answer duller than the car sounds, and stay when the camera leaves it.
extends Node

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveGears := preload("res://scripts/tools/drive_gears.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const DriveBody := preload("res://scripts/tools/drive_body.gd")
const HelicopterBody := preload("res://scripts/tools/helicopter_body.gd")

const PREFIX := "world.drive."
const DRAIN := "weather.rain.storm_drain"
const Puddles := preload("res://scripts/tools/puddles.gd")
const BEDS: Array[String] = ["screech", "brake_skid", "scrub", "dirt", "grass", "forest", "rock", "sand", "mire",
	"gravel_roll", "gravel_slide", "soft_slide", "sand_slide", "water_drive", "tyres_slow", "tyres_mid", "tyres_fast", "wind", "scrape", "wind_rush", "trees_pass",
	"jet_engine", "jet_water", "reeds_brush", "hull_scrape_sand", "hull_scrape_rock", "hub", "regen", "small_roll", "scooter_wind", "heli_rotor", "heli_rush", "heli_cruise", "heli_low", "heli_grass", "heli_water", "heli_trees", "heli_ground",
	"leaves_car", "leaves_scooter", "siren", "siren_fast",
	"body_rattle", "body_scrape_soft", "body_scrape_hard",
	"sweeper_brush", "sweeper_fan", "air_horn", "car_horn", "truck_horn"]
# These answer the button at once.
const HORNS: Array[String] = ["air_horn", "car_horn", "truck_horn"]
const HORN_RATE := 45.0
# Water plants are heard in full from this pace, a stand is run into from this share of the hull on, and a pad
# goes under it every so many metres.
const BRUSH_FULL_MPS := 6.0
const REEDS_ENTERED := 0.2
const PADS_EVERY_M := 2.0
# The siren under the driver's own blast.
const SIREN_UNDER_HORN := 0.45
# How long the siren stays fast after a blast.
const SIREN_FAST_S := 2.5
const BUS := "Drive"
const ECHO_BUS := "DriveEcho"
# How fast a level follows its target, 1/s, and the level that counts as silence.
const LEVEL_RATE := 14.0
const SILENT := 0.002
const PITCH_BOUNDS := Vector2(0.4, 2.2)
# Echoes: rays round the car, how many are cast a frame and how far a wall is heard.
const RAYS := 24
const RAYS_A_FRAME := 4
const ECHO_M := DriveObstacles.WALLS_AHEAD_M
# The echo's level beside a wall, and how it falls with the distance: 1 is evenly.
const ECHO_LEVEL := 0.32
const ECHO_FALL := 1.3
# What is left of an echo's highs: hard, smooth walls, and homes with their wood, plaster and gardens.
const HARD_ECHO_HZ := 18000.0
const HOME_ECHO_HZ := 1300.0
# The share of the echo's level, and of the reverb, that homes give back.
const HOME_ECHO := 0.8
const HOME_REVERB := 0.6
# Decibels for each tenfold of the camera's usual distance: the car, and its echo and the ground.
const CAR_FALL_DB := 16.0
const ECHO_FALL_DB := 6.0
const NEAREST := 0.75
const ECHO_SHOTS := 4
# The wind is heard for minutes on end at speed: its level.
const WIND := 0.045
# The tyres on a paved road, each loop by the pace in m/s it was made for.
const TYRES := {"tyres_slow": 10.0, "tyres_mid": 22.0, "tyres_fast": 42.0}
# The bright air of a fast drive comes in between these paces, m/s: past the car and off the trees
# it passes. The birds fall silent between the slower two.
const RUSH_MPS := Vector2(8.0, 45.0)
const BIRDS_GONE_MPS := Vector2(6.0, 16.0)
const GROUND_INTERVAL_S := 0.12
# Milliseconds to a wall's echo on the left and the right; unequal, so they don't merge.
const LEFT_ECHO_MS := 41.0
const RIGHT_ECHO_MS := 63.0
# Beds that fall otherwise than the car as the camera leaves it.
const FALLS_DB: Dictionary[String, float] = {
	"grass": ECHO_FALL_DB, "forest": ECHO_FALL_DB, "dirt": ECHO_FALL_DB, "rock": ECHO_FALL_DB, "sand": ECHO_FALL_DB,
	"mire": ECHO_FALL_DB, "soft_slide": ECHO_FALL_DB, "sand_slide": ECHO_FALL_DB, "water_drive": ECHO_FALL_DB,
	"gravel_roll": ECHO_FALL_DB, "gravel_slide": ECHO_FALL_DB, "wind": 0.0}
# What a ground off the road sounds like, by its biome's name; any other is dirt.
const GROUND_BEDS: Dictionary[String, String] = {
	"meadow": "grass", "mesic_forest": "forest", "herb_rich_forest": "forest",
	"dry_heath_forest": "forest", "rocky_forest": "rock", "beach": "sand", "lakeshore": "sand",
	"spruce_mire": "mire", "pine_mire": "mire", "open_mire": "mire"}
# The grounds a car rolls on off the road, and what is left of one's sound in a full slide, which has its own.
const ROLLS: Array[String] = ["dirt", "grass", "forest", "rock", "sand", "mire"]
const ROLL_IN_SLIDE := 0.35
# Water this deep over the ground is heard round the wheels, and in full, in metres.
const WADE_M := Vector2(0.03, 0.22)
const WADE_MPS := 5.0
# Gravel crunches in full from this pace on, m/s, and throws this many stones a second at the car at a pace
# of 20 m/s, twice as many in a slide.
const GRAVEL_FULL_MPS := 16.0
const STONES_A_SECOND := 1.6
# The knock from which a hit is a crash, m/s into the wall.
const CRASH_MPS := 7.0
# From this one two bodies of metal bang together, and do not only bump.
const KNOCK_MPS := 2.5
# Faster than this a kerb reaches the suspension too.
const FIRM_KERB_MPS := 8.0
# A fence is heard again only after the car has been off it this long.
const FENCE_REST_S := 0.5
# Each recording plus a short gap.
const CUT_REST_S := [0.46, 0.71, 0.96, 1.26]

# The ground under a helicopter is asked for on this ring, one point at a time.
const WASH_WAYS := 8
const WASH_RING_M := 6.0
# The ground answers in full with the skids this low, and not at all from HelicopterBody.WIND_M.
const WASH_FULL_M := 3.0
# The rotor thuds back off the ground up to this height.
const LOW_ROTOR_M := 14.0
# The blades are heard biting from this share of the top speed on.
const CRUISE_FROM := 0.35
# Crowns this near thrash, this many of them in full.
const WASH_TREES_M := 13.0
const WASH_TREES := 4.0
# A running rotor leaves this little of the birds, the water and the town, heard from where it is flown.
const AMBIENCE_UNDER_ROTOR := 0.04
# This many leaves on a square metre are heard in full, from this pace on, m/s.
const LEAVES_FULL := 6.0
const LEAVES_FULL_MPS := 5.0
const SCOOTER_WIND_MPS := 7.0

# A door is heard shutting as it falls to, just before it stands still.
const SHUT_AT := 0.06

# One loop and the level it is moving to.
class Loop:
	var player: AudioStreamPlayer
	# Its copy for the echo.
	var echo: AudioStreamPlayer
	# Heard where the camera is or all round it, so it does not fall with the distance as the car.
	var fall_db := CAR_FALL_DB
	var rate := LEVEL_RATE
	var base_db := 0.0
	var gain := 0.0
	var target := 0.0
	var rpm := 0.0

var _sound: Node
var _beds: Dictionary[String, Loop] = {}
# By kind ("car_on"), sorted by revs.
var _engines: Dictionary[String, Array] = {}
var _delay: AudioEffectDelay
var _dull: AudioEffectLowPassFilter
var _reverb: AudioEffectReverb
var _running := false
var _bell_down := false
var _sliding := false
# The water over the ground at the car, in metres.
var _deep := 0.0
var _cut_rest := 0.0
var _water := 0.0
var _water_target := 0.0
var _tunnel := 0.0
var _all: Array[Loop] = []
var _siren_fast_s := 0.0
var _scrape := 0.0
var _reeds_were := 0.0
var _brush_rest := 0.0
var _pads_m := 0.0
var _fence_rest := 0.0
var _ray := 0
var _walls := PackedFloat32Array()
var _home := PackedFloat32Array()
var _homely := 0.0
# The camera's distance in tenfolds of its usual one.
var _away := 0.0
var _echo_shots: Array[AudioStreamPlayer] = []
var _shot_echoes := false
var _shot_db := 0.0
# How far each door was open when last told.
var _doors: Dictionary[String, float] = {}
var _drain: AudioStreamPlayer
var _drain_at := Vector3.INF
var _drain_wait := 0.0
var _drain_gain := 0.0
var _drain_db := 0.0
var _ground_elapsed := 0.0
# What lies at each point of the ring under a helicopter, and the crowns by it, 0 to 1.
var _wash_ring: Array[String] = []
var _wash_way := 0
var _wash_trees := 0.0
var _paved := true
var _ground := "dirt"
var _covered := false
var _open := Vector4.ZERO


# Fill Sound's existing loop cache in small batches before attaching the players.
static func prepare_loops(sound: Node, until: int, pending: Array[String]) -> bool:
	if sound == null:
		return true
	if pending.is_empty():
		for id: String in sound.bank.ids():
			if id.begins_with(PREFIX) and sound.bank.events[id].settings.loop:
				pending.append(id)
		pending.append(DRAIN)
	while not pending.is_empty():
		sound.loop_stream(pending.pop_back())
		if Time.get_ticks_usec() >= until:
			break
	return pending.is_empty()


func _ready() -> void:
	set_process(false)
	_sound = get_node_or_null("/root/Sound")
	if _sound == null:
		return
	_walls.resize(RAYS)
	_home.resize(RAYS)
	_make_bus()
	_drain = _player("Ambience")
	_load_drain()
	for i in ECHO_SHOTS:
		_echo_shots.append(_player(ECHO_BUS))
	_sound.event_played.connect(_on_event_played)
	_sound.bank_reloaded.connect(_on_bank_reloaded)
	_load()


func _exit_tree() -> void:
	if _drain != null:
		_drain.stop()
		_drain.stream = null
	for loop in _all:
		for player: AudioStreamPlayer in [loop.player, loop.echo]:
			player.stop()
			player.stream = null
	for player in _echo_shots:
		player.stop()
		player.stream = null


## Starts the engine; the sounds fade in.
func begin() -> void:
	_running = _sound != null
	set_process(_running)
	if not _running:
		return
	_dry()
	_open = Vector4.ZERO
	_homely = 0.0
	_tunnel = 0.0
	_water = 0.0
	_away = 0.0
	_cut_rest = 0.0
	_sliding = false
	_bell_down = false
	_scrape = 0.0
	_walls.fill(0.0)
	_home.fill(0.0)
	_ground_elapsed = GROUND_INTERVAL_S
	_wash_ring.clear()
	_wash_trees = 0.0


## Switches the engine off; the sounds fade out by themselves.
func end() -> void:
	_running = false


func shifted(_up: bool) -> void:
	_shot("shift")


## Something solid met at `into` m/s.
func hit(into: float, heavy := false, made := "") -> void:
	if made != "":
		_struck(made, into, 3)
		return
	if into > CRASH_MPS:
		_shot("crash_heavy" if heavy else "crash", linear_to_db(clampf(into / 16.0, 0.5, 1.0)))
	elif into > KNOCK_MPS:
		_shot("knock", linear_to_db(clampf(into / CRASH_MPS, 0.5, 1.0)))
	elif into > 0.8:
		_shot("bump", linear_to_db(clampf(into / KNOCK_MPS, 0.4, 1.0)))


## An axle goes up or down a kerb at `pace` m/s.
func kerb(pace: float) -> void:
	_shot("kerb_firm" if pace > FIRM_KERB_MPS else "kerb_soft",
		linear_to_db(clampf(remap(pace, 4.0, 16.0, 0.5, 1.0), 0.15, 1.0)))


## A tyre goes over a painted line.
func paint(pace: float) -> void:
	_shot("paint", linear_to_db(clampf(pace / 12.0, 0.1, 1.0)))


## A wheel comes onto a manhole cover: the lid rocks in its frame. Hardly heard under a `small` wheel.
func manhole(pace: float, small := false) -> void:
	_shot("manhole", linear_to_db(clampf(pace / 12.0, 0.25, 1.0)) - (6.0 if small else 0.0))


## A metal fence run into at `into` m/s: one rattle until the car has left it.
func fence_hit(into: float) -> void:
	var leaning := _fence_rest > 0.0
	_fence_rest = FENCE_REST_S
	if leaning or into <= 0.8:
		return
	_struck("fence", into, 2)


## Metal along a wall this frame, at `pace` m/s.
func scrape(pace: float) -> void:
	_scrape = clampf(pace / 15.0, 0.0, 1.0)


func sign_hit(pace := CRASH_MPS) -> void:
	_struck("sign", pace, 2)


# What the car hits by what it is made of, in `levels` strengths by the speed into it: `pole_1` to `pole_3`.
func _struck(made: String, into: float, levels: int) -> void:
	if into <= 0.8:
		return
	var level := 1 if into <= KNOCK_MPS else 2 if into <= CRASH_MPS else 3
	var full: float = [KNOCK_MPS, CRASH_MPS, 16.0][level - 1]
	_shot("%s_%d" % [made, mini(level, levels)], linear_to_db(clampf(into / full, 0.5, 1.0)))


## A hedge pushed into at `into` m/s.
func hedge_hit(into: float) -> void:
	if into > 0.8:
		_shot("hedge", linear_to_db(clampf(into / 10.0, 0.25, 1.0)))


## One frame of a drive. `car` is the drive mode.
func follow(delta: float, car: Node3D, gears: DriveGears, obstacles: DriveObstacles, truck: bool) -> void:
	if not _running:
		return
	var pace := absf(car.speed)
	_fence_rest = maxf(_fence_rest - delta, 0.0)
	_hear_from(delta, car.camera_reach())
	_look_round(delta, car.car_position, car.heading, car.simulation_node, obstacles, 1.0)
	if _ground_elapsed == 0.0:
		var at := Vector2(car.car_position.x, car.car_position.z)
		var simulation: Node = car.simulation_node
		_paved = simulation.get_hovered_edge(at.x, at.y) >= 0 or simulation.pick_building_at(at.x, at.y) != null
		if _paved and car.on_gravel:
			_paved = false
			_ground = "gravel"
		elif not _paved:
			_ground = GROUND_BEDS.get(simulation.get_biome_at(at.x, at.y).get("primary_name", ""), "dirt")
		var water: float = simulation.get_camera_water_surface_at(at)
		var deep := maxf(water - car.car_position.y, 0.0) if is_finite(water) else 0.0
		if deep > WADE_M.x and _deep <= WADE_M.x and pace > 1.0:
			_shot("water_in", linear_to_db(clampf(pace / 10.0, 0.2, 1.0)))
		_deep = deep
	for name: String in ["heli_rotor", "heli_rush", "heli_cruise", "heli_low", "heli_grass", "heli_water", "heli_trees", "heli_ground", "leaves_scooter",
			"sweeper_brush", "sweeper_fan"]:
		_bed(name, 0.0, 1.0)
	_mix_engine(gears, "truck" if truck else "car")
	var skid: float = car.skid()
	var hard: float = smoothstep(0.75, 1.0, absf(car.yaw_rate) / car.MAX_TURN_RATE) * smoothstep(10.0, 20.0, pace)
	var braking: float = float(car._braking) * smoothstep(3.0, 14.0, pace)
	# Wheels spinning as the car sets off.
	var launch: float = gears.load * smoothstep(5.0, 1.0, pace) * float(gears.gear == 1 and pace > 0.3)
	var paved := 1.0 if _paved else 0.0
	# Sideways the rubber howls; dragged straight on by the brakes it only grinds.
	var sideways: float = minf(car.sideways(), skid)
	_bed("screech", sideways * paved, 0.86 + 0.2 * clampf(pace / 30.0, 0.0, 1.0))
	_bed("brake_skid", (skid - sideways) * paved, 0.86 + 0.2 * clampf(pace / 30.0, 0.0, 1.0))
	_bed("scrub", maxf(maxf(hard * 0.55, braking * 0.8), launch * 0.7) * (1.0 - skid * 0.6) * paved, 0.85 + pace / 90.0)
	var rough := (1.0 - paved) * clampf(pace / 14.0 + skid * 0.5, 0.0, 1.0)
	var wet := smoothstep(WADE_M.x, WADE_M.y, _deep)
	rough *= 1.0 - wet
	for name in ROLLS:
		_bed(name, rough * lerpf(1.0, ROLL_IN_SLIDE, skid) if name == _ground else 0.0, 0.85 + pace / 80.0)
	# Sideways the tyres plough what they roll over.
	var ploughed := skid * (1.0 - paved) * (1.0 - wet) * float(_ground != "gravel")
	_bed("sand_slide", ploughed * float(_ground == "sand"), 0.85 + pace / 90.0)
	_bed("soft_slide", ploughed * float(_ground != "sand"), 0.85 + pace / 90.0)
	_bed("water_drive", wet * clampf(pace / WADE_MPS, 0.0, 1.0), 0.85 + pace / 40.0)
	var loose := 1.0 if not _paved and _ground == "gravel" else 0.0
	_bed("gravel_roll", loose * pow(clampf(pace / GRAVEL_FULL_MPS, 0.0, 1.0), 0.7), 0.8 + pace / 70.0)
	_bed("gravel_slide", loose * skid, 0.85 + pace / 90.0)
	if randf() < loose * STONES_A_SECOND * minf(pace / 20.0, 1.5) * (1.0 + skid) * delta:
		_shot("stone", linear_to_db(randf_range(0.3, 1.0)))
	_roll_tyres(pace, paved)
	_bed("wind", WIND * pow(clampf(pace / 50.0, 0.0, 1.0), 1.6), 0.7 + pace / 80.0)
	_bed("scrape", _scrape, 0.8 + pace / 60.0)
	_pass_through(pace)
	_scrape = 0.0


# The two tyre loops round `pace`, at equal power.
func _roll_tyres(pace: float, paved: float) -> void:
	var paces: Array = TYRES.values()
	var names: Array = TYRES.keys()
	for i in paces.size():
		var share := 1.0
		if i > 0 and pace < paces[i]:
			share = clampf(inverse_lerp(paces[i - 1], paces[i], pace), 0.0, 1.0)
		elif i < paces.size() - 1 and pace > paces[i]:
			share = clampf(inverse_lerp(paces[i + 1], paces[i], pace), 0.0, 1.0)
		_bed(names[i], clampf((pace - 1.0) / 7.0, 0.0, 1.0) * sin(share * PI * 0.5) * paved, clampf(pace / paces[i], 0.8, 1.25))


# The air of a fast drive, and the woods it goes through.
func _pass_through(pace: float) -> void:
	var fast := clampf(inverse_lerp(RUSH_MPS.x, RUSH_MPS.y, pace), 0.0, 1.0)
	var open_air := 1.0 - _tunnel
	var woods: float = _sound.ambience.woods() * open_air
	_bed("wind_rush", pow(fast, 1.3), 0.88 + pace / 220.0)
	_bed("trees_pass", sqrt(woods) * fast, 0.88 + pace / 220.0)
	_sound.ambience.hush_birds(smoothstep(BIRDS_GONE_MPS.x, BIRDS_GONE_MPS.y, pace))


## One frame of a street sweeper after follow(): its own motor instead of the car's, and the brushes,
## `turning` 0 to 1 and `down` on the ground or not.
func sweep(pace: float, turning: float, down: bool) -> void:
	for name: String in _engines:
		for loop: Loop in _engines[name]:
			loop.target = 0.0
	var moving := clampf(pace / 11.0, 0.0, 1.0)
	_bed("sweeper_fan", 0.6 + 0.2 * moving + 0.2 * turning, 0.94 + 0.12 * moving + 0.03 * turning)
	_bed("sweeper_brush", turning * (0.8 + 0.2 * clampf(pace / 4.0, 0.0, 1.0)) if down else 0.0, 0.92 + 0.03 * pace)


## One frame of the car wash's brushes, `turning` from 0 to 1.
func wash(turning: float) -> void:
	_bed("sweeper_brush", 0.7 * turning, 0.8)


## One frame of the horn `name`, held or not, and of the siren, which turns fast for a while with a
## blast of the horn.
func warn(delta: float, name: String, held: bool, siren: bool) -> void:
	for horn in HORNS:
		_bed(horn, 1.0 if held and horn == name else 0.0, 1.0)
	_siren_fast_s = SIREN_FAST_S if held else maxf(_siren_fast_s - delta, 0.0)
	var level := (SIREN_UNDER_HORN if held else 1.0) if siren else 0.0
	var fast := _siren_fast_s > 0.0
	_bed("siren", 0.0 if fast else level, 1.0)
	_bed("siren_fast", level if fast else 0.0, 1.0)


## The water scooter at `speed` m/s with its `jet` 0 to 1 open; `wet` false while it is off the water.
func sail(delta: float, speed: float, jet: float, wet: bool) -> void:
	if not _running:
		return
	_hear_from(delta, 1.0)
	_dry()
	var pace := absf(speed)
	# Out of the water the pump has nothing to push and the engine races.
	_bed("jet_engine", 0.35 + 0.65 * jet, 0.62 + 0.5 * jet + pace / 120.0 + (0.0 if wet else 0.12))
	_bed("jet_water", smoothstep(1.0, 16.0, pace) * float(wet), 0.8 + pace / 60.0)
	_bed("scooter_wind", pow(clampf(pace / 30.0, 0.0, 1.0), 1.8), 0.85 + pace / 90.0)


## Wheel speed in m/s, signed pull (negative to brake) and rear slip in radians.
func ride(delta: float, speed: float, pull: float, slide: float, held_bell: bool) -> void:
	if not _running:
		return
	_hear_from(delta, 1.0)
	_dry()
	var pace := absf(speed)
	var moving := smoothstep(0.1, 2.4, pace)
	# Eight turns a second at the reference pitch on a 135 mm radius wheel.
	var pitch := pace / (TAU * 0.135 * 8.0)
	_bed("hub", moving * maxf(pull, 0.0), pitch, 0.12)
	_bed("regen", moving * maxf(-pull, 0.0) if speed > 0.0 else 0.0, pitch, 0.12)
	_bed("small_roll", moving * minf(pace / 10.0, 1.0), 0.67 + pace * 0.047)
	# The air past the rider's ears: nothing at a walk, all of it at the scooter's own top speed.
	_bed("scooter_wind", pow(clampf(pace / SCOOTER_WIND_MPS, 0.0, 1.0), 1.8), 0.9 + pace / 70.0)
	if not _sliding and absf(slide) > 0.12 and pace > 1.2:
		_sliding = true
		_shot("small_scrub", linear_to_db(minf(pace / 7.0, 1.0)), "World")
	elif absf(slide) < 0.04:
		_sliding = false
	if held_bell and not _bell_down:
		_shot("bell", 0.0, "World")
	_bell_down = held_bell


func scooter_kerb(height_m: float) -> void:
	if absf(height_m) > 0.0:
		_shot("small_kerb", linear_to_db(minf(absf(height_m) / 0.16, 1.0)), "World")


## The rider is thrown off, `by_sign` or a kerb or a wall.
func scooter_fall(by_sign: bool) -> void:
	if by_sign:
		sign_hit(KNOCK_MPS)
	_shot("small_kerb", 0.0, "World")
	_shot("small_scrub", -4.0, "World")


## One pass through a crown. Stay quiet until clear even across strength bands.
func cut_tree(into: float) -> void:
	if not _running or into <= 0.0:
		return
	var touching := _cut_rest > 0.0
	_cut_rest = maxf(_cut_rest, 0.32)
	if touching:
		return
	var size := 0 if into < 3.0 else (1 if into < 7.0 else (2 if into < 13.0 else 3))
	_cut_rest = CUT_REST_S[size]
	_shot("cut_%d" % size, linear_to_db(clampf(into / 14.0, 0.36, 1.0)), "World")


## One frame, after follow() or ride(), of the tyres of `kind` ("car", "scooter") at `pace` m/s on `leaves` a square metre.
func rustle(kind: String, leaves: float, pace: float) -> void:
	if _running:
		_bed("leaves_" + kind, sqrt(clampf(leaves / LEAVES_FULL, 0.0, 1.0)) * smoothstep(0.3, LEAVES_FULL_MPS, pace), 0.85 + pace / 60.0)


## One frame of a helicopter, flown or running down where it stands: its rotor, and what its wind beats below. `reach` is the
## camera's distance as a share of the usual one.
func fly(delta: float, machine: HelicopterBody, reach: float) -> void:
	if not _running:
		return
	_hear_from(delta, reach)
	_dry()
	var power := machine.rotor * machine.rotor * lerpf(0.6, 1.0, machine.load)
	_bed("heli_rotor", power, machine.rotor)
	_sound.ambience.drown(minf(power * 1.7, 1.0) * (1.0 - AMBIENCE_UNDER_ROTOR) * db_to_linear(-CAR_FALL_DB * maxf(_away, 0.0)))
	_bed("heli_low", power * (1.0 - smoothstep(WASH_FULL_M, LOW_ROTOR_M, machine.over_floor())), machine.rotor)
	# Fast flight: the air going by, and the blades biting harder into it.
	var fast := clampf(machine.velocity.length() / HelicopterBody.AHEAD_MPS, 0.0, 1.0)
	_bed("heli_rush", pow(fast, 1.6), 0.85 + 0.2 * fast)
	_bed("heli_cruise", power * smoothstep(CRUISE_FROM, 1.0, fast), machine.rotor)
	var wash := wash_shares(delta, machine)
	for name: String in wash:
		_bed("heli_" + name, wash[name], 0.85 + 0.15 * machine.load)


## How hard the wind under `machine` beats the "grass", "water", "ground" and "trees" by it, 0 to 1 each.
func wash_shares(delta: float, machine: HelicopterBody) -> Dictionary[String, float]:
	var shares: Dictionary[String, float] = {"grass": 0.0, "water": 0.0, "ground": 0.0, "trees": 0.0}
	if machine.blows <= 0.0:
		_wash_ring.clear()
		_wash_trees = 0.0
		return shares
	_ground_elapsed += delta
	if _wash_ring.is_empty() or _ground_elapsed >= GROUND_INTERVAL_S:
		_ground_elapsed = 0.0
		var here := Vector2(machine.at.x, machine.at.z)
		var under := _beaten_at(machine, here + Vector2.from_angle(TAU * _wash_way / WASH_WAYS) * WASH_RING_M)
		if _wash_ring.is_empty():
			_wash_ring.resize(WASH_WAYS)
			_wash_ring.fill(under)
		_wash_ring[_wash_way] = under
		_wash_way = (_wash_way + 1) % WASH_WAYS
		var crowns := 0.0
		for tree: DriveObstacles.Shape in machine.obstacles.trees_round(here, WASH_TREES_M):
			crowns += 1.0 - smoothstep(WASH_FULL_M, HelicopterBody.WIND_M, machine.at.y - tree.base_y - tree.tall)
		_wash_trees = clampf(crowns / WASH_TREES, 0.0, 1.0)
	var low := machine.blows * (1.0 - smoothstep(WASH_FULL_M, HelicopterBody.WIND_M, machine.at.y - _ground_y(machine)))
	for under in _wash_ring:
		shares[under] += 1.0 / WASH_WAYS
	for name: String in shares:
		shares[name] = sqrt(shares[name]) * low
	shares["trees"] = machine.blows * sqrt(_wash_trees)
	return shares


func _ground_y(machine: HelicopterBody) -> float:
	return machine.at.y - machine.over_floor()


# What the wind meets at `point`: open water, long grass, or anything bare or built on.
func _beaten_at(machine: HelicopterBody, point: Vector2) -> String:
	var simulation: Node = machine.simulation_node
	var water: float = simulation.get_camera_water_surface_at(point)
	if is_finite(water) and water > simulation.get_world_surface_height(point):
		return "water"
	var kind: String = simulation.get_drive_ground(Vector3(point.x, machine.at.y, point.y))
	return "grass" if (GROUND_BEDS.has(kind) and GROUND_BEDS[kind] != "sand") or kind in ["verge", "yard"] else "ground"


func _dry() -> void:
	for loop in _all:
		loop.target = 0.0
	# Without an echo, whose second beat would tick.
	_reverb.wet = 0.0
	_delay.tap1_level_db = -80.0
	_delay.tap2_level_db = -80.0


func _process(delta: float) -> void:
	if _sound == null:
		return
	_cut_rest = maxf(0.0, _cut_rest - delta)
	var audible := false
	for loop in _all:
		var blend := 1.0 - exp(-loop.rate * delta)
		loop.gain = lerpf(loop.gain, loop.target if _running else 0.0, blend)
		if loop.gain < SILENT and loop.target < SILENT or loop.gain < SILENT and not _running:
			if loop.player.playing:
				loop.player.stop()
				loop.echo.stop()
			continue
		audible = true
		var level := loop.base_db + linear_to_db(maxf(loop.gain, 0.0001))
		loop.player.volume_db = level - loop.fall_db * _away
		loop.echo.volume_db = level - minf(loop.fall_db, ECHO_FALL_DB) * _away
		loop.echo.pitch_scale = loop.player.pitch_scale
		if not loop.player.playing and loop.player.stream != null:
			var from := randf() * loop.player.stream.get_length()
			loop.player.play(from)
			loop.echo.play(from)
	if not _running and not audible:
		set_process(false)


func _mix_engine(gears: DriveGears, kind: String) -> void:
	for name: String in _engines:
		for loop: Loop in _engines[name]:
			loop.target = 0.0
	# Louder as the revs rise.
	var level := lerpf(0.55, 1.0, gears.rpm / gears.red_line)
	_mix_revs(kind + "_on", gears.rpm, level * sin(gears.load * PI * 0.5))
	_mix_revs(kind + "_off", gears.rpm, level * cos(gears.load * PI * 0.5))


# The two loops round `rpm`, at equal power.
func _mix_revs(name: String, rpm: float, level: float) -> void:
	var loops: Array = _engines.get(name, [])
	for i in loops.size():
		var loop: Loop = loops[i]
		var share := 0.0
		if (i == 0 and rpm <= loop.rpm) or (i == loops.size() - 1 and rpm >= loop.rpm):
			share = 1.0
		elif i > 0 and rpm <= loop.rpm and rpm > loops[i - 1].rpm:
			share = inverse_lerp(loops[i - 1].rpm, loop.rpm, rpm)
		elif i < loops.size() - 1 and rpm > loop.rpm and rpm < loops[i + 1].rpm:
			share = 1.0 - inverse_lerp(loop.rpm, loops[i + 1].rpm, rpm)
		loop.target = level * sin(share * PI * 0.5)
		loop.player.pitch_scale = clampf(rpm / loop.rpm, PITCH_BOUNDS.x, PITCH_BOUNDS.y)


func _bed(name: String, level: float, pitch: float, minimum := PITCH_BOUNDS.x) -> void:
	var loop: Loop = _beds.get(name)
	if loop != null:
		loop.target = clampf(level, 0.0, 1.0)
		loop.player.pitch_scale = clampf(pitch, minimum, PITCH_BOUNDS.y)


## An axle runs up a ditch's far side or another bank off the road, as hard as `jolt` m/s.
func bank(jolt: float) -> void:
	_shot("ditch", linear_to_db(clampf(jolt / CRASH_MPS, 0.15, 1.0)))


## The car's own `frame` over the ground: its springs, creaks, and the floor that strikes or drags.
func body(delta: float, frame: DriveBody, pace: float) -> void:
	if not _running:
		return
	for event: Array in frame.heard:
		_shot(event[0], linear_to_db(event[1]))
	var hard := _paved or _ground == "rock"
	_bed("body_scrape_soft", 0.0 if hard else frame.rub, 0.85 + pace / 60.0)
	_bed("body_scrape_hard", frame.rub if hard else 0.0, 0.85 + pace / 60.0)
	var rough := float(not _paved) * clampf(pace / GRAVEL_FULL_MPS, 0.0, 1.0)
	_bed("body_rattle", rough * rough, 0.9 + pace / 100.0)
	if randf() < rough * float(_ground == "gravel") * STONES_A_SECOND * delta:
		_shot("body_stones", linear_to_db(randf_range(0.3, 1.0)))


func splash(strength: float, scooter: bool) -> void:
	_shot("puddle_scooter" if scooter else "puddle_car", linear_to_db(sqrt(strength)))


## The water scooter's hull comes down on the water at `mps`.
func slap(mps: float) -> void:
	_shot("hull_slap", linear_to_db(clampf(mps / 4.0, 0.12, 1.0)))


## One frame, after sail(), of the water scooter's hull at `pace` m/s on what it touches: the `beds` it runs
## through (SimulationNode.get_beds_under) and the bottom, which it `rubs` on 0 to 1, of `ground` ("rock" or not).
func brush(delta: float, beds: Vector2, rubs: float, ground: String, pace: float) -> void:
	if not _running:
		return
	var moving := smoothstep(0.3, BRUSH_FULL_MPS, pace)
	_bed("reeds_brush", sqrt(beds.x) * moving, 0.82 + pace / 60.0)
	_brush_rest = maxf(_brush_rest - delta, 0.0)
	if beds.x > REEDS_ENTERED and _reeds_were <= REEDS_ENTERED and _brush_rest <= 0.0 and pace > 1.5:
		_brush_rest = 0.8
		_shot("reeds_enter", linear_to_db(clampf(pace / 12.0, 0.25, 1.0)))
	_reeds_were = beds.x
	if beds.y > 0.0:
		_pads_m += pace * delta * minf(beds.y * 3.0, 1.0)
		if _pads_m > PADS_EVERY_M:
			_pads_m = 0.0
			_shot("lily_brush", linear_to_db(clampf(pace / 10.0, 0.2, 1.0)))
	var rub := rubs * smoothstep(0.1, 4.0, pace)
	_bed("hull_scrape_rock", rub if ground == "rock" else 0.0, 0.85 + pace / 50.0)
	_bed("hull_scrape_sand", 0.0 if ground == "rock" else rub, 0.85 + pace / 50.0)


## The water scooter's hull runs onto the bottom at `mps`.
func ground_hull(mps: float) -> void:
	_shot("hull_ground", linear_to_db(clampf(mps / 8.0, 0.15, 1.0)))


## Somebody falls into the water.
func plunge() -> void:
	_shot("water_plunge")


# The listener can walk away from the car after its mixer has shut down.
func gutter(delta: float, water: Puddles, at: Vector3, rain: float, inside: bool) -> void:
	if _drain == null or (rain <= 0.0 and _drain_gain == 0.0):
		return
	var target := 0.0
	if rain > 0.0 and not _sound.simulation_paused():
		_drain_wait -= delta
		if _drain_wait <= 0.0:
			_drain_wait = 0.12
			_drain_at = water.nearest_drain(Vector2(at.x, at.z))
		if _drain_at.is_finite():
			target = sqrt(rain) * (1.0 - smoothstep(1.0, 12.0, at.distance_to(_drain_at)))
			if inside:
				target *= 0.09
	else:
		_drain_wait = 0.0
	_drain_gain = lerpf(_drain_gain, target, 1.0 - exp(-10.0 * delta))
	if _drain_gain < 0.001:
		_drain_gain = 0.0
		if _drain.playing:
			_drain.stop()
		return
	if _drain.stream == null:
		return
	_drain.volume_db = _drain_db + linear_to_db(_drain_gain)
	if not _drain.playing:
		_drain.play()


func stop_gutter() -> void:
	_drain_gain = 0.0
	_drain_wait = 0.0
	if _drain != null:
		_drain.stop()


func _shot(name: String, gain_db := 0.0, bus := BUS) -> void:
	if _running and _sound.bank.events.has(PREFIX + name):
		_shot_echoes = bus == BUS
		_shot_db = gain_db
		_sound.play(PREFIX + name, gain_db - CAR_FALL_DB * _away, bus)
		_shot_echoes = false


## The door `which` stands `open`, 0 to 1, and sounds like `name` ("door_car", "shutter"): it is heard as
## it opens and as it falls to, whether the engine runs or not. A shutter rolls all the way down, so it is
## heard from the start.
func door(which: String, name: String, open: float) -> void:
	var before: float = _doors.get(which, 0.0)
	if open == before:
		return
	_doors[which] = open
	if before <= 0.0:
		_door_shot(name + "_open")
	elif name == "shutter":
		if before >= 1.0:
			_door_shot(name + "_close")
	elif open <= SHUT_AT and before > SHUT_AT:
		_door_shot(name + "_close")


## Every door is shut without a sound, as when another vehicle takes its place.
func forget_doors() -> void:
	_doors.clear()


func _door_shot(name: String) -> void:
	if _sound != null and _sound.bank.events.has(PREFIX + name):
		_sound.play(PREFIX + name, -CAR_FALL_DB * _away, BUS)


# The echo of a knock that has just started: the same recording on the echo's bus.
func _on_event_played(id: String, file: String) -> void:
	if not _shot_echoes:
		return
	var player: AudioStreamPlayer = _echo_shots.pop_front()
	_echo_shots.append(player)
	player.stream = _sound.variant_stream(id, file)
	player.volume_db = _sound.bank.events[id].settings.volume_db + _shot_db - ECHO_FALL_DB * _away
	player.play()


func _hear_from(delta: float, reach: float) -> void:
	_away = lerpf(_away, log(maxf(reach, NEAREST)) / log(10.0), 1.0 - exp(-8.0 * delta))


# A few rays a frame to the walls round the car, the trees near it and what is overhead, turned into
# the echo: walls answer from their own side, trees with a diffuse dull tail, a tunnel with a long one.
# `share` is how much of the walls is heard.
func _look_round(delta: float, from: Vector3, heading: float, simulation: Node, obstacles: DriveObstacles, share: float) -> void:
	var at := Vector2(from.x, from.z)
	var right := Vector2(cos(heading), -sin(heading))
	for i in RAYS_A_FRAME:
		_ray = (_ray + 1) % RAYS
		var way := Vector2.from_angle(TAU * _ray / RAYS)
		var far := obstacles.wall_distance(at, way, ECHO_M)
		_walls[_ray] = (1.0 - far / ECHO_M) * share
		_home[_ray] = _walls[_ray] * float(obstacles.is_home_wall(at, way, far))
	_ground_elapsed += delta
	if _ground_elapsed >= GROUND_INTERVAL_S:
		_ground_elapsed = 0.0
		_covered = simulation.get_world_surface_height(at) > from.y + DriveGround.STEP_UP_M
		_water_target = 0.0
		for side in range(-1, 2, 2):
			var surface: float = simulation.get_camera_water_surface_at(at + right * 15.0 * side)
			if is_finite(surface):
				_water_target += 0.5 * (1.0 - smoothstep(4.0, 25.0, absf(surface - from.y)))
	var left_wall := 0.0
	var right_wall := 0.0
	var walls := 0.0
	var homes := 0.0
	for i in RAYS:
		var side := Vector2.from_angle(TAU * i / RAYS).dot(right)
		walls += _walls[i] / RAYS
		homes += _home[i] / RAYS
		if side > 0.4:
			right_wall = maxf(right_wall, _walls[i])
		elif side < -0.4:
			left_wall = maxf(left_wall, _walls[i])
	var trees := obstacles.trees_near(at) * share
	var now := Vector4(left_wall, right_wall, minf(walls * 2.0, 1.0), trees)
	var blend := 1.0 - exp(-4.0 * delta)
	_open = _open.lerp(now, blend)
	_tunnel = lerpf(_tunnel, float(_covered), blend)
	_water = lerpf(_water, _water_target, blend)
	_homely = lerpf(_homely, homes / walls if walls > 0.0 else 0.0, blend)
	var level := ECHO_LEVEL * lerpf(1.0, HOME_ECHO, _homely)
	_dull.cutoff_hz = HARD_ECHO_HZ * pow(HOME_ECHO_HZ / HARD_ECHO_HZ, _homely)
	_delay.tap1_level_db = linear_to_db(0.0001 + level * pow(_open.x, ECHO_FALL))
	_delay.tap2_level_db = linear_to_db(0.0001 + level * pow(_open.y, ECHO_FALL))
	# Only walls have distinct early returns. The open lake has a little bright wash.
	var street := _open.z
	var wood := sqrt(_open.w) * (1.0 - street)
	var wet := 0.015 + 0.34 * street * lerpf(1.0, HOME_REVERB, _homely)
	wet += 0.49 * wood + 0.13 * _water * (1.0 - street - wood)
	_reverb.wet = lerpf(wet, 0.61, _tunnel)
	_reverb.room_size = lerpf(0.28 + 0.18 * street + 0.26 * wood, 0.74, _tunnel)
	_reverb.damping = lerpf(0.32 + 0.39 * street * _homely + 0.56 * wood, 0.48, _tunnel)


func _player(bus: String) -> AudioStreamPlayer:
	var player := AudioStreamPlayer.new()
	player.bus = bus
	add_child(player)
	return player


# A bus of this name without effects. A bus can only send to one before it.
func _clean_bus(name: String, send: String) -> int:
	var index := AudioServer.get_bus_index(name)
	if index < 0:
		index = AudioServer.bus_count
		AudioServer.add_bus(index)
		AudioServer.set_bus_name(index, name)
		AudioServer.set_bus_send(index, send)
	while AudioServer.get_bus_effect_count(index) > 0:
		AudioServer.remove_bus_effect(index, 0)
	return index


# The car's bus under World, so the World volume covers it, and the echo's into the car's reverb.
func _make_bus() -> void:
	var index := _clean_bus(BUS, "World")
	var echo := _clean_bus(ECHO_BUS, BUS)
	_delay = AudioEffectDelay.new()
	# The echo alone: the car itself plays on its own bus.
	_delay.dry = 0.0
	_delay.tap1_delay_ms = LEFT_ECHO_MS
	_delay.tap1_pan = -0.85
	_delay.tap1_level_db = -80.0
	_delay.tap2_delay_ms = RIGHT_ECHO_MS
	_delay.tap2_pan = 0.85
	_delay.tap2_level_db = -80.0
	_reverb = AudioEffectReverb.new()
	_reverb.dry = 1.0
	_reverb.wet = 0.0
	_reverb.hipass = 0.15
	_reverb.predelay_msec = 25.0
	_reverb.predelay_feedback = 0.0
	_dull = AudioEffectLowPassFilter.new()
	_dull.cutoff_hz = HARD_ECHO_HZ
	_dull.db = AudioEffectFilter.FILTER_12DB
	AudioServer.add_bus_effect(echo, _delay)
	AudioServer.add_bus_effect(echo, _dull)
	AudioServer.add_bus_effect(index, _reverb)


func _load_drain() -> void:
	_drain.stream = _sound.loop_stream(DRAIN)
	if _drain.stream != null:
		var settings: Dictionary = _sound.bank.events[DRAIN].settings
		_drain.bus = settings.bus
		_drain_db = settings.volume_db


func _on_bank_reloaded(changed: PackedStringArray) -> void:
	if DRAIN in changed:
		stop_gutter()
		_load_drain()
	for id in changed:
		if id.begins_with(PREFIX):
			_load()
			return


func _load() -> void:
	for loop in _all:
		loop.player.queue_free()
		loop.echo.queue_free()
	_all.clear()
	_beds.clear()
	_engines.clear()
	for id: String in _sound.bank.ids():
		if not id.begins_with(PREFIX) or not _sound.bank.events[id].settings.loop:
			continue
		var parts := id.trim_prefix(PREFIX).split(".")
		var loop := Loop.new()
		_all.append(loop)
		loop.player = _player(BUS)
		loop.player.stream = _sound.loop_stream(id)
		loop.echo = _player(ECHO_BUS)
		loop.echo.stream = loop.player.stream
		loop.fall_db = FALLS_DB.get(parts[0], CAR_FALL_DB)
		if parts[0] in HORNS:
			loop.rate = HORN_RATE
		loop.base_db = _sound.bank.events[id].settings.volume_db
		if parts.size() == 2 and parts[1].is_valid_int():
			loop.rpm = float(parts[1])
			loop.rate = 28.0
			_engines.get_or_add(parts[0], []).append(loop)
		else:
			_beds[parts[0]] = loop
	for name in _engines:
		_engines[name].sort_custom(func(a: Loop, b: Loop) -> bool: return a.rpm < b.rpm)
	for name in BEDS:
		if not _beds.has(name):
			MetrumDebug.log("events", "sound: %s%s is missing, so the driven vehicle does without it" % [PREFIX, name])
