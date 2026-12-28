# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode (docs/vehicles.md "Drive mode"): Tools > Drive, a click on a road puts a car there,
## and the player drives it from behind until Esc. Tools > Walk puts a person where the click falls
## (on_foot.gd), Tools > Fly a helicopter (flying.gd). A view only, which no save holds; the traffic is
## told where the car is and waits for it or passes it, but the car itself drives through traffic. Deep water, the
## world's edge and what `drive_obstacles.gd` reads stop it.
##
## Gamepad: the bottom button or right trigger accelerates, the left button or left trigger brakes
## and then reverses, the left stick steers, the right shoulder is the handbrake, the right stick
## looks round, a press on it looks back, left and right on the pad are the indicators, up and down
## the camera's distance, the top button opens the car menu, Start leaves. In the menu the pad or
## left stick moves and the bottom, right or top button closes it. The right button stops the car and
## gets out of it, or in beside it; with a passenger aboard it lets them out first. On foot the left
## stick walks, the right stick turns the view, the bottom button jogs and a police officer puts an arm up with
## the left stick pressed. The e-scooter (scooter.gd) is steered as the car is, by whoever is on foot. In
## the air the left stick
## flies ahead, back and turns, the bottom button or right trigger climbs, the left button or left
## trigger descends and the shoulders slide aside; landed, the right button gets out.
## Keyboard and mouse: W/S/A/D or the arrows, Space the handbrake, C the car menu, Q/E the
## indicators, F gets out and in, the wheel the distance, a middle-button drag looks round, Esc
## leaves. On foot W/S/A/D walk, the mouse turns the view and Shift jogs. In the air W/S/A/D fly,
## Q/E slide aside, Space climbs and Shift descends. Comma and
## period keep the simulation's speed controls.
##
## Handling is two axles with tyres, made easy. The car has a heading and a direction of travel; the
## angle between them is the slip. Each axle's tyres push it aside by how far they slip, up to what the
## ground holds, less on gravel, and the car's weight takes a moment to turn. The rear lets go for the
## handbrake, a lifted foot or a swing, the accelerator holds the slide, and the front wheels steer
## against it by themselves in part.
##
## The camera stays the game's CameraNode, so the terrain, road and vegetation streaming follow the
## drive; its own ground clearance is off meanwhile, because it would snap to every kerb.
##
## Rust methods called: get_vehicle_catalogue(), intersect_world_surface(), hover_world_surface(),
## get_world_surface_height(), get_camera_water_surface_at(), get_hovered_edge(),
## get_edge_geometry_3d(), get_edge_width(), get_terrain_world_size(), set_player_vehicle(),
## clear_player_vehicle(), set_player_scene(), get_driver_held_up(), set_player_collects_garbage()
extends Node3D

