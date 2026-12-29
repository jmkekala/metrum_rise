# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode's jobs (docs/vehicles.md "Jobs"): someone at the kerb waves, the player stops in the
## light at the kerb beside them, drives them where they were walking to and is paid. The phone offers rides,
## food and goods from further away, and turns all of it off. In an ambulance it offers emergency
## calls instead: someone ill at a door, to be driven to the nearest hospital. The helicopter takes
## those calls too (docs/vehicles.md "Medical flights"): it lands near the door, they walk to it, and
## it flies them to the hospital's helipad.
##
## The people are real walkers. From the moment one waves they are drawn here instead of by the
## agents' renderer, while in the simulation they walk on as if nothing had happened.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const TaxiBay := preload("res://scripts/shaders/taxi_bay.gdshader")
const TaxiMark := preload("res://scripts/shaders/taxi_mark.gdshader")
const TaxiHud := preload("res://scripts/ui/taxi_hud.gd")
const TaxiSeat := preload("res://scripts/tools/taxi_seat.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const JobPhone := preload("res://scripts/ui/job_phone.gd")
const MedicalFlight := preload("res://scripts/tools/medical_flight.gd")
const MedicCrew := preload("res://scripts/tools/medic_crew.gd")
const FootWay := preload("res://scripts/tools/foot_way.gd")
const LoadingBay := preload("res://scripts/tools/loading_bay.gd")
const CargoCrew := preload("res://scripts/tools/cargo_crew.gd")
const GarbageRound := preload("res://scripts/tools/garbage_round.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const HearseRound := preload("res://scripts/tools/hearse_round.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")

## A job was done and paid.
signal paid
## One plain line for the player.
signal told(line: String)
## Something the passenger says to the driver.
signal said(line: String)

enum State { OFF, LOOKING, FETCHING, BOARDING, RIDING }
## What the vehicle takes: fares and deliveries, emergency calls by road or by air, yards to sweep,
## garbage, or the dead to be fetched.
enum Work { TAXI, AMBULANCE, HELICOPTER, YARDS, GARBAGE, HEARSE }

# People are looked for this often and this near, with a trip at least this long.
const LOOK_S := 0.5
const LOOK_M := 150.0
const TRIP_M := 180.0
const LOOK_AT_MOST := 40
# One person waves at a time. After a ride, or once they are out of sight, the next does so no sooner than
# this long and this far on, and up to so much more by chance; the first after a short while.
const REST_S := 180.0
const REST_M := 1500.0
const REST_VARIES := 0.4
const FIRST_S := 60.0
# Nobody begins to wave this near, where they would be seen to change.
const NOT_BESIDE_M := 14.0
const FORGET_M := 200.0
# The lit stretch of kerb and lane to stop at: width and length.
const BAY_M := Vector2(3.0, 12.0)
# Stopped: this near its middle, this slow, for this long.
const STOP_M := 5.5
const STOP_MPS := 1.5
const STOP_S := 0.2
const WALK_MPS := 1.7
const BOARD_S := 0.9
# To the car's door, how long that may take before they are there anyway, and how far a car that drives
# on leaves them.
const BOARD_MPS := 1.9
const BOARD_AT_MOST_S := 9.0
const LEAVES_THEM_M := 18.0
const KERB_MPS := 0.9
# How far someone in pain is bent over, radians.
const ACHE_BOW := 0.4
const TOPS: Array[Color] = [Color(0.27, 0.34, 0.30), Color(0.60, 0.50, 0.38), Color(0.16, 0.20, 0.29), Color(0.44, 0.16, 0.15),
	Color(0.36, 0.38, 0.41), Color(0.70, 0.52, 0.20), Color(0.20, 0.36, 0.42), Color(0.12, 0.12, 0.13)]
const TROUSERS: Array[Color] = [Color(0.25, 0.30, 0.38), Color(0.13, 0.17, 0.25), Color(0.16, 0.16, 0.17), Color(0.42, 0.37, 0.29)]
const LAYERS: Array[Color] = [Color(0.80, 0.79, 0.76), Color(0.30, 0.33, 0.40), Color(0.52, 0.26, 0.22), Color(0.55, 0.60, 0.62)]
const HAIR: Array[Color] = [WalkerFigure.SAND, WalkerFigure.BROWN, WalkerFigure.BLOND, Color(0.12, 0.10, 0.09), Color(0.55, 0.54, 0.52)]
# Someone walking off is forgotten once the car is this far.
const LEFT_BEHIND_M := 90.0
# Who has no door to go to is seen walking off this long, and fades away in so many seconds.
const WALKS_OFF_S := 1.2
const FADES_S := 0.9
# Someone let out early walks into a building this near, looked for among so many of each kind.
const LET_OUT_M := 45.0
const LET_OUT_LOOKS := 12
# Whoever is with someone ill makes room for the medics by so much, and watches until the machine is so far off.
const MAKE_ROOM_M := 2.2
const WATCH_M := 50.0
# The phone's jobs: this near, this long at least, made anew after so long or so far.
const OFFER_M := 1200.0
const OFFER_TRIP_M := 250.0
const OFFER_AGE_S := 120.0
const OFFER_MOVED_M := 500.0
const PLACES := 14
# Their pay: this and one more for so many metres.
const JOB_FARE := 4
const METRES_A_COIN := 220.0
const FOOD_WORDS: Array[String] = ["grocery", "kiosk", "grill", "pizz", "kebab", "restaurant", "cafe", "bakery", "food"]
const PATH_WIDTH_M := 1.7
const PATH_STEP_M := 1.5
const LIFT_M := 0.14
# Off the path by this much, the way is looked for afresh.
const LOST_M := 18.0
# The hospital's yard is all within so much of where the ambulance stops.
const YARD_M := 48.0
# The waste station's, and how often the nearest one is looked for.
const STATION_YARD_M := 75.0
const STATION_S := 4.0
# For each small bin's worth.
const GARBAGE_FARE := 1.0
# The hearse: how its steps look to the rest, how often the phone looks for the dead, and how long the
# simulation is asked for one.
const HEARSE_STATES: Array[State] = [State.LOOKING, State.FETCHING, State.BOARDING, State.RIDING, State.BOARDING,
	State.FETCHING, State.BOARDING]
const DEAD_AGE_S := 5.0
const ASK_DEAD_S := 3.0
const ASK_S := 1.0
const FARE := 5
# The fare is paid three times for a drive that averages the first share of the vehicle's top speed
# after a moment to get going, twice for the second (90 and 54 km/h in a car), else once.
const MOST_TIMES := 3
const PACE_SHARES: Array[float] = [0.5, 0.3]
const START_S := 6.0
# One passenger in so many likes a drift, and tips one for so many points, up to so much a ride.
const DRIFT_FANS := 2
const DRIFT_POINTS := 150
const MOST_DRIFT_TIP := 6
# Someone who waves this near is shown at the top with where they are going.
const GREET_M := 45.0
# The people have no names in the simulation: each keeps one by their number.
const MEN: Array[String] = ["Antti", "Arvo", "Eero", "Eino", "Esa", "Hannu", "Heikki", "Ilkka", "Jari",
	"Jukka", "Kalle", "Kari", "Lauri", "Mikko", "Niilo", "Olavi", "Onni", "Otto", "Pekka", "Petri",
	"Reijo", "Sami", "Seppo", "Tapio", "Teemu", "Toivo", "Tuomas", "Urho", "Veikko", "Ville"]
const WOMEN: Array[String] = ["Aila", "Aino", "Anneli", "Eeva", "Elina", "Emilia", "Hanna", "Helmi",
	"Hilkka", "Iida", "Inkeri", "Irma", "Johanna", "Kaisa", "Katri", "Kerttu", "Laura", "Leena", "Lempi",
	"Maija", "Marjatta", "Minna", "Oona", "Pirkko", "Ritva", "Saara", "Sanni", "Tuula", "Venla", "Vieno"]

# What people call an ambulance for, and how many calls wait at a time.
# Short enough for a row of the phone.
const AILMENTS: Array[String] = ["Chest pain", "High fever", "Broken arm", "Bad cut", "Dizzy spell",
	"Bee sting", "Stomach pain", "Sauna burn", "Ladder fall", "Short of breath"]
# Those who may walk to the ambulance themselves, and those who may turn out to be well; how often.
const CAN_WALK: Array[String] = ["High fever", "Broken arm", "Bad cut", "Bee sting", "Stomach pain", "Sauna burn"]
const CAN_BE_WELL: Array[String] = ["Chest pain", "Dizzy spell", "Bee sting", "Stomach pain", "Short of breath"]
const WALK_SHARE := 0.5
const WELL_SHARE := 0.25
# What a patient's health loses: for each m/s of a knock over the first few, at most at once, and each
# second at full tilt between trees and over other open ground. The pay falls with it, almost to half,
# and an empty bar fails the job.
const KNOCK_FROM_MPS := 2.0
const KNOCK_HARM := 0.028
const KNOCK_MOST := 0.4
const WOODS_HARM := 0.07
const ROUGH_HARM := 0.018
const ROUGH_FULL_MPS := 12.0
const HURT_PAY := 0.5
const CALLS := 3
# The street sweeper's jobs: a yard counts as clean at this share, or once so much of a large one is.
const CLEAN_SHARE := 0.8
const CLEAN_MOST_M2 := 700.0
const M2_A_COIN := 40.0
const YARD_OFFER_M := 3000.0
# Within so much of its gate the sweeping counts, and so many of its points are looked at a frame.
const GATE_M := 14.0
const SPOTS_A_FRAME := 200
# A passenger asks for the hospital once the knocks of a ride add up to this many m/s: of each what is
# over the first few, and at most so much, so one crash alone is never enough.
const BUMP_FROM_MPS := 4.0
const BUMP_MOST_MPS := 12.0
const UNWELL_MPS := 21.0
const ENOUGH_LINE := "After this journey, I'm not feeling so good.\nI'd rather walk from here."
const ENOUGH_WHY := "Your passenger had enough"
const PATIENT_WHY := "Another ambulance takes the patient from here"
# From this much dirt on the car, more than roads leave, a passenger pays less, down to this share.
const DIRTY_FROM := 0.5
const DIRTY_PAY := 0.6
const DIRTY_LINES: Array[String] = ["Did you drive here through a swamp?", "I hope the seats are cleaner than the doors.",
	"I could write my name on this car.", "Is there a car under all that mud?"]
# The helicopter's calls: from this far, made anew after so far.
const AIR_OFFER_M := 3000.0
const AIR_OFFER_MOVED_M := 1500.0
# Landed and settled for this long; and this near the middle of a helipad.
const LANDED_S := 0.5
const PAD_M := 8.0
# A call by air pays three times within a good flight's time, and twice within so many times it: two
# starts and landings with the walk between them, and the way at this pace.
const AIR_START_S := 30.0
const AIR_PACE_MPS := 28.0
const AIR_TIMES: Array[float] = [1.0, 1.6]
const PATIENT_RING_M := 2.6
# What landing close adds to the pay.
const CLOSE_TIP := 4
# The ambulance: how far behind its middle one stands at its rear doors, where nobody walks through
# it, and how far it may roll before it has left its crew.
const AMBULANCE := Rect2(-1.5, -3.2, 3.0, 7.2)
const DOORS_S := 0.8
const ROLLED_M := 0.5
# So near the medics the ambulance stops for them.
const CREW_M := 25.0

## Someone who waves, rides or walks off.
class Person:
	var id := 0
	var name := ""
	var place := ""
	var likes_drifts := false
	# Too ill to wave.
	var ill := false
	# How the medics take them, a MedicCrew.Care.
	var care := MedicCrew.Care.STRETCHER
	# From the kerb at their destination to its door, and how far along it they are.
	var way := PackedVector3Array()
	var on_way := 0
	# Round the car they got out of, before the rest.
	var detour := PackedVector3Array()
	var stop := Vector3.ZERO
	# How long they have been walking off without a door to go to.
	var off_s := 0.0
	var at := Vector3.ZERO
	var size := 1.0
	var facing := 0.0
	var phase := 0.0
	var wave := 0.0
	# From mid-step at 0 to standing at -1, and on to bent over in pain at -2.
	var stance := -1.0
	var figure: WalkerFigure
	var marker: MeshInstance3D
	var bay: MeshInstance3D

var simulation_node: Node
var state := State.OFF
## Earned since the game began. The city's treasury does not get it.
var earned := 0
var rider: Person
## How well the patient in the ambulance is, 1 at the start of the ride.
var health := 1.0
## What knows the hedges and fences, for someone let out away from a door.
var obstacles: RefCounted

# The job taken from the phone, or empty for someone who waved.
var _job := {}
# Who gets a delivery: waits at their kerb and walks home with it.
var _customer: Person
# Who waits with someone ill, and waves for them.
var _helper: Person
var _work := Work.TAXI
var _resting := false
# How long the call has waited, and how far the drive to it was.
var _call_s := 0.0
var _call_m := 0.0
var _who := ""
var _place := ""
var _fare := FARE
var _goal := Vector3.ZERO
var _phone: JobPhone
var _ailments: Array[String] = []
var _offers_at := Vector3.INF
var _offers_s := INF
var _peek_due := false
var _waving: Array[Person] = []
var _leaving: Array[Person] = []
# Those still to be left undrawn until their own walk ends, and whether the simulation knows.
var _hidden: Array[int] = []
var _told := true
var _look_wait := 0.0
# How long and how far until somebody may wave, and whether somebody did since that was set.
var _rest_s := FIRST_S
var _rest_m := 0.0
var _met := false
var _ask_wait := 0.0
var _speed := 0.0
var _stopped_s := 0.0
var _board_s := 0.0
var _ride_s := 0.0
var _way_m := 0.0
## The top speed of the vehicle driven.
var top_speed_mps := 50.0
## How dirty the vehicle driven is, 0 to 1.
var car_dirt := 0.0
# The passenger's knocks so far, m/s, and whether they have spoken of them and of the dirt.
var _bumps := 0.0
## Whether a point of the ground is swept: set by drive_mode.gd for the street sweeper.
var is_swept := Callable()
# The yard's points not swept yet, how many have been and must be, and where to look next.
var _spots := PackedVector2Array()
var _swept := 0
var _to_sweep := 1
var _next_spot := 0
var _has_remarked := false
var _drift_points := 0
var _tip := 0
var _car := Vector3.ZERO
var _heading := Vector3.FORWARD
var _path := PackedVector3Array()
# In the hospital's yard: the gate, where the ambulance stops, before the door and the door.
var _yard := PackedVector3Array()
var _along := PackedFloat32Array()
var _near := 0
# The helicopter's side of a call; the way someone looks for on foot, and those who wait for it.
var _flight: MedicalFlight
# The medics out for the patient now, and those on their way in at the hospital.
var _crew: MedicCrew
var _crews: Array[MedicCrew] = []
## The ambulance as it is drawn, by drive_mode.gd, how far its or the helicopter's rear doors are open, and whether the
## medics have its stretcher.
var van := Transform3D.IDENTITY
var rear_open := 0.0
var bay_is_empty := false
## Whether the vehicle driven has a shutter at the back to load goods through, and how far it is up.
var has_shutter := false
var shutter_open := 0.0
# Who loads the goods, from the kerb where they wait until they are home and the shutter is down.
var _loader: CargoCrew
# The garbage truck's helper, marks and load, the nearest waste station, and when it is looked for again.
var garbage: GarbageRound
## The hearse's bearers and its job.
var hearse: HearseRound
# The job just chosen on the phone, until the simulation has given it.
var _dead_due := {}
var _dead_s := 0.0
var _hearse_step := HearseRound.Step.FREE
var _station := {}
var _station_s := 0.0
var _has_warned := false
## The passenger's place in the car, once they are at its door.
var seat := TaxiSeat.new()
var _stood := Vector3.INF
# The ambulance drove off from medics who bring nobody.
var _crew_waits := false
var _hospital := {}
# The helipads that serve the hospital: each its middle and its door; and the door landed at.
var _pads := PackedVector3Array()
var _pad_door := Vector3.INF
var _path_mesh: MeshInstance3D
var _goal_bay: MeshInstance3D
var _hud: TaxiHud


func _ready() -> void:
	set_process(false)
	_path_mesh = MeshInstance3D.new()
	var arrows := ShaderMaterial.new()
	arrows.shader = TaxiMark
	arrows.set_shader_parameter("colour", Vector3(UIStyle.HUD_ACCENT.r, UIStyle.HUD_ACCENT.g, UIStyle.HUD_ACCENT.b))
	_path_mesh.material_override = arrows
	_path_mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_path_mesh)
	_goal_bay = _make_bay(UIStyle.HUD_ACCENT)
	_goal_bay.material_override.set_shader_parameter("finish", true)
	_goal_bay.visible = false
	_flight = MedicalFlight.new()
	add_child(_flight)
	hearse = HearseRound.new(simulation_node)
	hearse.told.connect(told.emit)
	hearse.delivered.connect(_pay_hearse)
	add_child(hearse)


## Build the controls without starting a shift.
func prepare_hud(hud: CanvasLayer) -> void:
	if not simulation_node.has_method("get_taxi_fares"):
		return
	if _hud == null:
		_hud = TaxiHud.new()
		hud.add_child(_hud)
		_hud.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_phone = JobPhone.new()
		_phone.is_on = GameSettings.get_value("drive", "jobs", true)
		hud.add_child(_phone)
		_phone.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_phone.accepted.connect(_take)
		_phone.switched.connect(_switch)
		_set_work()
		_show()


func begin(hud: CanvasLayer) -> void:
	prepare_hud(hud)
	if _phone == null:
		return
	_offers_s = INF
	if _phone.is_on or _work == Work.GARBAGE:
		_start()


func _start() -> void:
	_hud.show_total(earned)
	state = State.LOOKING
	_look_wait = 0.0
	_peek_due = true
	hearse.drives = _work == Work.HEARSE
	set_process(true)


func _switch(on: bool) -> void:
	GameSettings.set_value("drive", "jobs", on)
	if on:
		_start()
		_peek_due = false
	else:
		_stop_work()
		_hud.show_total(0)


## What the vehicle takes from here on. A job of the other kind ends.
func serve(work: Work) -> void:
	if work == _work:
		return
	var was := _work
	if state not in [State.OFF, State.LOOKING]:
		_send_loader_home()
		if state == State.BOARDING and was != Work.HELICOPTER:
			state = State.RIDING
		let_out()
	hearse.rest()
	hearse.drives = work == Work.HEARSE and state != State.OFF
	_work = work
	_flight.stop_looking()
	if garbage != null:
		garbage.rest()
	if _phone != null:
		_set_work()
		_show()
		_hud.show_load(-1.0)
		_hud.show_ride("", "")
		if was == Work.GARBAGE:
			_clear_path()
			_yard.clear()
			if not _phone.is_on:
				_stop_work()
		elif work == Work.GARBAGE and state == State.OFF:
			_start()
	if state == State.OFF:
		return
	for person in _waving:
		_forget(person)
		_hidden.erase(person.id)
	_waving.clear()
	_told = false


func _set_work() -> void:
	_phone.work = "Taxi and deliveries" if _work == Work.TAXI else "Yard cleaning" if _work == Work.YARDS \
		else "Funeral home" if _work == Work.HEARSE else "Emergency calls"
	_phone.when_empty = "Nothing nearby right now"
	_phone.show_offers([] as Array[Dictionary])
	_offers_s = INF


## Whether a job is under way, from taking it until it is paid.
func on_job() -> bool:
	return state >= State.FETCHING


## Whether a job has them driving somewhere now.
func on_the_way() -> bool:
	return state == State.FETCHING or state == State.RIDING


func phone_open() -> bool:
	return _phone != null and _phone.is_open


## The phone comes up, or goes away. Nobody calls for a garbage truck.
func toggle_phone() -> void:
	if _phone == null or _work == Work.GARBAGE:
		return
	if _phone.is_open:
		_phone.close()
	else:
		_phone.open()


## The open phone's choice moves, or is taken.
func phone_step(by: int) -> void:
	_phone.step(by)


func phone_press() -> void:
	_phone.press()


func phone_covers(at: Vector2) -> bool:
	return _phone != null and _phone.covers(at)


## Puts the jobs away while the player is not in the car, and takes them up again as they were.
func rest(on: bool) -> void:
	_resting = on
	set_process(not on)
	if on:
		_drop_loader()
		if garbage != null:
			garbage.rest()
	_show()


func _show() -> void:
	visible = not _resting
	if _hud != null:
		if not visible:
			_phone.close()
		_hud.visible = visible
		_phone.visible = visible and _work != Work.GARBAGE


## Closes: everyone is a walker of the city again.
func end() -> void:
	if _phone != null:
		_phone.close()
	_stop_work()


func _stop_work() -> void:
	if state == State.OFF:
		return
	for person: Person in _waving + _leaving + [rider, _customer, _helper] + ([seat.who as Person] if seat.who != rider else []):
		if person != null:
			_forget(person)
	_waving.clear()
	_leaving.clear()
	_dismiss_crew()
	_drop_loader()
	hearse.rest()
	_hearse_step = hearse.step
	_dead_due = {}
	if garbage != null:
		garbage.rest()
	for crew in _crews:
		_forget(crew.patient)
		crew.queue_free()
	_crews.clear()
	seat.clear()
	seat.open = Vector2.ZERO
	rear_open = 0.0
	bay_is_empty = false
	_flight.stop_looking()
	_flight.mark.visible = false
	rider = null
	_customer = null
	_helper = null
	_job = {}
	_yard.clear()
	_forget_ride()
	_hidden.clear()
	_told = false
	_clear_path()
	if _hud != null:
		_hud.show_ride("", "")
	state = State.OFF


## The player ends the job here, unpaid, and a passenger gets out. Whether there was one.
func let_out() -> bool:
	var had := _give_job_up()
	if had:
		told.emit("Job cancelled")
	return had


func _give_job_up() -> bool:
	if _work == Work.HEARSE:
		var had := hearse.give_up()
		if had:
			_hearse_step = hearse.step
			_finish()
		return had
	if state == State.BOARDING and rider == null:
		_send_loader_home()
		_dismiss_crew()
		_finish()
		return true
	if state == State.BOARDING and rider.ill:
		_wait_again()
	if state == State.FETCHING:
		for person in _waving:
			_forget(person)
			_hidden.erase(person.id)
		_waving.clear()
		_dismiss_crew()
		_send_helper_in()
		_send_loader_home()
		_finish()
		return true
	if state != State.RIDING:
		return false
	if _work == Work.HELICOPTER:
		_get_down(Vector3.INF)
		_finish()
		return true
	if rider != null:
		rider.way = PackedVector3Array()
	if _customer != null:
		_forget(_customer)
		_customer = null
	_drop()
	return true


# The way into the nearest building that someone let out here walks to, straight along the pavement on
# the car's right; empty when there is none, and they fade away as they walk off.
func _door_near() -> PackedVector3Array:
	var places: Variant = simulation_node.get_delivery_places(_car, LET_OUT_M, LET_OUT_LOOKS)
	var best := PackedVector3Array()
	if places is bool:
		return best
	var right := Vector3(-_heading.z, 0.0, _heading.x)
	var least := LET_OUT_M
	for place: Dictionary in places:
		var way: PackedVector3Array = place["way"]
		var far := _car.distance_to(way[0])
		if far < least and (way[0] - _car).dot(right) > 0.0 and _is_clear(_car + right * 3.0, way[0]):
			least = far
			best = way
	return best


func _is_clear(from: Vector3, to: Vector3) -> bool:
	if obstacles == null:
		return true
	var steps := maxi(ceili(from.distance_to(to)), 1)
	for i in range(1, steps + 1):
		var at := from.lerp(to, float(i) / steps)
		if not obstacles.hit(Vector2(at.x, at.z), 0.3, at.y).is_empty():
			return false
	return true


## Whether the car, here and this fast, picks someone up or arrives.
func advance(delta: float, car: Vector3, speed: float) -> void:
	if state == State.OFF:
		return
	if car.distance_to(_car) > 0.05 and speed > 1.0:
		_heading = _car.direction_to(car)
	_rest_s -= delta
	_rest_m -= _car.distance_to(car)
	_car = car
	_speed = absf(speed)
	if _work == Work.GARBAGE:
		_collect(delta)
		return
	if _work == Work.HEARSE:
		_drive_hearse(delta)
		return
	if seat.has_doors():
		_move_seat(delta)
	_offers_s += delta
	if state == State.LOOKING:
		_make_offers()
	var goal := Vector3.INF
	var nearest: Person
	if state == State.LOOKING and _work == Work.TAXI:
		_look(delta)
		for person in _waving:
			if goal == Vector3.INF or car.distance_to(person.stop) < car.distance_to(goal):
				goal = person.stop
				nearest = person
	elif state == State.RIDING and _work == Work.YARDS:
		_sweep_yard()
		return
	elif state == State.RIDING:
		goal = _ride(delta)
	elif state == State.FETCHING:
		goal = _fetch(delta)
	elif state == State.BOARDING:
		_board(delta)
		return
	if state == State.LOOKING:
		var greets := nearest != null and nearest.at.distance_to(car) < GREET_M
		_hud.show_ride(nearest.name if greets else "", nearest.place if greets else "")
	var there := goal != Vector3.INF and Vector2(car.x - goal.x, car.z - goal.z).length() < STOP_M
	_stopped_s = _stopped_s + delta if there and absf(speed) < STOP_MPS else 0.0
	if _stopped_s < STOP_S:
		return
	_stopped_s = 0.0
	if state == State.LOOKING:
		# Whoever is getting out does so first.
		if seat.who == null:
			_accept(nearest)
	elif state == State.FETCHING:
		_load_up()
	elif rider != null and rider.ill and LoadingBay.ambulance(_van_here()).open_doors(obstacles).is_empty():
		_stopped_s = -8.0
		told.emit("No room behind the ambulance for the medics")
	else:
		_pay()


# --- People ----------------------------------------------------------------------------------

func _process(delta: float) -> void:
	if not _told:
		_tell()
	if state == State.OFF:
		if _told:
			set_process(false)
		return
	for person in _waving:
		if _crew != null and _crew.holds(person):
			continue
		_turn_to(person, _car)
		person.wave = 0.0 if person.ill else move_toward(person.wave, 1.0, delta * 3.0)
		person.marker.position = person.at + Vector3.UP * (2.75 + 0.12 * sin(Time.get_ticks_msec() * 0.004))
		person.marker.rotation.y += delta * 2.0
		_draw(person)
	_move_crews(delta)
	_move_loader(delta)
	if _helper != null:
		_stand_by(delta)
	if _customer != null and state == State.RIDING:
		_turn_to(_customer, _car)
		_customer.wave = 1.0 if _customer.at.distance_to(_car) < GREET_M else 0.0
		_draw(_customer)
	for person: Person in _leaving.duplicate():
		if _walk_in(person, WALK_MPS * delta) or person.at.distance_to(_car) > LEFT_BEHIND_M:
			_forget(person)
			_leaving.erase(person)
	if state == State.BOARDING and rider != null and not rider.ill and not (seat.who == rider and seat.is_inside()):
		_draw(rider)


func _look(delta: float) -> void:
	_look_wait -= delta
	if _look_wait > 0.0:
		return
	_look_wait = LOOK_S
	# Those who walk off after a ride are the city's again once their own walk ends.
	if _hidden.size() > _waving.size():
		_told = false
	for person: Person in _waving.duplicate():
		if person.at.distance_to(_car) > FORGET_M:
			_forget(person)
			_waving.erase(person)
			_hidden.erase(person.id)
			_told = false
	if not _waving.is_empty():
		_met = true
		return
	if _met:
		_met = false
		var more := 1.0 + randf() * REST_VARIES
		_rest_s = REST_S * more
		_rest_m = REST_M * more
	if _rest_s > 0.0 or _rest_m > 0.0:
		return
	var found: Variant = simulation_node.get_taxi_fares(_car, LOOK_M, TRIP_M, LOOK_AT_MOST)
	if found is bool:
		return
	for fare: Dictionary in found:
		var row: PackedFloat32Array = fare["row"]
		var at := Vector3(row[3], row[7], row[11])
		# Nobody comes out of a building to wave: those call by phone.
		if not fare["walks"] or at.distance_to(_car) < NOT_BESIDE_M or int(fare["id"]) in _hidden:
			continue
		_waving.append(_make_person(fare, row, at))
		_hidden.append(int(fare["id"]))
		_told = false
		_met = true
		return


func _make_person(fare: Dictionary, row: PackedFloat32Array, at: Vector3) -> Person:
	var person := Person.new()
	person.id = fare["id"]
	var chance := absi(hash(person.id))
	person.name = name_of(person.id, fare["type"])
	person.likes_drifts = (chance / 100) % DRIFT_FANS == 0
	person.place = place_name(fare["place"], fare["home"])
	person.way = fare["way"]
	person.stop = fare["stop"]
	person.at = at
	person.size = 1.0 + 0.02 * float((chance / 700) % 3 - 1)
	person.facing = atan2(row[2], row[10])
	person.figure = WalkerFigure.new("woman" if int(fare["type"]) >= 2 else "man", _clothes(chance))
	add_child(person.figure)
	person.marker = MeshInstance3D.new()
	var gem := SphereMesh.new()
	gem.radial_segments = 4
	gem.rings = 1
	gem.radius = 0.22
	gem.height = 0.62
	person.marker.mesh = gem
	var paint := StandardMaterial3D.new()
	paint.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	paint.albedo_color = UIStyle.SIGN_YELLOW
	person.marker.material_override = paint
	person.marker.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(person.marker)
	person.bay = _make_bay(UIStyle.SIGN_YELLOW)
	# Along the kerb, driving on the right.
	var kerb: Vector3 = fare.get("kerb", person.stop)
	var aside := Vector3(kerb.x - person.stop.x, 0.0, kerb.z - person.stop.z).normalized()
	_lay_bay(person.bay, kerb - aside * (BAY_M.x * 0.5 + 0.2), Vector3(aside.z, 0.0, -aside.x))
	_draw(person)
	return person


# What someone wears, by chance.
static func _clothes(chance: int) -> Dictionary:
	return {"top": TOPS[chance % TOPS.size()], "trousers": TROUSERS[(chance / 11) % TROUSERS.size()],
		"layer": LAYERS[(chance / 53) % LAYERS.size()], "hair": HAIR[(chance / 211) % HAIR.size()]}


func _turn_to(person: Person, to: Vector3) -> void:
	person.stance = move_toward(person.stance, -2.0 if person.ill else -1.0, get_process_delta_time() * 3.0)
	person.facing = lerp_angle(person.facing, atan2(to.x - person.at.x, to.z - person.at.z), 0.15)


# Walks `person` that far on towards `to`; the metres left.
func _walk(person: Person, to: Vector3, step: float) -> float:
	_turn_to(person, to)
	person.stance = 0.0
	person.at = person.at.move_toward(to, step)
	person.phase = fposmod(person.phase + step / person.figure.stride_m(1.0, 0.0), 1.0)
	person.wave = 0.0
	_draw(person)
	return Vector2(to.x - person.at.x, to.z - person.at.z).length()


# Down a kerb and up it, to the ground under them.
func _tread(person: Person, delta: float) -> void:
	var ground := DriveGround.height(simulation_node, Vector2(person.at.x, person.at.z), person.at.y)
	if absf(ground - person.at.y) < 1.0:
		person.at.y = move_toward(person.at.y, ground, KERB_MPS * delta)


# One step along the way to the door; whether they are in. Someone let out elsewhere makes for the
# roadside, this side of any hedge or fence, and is gone before they would stand about.
func _walk_in(person: Person, step: float) -> bool:
	if not person.detour.is_empty():
		var left := _walk(person, person.detour[0], step)
		_tread(person, step / WALK_MPS)
		if left < 0.15:
			person.detour.remove_at(0)
		return false
	if person.on_way < person.way.size():
		if _walk(person, person.way[person.on_way], step) < 0.15:
			person.on_way += 1
		return person.on_way >= person.way.size()
	if not person.way.is_empty():
		return false
	person.off_s += step / WALK_MPS
	if person.stop != Vector3.INF:
		var next := person.at.move_toward(person.stop, step)
		var blocked: bool = obstacles != null \
			and not obstacles.hit(Vector2(next.x, next.z), 0.3, next.y).is_empty()
		if blocked or _walk(person, person.stop, step) < 0.15:
			person.stop = Vector3.INF
			person.off_s = maxf(person.off_s, WALKS_OFF_S)
	else:
		person.stance = move_toward(person.stance, -1.0, step / WALK_MPS * 3.0)
		_draw(person)
	person.figure.fade(clampf((person.off_s - WALKS_OFF_S) / FADES_S, 0.0, 1.0))
	return person.off_s >= WALKS_OFF_S + FADES_S


# `at` follows the ground of their way; near a door they are drawn on its steps. One surface read.
func _draw(person: Person) -> void:
	var steps := DriveGround.walked(simulation_node, Vector2(person.at.x, person.at.z), person.at.y).y
	person.figure.transform = Transform3D(Basis(Vector3.UP, person.facing).scaled(Vector3.ONE * person.size),
		person.at + Vector3.UP * steps)
	var ache := clampf(-1.0 - person.stance, 0.0, 1.0)
	person.figure.pose(get_process_delta_time(), person.phase, 1.0 + maxf(person.stance, -1.0), 0.0, person.wave,
		0.0, 0, ACHE_BOW * ache, ache)


func _forget(person: Person) -> void:
	for node: Node in [person.figure, person.marker, person.bay]:
		if is_instance_valid(node):
			node.queue_free()


# Tells the simulation whom not to draw, and forgets those whose own walk has ended.
func _tell() -> void:
	var walking: Variant = simulation_node.set_taxi_riders(PackedInt64Array(_hidden))
	if walking is bool:
		return
	_told = true
	var kept: Array[int] = []
	for id in _hidden:
		if id in walking or (rider != null and rider.id == id):
			kept.append(id)
	_hidden = kept


# --- The ride --------------------------------------------------------------------------------

func _accept(person: Person) -> void:
	rider = person
	_waving.erase(person)
	_told = false
	person.marker.visible = false
	person.bay.visible = false
	if not person.ill:
		_send_helper_in()
	_fare = _job.get("fare", FARE)
	_board_s = 0.0
	state = State.BOARDING
	if person.ill:
		_send_crew(LoadingBay.ambulance(_van_here()), _round_ambulance(), 15.0)


func _board(delta: float) -> void:
	if rider == null and _job.get("kind", "") == "goods":
		_watch_loader()
		return
	if rider == null:
		_take_back()
		return
	if rider.ill:
		if _car.distance_to(_stood) > ROLLED_M and not _crew.in_doorway():
			_wait_again()
		elif _crew.no_way:
			_give_up("ambulance")
		elif _crew.has_found_well():
			_crew.release()
			rider.ill = false
			rider.stance = -1.0
			rider.way = _job["door"]["way"]
			_leaving.append(rider)
			rider = null
			_crew_waits = false
			_hud.show_ride("", "")
			told.emit("Nothing serious, no need for the hospital")
		elif _crew.step == MedicCrew.Step.ABOARD:
			_dismiss_crew()
			var yard: PackedVector3Array = _job["to"].get("yard", PackedVector3Array())
			_set_off(rider.name, rider.place, rider.way[0] if yard.is_empty() else yard[1])
			_yard = yard
			if not yard.is_empty():
				rider.way = yard.slice(2)
		return
	_board_s += delta
	if seat.has_doors():
		_seat_rider(delta)
		return
	var left := _walk(rider, Vector3(_car.x, rider.at.y, _car.z), WALK_MPS * 2.0 * delta)
	if left > 1.3 and _board_s < BOARD_S * 2.5:
		return
	rider.figure.visible = false
	_set_off(rider.name, rider.place, rider.way[0])


# The medics come back with nobody; that visit pays by itself.
func _take_back() -> void:
	if _crew.step == MedicCrew.Step.ABOARD:
		_dismiss_crew()
		_send_helper_in()
		_fare = _job["visit"]
		_ride_s = _call_s
		_tip = 0
		_pay()
	elif _crew_waits:
		_hud.show_ride("Pick up", "The medics", _car.distance_to(_crew.position_now()))
		if _speed < STOP_MPS and _car.distance_to(_stood) > ROLLED_M and _car.distance_to(_crew.position_now()) < CREW_M:
			_crew_waits = false
			_send_crew(LoadingBay.ambulance(_van_here()), _round_ambulance(), 15.0)
	elif (_car.distance_to(_stood) > ROLLED_M and not _crew.in_doorway()) or _crew.no_way:
		if _crew.no_way:
			told.emit("No room behind the ambulance for the medics" if _crew.no_room else "No way through to the ambulance")
			_stood = _car
		else:
			_stood = Vector3.INF
		_crew.leave()
		_crew_waits = true


# To the door, which `seat` opens, and in by it.
func _seat_rider(delta: float) -> void:
	if seat.who != rider:
		seat.take(rider)
	if seat.phase == TaxiSeat.Phase.COMING:
		if rider.at.distance_to(_car) > LEAVES_THEM_M:
			# It drove on without them.
			seat.clear()
			rider.stop = rider.at
			rider.way = PackedVector3Array()
			_leaving.append(rider)
			rider = null
			_finish()
			return
		var to := seat.next_point()
		if to != Vector3.INF:
			_walk(rider, to, BOARD_MPS * delta)
			_tread(rider, delta)
			if _board_s > BOARD_AT_MOST_S:
				seat.hurry()
		else:
			rider.facing = lerp_angle(rider.facing, atan2(_heading.x, _heading.z), 1.0 - exp(-12.0 * delta))
			rider.stance = move_toward(rider.stance, -1.0, delta * 6.0)
	elif seat.phase == TaxiSeat.Phase.SEATED:
		_set_off(rider.name, rider.place, rider.way[0])


# The passenger who gets out walks off from the door.
func _move_seat(delta: float) -> void:
	var person: Person = seat.who
	if not seat.advance(delta, _speed > STOP_MPS):
		return
	seat.clear()
	if person.way.is_empty():
		# Let out early, where the car has come to a stand.
		person.way = _door_near()
		person.stop = _car + Vector3(-_heading.z, 0.0, _heading.x) * 5.0
	person.detour = seat.way_off(person)
	_leaving.append(person)


## Who is on foot about the player's work: passengers, whoever waits with someone ill, the medics.
func people_about() -> PackedVector3Array:
	var found := PackedVector3Array()
	for person: Person in _leaving + [rider, _customer, _helper]:
		var seated: bool = person != null and person == seat.who and seat.is_inside()
		if person != null and not seated and person.figure != null and person.figure.visible:
			found.append(person.at)
	if _crew != null:
		found.append_array(_crew.people())
	return found


## Where the medics are bound, or fetch someone from; infinite while none is out.
func medics_at_work() -> Vector3:
	return rider.at if _crew != null and _crew.visible and rider != null else Vector3.INF


## The car that is driven from now on has its back doors' hinges at `hinges`, zero for none.
func change_car(hinges: Vector4) -> void:
	seat.hinges = hinges
	seat.open = Vector2.ZERO
	# A garbage truck's helper sits there too, and is not a passenger.
	var person := seat.who as Person
	seat.clear()
	if person != null and person != rider:
		_forget(person)
	elif person != null and state == State.RIDING:
		person.figure.visible = false
	if state == State.RIDING and rider != null and not rider.ill and seat.has_doors() and _work == Work.TAXI:
		seat.seat(rider)


# Whoever waits with someone ill waves the machine in, makes room for the medics, and watches them
# and the machine until it is gone.
func _stand_by(delta: float) -> void:
	if state == State.FETCHING and _crew == null:
		_turn_to(_helper, _car)
		_helper.wave = move_toward(_helper.wave, 1.0, delta * 3.0)
		_draw(_helper)
		return
	if state not in [State.FETCHING, State.BOARDING] and _helper.at.distance_to(_car) > WATCH_M:
		_send_helper_in()
		return
	var room := _helper.way[0].move_toward(_helper.way[1], MAKE_ROOM_M) if _helper.way.size() > 1 else _helper.at
	if Vector2(room.x - _helper.at.x, room.z - _helper.at.z).length() > 0.15:
		_walk(_helper, room, WALK_MPS * delta)
		_helper.on_way = 1
		return
	_helper.wave = move_toward(_helper.wave, 0.0, delta * 3.0)
	_turn_to(_helper, _crew.position_now() if _crew != null and _crew.visible else _car)
	_draw(_helper)


# Whoever waited with someone ill goes back in.
func _send_helper_in() -> void:
	if _helper != null:
		_leaving.append(_helper)
		_helper = null


# --- The phone's jobs ------------------------------------------------------------------------

# Makes the phone's list anew when it is old, or was made somewhere else.
func _make_offers() -> void:
	var moved_m := AIR_OFFER_MOVED_M if _work == Work.HELICOPTER else OFFER_MOVED_M
	if _offers_s < OFFER_AGE_S and _car.distance_to(_offers_at) < moved_m:
		return
	# Not under the player's eyes.
	if _phone.is_open and _offers_s < INF and not _phone.offers.is_empty():
		return
	if _work == Work.YARDS:
		_offer_yards()
		return
	if _work == Work.HEARSE:
		_offer_dead()
		return
	if _work != Work.TAXI:
		_make_calls()
		return
	var places: Variant = simulation_node.get_delivery_places(_car, OFFER_M, PLACES)
	var callers: Variant = simulation_node.get_taxi_fares(_car, OFFER_M, OFFER_TRIP_M, LOOK_AT_MOST)
	if places is bool or callers is bool:
		return
	_offers_s = 0.0
	_offers_at = _car
	var homes: Array = places.filter(func(p: Dictionary) -> bool: return p["zone"] == "residential")
	var shops: Array = places.filter(func(p: Dictionary) -> bool: return p["zone"] == "commercial")
	var works: Array = places.filter(func(p: Dictionary) -> bool: return p["zone"] == "industrial")
	var kitchens := shops.filter(func(p: Dictionary) -> bool: return _sells_food(p["place"]))
	var list: Array[Dictionary] = []
	for i in 2:
		_offer_delivery(list, "food", kitchens, homes)
	_offer_delivery(list, "goods", works, works + shops)
	callers = callers.filter(func(fare: Dictionary) -> bool:
		return fare["stop"].distance_to(_car) > LOOK_M and int(fare["id"]) not in _hidden)
	if not callers.is_empty():
		var caller: Dictionary = callers.pick_random()
		var metres: float = caller["stop"].distance_to(caller["way"][0]) * 1.3
		list.append({"kind": "taxi", "title": name_of(caller["id"], caller["type"]),
			"detail": "to " + _mid_line(place_name(caller["place"], caller["home"])),
			"way": distance_text(metres), "fare": _job_fare(metres), "from": caller["stop"], "caller": caller})
	_phone.show_offers(list)
	if _peek_due:
		_peek_due = false
		_phone.peek()


# The yards to sweep near here that are still dirty.
func _offer_yards() -> void:
	var yards: Variant = simulation_node.get_yards_to_sweep(_car, YARD_OFFER_M, CALLS * 2)
	if yards is bool:
		return
	_offers_s = 0.0
	_offers_at = _car
	var list: Array[Dictionary] = []
	for yard: Dictionary in yards:
		var spots: PackedVector2Array = yard["spots"]
		var need := mini(ceili(spots.size() * CLEAN_SHARE), int(CLEAN_MOST_M2))
		# Every few points tell enough.
		var clean := 0
		for i in range(0, spots.size(), 7):
			clean += int(is_swept.is_valid() and is_swept.call(spots[i]))
		if clean * 7 > need / 4 or list.size() >= CALLS:
			continue
		var metres: float = yard["stop"].distance_to(_car) * 1.3
		list.append({"kind": "yard", "title": place_name(yard["place"], ""), "detail": "clean the yard",
			"way": distance_text(metres), "fare": _job_fare(metres) + roundi(need / M2_A_COIN),
			"from": yard["way"][0], "spots": spots, "need": need})
	_phone.show_offers(list)
	if _peek_due:
		_peek_due = false
		_phone.peek()


# The yard's share swept counts from the gate on; done, it pays.
func _sweep_yard() -> void:
	for i in mini(SPOTS_A_FRAME, _spots.size()):
		_next_spot = _next_spot % _spots.size()
		if is_swept.call(_spots[_next_spot]):
			_swept += 1
			_spots[_next_spot] = _spots[-1]
			_spots.resize(_spots.size() - 1)
			if _spots.is_empty():
				break
		else:
			_next_spot += 1
	_hud.show_ride("Clean the yard", _place, -1.0, 0, 1, 0.0, INF, -1.0, minf(float(_swept) / _to_sweep, 1.0))
	if _swept >= _to_sweep:
		_pay()


# The emergency calls: someone ill at a door near here, and the hospital nearest to them.
func _make_calls() -> void:
	var by_air := _work == Work.HELICOPTER
	var places: Variant = simulation_node.get_delivery_places(_car, AIR_OFFER_M if by_air else OFFER_M, PLACES)
	var hospital: Variant = simulation_node.get_nearest_hospital(_car)
	if places is bool or hospital is bool:
		return
	_offers_s = 0.0
	_offers_at = _car
	_phone.when_empty = "The city has no hospital" if hospital.is_empty() else "All is well right now"
	var list: Array[Dictionary] = []
	if not hospital.is_empty():
		_ailments = AILMENTS.duplicate()
		_ailments.shuffle()
		places.shuffle()
		places = places.filter(func(from: Dictionary) -> bool:
			return minf(from["stop"].distance_to(hospital["stop"]), from["stop"].distance_to(_car)) * 1.3 >= TRIP_M)
		if by_air:
			_phone.show_offers(list)
			_look_from_above(places, hospital)
			return
		for from: Dictionary in places.slice(0, CALLS):
			list.append(_call_from(from, hospital, 1.3))
	_phone.show_offers(list)
	if _peek_due:
		_peek_due = false
		_phone.peek()


# The offer of a call from `from`, its way `detour` times the straight one.
func _call_from(from: Dictionary, hospital: Dictionary, detour: float) -> Dictionary:
	var ride: float = from["stop"].distance_to(hospital["stop"]) * detour
	var there: float = from["stop"].distance_to(_car) * detour
	var id: int = from["id"]
	var where := place_name(from["place"], "")
	if from["zone"] == "residential":
		where = name_of(id, id % 4) + "'s home"
	var ailment: String = _ailments.pop_back()
	var care := MedicCrew.Care.STRETCHER
	if _work == Work.AMBULANCE:
		if ailment in CAN_BE_WELL and randf() < WELL_SHARE:
			care = MedicCrew.Care.WELL
		elif ailment in CAN_WALK and randf() < WALK_SHARE:
			care = MedicCrew.Care.WALKS
	return {"kind": "patient", "title": ailment, "detail": where,
		"way": distance_text(there), "fare": _job_fare(there + ride), "visit": _job_fare(there), "from": from["stop"],
		"door": from, "to": hospital, "care": care}


# Someone ill and whoever called wait at the kerb of the offer's door.
func _put_out_patient(offer: Dictionary) -> void:
	var door: Dictionary = offer["door"]
	var to: Dictionary = offer["to"]
	var kerb: Vector3 = door["way"][0]
	var aside := (kerb - (door["stop"] as Vector3)) * Vector3(1.0, 0.0, 1.0)
	var along := Vector3(aside.z, 0.0, -aside.x).normalized()
	var id: int = door["id"]
	var patient := _make_person({"id": id, "type": id % 4, "way": to["way"], "stop": door["stop"],
		"kerb": kerb, "place": to["place"], "home": ""}, _standing_row(id, kerb), kerb)
	patient.ill = true
	patient.care = offer.get("care", MedicCrew.Care.STRETCHER)
	_waving.append(patient)
	var beside := kerb - along * 0.9
	_send_helper_in()
	_helper = _make_person({"id": id + 1, "type": (id + 1) % 4, "way": door["way"], "stop": door["stop"],
		"place": "", "home": ""}, _standing_row(id + 1, beside), beside)
	_helper.marker.visible = false
	_helper.bay.visible = false


# The drawn row of someone the simulation does not have, by their number.
static func _standing_row(id: int, at: Vector3) -> PackedFloat32Array:
	var look := fposmod(absf(hash(id)) / 1000.0, 1.0)
	return PackedFloat32Array([1, 0, 0, at.x, 0, 1, 0, at.y, 0, 0, 1, at.z, 0, look, 0, 0])


# Adds a delivery between two places far enough apart, if there is one not listed yet.
func _offer_delivery(list: Array[Dictionary], kind: String, froms: Array, tos: Array) -> void:
	for _try in 12:
		if froms.is_empty() or tos.is_empty():
			return
		var from: Dictionary = froms.pick_random()
		var to: Dictionary = tos.pick_random()
		var metres: float = from["stop"].distance_to(to["stop"]) * 1.3
		if from["id"] == to["id"] or metres < OFFER_TRIP_M \
				or list.any(func(offer: Dictionary) -> bool: return offer.get("to", {}).get("id") == to["id"]):
			continue
		var place := place_name(to["place"], "")
		if kind == "food":
			place = name_of(to["id"], to["id"] % 4) + "'s home"
		list.append({"kind": kind, "title": place_name(from["place"], ""), "detail": "to " + place,
			"way": distance_text(metres), "fare": _job_fare(metres), "from": from["stop"], "to": to,
			"home": from["way"], "place": place})
		return


static func _sells_food(place: String) -> bool:
	return FOOD_WORDS.any(func(word: String) -> bool: return place.to_lower().contains(word))


static func _job_fare(metres: float) -> int:
	return JOB_FARE + roundi(metres / METRES_A_COIN)


static func _mid_line(place: String) -> String:
	return place.to_lower() if place in ["Home", "A friend's home", "Across town"] else place


static func distance_text(metres: float) -> String:
	return "%d m" % roundi(snappedf(metres, 10.0)) if metres < 995.0 else "%.1f km" % (metres / 1000.0)


## The name someone keeps by their number; walker bodies 2 and 3 are women's.
static func name_of(id: int, type: int) -> String:
	var names := WOMEN if type >= 2 else MEN
	return names[absi(hash(id)) % names.size()]


# Takes `offer`: whoever waved is let be, and the way leads to where it starts.
func _take(offer: Dictionary) -> void:
	if state == State.BOARDING:
		return
	if state != State.LOOKING:
		let_out()
	if offer["kind"] == "hearse":
		_fare = offer["fare"]
		# Asked until the simulation answers.
		_dead_due = offer
		return
	for person in _waving:
		_forget(person)
		_hidden.erase(person.id)
	_waving.clear()
	_job = offer
	_phone.show_offers(_phone.offers.filter(func(other: Dictionary) -> bool: return other != offer))
	if offer.has("caller"):
		var fare: Dictionary = offer["caller"]
		var row: PackedFloat32Array = fare["row"]
		_waving.append(_make_person(fare, row, Vector3(row[3], row[7], row[11])))
		_hidden.append(int(fare["id"]))
	elif offer["kind"] == "patient":
		_put_out_patient(offer)
		if _work == Work.HELICOPTER:
			_call_out(offer)
			return
	elif offer["kind"] == "goods" and has_shutter:
		_put_out_loader()
	_told = false
	_goal = offer["from"]
	_call_s = 0.0
	_call_m = 0.0
	_way_m = _car.distance_to(_goal) * 1.3
	_ask_wait = 0.0
	_clear_path()
	state = State.FETCHING


# On the way to where the job starts; the place to stop.
func _fetch(delta: float) -> Vector3:
	var left := _follow(delta)
	if _job["kind"] == "patient":
		_call_s += delta
	if _job["kind"] == "yard":
		_hud.show_ride("Clean the yard", _job["title"], left)
		if _car.distance_to(_goal) < GATE_M:
			_fare = _job["fare"]
			_place = _job["title"]
			_spots = _job["spots"].duplicate()
			_to_sweep = _job["need"]
			_swept = 0
			_next_spot = 0
			_tip = 0
			_ride_s = INF
			_clear_path()
			_play("pickup")
			state = State.RIDING
		return Vector3.INF
	_hud.show_ride("Pick up", _job["title"], left)
	return _path[-1] if _path.size() > 1 else _goal


func _load_up() -> void:
	if _job["kind"] == "patient" and _crew != null and _crew.no_way and _car.distance_to(_stood) < ROLLED_M:
		return
	if _job.has("caller") or _job["kind"] == "patient":
		_accept(_waving[0])
		return
	_fare = _job["fare"]
	if _job["kind"] == "goods" and has_shutter:
		if _loader == null:
			_put_out_loader()
		if not _loader.no_way or _car.distance_to(_stood) > ROLLED_M:
			_stood = _car
			_loader.lorry = _van_here()
			_loader.load_up()
			state = State.BOARDING
		return
	var to: Dictionary = _job["to"]
	if _job["kind"] == "food":
		var type: int = to["id"] % 4
		var at: Vector3 = to["way"][0]
		_customer = _make_person({"id": to["id"], "type": type, "way": to["way"], "stop": to["stop"],
			"place": "", "home": ""}, _standing_row(to["id"], at), at)
		_customer.marker.visible = false
		_customer.bay.visible = false
	_set_off(_job["title"], _job["place"], to["way"][0])


# They wait with the goods at the kerb, from the moment the job is taken.
func _put_out_loader() -> void:
	_drop_loader()
	_loader = CargoCrew.new(simulation_node, obstacles, _job["home"])
	add_child(_loader)


func _send_loader_home() -> void:
	if _loader != null and _loader.holds_lorry():
		_drop_loader()
	elif _loader != null and _loader.step != CargoCrew.Step.HOME:
		_loader.go_home()


func _drop_loader() -> void:
	shutter_open = 0.0
	if _loader != null:
		_loader.queue_free()
		_loader = null


func _move_loader(delta: float) -> void:
	if _loader == null:
		shutter_open = 0.0
		return
	_loader.lorry = _van_here()
	_loader.advance(delta)
	shutter_open = _loader.shutter
	if _loader.is_done() or (state in [State.LOOKING, State.RIDING] and _loader.position_now().distance_to(_car) > LEFT_BEHIND_M):
		_drop_loader()


# The goods come in by the back, unless the lorry drives off or stands where nobody can.
func _watch_loader() -> void:
	_hud.show_ride("Pick up", _job["title"])
	if _loader.is_loaded():
		_set_off(_job["title"], _job["place"], _job["to"]["way"][0])
		return
	if _loader.no_way:
		told.emit("No room behind the truck to load it" if _loader.no_room else "No way through to the back of the truck")
	elif not has_shutter or (_car.distance_to(_stood) > ROLLED_M and not _loader.holds_lorry()):
		_loader.wait_here()
		_stood = Vector3.INF
	else:
		return
	_stopped_s = 0.0
	_ask_wait = 0.0
	_clear_path()
	state = State.FETCHING


# The passenger or the goods are in: from here on the time counts.
func _set_off(who: String, place: String, goal: Vector3) -> void:
	_who = who
	_place = place
	_goal = goal
	_play("pickup")
	# With someone ill the drive to them counts too.
	_ride_s = _call_s
	_call_m = _way_m if _job.get("kind", "") == "patient" else 0.0
	_ask_wait = 0.0
	_drift_points = 0
	_tip = 0
	health = 1.0
	_forget_ride()
	_way_m = _call_m + _car.distance_to(_goal) * 1.3
	_clear_path()
	state = State.RIDING


# Moves along the way; its end, or the door until there is one.
func _ride(delta: float) -> Vector3:
	_ride_s += delta
	var left := _follow(delta)
	if _has_fare():
		if car_dirt > DIRTY_FROM and not _has_remarked:
			_has_remarked = true
			said.emit(DIRTY_LINES[absi(hash(rider.id)) % DIRTY_LINES.size()])
		# The passenger has had enough and the job has failed: they get out as soon as the car stands.
		if _bumps >= UNWELL_MPS and (seat.has_doors() or _speed < STOP_MPS):
			said.emit(ENOUGH_LINE)
			_hud.show_failed(ENOUGH_WHY)
			_give_job_up()
			return Vector3.INF
	_hud.show_ride(_who, _place, left, _pay_now(), _times(), _hold(), INF, health if _has_patient() else -1.0)
	return _path[-1] if _path.size() > 1 else _goal


# Keeps the way to the goal on the road; the metres left.
func _follow(delta: float) -> float:
	_ask_wait -= delta
	var left := _car.distance_to(_goal)
	var lost := true
	if _path.size() > 1:
		lost = _follow_path() > LOST_M
		left = maxf(_along[-1] - _along[_near], 0.0)
	# In the yard no road leads on.
	if lost and _ask_wait <= 0.0 and (_yard.is_empty() or left > _yard_m()):
		_ask_wait = ASK_S
		var way: Variant = simulation_node.get_taxi_route(_car, _goal if _yard.is_empty() else _yard[0])
		if way is Dictionary and not way.is_empty():
			var first := _path.is_empty()
			var points: PackedVector3Array = way["points"]
			if not _yard.is_empty():
				points.append_array(_yard.slice(0, 4 if _work == Work.GARBAGE else 2))
			_lay_path(points, way.get("to_kerb_m", 0.0) if _yard.is_empty() else 0.0)
			if first:
				_way_m = _call_m + _along[-1]
	return left


func _yard_m() -> float:
	return STATION_YARD_M if _work == Work.GARBAGE else YARD_M


# --- Garbage ---------------------------------------------------------------------------------

## Gives the garbage truck its helper; `bins` are those drawn in the city.
func take_garbage(bins: Node3D) -> void:
	garbage = GarbageRound.new(simulation_node, bins, seat, _make_bay, _lay_bay)
	garbage.told.connect(told.emit)
	garbage.emptied.connect(_pay_load)
	add_child(garbage)


func _collect(delta: float) -> void:
	if garbage == null:
		return
	garbage.obstacles = obstacles
	garbage.advance(delta, van, _speed)
	_station_s -= delta
	if _station_s <= 0.0 and garbage.cargo > 0:
		_station_s = STATION_S
		var answer: Variant = simulation_node.get_nearest_waste_station(_car)
		if answer is Dictionary:
			_station = answer
			var yard: PackedVector3Array = _station.get("yard", PackedVector3Array())
			garbage.tip_at = yard[3] if yard.size() > 3 else Vector3.INF
			garbage.tip_nose = yard[3].direction_to(yard[2]) if yard.size() > 3 else Vector3.ZERO
			if garbage.is_full() and _station.is_empty() and not _has_warned:
				_has_warned = true
				told.emit("The truck is full and the city has no waste station by a street")
	if not garbage.is_full() or garbage.holds_still() or _station.is_empty():
		if not _path.is_empty() or not _yard.is_empty():
			_clear_path()
			_yard.clear()
		_hud.show_ride("", "")
		_hud.show_load(float(garbage.cargo) / GarbageRound.FULL)
		return
	_yard = _station["yard"]
	_goal = _yard[3]
	_hud.show_load(-1.0)
	_hud.show_ride("Truck full", "Waste station", _follow(delta))


func _pay_load(load_size: int) -> void:
	_has_warned = false
	var pay := maxi(roundi(load_size * GARBAGE_FARE), 1)
	earned += pay
	_play("paid")
	paid.emit()
	_hud.show_money(pay, "")
	_hud.show_total(earned)


# --- The hearse ------------------------------------------------------------------------------

func _drive_hearse(delta: float) -> void:
	hearse.obstacles = obstacles
	hearse.advance(delta, van, _speed)
	_offers_s += delta
	if not _dead_due.is_empty():
		_dead_s += delta
		if hearse.take(_dead_due) or _dead_s > ASK_DEAD_S:
			_dead_due = {}
			_dead_s = 0.0
			_offers_s = INF
	if hearse.step != _hearse_step:
		_hearse_step = hearse.step
		_clear_path()
		_ask_wait = 0.0
		_stopped_s = 0.0
		state = HEARSE_STATES[_hearse_step]
		if state in [State.FETCHING, State.RIDING]:
			_goal = hearse.goal()
	if hearse.step == HearseRound.Step.FREE:
		_hud.show_ride("", "")
		_make_offers()
		return
	if hearse.step == HearseRound.Step.SPILT:
		# The way follows it until it lies still.
		_goal = hearse.goal()
		if hearse.spilt_m() < HearseRound.FETCH_BACK_M:
			# The two walk from here: no arrows lead to it.
			_clear_path()
			_hud.show_ride(hearse.job["name"], "The coffin")
		else:
			_hud.show_ride(hearse.job["name"], "The coffin", _follow(delta), 0)
		if hearse.can_fetch_back():
			hearse.arrive()
		return
	var pay := _fare if hearse.is_calm() else 0
	if state == State.BOARDING:
		_hud.show_ride(hearse.job["title"], hearse.job["detail"] if hearse.step == HearseRound.Step.LOADING else "Cemetery" if hearse.step == HearseRound.Step.UNLOADING else "The coffin")
		return
	var fetches := state == State.FETCHING
	_hud.show_ride(hearse.job["title"] if fetches else hearse.job["name"], hearse.job["detail"] if fetches else "Cemetery",
		_follow(delta), 0 if fetches else pay)
	var goal := _path[-1] if _path.size() > 1 else _goal
	var there := Vector2(_car.x - goal.x, _car.z - goal.z).length() < STOP_M and _speed < STOP_MPS
	_stopped_s = _stopped_s + delta if there and not hearse.has_tried_here() else 0.0
	if _stopped_s >= STOP_S:
		_stopped_s = 0.0
		hearse.arrive()


# Those who died and wait to be fetched.
func _offer_dead() -> void:
	var answer: Variant = hearse.waiting(_car, CALLS)
	if answer is bool:
		return
	# Somebody may die at any time: looked for more often than other jobs.
	_offers_s = maxf(OFFER_AGE_S - DEAD_AGE_S, 0.0)
	_offers_at = _car
	_phone.when_empty = "Nobody is waiting right now" if answer["has_cemetery"] else "The city has no cemetery"
	var list: Array[Dictionary] = []
	for dead: Dictionary in answer["dead"]:
		list.append(_dead_offer(dead, _car))
	var had_none := _phone.offers.is_empty()
	_phone.show_offers(list)
	if not list.is_empty() and (_peek_due or had_none):
		_peek_due = false
		_phone.peek()


func _dead_offer(dead: Dictionary, car: Vector3) -> Dictionary:
	var home: Dictionary = dead["home"]
	var who := name_of(home["id"], int(home["id"]) % 4)
	var there: float = home["stop"].distance_to(car) * 1.3
	var on: float = home["stop"].distance_to(dead["cemetery"]["stop"]) * 1.3
	return {"kind": "hearse", "title": "The deceased", "detail": who + "'s home", "name": who,
		"way": distance_text(there), "fare": _job_fare(there + on), "from": home["stop"], "dead": dead}


## The player sits in the hearse by the cemetery and has taken `dead` from the simulation already.
func go_for_dead(dead: Dictionary) -> void:
	if state == State.OFF:
		# They asked for this job; the setting stays as it is.
		_phone.is_on = true
		_start()
	var offer := _dead_offer(dead, dead["cemetery"]["stop"])
	_fare = offer["fare"]
	hearse.set_out(offer)


func _pay_hearse(calm: bool) -> void:
	_offers_s = INF
	if not calm:
		return
	earned += _fare
	paid.emit()
	_hud.show_money(_fare, "")
	_hud.show_total(earned)


## It speeds up and turns so hard for `delta` s, m/s2.
func swayed(delta: float, ahead: float, sideways: float) -> void:
	if _work == Work.HEARSE:
		hearse.swayed(delta, ahead, sideways)


# The second of the ride at which the multiplier drops for the `step`th time.
func _drop_s(step: int) -> float:
	if _work == Work.HELICOPTER:
		return (AIR_START_S + _way_m / AIR_PACE_MPS) * AIR_TIMES[step]
	return START_S + _way_m / (top_speed_mps * PACE_SHARES[step])


# The fare's multiplier if the ride ended now.
func _times() -> int:
	for step in PACE_SHARES.size():
		if _ride_s < _drop_s(step):
			return MOST_TIMES - step
	return 1


# The share left of the time the multiplier holds; 0 for the plain fare, which stays.
func _hold() -> float:
	var step := MOST_TIMES - _times()
	if step >= PACE_SHARES.size():
		return 0.0
	var from := _drop_s(step - 1) if step > 0 else 0.0
	return clampf(inverse_lerp(_drop_s(step), from, _ride_s), 0.0, 1.0)


func _pay_now() -> int:
	var pay := _fare * _times() + _tip
	if _has_patient():
		return maxi(roundi(pay * lerpf(HURT_PAY, 1.0, health)), 1)
	return maxi(roundi(pay * _clean_share()), 1) if _has_fare() else pay


# The share of the fare a passenger pays in a car this dirty.
func _clean_share() -> float:
	return remap(maxf(car_dirt, DIRTY_FROM), DIRTY_FROM, 1.0, 1.0, DIRTY_PAY)


# Whether a taxi's passenger is in the car.
func _has_fare() -> bool:
	return state == State.RIDING and _work == Work.TAXI and rider != null


func _has_patient() -> bool:
	return state == State.RIDING and _work == Work.AMBULANCE and rider != null and rider.ill


## The vehicle was knocked at `mps`, or came down so fast.
func knocked(mps: float) -> void:
	if _work == Work.HEARSE:
		hearse.knocked(mps)
	elif _has_patient():
		_worsen(minf(maxf(mps - KNOCK_FROM_MPS, 0.0) * KNOCK_HARM, KNOCK_MOST))
	elif _has_fare():
		_bumps += clampf(mps - BUMP_FROM_MPS, 0.0, BUMP_MOST_MPS)


## It goes off the road for `delta` s, between trees or in the open.
func shaken(delta: float, in_woods: bool) -> void:
	if _work == Work.HEARSE:
		hearse.shaken(delta)
	elif _has_patient():
		_worsen((WOODS_HARM if in_woods else ROUGH_HARM) * minf(_speed / ROUGH_FULL_MPS, 1.0) * delta)


# At nothing the job has failed: others take the patient over, and this ambulance is free.
func _worsen(by: float) -> void:
	health = maxf(health - by, 0.0)
	if health > 0.0:
		return
	_hud.show_failed(PATIENT_WHY)
	_forget(rider)
	rider = null
	_finish()


## A drift of `points` was driven: a passenger who likes that tips for it. Nobody pays less for one.
func drifted(points: int) -> void:
	if state != State.RIDING or rider == null or not rider.likes_drifts:
		return
	_drift_points += points
	_tip = mini(_drift_points / DRIFT_POINTS, MOST_DRIFT_TIP)


func _pay() -> void:
	var pay := _pay_now()
	earned += pay
	_play("paid")
	paid.emit()
	var times := _times()
	var why: Array[String] = []
	if times > 1:
		why.append("×%d for speed" % times)
	if _has_fare() and _clean_share() < 0.95:
		why.append("less for the dirty car")
	if _work == Work.HELICOPTER and _tip > 0:
		why.append("+%d for landing close" % _tip)
	_hud.show_money(pay, ", ".join(why))
	_hud.show_total(earned)
	_drop()


## What the player reads for a destination: a building's name without its size, side or number, their
## own home, or someone else's.
static func place_name(place: String, home: String) -> String:
	if home == "own":
		return "Home"
	if home == "other":
		return "A friend's home"
	if place.strip_edges() == "":
		return "Across town"
	var words := Array(place.split(" ", false))
	while words.size() > 1 and (str(words[-1]).is_valid_int() or words[-1] in ["Left", "Right"]):
		words.pop_back()
	if words.size() > 1 and words[0] == "Small":
		words.pop_front()
	return " ".join(PackedStringArray(words))


func _drop() -> void:
	if _work == Work.HELICOPTER:
		_get_down(_pad_door)
		_finish()
		return
	if rider != null and rider.ill:
		var bay := LoadingBay.ambulance(_van_here())
		var way := rider.way.duplicate()
		if way.is_empty():
			way.append(_van_here() * Vector3(3.0, 0.0, 6.5))
		_stood = _car
		var crew := _new_crew()
		crew.bay = bay
		crew.bring_by(rider, FootWay.new(simulation_node, obstacles, bay.doors()[0], PackedVector3Array([way[0]]), _round_ambulance()), way)
		rider = null
	if rider != null and seat.who == rider and seat.is_inside():
		rider.stop = Vector3.INF
		seat.leave()
		rider = null
	if rider != null:
		var out := Vector3.ZERO
		if rider.way.is_empty():
			rider.way = _door_near()
		if rider.way.is_empty():
			# To the right, where the pavement is.
			out = Vector3(-_heading.z, 0.0, _heading.x) * 1.4
			rider.stop = _car + out * 3.0
		else:
			out = (rider.way[0] - _car).limit_length(1.4)
		rider.at = _car + Vector3(out.x, 0.0, out.z)
		rider.figure.visible = true
		_leaving.append(rider)
		rider = null
	if _customer != null:
		_leaving.append(_customer)
		_customer = null
	_finish()


# How the ride went, which must not follow the player into the next job, whatever its kind.
func _forget_ride() -> void:
	_bumps = 0.0
	_has_remarked = false


# Free for the next job.
func _finish() -> void:
	_send_helper_in()
	_job = {}
	_yard.clear()
	_call_s = 0.0
	_call_m = 0.0
	_forget_ride()
	_clear_path()
	_hud.show_ride("", "")
	_look_wait = 2.0
	_peek_due = true
	_offers_s = INF
	_told = false
	_flight.mark.visible = false
	state = State.LOOKING


# --- By air ----------------------------------------------------------------------------------

## One step of the jobs from the helicopter, a HelicopterBody.
func advance_flight(delta: float, machine: Node3D) -> void:
	if state == State.OFF:
		return
	_flight.machine = machine
	_flight.simulation_node = simulation_node
	_flight.obstacles = obstacles
	_car = machine.at
	_offers_s += delta
	match state:
		State.LOOKING:
			_make_offers()
			_add_call()
		State.FETCHING:
			_fly_there(delta, machine)
		State.BOARDING:
			_walk_aboard(delta, machine)
		State.RIDING:
			_fly_back(delta, machine)


# Starts to look for calls that can be flown to; each is added to the phone as it is found.
func _look_from_above(places: Array, hospital: Dictionary) -> void:
	if (hospital["pads"] as PackedVector3Array).is_empty():
		_phone.when_empty = "The hospital has no helipad"
		return
	_phone.when_empty = "Listening for calls"
	_hospital = hospital
	_flight.look_for_calls(places, hospital)


func _add_call() -> void:
	if not _flight.is_looking():
		return
	var found := _flight.look()
	if not found.is_empty():
		_phone.show_offers(_phone.offers + ([_call_from(found, _hospital, 1.0)] as Array[Dictionary]))
		if _phone.offers.size() >= CALLS:
			_flight.stop_looking()
		if _peek_due:
			_peek_due = false
			_phone.peek()
	if not _flight.is_looking() and _phone.offers.is_empty():
		_phone.when_empty = "No open ground near a call"
		_phone.queue_redraw()


# The call is taken: the mark goes up over whoever is ill, and the time runs for the whole way.
func _call_out(offer: Dictionary) -> void:
	_flight.stop_looking()
	_told = false
	var patient := _waving[0]
	patient.marker.visible = false
	patient.bay.visible = false
	_fare = offer["fare"]
	_pads = offer["to"]["pads"]
	_goal = patient.at
	_ride_s = 0.0
	_stopped_s = 0.0
	_way_m = _car.distance_to(_goal) + _goal.distance_to(_pads[0])
	_tip = 0
	_clear_path()
	_mark_patient()
	state = State.FETCHING


func _mark_patient() -> void:
	_flight.mark.show_at(_goal, PATIENT_RING_M, 2.75, UIStyle.SIGN_YELLOW)
	_flight.mark.show_reach([MedicalFlight.CLOSE_M, MedicalFlight.WALK_M], UIStyle.SIGN_YELLOW)


func _show_flight(who: String, place: String) -> void:
	var to := Vector2(_goal.x - _car.x, _goal.z - _car.z)
	var bearing := 0.0
	var camera := get_viewport().get_camera_3d()
	if camera != null:
		var ahead := -camera.global_basis.z
		bearing = Vector2(ahead.x, ahead.z).angle_to(to)
	_hud.show_ride(who, place, to.length(), _pay_now(), _times(), _hold(), bearing)


# Whether the machine has stood within `reach` of `at` long enough.
func _has_landed(delta: float, machine: Node3D, at: Vector3, reach: float) -> bool:
	var near := Vector2(at.x - _car.x, at.z - _car.z).length() < reach
	_stopped_s = _stopped_s + delta if near and machine.on_ground else 0.0
	return _stopped_s >= LANDED_S


func _fly_there(delta: float, machine: Node3D) -> void:
	_ride_s += delta
	_show_flight("Pick up", _job["title"])
	if _crew != null and _crew.step == MedicCrew.Step.WAITING and _goal != _waving[0].at:
		_goal = _waving[0].at
		_mark_patient()
	if _crew == null:
		_flight.survey(_goal)
	if not machine.on_ground and _crew != null:
		_crew.no_way = false
	if (_crew != null and _crew.no_way) or not _has_landed(delta, machine, _goal, MedicalFlight.WALK_M):
		return
	_stopped_s = 0.0
	_tip = CLOSE_TIP if Vector2(_goal.x - _car.x, _goal.z - _car.z).length() < MedicalFlight.CLOSE_M else 0
	rider = _waving.pop_back()
	_send_crew(_flight.bay(), _flight.keep_off(), MedicalFlight.ROUND_M, _flight.known_ground())
	state = State.BOARDING


# The medics bring whoever is ill aboard; the time stands still meanwhile.
func _walk_aboard(_delta: float, machine: Node3D) -> void:
	_show_flight("Pick up", _job["title"])
	if not machine.on_ground:
		_wait_again()
		return
	if _crew.no_way:
		_give_up("helicopter")
		return
	if _crew.step != MedicCrew.Step.ABOARD:
		_flight.mark.visible = _flight.mark.visible and _crew.step < MedicCrew.Step.LIFTING
		return
	_dismiss_crew()
	_who = _job["title"]
	_place = rider.place
	_goal = _pads[0]
	_stopped_s = 0.0
	_play("pickup")
	_flight.mark.show_at(_goal, PAD_M, 7.0, UIStyle.HUD_ACCENT, true)
	state = State.RIDING


# The medics cannot get to the patient from where the machine stands: it has to move.
func _give_up(machine: String) -> void:
	told.emit(("No room behind the %s for the medics" if _crew.no_room else "No way through to the %s") % machine)
	_wait_again()
	_crew.no_way = true


# The machine left without them: the medics and the patient wait where they are.
func _wait_again() -> void:
	_crew.leave()
	_waving.append(rider)
	_goal = rider.at
	_stopped_s = 0.0
	if _work == Work.HELICOPTER:
		_mark_patient()
	else:
		_clear_path()
		_ask_wait = 0.0
	rider = null
	state = State.FETCHING


func _fly_back(delta: float, machine: Node3D) -> void:
	_ride_s += delta
	_show_flight(_who, _place)
	for i in range(0, _pads.size(), 2):
		var over := _car.y - _pads[i].y
		if absf(over) < 2.0 and Vector2(_pads[i].x - _car.x, _pads[i].z - _car.z).length() < PAD_M:
			_pad_door = _pads[i + 1]
			if _has_landed(delta, machine, _pads[i], PAD_M):
				_stopped_s = 0.0
				if _flight.bay().open_doors(obstacles).is_empty():
					_stopped_s = -8.0
					told.emit("No room behind the helicopter for the medics")
					return
				_pay()
			return
	_stopped_s = 0.0


# The medics bring the patient out and in by `door`; infinite where they are only let out.
func _get_down(door: Vector3) -> void:
	_stood = _car
	var bay := _flight.bay()
	var beside := bay.open_doors(obstacles)
	if beside.is_empty():
		_forget(rider)
		rider = null
		return
	var crew := _new_crew()
	crew.bay = bay
	if door.is_finite():
		var nearer := beside[0] if beside[0].distance_to(door) < beside[-1].distance_to(door) else beside[-1]
		crew.bring_by(rider, _flight.way_out(nearer, door))
	else:
		crew.bring_by(rider, null)
	rider = null


# --- The medics ------------------------------------------------------------------------------

# Sends the crew for the patient, or those already out on from where they are.
func _send_crew(bay: LoadingBay, keep_off: Array[FootWay.KeepOff], detour: float,
		known: FootWay = null) -> void:
	_stood = _car
	if _crew == null:
		_crew = MedicCrew.new(simulation_node, obstacles)
		add_child(_crew)
	_crew.bay = bay
	_crew.fetch(rider, keep_off, detour, known)


func _dismiss_crew() -> void:
	if _crew != null:
		_crew.queue_free()
		_crew = null


func _new_crew() -> MedicCrew:
	var crew := MedicCrew.new(simulation_node, obstacles)
	add_child(crew)
	_crews.append(crew)
	return crew


func _move_crews(delta: float) -> void:
	var open := false
	bay_is_empty = false
	for crew in _all_crews():
		open = open or (crew.wants_doors() and _car.distance_to(_stood) < ROLLED_M)
		bay_is_empty = bay_is_empty or (crew.visible and crew.care == MedicCrew.Care.STRETCHER)
	rear_open = move_toward(rear_open, 1.0 if open else 0.0, delta / DOORS_S)
	for crew in _all_crews():
		crew.doors_open = rear_open
		crew.advance(delta)
	for crew: MedicCrew in _crews.duplicate():
		if crew.is_done() or (crew.step == MedicCrew.Step.LEFT and crew.position_now().distance_to(_car) > LEFT_BEHIND_M):
			_forget(crew.patient)
			crew.queue_free()
			_crews.erase(crew)


func _all_crews() -> Array[MedicCrew]:
	var all := _crews.duplicate()
	if _crew != null:
		all.append(_crew)
	return all


## Whether the machine waits: somebody is in its doorway, or getting in or out.
func holds_still() -> bool:
	if _work == Work.GARBAGE:
		return garbage != null and garbage.holds_still()
	if _work == Work.HEARSE:
		return hearse.holds_still()
	return seat.phase in [TaxiSeat.Phase.ENTERING, TaxiSeat.Phase.LEAVING] or (_loader != null and _loader.holds_lorry()) or _all_crews().any(func(crew: MedicCrew) -> bool: return crew.in_doorway())


## Whether the helicopter waits on the ground for its medics, who are out for whoever is ill.
func waits_for_medics() -> bool:
	return _work == Work.HELICOPTER and state == State.BOARDING and _crew != null and not _crew.no_way


## The driver wants to go on.
func call_back() -> void:
	if _work == Work.GARBAGE and garbage != null:
		garbage.call_back()


func _van_here() -> Transform3D:
	if van != Transform3D.IDENTITY:
		return van
	return Transform3D(Basis.looking_at(Vector3(_heading.x, 0.0, _heading.z).normalized()), _car)


func _round_ambulance() -> Array[FootWay.KeepOff]:
	var place := FootWay.KeepOff.new()
	place.at = Vector2(_car.x, _car.z)
	place.yaw = atan2(-_heading.x, -_heading.z)
	place.rect = AMBULANCE
	return [place]


# Nothing in the air: there only the rotor is heard.
func _play(id: String) -> void:
	if _work == Work.HELICOPTER:
		return
	var sound := get_node_or_null("/root/Sound")
	if sound != null:
		sound.play("world.taxi." + id)


# --- Marks on the road -----------------------------------------------------------------------

# A stretch of lane that lights up. _lay_bay puts it down.
func _make_bay(colour: Color) -> MeshInstance3D:
	var bay := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(BAY_M.x + 1.0, 1.0, BAY_M.y + 1.0)
	bay.mesh = box
	var material := ShaderMaterial.new()
	material.shader = TaxiBay
	material.set_shader_parameter("colour", Vector3(colour.r, colour.g, colour.b))
	material.set_shader_parameter("half_m", BAY_M * 0.5)
	bay.material_override = material
	bay.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(bay)
	return bay


# Lays `bay` with its middle at `at`, along `ahead`, on the slope of the road there.
func _lay_bay(bay: MeshInstance3D, at: Vector3, ahead: Vector3) -> void:
	var way := Vector3(ahead.x, 0.0, ahead.z).normalized()
	if way == Vector3.ZERO:
		way = Vector3.FORWARD
	var reach := BAY_M.y * 0.4
	way.y = (_road_y(at + way * reach) - _road_y(at - way * reach)) / (2.0 * reach)
	bay.position = Vector3(at.x, _road_y(at), at.z)
	bay.basis = Basis.looking_at(way)


# The road's height beside `at`, not that of a bridge over it.
func _road_y(at: Vector3) -> float:
	var y: float = simulation_node.get_surface_below(Vector2(at.x, at.z), at.y + 1.0)
	return y if is_finite(y) else at.y


func _clear_path() -> void:
	_path.clear()
	_along.clear()
	_near = 0
	_path_mesh.visible = false
	_goal_bay.visible = false


# How far the car is from the way, having moved on along it.
func _follow_path() -> float:
	var best := INF
	for i in range(maxi(_near - 4, 0), mini(_near + 40, _path.size())):
		var far := Vector2(_path[i].x - _car.x, _path[i].z - _car.z).length()
		if far < best:
			best = far
			_near = i
	_path_mesh.material_override.set_shader_parameter("car_m", _along[_near])
	return best


# Lays the arrows along `line`, its corners rounded, and lights the kerb `to_kerb_m` right of its end.
func _lay_path(line: PackedVector3Array, to_kerb_m := 0.0) -> void:
	_clear_path()
	if line.size() < 2:
		line = PackedVector3Array([line[0], line[0] + Vector3(0.1, 0.0, 0.0)]) if line.size() == 1 else line
	var points := PackedVector3Array([line[0]])
	var spare := 0.0
	for i in range(1, line.size()):
		var length := line[i - 1].distance_to(line[i])
		var at := PATH_STEP_M - spare
		while at < length:
			points.append(line[i - 1].lerp(line[i], at / length))
			at += PATH_STEP_M
		spare = length - (at - PATH_STEP_M)
	points.append(line[-1])
	for _pass in 4:
		var before := points.duplicate()
		for i in range(1, points.size() - 1):
			points[i] = (before[i - 1] + before[i] + before[i + 1]) / 3.0
	if not _yard.is_empty():
		for i in points.size():
			if points[i].distance_to(points[-1]) < _yard_m():
				points[i].y = DriveGround.height(simulation_node, Vector2(points[i].x, points[i].z), points[i].y)
	_path = points
	var vertices := PackedVector3Array()
	var uvs := PackedVector2Array()
	var along := 0.0
	for i in points.size():
		if i > 0:
			along += points[i].distance_to(points[i - 1])
		_along.append(along)
		var way := points[mini(i + 1, points.size() - 1)] - points[maxi(i - 1, 0)]
		var side := Vector3(-way.z, 0.0, way.x).normalized() * PATH_WIDTH_M * 0.5
		for across: float in [-1.0, 1.0]:
			vertices.append(points[i] + side * across + Vector3.UP * LIFT_M)
			uvs.append(Vector2(across, along))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLE_STRIP, arrays)
	_path_mesh.mesh = mesh
	_path_mesh.material_override.set_shader_parameter("car_m", 0.0)
	_path_mesh.material_override.set_shader_parameter("end_m", along)
	_path_mesh.visible = true
	var arrives := points[-1] - points[maxi(points.size() - 4, 0)]
	var right := Vector3(-arrives.z, 0.0, arrives.x).normalized()
	_lay_bay(_goal_bay, points[-1] + right * maxf(to_kerb_m - BAY_M.x * 0.5 - 0.2, 0.0), arrives)
	_goal_bay.visible = true