const VehicleResources := preload("res://scripts/renderers/vehicle_resources.gd")
const VehicleHeadlights := preload("res://scripts/renderers/vehicle_headlights.gd")
const VehicleLamps := preload("res://scripts/renderers/vehicle_lamps.gd")
const SceneLighting := preload("res://scripts/core/scene_lighting.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const CarMenu := preload("res://scripts/ui/car_menu.gd")
const TaxiHud := preload("res://scripts/ui/taxi_hud.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const GrassTracks := preload("res://scripts/tools/grass_tracks.gd")
const UnderstoryFloor := preload("res://scripts/renderers/understory_floor.gd")
const StickLook := preload("res://scripts/tools/stick_look.gd")
const Flying := preload("res://scripts/tools/flying.gd")
const HelicopterBody := preload("res://scripts/tools/helicopter_body.gd")
const HelicopterModel := preload("res://scripts/tools/helicopter_model.gd")
const Scooter := preload("res://scripts/tools/scooter.gd")
const WaterScooter := preload("res://scripts/tools/water_scooter.gd")
const CityPeople := preload("res://scripts/tools/city_people.gd")
const CityCars := preload("res://scripts/tools/city_cars.gd")
const OnFoot := preload("res://scripts/tools/on_foot.gd")
const DriveTip := preload("res://scripts/tools/drive_tip.gd")
const DriveBody := preload("res://scripts/tools/drive_body.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const TyreMarks := preload("res://scripts/tools/tyre_marks.gd")
const DriveGears := preload("res://scripts/tools/drive_gears.gd")
const DriveGauge := preload("res://scripts/ui/drive_gauge.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const CarDirt := preload("res://scripts/tools/car_dirt.gd")
const CarWash := preload("res://scripts/tools/car_wash.gd")
const StreetSweeper := preload("res://scripts/tools/street_sweeper.gd")
const DriveSounds := preload("res://scripts/audio/drive_sounds.gd")
const ImpatientDrivers := preload("res://scripts/audio/impatient_drivers.gd")
const DriveCrossings := preload("res://scripts/tools/drive_crossings.gd")
const CityGarbage := preload("res://scripts/tools/city_garbage.gd")
const GarbageBins := preload("res://scripts/renderers/garbage_bins.gd")
const HearseFacts := preload("res://scripts/tools/hearse_facts.gd")
const GarbageFacts := preload("res://scripts/tools/garbage_facts.gd")
const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")
const DriverSeat := preload("res://scripts/tools/driver_seat.gd")
const SkyMark := preload("res://scripts/tools/sky_mark.gd")
const DriftMeter := preload("res://scripts/tools/drift_meter.gd")

enum State { OFF, PLACING, DRIVING }
## What the player goes by. WATER is only what a click places: its rider is on FOOT, riding.
enum By { CAR, FOOT, AIR, WATER }

# After the input manager (-300), before the camera settles (-200).
const PROCESS_PRIORITY := -250
# What the traffic leaves free behind the garbage truck (`rear_room` in service_fleet.rs).
const GARBAGE_ROOM_M := 2.5
const HEARSE_ROOM_M := 4.0

# Cars up to CAR_LENGTH_M; a longer vehicle is a truck: slower, lazier, seen from farther back.
const CAR_LENGTH_M := 6.0
const CAR_TOP_SPEED_MPS := 50.0
const TRUCK_TOP_SPEED_MPS := 25.0
const REVERSE_SPEED_MPS := 9.0
# A street sweeper's, driving and with its brushes down.
const SWEEPER_TOP_SPEED_MPS := 11.0
const SWEEPING_SPEED_MPS := 4.0

const CAR_ACCELERATION := 8.5
const TRUCK_ACCELERATION := 2.4
const CAR_BRAKING := 15.5
const TRUCK_BRAKING := 8.0
# The sideways grip on a dry road, m/s2, of the front tyres.
const CAR_GRIP := 27.0
const TRUCK_GRIP := 8.5
# What each ground leaves of the grip, of the brakes and of the pull, the slip angle, radians, at which its
# tyres hold most, the rear tyres' grip against the front ones' and how much of that a hard pull takes:
# loose ground lets go early and gently, the rear first; a road late. The last is how far the car is steered
# as a rally car (LOOSE_*).
const ON_ROAD: Array[float] = [1.0, 1.0, 1.0, 0.13, 1.03, 0.22, 0.0]
const ON_LOOSE: Array[float] = [0.8, 0.6, 0.8, 0.15, 0.9, 0.3, 1.0]
const ON_SOFT: Array[float] = [0.52, 0.6, 0.75, 0.2, 0.92, 0.3, 0.0]
# What is left of the grip far past its peak.
const SLIDING_GRIP := 0.86
const ROLLING_DRAG := 1.1
# The speed a car keeps on soft ground, m/s (get_drive_ground); what is not here is as good as road.
const GROUND_SPEED_MPS: Dictionary[String, float] = {
	"verge": 27.0, "kept_lawn": 27.0, "lawn": 25.0, "yard": 25.0, "meadow": 10.0, "beach": 9.0, "clearcut": 5.0,
	"mesic_forest": 3.0, "herb_rich_forest": 2.7, "dry_heath_forest": 3.3, "rocky_forest": 3.0,
	"esker": 3.3, "lakeshore": 4.0, "spruce_mire": 2.2, "pine_mire": 2.2, "open_mire": 2.2, "water": 2.2}
const TRUCK_ON_SOFT := 0.7
# How fast the wheels sink in or come free, and how hard soft ground brakes a faster car.
const GROUND_RATE := 5.0
const GROUND_DRAG := 1.1
# A car deeper than this in another was not driven into it: it came through a waiting one.
const CAR_DEEPEST_M := 0.9
# The tightest bend, at low speed.
const CAR_TURN_RADIUS := 4.5
const TRUCK_TURN_RADIUS := 9.0
# The turn the sounds and the bend's drag take for a hard one, rad/s.
const MAX_TURN_RATE := 1.9
# What a full-lock bend costs, 1/s.
const BEND_DRAG := 0.12
const MAX_STEER := 0.6
const STEER_RATE := 7.0
# The car's weight about its middle against its wheel base (1 for all of it at the axles), and the swing
# the tyres' own damping takes out, 1/s.
const CAR_TURN_WEIGHT := 1.25
const TRUCK_TURN_WEIGHT := 1.6
const TURN_DAMPING := 1.5
# How far the front wheels turn for the stick at speed: past the slip they hold most at, by this much,
# and how fast they go there and back, rad/s.
const PAST_PEAK := 1.35
const TURN_IN_RATE := 1.9
const TURN_BACK_RATE := 3.4
# The share of the slide the front wheels steer against by themselves, and what of that is left with the
# stick held into the slide.
const COUNTER_STEER := 0.85
const HELD_COUNTER := 0.45
# In a slide the stick, with the accelerator down, aims at a slip angle up to this, radians; the car goes
# there at the first rate and its turn follows at the second, 1/s, so it neither spins nor snaps back.
const AIMED_SLIP := 0.62
const AIM_RATE := 2.6
const AIM_FOLLOWS := 6.0
# On loose ground a car turns in by its tyres as on a road, and the more stick and accelerator from
# LOOSE_GIVES, m/s, on, the more the tail comes round with it: its weight swings towards the slip angle
# the stick aims at, no faster than LOOSE_SWING, rad/s2. The handbrake throws the tail round, farther and
# harder, and what it threw stays when it is let go. A tyre digs in as it slides and holds more than at its
# peak, so a slide pulls the car round the bend.
const LOOSE_SLIP := 0.5
const LOOSE_LIFTED := 0.3
const LOOSE_GIVES := Vector2(7.0, 14.0)
const LOOSE_AIM_RATE := 2.3
const LOOSE_SWING := 5.5
# How fast a slide opens under the accelerator, rad/s; it closes and swings over faster.
const LOOSE_OPENS := 0.45
const LOOSE_HAND_SLIP := 1.2
const LOOSE_HAND_SWING := 8.0
const LOOSE_HAND_OPENS := 1.5
const LOOSE_HAND_GRIP := 0.35
const LOOSE_TURN_IN_RATE := 2.6
const LOOSE_SLIDING_GRIP := 1.17
# The grip the accelerator keeps from the rear tyres while they slide: it holds a slide.
const PULL_HOLDS := 0.22
# The weight on the front tyres with the brake down and on the rear ones with the accelerator down.
const WEIGHT_FORWARD := 0.13
const WEIGHT_BACK := 0.05
# What the handbrake leaves of the rear tyres' grip.
const HANDBRAKE_GRIP := 0.2
# From this slip angle past the tyres' best on, as a share of it, the car slides.
const SLIDES_FROM := 1.25
const DRIFT_MIN_SPEED := 6.0
# Under the first speed the car goes where its wheels point; from the second on the tyres decide, m/s.
const TYRES_MPS := Vector2(2.5, 7.0)
# How fast the tyres are heard and seen to let go and bite again, 1/s.
const SLIDE_RATE := 9.0
const BITE_RATE := 2.8
const HANDBRAKE_BRAKING := 4.0
# The share of its weight a slope pulls the car down with.
const HILL := 0.6
# A bank an axle runs up, as a ditch's far side: its rise over this many metres of the way, from this slope on
# (a kerb stays below it), and the share of the speed it takes for each metre and each unit of slope over that.
const BANK_M := 0.35
const BANK_FROM := 0.42
const BANK_COST := 3.0
const BANK_REST_S := 0.25
# Ground farther than this under the car is not under its wheels.
const BANK_BELOW_M := 1.0
# How fast the camera goes over to watch the car being washed, 1/s, and its view there.
const WATCH_RATE := 2.2
const WATCH_DEG := 66.0
# The handbrake pulled in a straight line locks the wheels: it stops the car, short of the brake.
const HANDBRAKE_STOPPING := 11.0
# The brake stood on locks the tyres: from this much pedal and this speed, m/s, so many times a
# second, and how hard they then slide. A dab stays below it.
const LOCK_PEDAL := 0.8
const LOCK_SPEED := 7.0
const LOCK_RATE := 7.0
const LOCK_SKID := 0.8
# What it does to the body and the view: a deeper dive, radians, and the camera carried on towards
# the car, a share of its distance, at this rate, 1/s.
const LOCK_DIVE := 0.024
const LOCK_SURGE := 0.14
const SURGE_RATE := 6.0
const DRIFT_DRAG := 0.34
# The body on its springs: how fast they swing, rad/s, how much is damped, how far the body squats
# and leans for each m/s² and how far at most, radians and metres.
const CAR_SPRING := 7.6
const TRUCK_SPRING := 6.0
const SPRING_DAMPING := 0.28
const SQUAT := 0.0042
const BODY_ROLL := 0.095
const BODY_ROLL_MPS2 := 20.0
const SPRING_TRAVEL_M := 0.11
const SPRING_TILT := 0.11
# How far an end of the body may come down on its springs.
const LOWEST_M := 0.17
# Over a crest the car flies on as it climbed: its climb is taken over this time, so a kerb throws no one,
# and the wheels reach this far down for the ground before they leave it. In the air they hang.
const CLIMB_S := 0.12
const REACH_M := 0.06
const FLIES_FROM_MPS := 6.0
const HANG_M := 0.07
# In the air the nose follows the flight this slowly, 1/s; a landing's speed as the body's.
const NOSE_RATE := 1.2
const LANDS := 0.55
# A landing this hard is heard and felt, m/s.
const LANDS_HARD_MPS := 0.8
# A crash: the share of the speed into a wall that comes back, and the scrape along it, 1/s.
const BOUNCE := 0.25
# A hedge gives way and takes the speed instead.
const HEDGE_BOUNCE := 0.08
const SCRAPE_DRAG := 0.8
const SCRAPE_TURN_RATE := 5.0
# Half the helicopter's width and length on the ground, how far its middle is behind the cabin's, and
# half the width kept clear of traffic while it is flown.
const HELI_HALF_M := Vector2(1.5, 6.2)
const HELI_TAIL_M := 1.6
const HELI_CLEAR_M := 3.5
# Half the room a person takes on the road, and how far the medics' way is kept free at most.
const PERSON_M := 0.6
const MEDICS_WAY_M := 45.0
# Seconds between looks at the water plants under the water scooter.
const BEDS_EVERY_S := 0.1
# Half the width and length the scooter and its rider part the grass over, and the track they leave.
const SCOOTER_IN_GRASS_M := Vector2(0.25, 0.6)
const SCOOTER_TRACK_M := 0.3
# What a knocked-over sign costs.
const SIGN_SPEED_LOSS := 0.06
# A hedge run into sways: how far for each m/s, at most, how fast (rad/s) and how it dies, 1/s.
const HEDGE_SWAY_M := 0.045
const HEDGE_MOST_M := 0.42
const HEDGE_SWAY_RATE := 21.0
const HEDGE_SWAY_FADE := 2.6
# Slower than this the city's people take the car for a parked one.
const STANDS_MPS := 0.4
const DYNAMICS_STEP := 1.0 / 120.0
# The farthest the car moves between two looks at what it hits.
const MOVE_M := 0.6
# The slip from which a sliding tyre marks the road, and a mark's width.
const MARK_SLIP := 0.12
# A knock at this speed into something solid loses the drift.
const SPOILING_MPS := 2.0
# The controller shakes from a knock this fast, fully at the other.
const SHAKE_FROM_MPS := 1.5
const SHAKE_FULL_MPS := 16.0
const MARK_WIDTH_M := 0.22
# A groove in sand with its pushed-up rims.
const GROOVE_WIDTH_M := 0.42
# In a gravel road: narrower, and faint until the tyres slide.
const GRAVEL_WIDTH_M := 0.32
const GRAVEL_ROLLED := 0.35
const STICK_DEADZONE := 0.15
# The right stick held all the way looks this far aside and down, and how far up the view of a
# vehicle goes at all: only someone on foot looks at the sky.
const STICK_LOOK := Vector2(1.9, 0.5)
const MOST_LOOK_UP := 0.1
# How long what a passenger says stays at the bottom.
# How long the simulation is asked before the player sets out from the city's phone.
const ASK_CITY_MS := 3000
const SAID_S := 7.0
# Held down this long over a place that takes no landing, the player is told why.
const HELD_DOWN_S := 0.4
# The helicopter's paint for flights from the hospital, among HelicopterModel.PAINTS.
const MEDICAL := 3
# Leaves lie in the city view when its camera is nearer than this, and under a helicopter lower than it.
const LITTER_FROM_M := 110.0
# A common USB pad (2563:0575, "PS3/PC Gamepad") that the engine doesn't know on macOS. It is read
# directly only with SDL_JOYSTICK_MFI=0; Apple's controller layer hides its identity.
const PS3_PC_PAD := "030033dd632500007505000000020000,PS3/PC Gamepad,a:b1,b:b2,x:b0,y:b3," \
		+ "leftshoulder:b4,rightshoulder:b5,lefttrigger:b6,righttrigger:b7,back:b8,start:b9," \
		+ "leftstick:b10,rightstick:b11,guide:b12,dpup:h0.1,dpright:h0.2,dpdown:h0.4,dpleft:h0.8," \
		+ "leftx:a0,lefty:a1,rightx:a2,righty:a3,platform:Mac OS X,"
const GRAVITY := 9.81
const STEP_UP_M := DriveGround.STEP_UP_M
const DEEP_WATER_M := 0.5
# The car's floor over the ground.
const FLOOR_CLEAR_M := 0.12
# How fast the body settles on the ground under its wheels, and the camera behind the car, 1/s.
const SETTLE_RATE := 14.0
const CAMERA_TURN_RATE := 4.5
const CAMERA_HEIGHT_RATE := 6.0

# The camera aims at this share of the vehicle's height, from this many lengths behind.
const AIM_HEIGHT := 0.9
const CAMERA_LENGTHS := 2.1
const CAMERA_PITCH := -0.2
const HIGHEST_PITCH := -0.1
const CAMERA_CLEARANCE_M := 0.7
# The vertical view angle of a car at rest, the degrees speed adds at the most, the speed that adds
# them all, and how fast the view follows, 1/s. It grows with the square of the speed, as in Unity's
# Boat Attack: little in town, most of it past 100 km/h.
const VIEW_DEG := 60.0
const WIDE_DEG := 30.0
const WIDE_AT_MPS := 45.0
const WIDE_RATE := 2.5
const NEAR_M := 3.5
# Getting out: the room beside the car, and how near its side someone on foot gets in.
const DOOR_M := 0.5
const GET_IN_M := 1.6
# How far the view draws back from the scooter at its top speed.
const SCOOTER_REACH_M := 1.0
# And onto one afloat, from the shore.
const WADING_REACH_M := 5.0
const SWIMMING_REACH_M := 1.6
# How far from the player the water scooter is put in.
const WATER_NEAR_M := 120.0
const HOP_TRIGGER := 0.3
const SCOOTER_BACK := Vector2(1.1, 1.5)
const SAILING_BACK := Vector2(1.5, 2.1)
const VIEW_EASE_S := 0.7
# The view turned by the mouse, radians a pixel.
const MOUSE_LOOK := 0.0026
const FAR_M := 40.0

# The driven car's tail lights are real lights, unlike the traffic's glow drawn over the road
# (vehicle_headlight_beam.gdshader), whose light starts at a hard line under the lamps. Energy with
# the lamps on and the gain on the brakes; the lamps take TAIL_RISE_S to follow the pedal.
const TAIL_COLOR := Color(1.0, 0.07, 0.03)
const TAIL_ENERGY := 0.45
const TAIL_BRAKE_GAIN := 2.6
const TAIL_RISE_S := 0.08
const TAIL_RANGE_M := 11.0
const TAIL_DECAY := 1.4
const TAIL_ANGLE_DEG := 88.0
const TAIL_ANGLE_ATTENUATION := 0.4
const TAIL_DIP_DEG := 8.0
const TAIL_HALO_SCALE := 4.0
# An ambulance's blue lights on the street round it, in step with the lenses (BEACON_RATE and
# beacon_flash in vehicle_body.gdshader).
const BEACON_COLOR := Color(0.12, 0.3, 1.0)
const BEACON_ENERGY := 5.0
const BEACON_RANGE_M := 26.0
const BEACON_RATE := 1.5

# INSTANCE_CUSTOM.z (vehicle_body.gdshader).
const LIGHTS_ON := 1
const BRAKE := 2
const INDICATOR_LEFT := 4
const INDICATOR_RIGHT := 8
const REVERSE := 16
const BEACON := 64
const DRIVEN := 512

var simulation_node: Node
var input_manager: Node
var state := State.OFF
var by := By.CAR

var speed := 0.0
var heading := 0.0
var steer := 0.0
# Where the car moves, how fast it turns (rad/s) and how far its tyres have let go (0 to 1).
var travel := 0.0
var yaw_rate := 0.0
var slide := 0.0
var car_position := Vector3.ZERO

var _resources := VehicleResources.new()
# Moved by its instance's transform and not the node's. The engine forgets where a moved node stood in
# the last frame when anything drawn is freed in this one, and a temporal upscaler then smears it.
var _car: MultiMeshInstance3D
# Where the car is, with its lamps.
var _car_place: Node3D
var _light: SpotLight3D
# The left and right tail lights, and the halo round their lenses.
var _tails: Array[SpotLight3D] = []
var _glow: ShaderMaterial
var _beacons: Array[OmniLight3D] = []
var _has_beacon := false
var _siren_on := true
var _has_brushes := false
# Made with the first city shown, and kept: it knows what is swept.
var _sweeper: StreetSweeper
# The garbage truck is driven; and the bins of the city, drawn whether anyone drives or not.
var _has_lifter := false
var _is_hearse := false
# What the simulation was last told: the player collects the garbage.
var _collects := false
var _waiting: ImpatientDrivers
var _bins: GarbageBins
var _city_garbage: CityGarbage
var _tail_level := 1.0
# Length, width and height, and the axles' distances ahead of and behind the car's origin.
var _size := Vector3(4.5, 1.8, 1.45)
var _front_axle := 1.3
var _rear_axle := 1.3
var _wheel_base := 2.6
var _crossings := DriveCrossings.new()
var _small_crossings := DriveCrossings.new()
var _splash := preload("res://scripts/tools/puddle_splash.gd").new()
var _scooter_wheels := PackedVector3Array([Vector3.ZERO, Vector3.ZERO])
var _top_speed := CAR_TOP_SPEED_MPS
var _acceleration := CAR_ACCELERATION
var _brake_rate := CAR_BRAKING
var _grip := CAR_GRIP
var _turn_radius := CAR_TURN_RADIUS
var _track := 1.5
var _wheel_radius := 0.31
var _look := 0
var _built_revision := -1
# The look `_car` holds; `_look` may be picked before it is shown.
var _shown_look := -1
var _paint := 0
var _person := 0
var _indicators := 0
var _menu: CarMenu
var _stick_held := false
var _look_back := false
var _stick_look := false
var _look_ease := StickLook.new()
var _held_down := 0.0
# Shows the hospital's pad while the player chooses where to fly from.
var _pad_mark: SkyMark
var _landing_line: Label
var _said_s := 0.0
var _wait_for_release := false
# The controller last driven with, or -1 on the keyboard.
var _pad := -1
var _roll := 0.0
var _pitch := 0.0
var _lean := 0.0
var _airborne := false
var _tip := DriveTip.new()
var _frame := DriveBody.new()
# How fast it rises in the air and climbed on the ground, and where it would be had it flown on.
var _rise := 0.0
var _climb := 0.0
var _free_y := 0.0
var _free_rise := 0.0
var _braking := false
var _drifting := false
var _drift := DriftMeter.new()
var _handbrake := false
var _dirt := CarDirt.new()
var _wash: CarWash
# How far the camera has gone over to watching the wash, 0 to 1.
var _watching := 0.0
var _lock := 0.0 # how far the brake has locked the tyres, 0 to 1
var _surge := 0.0 # how far the view has followed it
var _turn_weight := CAR_TURN_WEIGHT
# How far the front wheels are turned, radians.
var _front := 0.0
# What the ground leaves of the grip, the brakes and the pull, and its best slip angle.
var _hold: Array[float] = ON_ROAD.duplicate()
# Each axle's height, a little behind it on the way, and how long until a bank is felt again.
var _bank_rest := 0.0
var _axles_were := Vector2.INF
var _axles_at := Vector2.ZERO
# The body's height, pitch and lean on its springs, and how fast each moves.
var _spring := CAR_SPRING
var _body := Vector3.ZERO
var _body_speed := Vector3.ZERO
var _ground_before := Vector3.ZERO
var _marks: TyreMarks
var _grooves: TyreMarks
var _gravel_tracks: TyreMarks
var _grass := GrassTracks.new()
# The water plants under the water scooter and the bottom there, read every BEDS_EVERY_S.
var _beds := Vector2.ZERO
var _bottom := "sand"
var _beds_s := 0.0
# Where the player stood when they chose the water scooter in the menu that is open; infinite otherwise.
var _left_land := Vector3.INF
# What stands in the traffic's way beside the vehicle driven, as set_player_scene takes it.
var _scene := PackedFloat32Array()
var _told_scene := PackedFloat32Array()
var _obstacles := DriveObstacles.new()
# The city's people as they react to the player.
var _people: CityPeople
var _hit_cars: CityCars
# What the car rolls on, and the speed it allows.
var _ground_kind := "road"
var on_gravel := false
var _ground_speed := INF
# The camera's own view angle, given back after the drive.
var _fov_before := 75.0
var _look_yaw := 0.0
var _look_pitch := 0.0
var _camera_yaw := 0.0
var _camera_y := 0.0
var _distance := 7.0
var _view_before := PackedFloat32Array()
var _hidden: Array[Node] = []
var _hud: CanvasLayer
var _gauge: DriveGauge
var _gears := DriveGears.new()
var _sounds: DriveSounds
var _taxi: DriveTaxi
var _foot: OnFoot
# The e-scooter: the player on foot stands on it, or it waits where they stepped off.
var _scooter: Scooter
var _water_scooter: WaterScooter
# The one of the two they ride, or left standing last.
var _mount: Node3D
var _rides := false
var _scooter_waits := false
var _stepping_off := false
var _air: Flying
# The helicopter stands where the player got out of it.
var _heli_waits := false
# The car stops to let the player out, or stands where they got out.
var _getting_out := false
var _car_waits := false
var _driver := DriverSeat.new()
# Whether the door is the helicopter's.
var _door_of_air := false
# The view as the player changed what they go by, and how much longer the new one grows out of it.
var _view_from := PackedFloat32Array()
var _view_ease_s := 0.0
# The hedge last run into: where, which way, how far and since when it sways.
var _hedge_at := Vector2.ZERO
var _hedge_push := Vector2.ZERO
var _hedge_time := 0.0


func _ready() -> void:
	_steps = [_catalogue, _build_marks, _build_sounds, _build_taxi,
		_build_foot, _load_people, _load_people, _load_people, _load_people, _build_air, _build_garbage, _build_lights, _build_controls, _fill_menu]
	PerfDebug.place = func() -> String: return "city" if state == State.OFF else By.find_key(by).to_lower()
	add_child(_splash)
	process_priority = PROCESS_PRIORITY
	Input.add_joy_mapping(PS3_PC_PAD, true)
	_siren_on = GameSettings.get_value(GameSettings.SECTION_SOUND, GameSettings.KEY_SIREN, true)
	_dirt.recall()
	set_process(false)
	set_process_input(false)


func _exit_tree() -> void:
	# A script's statics outlive the scene.
	PerfDebug.place = Callable()
	_resources.drain_loads()
	if state == State.DRIVING:
		_dirt.keep()


func is_driving() -> bool:
	return state == State.DRIVING


## Whether the player flies, has a helicopter standing about or is about to place one.
func wants_sky() -> bool:
	return state != State.OFF and (by == By.AIR or _heli_waits)


## Whether the player sits in a vehicle, out of the rain.
func is_inside() -> bool:
	return state != State.OFF and by != By.FOOT


## Waits for the click that places the car or the walker.
func begin(what := By.CAR) -> void:
	if state == State.OFF:
		by = what
		_build()
		_near_pending = true
		_schedule()
		state = State.PLACING
		set_process_input(true)
		Input.set_default_cursor_shape(Input.CURSOR_CROSS)
		var pad := _hospital_pad(_camera().global_position) if by == By.AIR and _camera() != null else Vector3.INF
		if pad.is_finite():
			_pad_mark.show_at(pad, DriveTaxi.PAD_M, 5.0, UIStyle.HUD_ACCENT, true)


## Another city is loaded, with streets of its own.
func forget_city() -> void:
	_obstacles.discard_cuts()
	if _people != null:
		_people.let_go()
		_hit_cars.forget()
	_read_again()
	_loading = true
	if _wash != null:
		_wash.forget_city()
	if _sweeper != null:
		_sweeper.clear()
		_bins.clear()
		_city_garbage.clear()
	if _taxi != null and _taxi.garbage != null:
		_taxi.garbage.clear()
	if _taxi != null:
		_taxi.hearse.forget_city()


## The dirt and leaves on the streets the city view looks at, while nobody drives.
func tend_streets(delta: float) -> void:
	var camera := _camera()
	if camera == null or not simulation_node.has_method("get_edge_geometry_3d"):
		return
	_make_sweeper()
	_leave_bins(false)
	var view := camera.get_view_state()
	_sweeper.follow(delta, Vector3(view[0], view[1], view[2]), view[5] < LITTER_FROM_M, false)
	_city_garbage.advance(delta, camera.global_position)


## Ends placing or driving; the camera goes back to its earlier height over where the car is.
func stop() -> void:
	if state == State.OFF:
		return
	var was_driving := state == State.DRIVING
	state = State.OFF
	_pad_mark.visible = false
	set_process(false)
	set_process_input(false)
	Input.set_default_cursor_shape(Input.CURSOR_ARROW)
	if not was_driving:
		return
	for node in _hidden:
		if is_instance_valid(node):
			node.visible = true
	_hidden.clear()
	simulation_node.clear_player_vehicle()
	simulation_node.set_player_scene(PackedFloat32Array())
	_waiting.calm()
	_rest_sweeper()
	_wash.stop()
	_dirt.keep()
	_said_s = 0.0
	_watching = 0.0
	var here := _here()
	_drop_door()
	_drop_scooter()
	_view_ease_s = 0.0
	_foot.end()
	_air.end()
	_car.visible = false
	_light.visible = false
	_hud.visible = false
	_people.let_go()
	_hit_cars.let_go()
	Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
	SceneLighting.window_spill = true
	_sounds.end()
	_sounds.stop_gutter()
	_grass.lift()
	_taxi.rest(false)
	_taxi.end()
	_hedge_push = Vector2.ZERO
	_sway_hedge(0.0)
	_menu.visible = false
	input_manager._configure_world_camera_policy()
	var camera := _camera()
	if camera != null:
		camera.fov = _fov_before
	if camera != null and _view_before.size() == 7:
		camera.set_view_state(PackedFloat32Array([here.x, here.y, here.z,
			_view_yaw(), _view_before[4], _view_before[5], _view_before[6]]))


func _input(event: InputEvent) -> void:
	if state == State.PLACING:
		_placing_input(event)
	elif state == State.DRIVING:
		_driving_input(event)


func _placing_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and event.keycode == KEY_ESCAPE:
		stop()
		get_viewport().set_input_as_handled()
	elif event is InputEventMouseButton and event.pressed \
			and get_viewport().gui_get_hovered_control() == null:
		if event.button_index == MOUSE_BUTTON_RIGHT:
			stop()
			get_viewport().set_input_as_handled()
		elif event.button_index == MOUSE_BUTTON_LEFT and not event.alt_pressed:
			get_viewport().set_input_as_handled()
			_place(event.position)


func _driving_input(event: InputEvent) -> void:
	if event is InputEventKey:
		_pad = -1
	elif event is InputEventJoypadButton or (event is InputEventJoypadMotion and absf(event.axis_value) > 0.5):
		_pad = event.device
	if event is InputEventKey and not event.pressed:
		return
	if event is InputEventKey and (event.meta_pressed or event.keycode in [KEY_COMMA, KEY_PERIOD]):
		return
	if (_menu.visible or _taxi.phone_open()) and _menu_input(event):
		get_viewport().set_input_as_handled()
		return
	if event is InputEventKey:
		if not event.echo:
			match event.keycode:
				KEY_ESCAPE: stop()
				KEY_C: _open_menu(true)
				KEY_TAB: _open_menu(false)
				KEY_Q when by == By.CAR: _indicate(INDICATOR_LEFT)
				KEY_E when by == By.CAR: _indicate(INDICATOR_RIGHT)
				KEY_F: _step_out_or_in()
				KEY_G when by == By.CAR and _has_beacon: _toggle_siren()
				KEY_H when by == By.FOOT and not _rides: _foot.body.wave()
				KEY_SPACE when by == By.CAR and _has_brushes: _sweeper.lower(not _sweeper.is_down)
	elif event is InputEventJoypadButton:
		if event.button_index == JOY_BUTTON_RIGHT_STICK:
			_look_back = event.pressed
		elif event.pressed:
			match event.button_index:
				JOY_BUTTON_Y: _open_menu(true)
				JOY_BUTTON_LEFT_SHOULDER: _open_menu(false)
				JOY_BUTTON_START: stop()
				JOY_BUTTON_BACK when by == By.CAR and _has_beacon: _toggle_siren()
				JOY_BUTTON_LEFT_STICK when by == By.FOOT and not _rides: _foot.body.wave()
				JOY_BUTTON_RIGHT_SHOULDER when by == By.CAR and _has_brushes: _sweeper.lower(not _sweeper.is_down)
				JOY_BUTTON_B: _step_out_or_in()
				JOY_BUTTON_DPAD_LEFT: _indicate(INDICATOR_LEFT)
				JOY_BUTTON_DPAD_RIGHT: _indicate(INDICATOR_RIGHT)
				JOY_BUTTON_DPAD_UP: _zoom(2.0)
				JOY_BUTTON_DPAD_DOWN: _zoom(-2.0)
	elif event is InputEventMouseButton:
		if event.pressed and event.button_index == MOUSE_BUTTON_WHEEL_UP:
			_zoom(1.0)
		elif event.pressed and event.button_index == MOUSE_BUTTON_WHEEL_DOWN:
			_zoom(-1.0)
		elif _menu.visible and _menu.get_global_rect().has_point(event.position):
			return
		elif _taxi.phone_covers(event.position):
			return
	elif event is InputEventMouseMotion:
		if by == By.FOOT:
			if Input.mouse_mode != Input.MOUSE_MODE_CAPTURED:
				return
			_foot.look_by(-event.relative.x * MOUSE_LOOK, -event.relative.y * MOUSE_LOOK)
		elif event.button_mask & MOUSE_BUTTON_MASK_MIDDLE:
			_look_by(-event.relative.x * 0.004, -event.relative.y * 0.003)
		elif _menu.visible or _taxi.phone_open():
			return
	elif event is InputEventPanGesture:
		_zoom(-event.delta.y)
	elif event is InputEventMagnifyGesture:
		_zoom(log(event.factor) / log(1.2))
	get_viewport().set_input_as_handled()


# The open menu's own keys and buttons; whether `event` was one.
func _menu_input(event: InputEvent) -> bool:
	var on_phone: bool = _taxi.phone_open()
	if event is InputEventJoypadMotion:
		if event.axis != JOY_AXIS_LEFT_X and event.axis != JOY_AXIS_LEFT_Y:
			return false
		# One step a push: the stick must come back before it steps again.
		var x := Input.get_joy_axis(event.device, JOY_AXIS_LEFT_X)
		var y := Input.get_joy_axis(event.device, JOY_AXIS_LEFT_Y)
		if maxf(absf(x), absf(y)) < 0.35:
			_stick_held = false
		elif not _stick_held and maxf(absf(x), absf(y)) > 0.6:
			_stick_held = true
			_menu_step(Vector2i(int(signf(x)), 0) if absf(x) > absf(y) else Vector2i(0, int(signf(y))))
		return true
	if event is InputEventKey:
		match event.keycode:
			KEY_UP, KEY_W: _menu_step(Vector2i.UP)
			KEY_DOWN, KEY_S: _menu_step(Vector2i.DOWN)
			KEY_LEFT, KEY_A: _menu_step(Vector2i.LEFT)
			KEY_RIGHT, KEY_D: _menu_step(Vector2i.RIGHT)
			KEY_ENTER, KEY_KP_ENTER when on_phone:
				if not event.echo:
					_taxi.phone_press()
			KEY_TAB, KEY_ESCAPE when on_phone:
				if not event.echo:
					_taxi.toggle_phone()
			KEY_C, KEY_ESCAPE, KEY_ENTER, KEY_KP_ENTER when not on_phone: _menu.visible = event.echo
			_: return false
		return true
	if event is InputEventJoypadButton and event.pressed:
		match event.button_index:
			JOY_BUTTON_DPAD_UP: _menu_step(Vector2i.UP)
			JOY_BUTTON_DPAD_DOWN: _menu_step(Vector2i.DOWN)
			JOY_BUTTON_DPAD_LEFT: _menu_step(Vector2i.LEFT)
			JOY_BUTTON_DPAD_RIGHT: _menu_step(Vector2i.RIGHT)
			JOY_BUTTON_A when on_phone:
				_taxi.phone_press()
				_wait_for_release = true
			JOY_BUTTON_B, JOY_BUTTON_LEFT_SHOULDER when on_phone: _taxi.toggle_phone()
			JOY_BUTTON_A, JOY_BUTTON_B, JOY_BUTTON_Y when not on_phone:
				_menu.visible = false
				# The closing press must not also be the accelerator.
				_wait_for_release = event.button_index == JOY_BUTTON_A
			_: return false
		return true
	return false


# Opens the car menu or the phone; only one is up at a time.
func _open_menu(cars: bool) -> void:
	if not cars and by == By.FOOT:
		return
	if cars:
		_left_land = Vector3.INF
		_offer_by_place()
		PerfDebug.step(&"drive.menu_open")
		_cars.clear()
		for i in range(_resources.looks.size() - 1, -1, -1):
			if CarMenu.offered(_resources.looks[i]) and not _resources.prepared(i):
				_cars.append(i)
		if not _cars.is_empty():
			_schedule()
	_menu.visible = cars
	if _taxi.phone_open() == cars:
		_taxi.toggle_phone()


func _menu_step(step: Vector2i) -> void:
	if _taxi.phone_open():
		if step.y != 0:
			_taxi.phone_step(step.y)
	elif step.y != 0:
		_menu.move(step.y)
	else:
		_menu.recolour(step.x)


# Turns an indicator on, or off when it is on already.
func _indicate(side: int) -> void:
	_indicators = 0 if _indicators == side else side


func _look_by(yaw: float, pitch: float) -> void:
	_look_yaw = wrapf(_look_yaw + yaw, -PI, PI)
	_look_pitch = clampf(_look_pitch + pitch, -0.9, MOST_LOOK_UP)


## The camera's distance from the car against the one a drive starts with, 1 there.
func camera_reach() -> float:
	return _distance / clampf(_size.x * CAMERA_LENGTHS, NEAR_M, FAR_M)


func _zoom(notches: float) -> void:
	if by == By.FOOT:
		_foot.zoom(notches)
		return
	if by == By.AIR:
		_air.zoom(notches)
		return
	_distance = clampf(_distance / pow(1.15, notches), NEAR_M, FAR_M)


# Puts the car where the view's ray meets a road, in its right-hand lane, facing away from the view.
func _place(mouse: Vector2) -> void:
	var camera := _camera()
	if camera == null:
		return
	var hit = simulation_node.intersect_world_surface(camera.project_ray_origin(mouse),
		camera.project_ray_normal(mouse), true)
	if by == By.FOOT:
		if hit != null and _can_stand(Vector2(hit.x, hit.z), hit.y):
			start_on_foot(hit, camera.get_view_state()[3])
		elif input_manager.undo_notice:
			input_manager.undo_notice.show_line("Click the ground to walk from")
		return
	if by == By.WATER:
		var water := _water_under(camera.project_ray_origin(mouse), camera.project_ray_normal(mouse), hit)
		if water.is_finite():
			start_on_water(water, camera.get_view_state()[3])
		else:
			_say("Click deeper water to ride from")
		return
	if by == By.AIR:
		var spot := _landing_spot(camera.global_position, hit) if hit != null else Vector3.INF
		if spot.is_finite():
			start_flight(spot, camera.get_view_state()[3])
		else:
			_say("Click level open ground to fly from")
		return
	var edge: int = simulation_node.get_hovered_edge(hit.x, hit.z) if hit != null else -1
	if edge < 0:
		if input_manager.undo_notice:
			input_manager.undo_notice.show_line("Click a road to drive from")
		return
	var ahead := -camera.global_basis.z
	start_on_edge(edge, hit, Vector2(ahead.x, ahead.z))


## Starts the drive on road `edge` beside `near`, facing the way along it nearest to `towards`.
func start_on_edge(edge: int, near: Vector3, towards: Vector2) -> void:
	var line: PackedVector3Array = simulation_node.get_edge_geometry_3d(edge)
	var at := near
	var along := towards.normalized()
	var best := INF
	for i in line.size() - 1:
		var on := Geometry3D.get_closest_point_to_segment(near, line[i], line[i + 1])
		var d := Vector2(on.x - near.x, on.z - near.z).length_squared()
		var step := Vector2(line[i + 1].x - line[i].x, line[i + 1].z - line[i].z)
		if d < best and step.length_squared() > 0.0001:
			best = d
			at = on
			along = step.normalized()
	if along.dot(towards) < 0.0:
		along = -along
	var right := Vector2(-along.y, along.x) * minf(float(simulation_node.get_edge_width(edge)) * 0.25, 1.75)
	start(at + Vector3(right.x, 0.0, right.y), atan2(-along.x, -along.y))


## Puts the player in the hearse on the road by the cemetery with the job of `dead` (a row of
## get_waiting_dead()) taken; false when it is the city's hearse that fetches them.
func fetch_dead(dead: Dictionary) -> bool:
	if not _has_ready(HearseFacts.LOOK_ID):
		_say("There is no hearse to drive")
		return false
	var got: int = simulation_node.take_dead(dead["home_key"], dead["cemetery_key"])
	# The simulation may be busy for a few frames.
	var until := Time.get_ticks_msec() + ASK_CITY_MS
	while got < 0 and Time.get_ticks_msec() < until:
		await get_tree().process_frame
		got = simulation_node.take_dead(dead["home_key"], dead["cemetery_key"])
	if got != 1:
		_say("The city's hearse is on its way there already" if got == 0 else "The city is busy, try again")
		return false
	_set_out_in(HearseFacts.LOOK_ID, dead["cemetery"]["stop"], dead["home"]["stop"])
	_taxi.go_for_dead(dead)
	return true


## Puts the player in the garbage truck on the road by the waste station nearest to `bins`, facing
## them; false when there is none to start from.
func collect_garbage(bins: Vector3) -> bool:
	if not _has_ready(GarbageFacts.LOOK_ID):
		_say("There is no garbage truck to drive")
		return false
	var station: Variant = simulation_node.get_nearest_waste_station(bins)
	var until := Time.get_ticks_msec() + ASK_CITY_MS
	while station is bool and Time.get_ticks_msec() < until:
		await get_tree().process_frame
		station = simulation_node.get_nearest_waste_station(bins)
	if station is bool or station.is_empty():
		_say("The city is busy, try again" if station is bool else "The city has no waste station by a street")
		return false
	_set_out_in(GarbageFacts.LOOK_ID, station["stop"], bins)
	return true


func _look_of(id: String) -> int:
	return _resources.looks.find_custom(func(entry: Dictionary) -> bool: return entry["id"] == id)


func _has_ready(id: String) -> bool:
	stop()
	_build()
	return _look_of(id) >= 0 and _camera() != null


# Starts in the vehicle `id` on the road at `at`, facing `towards`.
func _set_out_in(id: String, at: Vector3, towards: Vector3) -> void:
	_look = _look_of(id)
	_paint = 0
	start_on_edge(simulation_node.get_hovered_edge(at.x, at.z), at, Vector2(towards.x - at.x, towards.z - at.z))
	_fill_menu()


## Starts the drive at `at`, facing `yaw` (0 is -Z, left turns positive).
func start(at: Vector3, yaw: float) -> void:
	if not _enter(at):
		return
	by = By.CAR
	_foot.end()
	_air.end()
	_getting_out = false
	_taxi.rest(false)
	_taxi.end()
	_open_for_jobs()
	_set_car(at, yaw)
	advance(0.0, 0.0, 0.0)


## Starts a walk at `at`, facing `yaw`.
func start_on_foot(at: Vector3, yaw: float) -> void:
	if not _enter(at):
		return
	_taxi.end()
	_air.end()
	car_position = at
	_getting_out = false
	_go_on_foot(at, yaw)


## Starts a ride on the water scooter at `at` on a lake, its nose to `yaw`.
func start_on_water(at: Vector3, yaw: float) -> void:
	start_on_foot(at, yaw)
	if is_driving():
		_step_aboard(at, yaw)


# Where the ray meets a lake that floats the scooter there; else INF. `bed` is where it meets the
# ground, which on a lake lies under the water.
func _water_under(from: Vector3, way: Vector3, bed: Variant) -> Vector3:
	if bed == null or way.y >= 0.0:
		return Vector3.INF
	var level: float = simulation_node.get_camera_water_surface_at(Vector2(bed.x, bed.z))
	if is_nan(level):
		return Vector3.INF
	var at := from + way * ((level - from.y) / way.y)
	var place := Vector2(at.x, at.z)
	return at if WaterScooter.floats_at(simulation_node, place) and WaterScooter.floats_at(simulation_node, place, PI * 0.5) \
		else Vector3.INF


## Starts a flight at `at` on the ground or a roof, nose to `yaw`.
func start_flight(at: Vector3, yaw: float) -> void:
	if not _enter(at):
		return
	_taxi.end()
	_foot.end()
	_getting_out = false
	_go_flying(at, yaw)


func _open_for_jobs() -> void:
	_taxi.obstacles = _obstacles
	_serve()
	_taxi.begin(_hud)


# The jobs are those of what the player goes by.
func _serve() -> void:
	_taxi.serve(DriveTaxi.Work.HELICOPTER if by == By.AIR
		else DriveTaxi.Work.YARDS if _has_brushes
		else DriveTaxi.Work.GARBAGE if _has_lifter
		else DriveTaxi.Work.HEARSE if _is_hearse
		else DriveTaxi.Work.AMBULANCE if _has_beacon else DriveTaxi.Work.TAXI)


# Takes the jobs up again, from the car or the helicopter.
func _work_again() -> void:
	_taxi.rest(false)
	if _taxi.state == DriveTaxi.State.OFF:
		_open_for_jobs()
	else:
		_serve()


# Takes the camera and the screen from the city; false without a camera.
func _enter(at: Vector3) -> bool:
	PerfDebug.step(&"drive.enter")
	var camera := _camera()
	if camera == null:
		return false
	input_manager._cancel_active_tool()
	if input_manager.building_inspector:
		input_manager.building_inspector.close_window()
	if input_manager.agent_inspector:
		input_manager.agent_inspector.end_inspection()
	Input.set_default_cursor_shape(Input.CURSOR_ARROW)
	_build()
	if state != State.DRIVING:
		_fov_before = camera.fov
	_view_before = camera.get_view_state()
	_drop_door()
	_drop_scooter()
	_view_ease_s = 0.0
	_car_waits = false
	_heli_waits = false
	_leave_standing()
	_near_pending = false
	PerfDebug.step(&"drive.obstacles")
	_obstacles.begin(simulation_node, get_tree(), Vector2(at.x, at.z))
	state = State.DRIVING
	_pad_mark.visible = false
	camera.cancel_motion()
	# The player may look up; _configure_world_camera_policy() takes it back.
	camera.terrain_clearance_enabled = false
	camera.set_debug_under_terrain_enabled(true)
	camera.set_distance_bounds(OnFoot.CLOSEST_M, input_manager.WORLD_CAMERA_MAX_DISTANCE_M)
	# The city's windows and warnings.
	for path in ["../MainUI", "../TopMenu", "../GridlockDisplay", "../StrandedDisplay"]:
		var node := input_manager.get_node_or_null(path)
		if node != null and node.visible:
			node.visible = false
			_hidden.append(node)
	_hud.visible = true
	_landing_line.visible = false
	_wait_for_release = false
	set_process_input(true)
	set_process(true)
	return true


# Puts the car at `at` with its engine running.
func _set_car(at: Vector3, yaw: float) -> void:
	PerfDebug.step(&"drive.place")
	_show_car(_look, _paint)
	_car_waits = false
	_leave_standing()
	speed = 0.0
	steer = 0.0
	heading = yaw
	travel = yaw
	yaw_rate = 0.0
	slide = 0.0
	_drifting = false
	_drift.spoil()
	_front = 0.0
	_axles_were = Vector2.INF
	_marks.lift()
	_grooves.lift()
	_gravel_tracks.lift()
	_grass.lift()
	_gears.reset()
	SceneLighting.window_spill = false
	_sounds.begin()
	_airborne = false
	_tip.reset()
	_frame.reset()
	_climb = 0.0
	_free_y = -INF
	_lock = 0.0
	_surge = 0.0
	_ground_speed = _top_speed
	_look_yaw = 0.0
	_look_pitch = 0.0
	_look_back = false
	_stick_look = false
	_look_ease.reset()
	_indicators = 0
	_pitch = 0.0
	_lean = 0.0
	car_position = at
	car_position.y = _ground(Vector2(at.x, at.z), at.y + 0.5)
	_camera_yaw = yaw
	_camera_y = car_position.y
	_car.visible = true
	_gauge.visible = true


# --- Getting out and in ----------------------------------------------------------------------

# Where the player is, whatever they go by.
func _here() -> Vector3:
	match by:
		By.FOOT: return _foot.body.at
		By.AIR: return _air.body.at
	return car_position


func _view_yaw() -> float:
	match by:
		By.FOOT: return _foot.view_yaw
		By.AIR: return _air.view_yaw()
	return _camera_yaw


# For good: the next drive starts the same way.
func _toggle_siren() -> void:
	_siren_on = not _siren_on
	GameSettings.set_value(GameSettings.SECTION_SOUND, GameSettings.KEY_SIREN, _siren_on)
	_say("Siren on" if _siren_on else "Siren off")


func _say(line: String) -> void:
	if input_manager.undo_notice:
		input_manager.undo_notice.show_line(line)


# What a passenger says, at the bottom of the screen for a while.
func _hear(line: String) -> void:
	_landing_line.text = line
	_landing_line.visible = true
	_said_s = SAID_S


# The button beside the accelerator: a passenger out first, then the player, or back in.
func _step_out_or_in() -> void:
	if by == By.CAR and _tip.angle != 0.0:
		return
	if _wash.working:
		return
	if _driver.is_busy():
		if _driver.phase == DriverSeat.Phase.COMING:
			_driver.cancel()
	elif _rides:
		_stepping_off = true
	elif by == By.FOOT:
		if _scooter_waits and _reach_to(_mount.at, _mount.heading, _mount.SIZE_M) \
				< _scooter_reach():
			_step_on_again()
		elif _car_waits and _reach_to(car_position, heading, Vector2(_size.y, _size.x)) < GET_IN_M:
			_go_to_door(false)
		elif _heli_waits and _reach_to(_air.body.at, _air.body.heading, HelicopterModel.CABIN_M) < GET_IN_M:
			_go_to_door(true)
	elif by == By.AIR:
		if _air.body.on_ground:
			if not _taxi.let_out():
				_get_out_of_helicopter()
		elif _taxi.state != DriveTaxi.State.FETCHING or not _taxi.let_out():
			_say("Land to get out")
	elif not _taxi.holds_still() and not _taxi.let_out():
		_getting_out = true


# To the driver's door of the car or the helicopter, and in at once where nobody can stand by it.
func _go_to_door(flies: bool) -> void:
	_face_door(flies)
	if _has_room_at(_driver.beside()):
		_driver.come(_foot.body.at)
	else:
		_take_seat()


func _face_door(flies: bool) -> void:
	_drop_door()
	_door_of_air = flies
	if flies:
		_driver.use(DriverSeat.HELICOPTER, _air.body.global_transform, HelicopterModel.CABIN_M)
	else:
		_driver.use(_car_door(), _car_place.global_transform * _on_springs(_springs()), Vector2(_size.y, _size.x))


func _car_door() -> Dictionary:
	if not _car.multimesh.mesh.get_meta(VehicleResources.HAS_DRIVER_DOOR, false):
		return DriverSeat.PLAIN
	return HearseFacts.DRIVER if _is_hearse else DriverSeat.SWEEPER if _has_brushes else DriverSeat.VAN if _has_beacon \
		else DriverSeat.LORRY if _is_truck() else DriverSeat.CAR


func _take_seat() -> void:
	_keep_view()
	if _door_of_air:
		_heli_waits = false
		_leave_standing()
		_board()
	else:
		_get_in()


# The door moves, and who gets in or out with it.
func _tend_door(delta: float) -> void:
	if not _driver.is_busy() and _driver.open <= 0.0:
		return
	var getting_in := _driver.phase == DriverSeat.Phase.ENTERING
	var figure := _foot.body.figure()
	var done := _driver.advance(delta, _foot.body.at, figure)
	_show_door()
	_driver.draw(figure)
	if not done:
		return
	figure.fade(0.0)
	if getting_in:
		_take_seat()
	else:
		_foot.body.stand(_foot.body.at, _foot.body.heading, _person)


func _show_door() -> void:
	_sounds.door("driver", _door_sound(), _driver.open)
	if _door_of_air:
		_air.body.open_crew(_driver.open)
	elif _car.multimesh != null:
		VehicleResources.open_driver(_car.multimesh.mesh, _car_door().get("hinge", Vector2.ZERO), _driver.open)


# What the driver's door sounds like.
func _door_sound() -> String:
	if _door_of_air:
		return "door_heli"
	return "door_sweeper" if _has_brushes else "door_van" if _has_beacon else "door_truck" if _is_truck() else "door_car"


# Shut at once, with nobody in it.
func _drop_door() -> void:
	if not _driver.is_busy() and _driver.open <= 0.0:
		return
	_driver.clear()
	_sounds.forget_doors()
	_show_door()
	_foot.body.figure().fade(0.0)


# The next view grows out of this one.
func _keep_view() -> void:
	_view_from = _camera().get_view_state()
	_view_ease_s = VIEW_EASE_S


func _ease_view(delta: float) -> void:
	if _view_ease_s <= 0.0 or state != State.DRIVING:
		return
	_view_ease_s -= delta
	var share := smoothstep(0.0, 1.0, 1.0 - maxf(_view_ease_s, 0.0) / VIEW_EASE_S)
	var camera := _camera()
	var view := camera.get_view_state()
	for i in view.size():
		view[i] = lerp_angle(_view_from[i], view[i], share) if i == 3 else lerpf(_view_from[i], view[i], share)
	camera.set_view_state(view)


# From the walker to the side of what stands at `at`, `size` wide and long.
func _reach_to(at: Vector3, yaw: float, size: Vector2) -> float:
	var walker := _foot.body.at
	var from := Vector2(walker.x - at.x, walker.z - at.z).rotated(yaw)
	var out := (from.abs() - size * 0.5).max(Vector2.ZERO)
	return out.length() if absf(walker.y - at.y) < 2.0 else INF


# Out through the door, if there is room to stand by it.
func _step_out(flies: bool) -> bool:
	_face_door(flies)
	var there := _driver.beside()
	if not _has_room_at(there):
		return false
	_go_on_foot(there, _air.body.heading if flies else heading)
	_driver.leave(_foot.body.at)
	_tend_door(0.0)
	return true


# Where there is no room by the door: the other side, behind or ahead; the car stays.
func _get_out() -> void:
	_getting_out = false
	_keep_view()
	_leave_car()
	if _step_out(false):
		return
	if not _stand_beside(car_position, heading, Vector2(_size.y, _size.x)):
		_get_in()
		_say("No room to get out here")


# The player on foot by the left side of what stands at `at`, else another; false without room.
func _stand_beside(at: Vector3, yaw: float, size: Vector2) -> bool:
	var ahead := Vector2(-sin(yaw), -cos(yaw))
	var left := Vector2(ahead.y, -ahead.x)
	var aside := size.x * 0.5 + DOOR_M
	var along := size.y * 0.5 + DOOR_M
	for step: Vector2 in [left * aside, -left * aside, -ahead * along, ahead * along]:
		var beside := Vector2(at.x, at.z) + step
		if _has_room_at(Vector3(beside.x, at.y, beside.y)):
			_go_on_foot(Vector3(beside.x, at.y, beside.y), yaw)
			return true
	return false


# Room for someone beside what they get out of, which is not in their way itself.
func _has_room_at(at: Vector3) -> bool:
	var there := Vector2(at.x, at.z)
	var solid := _obstacles.left_behind.duplicate()
	_obstacles.left_behind.clear()
	var free := _can_stand(there, at.y) and _obstacles.hit(there, WalkerBody.RADIUS_M, at.y).is_empty()
	_obstacles.left_behind.assign(solid)
	return free


func _can_stand(at: Vector2, y: float) -> bool:
	var water: float = simulation_node.get_camera_water_surface_at(at)
	return not DriveGround.in_rock(simulation_node, at, y, WalkerBody.RADIUS_M) and absf(_ground(at, y) - y) < 1.0 \
		and not (is_finite(water) and water - _ground(at, y) > WalkerBody.WADE_M)


# Whatever the sweeper was doing ends: the player got out, took another car or left.
func _rest_sweeper() -> void:
	_sweeper.rest()
	if _has_brushes and _car.multimesh != null:
		VehicleResources.spin_brushes(_car.multimesh.mesh, _sweeper.brush_angle, _sweeper.lift_m)


# The car stands with its engine and lamps off.
func _leave_car() -> void:
	speed = 0.0
	_wash.stop()
	_rest_sweeper()
	_dirt.keep()
	_car_waits = true
	_indicators = 0
	_braking = false
	_sounds.end()
	_marks.lift()
	_grooves.lift()
	_gravel_tracks.lift()
	_draw_car()
	_leave_standing()


# What the player got out of is solid.
func _leave_standing() -> void:
	_obstacles.left_behind.clear()
	if _car_waits:
		_add_standing(car_position, heading, Vector2(_size.y, _size.x))
	if _heli_waits:
		_add_standing(_air.body.at, _air.body.heading, HelicopterModel.CABIN_M)
	if _scooter_waits:
		_add_standing(_mount.at, _mount.heading, _mount.SIZE_M)


func _add_standing(at: Vector3, yaw: float, size: Vector2) -> void:
	var ahead := Vector2(-sin(yaw), -cos(yaw))
	_obstacles.left_behind.append(_obstacles._box(Vector2(at.x, at.z), ahead * size.y * 0.5,
		ahead.orthogonal() * size.x * 0.5, at.y))


func _go_on_foot(at: Vector3, yaw: float) -> void:
	by = By.FOOT
	_car.visible = _car_waits
	_gauge.visible = false
	_landing_line.visible = false
	_said_s = 0.0
	_taxi.rest(true)
	_foot.begin(at, yaw, _person)
	_foot.advance(0.0, Vector2.ZERO, false)
	_show_in_menu()


# The menu points at what the player goes by, whoever chose it.
func _show_in_menu() -> void:
	var cars: int = _resources.looks.size()
	match by:
		By.CAR: _menu.choose_quietly(_look, _paint)
		By.FOOT: _menu.choose_quietly(cars + (WalkerBody.PEOPLE.size() + (2 if _afloat() else 1) if _rides else _person), 0)
		By.AIR: _menu.choose_quietly(cars + WalkerBody.PEOPLE.size(), _air.body.paint)


func _get_in() -> void:
	by = By.CAR
	_car_waits = false
	_draw_car()
	_leave_standing()
	_foot.end()
	_gauge.visible = true
	_work_again()
	_sounds.begin()
	_gears.reset()
	_show_in_menu()
	advance(0.0, 0.0, 0.0)


# --- The e-scooter -----------------------------------------------------------------------------

# Whoever is on foot rides the scooter from `at`.
func _step_on(at: Vector3, yaw: float) -> void:
	_keep_view()
	_rides = true
	_scooter_waits = false
	_stepping_off = false
	_leave_standing()
	_mount.begin(at, yaw)
	_sounds.begin()
	_ride(0.0, 0.0, 0.0)
	_show_in_menu()


# It stays on its stand, and they beside it; where nobody can stand there, they ride on.
func _step_off() -> void:
	_stepping_off = false
	_rides = false
	_scooter_waits = true
	# A helicopter running down near by is heard on.
	if not _heli_waits:
		_sounds.end()
	_mount.park()
	_foot.body.dress(false)
	_leave_standing()
	_keep_view()
	var ashore := false
	for wider: float in ([0.0, 1.5] if _afloat() else [0.0]):
		ashore = ashore or _stand_beside(_mount.at, _mount.heading, _mount.SIZE_M + Vector2.ONE * wider)
	if ashore:
		return
	if _afloat():
		var side: Vector2 = Vector2(-cos(_mount.heading), sin(_mount.heading)) * (_mount.SIZE_M.x * 0.5 + DOOR_M)
		if not _obstacles.hit(Vector2(_mount.at.x, _mount.at.z) + side, WalkerBody.RADIUS_M, _mount.at.y).is_empty():
			side = -side
		_swim(_mount.at + Vector3(side.x, 0.0, side.y), _mount.heading)
		return
	_step_on(_mount.at, _mount.heading)
	_say("No room to step off here")


# Whoever fell off the water scooter comes up beside it, and swims as the player tells them.
func _swim_from_scooter() -> void:
	var place := _water_scooter.swimmer()
	var yaw := _water_scooter.swimmer_yaw()
	_rides = false
	_scooter_waits = true
	_stepping_off = false
	if not _heli_waits:
		_sounds.end()
	_mount.park()
	_leave_standing()
	_swim(place, yaw)


# In the water at `place`, in what they wore on the scooter, the view where it was.
func _swim(place: Vector3, yaw: float) -> void:
	var view := Vector2(_foot.view_yaw, _foot.view_pitch)
	_go_on_foot(place, yaw)
	_foot.body.dress(true)
	_foot.view_yaw = view.x
	_foot.view_pitch = view.y
	_foot.advance(0.0, Vector2.ZERO, false)


func _scooter_reach() -> float:
	if not _afloat():
		return SCOOTER_REACH_M
	return SWIMMING_REACH_M if _foot.body.afloat > 0.5 else WADING_REACH_M


# Back on it: from the water they climb.
func _step_on_again() -> void:
	var swims := _afloat() and _foot.body.afloat > 0.5
	var from := _foot.body.figure().global_transform
	_step_on(_mount.at, _mount.heading)
	if swims:
		_foot.body.figure().global_transform = from
		_water_scooter.climb_aboard(_foot.body.figure())
		_water_scooter.seat(_foot.body.figure())


func _drop_scooter() -> void:
	if _rides:
		_sounds.end()
	_rides = false
	_scooter_waits = false
	_stepping_off = false
	_mount.visible = false
	if _foot != null:
		_foot.body.dress(false)


func _afloat() -> bool:
	return _mount == _water_scooter


# Whoever is on foot rides the water scooter from `at`.
func _step_aboard(at: Vector3, yaw: float) -> void:
	_mount = _water_scooter
	_step_on(at, yaw)


# The nearest water that floats it, out to WATER_NEAR_M, and the way out from there; else INF.
func _water_near(from: Vector3) -> Vector3:
	var here := Vector2(from.x, from.z)
	var away := 0.0
	while away <= WATER_NEAR_M:
		var ways := maxi(1, int(TAU * away / 4.0))
		for i in ways:
			var place := here + Vector2.from_angle(TAU * i / ways) * away
			if WaterScooter.floats_at(simulation_node, place) and WaterScooter.floats_at(simulation_node, place, PI * 0.5) \
					and _obstacles.hit(place, 1.6, simulation_node.get_camera_water_surface_at(place)).is_empty():
				return Vector3(place.x, simulation_node.get_camera_water_surface_at(place), place.y)
		away += 4.0
	return Vector3.INF


func _ride(delta: float, pedal: float, turn: float, look := Vector2.ZERO, leaning := 0.0, handbrake := false,
		boost := false, hop := false) -> void:
	if _stepping_off:
		pedal = -1.0 if _mount.speed > 0.3 else 0.0
		hop = false
		if absf(_mount.speed) < 0.4 and not _mount.is_down() and not _mount.is_airborne():
			_step_off()
			return
	if _afloat():
		_sail(delta, pedal, turn, look, leaning, handbrake)
		return
	var before := _scooter.heading
	_scooter.advance(delta, pedal, turn, leaning, handbrake, boost and pedal > 0.0, hop)
	if _scooter.is_down() or _scooter.is_airborne():
		_small_crossings.lift()
	else:
		var axle := Vector3(-sin(_scooter.heading), 0, -cos(_scooter.heading)) * Scooter.AXLE_M
		_scooter_wheels[0] = _scooter.at + axle
		_scooter_wheels[1] = _scooter.at - axle
		_small_crossings.roll_small(delta, simulation_node, _scooter_wheels)
		if SceneLighting.gutter_fill > 0.0:
			var way := _scooter.heading - _scooter.slide
			_splash.pass_through(delta, _scooter_wheels, Vector3(-sin(way), 0, -cos(way)) * _scooter.speed, false)
	# In the air the wheels are not heard rolling, and a scooter on its side is silent.
	_sounds.ride(delta, 0.0 if _scooter.is_down() or _scooter.is_airborne() else _scooter.speed, pedal, _scooter.slide,
		_horn_held())
	_sounds.rustle("scooter", 0.0 if _scooter.is_down() or _scooter.is_airborne() else _leaves_under(_scooter.at, _scooter.heading, 0.0),
		absf(_scooter.speed))
	var body := _foot.body
	body.at = _scooter.at
	body.heading = _scooter.heading
	body.velocity = Vector2.ZERO
	_scooter.seat(body.figure())
	_grass.roll(delta, Vector2(_scooter.at.x, _scooter.at.z), Vector2(-sin(_scooter.heading), -cos(_scooter.heading)),
		SCOOTER_IN_GRASS_M, 0.0, SCOOTER_TRACK_M, not _scooter.is_down() and not _scooter.is_airborne())
	_foot.carry(delta, angle_difference(before, _scooter.heading),
		lerpf(SCOOTER_BACK.x, SCOOTER_BACK.y, minf(absf(_scooter.speed) / Scooter.TOP_MPS, 1.5)), look)


func _sail(delta: float, pedal: float, turn: float, look: Vector2, leaning: float, handbrake: bool) -> void:
	var before := _water_scooter.heading
	_water_scooter.advance(delta, pedal, turn, leaning, handbrake)
	_small_crossings.lift()
	_sounds.sail(delta, _water_scooter.speed, _water_scooter.jet, not _water_scooter.is_airborne())
	var here := Vector2(_water_scooter.at.x, _water_scooter.at.z)
	var along := Vector2(-sin(_water_scooter.heading), -cos(_water_scooter.heading))
	var afloat := not _water_scooter.is_airborne()
	_beds_s -= delta
	if _beds_s <= 0.0:
		_beds_s = BEDS_EVERY_S
		var plants: Dictionary = simulation_node.get_water_plant_grid(Rect2(here - Vector2.ONE * 8.0, Vector2.ONE * 16.0))
		_beds = UnderstoryFloor.beds_under(plants, here, along, _water_scooter.SIZE_M * 0.5)
		_bottom = _sounds.GROUND_BEDS.get(simulation_node.get_biome_at(here.x, here.y).get("primary_name", ""), "sand") \
			if _water_scooter.rubs > 0.0 else "sand"
	_sounds.brush(delta, _beds if afloat else Vector2.ZERO, _water_scooter.rubs, _bottom, _water_scooter.travels_at())
	_grass.run_over(delta, here, along, _water_scooter.SIZE_M * 0.5, _water_scooter.keel_y(), afloat)
	var body := _foot.body
	body.at = _water_scooter.at
	body.heading = _water_scooter.heading
	body.lifted = _water_scooter.water.swell(here)
	body.velocity = Vector2.ZERO
	body.dress(true)
	_water_scooter.seat(body.figure())
	if _water_scooter.has_swimmer():
		_swim_from_scooter()
		return
	_foot.carry(delta, angle_difference(before, _water_scooter.heading),
		lerpf(SAILING_BACK.x, SAILING_BACK.y, minf(absf(_water_scooter.speed) / WaterScooter.TOP_MPS, 1.0)), look)


# --- Flying ------------------------------------------------------------------------------------

# Where a click from `eye` that meets the ground at `hit` puts the helicopter: there, or on the roof
# before it, or on its own pad in its own paint for a hospital; infinite without room for its rotor.
func _landing_spot(eye: Vector3, hit: Vector3) -> Vector3:
	_build()
	_obstacles.begin(simulation_node, get_tree(), Vector2(hit.x, hit.z))
	var spot := eye.lerp(hit, _obstacles.clear_share(eye, hit))
	var pad := _pad_at(spot)
	if pad.is_finite():
		_air.body.wear(MEDICAL)
		return pad
	return spot if _air.body.has_room(spot) else Vector3.INF


# The nearest hospital's own helipad; infinite without one.
func _hospital_pad(near: Vector3) -> Vector3:
	if not simulation_node.has_method("get_nearest_hospital"):
		return Vector3.INF
	var hospital: Variant = simulation_node.get_nearest_hospital(near)
	if not hospital is Dictionary or hospital.is_empty() or hospital["pads"].is_empty():
		return Vector3.INF
	return hospital["pads"][0]


# The pad of the hospital that stands at `spot`, where the helicopter has room on it.
func _pad_at(spot: Vector3) -> Vector3:
	var pad := _hospital_pad(spot)
	if not pad.is_finite():
		return pad
	var clicked: Variant = simulation_node.pick_building_at(spot.x, spot.z)
	if clicked == null or clicked != simulation_node.pick_building_at(pad.x, pad.z):
		return Vector3.INF
	while not _obstacles.read_round(Vector2(pad.x, pad.z), HelicopterBody.ROTOR_REACH_M):
		pass
	return pad if _air.body.has_room(pad) else Vector3.INF


func _go_flying(at: Vector3, yaw: float) -> void:
	_heli_waits = false
	_leave_standing()
	_air.body.stand(at, yaw)
	_board()


# In the helicopter where it stands.
func _board() -> void:
	by = By.AIR
	_foot.end()
	_car.visible = _car_waits
	_gauge.visible = false
	_work_again()
	_look_yaw = 0.0
	_look_pitch = 0.0
	_look_back = false
	_stick_look = false
	_look_ease.reset()
	_air.take_seat()
	_sounds.begin()
	_air.advance(0.0, HelicopterBody.Command.new())
	_show_in_menu()


func _get_out_of_helicopter() -> void:
	_heli_waits = true
	_leave_standing()
	_keep_view()
	if _step_out(true) or _stand_beside(_air.body.at, _air.body.heading, HelicopterModel.CABIN_M):
		_air.body.running = false
		_air.body.seat_pilot(false)
		return
	_heli_waits = false
	_leave_standing()
	_say("No room to get out here")


# One step of the flight from the controls.
func _fly(delta: float, pads: Array[int], steering: bool) -> void:
	var command := HelicopterBody.Command.new()
	if steering:
		_look_with_stick(pads, delta)
		# With the menu or the phone up it hovers.
		if not _menu.visible and not _taxi.phone_open():
			command.ahead = _key(KEY_W, KEY_UP) - _key(KEY_S, KEY_DOWN)
			command.turn = _key(KEY_A, KEY_LEFT) - _key(KEY_D, KEY_RIGHT)
			command.aside = float(Input.is_physical_key_pressed(KEY_E)) - float(Input.is_physical_key_pressed(KEY_Q))
			command.climb = float(Input.is_physical_key_pressed(KEY_SPACE)) - float(Input.is_key_pressed(KEY_SHIFT))
			for pad in pads:
				var stick := _stick(pad, JOY_AXIS_LEFT_X, JOY_AXIS_LEFT_Y)
				command.ahead += stick.y
				# Finer near the middle.
				command.turn -= signf(stick.x) * pow(absf(stick.x), 1.5)
				command.aside += _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_TRIGGER_RIGHT)) \
					- _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_TRIGGER_LEFT))
			command.climb += _lift(pads)
	command.ahead = clampf(command.ahead, -1.0, 1.0)
	command.turn = clampf(command.turn, -1.0, 1.0)
	command.aside = clampf(command.aside, -1.0, 1.0)
	command.climb = clampf(command.climb, -1.0, 1.0)
	_air.look = Vector2(_look_yaw + (PI if _look_back else 0.0), _look_pitch)
	var wanted := command.climb
	if _taxi.holds_still() or _taxi.waits_for_medics():
		command.climb = minf(command.climb, 0.0)
	_air.advance(delta, command)
	_air.body.open_rear(_taxi.rear_open, _taxi.bay_is_empty)
	_sounds.door("cabin", "door_heli", _taxi.rear_open)
	_hear_helicopter(delta)
	_sweeper.follow(delta, _air.body.at, _air.body.height < LITTER_FROM_M, false)
	_tell_landing(delta, wanted)
	_taxi.advance_flight(delta, _air.body)


# Why it does not land here or lift off, while the player holds it down or up.
func _tell_landing(delta: float, climb: float) -> void:
	var line := _air.body.no_landing() if climb < -0.3 \
		else "Waiting for the medics" if climb > 0.3 and _taxi.waits_for_medics() else ""
	_held_down = _held_down + delta if line else 0.0
	if _held_down < HELD_DOWN_S:
		_landing_line.visible = false
		return
	_landing_line.text = line
	_landing_line.visible = true


# The menu's choice: a look of the catalogue's cars, then one of the people, then the helicopter. It
# takes the place of what the player goes by now.
func _choose(look: int, paint: int) -> void:
	if _wash.working:
		_show_in_menu()
		return
	_drop_door()
	var cars: int = _resources.looks.size()
	var flying := look == cars + WalkerBody.PEOPLE.size()
	var riding := look == cars + WalkerBody.PEOPLE.size() + 1
	var sailing := look == cars + WalkerBody.PEOPLE.size() + 2
	if by == By.AIR and not flying and (not _air.body.on_ground or _air.body.on_roof()):
		_say("Land on the ground first")
		_show_in_menu()
		return
	if _rides and (riding or sailing) and _afloat() == sailing:
		return
	var deep := _in_deep_water()
	if deep and (look < cars or flying or riding) and not _left_land.is_finite():
		_say("Go ashore first")
		_show_in_menu()
		return
	var lake := _water_near(_here()) if sailing else Vector3.INF
	if sailing and not lake.is_finite():
		_say("No open water near here")
		_show_in_menu()
		return
	if sailing and not deep:
		_left_land = _here()
	if _rides or ((riding or sailing) and _scooter_waits):
		_drop_scooter()
	if deep and (look < cars or flying or riding):
		_foot.body.at = _left_land
	if flying:
		_air.body.wear(paint)
		if by != By.AIR:
			var from := _here()
			var yaw := _foot.body.heading if by == By.FOOT else heading
			_getting_out = false
			_sounds.end()
			_rest_sweeper()
			_go_flying(from, yaw)
			_air.body.find_room()
		return
	if by == By.AIR:
		_air.end()
		car_position = _air.body.at
		heading = _air.body.heading
		_foot.body.at = car_position
		_foot.body.heading = heading
		by = By.FOOT if look < cars else By.CAR
	if look < cars:
		_show_car(look, paint)
		if by == By.FOOT:
			by = By.CAR
			_foot.end()
			_work_again()
			_set_car(_foot.body.at, _foot.body.heading)
			advance(0.0, 0.0, 0.0)
		return
	if not riding and not sailing:
		_person = look - cars
		if by == By.FOOT:
			_foot.body.become(_person)
			return
	if by != By.FOOT:
		_getting_out = false
		_sounds.end()
		_rest_sweeper()
		_go_on_foot(car_position, heading)
	if riding:
		_mount = _scooter
		_step_on(_foot.body.at, _foot.body.heading)
	elif sailing:
		# Facing out over the water, away from where they stood.
		var out := lake - _foot.body.at
		_step_aboard(lake, atan2(-out.x, -out.z) if Vector2(out.x, out.z).length() > 1.0 else _foot.body.heading)


func _process(delta: float) -> void:
	if not input_manager.is_world_ready():
		stop()
		return
	_tend_door(minf(delta, 0.1))
	_go_on(delta)
	if state == State.DRIVING:
		_sounds.gutter(delta, _splash.water, _here(), 0.0 if by == By.AIR else SceneLighting.gutter_rain, by == By.CAR)
	_ease_view(delta)


func _go_on(delta: float) -> void:
	if _city_garbage != null and _camera() != null:
		_city_garbage.advance(delta, _camera().global_position)
	_meet_traffic(delta)
	_meet_people(minf(delta, 0.1))
	var pedal := 0.0
	var turn := 0.0
	var handbrake := false
	if get_window().has_focus():
		var pads := Input.get_connected_joypads()
		if by == By.FOOT:
			_walk(minf(delta, 0.1), pads)
			_wind_down(delta)
			return
		if by == By.AIR:
			_fly(minf(delta, 0.1), pads, true)
			return
		# The menu and the phone take the pedals and the stick; the car rolls on meanwhile.
		if not _menu.visible and not _taxi.phone_open():
			pedal = _pedal(pads)
			turn = _turn(pads)
			handbrake = _handbrake_held(pads) and not _has_brushes
		_look_with_stick(pads, delta)
	elif by == By.FOOT:
		Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
		_step_on_foot(minf(delta, 0.1), Vector2.ZERO, false)
		_wind_down(delta)
		return
	elif by == By.AIR:
		_fly(minf(delta, 0.1), [], false)
		return
	_wind_down(delta)
	if _getting_out:
		pedal = 0.0
		handbrake = true
		if absf(speed) < 0.3:
			_get_out()
			return
	advance(minf(delta, 0.1), pedal, turn, handbrake)


# Where the car is, for the traffic to keep clear of it, driven or left standing.
func _meet_traffic(delta: float) -> void:
	var heli := by == By.AIR or _heli_waits
	var driven := by == By.CAR
	_leave_bins(driven and _has_lifter)
	if _rides:
		simulation_node.set_player_vehicle(_mount.at, _mount.heading, _mount.SIZE_M.y * 0.5, _mount.SIZE_M.x * 0.5,
			_mount.speed, false)
	elif driven or _car_waits:
		# Behind a garbage truck the helper tips the bins, and behind a hearse the coffin is carried: its
		# footprint reaches back over that.
		var room := 0.0
		if driven and _has_lifter:
			room = GARBAGE_ROOM_M * 0.5
		elif driven and _is_hearse and (_taxi.holds_still() or _taxi.hearse.room_behind_m() > 0.0):
			room = (HEARSE_ROOM_M + _taxi.hearse.room_behind_m()) * 0.5
		var middle := car_position + Vector3(sin(heading), 0.0, cos(heading)) * room
		simulation_node.set_player_vehicle(middle, heading, _size.x * 0.5 + room, _size.y * 0.5, speed,
			driven and _has_beacon and _siren_on and _taxi.on_the_way())
	elif heli:
		var place := _helicopter_place()
		simulation_node.set_player_vehicle(Vector3(place[0], place[1], place[2]), place[3], place[4], place[5], 0.0, false)
	else:
		simulation_node.clear_player_vehicle()
	_scene.clear()
	if _rides and _car_waits:
		_scene.append_array([car_position.x, car_position.y, car_position.z, heading, _size.x * 0.5, _size.y * 0.5])
	if heli and (_rides or driven or _car_waits):
		_scene.append_array(_helicopter_place())
	_scene.append_array(_people.off_way(PERSON_M))
	_hit_cars.watch(car_position if driven else Vector3.INF, Vector2(_size.x, _size.y) * 0.5, _obstacles.parked_cars())
	_scene.append_array(_hit_cars.in_the_way())
	for at in _taxi.people_about():
		_scene.append_array([at.x, at.y, at.z, 0.0, PERSON_M, PERSON_M])
	var from := _air.body.at if by == By.AIR else car_position
	var to: Vector3 = _taxi.medics_at_work()
	if to.is_finite() and to.distance_to(from) < MEDICS_WAY_M:
		# The whole way between the machine and the patient is theirs.
		var way := from.lerp(to, 0.5)
		_scene.append_array([way.x, way.y, way.z, atan2(from.x - to.x, from.z - to.z),
			from.distance_to(to) * 0.5 + PERSON_M, PERSON_M * 2.0])
	if _scene != _told_scene:
		_told_scene = _scene.duplicate()
		simulation_node.set_player_scene(_scene)
	_waiting.advance(delta, driven and (_has_lifter or _has_brushes or _has_beacon or (_is_hearse and _taxi.holds_still())))


# The city's people see the player come, before they move.
func _meet_people(delta: float) -> void:
	_people.standing.clear()
	if _car_waits or (by == By.CAR and absf(speed) < STANDS_MPS):
		_people.standing.append(_outline(car_position, heading, Vector2(_size.x, _size.y) * 0.5))
	if _scooter_waits:
		_people.standing.append(_outline(_mount.at, _mount.heading, CityPeople.SCOOTER_HALF_M))
	if _heli_waits:
		_people.standing.append(_outline(_air.body.at, _air.body.heading, Vector2(HelicopterModel.CABIN_M.y, HelicopterModel.CABIN_M.x) * 0.5))
	if by == By.CAR:
		_people.advance(delta, CityPeople.Mover.CAR, car_position, heading,
			Vector2(-sin(travel), -cos(travel)) * speed, Vector2(_size.x, _size.y) * 0.5)
	elif _rides:
		var way: float = _mount.heading - _mount.slide
		var going: Vector2 = Vector2.ZERO if _mount.is_down() else Vector2(-sin(way), -cos(way)) * float(_mount.speed)
		_people.advance(delta, CityPeople.Mover.SCOOTER, _mount.at, _mount.heading, going,
			CityPeople.SCOOTER_HALF_M)
	elif by == By.FOOT:
		_people.advance(delta, CityPeople.Mover.FOOT, _foot.body.at, _foot.body.heading, _foot.body.velocity,
			Vector2.ONE * CityPeople.FOOT_RADIUS_M)
	else:
		_people.let_go()


# A standing vehicle as city_people.gd reads it: `half` long and wide.
static func _outline(at: Vector3, yaw: float, half: Vector2) -> PackedVector2Array:
	var ahead := Vector2(-sin(yaw), -cos(yaw))
	return PackedVector2Array([Vector2(at.x, at.z), ahead * half.x, ahead.orthogonal() * half.y])


func _run_into_somebody(mps: float, way: Vector2) -> void:
	_shake(mps)
	if _rides:
		_mount.run_into(mps, way)


# The helicopter as the traffic meets it: the reach of its rotor while somebody flies it, so that
# nobody squeezes past, and its body once it is left standing.
func _helicopter_place() -> PackedFloat32Array:
	var body := _air.body
	var middle: Vector3 = body.at + Vector3(sin(body.heading), 0.0, cos(body.heading)) * HELI_TAIL_M
	return PackedFloat32Array([middle.x, middle.y, middle.z, body.heading, HELI_HALF_M.y,
		HELI_CLEAR_M if by == By.AIR else HELI_HALF_M.x])


# The leaves on a square metre under the wheels `aside` metres left and right of `at`; wet ones lie still.
func _leaves_under(at: Vector3, yaw: float, aside: float) -> float:
	var right := Vector2(cos(yaw), -sin(yaw)) * aside
	var here := Vector2(at.x, at.z)
	return maxf(_sweeper.leaves_at(here - right), _sweeper.leaves_at(here + right)) * (1.0 - 0.8 * SceneLighting.gutter_fill)


# Tells the city's garbage trucks whether the bins are the player's.
func _leave_bins(to_player: bool) -> void:
	if to_player != _collects and simulation_node.set_player_collects_garbage(to_player):
		_collects = to_player


# The rotor of a helicopter left standing runs down.
func _wind_down(delta: float) -> void:
	if by == By.FOOT:
		_sweeper.follow(delta, _foot.body.at)
	if _heli_waits:
		_air.body.idle(delta)
		if by == By.FOOT and not _rides:
			_hear_helicopter(delta)


func _hear_helicopter(delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	var away := camera.global_position.distance_to(_air.body.at) if camera != null else Flying.START_DISTANCE_M
	_sounds.fly(delta, _air.body, away / Flying.START_DISTANCE_M)


# One step on foot from the controls. The mouse turns the view, so it is held while the menu is away.
func _walk(delta: float, pads: Array[int]) -> void:
	Input.mouse_mode = Input.MOUSE_MODE_VISIBLE if _menu.visible else Input.MOUSE_MODE_CAPTURED
	var stick := Vector2.ZERO
	var look := Vector2.ZERO
	var held := false
	var leaning := 0.0
	if not _menu.visible:
		stick = Vector2(_key(KEY_D, KEY_RIGHT) - _key(KEY_A, KEY_LEFT), _key(KEY_W, KEY_UP) - _key(KEY_S, KEY_DOWN))
	for pad in pads:
		if not _menu.visible:
			stick += _stick(pad, JOY_AXIS_LEFT_X, JOY_AXIS_LEFT_Y)
		look += _stick(pad, JOY_AXIS_RIGHT_X, JOY_AXIS_RIGHT_Y)
		leaning -= _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_LEFT_Y))
		held = held or Input.is_joy_button_pressed(pad, JOY_BUTTON_A)
	if _rides:
		if _menu.visible:
			_ride(delta, 0.0, 0.0, look.limit_length(1.0))
		else:
			_ride(delta, _pedal(pads), _turn(pads), look.limit_length(1.0), clampf(leaning, -1.0, 1.0),
				_handbrake_held(pads), _boost_held(pads), _hop_held(pads))
		return
	_wait_for_release = _wait_for_release and held
	var jog := Input.is_key_pressed(KEY_SHIFT) or (held and not _wait_for_release)
	_step_on_foot(delta, stick, jog, look.limit_length(1.0))


# As the stick says, or to the door they have made for, or in the doorway.
func _step_on_foot(delta: float, stick: Vector2, jog: bool, look := Vector2.ZERO) -> void:
	if _rides:
		_ride(delta, 0.0, 0.0, look)
	elif _driver.holds_figure():
		_foot.watch(delta, look)
	elif _driver.is_busy():
		_foot.lead(delta, _driver.way(_foot.body.at), jog, look)
	else:
		var body: WalkerBody = _foot.body
		body.lifted = 0.0
		if body.afloat > 0.0:
			var here := Vector2(body.at.x, body.at.z)
			_water_scooter.water.advance(delta, here)
			body.lifted = _water_scooter.water.swell(here)
		_foot.advance(delta, stick, jog, look)


static func _key(place: Key, arrow: Key) -> float:
	return float(Input.is_physical_key_pressed(place) or Input.is_key_pressed(arrow))


# A stick past its dead zone, x to the right and y up, up to 1 long.
static func _stick(pad: int, x: JoyAxis, y: JoyAxis) -> Vector2:
	var at := Vector2(Input.get_joy_axis(pad, x), -Input.get_joy_axis(pad, y))
	return at.normalized() * _past_deadzone(minf(at.length(), 1.0))


# The right stick points the view: it stays where the stick is held and swings back when released.
func _look_with_stick(pads: Array[int], delta: float) -> void:
	var stick := Vector2.ZERO
	for pad in pads:
		stick.x += _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_RIGHT_X))
		stick.y += _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_RIGHT_Y))
	if stick != Vector2.ZERO:
		_stick_look = true
	if not _stick_look:
		return
	stick = stick.clampf(-1.0, 1.0)
	var bent := StickLook.bend(stick)
	var turned := _look_ease.towards(Vector2(_look_yaw, _look_pitch),
		Vector2(-bent.x * STICK_LOOK.x, -bent.y * (STICK_LOOK.y if bent.y > 0.0 else MOST_LOOK_UP)), delta)
	_look_yaw = turned.x
	_look_pitch = turned.y
	_stick_look = stick != Vector2.ZERO or absf(_look_yaw) + absf(_look_pitch) > 0.01


# An axis from its dead zone's edge (0) to its end (1), signed.
static func _past_deadzone(value: float) -> float:
	return signf(value) * maxf(absf(value) - STICK_DEADZONE, 0.0) / (1.0 - STICK_DEADZONE)


# 1 accelerates, -1 brakes; a trigger gives any amount between. The scooter's right one is its hop.
func _pedal(pads: Array[int]) -> float:
	var forward := Input.is_physical_key_pressed(KEY_W) or Input.is_key_pressed(KEY_UP)
	var back := Input.is_physical_key_pressed(KEY_S) or Input.is_key_pressed(KEY_DOWN)
	var gas := 1.0 if forward else 0.0
	var brake := 1.0 if back else 0.0
	var held := false
	for pad in pads:
		held = held or Input.is_joy_button_pressed(pad, JOY_BUTTON_A)
		if Input.is_joy_button_pressed(pad, JOY_BUTTON_X):
			brake = 1.0
		if not _rides:
			gas = maxf(gas, _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_TRIGGER_RIGHT)))
		brake = maxf(brake, _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_TRIGGER_LEFT)))
	_wait_for_release = _wait_for_release and held
	if held and not _wait_for_release:
		gas = 1.0
	return -brake if brake > 0.0 else gas


# The helicopter's climb: the bottom button up, the left one down.
func _lift(pads: Array[int]) -> float:
	var held := pads.any(func(pad: int) -> bool: return Input.is_joy_button_pressed(pad, JOY_BUTTON_A))
	_wait_for_release = _wait_for_release and held
	if pads.any(func(pad: int) -> bool: return Input.is_joy_button_pressed(pad, JOY_BUTTON_X)):
		return -1.0
	return 1.0 if held and not _wait_for_release else 0.0


func _handbrake_held(pads: Array[int]) -> bool:
	return Input.is_physical_key_pressed(KEY_SPACE) \
		or pads.any(func(pad: int) -> bool: return Input.is_joy_button_pressed(pad, JOY_BUTTON_RIGHT_SHOULDER))


# The scooter's.
func _boost_held(pads: Array[int]) -> bool:
	return Input.is_key_pressed(KEY_SHIFT) \
		or pads.any(func(pad: int) -> bool: return Input.is_joy_button_pressed(pad, JOY_BUTTON_LEFT_SHOULDER))


# The scooter's.
func _hop_held(pads: Array[int]) -> bool:
	return Input.is_physical_key_pressed(KEY_E) \
		or pads.any(func(pad: int) -> bool: return Input.get_joy_axis(pad, JOY_AXIS_TRIGGER_RIGHT) > HOP_TRIGGER)


# The left stick pressed in.
func _horn_held() -> bool:
	return is_processing() and (Input.is_physical_key_pressed(KEY_H)
		or Input.get_connected_joypads().any(func(pad: int) -> bool: return Input.is_joy_button_pressed(pad, JOY_BUTTON_LEFT_STICK)))


# 1 is full left.
func _turn(pads: Array[int]) -> float:
	var turn := 0.0
	if Input.is_physical_key_pressed(KEY_A) or Input.is_key_pressed(KEY_LEFT):
		turn += 1.0
	if Input.is_physical_key_pressed(KEY_D) or Input.is_key_pressed(KEY_RIGHT):
		turn -= 1.0
	for pad in pads:
		# Finer near the middle, full lock at the end.
		var x := _past_deadzone(Input.get_joy_axis(pad, JOY_AXIS_LEFT_X))
		turn -= signf(x) * pow(absf(x), 1.5)
	return clampf(turn, -1.0, 1.0)


## One step of the drive: `pedal` 1 accelerates and -1 brakes, `turn` 1 is full left. O(1): six
## ground heights for the car, one for the camera.
func advance(delta: float, pedal: float, turn: float, handbrake := false) -> void:
	if _taxi.holds_still() or _wash.working:
		if pedal > 0.3:
			_taxi.call_back()
		pedal = 0.0
		handbrake = true
	if _tip.is_helpless():
		pedal = 0.0
		turn = 0.0
		handbrake = false
	_handbrake = handbrake
	var from := travel
	var speed_before := speed
	_feel_ground(delta)
	_obstacles.see_cars(car_position, delta)
	# In small steps, so the car handles the same at any frame rate.
	var steps := maxi(ceili(delta / DYNAMICS_STEP), 1)
	var moved := Vector2.ZERO
	for i in steps:
		var rolled := speed
		_advance_speed(delta / steps, pedal)
		# The wheels only spin in the air.
		if _airborne:
			speed = rolled
		elif _tip.is_helpless():
			speed = move_toward(rolled, 0.0, DriveTip.SCRAPES_MSS * delta / steps)
			yaw_rate = move_toward(yaw_rate, 0.0, 2.0 * delta / steps)
		_advance_turn(delta / steps, pedal, turn)
		moved += Vector2(-sin(travel), -cos(travel)) * speed * delta / steps
	steer = clampf(_front if absf(speed) > 1.0 else turn * MAX_STEER, -MAX_STEER, MAX_STEER) if delta <= 0.0 \
		else move_toward(steer, clampf(_front, -MAX_STEER, MAX_STEER), STEER_RATE * delta)
	_roll = wrapf(_roll + (0.0 if handbrake else speed * delta / _wheel_radius), 0.0, TAU)
	var sideways := 0.0 if delta <= 0.0 else angle_difference(from, travel) / delta * speed
	# In short moves, so a fast car does not pass through a wall between two frames.
	moved *= cos(_pitch)
	var moves := maxi(ceili(moved.length() / MOVE_M), 1)
	for i in moves:
		if _move(moved / moves) or _collide(delta / moves):
			break
	_soil(delta)
	_settle(delta, Vector2(-sin(heading), -cos(heading)))
	_taxi.swayed(delta, 0.0 if delta <= 0.0 else (speed - speed_before) / delta, sideways)
	_tip_over(delta, sideways)
	_swing_body(delta, 0.0 if delta <= 0.0 else (speed - speed_before) / delta, sideways)
	_frame.advance(delta, _body - Vector3(car_position.y, _pitch, _lean), -INF if _off_wheels() else _floor_buried(), absf(speed))
	_draw_car()
	_mark_road()
	_grass.roll(delta, Vector2(car_position.x, car_position.z), Vector2(-sin(heading), -cos(heading)),
		Vector2(_size.y, _size.x) * 0.5, _rear_axle, _track, _ground_kind != "road" and not _off_wheels())
	_follow(delta)
	_sway_hedge(delta)
	_drift.advance(delta, slip_angle(), speed)
	_taxi.top_speed_mps = _top_speed
	_taxi.van = _car_place.global_transform
	_taxi.advance(delta, car_position, speed)
	if _said_s > 0.0:
		_said_s -= delta
		_landing_line.visible = _said_s > 0.0 and _taxi.on_job()
	_sounds.follow(delta, self, _gears, _obstacles, _is_truck())
	_sounds.body(delta, _frame, absf(speed))
	if _wash.working:
		_sounds.wash(_wash.turning)
	if _has_brushes:
		_sweeper.advance(delta, _car_place.global_transform)
		_sounds.sweep(absf(speed), _sweeper.turning, _sweeper.is_sweeping())
		VehicleResources.spin_brushes(_car.multimesh.mesh, _sweeper.brush_angle, _sweeper.lift_m)
	else:
		_sweeper.follow(delta, car_position)
	_sounds.rustle("car", _leaves_under(car_position, heading, _track * 0.5) if not _airborne else 0.0, absf(speed))
	_sounds.warn(delta, "air_horn" if _has_beacon else "truck_horn" if _is_truck() else "car_horn", _horn_held(),
		_has_beacon and _siren_on and _taxi.on_the_way())
	_gauge.show_state(roundi(absf(speed) * 3.6), _gears.gear, _gears.rpm)


## The angle from where the car moves to where it points; positive with the nose to the left.
func slip_angle() -> float:
	return angle_difference(travel, heading)


# The front and rear tyres push the car aside as hard as they slip, up to what the ground holds, and those two
# pushes turn it about its middle: it takes a moment to begin and to end a turn, and slides when the rear lets go.
func _advance_turn(delta: float, pedal: float, turn: float) -> void:
	var pace := absf(speed)
	var peak: float = _hold[3]
	var sliding := -slip_angle() if speed >= 0.0 else 0.0
	# The wheels: full lock when slow, at speed no further than their grip has use for, and against a slide.
	var use := peak * PAST_PEAK + _wheel_base * _grip * _hold[0] / maxf(pace * pace, 1.0)
	var lock := minf(atan(_wheel_base / _turn_radius), use)
	var counter := COUNTER_STEER * lerpf(1.0, HELD_COUNTER, clampf(-turn * signf(sliding), 0.0, 1.0))
	var wanted := turn * lock + clampf(sliding, -0.9, 0.9) * counter * smoothstep(TYRES_MPS.x, TYRES_MPS.y, pace)
	var loose: float = 0.0 if _is_truck() else _hold[6]
	_front = move_toward(_front, wanted, (lerpf(TURN_IN_RATE, LOOSE_TURN_IN_RATE, loose) if absf(wanted) > absf(_front) else TURN_BACK_RATE) * delta)
	# Slowly, backwards and in the air: where the wheels point, or on as it was.
	var tyres := smoothstep(TYRES_MPS.x, TYRES_MPS.y, speed)
	if _off_wheels():
		heading = wrapf(heading + yaw_rate * delta, -PI, PI)
		return
	var rolling := speed * tan(clampf(_front, -lock, lock)) / _wheel_base
	if tyres <= 0.0:
		yaw_rate = lerpf(yaw_rate, rolling, 1.0 - exp(-14.0 * delta))
		heading = wrapf(heading + yaw_rate * delta, -PI, PI)
		travel = lerp_angle(travel, heading, 1.0 - exp(-14.0 * delta))
		_slides(delta, 0.0)
		return
	var ahead := maxf(pace * cos(slip_angle()), 1.0)
	var aside := pace * sin(sliding)
	var most := _grip * _hold[0]
	var pull := _gears.load if pedal > 0.0 else 0.0
	var brake := clampf(-pedal, 0.0, 1.0)
	var low_gear := 1.0 - 0.6 * clampf((_gears.gear - 1) / 4.0, 0.0, 1.0)
	var front_grip := most * (1.0 + WEIGHT_FORWARD * brake - WEIGHT_BACK * pull) * (1.0 - 0.35 * _lock)
	var rear_grip := most * _hold[4] * (1.0 - WEIGHT_FORWARD * brake * 1.3 - WEIGHT_FORWARD * 0.5 * float(pedal <= 0.0)
		+ WEIGHT_BACK * pull) * (1.0 - _hold[5] * pull * low_gear) * (1.0 - PULL_HOLDS * pull * slide)
	if _handbrake:
		rear_grip *= lerpf(HANDBRAKE_GRIP, LOOSE_HAND_GRIP, loose)
	var front_slip := _front - atan2(aside + _front_axle * yaw_rate, ahead)
	var rear_slip := -atan2(aside - _rear_axle * yaw_rate, ahead)
	var past := lerpf(SLIDING_GRIP, LOOSE_SLIDING_GRIP, loose)
	var front_push := front_grip * _tyre(front_slip / peak, past) * _rear_axle / _wheel_base
	var rear_push := rear_grip * _tyre(rear_slip / peak, past) * _front_axle / _wheel_base
	var before := yaw_rate
	yaw_rate += ((front_push * _front_axle - rear_push * _rear_axle) / (_front_axle * _rear_axle * _turn_weight)
		- TURN_DAMPING * yaw_rate) * delta
	var bends := (front_push + rear_push) * cos(slip_angle()) / maxf(pace, 1.0)
	if not _handbrake:
		var aim := turn * AIMED_SLIP * clampf(pedal * 1.5, 0.0, 1.0)
		yaw_rate = lerpf(yaw_rate, bends + AIM_RATE * (aim - slip_angle()),
			slide * (1.0 - loose) * (1.0 - exp(-AIM_FOLLOWS * delta)))
	if loose > 0.0:
		var thrown := _handbrake and absf(turn) > 0.1
		var gas := lerpf(LOOSE_LIFTED, 1.0, clampf(pedal * 1.5, 0.0, 1.0))
		var aim := turn * (LOOSE_HAND_SLIP if thrown else LOOSE_SLIP * gas)
		var gives := maxf(slide, absf(turn) * gas * smoothstep(LOOSE_GIVES.x, LOOSE_GIVES.y, pace))
		var opens := LOOSE_AIM_RATE * (aim - slip_angle())
		if thrown:
			opens = clampf(opens, -LOOSE_HAND_OPENS, LOOSE_HAND_OPENS)
		elif slip_angle() * signf(opens) > lerpf(-0.15, 0.0, slide):
			opens = clampf(opens, -LOOSE_OPENS, LOOSE_OPENS)
		var swung := move_toward(before, bends + opens,
			(LOOSE_HAND_SWING if thrown else LOOSE_SWING) * delta)
		yaw_rate = lerpf(yaw_rate, swung, loose * (1.0 if thrown else gives))
	yaw_rate = lerpf(lerpf(yaw_rate, rolling, 1.0 - exp(-14.0 * delta)), yaw_rate, tyres)
	heading = wrapf(heading + yaw_rate * delta, -PI, PI)
	travel = wrapf(travel + bends * delta, -PI, PI)
	travel = lerp_angle(travel, heading, (1.0 - tyres) * (1.0 - exp(-14.0 * delta)))
	_slides(delta, absf(rear_slip) / peak)


# The share of its grip a tyre gives at `slip` times its best slip angle, `past` of it far beyond.
static func _tyre(slip: float, past: float) -> float:
	var x := absf(slip)
	var share := sin(x * PI * 0.5) if x < 1.0 else lerpf(1.0, past, smoothstep(1.0, 3.0, x))
	return share * signf(slip)


# Whether the rear tyres slide, for what is heard, seen and counted of it.
func _slides(delta: float, slip: float) -> void:
	_drifting = speed > DRIFT_MIN_SPEED * 0.7 and (slip > SLIDES_FROM or (_drifting and slip > 0.8))
	slide = move_toward(slide, 1.0 if _drifting else 0.0, (SLIDE_RATE if _drifting else BITE_RATE) * delta)


# Soft ground lowers the speed the car can hold; in the air it does nothing.
func _feel_ground(delta: float) -> void:
	if _airborne or not simulation_node.has_method("get_drive_ground"):
		return
	_ground_kind = simulation_node.get_step_ground(car_position) if simulation_node.has_method("get_step_ground") \
		else simulation_node.get_drive_ground(car_position)
	# A gravel road is a road to everything but the tyres, the dirt and the sounds.
	on_gravel = _ground_kind == "gravel"
	if on_gravel:
		_ground_kind = "road"
	var hold := ON_LOOSE if on_gravel or _ground_kind in ["yard", "beach"] else ON_ROAD if _ground_kind == "road" else ON_SOFT
	for i in _hold.size():
		_hold[i] = lerpf(_hold[i], hold[i], 1.0 - exp(-GROUND_RATE * 2.0 * delta))
	# The soil is named for the forest it would carry, in the open too.
	if _ground_kind.ends_with("_forest") and not _obstacles.in_stand(Vector2(car_position.x, car_position.z)):
		_ground_kind = "meadow"
	if _ground_kind != "road":
		_taxi.shaken(delta, _ground_kind.ends_with("_forest"))
	var held := SWEEPING_SPEED_MPS if _has_brushes and _sweeper.is_down else _top_speed
	if GROUND_SPEED_MPS.has(_ground_kind):
		held = minf(held, GROUND_SPEED_MPS[_ground_kind] * (TRUCK_ON_SOFT if _is_truck() else 1.0))
	_ground_speed = lerpf(minf(_ground_speed, _top_speed), held, 1.0 - exp(-GROUND_RATE * delta))


func _advance_speed(delta: float, pedal: float) -> void:
	_braking = pedal < 0.0 and speed > 0.1
	var locked := pedal <= -LOCK_PEDAL and speed > LOCK_SPEED and not _airborne
	_lock = move_toward(_lock, 1.0 if locked else 0.0, LOCK_RATE * delta)
	var pull := _gears.advance(delta, speed, pedal, slide, _handbrake)
	if pedal > 0.0 and not (_handbrake and not _drifting):
		if speed < 0.0:
			_braking = true
			speed = minf(speed + _brake_rate * _hold[1] * delta, 0.0)
		else:
			speed += _acceleration * _hold[2] * pull * maxf(1.0 - pow(speed / minf(_top_speed, _ground_speed), 1.5), -0.3) * delta
	elif pedal < 0.0:
		if speed > 0.0:
			speed = maxf(speed + pedal * _brake_rate * _hold[1] * delta, 0.0)
		else:
			speed = maxf(speed - _acceleration * 0.6 * delta, -REVERSE_SPEED_MPS)
	else:
		speed = move_toward(speed, 0.0, (ROLLING_DRAG + absf(speed) * 0.03) * delta)
	if _handbrake:
		speed = move_toward(speed, 0.0, (HANDBRAKE_BRAKING if _drifting or absf(yaw_rate) > 0.35 else HANDBRAKE_STOPPING) * _hold[1] * delta)
	if not _airborne and absf(speed) > 0.5:
		speed -= GRAVITY * HILL * sin(_pitch) * delta
	speed -= signf(speed) * maxf(absf(speed) - _ground_speed, 0.0) * GROUND_DRAG * delta
	# Hard bends and tyres dragged sideways cost speed.
	speed -= speed * BEND_DRAG * minf(absf(yaw_rate) / MAX_TURN_RATE, 1.0) * delta
	speed -= speed * DRIFT_DRAG * absf(sin(slip_angle())) * delta


## How hard the rear tyres slide, 0 to 1: sideways, or locked by either brake.
func skid() -> float:
	if _off_wheels() or absf(speed) <= 2.0:
		return 0.0
	return maxf(sideways(), 0.6 if _handbrake else _lock * _lock * LOCK_SKID)


## How much of that is across the way it points, 0 to 1.
func sideways() -> float:
	return smoothstep(MARK_SLIP, 0.45, absf(slip_angle())) * slide if not _off_wheels() and absf(speed) > 2.0 else 0.0


# The rear tyres mark the ground while they slide.
func _mark_road() -> void:
	# Rubber stays on asphalt and stone only.
	var strength := skid() if _ground_kind == "road" and not on_gravel else 0.0
	for wheel in 2:
		_marks.lay(wheel, _wheel_mark(wheel, _rear_axle) if strength > 0.0 else Vector3.ZERO, MARK_WIDTH_M, strength * 0.8)
	_groove(_grooves, _ground_kind == "beach", GROOVE_WIDTH_M, 1.0)
	_groove(_gravel_tracks, on_gravel, GRAVEL_WIDTH_M, lerpf(GRAVEL_ROLLED, 1.0, skid()))


# Every wheel presses a groove into sand or gravel, where the car is `on_it`. A sliding one ploughs a
# wider one. The front wheels' grooves show only where the rear ones do not roll over them.
func _groove(tracks: TyreMarks, on_it: bool, straight_width: float, pressed: float) -> void:
	if not on_it or _off_wheels():
		tracks.lift()
		return
	if absf(speed) < 0.2:
		return
	var reach := _rear_axle + _front_axle
	var beside := absf(reach * (sin(slip_angle()) + yaw_rate * reach * 0.5 / maxf(absf(speed), 2.0)))
	var width := straight_width * (1.0 + 1.3 * absf(sin(slip_angle())))
	for wheel in 4:
		var front := wheel >= 2
		var depth := pressed * (smoothstep(0.16, 0.32, beside) if front else 1.0)
		var at := _wheel_mark(wheel % 2, -_front_axle if front else _rear_axle)
		var water: float = simulation_node.get_camera_water_surface_at(Vector2(at.x, at.z))
		if is_finite(water):
			depth *= smoothstep(0.0, 0.04, at.y - water)
		tracks.lay(wheel, at, width, depth)


func _wheel_mark(side: int, axle: float) -> Vector3:
	var at := _car_place.global_transform * Vector3((side - 0.5) * _track, 0.0, axle)
	at.y = _ground(Vector2(at.x, at.z), car_position.y)
	return at


# Moves the car over the ground; deep water and the world's edge stop it.
# True when rock turned the car: the rest of this frame's way is no longer its own.
func _move(step: Vector2) -> bool:
	var clear := _along_rock(step)
	var scraped := clear != step
	if scraped:
		var turned := step.angle_to(clear)
		var into := absf(speed) * absf(sin(turned)) if clear != Vector2.ZERO else absf(speed)
		_sounds.hit(into, false, "rock")
		_sounds.scrape(absf(speed) - into)
		_shake(into)
		_taxi.knocked(into)
		# It scrapes along the wall and turns with it.
		travel = wrapf(travel - turned, -PI, PI)
		heading = lerp_angle(heading, travel if speed >= 0.0 else heading, 0.5)
		speed *= maxf(cos(turned), 0.0) if clear != Vector2.ZERO else 0.0
		step = clear
	var next := Vector2(car_position.x, car_position.z) + step
	var water: float = simulation_node.get_camera_water_surface_at(next)
	var wet := is_finite(water) and water - _ground(next, car_position.y) > DEEP_WATER_M \
		and water > car_position.y
	if wet or DriveGround.leaves_map(simulation_node, next, step):
		speed = 0.0
		return false
	car_position.x = next.x
	car_position.z = next.y
	return scraped


# Pushes the car out of what it hits: a circle at its nose, middle and tail. The speed into the
# wall bounces back a little, the rest scrapes along it and turns the car with it. True when
# something solid changed the way it moves.
func _collide(delta: float) -> bool:
	var struck := false
	var velocity := Vector2(-sin(travel), -cos(travel)) * speed
	_obstacles.follow(Vector2(car_position.x, car_position.z), velocity)
	var ahead := Vector2(-sin(heading), -cos(heading))
	var radius := _size.y * 0.5
	var reach := maxf(_size.x * 0.5 - radius, 0.0)
	_obstacles.clear_passed_bins(Vector2(car_position.x, car_position.z), ahead * reach, radius)
	var circles := maxi(ceili(reach / radius), 1)
	for i in range(-circles, circles + 1):
		var at := Vector2(car_position.x, car_position.z) + ahead * reach * i / circles
		var contact := _obstacles.hit(at, radius, car_position.y)
		if contact.is_empty():
			continue
		if contact.shape.bin_home.is_finite():
			if _obstacles.passing_bin(contact.shape.bin_home):
				continue
			if _obstacles.push_bin(contact.shape, contact.normal, velocity):
				var knock := absf(velocity.dot(contact.normal)) * 0.4
				_taxi.knocked(knock)
				_shake(knock)
				speed *= 1.0 - SIGN_SPEED_LOSS
				velocity *= 1.0 - SIGN_SPEED_LOSS
				continue
		if not contact.shape.sign_at.is_empty():
			_obstacles.knock_over(contact.shape, velocity if absf(speed) > 0.5 else -contact.normal)
			_sounds.sign_hit(absf(speed))
			_taxi.knocked(absf(speed) * 0.4)
			_shake(absf(speed) * 0.4)
			speed *= 1.0 - SIGN_SPEED_LOSS
			velocity *= 1.0 - SIGN_SPEED_LOSS
			continue
		var normal: Vector2 = contact.normal
		# Traffic drives by its own rules: it does not shove a car that waits in its way.
		if contact.shape.is_car and (contact.depth > CAR_DEEPEST_M
				or (contact.shape.velocity.length() > 0.5 and velocity.dot(normal) > -0.3)):
			continue
		car_position.x += normal.x * contact.depth
		car_position.z += normal.y * contact.depth
		if contact.shape.is_car:
			_hit_cars.correct(contact.shape)
		var into: float = (velocity - contact.shape.velocity).dot(normal)
		if into >= 0.0:
			continue
		struck = true
		# What of the speed is lost: all of it to a wall, less to a lighter car.
		var lost := 1.0
		if contact.shape.is_car:
			lost = _hit_cars.knock(contact.shape, at - normal * radius, normal, -into, _size.x * _size.y * _size.z * CityCars.KG_M3)
		if contact.shape.is_hedge:
			_sounds.hedge_hit(-into)
			_shake(-into * 0.5)
			_taxi.knocked(-into * 0.5)
			if -into > 0.5:
				_hedge_at = at - normal * radius
				_hedge_push = -normal * minf(-into * HEDGE_SWAY_M, HEDGE_MOST_M)
				_hedge_time = 0.0
		else:
			if contact.shape.is_fence:
				_sounds.fence_hit(-into)
			else:
				var size: Vector3 = contact.shape.size
				_sounds.hit(-into, contact.shape.is_car and size.x * size.y * size.z * CityCars.KG_M3 > CityCars.HEAVY_KG,
					contact.shape.made)
			_shake(-into)
			_taxi.knocked(-into)
			if -into > SPOILING_MPS:
				_drift.spoil()
			_sounds.scrape((velocity - normal * into).length())
		velocity -= normal * into * (1.0 + (HEDGE_BOUNCE if contact.shape.is_hedge else BOUNCE)) * lost
		velocity *= exp(-SCRAPE_DRAG * delta)
		speed = velocity.length()
		if speed < 0.1:
			speed = 0.0
			travel = heading
		elif velocity.dot(ahead) >= 0.0:
			travel = atan2(-velocity.x, -velocity.y)
			heading = lerp_angle(heading, travel, 1.0 - exp(-SCRAPE_TURN_RATE * delta))
		else:
			# Thrown back: the car rolls backwards.
			speed = -minf(speed, REVERSE_SPEED_MPS)
			travel = atan2(velocity.x, velocity.y)
	return struck


# Shakes the controller for a knock at `mps`: a hard one longer and deeper.
func _shake(mps: float) -> void:
	if _pad < 0 or mps < SHAKE_FROM_MPS:
		return
	var share := clampf(inverse_lerp(SHAKE_FROM_MPS, SHAKE_FULL_MPS, mps), 0.0, 1.0)
	Input.start_joy_vibration(_pad, lerpf(0.25, 0.8, share), lerpf(0.15, 1.0, share), lerpf(0.12, 0.4, share))


# Two short soft pulses for a job done.
func _shake_paid() -> void:
	for pulse in 2:
		if _pad >= 0:
			Input.start_joy_vibration(_pad, 0.45, 0.15, 0.09)
		await get_tree().create_timer(0.17).timeout


# Shakes the hedge run into: hedge.gdshader leans its leaves by this near the knock.
func _sway_hedge(delta: float) -> void:
	_hedge_time += delta
	var lean := _hedge_push * cos(_hedge_time * HEDGE_SWAY_RATE) * exp(-_hedge_time * HEDGE_SWAY_FADE)
	if _hedge_time > 2.5:
		_hedge_push = Vector2.ZERO
	RenderingServer.global_shader_parameter_set("hedge_knock", Vector4(_hedge_at.x, _hedge_at.y, lean.x, lean.y))


func _is_truck() -> bool:
	return _size.x > CAR_LENGTH_M


# Sets the car's height, pitch and lean from the ground under its wheels.
func _settle(delta: float, ahead: Vector2) -> void:
	var right := Vector2(-ahead.y, ahead.x)
	var at := Vector2(car_position.x, car_position.z)
	var front := ahead * _front_axle
	var rear := ahead * _rear_axle
	var side := right * _track * 0.5
	var fl := _ground(at + front - side, car_position.y)
	var fr := _ground(at + front + side, car_position.y)
	var bl := _ground(at - rear - side, car_position.y)
	var br := _ground(at - rear + side, car_position.y)
	if _off_wheels():
		_crossings.lift()
	else:
		var places := PackedVector3Array()
		for wheel: Vector3 in [Vector3(front.x - side.x, fl, front.y - side.y), Vector3(front.x + side.x, fr, front.y + side.y),
				Vector3(-rear.x - side.x, bl, -rear.y - side.y), Vector3(-rear.x + side.x, br, -rear.y + side.y)]:
			places.append(wheel + Vector3(at.x, 0.0, at.y))
		_crossings.roll(delta, simulation_node, places, ahead, tan(_pitch))
		if SceneLighting.gutter_fill > 0.0:
			_splash.pass_through(delta, places, Vector3(-sin(travel), 0, -cos(travel)) * speed, _is_truck())
	_feel_banks(delta, Vector2((fl + fr) * 0.5, (bl + br) * 0.5))
	var weight := 1.0 if delta <= 0.0 else 1.0 - exp(-SETTLE_RATE * delta)
	var ground := lerpf((bl + br) * 0.5, (fl + fr) * 0.5, _rear_axle / _wheel_base)
	# Over a hump between the wheels the floor rides on it.
	ground = maxf(ground, _ground(at, car_position.y) - FLOOR_CLEAR_M)
	# On the slope the height moves with the car, so only the change of slope is smoothed.
	var y := car_position.y + speed * sin(_pitch) * delta
	if _airborne:
		_rise -= GRAVITY * delta
		y = car_position.y + _rise * delta
		_pitch = lerpf(_pitch, clampf(atan2(_rise, maxf(absf(speed), 1.0)) * signf(speed), -0.3, 0.3), 1.0 - exp(-NOSE_RATE * delta))
		if y <= ground:
			y = ground
			_land(maxf(speed * (fl + fr - bl - br) * 0.5 / _wheel_base - _rise, 0.0))
	elif ground < y - 0.35:
		_take_off(minf(_climb, 0.0))
	else:
		y = lerpf(y, ground, weight)
		_pitch = lerpf(_pitch, atan2((fl + fr - bl - br) * 0.5, _wheel_base), weight)
		var level := (fl + bl - fr - br) * 0.5
		_tip.trip(_size, _track, speed * sin(slip_angle()), tan(_lean) - level / _track)
		_lean = lerpf(_lean, atan2(level, _track), weight)
		if delta > 0.0:
			_climb = lerpf(_climb, (y - car_position.y) / delta, 1.0 - exp(-delta / CLIMB_S))
			_free_rise -= GRAVITY * delta
			_free_y += _free_rise * delta
			if _free_y <= y or absf(speed) < FLIES_FROM_MPS:
				_free_y = y
				_free_rise = _climb
			elif _free_y > y + REACH_M:
				_take_off(_free_rise)
	car_position.y = y


# In the air or on its side.
func _off_wheels() -> bool:
	return _airborne or _tip.is_helpless()


# Over its outer wheels, down on its side, or back up: each is heard and felt.
func _tip_over(delta: float, sideways: float) -> void:
	if delta <= 0.0 or (_airborne and _tip.angle == 0.0):
		return
	var now := _tip.advance(delta, _size, _track, _lean, 0.0 if _airborne else sideways, speed)
	if now == DriveTip.Now.NOTHING:
		return
	_shake(_tip.fell_mps)
	_taxi.knocked(_tip.fell_mps)
	if now == DriveTip.Now.ON_ITS_SIDE:
		_sounds.hit(_tip.fell_mps, _is_truck())
	else:
		_body_speed.x -= _tip.fell_mps * LANDS
		_sounds.bank(_tip.fell_mps)


func _take_off(rise: float) -> void:
	_airborne = true
	_rise = rise


# Down again, `hard` m/s into the ground.
func _land(hard: float) -> void:
	_airborne = false
	_climb = 0.0
	_free_y = -INF
	_taxi.knocked(hard)
	_body_speed.x -= hard * LANDS
	if hard > LANDS_HARD_MPS:
		_sounds.bank(hard)
		_shake(hard)


# The far side of a ditch, or any bank an axle runs up: it takes speed, throws the body up and is felt.
func _feel_banks(delta: float, axles: Vector2) -> void:
	_bank_rest = maxf(_bank_rest - delta, 0.0)
	var before := _axles_at
	_axles_at = axles
	if delta <= 0.0 or not _axles_were.is_finite() or minf(axles.x, axles.y) < car_position.y - BANK_BELOW_M:
		_axles_were = axles
		return
	# In short pieces, so a fast car meets the same bank as a slow one.
	var metres := absf(speed) * delta
	var pieces := maxi(ceili(metres / 0.1), 1)
	var most := Vector2.ZERO
	var pace := absf(speed)
	for piece in pieces:
		_axles_were = _axles_were.lerp(before.lerp(axles, float(piece + 1) / pieces), 1.0 - exp(-metres / pieces / BANK_M))
		var slopes := (before.lerp(axles, float(piece + 1) / pieces) - _axles_were) / BANK_M
		most = most.max(slopes)
		var steep := maxf(slopes.x - BANK_FROM, 0.0) + maxf(slopes.y - BANK_FROM, 0.0)
		speed *= exp(-BANK_COST * steep * metres / pieces)
	var slope := maxf(most.x, most.y)
	if slope < BANK_FROM or _bank_rest > 0.0 or pace < 1.5:
		return
	_bank_rest = BANK_REST_S
	var jolt := pace * slope * 0.6
	_body_speed += Vector3(minf(jolt * 0.16, 1.2), minf(jolt * 0.12, 0.9) * (1.0 if most.x > most.y else -1.0), 0.0)
	_sounds.bank(jolt)
	_shake(jolt)
	_taxi.knocked(jolt)


# The body's height, pitch and lean follow the wheels' through springs, pushed by the car's own
# pull (`ahead` and `sideways`, m/s²): it squats, dives, leans out of a bend and bounces on a bump.
func _swing_body(delta: float, ahead: float, sideways: float) -> void:
	var ground := Vector3(car_position.y, _pitch, _lean)
	if delta <= 0.0:
		_body = ground
		_body_speed = Vector3.ZERO
		_ground_before = ground
		return
	var ground_speed := (ground - _ground_before) / delta
	_ground_before = ground
	# A climb or a jolt this fast is a step in the ground, not a slope.
	ground_speed = ground_speed.clamp(Vector3(-12.0, -2.0, -2.0), Vector3(12.0, 2.0, 2.0))
	var rest := ground + Vector3(HANG_M * float(_airborne), clampf(ahead, -14.0, 12.0) * SQUAT - LOCK_DIVE * _lock, BODY_ROLL * tanh(sideways / BODY_ROLL_MPS2))
	var steps := maxi(ceili(delta / DYNAMICS_STEP), 1)
	var step := delta / steps
	for i in steps:
		_body_speed += ((rest - _body) * _spring * _spring
			- (_body_speed - ground_speed) * 2.0 * SPRING_DAMPING * _spring) * step
		_body += _body_speed * step
	var most := Vector3(SPRING_TRAVEL_M, SPRING_TILT, SPRING_TILT)
	_body = _body.clamp(ground - most, ground + most)
	# Neither end touches the road.
	most.y = clampf((LOWEST_M + _body.x - ground.x) / (_size.x * 0.5), 0.0, SPRING_TILT)
	_body.y = clampf(_body.y, ground.y - most.y, ground.y + most.y)


# How deep the ground reaches into the car's floor, in metres: at its middle or under either end.
func _floor_buried() -> float:
	var ahead := Vector2(-sin(heading), -cos(heading))
	var at := Vector2(car_position.x, car_position.z)
	var most := _ground(at, car_position.y) - _body.x - FLOOR_CLEAR_M
	for end: float in [_size.x * 0.5, -_size.x * 0.5]:
		most = maxf(most, _ground(at + ahead * end, car_position.y) - _body.x - end * tan(_body.y) - LOWEST_M)
	return most


func _ground(at: Vector2, from_y: float) -> float:
	return DriveGround.height(simulation_node, at, from_y)


# The way nearest to `step` that keeps the car out of a road's walls and the rock
# around a tunnel; zero where there is none. A car already in the rock moves freely.
func _along_rock(step: Vector2) -> Vector2:
	var at := Vector2(car_position.x, car_position.z)
	if step.is_zero_approx() or _in_rock(at):
		return step
	return DriveGround.way_past(step, func(way: Vector2) -> bool: return not _in_rock(at + way))


func _in_rock(at: Vector2) -> bool:
	return DriveGround.in_rock(simulation_node, at, car_position.y, _track * 0.5 + 0.2)


func _springs() -> Vector3:
	return _body - Vector3(car_position.y, _pitch, _lean)


# Where the body sits over its wheels, as `driven_body_place` of driven_body.gdshaderinc.
static func _on_springs(body: Vector3) -> Transform3D:
	var axis := Vector3(0.0, 0.35, 0.0)
	var turn := Basis(Vector3.RIGHT, body.y) * Basis(Vector3.BACK, -body.z)
	return Transform3D(turn, axis + Vector3(0.0, body.x, 0.0) - turn * axis)


func _draw_car() -> void:
	var frame := Basis(Vector3.UP, heading) * Basis(Vector3.RIGHT, _pitch) * Basis(Vector3.BACK, -_lean)
	_car_place.global_transform = _tip.tip(Transform3D(frame, car_position), _size, _track)
	_car.multimesh.set_instance_transform(0, _car_place.global_transform)
	if _has_beacon:
		VehicleResources.open_rear(_car.multimesh.mesh, _taxi.rear_open, _taxi.bay_is_empty)
		_sounds.door("rear", "door_rear", _taxi.rear_open)
	VehicleResources.leave_seat(_car.multimesh.mesh, _car_waits or (_is_hearse and _taxi.hearse.driver_is_out()))
	if _has_lifter:
		VehicleResources.turn_loader(_car.multimesh.mesh, _taxi.garbage.tailgate, _taxi.garbage.lifter)
	if _taxi.has_shutter:
		VehicleResources.open_shutter(_car.multimesh.mesh, _taxi.shutter_open)
		_sounds.door("shutter", "shutter", _taxi.shutter_open)
	var body := _springs()
	RenderingServer.global_shader_parameter_set("driven_body", body)
	# The hearse's bearers have its doors: two owners of one door would restart its sound every frame.
	if _taxi.seat.has_doors() and not _is_hearse:
		VehicleResources.open_back(_car.multimesh.mesh, _taxi.seat.open)
		_sounds.door("left", "door_car", _taxi.seat.open.x)
		_sounds.door("right", "door_car", _taxi.seat.open.y)
		_taxi.seat.draw(_car_place.global_transform * _on_springs(body))
	if _is_hearse:
		_draw_hearse(_car_place.global_transform * _on_springs(body))
	var lamps := DRIVEN | _indicators | (0 if _car_waits else LIGHTS_ON)
	var flashing := _has_beacon and _taxi.on_job()
	if flashing or (_has_brushes and _sweeper.is_down and not _car_waits):
		lamps |= BEACON
	if _braking:
		lamps |= BRAKE
	if speed < -0.1:
		lamps |= REVERSE
	_car.multimesh.set_instance_custom_data(0, Color(steer, _roll, float(lamps), float(_paint)))
	var night := 0.0 if _car_waits else smoothstep(VehicleHeadlights.LAMPS_ON_ELEVATION_DEG.x,
		VehicleHeadlights.LAMPS_ON_ELEVATION_DEG.y, SceneLighting.current_sun_elevation_deg)
	_light.visible = night > 0.0
	_light.light_energy = (VehicleHeadlights.BEAM_ENERGY if _light.shadow_enabled else VehicleHeadlights.CONE_ENERGY) * night
	var level := move_toward(_tail_level, TAIL_BRAKE_GAIN if _braking else 1.0,
		(TAIL_BRAKE_GAIN - 1.0) * get_process_delta_time() / TAIL_RISE_S)
	for tail in _tails:
		tail.visible = night > 0.0
		tail.light_energy = TAIL_ENERGY * level * night
	for side in _beacons.size():
		var turn := fposmod(SceneLighting.current_wind_clock_s * BEACON_RATE + 0.5 * side, 1.0)
		_beacons[side].visible = flashing and night > 0.0
		_beacons[side].light_energy = BEACON_ENERGY * night \
			* smoothstep(0.0, 0.06, turn) * (1.0 - smoothstep(0.2, 0.42, turn))
	if level != _tail_level and _glow != null:
		_glow.set_shader_parameter("tail_gain", level)
	_tail_level = level


func _follow(delta: float) -> void:
	var camera := _camera()
	if camera == null:
		return
	var turn := 1.0 if delta <= 0.0 else 1.0 - exp(-CAMERA_TURN_RATE * delta)
	# In a drift it looks where the car goes, so the car is seen from its side.
	_camera_yaw = lerp_angle(_camera_yaw, travel + slip_angle() * 0.3, turn)
	var rise := 1.0 if delta <= 0.0 else 1.0 - exp(-CAMERA_HEIGHT_RATE * delta)
	_camera_y = lerpf(_camera_y + speed * sin(_pitch) * delta, car_position.y, rise)
	var yaw := _camera_yaw + _look_yaw + (PI if _look_back else 0.0)
	var pitch := clampf(CAMERA_PITCH + _look_pitch, -1.4, HIGHEST_PITCH)
	var pivot := Vector3(car_position.x, _camera_y + _size.z * AIM_HEIGHT, car_position.z)
	# Pitched up over ground that would cover the eye.
	_surge = lerpf(_surge, _lock, 1.0 - exp(-SURGE_RATE * delta))
	var distance := _distance * (1.0 - LOCK_SURGE * _surge)
	var reach := distance * cos(pitch)
	var eye := Vector2(pivot.x + sin(yaw) * reach, pivot.z + cos(yaw) * reach)
	var need := _ground(eye, pivot.y) + CAMERA_CLEARANCE_M - pivot.y
	pitch = minf(pitch, -asin(clampf(need / distance, 0.0, 0.95)))
	var wide := VIEW_DEG + WIDE_DEG * minf(pow(speed / WIDE_AT_MPS, 2.0), 1.0)
	camera.fov = wide if delta <= 0.0 else lerpf(camera.fov, wide, 1.0 - exp(-WIDE_RATE * delta))
	camera.terrain_clearance_enabled = false
	_watching = move_toward(_watching, 1.0 if _wash.working else 0.0, delta * WATCH_RATE)
	if _watching > 0.0:
		var ease := smoothstep(0.0, 1.0, _watching)
		var from: Array[Vector3] = _wash.view()
		pivot = pivot.lerp(from[1], ease)
		var back := from[0] - from[1]
		yaw = lerp_angle(yaw, atan2(back.x, back.z), ease)
		pitch = lerpf(pitch, -asin(back.normalized().y), ease)
		distance = lerpf(distance, back.length(), ease)
		camera.fov = lerpf(camera.fov, WATCH_DEG, ease)
	camera.set_view_state(PackedFloat32Array([pivot.x, pivot.y, pivot.z, yaw, pitch, distance, 0.0]))


# The hearse's doors, and its bearers and coffin in it.
func _draw_hearse(body: Transform3D) -> void:
	var mesh := _car.multimesh.mesh
	var round_: Node3D = _taxi.hearse
	VehicleResources.turn_tailgate(mesh, HearseFacts.TAILGATE_AXLE, smoothstep(0.0, 1.0, round_.gate) * HearseFacts.TAILGATE_TURN)
	_sounds.door("rear", "door_rear", round_.gate)
	var doors: Vector2 = round_.doors()
	VehicleResources.open_back(mesh, Vector2(0.0, doors.y))
	_sounds.door("right", "door_car", doors.y)
	if not _driver.is_busy() and _driver.open <= 0.0:
		VehicleResources.open_driver(mesh, HearseFacts.DRIVER["hinge"], doors.x)
		_sounds.door("driver", "door_car", doors.x)
	round_.ride(body)


func _camera() -> CameraNode:
	return get_viewport().get_camera_3d() as CameraNode


# Street upkeep is also used before the first drive.
func _make_sweeper() -> void:
	if _sweeper == null:
		_sweeper = StreetSweeper.new(simulation_node)
		add_child(_sweeper)
		_bins = GarbageBins.new(simulation_node)
		add_child(_bins)
		_city_garbage = CityGarbage.new(simulation_node, _bins)
		add_child(_city_garbage)


# Check between indivisible main-thread operations. The car queue runs in menu order.
const PREPARE_US := 2500
var _steps: Array[Callable] = []
var _near_pending := false
var _loading := false
var _loops: Array[String] = []
var _cars: Array[int] = []
var _menu_revision := -1


# Behind the loading screen, a step a frame while the terrain loads; true once nothing is left. Some
# steps take over a second with the packs' textures. A city loaded again finds them done.
func prepare_loading() -> bool:
	if _loading:
		_loading = not _prepare()
	return not _loading


# The handover schedules what is left for the following frames. No idle polling.
func prepare() -> void:
	_read_again()
	_schedule()


func _read_again() -> void:
	if not _steps.has(_catalogue):
		_steps.push_front(_catalogue)
	if not _steps.has(_fill_menu):
		_steps.append(_fill_menu)
	_near_pending = true


func _schedule() -> void:
	# A cancelled load has taken the city away.
	if is_inside_tree() and not get_tree().process_frame.is_connected(_prepare_frame):
		get_tree().process_frame.connect(_prepare_frame, CONNECT_ONE_SHOT)


func _prepare_frame() -> void:
	if is_inside_tree() and input_manager.is_world_ready() and not _prepare():
		_schedule()


# True when all is ready.
func _prepare() -> bool:
	var until := Time.get_ticks_usec() + PREPARE_US
	if _near_pending and state != State.DRIVING and _camera() != null:
		_near_pending = false
		var view := _camera().get_view_state()
		_obstacles.prepare_near(simulation_node, get_tree(), Vector2(view[0], view[2]))
	while not _steps.is_empty():
		if _steps.front() == _build_sounds:
			PerfDebug.step(&"drive.loops")
			if not DriveSounds.prepare_loops(get_node_or_null("/root/Sound"), until, _loops):
				return false
		_steps.pop_front().call()
		if Time.get_ticks_usec() >= until:
			return false
	while not _cars.is_empty():
		var index := _cars[-1]
		_resources.request_car(index)
		if not _resources.finish_car(index):
			break
		_cars.pop_back()
		if Time.get_ticks_usec() >= until:
			break
	var more := false
	if state != State.DRIVING and _obstacles.has_pending_cuts():
		PerfDebug.step(&"drive.outlines")
		more = not _obstacles.prepare_cuts(simulation_node, until)
	return not more and _cars.is_empty()


# Early entry drains exactly the same builders. Only a car placement waits for its mesh.
func _build() -> void:
	_catalogue()
	_steps.erase(_catalogue)
	_steps.erase(_fill_menu)
	while not _steps.is_empty():
		_steps.pop_front().call()
	_loops.clear()
	_fill_menu()


func _build_marks() -> void:
	PerfDebug.step(&"drive.marks")
	_car = MultiMeshInstance3D.new()
	_car.name = "DrivenCar"
	_car.visible = false
	_car.top_level = true
	add_child(_car)
	_car_place = Node3D.new()
	_car.add_child(_car_place)
	_marks = TyreMarks.new()
	add_child(_marks)
	_grooves = TyreMarks.new(TyreMarks.SAND, 4, 8192, 120.0)
	add_child(_grooves)
	_gravel_tracks = TyreMarks.new(TyreMarks.SAND, 4, 8192, 120.0)
	_gravel_tracks.name = "GravelTracks"
	(_gravel_tracks.multimesh.mesh as PlaneMesh).material.set_shader_parameter("gravel", 1.0)
	add_child(_gravel_tracks)
	_splash.water.simulation = simulation_node


func _build_sounds() -> void:
	PerfDebug.step(&"drive.sounds")
	_sounds = DriveSounds.new()
	_waiting = ImpatientDrivers.new(simulation_node)
	add_child(_waiting)
	add_child(_sounds)


func _build_taxi() -> void:
	PerfDebug.step(&"drive.taxi")
	_taxi = DriveTaxi.new()
	_taxi.simulation_node = simulation_node
	add_child(_taxi)
	_gears.shifted.connect(_sounds.shifted)
	_crossings.kerb.connect(_sounds.kerb)
	_crossings.paint.connect(_sounds.paint)
	_crossings.cover.connect(_sounds.manhole)
	_small_crossings.cover.connect(_sounds.manhole.bind(true))
	_splash.splashed.connect(func(_at: Vector3, _side: Vector3, strength: float) -> void:
		_sounds.splash(strength, _rides))
	_wash = CarWash.new(_obstacles)
	add_child(_wash)


func _build_foot() -> void:
	PerfDebug.step(&"drive.foot")
	_foot = OnFoot.new(simulation_node, _obstacles)
	_foot.visible = false
	add_child(_foot)
	_scooter = Scooter.new(simulation_node, _obstacles)
	_scooter.kerb.connect(_sounds.scooter_kerb)
	_scooter.fell.connect(_sounds.scooter_fall)
	_scooter.fell_sign.connect(_sounds.sign_hit)
	add_child(_scooter)
	_mount = _scooter
	_water_scooter = WaterScooter.new(simulation_node, _obstacles)
	_water_scooter.landed.connect(_sounds.slap)
	_water_scooter.landed.connect(_foot.landed)
	_water_scooter.grounded.connect(_sounds.ground_hull)
	_water_scooter.fell_in.connect(func(_at: Vector3) -> void: _sounds.plunge())
	_water_scooter.struck.connect(_shake)
	_water_scooter.struck.connect(_sounds.hit)
	add_child(_water_scooter)
	_foot.body.figure_made.connect(_water_scooter.mirrored.add)
	# A swimmer leaves rings on the water.
	_foot.body.stroked.connect(func(at: Vector2) -> void:
		_water_scooter.wake.follow(at)
		_water_scooter.wake.splash(at, 0.07))
	_people = CityPeople.new(simulation_node, _obstacles)
	_people.struck.connect(_run_into_somebody)
	add_child(_people)
	_hit_cars = CityCars.new(simulation_node, _obstacles)
	_hit_cars.honked.connect(func(at: Vector3, heavy: bool) -> void: _waiting.protest(at, heavy))
	add_child(_hit_cars)


# The clips of one figure a call.
func _load_people() -> void:
	PerfDebug.step(&"drive.people")
	_people.prepare_clips(get_tree().root.find_child("Agents", true, false))


func _build_air() -> void:
	PerfDebug.step(&"drive.air")
	_air = Flying.new(simulation_node, _obstacles)
	_air.visible = false
	_air.body.bumped.connect(_shake)
	_air.body.bumped.connect(_sounds.hit)
	_air.body.sign_felled.connect(_sounds.sign_hit)
	_air.body.tree_cut.connect(_shake)
	_air.body.tree_cut.connect(_sounds.cut_tree)
	add_child(_air)


func _build_garbage() -> void:
	PerfDebug.step(&"drive.garbage")
	_make_sweeper()
	_taxi.take_garbage(_bins)
	_taxi.is_swept = func(at: Vector2) -> bool: return _sweeper.dirt_at(at) <= 0.0


func _build_lights() -> void:
	PerfDebug.step(&"drive.lights")
	_pad_mark = SkyMark.new()
	add_child(_pad_mark)
	_light = VehicleHeadlights.make_lamp(true)
	_car_place.add_child(_light)
	for i in 2:
		var tail := SpotLight3D.new()
		tail.shadow_enabled = false
		tail.light_volumetric_fog_energy = 0.0
		tail.light_color = TAIL_COLOR
		tail.light_specular = 0.4
		tail.spot_range = TAIL_RANGE_M
		tail.spot_attenuation = TAIL_DECAY
		tail.spot_angle = TAIL_ANGLE_DEG
		tail.spot_angle_attenuation = TAIL_ANGLE_ATTENUATION
		tail.rotation = Vector3(-deg_to_rad(TAIL_DIP_DEG), PI, 0.0)
		_car_place.add_child(tail)
		_tails.append(tail)
		var beacon := OmniLight3D.new()
		beacon.shadow_enabled = false
		beacon.light_volumetric_fog_energy = 0.0
		beacon.light_color = BEACON_COLOR
		beacon.light_specular = 0.4
		beacon.omni_range = BEACON_RANGE_M
		beacon.omni_attenuation = TAIL_DECAY
		_car_place.add_child(beacon)
		_beacons.append(beacon)


func _build_controls() -> void:
	PerfDebug.step(&"drive.controls")
	_build_hud()
	_taxi.prepare_hud(_hud)


func _catalogue() -> void:
	PerfDebug.step(&"drive.catalogue")
	# The packs can change between drives.
	if not _resources.refresh(simulation_node, -1, true):
		return
	_cars.clear()
	if _car != null and state == State.OFF:
		_car.multimesh = null
		_glow = null
	if _look >= _resources.looks.size() or not CarMenu.offered(_resources.looks[_look]):
		_look = maxi(_resources.looks.find_custom(CarMenu.offered), 0)
		_paint = 0
	_resources.request_car(_look)
	_cars.append(_look)
	_schedule()
	_menu_revision = -1


func _fill_menu() -> void:
	if _menu_revision == _resources.revision:
		if _menu.look != _look or _menu.paint != _paint:
			_menu.choose_quietly(_look, _paint)
		return
	PerfDebug.step(&"drive.menu")
	_menu_revision = _resources.revision
	var others: Array[Dictionary] = []
	for person in WalkerBody.PEOPLE:
		others.append({"name": person["name"], "palette": PackedColorArray()})
	others.append({"name": "Helicopter", "palette": HelicopterModel.palette()})
	others.append({"name": "E-scooter", "palette": PackedColorArray()})
	others.append({"name": "Water scooter", "palette": PackedColorArray()})
	_menu.fill(_resources.looks, _look, _paint, others)
	_offer_by_place()


# In deep water the menu holds only the people, who swim, and the water scooter. Whoever came there from land by the
# open menu's own choice can still choose the rest, and is put back where they stood.
func _offer_by_place() -> void:
	var cars: int = _resources.looks.size()
	if _menu_revision != _resources.revision:
		return
	var out := _in_deep_water() and not _left_land.is_finite()
	_menu.withhold(0, cars - 1, out)
	_menu.withhold(cars + WalkerBody.PEOPLE.size(), cars + WalkerBody.PEOPLE.size() + 1, out)


# Whether they swim, or ride the water scooter, where wheels would stand under water.
func _in_deep_water() -> bool:
	if by != By.FOOT:
		return false
	var here := _here()
	var place := Vector2(here.x, here.z)
	var level: float = simulation_node.get_camera_water_surface_at(place)
	return is_finite(level) and level - _ground(place, here.y) > Scooter.WADE_M


# Draws look `look` in paint `paint` and drives like it.
func _show_car(look: int, paint: int) -> void:
	var same := look == _shown_look and _car.multimesh != null and _built_revision == _resources.revision
	_look = look
	_paint = paint
	if same:
		return
	_sounds.forget_doors()
	_shown_look = look
	_built_revision = _resources.revision
	PerfDebug.step(&"car.mesh")
	var mesh := _resources.driven_mesh(look)
	PerfDebug.step(&"car.install")
	var multimesh := MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_custom_data = true
	multimesh.mesh = mesh
	multimesh.instance_count = 1
	multimesh.set_instance_transform(0, _car_place.global_transform)
	_car.multimesh = multimesh
	_taxi.has_shutter = mesh.get_meta(VehicleResources.HAS_SHUTTER, false)
	PerfDebug.step(&"car.seat")
	_taxi.change_car(mesh.get_meta(VehicleResources.BACK_HINGES, Vector4.ZERO))
	if mesh.has_meta(VehicleLamps.HEAD_LAMP_META):
		var lamp: Vector3 = mesh.get_meta(VehicleLamps.HEAD_LAMP_META)
		_light.position = Vector3(0.0, lamp.y, lamp.z - 0.15)
		_fit_tail_lights(mesh)
	if look < _resources.looks.size():
		_measure(_resources.looks[look])
		_rest_sweeper()
		_dirt.show(_resources.looks[look]["id"], mesh)
	_distance = clampf(_size.x * CAMERA_LENGTHS, NEAR_M, FAR_M)


# Puts the tail lights behind `mesh`'s lenses, widens the halo and turns off the traffic's drawn
# glow. The mesh and its materials belong to this car's own VehicleResources, not the traffic's.
func _fit_tail_lights(mesh: Mesh) -> void:
	var lamp: Vector3 = mesh.get_meta(VehicleLamps.TAIL_LAMP_META)
	for i in _tails.size():
		_tails[i].position = Vector3(lamp.x * (2.0 * i - 1.0), lamp.y, lamp.z + 0.12)
	var body: int = mesh.get_meta(VehicleLamps.BODY_SURFACES_META)
	_glow = mesh.surface_get_material(body)
	_glow.set_shader_parameter("halo_scale", TAIL_HALO_SCALE)
	_glow.set_shader_parameter("tail_gain", _tail_level)
	# Past its fade distance the box collapses in its vertex shader and draws nothing.
	(mesh.surface_get_material(body + 1) as ShaderMaterial).set_shader_parameter("fade_m", Vector2(-2.0, -1.0))


# The ground dirties the vehicle, and a car wash it stands in cleans it.
func _soil(delta: float) -> void:
	if _look >= _resources.looks.size():
		return
	var id: String = _resources.looks[_look]["id"]
	if not _airborne:
		var street := _sweeper.dirt_at(Vector2(car_position.x, car_position.z))
		_dirt.roll(id, "gravel" if on_gravel else _ground_kind, speed * delta, street)
	var washed := _wash.working
	var line := _wash.advance(delta, Transform3D(Basis(Vector3.UP, heading), car_position), _size, speed, _dirt.level(id))
	if line:
		_say(line)
	if washed and not _wash.working:
		_dirt.wash(id, 1.0)
		_dirt.keep()
	_taxi.car_dirt = _dirt.level(id)
	_dirt.show(id, _car.multimesh.mesh, _wash.washed_to())


# The vehicle's size, axles, track and wheel radius (a wheel stands on the ground), and how it
# drives by its length.
func _measure(entry: Dictionary) -> void:
	_size = entry["size"]
	_has_brushes = entry["id"] == StreetSweeper.SweeperFacts.LOOK_ID
	_has_lifter = entry["id"] == GarbageFacts.LOOK_ID
	_is_hearse = entry["id"] == HearseFacts.LOOK_ID
	_has_beacon = entry["beacon"] and not _has_brushes and not _has_lifter
	_serve()
	for side in _beacons.size():
		_beacons[side].position = Vector3((side - 0.5) * (_size.y + 0.6), _size.z + 0.3, -_size.x * 0.25)
	var truck := _is_truck()
	_gears.fit(truck)
	_turn_weight = TRUCK_TURN_WEIGHT if truck else CAR_TURN_WEIGHT
	_spring = TRUCK_SPRING if truck else CAR_SPRING
	_gauge.fit(_gears.red_line)
	_top_speed = SWEEPER_TOP_SPEED_MPS if _has_brushes else TRUCK_TOP_SPEED_MPS if truck else CAR_TOP_SPEED_MPS
	_acceleration = TRUCK_ACCELERATION if truck or _has_brushes else CAR_ACCELERATION
	_brake_rate = TRUCK_BRAKING if truck else CAR_BRAKING
	_grip = TRUCK_GRIP if truck else CAR_GRIP
	_turn_radius = TRUCK_TURN_RADIUS if truck else CAR_TURN_RADIUS
	var wheels: PackedVector4Array = entry["wheels"]
	if wheels.size() < 4:
		return
	var low := Vector3(INF, INF, INF)
	var high := -low
	for wheel in wheels:
		var centre := Vector3(wheel.x, wheel.y, wheel.z)
		low = low.min(centre)
		high = high.max(centre)
	_front_axle = maxf(-low.z, 0.5)
	_rear_axle = maxf(high.z, 0.5)
	_wheel_base = _front_axle + _rear_axle
	_track = maxf(high.x - low.x, 0.5)
	_wheel_radius = maxf(low.y, 0.1)


func _build_hud() -> void:
	_hud = CanvasLayer.new()
	_hud.visible = false
	add_child(_hud)
	_gauge = DriveGauge.new()
	_hud.add_child(_gauge)
	_landing_line = Label.new()
	_landing_line.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_landing_line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_landing_line.add_theme_color_override("font_shadow_color", Color(0.0, 0.0, 0.0, 0.6))
	UIStyle.set_font_size(_landing_line, UIStyle.HUD_TEXT_SIZE)
	_landing_line.visible = false
	_hud.add_child(_landing_line)
	_landing_line.set_anchors_and_offsets_preset(Control.PRESET_CENTER_BOTTOM, Control.PRESET_MODE_MINSIZE, 60)
	_landing_line.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_drift.landed.connect(_taxi.drifted)
	_taxi.paid.connect(_shake_paid)
	_taxi.told.connect(_say)
	_taxi.said.connect(_hear)
	_gauge.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, 20)
	_menu = CarMenu.new()
	_menu.visible = false
	_menu.chosen.connect(_choose)
	_hud.add_child(_menu)
	_menu.position = UIStyle.scaled_vector2(TaxiHud.BELOW_TOTAL)
