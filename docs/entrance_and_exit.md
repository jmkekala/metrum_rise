# Metrum Rise - Building Entrance and Exit System

This document describes the current building entrance/exit behavior in the Rust simulation, why it has become brittle, and the recommended replacement architecture.

The target audience is future work on `simulation/economy/agents/` and `simulation/buildings/allocator/`. This is a standalone reference linked from `docs/project.md`; `project.md` tracks implementation status, while this file owns the detailed entrance/exit design and implementation spec.

This document is now intended to be a deterministic implementation spec for the entrance/exit rewrite. If the implementation changes, update this file and `docs/project.md` together so they stay aligned.

## Parking rounds

[`PARK-01`](traffic.md#parking-supply-park-01) owns public supply, persistent parked cars, edit
towing and the standalone lot. [`PARK-02`](traffic.md#the-itinerary-park-02) implements resident
ownership/custody and `WalkToCar → PullOut → Drive → PullIn → WalkToDoor` in the existing access FSM. The two
pedestrian legs end at the actual bay and door respectively. The drive joins/leaves at the lot's
driveway curb; pull-out uses the ordinary lane-entry claim/hold and pull-in uses
`try_network_detach`. Retained swept-path interpolation connects each bay and driveway outside
the network. Only `WalkToDoor` enters the destination building; a debug assertion rejects a
resident or move-in car arrival at a door.

Move-ins choose car ownership at their paced departure using the saved mobility seed,
housing density and stable carrier identity (the household record does not yet exist). This
decision and the same vehicle are adopted by the household at materialization, without rerolling.
A free home-catchment bay is reserved before entry: `Drive → PullIn → WalkToDoor`. If none
is free, the household walks from the external connection and its car stays unavailable off-map.
Carless households use that same pedestrian arrival. A freight truck never enters a building: it
stands in a dock or at the building's kerb stop, a door point moved 1.4 m inside the door side's
kerb on the door's road connection ([kerb deliveries](traffic.md#kerb-deliveries-and-the-dock-queue-park-36-as-built), `PARK-36`).
Stored cars use a separate carrier with the same `Drive → PullIn` legs from an external
connection. It reserves before entry, commits occupancy only at the bay and retires there;
there is no walking driver or building arrival. Supply events consider at most eight cars,
then schedule a continuation; parked and off-map cars have no polling pass. Loading preserves
in-flight custody and scheduled wake cursors, and cannot fill a free bay instantly.

Destination reservations commit at departure in deterministic agent order. Origin occupancy
is released after lane entry, and pull-in converts destination reservation to occupancy in the
same resource phase. Edits cancel removed reservations and recover from actual positions.
Ownership, borrower, phase, reservations and scheduled retries survive save/load (format 118,
no migration). Moving and parked cars come from one snapshot. Economy commute,
shopping and service quotes use the same itinerary and actual custody; a proposed shopping
return starts at the proposed parked bay. Destination parking is within 400 m walking time;
the walk to the actual car has no additional distance cap. Returning home releases custody
while retaining the car's last bay.

The [parking spec](traffic.md#parking) records bounds, cache memory and acceptance. Freight plans to the door's lane point, always as a car (since `PARK-36` round 2; the door-to-door planner walked a short trip), and its access path ends at the kerb stop instead of the door (`PARK-36`). `TRAFFIC-13` and `TRAFFIC-15` remain dependencies of the shared detach
function; parking does not add an alternate detach path.

### The lane hop of a lot or yard manoeuvre (`PARK-29`)

Recorded 2026-11-21 with the drawn turns of the lot route
([`traffic.md`](traffic.md#drawn-turns-park-29-as-built)), which leave this hop as it was.

**As built.** A lot or yard access is two-sided where a vehicle may cross to it
([lanes to cross](#lanes-to-cross-park-32-as-built), `PARK-32`), and same-side only elsewhere: a
car or truck then joins and leaves the outermost lane of its own side's direction. The hop is the
manoeuvre's first leg (pull-in) or last (pull-out): from
the lane point, on that lane's centre line abreast the road connection (the connection's station
projected on the lane), to the road connection, 5 cm inside the outer edge of the side band. On a
two-lane street (3.5 m lanes, 1.5 m sidewalks) it runs square to the road for 3.2 m: half the lane
and the sidewalk.

- **Pull-in.** The car leaves its lane when its movement reaches the planned detach distance;
  `try_network_detach` puts it at the lane point (an overshoot of up to one step is set back) and
  off the lane. A truck bound for a yard detaches at the gate's lane point with no dock yet and
  stands there while the same tick's parking phase gives it one.
- **Pull-out.** The mirror: along the hop to the lane point, then, on the tick it reaches it with
  the slot clear (`lane_attach_slot_clear`, `claim_lane_entry`), on the lane at the attach
  distance, which is the lane point in plan.
- **Held at the lane point** (the slot busy): the car stands lane-less in the network state with
  its attach pending.

Until `PARK-31` the snapshot drew the switch as a turn on the spot (about 90° between two
snapshots, the render smoother showing it at once: a change of height owner, lane to ground, is
never blended) and the held car facing a fixed world direction (`Vector3::BACK`). The gate turn
below replaces both in the drawn pose; the simulation is as above.

**The gate turn (`PARK-31`), as built 2026-11-22** (landed on `dev` 2026-11-22;
`simulation/parking/turns/gate.rs`). Drawn pose only: positions, ticks, saves and the
determinism records are unchanged.

1. **The arc.** The lane's direction at the lane point is the turn's virtual leg and the hop is
   taken square to it on the lot's side (`LOT_HAND`: same-side access puts every lot right of its
   lane's travel), so the turn is a quarter circle of radius `R` by body class: car 2.5 m,
   anything of `VEHICLE_FREIGHT_DELIVERY` 6 m (the lot's own bend radii; the wider freight
   radius is the owner's "not too tight for trucks": it starts 6 m before the gate). Its `2R` of
   route maps linearly onto it, split at the lane point: there the vehicle is at the arc's middle,
   `(√2 - 1) R` from the lane point (car 1.04 m, truck 2.49 m), `0.29 R` toward the kerb (0.73 m,
   1.76 m), turned 45°, whichever side of the switch it is on. The estate's front wheels reach
   the 35° lock on the car's arc, the pilot truck's on its own (`atan(L / R)` above it).
2. **On the lane.** A car on its planned detach lane within `R` before the detach distance, on
   the route's last visit (the detach rule's own check), heading for a lot place (`Drive`, not a
   kerbside place) or a yard (`None` with `freight_gate`), or within `R` past its planned attach
   distance on the route's first lane, out of a lot place (`Drive`) or as a freight carrier
   (`None`), is drawn on the arc's lane half as an offset from its own lane pose in that pose's
   frame: on a curved lane the arc bends with the lane, starts at the lane pose exactly and ends
   at the arc's middle in the lane point's frame, where the off-lane half starts. A lane change
   from the attach lane keeps the offset on its blended pose. Steer from the arc (`atan(L / R)`,
   to the lock), indicators by the lane rules as before; the drawn travel the roll reads is
   continuous across the switch. A car waiting for a busy detach slot stands at the arc's middle
   facing along it.
3. **Off the lane.** The hop half runs from the arc's middle to the pose the lot's rounded line
   (`PARK-29`) gives `R` along the route from the lane point, on a cubic tangent to both with a
   circle's handles: on a square hop at least `R` long the same quarter circle, and where the
   route bends sooner (a yard's first leg along the road, 1.6 m in) straight onto the lot's line
   past that bend, which it no longer draws, rather than doubling back to the hop. A car held at
   its attach point and a truck waiting at its gate for a dock stand at the arc's middle facing
   along it. A freight carrier's trip keeps no record of the dock it left once it is on its lane
   (`after_freight_pull_out`), so the lane test cannot tell a yard from a door: a freight carrier
   leaving a door turns on the same arc (its access path's last leg as the hop). It keeps only the
   side of its lane it joined from (`joined_from_left`, [`PARK-41`](#the-side-a-truck-joined-from-park-41)).
4. **Cost and bounds.** Every lane car's pose pays two column reads and compares against its lane
   (the planned detach and attach lanes); only within reach of its own lane point does it read
   its trip, route and class, then O(1). No new pass, structure or allocation. The camera cull
   widens car lane boxes by `GATE_LANE_OFFSET_M` (2.5 m) and tests every off-lane car's stored
   position widened by `MAX_DRAWN_OFFSET_M` (34.3 m, a loose bound of the hop half: the
   off-lane offsets the tests and stills show stay under 2.6 m). Measured on the prepared 10k
   city: [`traffic.md`](traffic.md#drawn-turns-park-29-as-built).
5. **Limits.** A freight carrier refused a dock at its gate (`ToKerb` since `PARK-36`, rare) leaves
   the arc's middle for the lane point in one snapshot. A truck backing out of a dock it neither leaves
   forward nor backed into, or backing into a tail-in dock, still turns its nose about at the
   switch (a cusp: it changes between backing and driving; the line stays smooth). The truck's
   8 m body swings its tail about 0.5 m over the centre line of a two-lane street at the lane
   point, and its nose crosses the lot edge within 1.95 m of the gate's centre line (inside every
   4 m gate); the car stays in its own lane. The lane half is drawn at the lane's height, so a
   truck's wheels over the kerb are grounded only from the lane point on.

#### The side a truck joined from (`PARK-41`)

Found by the user in play, 2026-12-02; built the same day on branch `park-41` (for review). Drawn
pose only: positions, ticks and the `SIM-02` day records are unchanged.

**The bug.** A truck leaving a yard, or a door's kerb stop (`PARK-36`), and turning left across
the near lane to the far one (`PARK-32`) was drawn on the left-hand gate arc up to its lane point
and, from the snapshot it joined the lane, on the right-hand one: mirrored about the lane, as if it
came from the far kerb. On the fixture below its drawn point jumped 3.57 m and its heading 90.8°
in one 0.1 s tick while it moved 0.1 m. Trucks turning right and every car were drawn
continuously.

**Cause.** `gate_hand` (`nodes/sim/core/snapshot.rs`) reads the side of the access from where it
meets the road: a car's place kerb (`trip.source`, which its trip keeps while it drives), a
truck's door (`current_building`). At the lane point the egress sets `current_building` to none
(on the road) and `after_freight_pull_out` empties a yard trip, so a truck on its lane, or held at
its lane point, had nothing to read and fell back to `LOT_HAND`, the right (`PARK-32` point 10
recorded this as a limit). A car's trip keeps its place, so only trucks flipped.

**Fix.** A freight carrier's trip row keeps `joined_from_left`. The egress writes it when the truck
reaches its lane point, before a pull-out's yard trip is emptied (`after_freight_pull_out`
carries it) and before a hold at the lane point: whether the access lies left of the lane's
travel, from the access's road side and the lane's direction along that road
(`access_left_of_lane`: `side` 1 is left of the road's geometry, so such an access lies left of a
forward lane, and one of `side` -1 left of a backward lane, as for the far lane across the road
or a one-way road's left kerb). `gate_hand` reads it for a truck leaving whose building is gone. The cost is
O(1) at each join and one more field read in `gate_hand`, which runs only within the arc's reach
of a lane point; no allocation. The row keeps its 56 bytes: `route_capacity` (a route's node
budget) becomes a `u32`, saved as the same number, and the new field is serde default and not
written when false, so the save format is unchanged (`SAVE-14`); a truck's row saves it from a
join from the left until its next join, which writes it again. Nothing else reads it.

**Measured** (fresh, 2026-12-02, release `metrum-game`, `dev` with the tool's new operations
against the branch): a scene spec on a level two-lane street from -250 to 250 m (packs `test`),
two `machinery_factory_1` lots on side 1 at -80 and 80 m, two `house_1` lots on side -1 at -215
and 215 m; a truck each way between the factories out of their docks, a third out of the west one's
kerb stop (its dock taken), a resident's car each way between the houses; then `drive` 90 s. The
largest turn of the drawn heading in one 0.1 s tick within 12 m of each vehicle's lane point, on
its way out:

| Vehicle | Out of | Turns | `dev` | Branch |
| --- | --- | --- | --- | --- |
| truck 0 | dock, west factory | left, across | 90.8° (3.57 m in 0.1 m) | 6.7° |
| truck 1 | dock, east factory | right | 6.7° | 6.7° |
| truck 2 | kerb stop, west factory | left, across | 92.7° | 6.7° |
| truck 3 | kerb stop, east factory | right | 45.0° (`PARK-42`) | 45.0° |
| car 4 | driveway, west house | right | 12.2° | 12.2° |
| car 5 | driveway, east house | left, across | 12.2° | 12.2° |

At truck 0's join (tick 117) `dev` drew the heading from 45.8° to -45.0°, the branch to 45.0°
(0.8°, the drawn point 0.08 m on). The simulated positions and phases of all 1,531 rows, every
row of the other four vehicles and trucks 0 and 2 off the lane are bitwise the same on both
builds; the saves differ by the new field of trucks 0 and 2. `SIM-02`: the four envelope runs'
56 day fingerprints are those of `dev`'s record (`tools/game.py compare sim02 --base recorded`).

**Timing** (level F, 2026-12-02 13:25-13:32, `./run.sh --timing --level F`, eight workers on the
performance cores; control `dev` with the tool's commit, both release test builds; one rerun of
the 32× rows, the first rows of each run flagged noisy). Every metric is level with the control:
30k 1× mean 1.472 against 1.468 ms, p99.9 3.71 against 3.63, worst unpreempted frame 5.01 against
4.28 (better), agent and snapshot components within 0.7 %; 30k 32× mean 3.905 against 3.867 ms
(rerun 3.967 against 3.944), p99.9 9.80 against 9.27 (rerun 9.02 against 9.02), worst
unpreempted 7.65 against 7.63 (rerun 7.58 against 7.75). The 30k 1× acceptance passes on both
sides. The 30k 32× acceptance fails on p99.9 in every row of both sides in both runs (control 8.53
to 9.85 ms, branch 8.73 to 9.65; one control row also over 8 ms unpreempted), so the miss is the
control's as much as the branch's, not this change's.
On the branch every way out but truck 3's keeps the gate turn tests' bound (the drawn heading
turns at most 1.3 radians a metre moved plus 5° a tick, the drawn point moves at most 1.6 times
as far as the simulated one plus 5 cm); its largest turns come on the lane at the arc's end, under
15° a tick. Test: `trucks_and_cars_turn_out_left_and_right_continuously` (`nodes/sim/core/tests/
parking/gate_turn.rs`, the same scene without truck 3), which fails on `dev` at truck 0's join
(the drawn point 3.58 m on for 0.12 m moved). Tool:
`metrum-game`'s `truck`, `commuter` and `drive` operations ([agent tools](agent_tools.md#metrum-game)).

**Left open (`PARK-42`).** A truck pulling out of a kerb stop on its own side (truck 3) still jumps
45° and 2.49 m at its first lane snapshot, on `dev` and the branch: its way out from its kerb stop
(1.4 m inside the kerb, `PARK-36`) to its lane point is 0.35 m (`metrum-game query trips`), so it
has no room for the off-lane half of the 6 m arc, and the lane half starts at the arc's middle.

#### The pull-over of a landing (`ECON-82`)

A building without a dock may carry one paved strip along its lot's front
([`asset_editor.md`](asset_editor.md)). A freight truck loads there, off the driving lane, instead
of at its kerb stop (`PARK-36`). Code: `simulation/economy/agents/tick/access/pull_over.rs`.

- **Nothing is planned or stored for it.** The stand, the lane point where a truck leaves the lane
  and the one where it joins it again follow from the strip, the entrance and the near lane
  (`pull_over_stand`). A truck uses the strip when its planned lane distance is exactly the
  swing's own. The one stored value is `joined_from_pull_over` on its parking trip, written to a
  save only when set: it keeps the gate turn (`PARK-41`) from being drawn after a swing.
- **The swing** is one cubic curve each way, tangent to the lane and to the strip, of 12.5 m
  radius and at least 12 m long. Truck and trailer are drawn along it as driven.
- **Who uses it.** Every truck that comes or leaves by the near lane, which a truck with a trailer
  always does (`PARK-49`). A rigid truck that leaves across the road by the far lane keeps the
  kerb stop. So does every truck at a strip with no room for the swings.
- **The next truck** waits at the kerb behind the first one's trailer. It leaves by the strip as
  well: joining the lane from its own kerb place, it would drive through the first truck while
  that one still swings out.
- **A road edit** while a truck stands there changes nothing for it. One swinging out goes into
  the lot's books and is sent again. One swinging in loses its plan and gets the same one again
  when it stands on the swing the edited road still allows; it then drives as if nothing had been
  edited. Where the edit leaves no such swing (a junction beside the strip), it drives on without a
  lane point: straight to where the swing would have ended and along the strip to the stand, since
  only there is its trailer off the lane too. It loads there and leaves as from a kerb stop. Where
  the near lane itself is gone, it ends where it stands.
- **Cost.** A city without a pull-over pays one flag test of the asset registry at each point that
  asks. With one, a truck on its last road solves the swing in O(1), without an allocation.

Tests: `nodes/sim/core/tests/parking/docks/pull_over.rs`.

#### A door on a turning circle's rim (`ROAD-149`)

A building attached to its road at exactly the end a turning circle lies at (`RimEnd::at`,
[`parcels.md`](parcels.md#73-order-of-work) 7.3) has its door on the rim. Its entrance is resolved
once, as every other, and carries one flag (`ENTRANCE_ON_RIM`).

- **Lanes.** It holds the road's arriving and its leaving lane at the disc's mouth, whichever side of
  the rim it lies on. Vehicles detach at the arriving lane's end and join at the leaving lane's
  start; the loop round the disc is not offered for that node (`loops_from`).
- **Way.** A car goes from the mouth over the disc's centre to the kerb cut and on along the lot's own
  drive. The centre is the first point of its place's stored way, so the way and its time need no
  rule of their own.
- **Kerb stop.** 1.4 m inside the rim's kerb straight before the door (`RimEnd::inside_kerb`), the
  same for every truck that waits there.
- **Walkers** go straight between the door and the walk at the mouth.

Tests: `nodes/sim/core/tests/road_turning_circles/houses.rs`.

#### Lanes to cross (`PARK-32`), as built

Built 2026-11-23 on branch `park-32` (not landed). A simulation change: routes, positions and
arrival ticks move.

1. **Where.** One crossing rule (`lane_crossing`): on a road without a raised median (the edge's
   own policy, `ROAD-80`: a raised median is how a player forbids crossing), the far lane
   crosses at most `MAX_CROSSED_LANES` (1) vehicle lane to reach the access's kerb, at a station
   `CROSSING_JUNCTION_CLEARANCE_M` from both ends of every vehicle lane of the road: one truck
   length, 8 m, since `PARK-37` (15 m before; a gate exactly 8.0 m away counts, the test allowing
   1 mm of float slack).
   Lanes are counted across the road by `lane_idx`. Lots, driveways, docks and freight gates
   are two-sided exactly where the rule holds (`BuildingAllocator::vehicle_access_at`) and
   same-side elsewhere: both sides of a 1+1 road away from its junctions, the far kerb of a
   two-lane one-way road, and anywhere on a one-way road's only lane (nothing crossed, nothing
   waits); a 4-lane road stays same-side. A kerbside place on a two-way road stays same-side;
   one on a one-way road whose lanes do not serve its kerb takes the same rule. A building door,
   with the `PARK-34` and `PARK-36` kerb stops (the door's entrance), keeps the reach it had
   before: both sides on any road without a raised median. Where the rule holds a door's far
   side is crossed as below; elsewhere (two or more lanes, or within 8 m of a lane end) it is
   crossed as before `PARK-32`, with no gap test and no hold, so no door loses access. Before,
   every lot, driveway and yard was same-side (a lot left of a one-way road's lane had no car
   access at all).

   **`PARK-37`, measured** (2026-11-27, branch `park-37`). The 15 m sized "a truck and a car
   behind it wait between the crossing and the mouth"; on the short blocks of the user's town
   (dump 2026-11-27: 15 roads, all 1+1, lanes 40 to 155 m) it refused 8 of 17 freight gates,
   among them the grocery's (14.25 m from the lanes' end) and its food factory's (8.6 m), so the
   grocery's supply drove two blocks round. At 8 m a crossing truck's body (half 4 m) stands
   clear of the mouth; a car coming off the connector onto the crossed lane, which the gap test
   does not see, is held on the connector by the entry-slot test or stopped short behind it
   (tested on a 1+1 road between T junctions, the car arriving at every moment around the
   crossing). Gates 3 to 5 m from a lane end stay same-side (the owner's choice, no placement
   rule); bends and dead ends count as lane ends like junctions. The dump replayed 10 days at
   4x from its load (debug test build, the analysis's probe on a copy of the save and packs):

   | | 15 m (`dev`) | 8 m |
   | --- | --- | --- |
   | freight gates two-sided | 9 of 17 | 13 of 17 |
   | truck departures across the road | 128 of 290 (44 %) | 144 (50 %) |
   | truck legs at a two-sided access, leaving / entering | 185 / 181 (64 % / 62 %) | 237 / 234 (82 % / 81 %) |
   | truck-km, mean truck trip | 132.8 km, 458 m in 45.7 s | 127.2 km, 439 m in 43.5 s |
   | food factory `b26` to the grocery `b42`, and back | 615 m, 445 m | 160 m, 165 m |
   | `b26` / `b42` departures on the far lane | 0 of 17 / 0 of 8 | 8 of 17 / 8 of 8 |
   | longest wait to cross, give-ups | 6.1 s, 0 | 6.1 s, 0 |
   | car legs across the road (of 205) | 103 | 103 |

   The 30k test city has no docks; there the change reaches car lots between 8 and 15 m from
   a lane end. Fresh 30k city, 15 days, days 4 to 18, the lane-entry audit with
   `METRUM_AUDIT_FRESH=1 METRUM_AUDIT_DAYS=15`, eight workers, release test binaries of `dev`
   34ab58f67 and the branch (mean a day, the day range in brackets):

   | 30k, days 4 to 18 | `dev` | 8 m |
   | --- | --- | --- |
   | car trips, mean trip | 27,352; 1,243 m in 152 s | 27,409; 1,239 m in 151 s |
   | truck trips, mean trip | 4,503; 2,264 m in 242 s | 4,513; 2,245 m in 239 s |
   | car / truck trips crossing entering | 43.7 % / 45.1 % | 44.1 % / 45.3 % |
   | waits to cross entering, mean, longest | 3,180, 4.5 s, 29.9 s | 3,211, 4.5 s, 29.9 s |
   | waits to cross leaving, mean, longest | 5,026, 4.6 s, 397 s | 5,122, 4.8 s, 259 s |
   | give-ups entering | 177 (104 to 243) | 173 (91 to 217) |
   | give-ups leaving | 84 (47 to 136) | 123 (75 to 172) |
   | full lanes | 11.1 (1 to 54) | 12.3 (0 to 47) |
   | trucks stationary 240 / 720 min | 57 (0 to 517) / 8.4 (0 to 71) | 65 (0 to 639) / 6.4 (0 to 68) |
   | cars stationary 240 min | 0 | 0.07 (one, day 14) |
   | trip failures, wait cycles | 0, 0 | 0, 0 |

   Traced (a throwaway build of the audit counting by the access's distance to its road's
   nearest lane end, its day lines otherwise equal to the branch's): the leaving give-ups over
   `dev`'s range are all at the newly two-sided accesses 8 to 15 m from a lane end, 39 a day
   against 92 crossings a day there (85 a day at 15 m and more, `dev`'s 84). There a car
   waits its 30 s and then leaves on the near lane as `dev` sent it at once; near a mouth the
   far lane's slot lies in the junction's queue more often. Entering give-ups there: 7 a day.
   The trucks stationary 240 min over `dev`'s worst day are day 13's freight surge, as on
   `dev`: trucks waiting for a first lane at the border entry nodes (842 over an hour against
   `dev`'s 701 that day); the one car over 240 min was not traced to its place: day 14 is the
   branch's road-jam day (cars over an hour behind a leader on a lane or connector: 48 at the
   day's end), which `dev` has on day 13 (85).

   Timing (level F, 2026-11-27, C B B C, eight workers on the performance cores, each binary
   its own snapshot cache): the 30k 1× day is level (mean 1.722 to 1.738 ms, +0.9 %; p99, p99.9
   and the worst unpreempted frame lower). The 30k 32× day (day 13) is a miss: mean 4.003 to
   4.169 ms (+4.1 %), p99 7.02 to 7.38 (+5.1 %), agent +4.3 %, slot +5.9 %; worst unpreempted
   frame 7.68 to 7.41. Eight more rows on the control's day-12 city (C B B C twice, the branch
   binary on the same city): mean 4.122 to 4.185 (+1.5 %), agent 1.946 to 2.007 (+3.2 %), slot
   and snapshot level, p99.9 8.12 to 8.59, worst unpreempted 7.76 to 7.85 (one branch row
   8.23; the control fails `PERF-07`'s p99.9 limit in two of its four rows). Attributed, not
   relaxed: the rule's own work is unchanged (one comparison); the busier mouths cost movement
   work (leaving waits +96 a day and +6 % vehicle-seconds waiting at a mouth, which runs in the
   movement pass's serial part, `PERF-33`; 39 more leaving give-ups, each a plan, and about 160
   more crossings a day, all at the 8 to 15 m accesses), and on each binary's own city day 13's
   freight surge is larger (trucks stationary 240 min 639 against 517). For the owner: accept
   the cost as `PERF-33`'s busier city was accepted, or a follow-up.

   With it, a drive-through dock's exit gate (`PARK-21`) takes the rule at the exit itself: on
   the same street it kept its way in's side, so a truck could plan to leave across the road at
   an exit near a lane end that the building's leaving gate holds same-side
   (`refresh_dock_exit`; the analysis's side finding, tested by a T junction).
2. **Routing.** Unchanged machinery: with both lanes valid, the planner prices each end's
   candidates and picks by trip cost, entering and leaving. The far lane's local access is the
   straight crossover (below) plus `CROSSING_PENALTY_S` (5 s) for the expected wait, in both
   planners (`access/timing.rs`, the allocator's freight quotes).
3. **The crossover.** `door -> near kerb -> far lane point`, square to the road (a door point
   inside the kerb, a kerb stop, is reached straight from the lane point). It replaces the old
   `door -> near kerb -> far kerb -> lane point`, which turned out to the far kerb first. A lot's
   manoeuvre needs no change: its hop already runs square from the lane point to the road
   connection, so from the far lane it runs straight over the near one.
4. **Entering.** At the far lane's detach point the car or truck needs a gap in the crossed lane
   (`crossing_clear`) and that lane's tick claim. Without them it waits in its lane, in the lane
   bucket, so followers queue behind it by IDM, counting `crossing_wait_s`; after
   `CROSSING_GIVE_UP_S` (30 s) it gives up: it plans again from its lane's end node with a
   same-side-only copy of the access, drives on at once and comes back on the near lane. Its
   wait then reads `CROSSING_GAVE_UP` until it leaves the road: should a later replan of that leg
   bring it back to the far side, it gives up there at once, so it never waits to cross twice on
   one leg. The worst case is one lane held 30 s per far-side arrival.
5. **Leaving.** It drives its manoeuvre (or the crossover) to the access mouth, the polyline's
   last point but one, off the road, and stays there until the crossed lane and its target lane
   both pass `crossing_clear` and it claims both; then it crosses and attaches as before. Its
   wait counts in `crossing_wait_s` too. A resident's car gives up after `CROSSING_GIVE_UP_S`
   (30 s, round 3), as entering does: it leaves on the near lane, the lane it would have crossed,
   at its access's station there, with a plan from that lane's end to its trip's destination
   (`leave_on_the_near_lane`, `egress.rs`), and attaches by the slot test as a same-side exit does;
   routing turns it round. Its wait is emptied, so its next leg may cross again. The round-2
   trace showed why: of the leaving waits over 300 s, nearly all stood behind a queue standing
   across the slot of the far lane, the target lane, while the near lane was free. A truck or a
   drop-off keeps waiting (its plan ends at a gate, a door or a border); from 30 s on it holds
   its place in its target lane (`TRAFFIC-45`, below). The vehicles behind it wait in the
   leaving line (below).
6. **The gap test** (`crossing_gap_clear`): the slot (`lane_attach_slot_clear`, both half
   lengths and `IDM_S_MIN`) at the crossing's distance, and the nearest body upstream, in the
   lane's own direction, at least a further `speed x crossing time` away, the crossing time being
   two lane widths and the body's length at driveway speed (car 2.3 s, truck 3.0 s: 32 m and 42 m
   at 50 km/h). A body ahead needs only the slot. Leaving, the speed is that body's own: the
   test runs in the movement pass's serial part, after every lane car's speed is written (a car
   egress is `MovementClaimMode::Egress`: its step runs in the parallel part only while it stays
   off every lane, and a step whose test fails on the buckets alone, at zero speed behind, fails
   whatever the speeds; `PERF-33`), so a standing or crawling queue that leaves the slot free lets
   a car in, as a driver joins a queue where someone leaves room, and a body standing at the
   slot never does. Entering, the test runs in the parallel part, where those speeds are being
   written, so it takes the lane's speed limit (1.4 times that for a
   [vehicle on a call](traffic.md#car-following)) and a body standing within that margin blocks.
   Only the tick's lane buckets.
7. **The claim.** While it crosses (entering: from the detach until the hop's second point, the
   near kerb; leaving: from the mouth until it attaches) the vehicle holds an entry in the
   crossed lane's bucket at the crossing's distance: `Agent::crossing_lane`, with the distance in
   its `lane_distance` (unused on an access leg). Lane traffic stops behind it, an attach there
   sees it, and every other crossing's gap test sees it, so two vehicles crossing from opposite
   sides cannot pass through each other. The bucket membership is the one test
   `crossing_bucket_lane` (fill, patches, rebuild check); the overlap correction never moves a
   crossing vehicle. Entering the lane (`enter_lane!`, `hold_for_lane_attach!`), leaving the
   network state and a road edit over the crossed lane end the hold.
8. **Trucks** take the same rule with their 8 m body (slot and crossing time). A truck bound for
   a freight gate it reaches on the far lane stops at the end of its line on its own lane, as on
   the near lane (`PARK-36`, `gate_line_d` from the gate's far lane point), for the gate commit.
   Granted a dock there, it drives on and crosses at the gate's far lane point by the gap rule
   (waiting in its lane, holding the near lane while it crosses, the 30 s give-up), then drives
   the dock's way in. Refused, it does not wait across the road: the line stands beside the
   gate's near lane only, so it plans on from its lane's end to the gate reached from the gate's
   side (`turn_for_near_line`, `parking/yard.rs`), drives round and joins the line there in the
   order it reaches it. Owner's choice left open: a line on the far side, at the kerb upstream of
   the point opposite the gate, in one arrival order with the near line, crossing when granted.
   How often the drive round happens (round 3, the 14-day yard runs of `freight_yard_cases`, test
   builds counting `turn_for_near_line`): 2 trucks (172 m driven round in all) of 153 yard
   deliveries with docks, 1 (130 m) of 154 with drive-through docks; the test cities have no
   docks.
9. **The leaving line** (`parking/exit_line.rs`, round 3, from the owner's stills: "when the
   cars leave from the parking lot they overlap each other while they wait for their turn"). One
   vehicle at a time stands at an access mouth. Every vehicle pulling out through one mouth (a
   lot's or driveway's places, a kerbside place, the docks behind a yard gate: the mouth is the
   gate's road connection, one point for all of them), and a resident's car held at its lane
   point after its pull-out (`hold_for_lane_attach!`, a same-side exit whose slot was busy), is
   in that mouth's line, measured by its distance along its own way to the mouth (negative past
   it). In the order they stand, each holds short of the one ahead by half of each body and 1 m
   (a car 5.5 m, a truck 9 m), along its own way: the egress step clamps its move to that hold
   and never moves it back. A vehicle still at its place leaves it only when the last one under
   way is that far ahead of it, along the way and in a straight line (beside the places two ways
   run side by side), and only the first of the mouth's parked ones in the order they asked to
   leave (`journey_start_time`, then agent handle); meanwhile it stays in its place, drawn there
   as parked, and its trip clock still runs from when it asked. So a place whose way out is
   shorter than a body and 1 m (a short driveway) keeps its car while another waits at the
   mouth. This also ends `dev`'s same-side overlap: there a lot car whose attach slot was busy
   waited held at the lane point, in no bucket, and every further car of the lot was held on
   the same point. Entering vehicles are never in a line and never read one: a car or truck
   pulling in passes a waiting line, drawn through it where its way in shares the line's aisle,
   and nothing waits on anything, so no deadlock. The line is scratch, nothing saved: its members are kept from the parking commits
   and the dock starts that begin pull-outs, checked against their rows before each movement
   pass, and found by the rows' scan on a load or undo; the holds are a function of the rows, so
   a save mid-line continues exactly. Not in a line: a drop-off leaving its kerb stop (no
   place), and a truck held at a lane point after its pull-out (its trip forgets the dock), so a
   following truck can reach that lane point (a truck's slot is rarely busy there). Cost: O(L
   log L + S x way points) a tick for the L vehicles in lines, before the movement pass, S of
   them sharing a mouth with another (`PERF-33`: a vehicle alone at its mouth holds nowhere, so
   only its mouth is read, from its place's way without the lane point), and O(log L) for each
   pulling-out vehicle's lookup; no allocation past the largest tick.
10. **Drawn.** The gate turn (`PARK-31`) arcs toward the access's side per car (`gate_hand`: a
   car's place kerb, a truck's door, against the lane's travel) instead of the constant
   `LOT_HAND`. As built here a truck already on its lane kept no record of where it came from and
   arced as from the right, so a truck turning out left flipped at its lane point; since
   `PARK-41` its trip keeps the side it joined from ([below](#the-side-a-truck-joined-from-park-41)).
11. **Save.** `crossing_lane` and `crossing_wait_s` are saved in `agent_crossings`, one row per
    vehicle crossing or waiting to, or carrying the give-up mark (`CROSSING_GAVE_UP`, -1, the one
    negative wait a load accepts; round 3 found a save with the mark refused on load); format 130.
    Format 129 loads with none (nobody crossed). The leaving line saves nothing.
12. **Cost.** The crossing test runs only for a car at a detach point or one stepping past a
    mouth: O(lanes on the edge) to count the lanes crossed, and where one is crossed O(lanes on
    the edge × their points) for the clearance plus O(log bucket) per tested lane; the bucket
    fill reads one more column for access agents only; no allocation, no per-tick scan.
13. **Limits.** A car leaving a junction connector into the margin is not seen until it is on
    the crossed lane. The clearance keeps the crossing truck's body off the junction mouth; such a
    car is held on the connector by the entry-slot test or stopped short behind the crossing
    (tested, `PARK-37`). A tested
    crossing over more than one lane would need an entry per lane; a door's crossing outside
    the rule is untested, as it was before.
14. **Measured** (2026-11-23, rounds 2 and 3, release test binaries, fresh 30k and 10k cities
    over 15 days, days 4 to 18, the lane-entry audit `traffic07_lane_entry_audit` with
    `METRUM_AUDIT_FRESH=1 METRUM_AUDIT_DAYS=15`, its `PARK32_CROSSINGS` day line; `dev` b1758fb4e
    with the same audit as the control). A trip here runs from a vehicle's lane entry to its
    detach at an access; a door crossed outside the rule is not counted as crossing. The game
    clock runs a minute for each simulated second (1,440 s a day), so the flow check's "over an
    hour" is 60 s of a vehicle's own time and a wait in seconds below is in game minutes.

    | 30k (10k) | `dev` | round 2 | round 3 (as built) |
    | --- | --- | --- | --- |
    | car trips a day | 18,505 (7,129) | 26,107 (10,981) | 26,030 (10,988) |
    | car trip, mean | 1,975 m, 233 s (1,473 m, 157 s) | 1,358 m, 175 s (951 m, 110 s) | 1,365 m, 177 s (951 m, 111 s) |
    | car vehicle-km a day | 36,914 (10,577) | 35,805 (10,522) | 35,870 (10,525) |
    | truck trips a day | 4,451 (1,637) | 4,409 (1,637) | 4,380 (1,631) |
    | truck trip, mean | 2,149 m, 227 s (2,018 m, 212 s) | 2,174 m, 238 s (2,037 m, 214 s) | 2,186 m, 242 s (2,035 m, 216 s) |
    | truck vehicle-km a day | 12,216 (4,269) | 12,262 (4,284) | 12,239 (4,285) |
    | car trips crossing entering / leaving | 0 | 46 % / 47 % (47 % / 46 %) | 46 % / 46 % (47 % / 46 %) |
    | truck trips crossing entering / leaving | 0 | 47 % / 44 % (47 % / 44 %) | 47 % / 44 % (47 % / 44 %) |
    | waits to cross entering a day, mean, longest | none | 3,072, 4.0 s, 29.9 s (1,430, 4.0 s, 29.9 s) | 3,044, 4.1 s, 29.9 s (1,419, 4.2 s, 29.9 s) |
    | waits to cross leaving a day, mean, longest | none | 4,829, 6.5 s, 764 s (2,088, 6.2 s, 332 s) | 4,614, 4.5 s, 397 s (2,000, 4.5 s, 313 s) |
    | give-ups a day, entering / leaving | none | 144 / none (67 / none) | 142 / 64 (68 / 24) |
    | cars over an hour on an exit, days 4 to 18 (worst day) | 0 (0) | 29 (10) (2 (1)) | 6 (4) (0) |
    | trip failures | 0 | 0 | 0 |

    More car trips: walks that a drive round the block used to beat now go by car (in the 30k
    city car trips home 9.0k to 13.0k a day, on foot 15.8k to 12.1k), so the vehicle-km stay
    level while each trip is about 30 % shorter. Round 3's longest leaving waits are a car whose
    target lane stands queued across its slot, which a car leaving on the same side waits for as
    long (`dev`'s own same-side exits in a jam: 10 cars over an hour on an attach slot in the 30k
    days, the as-built 19). The flow check (`TRAFFIC-38`, days 4 to 18, mean and the worst day,
    `dev` against round 3): wait cycles 0 in both; full lanes 19 (63) against 16 (65); trucks
    stationary 240 min 42 (430) against 63 (471), 720 min 3.8 (43) against 9.0 (67), nearly all
    at the border entry nodes waiting for a first lane in the day-13 freight surge, which `dev`
    has too; cars stationary 240 min 0 (0) against 3.8 (53), all 53 in that day's jam on the
    roads (cars over 60 min at that day's end, queued behind a leader on a lane or connector:
    `dev` 102, round 2 16, round 3 before its give-up 39, as built 233; one day-end sample of
    the surge, which swings widely from run to run; on every other day 3 or fewer). The 10k
    city: trucks stationary 240 min 15 (219) against 14 (204), no car over 60 min on an exit.
15. **Frame cost** (`PERF-33`, 2026-11-24). The landing timing of the follow-ups (`dev`
    9bb3d1f14 against the pushed b1758fb4e, level L, 30k, eight workers on the performance
    cores) passed every acceptance row with a smaller margin: 32× mean 3.763 to 4.096 ms
    (+8.8 %), p99 5.634 to 7.061 (+25.3 %), worst unpreempted frame 6.25 to 7.8 ms (limit 8);
    1× mean 1.709 to 1.788 (+4.6 %), p99 +25.5 %. Two controls split it.

    *The code alone.* A diagnostic build of 9bb3d1f14 (never landed) with far-side crossing off
    (`vehicle_access_at` always same-side, `crossing_at` never tested: the city as before
    `PARK-32`, every new path compiled and running its idle checks) prepared its own 30k city
    and was timed against b1758fb4e (level F, one session):

    | 30k | b1758fb4e | crossings off | delta (tolerance) |
    | --- | --- | --- | --- |
    | 32× mean | 3.792 ms | 3.867 | +2.0 % (1.4) |
    | 32× p99 / p99.9 | 5.729 / 6.55 | 5.889 / 7.912 | +2.8 % (3.4) / +20.8 % (8.0), one run's 9.46 |
    | 32× worst unpreempted | 6.29, 6.33 | 6.85, 6.58 | |
    | 32× agent / snapshot / slot | 1.899 / 0.912 / 0.925 | 1.921 / 0.922 / 0.967 | level / level / +4.5 % |
    | 1× mean / p99 / p99.9 | 1.709 / 2.807 / 3.342 | 1.693 / 2.858 / 3.304 | all level |

    So about a fifth of the 32× mean rise and none of the p99 rise is the code at rest (the slot
    row is planning on a city that also lost the kiosk asset, `ECON-32`); the rest is the city
    the rule makes.

    *The city.* One instrumented build (never landed: phase timers, counters) ran the same 30k
    day at 32× on both cities (crossings on, and off as above), C B B C on a quiet machine.
    Per frame, day means (peak: the three departure waves, hours 05, 13 and 21):

    | 30k 32×, per frame | crossings off | on | peak off | peak on |
    | --- | --- | --- | --- | --- |
    | frame (probe) | 4.23 ms | 4.49 | 5.47 | 6.69 |
    | agent tick | 2.26 | 2.38 | 3.01 | 3.76 |
    | of it: parking commits | 0.27 | 0.32 | 0.56 | 0.82 |
    | of it: serial movement (egress cars) | 0.79 (0.03) | 0.83 (0.07) | 0.97 (0.05) | 1.20 (0.21) |
    | of it: leaving lines | 0.020 | 0.035 | 0.041 | 0.105 |
    | slots (trip planning) | 0.96 | 1.02 | 0.97 | 1.02 |
    | snapshot | 0.96 | 1.04 | 1.43 | 1.86 |
    | of it: agent instances / parked chunks | 0.66 / 0.20 | 0.71 / 0.23 | 1.06 / 0.27 | 1.38 / 0.38 |
    | cars pulling out / pulling in | 39 / 39 | 75 / 62 | 88 / 62 | 244 / 110 |
    | cars on an access leg (egress / ingress) | 44 / 58 | 86 / 80 | 93 / 80 | 263 / 126 |
    | in a leaving line / held by it | 50 / 0.4 | 91 / 3.1 | 110 / 1.3 | 290 / 12.9 |
    | crossing / waiting to cross | none | 27 / 27 | none | 57 / 87 |
    | walkers on lanes | 3,485 | 2,809 | 5,834 | 4,768 |
    | route searches (CCH point) a day | 181,120 | 258,340 | | |
    | crossing rule reads / gap tests a frame | 27 / 0 | 58 / 52 | 47 / 0 | 157 / 152 |

    Walks became drives (car trips 18.5k to 26k a day), so more cars start and end trips: more
    plans and route searches (+43 %), parking commits, pull-outs and pull-ins, and more cars
    drawn on access legs, which the snapshot grounds off the road every frame. In the
    departure waves the cars on a pull-out are 2.8 times as many, not 1.4: each also waits at
    its mouth to cross (or in its lane to enter), about 87 vehicles at once, and every one of
    them runs in the movement pass's serial part each tick (a car egress, or a car at its detach
    point, is `MovementClaimMode::Dynamic`) and is drawn. The slow frames are these waves: the
    12 worst unpreempted 32× frames of the landing timing all fall in hours 05-06, 13 and 21,
    with agent 3.2-4.0 ms and snapshot 1.7-2.4 ms, against 2.5-3.2 and 1.2-2.0 on b1758fb4e. No
    frame rebuilds anything large: the leaving line is the one new per-tick rebuild, serial over
    its members (tens, about 300 in a wave), 0.1 ms at the peak before the cut and 0.04 after;
    split over the pool's workers it would cost more in the join than it saves.

    *Cut* (outcome-neutral: the envelope and determinism records equal `dev` 9bb3d1f14's, and
    the probe's agent state counts are equal frame for frame): the leaving line measures only
    vehicles sharing a mouth with another (above: 217k measured a day to 16k), and the crossing
    rule samples the lane point only where a lane is crossed and reads the crossed lane's
    distance from its own clearance test instead of projecting again (`tested_crossing`).
    Probe, C B B C: leaving lines 0.035 to 0.014 ms a frame (peak 0.105 to 0.041), serial
    movement -0.011 (peak -0.03), frame -0.037 ms (-0.8 %).

    Like for like (level F, one session, the same prepared city on both sides, `dev` 9bb3d1f14
    against the cut), every verdict level:

    | 30k | 9bb3d1f14 | the cut | delta (tolerance) |
    | --- | --- | --- | --- |
    | 32× mean | 4.154 ms | 4.145 | -0.2 % (1.4) |
    | 32× p99 / p99.9 | 7.053 / 7.963 | 6.927 / 7.614 | -1.8 % (3.4) / -4.4 % (8.0) |
    | 32× worst unpreempted | 8.18, 8.19 | 7.95, 7.91 | -3.2 % (6.0) |
    | 32× agent / snapshot / slot | 2.052 / 1.012 / 1.034 | 2.038 / 1.010 / 1.039 | level |
    | 1× mean / p99 / p99.9 | 1.794 / 3.537 / 3.900 | 1.804 / 3.444 / 3.836 | level |
    | 1× worst unpreempted | 5.30 | 5.55 | +4.9 % (8.5) |

    The cut is within the one-run tolerance at whole-frame level, as its 0.04 ms predicts. The
    frame stands at the limit: in this session `dev`'s two 32× days had their worst unpreempted
    frame at 8.18 and 8.19 ms (over 8, the `PERF-17` known exception), the cut's at 7.95 and
    7.91, all in the departure waves.

    What remained was the busier city, not idle code: the serial pass of waiting and pulling-out
    cars and the per-frame ground solve of cars standing still off the road (second round below).

    *Second round* (2026-11-24, branch `perf-33`). Two cuts, both outcome- and draw-neutral: the
    `SIM-02` envelope and determinism records equal `dev` c0a5173a8's (whose simulation is
    9bb3d1f14's), and every `vehicle_products_on_a_prepared_city` hash (2,400 a city, 10k and 30k)
    equals that of the landed cut's binary.

    - *Car egress in the parallel part.* A car egress was `MovementClaimMode::Dynamic`, so its
      whole step ran in the serial part every tick, because some steps write shared state: the
      step that reaches the lane point tests the attach slot and claims the lane's entry (an
      owner atomic), the step at the mouth tests a crossing against the live speed of the body
      behind it (which the parallel part writes) and claims two lanes, and a give-up plans. Every
      other step writes only the car's own row: it drives along its lot's way, stands held in the
      leaving line, or waits at the mouth where the crossing is refused on the buckets alone (the
      slot is taken, or the body behind is too near even standing still: the margin is its speed,
      never below zero, times the crossing's time, so zero speed is the most lenient reading).
      Such a car is in no bucket (a car that is crossing holds an entry and stays `Dynamic`), so
      no other step reads what it writes, and it reads no other agent's row. A car egress is now
      `MovementClaimMode::Egress`: the parallel part runs its step up to the point where it would
      test or claim, and if the step would, puts back what it wrote (its position and speed) and
      notes the car in the worker's list; the serial part runs the noted steps whole, merged with
      the dynamic handoffs in ascending agent order. The serial order rule is unchanged (ascending
      agent index), and the steps removed from it touched nothing another serial step reads, so
      every claim and every live-speed read happens in the order it had. O(1) a car to classify,
      O(D log D) a tick to merge the D noted steps (a few a tick), no allocation past the largest
      tick (the lists keep their storage). Tested: six cars leaving one mouth across a stream,
      four to their near lane and three crossing in from the far side, among idle residents past
      the parallel threshold, equal at every tick to the run with every car egress serial, for 1,
      3 and 8 workers.
    - *A standing car's ground pose kept.* The snapshot grounds every off-lane car each frame
      (`vehicle_ground_pose`, about 17 µs a car). A car standing in its bay, in the leaving line
      or at the mouth has the same inputs frame after frame: its bucket's model, its drawn
      position and heading, which solve the camera's distance picks, and the ground. The
      snapshot's pose scratch keeps, per car bucket, the last snapshot's solves by render id; a
      car whose inputs are bitwise those of its last solve, under the same stamp (world epoch,
      `vehicle_ground_generation`, which counts every change of the ground a car stands on, the
      full-detail radius and the catalogue revision), takes the kept rows instead of solving. 72
      bytes a drawn off-lane car in each of two lists whose storage is kept; O(log m) a lookup in
      a bucket of m such cars, O(m log m) to order them. Tested: a standing car on a yard keeps
      its pose bit for bit while another car moves, and both are solved again after a terrain
      edit under the standing one.

    The probe build of each side (the phase timers above; same 30k day at 32×, C B B C on a quiet
    machine, means of two):

    | 30k 32×, per frame | `dev` c0a5173a8 | `perf-33` | peak `dev` | peak `perf-33` |
    | --- | --- | --- | --- | --- |
    | frame (probe) | 4.335 ms | 4.268 | 6.176 | 5.948 |
    | agent tick | 2.223 | 2.179 | 3.353 | 3.189 |
    | of it: movement pass, parallel / serial part | 0.402 / 0.823 | 0.414 / 0.776 | 0.499 / 1.195 | 0.523 / 1.056 |
    | of it: serial egress steps | 0.070 | 0.027 | 0.203 | 0.075 |
    | of it: parking commits | 0.322 | 0.317 | 0.772 | 0.754 |
    | snapshot | 1.032 | 1.012 | 1.746 | 1.687 |
    | of it: agent instances / parked chunks | 0.719 / 0.233 | 0.689 / 0.238 | 1.304 / 0.363 | 1.240 / 0.362 |

    The state counts (cars on access legs, waiting to cross, in leaving lines) are equal on both
    sides, hour by hour. The serial egress steps fall from 0.203 to 0.075 ms a peak frame (what
    is left: the steps that reach the lane point or a crossing whose slot is open on the buckets,
    and the parallel attempt they repeat), the parallel part takes 0.024 more, and agent
    instances fall 0.064: the peak frame 6.18 to 5.95 ms (-3.7 %), the day's 4.34 to 4.27.

    Like for like (level F, two sessions, the same prepared city both sides, control the landed
    cut's binary, `dev` c0a5173a8, branch the code above):

    | 30k | `dev` | `perf-33` | delta (verdict) |
    | --- | --- | --- | --- |
    | 32× mean, session 1 / 2 | 4.134 / 4.071 ms | 4.085 / 4.041 | -1.2 % / -0.7 % (level) |
    | 32× p99, session 1 / 2 | 6.865 / 6.808 | 6.801 / 6.762 | level |
    | 32× p99.9, session 1 / 2 | 7.601 / 7.594 | 7.448 / 7.796 | level |
    | 32× worst unpreempted, four days a side | 7.64, 7.89, 7.97, 7.75 | 7.55, 7.73, 7.98, 7.41 | level |
    | 32× agent / snapshot / slot, session 1 | 2.031 / 1.010 / 1.035 | 2.009 / 0.977 / 1.039 | level / -3.2 % (better) / level |
    | 32× agent / snapshot / slot, session 2 | 2.002 / 0.982 / 1.033 | 1.999 / 0.955 / 1.032 | level / -2.7 % (better) / level |
    | 1× mean / p99 / p99.9 (control cached, same boot) | 1.804 / 3.444 / 3.836 | 1.722 / 3.240 / 3.611 and 1.723 / 3.237 / 3.604 | -4.5 % / -6 % (better) / level |
    | 1× worst unpreempted | 5.55 | 4.29, 4.59 | better |

    Every worst frame of either side is a departure-wave frame (05:31-05:44, 13:32-13:44,
    21:34): agent 3.0-4.0 ms, snapshot 1.7-2.3, the minute's slot work 1.3-2.4. A third session
    (a build with one more change, since dropped, below) read the same: branch 7.95 and 7.74 ms,
    `dev` 7.94 and 8.18 (the 8.18 now reported as a miss, not `PERF-17`), 32× mean -1.7 %
    (better), snapshot -4.0 %. So the waves' worst frame stands at 7.4-8.0 ms on the branch
    against 7.6-8.2 on `dev`: about 0.15 ms lower, under 8 ms in every day measured but not with
    margin. The rest of the wave frame is the busier city's per-event work, measured above.

    Tried and dropped: a car at its detach point read its access's whole entrance (a copy with
    its lanes projected afresh) every tick it stood there, for the one kerb side the crossing
    rule reads; reading the place's stored side instead was exact (envelope, determinism and
    product hashes equal, the side checked against the entrance in every debug test) but measured
    nothing: the serial network part read 0.632 ms a peak frame without it and 0.633 with it (the
    probe, means of two), so it is not on the branch.

    Not cut, with the reason: parking commits (+0.26 ms at the peak against
    crossings off) are per event, a visit for each car due (a departure's plan and route search,
    a pull-out's start, a bay's release), with no repeated per-tick work; the walks became
    drives, so there are more of them. Parked chunks (+0.11) are not re-solved when a car leaves:
    a chunk is rebuilt from the poses its places keep (a solve only for a place without one), but
    a rebuild copies every parked car of its 512 m chunk, so a chunk with hundreds of cars pays
    for one leaving; a finer publication is a renderer change, not done here.

    *Third round* (2026-11-24, branch `perf-33-r3`). One cut, outcome-neutral (the `SIM-02`
    envelope and determinism records equal those of `dev` 9bb3d1f14's simulation, and every
    `vehicle_products_on_a_prepared_city` hash, 2,400 a city at 10k and 30k, equals the control's).

    - *An entrance's lanes in one pass.* Every car and walker on a parking leg re-derives its
      place's entrance each tick (`ParkingSystem::trip_entrance`): every network agent's stale-plan
      check (`repair_stale_detach_plan`, about 4,400 cars driving to a place at the waves'
      peak), the access steps and the detach. The entrance is a pure function of the place's
      stored access, the edge and the lane numbering, so keeping it would need invalidation on
      every lane rebuild (a road edit renumbers lanes city-wide), every republish of a place's
      access, every edge change and every change of the agent's trip phase or ends: one more
      column per agent and a write at each of those events. It is computed cheaper instead:
      `refresh_entrance_lanes` looked the edge's lanes up four times and passed over them four
      times (each direction's sidewalk lane and each direction's outermost vehicle lane); one
      lookup and one pass (`frontage_lanes`) now pick the same lanes by the same per-lane rules,
      for every caller (door entrances and parking access too). O(lanes on the edge), no
      allocation. Since `PERF-51` the first tick after a lane rebuild keeps every edge's result in
      a table, so the lookup is one row. Tested against the per-lane passes on roads, a one-way road, a car-only road
      and a footpath, on every side, and with a foot lane listed twice.

    The probe (C B B C, 30k day at 32×): frame 4.214 to 4.107 ms a day (peak 5.933 to 5.802),
    the movement pass's serial part 0.776 to 0.711 (peak 1.060 to 0.976), parallel part 0.407 to
    0.395; a second session (its branch build also carrying the walker cut dropped below) read
    peak 5.981 to 5.942 (serial part 1.065 to 1.010). State counts
    equal hour by hour. Like for like (level F, two sessions, the same prepared city both sides,
    control `dev` e74c50bc0's code):

    | 30k | `dev` | `perf-33-r3` | delta (verdict) |
    | --- | --- | --- | --- |
    | 32× mean, session 1 / 2 | 4.072 / 4.057 ms | 3.949 / 3.951 | -3.0 % / -2.6 % (better) |
    | 32× p99, session 1 / 2 | 6.829 / 6.702 | 6.570 / 6.549 | -3.8 % (better) / -2.3 % (level) |
    | 32× p99.9, session 1 / 2 | 8.362 / 7.433 | 7.378 / 7.164 | better / level |
    | 32× worst unpreempted, four days a side | 7.77, 7.49, 8.10, 7.61 | 7.53, 7.42, 7.32, 7.53 | level |
    | 32× agent / snapshot / slot, session 1 | 2.012 / 0.965 / 1.039 | 1.912 / 0.952 / 1.030 | -5.0 % (better) / level / level |
    | 32× agent / snapshot / slot, session 2 | 2.001 / 0.964 / 1.037 | 1.912 / 0.955 / 1.030 | -4.4 % (better) / level / level |
    | 1× mean / p99 / p99.9 (control cached, same boot) | 1.686 / 3.164 / 3.506 | 1.591 / 3.047 / 3.411 and 1.600 / 3.03 / 3.39 | -5.6 % (better) / level / level |
    | 1× worst unpreempted | 4.23 | 3.91, 4.58 | level |

    Session 1's calibration failed on one noisy control day (p99.9 9.36 ms, 160 preempted
    frames); session 2 passed it. Every worst frame is still a departure-wave frame (05:32-05:45,
    13:32-13:44, 21:34). The branch's four days read 7.32-7.53 ms, at least 0.47 ms under
    the limit, while `dev` read 8.10 on one day of the same sessions; four days a side are too few
    to call that margin settled.

    Measured and not cut:

    - *Cars waiting in their lane to cross in* (`PERF-33` candidate): 26.6 such cars a peak frame
      take 0.024 ms of the serial part (0.010 a day), so moving them to the parallel part could
      gain at most that; not done.
    - *Walkers off every lane.* The snapshot's agent instances (1.24 ms a peak frame) hold one
      surface query per drawn off-lane walker (`get_world_surface_height_internal`, about 12.5 µs
      each, a graded-surface preparation for each point): 239 a peak frame, 3.0 ms of worker time.
      Keeping last snapshot's height by drawn position (exact under the world and the ground
      generation) found 0.4 of the 239 a frame unchanged: walkers on access legs move every
      frame, so it measured nothing and was dropped. The cost is the graded query's per-point
      preparation, a terrain query change, not this row's.
    - *The minute's slot work on the worst frames.* Averaged over the wave hours it is the day's
      (1.02 ms a frame both). Slots over 1.6 ms are mostly the hour's census window
      (`SimSystem::Census`, a rolling computation over the second half of each hour, 0.8-1.25 ms
      a frame on the worst wave frames), with the departures' timed events (0.3-0.6) and restock
      requests (0.1-0.4). The departure waves start at :30, so they fall in the census window by
      schedule. It is the census's own work, not waste; spreading it differently would move work,
      not remove it, and is left to the owner.
    - *Parking commits* (0.75 ms a peak frame): answers already run in parallel blocks of 96 and
      only the ordered commits are serial; batching further would change the order of outcomes.
    - *Parked chunks*: as above, a finer publication is a renderer change.

Radii the design gave on a two-lane street with sidewalks before building it (90° turns, entry
and exit alike, the gate's own bend under 5° so the whole run is the arc's; in brackets half the
run, as the lot's legs are held to):

| Turn | Run (connection to lane centre) | Car (wanted 2.5 m) | Truck (wanted 6 m) |
| --- | --- | --- | --- |
| Near side | 3.2 m | 2.5 m, from 0.7 m inside the lot edge (1.6 m) | 3.2 m, from the lot edge (1.6 m); 6 m if the arc may run on into the gate's first leg |
| Across the near lane | 6.7 m | 2.5 m, from 4.2 m: 0.75 m before the centre line (2.5 m) | 6 m, from 0.7 m: over the sidewalk, sweeping across the near lane (3.35 m) |
| In the lot (built) | each leg | 2.5 m on legs of 5 m or more at 90° | 6 m on legs of 12 m or more at 90° |

As built the arc keeps its class radius on the lane whatever the run, and the hop half adapts.

#### Joining a queued lane (`TRAFFIC-45`), as built

Built 2026-11-24 on branch `traffic-45` (not landed). A simulation change: positions, waits and
arrival ticks move.

1. **The fault.** A vehicle joins a lane from a lot, driveway, yard or kerb stop only into a hole
   about two bodies long around its lane point (`lane_attach_slot_clear`; `crossing_clear` from
   a far-side mouth). A queue that stands or creeps closes every hole, so the wait had no bound:
   the standing-cars analysis found a car waiting 596 game minutes at its lane point with three
   cars of its lot's leaving line behind it, and a truck 501 minutes at its mouth, its far lane
   queued (trucks never give up there).
2. **The rule.** A car or truck that has waited `CROSSING_GIVE_UP_S` (30 s) to join its lane holds
   its place in it, as a crossing vehicle holds the lane it crosses: it puts a stop line in the
   lane's bucket just behind its slot (its rear there less the standstill gap). The body behind
   stops short of the line, and the joiner enters as soon as no body lies in its slot. That
   covers a car held at its lane point after its pull-out (lots, driveways, a drop-off's kerb
   stop), a vehicle waiting at its lane point on its access leg (doors, a truck's kerb stop),
   and a vehicle waiting at its mouth to cross into its far lane (trucks and drop-offs; a
   resident's car still leaves on the near lane at 30 s, `PARK-32` item 5, and joins there by
   the same rule). Its wait is `crossing_wait_s`, widened from "waiting to cross" to "waiting
   to join"; it is emptied when the vehicle joins.
3. **Who stops.** The nearest body behind the line stops for it: its car following sees the line
   as a body standing there and stops it, as behind any vehicle standing ahead. Two bodies are
   let through: one already across the line, and, on the tick the hold is taken (before any car
   following has seen it), one that would run past it in that tick at its speed (at 32× a tick
   is 0.53 s). The line then stands at that body's rear and moves up with it, and the joiner
   waits until the line holds again. The line never lies past the rear of the body just ahead
   of it, so the bodies it holds never run into that one, and the hold never moves a body back.
4. **Entering.** When the line holds (nobody let through) and no body lies in the slot, ahead of
   it or across its centre, the joiner claims the lane (the tick's one entry per lane, in agent
   order) and enters. Other holds' stop lines are not bodies: two joiners at overlapping slots
   both see their slot free and the claim lets one in; the other then waits for that body to
   clear. A far-side joiner at its mouth holds its target lane only while the lane it crosses
   passes the gap test (`lane_distance` `NO_JOIN_HOLD`, -1, meanwhile, which a save keeps:
   `SAVE-19`): a far lane held for a busy near
   lane would only stand. It crosses when the crossed lane is clear and its target slot is
   ready, and keeps its stop line in the target lane, at the line itself, while it crosses: it
   holds both lanes for the crossing's 2-3 s.
5. **Bucket entries.** The stop line is a zero-length entry (`off_lane_bucket_entries`, the one
   membership test of crossings and holds for the fill, its patches and its rebuild check): at
   the joiner's `lane_distance` while it crosses nothing, at the line while it crosses. The
   overlap correction never moves it; IDM, slot tests, crossings, junction entries at a lane's
   start and lane changes see it as a point. An agent may hold two entries (a crossing and a
   hold), in two lanes.
6. **Order.** A step that may take, move or use a hold runs in the movement pass's serial part,
   in agent order (`lane_step`: every egress step whose wait reaches 30 s; a car held at its lane
   point is `HeldEntry`, skipped with its wait counted, only while its wait stays under 30 s), so
   the outcome is the same for any worker count (`PERF-33`).
7. **Release.** The hold ends when the vehicle enters its lane (its wait emptied), when a road
   edit touches its lane (`invalidate_lane_ids_for_edges` empties a wait of 30 s or more on an
   affected attach lane, as it drops a crossing there: it waits 30 s again where the edit left
   it), when a truck stops in its yard after its plan was dropped (`stand_in_yard`), when its
   building or plan is lost on its access leg (`reset_invalid_access_plan` empties the network
   state with the wait), and when the agent is removed (the swap-remove patch drops its
   entries). A demolished target building on the road does not end it: the car still waits to
   join where it stands.
8. **Save.** Nothing new: the hold is a function of saved columns (`crossing_wait_s` in
   `agent_crossings`, `lane_distance`, the planned attach lane and point, the access flags), so
   a save during a hold continues exactly; format unchanged.
9. **Cost.** O(log bucket) per waiting vehicle per tick from 30 s on (two binary searches and a
   short walk), in the serial part; the bucket fill reads one more column (the wait) for agents
   off every lane, and builds an entry only for the few holding; no allocation.
10. **Measured** (2026-11-24, fresh, release test binaries: the standing-cars probe
    `standing_cars_probe` patched onto the branch, the prepared 30k baseline city from its day-12
    snapshot, 56 game hours at 32× with 8 workers; the control is the analysis's run of `dev`
    b93b3f2df, whose simulation code this branch starts from). Episodes are vehicles standing 60
    game minutes or more that ended in the 56 hours; "join" counts the classes held at an attach
    slot, in a leaving line behind one, at a mouth waiting to cross, and at a lane point on an
    access leg.

    | 56 game hours, 30k | `dev` | `traffic-45` |
    | --- | --- | --- |
    | Join episodes over 60 min (cars and trucks) | 116 | 24 |
    | Car held at its lane point (D): episodes / longest / minutes | 55 / 630 / 12,024 | 11 / 638 / 2,378 |
    | Car in a leaving line behind one (E) | 9 / 596 / 3,551 | 3 / 209 / 549 |
    | Truck at its mouth to cross | 31 / 377 / 6,730 | 10 / 349 / 2,119 |
    | Truck at its lane point (kerb stop, gate) | 21 / 367 / 4,277 | 0 |
    | Join vehicles standing 60+ min, most at one 2 h sample / sum of samples | 31 / 209 | 10 / 33 |
    | Cars queued in congestion (A): episodes / car-minutes | 749 / 149,625 | 388 / 55,934 |
    | Cars at a merge (B): episodes / car-minutes | 4 / 378 | 2 / 205 |
    | All cars: episodes 60+ / 240+ / 720+ | 1,840 / 296 / 0 | 1,493 / 28 / 0 |
    | Car-minutes standing in episodes of 60+ | 249,991 | 148,849 |
    | Longest car episode, minutes | 630 | 638 |

    Every join wait over 60 minutes left was traced: a car's slot under a vehicle standing in a
    queue that itself stood longer than the wait (the longest, 638 minutes, under a truck
    standing 8 hours in a queue whose head waited at a junction entry, the merge order of
    `TRAFFIC-44`), and trucks at their mouth whose far lane stood the same way or whose near lane
    carried traffic at the limit, so no gap passed. None waited for a hole a moving queue never
    opened. The congestion rows (A, B) are for information: they swing between runs, and the
    join rule changes when vehicles enter the queues. Trips are not counted by the probe.

    Timing (one level-F session, `./run.sh --timing --level F`, control `dev`'s code, the
    prepared 30k city on both sides, so each binary runs its own city from the same snapshot;
    the machine had just been loaded by another session): 30k 32× mean 4.013 against 4.013 ms,
    p99 6.69 against 6.60, worst unpreempted frames 7.87 and 7.26 against 7.39 and 7.69 (under
    the 8 ms limit; one branch row flagged noisy, p99.9 8.16); 30k 1× mean 1.643 against 1.610
    (+2.0 %, at the tolerance) and worst unpreempted 4.61 against 4.21, one day a side, the
    control's from an earlier session the same boot. Not repeated.
11. **Limits.** A queue standing across the slot still keeps the joiner out until it moves on:
    the hold only stops the vehicles behind. A far-side joiner still needs a gap in the crossed
    near lane: it holds only its target lane while it waits, so a near lane standing across its
    crossing keeps it waiting. Two joiners next to each other enter one after the
    other in agent order. Seen by the player: a car or truck at a driveway, kerb or lot mouth on
    a jammed street waits half a minute, then the next car in the queue stops short with a gap in
    front of it, and the waiting vehicle pulls into that gap as the car ahead moves on; the lot's
    leaving line follows it out one by one.

## Walk plan (`PARK-40`)

Walkers are to follow a site's paving between the door and the street instead of one straight
line ([analysis decisions D1-D7](roadmap.md), accepted 2026-12-01). Round W1 (2026-12-01, branch
`park-40-w1`, for review) built the **walk plan**: derived per asset, listed and drawn by
`metrum-asset` and the asset editor. Round W2 (2026-12-01, branch `park-40-w2`, for review) makes
the game's walkers follow it between door and kerb ([below](#walkers-follow-the-way-round-w2)).
Round W3 (2026-12-02, branch `park-40-w3`, for review) lets walkers from parked cars cross the
yard straight to the door ([below](#walkers-from-parked-cars-cross-the-yard-round-w3)).

**Contract** (`rust/sim/src/simulation/buildings/walk_plan.rs`). One plan per plot; today a plot is
one asset, so per asset, in asset-local metres, derived from the asset alone and never saved.
- **Inputs**, named so later rounds only add to them: `areas` (each asphalt or concrete
  `[[site_surfaces]]` polygon; planting is not walked), `walls` (each mesh part's footprint, or
  its structure rectangle where it has none (`BUILD-06`, [walls](buildings.md#walls-build-06)),
  less every passage: a walker's clear height is 0, so any passage opens its part; ground
  dressing blocks nothing), `bounds` (the parts' structure rectangles, uncut: the door link's
  reach), `entry_points` (`{owner, tenant, pos, forward, level, kind,
  street}`; today one: the `main` entrance, owner the building, no tenant, D7), `stops` (each
  parking place's centre), `streets` (the front lot line and a corner asset's side one,
  `ZONE-15`) and `connectors` (between levels; none). Everything is level 0 today.
- **Free area:** the areas' union less the walls' union shrunk 5 cm (mitred), so paving drawn up
  to a wall stays walkable and touching parts stay one wall. A point within 2 cm of the free
  area is on it: pieces abutting within 2 cm are one piece, and a way may run on an outline.
- **Door link:** from the entry point along `forward` until out of the walls; the first paving
  on that ray that begins within 0.5 m past the walls, or within 0.5 m past the parts' boxes
  (`bounds`, shrunk as the walls are) where that is further (`BUILD-06` rule D2, round F1: the
  zone between a model's wall and its box is its porch, steps and canopy). That point is the
  **foot**, and door to foot is every way's first leg. No paving in reach (the ray never leaves
  the walls, or meets lawn) is no way. Where the walls are the boxes (no footprint, no passage)
  the two reaches are one rule, and where the old rule found a foot the new one finds the same
  point, so D2 only adds ways.
- **Portals:** where the free area meets the entry point's street's lot line, each stretch at
  least 0.5 m long. A door whose piece of paving reaches no portal has no way.
- **Graph and solve:** nodes are the free area's reflex corners (contour, then vertex order),
  the feet and the stops; points within 1 mm are one node. Two nodes are joined when the
  segment between them stays in the free area (split where it meets the outline; each stretch
  inside at its middle or, outside, within 2 cm at every centimetre). A node reaches a street at
  the nearest point of each portal it sees. One Dijkstra per street and one per foot, lengths in
  whole millimetres; equal distances keep the lower predecessor (the street or foot first, then
  node index), and among an owner's equal entry points the lower index (`PARK-24`'s rule).
- **Ways**, three sets: entry point to its street; stop to the nearest street (ties to the front
  street); stop to each owner's entry point with the shortest way. Points a way passes straight
  through (under 0.06°) are dropped. A way of more than 24 points (`MAX_ROUTE_POINTS`) is no way.
  An entry way that is exactly the door and its **station** (the door moved straight onto its
  street's lot line) within 1 mm is marked `straight`: a later round keeps today's bits there.
- **No way** keeps today's straight line from the door to its station, with a warning.
- **Deterministic:** integer comparisons, fixed node order, no hashing and no threads inside a
  plot. O(V² · E) for V nodes and E free-area edges, once per asset; the graph is dropped.

**Where it shows.** `walk_plan::document_payload` reads the lot check's params (the editor's
`_lot_check_params`, the tool's `document_lot`) and returns `{entry_points [{anchor, label,
name, owner, tenant, kind, street, door, station, straight_m, way {points, length_m, straight} |
null, issue}], stops [{anchor, label, position, street, owners}], portals, warnings}`.
`export_issues` adds its warnings to Validate & export's warnings, never blocking (D6): "<entrance>
has no paved way to the street: no paving begins within 0.5 m in front of the door, past the
walls (where a footprint or a passage leaves the walls inside the boxes: no paving begins in front
of the door within 0.5 m past the walls or the building's bounds) / its paving does not reach the front line / its way has N points, more than 24. Its walkers
keep the straight line (L m)." and a note where a way is more than twice the straight line ("a
walk may be missing"). `metrum-asset check` lists the foot ways and `plan` draws them; the
editor's **Foot ways** switch draws the same payload ([asset editor](asset_editor.md#asset-command-line-tool-tools-52)).

**Round W1 record** (2026-12-01, fresh, `metrum-asset` debug and release builds of the branch;
the Kuopio pack an isolated copy of the player's, the bundled parking pack and the test pack, 35
buildings). Table tests (`walk_plan/tests.rs`): a straight way, a corner, a sideways door, split
paving (1 cm joins, 10 cm does not), paving short of the street, a wall in the way, a passage
(open and shut), both tie rules, the door link's 0.5 m reach, the 24-point cap, and the test
pack's ten plans byte-identical on 1 and 8 workers and on repeat. The tool's `check --json` foot
ways of all 35 are identical on repeated runs at `RAYON_NUM_THREADS` 1 and 8, and in the debug
and release tools. Editor parity: the real asset editor (headless, isolated profile, copies of
the three packs) opened each of the 35 assets with Foot ways on; what it draws is what
`foot_ways_json` returns for its own lot check input, and that equals the tool's foot ways in
every way, point count, issue and warning, the numbers within 1e-6 m (its imported part bounds
differ from the tool's by up to 3e-8 m). `SIM-02` (`tools/sim02_gate.py envelope determinism`,
release library test binaries of `dev` and the branch, eight workers): every day's fingerprint of
the four envelope runs and the determinism record are identical; the records differ only in their
wall-clock build and total seconds. Gate: `./run.sh --test` passed (Rust 3592 tests, both Godot
chains, the asset editor's Foot ways check included).

| Pack | Ways |
| --- | --- |
| Kuopio (23) | 18 straight, as today: barber, hair salon, kiosk, pharmacy, coal mine, food factory, machinery factory, power plant, `house_1`-`house_3` and their level 2, both rowhouses and both rowhouse setback versions. Changed: `grain_farm_1` 8.40 m (4.65 straight; a sideways door), `machinery_factory_1_setback` 40.40 m down the truck drive (15.91 straight; meets the street 28.6 m east of its station). No way: `house_4`, `house_4_level_2` (D2) and `grocery_store_1` |
| Bundled parking (2) | the lots' entrance stands on the front line: a way of no length, straight |
| Test pack (10) | 6 straight; changed: `food_processing_plant` 14.42 m (13.50), `small_farm` 9.08 (8.27), `coal_power_plant` 11.80 (11.36), all sideways doors, and `small_single_family_house` 9.98 (7.71) round its paving |

Against the analysis's survey every length matches where both use the same door link; the
survey linked a door to the nearest paving instead of along `forward`, which explains the
differences: the kiosk and the test pack's barber and grocery are straight here (the survey's
nearest paving lay to one side), the test pack's food plant links 0.9 m sideways instead of
behind the building (24.12 m in the survey), and its power plant's door faces sideways (11.80 m,
the survey's 11.36 the straight line). **`grocery_store_1` was not foreseen**: its door faces
diagonally out of the building's chamfered corner, the part's box covers the chamfer, and the ray
leaves the box at its corner beyond the paving; like `house_4` it keeps the straight line with a
warning until its manifest opens the corner (a passage). Derivation time per asset, inputs and
JSON included (`check`'s `foot_ways_ms`, median of five runs of the release tool, one thread,
unlocked, no timing session): the power plant 6.0 ms (its arcs give the most corners; 16 ms in
the debug tool), the Kuopio coal mine 1.8 ms, the test pack's power plant 1.0 ms, every other
asset under 0.5 ms (median 0.09 ms). The release and debug tools give identical foot ways. Not
measured: the registry-load total, which W2 adds.

### Walkers follow the way (round W2)

**Contract** (2026-12-01, branch `park-40-w2`, for review).
- **Per asset, at registration.** `AssetRegistry::register` derives the asset's **door way**
  (`walk_plan::door_way`, the manifest adapter `walk_plan/manifest.rs`): the main entrance's
  entry way, door first and street end last, asset-local. It reads the manifest as the game
  loaded it (paving, the parts' imported bounds less passages, the `main` entrance, parking places,
  the lot lines; the same keys the editor's document adapter reads, and a test holds the two
  equal on the test pack). **None** where walkers keep today's line: no main entrance, no way, or
  a way marked `straight`. A part without imported bounds is no wall (the Rust test cities read
  no meshes, as their sites have no structure footprints either).
- **The entrance from the way's street end (D1, option A1).** `derive_door_entrance` takes the
  station (`entrance_s_m`) where the placed way meets its street, its last point, instead of the
  door's projection; `curb_pos`, the lanes, the flags and the vehicle access follow from that
  station as before, so kerb stops (`PARK-34`, `PARK-36`) move with it. `door_pos` stays the door.
  A building without a door way derives exactly as before, bit for bit.
- **`walk_m`** (`BuildingEntrance`): the walked length door to `curb_pos`, the placed way's
  length plus the step from its street end to `curb_pos`; **0 where a walker walks the straight
  line** (no way, a straight way, or no foot lane at the station). Readers take
  `BuildingEntrance::walked_m()`: `walk_m`, or the straight distance with today's bits. A
  place's or a kerb stop's entrance copied from a door's sets it to 0. `local_access_distance`
  (walk mode) and `FootEnds::of` price `walked_m()`, so a quote is the leg as walked.
- **The way column** (`allocator/walk_ways.rs`, `BuildingAllocator::walk_ways`): per building a
  12-byte span (start, length, metres) into one shared point pool, the placed way then
  `curb_pos`, at most 25 points; an empty span where `walk_m` is 0. Derived from the buildings,
  their entrances and the registry; never saved. Kept with `entrances` wherever they change: a
  full rebuild (placement batches, site and asset changes, load) lays the pool out afresh; a
  local update (`rebuild_entrances_of`) and a removal (swap-remove) free their run on a
  per-length free list that the next way of that length takes, as `CarWays` does; test builds
  check a local update against a full derivation.
- **Walkers walk it.** `local_access_path` takes the building's way: a walker at a door with
  `walk_m` above 0 leaves along the column's slice as it stands (borrowed, no copy) and arrives
  along it reversed (copied onto the stack, at most 25 points). Every other leg (a car, a
  place, a kerb stop) is the fixed polyline as before. Per walker per tick O(k) for a way of k
  points, no allocation; the step and the segment search are the code that walks dock routes.
  A walker off its polyline (its way changed under it) goes to the polyline's end, as before.
- **Candidate sites** (`demand_site_entrance`) place the asset's way by the same function, so a
  quote for an empty lot walks what the building placed there will; the reuse key carries the
  street end.
- **Snapshot and route preview.** A walker on its door's way faces the way's next point; the
  route preview lists the way's remaining points.

**Round W2 record** (2026-12-01, fresh unless marked).
- **Walkers on the paving** (`walked_ways.rs`, debug): on the `TERRAIN-82` hillside street, the
  setback machinery factory (round L2) on both sides, level and climbing 12 %: a walker leaving
  and one arriving walk its 5-point way (door, foot 1.45 m out, the yard's corner, the drive's
  mouth, the kerb point), 41.15 m, in 108 and 110 ticks of 0.1 s; every tick end lies within
  5 cm of the way (a step may cut a corner by the step's 5 cm snap to a vertex) and, on the paved
  part (foot to the lot line), at most 1.6 mm off the site's paving. The slope changes nothing in
  plan: the walker's height is the drawn ground's, as before.
- **Round L3's setback food factory** (`food_processing_factory_1_setback`) has no way: its door
  opens under the forecourt canopy onto lawn, no paving within 0.5 m (`NoPavingAtDoor`, the
  check's warning, D6), so its walkers keep the straight line (15.8 m) and its entrance is
  today's.
- **Pricing:** the quote (`walked_m`, 41.145 m) equals the length walked along the way, both
  directions. The time walked differs from the quote's 4 m/s only by the walker's own pace
  (`walker_speed`), as on every leg.
- **Saves:** a save made 60 ticks into the leg, loaded into a fresh core, continues tick for
  tick (positions bit-identical every tick to the leg's end), leaving and arriving; the way column
  is rebuilt at load equal.
- **Reload:** the asset reloaded under a walker with its truck drive taken away (no way any more,
  `walk_m` 0, a new station and kerb point): the walker is not stuck; its leg ends at the next
  tick, as for any walker whose entrance moved under it.
- **The editor's way is the game's:** for the test pack with its parts' imported bounds, the
  registry's door way equals the editor's `foot_ways_json` way point for point; the four changed
  kinds of W1 have one, the six straight ones none.
- **Unchanged kinds:** a building without a door way derives its entrance through the unchanged
  path (no street end), and its walkers build the same two-point polyline and price the same
  expression; test builds check every local entrance update, way column included, against a full
  derivation.
- **The 30k fixture** registers the test pack without imported bounds (only Godot reads
  meshes), so its parts are no walls: there **`small_single_family_house` is the one kind with a
  way** (5 points, 9.75 m; with walls W1 listed four). Memory on the 30k city (`perf07_frame_budget`
  load, release): 22,037 buildings, 8,057 with a way; `BuildingEntrance` 72 bytes (64 before);
  the way column 651,180 bytes (12-byte spans and 8-byte points).
- **Timing level F** (`tools/timing_session.py --level F`, control `dev` 5bbdde494 (round L3
  changed no simulation code), P-cores, eight workers, same boot, C B B C at 30k 32x and a 30k 1x
  day): every component level against control; 1x day mean 1.469 ms against 1.467, p99.9 3.43
  against 3.41, max unpreempted 4.11 against 4.50; 32x mean 3.904 against 3.886, p99.9 7.74
  against 8.05. `PERF-07` passes on both branch rows of each speed (one control 32x row failed
  its p99.9, 8.51 ms, preempted; its second passed).
- **`SIM-02`** (`tools/sim02_gate.py envelope determinism`, the branch's release library test
  binary, eight workers): PASS; the determinism record (repeat, reload, 1 and 3 threads) has no
  difference. Every day fingerprint of the four envelope runs moves against `dev`'s (the W1
  control records, `dev`-equal), as D3 expected: the fixture's `small_single_family_house`
  walkers walk their way and its station moved. A new baseline is to be accepted at the landing
  (D3). Day 17 fingerprints, `dev` then branch: baseline 10k 12759828116269239255,
  18137268603093960182; fiscal stress 10k 3488325475890018901, 3355212714175750519; baseline 30k
  6143358329539198961, 12019962963365478961; fiscal stress 30k 12434283248879962741,
  5849480552925168117. Baseline 30k on day 17: 16,107 households (16,115 before), 22,009 employed
  (21,984), 4,696 deliveries (4,728), no trip failure either way; the envelope's notes are `dev`'s
  less one (fiscal stress 30k out-of-stock rate now inside its band).
- **Gate:** `./run.sh --test` (debug test profile, after the isolated import): Rust 3600 tests
  passed, `godot-main` and `godot-vehicle` passed. Clippy: no warning in a changed file.
- **Stills** (the branch's library, isolated profile, gamescope headless, the round's copied
  packs; `write_the_walker_still_saves` writes the saves): the hillside street level and at 8 %,
  the setback machinery and food factories on one side, `house_1` and the farm on the other (the
  farm refuses the 8 % street, as on `dev`), five walkers along each building's leg. The machinery factory's walkers
  leave the door across the yard's front and go down the drive along its west edge (the
  shortest way rounds the paving's corners, so it runs on the paving's outline, within the 2 cm
  the walk plan counts as on it), level and at 8 %, standing on the drawn ramp; the farm's go down
  its steps, across the yard and along its west edge to the lot line, then over the verge to the
  kerb point as every leg does; `house_1`'s walk is today's; the food factory's walkers cross its
  lawn (no way).

**Walkable doors** (2026-12-01, follow-up, branch `wf-walks`, for review). Round L3's setback food
factory gets a paved way in the Kuopio pack (`metrum-asset batch`, one `add-surface` line): a 2 m
concrete walk under its forecourt canopy from the door (13.17, 4.96) west to the yard (x -14).
Not marked setback, it lies inside the level pad: `check`'s setback report, access spots and
dock are unchanged, and the hillside test still builds it to 11 % (refused at 12 %) with its
eight places and dock. Its way runs door, the walk's end at the yard, the drive's mouth, the
street: 44.88 m (the straight line 15.04 m, so the check adds the "a walk may be missing" note).
A walk straight to the front line would be a second setback surface and hold the street to about
4.9 % (`street_fall_limit`). On the hillside street, level and at 11 %, both sides, its walkers
walk 45.63 m door to kerb, leaving and arriving, at most 1.6 mm off the paving. The real asset
editor (headless, isolated profile, a copy of the pack) lists no issue and exports a file byte
identical to the tool's. `grocery_store_1`, `house_4` and `house_4_level_2` keep the straight line
until their manifests are changed: each needs a passage over its porch or corner (the walls are
the parts' boxes, `BUILD-06`), the houses a porch surface too.

### Walkers from parked cars cross the yard (round W3)

**Contract** (2026-12-02, branch `park-40-w3`, for review; plan decisions taken under the
round's brief, for review).
- **Per asset, at registration.** With the door way, `AssetRegistry::register` keeps each
  parking anchor's **stop way** (`AssetEntry::stop_ways`, W1's stop to owner way: the place's
  centre, the paving's corners, the door's foot, the door), by anchor index. One solve per asset
  gives both (`walk_plan::asset_ways`). Only a stop on the door's piece of paving has one.
- **Per place: the yard way.** A building place's stop way placed with its building (W2's
  `place_way`) is kept in the place's `yard` column, a way id into one pool shaped like the long
  car ways (`ParkingSystem::yard_ways`: 12-byte spans, 8-byte points, freed runs reused by
  length). It is derived with the place's access (`refresh_place_access`,
  `refresh_chunk_access`: edits, asset reloads, loads), freed with the place, never saved; test
  builds check it against a fresh derivation in the catchment audit.
- **The yard walk.** A walk between a place and the door of the building the place belongs to,
  when the place has a yard way, is a leg with no network part: its plan is valid with no lane
  and no node at either end (`yard_walk_plan`), and the agent walks it in
  `TRANSIT_ACCESS_INGRESS` from its start, outside every building. The phases are unchanged:
  arriving, `PullIn` ends at the bay and the commit starts `WalkToDoor` as the yard walk (the
  way as stored), which ends in the building; leaving, the departure starts `WalkToCar` as the
  yard walk (the way reversed), which ends `ready` at the bay, and the commit starts `PullOut`.
  A walker beside its car heads for the way's second point first (`PARK-35`); household members
  stepping out beside a driver copy its leg. The rule is the smallest: a place with a yard way to
  that door always walks it.
- **Priced as walked.** A yard leg's quote is its length over the quotes' walking speed, nothing
  else (`ParkingLegQuote::yard`). One function picks it for every walk between a bay and a door
  (`quote_bay_walk`): the trip quote's walks to the car and to the door, the pull-in's walk on
  (`next_parking_leg`, so the prepared answers are the same), a drop-off family's walk and
  recovery's walk on from the bay. The catchments give a door's own bays with a yard way that
  walk's seconds both ways (`walk_s`, `from_door_s`), in place of the network search's.
- **Stop to street ways are not walked.** A walk from a bay to the street (a car parked at
  another building's bay or at the kerb) keeps the straight line to the place's kerb point, the
  Driveway's first route point, which stays on paving for every surveyed bay. W1's
  nearest-street rule stays for the tool.
- **Cost.** Per yard walker per tick one column read and the way copied onto the stack (at most
  25 points), the step the access legs use: O(k), no allocation. Nothing changes for any other
  agent but three compares in ingress.
- **Saves and reloads.** A yard walk saves as its plan rows and phase (the format unchanged,
  `SAVE-14`); the load's plan validation accepts a walking ingress with no lane on a walk to or
  from a car, and the yard way is derived at load. A walker whose place lost its yard way (an
  asset reload, its place gone) ends its leg where it was going, as an ingress whose plan was
  dropped does: at the bay, or in the building.
- **Shown.** A walker on the yard faces its way's next point; the inspector's route lists the
  way's remaining points.

**Round W3 record** (2026-12-02, fresh unless marked).
- **The yard walk** (`yard_walks.rs` under the building site tests, debug): on the `TERRAIN-82`
  hillside street a worker of the setback machinery factory (round L2) walks from the door to
  its car in the first of the six bays at the back of the yard, drives it to the last bay and
  walks back to the door, every leg through the parking phase's own commit: `WalkToCar` across
  the yard, `PullOut`, `Drive`, `PullIn`, `WalkToDoor` across the yard, in the building. Both
  sides of the street, level and climbing 12 %: to the car 43.07 m (4 points, 113 ticks of
  0.1 s), back 47.16 m (123 ticks), where the walk by the street after W2 is 81.0 m and 79.8 m;
  every tick end of both walks lies on the site's paving (0 mm off; the door's own link out of
  its part aside), and the walk as walked equals the quote within 1 mm. The shipped food
  factory (eight bays, a 21.52 m and a 4.63 m walk, 29.7 and 12.2 m by the street) and pharmacy
  (six bays, 13.56 m, 23.9 m by the street) do the same on the level street; both refuse the
  12 % street (`SiteSupportTieInInvalid`), as before.
- **Round L3's setback food factory** has no yard way (its door opens onto lawn, no paving in
  reach: `NoPavingAtDoor`, the `BUILD-06` class); every bay walk of its eight places quotes bit
  for bit what the network walk between the two entrances quotes, both directions. It refuses
  the 12 % street (`SetbackRampTooSteep`), as before.
- **Kinds with yard ways** (stop ways per asset, with walls as the game registers them): of the
  hillside kinds the setback machinery factory (6 places, 43.1 to 47.2 m), its 3 and 5 m
  versions, `house_1` (2), the barber (2), the pharmacy (6), the machinery factory (6), the food
  factory (8), the coal mine (5), the power plant (8), the farm (3) and the parking lot. The test
  pack as the test cities register it (no imported bounds): every kind with bays but the coal
  mine, nine kinds (`barber_small`, `pharmacy_small`, `small_grocery_store`,
  `food_processing_plant`, `milling_machines`, `small_farm`, `coal_power_plant`,
  `family_single_house`, `small_single_family_house`), and the two parking lots.
- **Saves:** a household member dropped off at the factory's last bay (`PARK-34`), saved 40
  ticks into its walk across the yard and loaded into a fresh core, continues tick for tick
  (positions bit-identical every tick) to the door; every place's yard way is derived equal at
  load.
- **Reload:** the asset reloaded without its paving under a worker on its walk to the car, and
  under one on its walk back: its places keep no yard way, the walk ends where it was going (at
  the bay, or in the building) and the trip goes on; nobody is stuck.
- **Pricing:** the quote is the yard way's length over the quotes' walking speed, bit for bit
  (`quote_bay_walk`), and the walk as walked equals it (above). The catchments give the door's
  own yard bays the same seconds both ways.
- **Existing tests moved by design:** a resident's walk to its car at its home lot and a family
  stepping out at home (`PARK-35`) now cross the yard in ingress, not egress; the three tests
  that named the transit state say so.
- **`SIM-02`** (`tools/sim02_gate.py envelope determinism`, the branch's release library test
  binary, eight workers): PASS; the determinism record (repeat, reload, 1 and 3 threads) has no
  difference. Every day fingerprint of the four envelope runs moves against round W2's records
  (`dev`'s code), as the test pack's nine kinds with bays now cross their yards and rank their
  own bays by that walk. Day 17, W2 then W3: baseline 10k 18137268603093960182,
  16295955639787643222; fiscal stress 10k 3355212714175750519, 16254700242015485466; baseline
  30k 12019962963365478961, 12500654902129686240; fiscal stress 30k 5849480552925168117,
  10977327869951258186. Baseline 30k on day 17: 16,114 households (16,107), 22,013 employed
  (22,009), 4,697 deliveries (4,696), no trip failure either way. The envelope's notes are W2's
  and one more: the fiscal stress 30k out-of-stock rate, 0.7625 against a band to 0.7613 (it was
  outside on `dev` before W2 too). A new baseline is to be accepted at the landing, as in W2.
- **Memory on the 30k city** (`perf07_frame_budget` load, release): 32,112 places with a yard
  way; the `yard` column and the yard way pool together 1,251,600 bytes (4 bytes a place,
  12-byte spans, 8-byte points). `ParkingTrip` stays 56 bytes and `BuildingEntrance` 72.
- **Timing level F** (`tools/timing_session.py --level F`, control `dev` 5f06e06e6, P-cores,
  eight workers, same boot, C B B C at 30k 32x and a 30k 1x day, one rerun of the 1x rows):
  `PERF-07` passes on every row. 32x level in every component (mean 3.895 ms against 3.908,
  p99.9 7.77 against 7.70, max unpreempted 7.79 against 7.58). 1x: mean, p99, p99.9 and every
  component mean level or better (rerun mean 1.450 against 1.493, p99.9 3.46 against 3.45), but
  the **max unpreempted frame is worse in both runs** (5.68 ms against 4.79, +18.6 %; rerun 4.37
  against 3.90, +12.0 %, tolerance 8.5 %), the rows' largest agent frame with it (4.98 against
  3.89; 6.29 against 3.28). A miss, reported for a reachability analysis: one frame of a day,
  with the city's behaviour changed (the digests move), and no per-agent cost added beyond the
  yard walkers' O(k) step. The reachability analysis (2026-12-02, from the kept logs) judged it noise: each
  worst frame is absent when the same binary replays the same day (the days replay exactly), the
  control's own two days differ by 23 %, and over 122 same-binary pairs since 2026-11-24 the worst
  unpreempted frame differs by more than 8.5 % in 45 % of pairs (spread 8.6 %, against the 3 % the
  runner's tolerance assumes); the robust figures (mean, p99, p99.9, 5th and 12th worst frames,
  phase means) are level. Landed on its recommendation; whether the runner should compare the 5th
  worst frame at 1x instead of the maximum is the user's decision.
- **Gate:** `./run.sh --test` (debug test profile, after the isolated import): Rust 3604 tests
  passed, `godot-main` and `godot-vehicle` passed. Debug `cargo test --lib` passed. Clippy: no
  warning in a changed file.
- **Stills** (the branch's library, isolated profile, gamescope headless, the round's copied
  packs; `write_the_yard_walk_still_saves` writes the saves): the setback machinery factory on
  the hillside street level and at 8 %, a walker on the yard walk of each of its six places,
  the bays filled. The walkers cross the yard from the bays at its back, round the hall's
  corner and walk along its wall to the side door, on the paving; the ways run on the paving's
  outline (W2's decision 3), so they brush the wall.

### Walls from the footprint and rule D2 (`BUILD-06` round F1)

Round F1 (2026-12-02, branch `build-06-f1`, for review) gives the walk plan the parts' footprints
as walls where a part has the key, and the door link rule D2 above. No pack carries the key, so
every way of the three packs is byte identical to `dev`'s and the `SIM-02` fingerprints are
equal. On a probe copy of the Kuopio pack with footprints, `grocery_store_1` walks the straight
line (20.75 m), `house_4` and `house_4_level_2` get paved ways of 10.67 and 9.47 m across their
steps, and `machinery_factory_1_setback`'s way rounds the wall (39.20 m against 40.40); every
other entrance's way is unchanged ([record](buildings.md#walls-build-06)). Those three kinds' walkers
change with F2's pack (D9). Round F2 (2026-12-02, branch `build-06-f2`, for review) put the
footprints in the Kuopio pack with those ways, moved both food factories' doors onto the model's
front door, and changed the parking places' yard walks on 18 kinds, widening D9
([record](buildings.md#walls-build-06)).

## Current System

Lane attachment and ingress rollback publish occupancy through the shared
[`TRAFFIC-02` lane contract](traffic.md#shared-lane-occupancy-contract-traffic-02).
Entrance planning still owns exact attachment legality; movement no longer independently writes
the lane ID, road owner, distance and transit state at those handoffs.

### Core data model

Buildings do not have explicit doors, lobbies, or interior navigation state.

Each building is attached to one road edge and stores:

- `edge_idx`
- `side`
- `cell_x`
- `cell_y`
- `width_cells`
- `depth_cells`
- `frontage_t`
- `center_x`, `center_y`
- `facing_dir`
- `side_offset`

The authoritative placement meaning of those fields belongs to [`building_allocator.md`](building_allocator.md).
This document only owns how entrance and trip-planning logic consume them.

`frontage_t` is currently overloaded. It acts as:

- the approximate frontage position along the road edge
- the basis for choosing which endpoint node is the building's "depart node"
- the lane insertion position for mid-edge entry
- the arrival target for the frontage-edge snap check

`building_depart_node(building, graph)` chooses one of the two edge endpoints only:

- `edge.start_node` when `frontage_t < 0.5`
- `edge.end_node` when `frontage_t >= 0.5`

This means the path planner discards the true mid-edge location and compresses the building's network attachment to one bit of information.

### Agent state model

Agents store three building references:

- `current_building`: the building the agent is inside, or the origin it is still leaving
  during `ACCESS_EGRESS`; `usize::MAX` on the road and for a resident in no building
- `target_building`: the building the agent is travelling toward
- `planned_target_building`: the next destination chosen while the agent is inside

An agent is inside a building when `transit == TRANSIT_IN_BUILDING` and `current_building !=
usize::MAX`. A resident with `TRANSIT_IN_BUILDING` and `current_building == usize::MAX` waits
in no building where it stands (an evicted or unhoused resident). Departures are planned only for
agents inside a building.

### Current trip lifecycle

The implemented states are `IN_BUILDING`, `ACCESS_EGRESS`, `NETWORK`, `INTERSECTION` (the
junction phase of `NETWORK`), `ACCESS_INGRESS` and `IMMIGRATING`, specified under
[Proposed execution model](#proposed-execution-model):

1. Inside, the economy sets `planned_target_building` and `planned_activity`.
2. The planner quotes the trip from the origin's and destination's `BuildingEntrance` caches
   (CCH or flow fields), with exact attach and detach lanes and distances.
3. `ACCESS_EGRESS` walks or drives the local access polyline from the origin door (or a parking
   place) to the attach lane point and enters the lane through the shared lane contract.
4. `NETWORK`/`INTERSECTION` move along the lanes and junctions to the detach lane point.
5. `ACCESS_INGRESS` follows the local polyline to the destination door (or parking place).
6. On arrival `current_building` becomes the destination and `transit` returns to
   `IN_BUILDING`.

A resident with a car travels in parking legs
([`PARK-02`](traffic.md#the-itinerary-park-02)): `WalkToCar → PullOut → Drive → PullIn →
WalkToDoor`. Only `WalkToDoor` enters a building; a car leg never ends at a door. A move-in
starts as `IMMIGRATING` at a border node: with a car and a free place in the home catchment, or
else the nearest free place it reaches beyond it, it drives `Drive → PullIn → WalkToDoor` (see
[Parking rounds](#parking-rounds)); otherwise a drop-off car drives it to the home, to a free
catchment place or a kerb stop at the door, and drives back to a border (`PARK-34`). Nobody walks
in from the border. The whole household steps out of the stopped car (`PARK-35`), a drop-off's
by every door but the driver's, whose driver stays in the car; see
[Family arrival](traffic.md#family-arrival-park-35) and
[Drop-off arrival](traffic.md#drop-off-arrival-park-34).

### Sidewalk and lane rules

Pedestrians attach to the sidewalk lane on the building's frontage side; cars attach to the
frontage car lane the entrance's `vehicle_frontage_access` allows
([`BothSides` car crossover rule](#bothsides-car-crossover-rule)). Cars park in modelled places
(lot and driveway bays, kerb lanes) and pull in and out along their swept paths
([`PARK-01`](traffic.md#parking-supply-park-01)); they never stop at a door. A drop-off car's
kerb stop (`PARK-34`) is the one car stop off a place: the door's access path with its door point
moved to 1.0 m inside the home-side kerb, out of the driving lane. An entrance
without a legal lane has no plan: the trip records a failure and retries
([`TRAFFIC-32`](traffic.md)), it does not fall back to a node-based path.

### Special cases in the current code

- A trip whose attach and detach points are on the same edge needs no node path
  (`ACCESS_ZERO_HOP_NODE_PATH`).
- A move-in carrier whose home is removed before it arrives becomes its unhoused household
  where it stands (`ECON-29`); one whose home is removed after its car parked is already an
  ordinary household and is evicted as any resident is (`PARK-35`). A household riding a drop-off
  forms unhoused at the car, every member in no building, and the car turns back to its border
  (`PARK-34`).
- An invalid access plan returns the agent to its origin door (or where it stands, with no
  origin) and records the failure instead of hiding it.

## Why The Current System Is Brittle

### 1. `frontage_t` is doing too many jobs

One scalar currently stands in for:

- building-footprint attachment
- path-planning attachment
- lane insertion point
- arrival trigger

That makes every bug harder to reason about because placement, routing, animation, and save/load all depend on the same approximate value.

### 2. The node attachment is too coarse

`frontage_t < 0.5` versus `>= 0.5` throws away the actual entrance position. Buildings near the middle of an edge are still planned as if they were attached to one endpoint only.

This is the root of many awkward cases:

- same-edge trips needing special treatment
- agents reaching a frontage node and then being shoved back onto the edge
- path plans that are "correct" at the node level but wrong at the building level

### 3. Building access is reconstructed ad hoc every tick

The local building-to-road handoff is not part of the trip plan. Instead, departure and arrival rebuild the logic from building geometry each tick and try to stitch that onto a node path.

The road network trip and the local access trip are not represented as one coherent plan.

### 4. The system uses fuzzy heuristics where it should use exact targets

The arrival handoff currently depends on a frontage-edge proximity check:

- same edge
- matching side constraints
- within roughly 4 meters of `frontage_t`

That is a heuristic, not an exact contract.

### 5. The visible movement is tied to the building center, not an entrance

Both `DEPARTING` and `ARRIVING` use straight-line movement to or from the building center. That means:

- there is no explicit door position
- no distinction between front wall and center of footprint
- no way to queue or reserve entrances later
- no clean upgrade path to better access geometry

### 6. Failure handling masks bugs instead of expressing state

The current fallback behavior frequently hides the agent when planning or access reconstruction fails. That keeps the world from filling with obvious artifacts, but it also means the system has no durable "waiting at building" or "replan from access point" state.

### 7. The building occupancy counters are not entrance state

`occupancy` currently tracks household count (for residential) and assignment bookkeeping. It is not:

- who is physically inside this building right now
- who is waiting at the entrance
- whether the entrance is blocked

So the system has no place to store real building access flow.

### 8. The current model is awkward to extend

Future features like these all become harder under the current design:

- explicit doors
- driveway-only access
- parking or curb pickup
- side-specific pedestrian entrances
- loading bays and freight doors
- different access rules by asset type

## Recommended Replacement

The clean fix is to make building entrances first-class, edge-local access objects and to stop routing buildings through `building_depart_node()` as the primary attachment abstraction.

### Design goals

- Do not split road edges for buildings.
- Do not reintroduce virtual frontage nodes into `RegionGraph`.
- Keep CCH and flow-field pathing on the road graph.
- Represent local building access explicitly and cache it.
- Allow targeted SoA growth where it removes per-tick reconstruction and ambiguous state.
- Remove heuristic arrival checks and replace them with exact access targets.
- Keep the per-agent hot path allocation-free.
- Keep the movement logic compatible with the SoA agent layout.

### Proposed data model

#### 1. Make the road attachment authoritative from building footprint coordinates, not `frontage_t`

Keep these as authoritative building attachment fields:

- `edge_idx`
- `side`
- `cell_x`
- `cell_y`
- `width_cells`
- `depth_cells`

Make `frontage_t` derived only, or remove it entirely from authoritative save logic.

The road-side attachment should be recomputed from building placement plus the asset-authored primary entrance anchor the same way center/facing are already recomputed on load. This removes one stale source of truth.

#### 2. Add a derived `BuildingEntrance` cache

Each building should have one derived entrance/access record with exact edge-local geometry and legal access lanes. The building asset's primary entrance anchor is authoritative for the building-side entry point; the runtime derives only the road-side attachment from live edge and lane topology.

Required fields:

- `edge_idx`
- `side`
- `vehicle_frontage_access`: `SameSideOnly` or `BothSides`
- `entrance_s_m`: exact distance in meters along the parent edge centerline
- `door_pos`: world-space canonical building entry point on the building frontage
- `curb_pos`: world-space canonical pedestrian network/building-frontage handoff point
- `foot_lane_fwd`
- `foot_lane_bkw`
- `car_lane_fwd`
- `car_lane_bkw`
- `flags`: derived validity bitfield for foot/car access and frontage-lane availability

This cache should be rebuilt whenever:

- building placement changes
- building transforms are recomputed after load
- lane topology for the attached edge changes

That rebuild is off the hot path and can remain O(B) over buildings.

Do not cache endpoint-distance helper fields like `*_d_to_start` or `*_d_to_end` in the current `BuildingEntrance` contract.

In this spec, endpoint legality and frontage-travel cost are derived from:

- the chosen attach or detach lane id
- the chosen attach or detach lane distance
- the lane's directed origin and terminal nodes
- the lane length and owning-edge travel speed

If a future implementation wants to cache endpoint-distance helpers as an optimization, that can be added later, but it must come with an exact derivation rule and must not silently reintroduce the older long-to-node access model.

##### Vehicle frontage access policy

The parent road edge must expose a deterministic vehicle frontage-access policy. The entrance cache may copy that value for fast legality checks, but the edge remains authoritative.

Use this exact enum:

- `SameSideOnly`
- `BothSides`

Interpretation:

- `SameSideOnly`: direct car access may use only the curb-most vehicle lane on the building's frontage side.
- `BothSides`: direct car access may use the curb-most forward vehicle lane and the curb-most backward vehicle lane if those lane groups exist.

This policy applies symmetrically to both halves of a trip:

- origin-side lane selection for `ACCESS_EGRESS`
- destination-side lane selection for `ACCESS_INGRESS`

It is a planning and legality rule, not a lane-network maneuver. The chosen attach or detach lane already encodes whether the trip uses same-side or opposite-side frontage access. For `BothSides`, opposite-side car access uses a deterministic short local crossover polyline defined below, not a diagonal one-segment cut across the full road width.

##### Exact `vehicle_frontage_access` ownership and persistence contract

`vehicle_frontage_access` is authoritative edge state. It does not live in agent SoA, building save data, or asset metadata.

Use this exact rule:

1. Add one authoritative enum to the network layer:
   - `VehicleFrontageAccess::SameSideOnly = 0`
   - `VehicleFrontageAccess::BothSides = 1`
2. Store `vehicle_frontage_access: VehicleFrontageAccess` directly on `network::graph::Edge`.
3. `BuildingEntrance.vehicle_frontage_access` is derived from `edge.vehicle_frontage_access`: `SameSideOnly` when the edge says so or a raised median divides it, and otherwise `BothSides`: for a building door always (as before `PARK-32`), for a lot, driveway, dock or freight gate only where a vehicle may cross to the far side at the entrance's station ([lanes to cross](#lanes-to-cross-park-32-as-built), `PARK-32`). It must never be saved independently.
4. New edge creation initializes the field from the road tool that created the edge.
   - current road creation defaults are:
     - `TransitType::Road` => `BothSides`
     - `TransitType::Foot` => `SameSideOnly`, though car access remains invalid on those edges regardless
5. Geometry-only edge edits preserve the existing `vehicle_frontage_access` value.
6. Split operations copy the source edge value to every produced child edge.
7. Existing edit-history and state-restoration flows must preserve the exact per-edge value.
8. Automatic merge/replacement of adjacent edge segments is allowed to preserve `vehicle_frontage_access` only when all merged source edges share the same value.
   - if merged source edges disagree, do not silently invent a merged value
   - keep the edit boundary instead
9. Persist the field directly in `network_edges.vehicle_frontage_access`.
    - save as the integer enum value above
    - load by decoding that integer back into `VehicleFrontageAccess`
10. Save migration for older snapshots is exact:
    - if `network_edges.vehicle_frontage_access` is absent, add it with default value `BothSides`
    - this is the compatibility default for pre-frontage-policy saves
11. After load and after any road edit that changes or recreates an edge, rebuild the derived `BuildingEntrance` cache before agent planning resumes.
12. This field belongs to the road/network editor, not the v1 asset editor.
    - the building asset pipeline does not own frontage-crossing legality

##### Deterministic derivation rules

The entrance cache must be rebuilt from the authoritative building attachment fields, asset metadata, and the live lane topology. It must not be saved as authoritative state.

Use this exact derivation:

1. Validate the parent edge.
   - `edge_idx` must exist
   - `edge.deleted == false`
   - `edge.physical_geometry.len() >= 2`
   - `edge.physical_length > 1e-6`
   - if any check fails, the entrance is invalid and all lane IDs are set to the invalid sentinel
2. Validate the building asset metadata.
   - runtime asset lookup for the building's `asset_id` must succeed
   - exactly one `[[anchors]]` entry with `type = "entrance"` and `name = "main"` must exist
   - optional `service` anchors may exist, but they do not participate in this generic entrance/exit system
   - if any check fails, the entrance is invalid and all lane IDs are set to the invalid sentinel
3. Compute the world-space primary building entry point from the asset anchor.
   - use the building's world transform derived from authoritative placement fields
   - `facing_dir` is road-facing: for parcel-owned buildings it is `-parcel.normal`
   - align the asset-local `main` entrance anchor `forward` vector to runtime `facing_dir`; canonical `+Z`-front assets are the common case, but authored non-`+Z` frontage vectors are honored deterministically
   - apply that transform to the `main` entrance anchor's local `position`
   - `door_pos = transformed_anchor_position.xz()`
4. Project `door_pos` onto the parent edge centerline to define the canonical frontage reference:
   - `entrance_s_m = project_point_to_polyline_s(edge.physical_geometry, door_pos)`
   - `entrance_t = entrance_s_m / edge.physical_length`
5. Sample edge geometry:
   - `edge_pos = sample_pos_on_edge(edge_idx, entrance_t)`
   - `tangent = sample_tangent_on_edge(edge_idx, entrance_t)`
   - `normal = Vector2(tangent.y, -tangent.x) * side as f32`

`door_pos` is asset-authored and authoritative. There is no frontage-midpoint fallback in this spec. If a building asset does not provide a valid primary entrance anchor, that asset is invalid for the entrance/exit system and must be fixed in the asset pipeline rather than repaired at runtime.

##### Exact polyline sampling helpers

All edge and lane sampling must use one shared arc-length rule. Do not implement separate "close enough" samplers for edge centers, lane points, and tangents.

Use this exact helper definition:

- `sample_pos_on_polyline(points, total_len, s_m) -> Vector2`
- `sample_tangent_on_polyline(points, total_len, s_m) -> Vector2`
- `project_point_to_polyline_s(points, world_pos) -> f32`

Sampling rules:

1. If `points.len() == 0`, `sample_pos_on_polyline` returns `Vector2::ZERO` and `sample_tangent_on_polyline` returns `Vector2::RIGHT`.
2. If `points.len() == 1` or `total_len <= 1e-6`, position is `points[0].xz()` and tangent is `Vector2::RIGHT`.
3. `target_s = clamp(s_m, 0.0, total_len)`.
4. Segment lengths are measured in 3D using the same metric as `edge.physical_length` and `lane.length`.
5. Traverse segments in index order.
   - `seg_len = distance(points[i], points[i + 1])`
   - segments with `seg_len <= 1e-6` are treated as degenerate and skipped for arc-length accumulation
6. For `sample_pos_on_polyline`, return the first non-degenerate segment where `acc_len + seg_len >= target_s`.
   - `local_t = (target_s - acc_len) / seg_len`
   - return `lerp(points[i].xz(), points[i + 1].xz(), clamp(local_t, 0.0, 1.0))`
7. If no non-degenerate segment contains `target_s` because the polyline ends in degenerate segments, return `points[last].xz()`.
8. For `sample_tangent_on_polyline`, use the same containing segment search as position sampling.
9. If `target_s` lies strictly inside a non-degenerate segment whose XZ projection length is `> 1e-6`, tangent is that segment's normalized XZ direction.
10. If `target_s` lands exactly on a vertex, or the containing segment has projected XZ length `<= 1e-6`, choose tangent by this exact search order:
   - first search forward from that vertex for the first segment with `seg_len > 1e-6` and projected XZ length `> 1e-6`
   - if none exists, search backward from the previous segment toward index `0` for the first segment with `seg_len > 1e-6` and projected XZ length `> 1e-6`
   - if neither search finds one, return `Vector2::RIGHT`
11. `sample_pos_on_edge(edge_idx, t)` is exactly:
   - `sample_pos_on_polyline(edge.physical_geometry, edge.physical_length, clamp(t, 0.0, 1.0) * edge.physical_length)`
12. `sample_tangent_on_edge(edge_idx, t)` is exactly:
   - `sample_tangent_on_polyline(edge.physical_geometry, edge.physical_length, clamp(t, 0.0, 1.0) * edge.physical_length)`
13. `project_point_to_polyline_s(points, world_pos)` is exactly:
   - measure closest-point distance in XZ only
   - for every segment `i`, compute the closest point from `world_pos` to `points[i].xz() -> points[i + 1].xz()`
   - choose the segment with the smallest squared XZ distance
   - if distances tie, choose lower segment index first, then lower local `t`
   - return the cumulative arc length from `points[0]` to that chosen closest point using the same segment-length metric as the owning polyline
14. `sample_pos_on_lane(lane_id, lane_d)` is exactly:
   - `sample_pos_on_polyline(lane.geometry, lane.length, clamp(lane_d, 0.0, lane.length))`

These helpers are authoritative for entrance derivation, exact attach/detach world points, and local-access cost evaluation.

##### Valid frontage lane rules

All lane selection must be deterministic and based only on the live `LaneSystem` plus the building's `side`.

Foot lanes:

- If `edge.allowed_types` does not include `FOOT`, both foot lanes are invalid.
- If `edge.primary_type == TransitType::Foot`, then:
  - `foot_lane_fwd` is the unique lane on `edge_idx` with `lane_type == Foot`, `is_fwd == true`, `lane_idx == 0`
  - `foot_lane_bkw` is the unique lane on `edge_idx` with `lane_type == Foot`, `is_fwd == false`, `lane_idx == 0`
  - this is a dedicated foot corridor, not a road with two separate frontage sidewalks
  - `building.side` still controls which side of the path `door_pos` is offset toward, but it does not select a different foot lane
  - both frontage sides attach to the same centered foot corridor during `ACCESS_EGRESS` and `ACCESS_INGRESS`
- Otherwise, for a standard road frontage:
  - `foot_lane_fwd` is the unique lane on `edge_idx` with `lane_type == Foot`, `is_fwd == true`, `lane_idx == side * 100`
  - `foot_lane_bkw` is the unique lane on `edge_idx` with `lane_type == Foot`, `is_fwd == false`, `lane_idx == side * 100`
- If either required lane is missing on a standard road, foot access is invalid and both foot lanes are set invalid.

Car lanes:

- If `edge.allowed_types` does not include `CAR`, both car lanes are invalid.
- If `edge.primary_type == TransitType::Foot`, both car lanes are invalid.
- First derive the curb-most candidate lane in each traffic direction:
  - `car_lane_fwd` is the vehicle lane on `edge_idx` with `is_fwd == true` and the highest `lane_idx`
  - `car_lane_bkw` is the vehicle lane on `edge_idx` with `is_fwd == false` and the lowest `lane_idx`
- Then apply `vehicle_frontage_access`:
  - `SameSideOnly`:
    - right-side buildings (`side == -1`) may directly access only forward traffic on the frontage edge
    - left-side buildings (`side == 1`) may directly access only backward traffic on the frontage edge
    - for right-side buildings, set `car_lane_bkw` invalid
    - for left-side buildings, set `car_lane_fwd` invalid
  - `BothSides`:
    - keep both `car_lane_fwd` and `car_lane_bkw` valid if they exist
- If a retained candidate lane does not exist, that candidate is invalid.
- Car access is invalid only if both retained car candidates are invalid.

This defines direct car access as the curb-most legal vehicle lane in each direction permitted by the parent edge's frontage-access policy. `SameSideOnly` forbids direct driveway crossing over the opposite-direction lane group. `BothSides` allows both-direction direct frontage access for both ingress and egress.

##### Exact lane-distance mapping

For every valid frontage lane, map `entrance_s_m` to lane distance by geometric projection, not by ratio scaling.

Use this exact rule:

1. Let `P = edge_pos`, the sampled edge-centerline point at `entrance_s_m`.
2. For every segment `i` in `lane.geometry[i] -> lane.geometry[i+1]`, compute the closest point to `P`.
3. Choose the segment with the smallest squared distance.
4. If distances tie, choose:
   - lower segment index first
   - then lower local `t` along that segment
5. `lane_d` is the cumulative distance from `lane.geometry[0]` to that chosen closest point.

This produces deterministic `planned_attach_lane_d` / `planned_detach_lane_d` values even when offset lane geometry is longer than the parent edge centerline.

##### `curb_pos` rule

`curb_pos` is the canonical pedestrian handoff point, not a second guessed world-space offset.

Use this exact rule:

- If foot access is valid, compute `curb_pos` from `foot_lane_fwd` at the projected lane distance from the rule above.
- If `foot_lane_fwd` is invalid but `foot_lane_bkw` is valid, use `foot_lane_bkw` instead.
- If foot access is invalid, set `curb_pos = door_pos`.

No world-space equality test between forward and backward sidewalk projections is allowed here. `curb_pos` is defined only by the ordered lane-choice rule above.

`curb_pos` is pedestrian-only. Car trips do not use `curb_pos` for local access; they use the exact planned lane point derived from `planned_attach_lane_id` / `planned_attach_lane_d` or `planned_detach_lane_id` / `planned_detach_lane_d`.

##### `BothSides` car crossover rule

Opposite-side `BothSides` car access must not be rendered or simulated as a single diagonal local segment from `door_pos` to the chosen opposite-side lane point.

Use this exact derived rule:

- `same_side_car_lane_id = car_lane_fwd` and `opposite_side_car_lane_id = car_lane_bkw` when `side == -1`
- `same_side_car_lane_id = car_lane_bkw` and `opposite_side_car_lane_id = car_lane_fwd` when `side == 1`
- `same_side_cross_point = edge_pos + normal * edge.frontage_half_width_m(side)`
- `opposite_side_cross_point = edge_pos - normal * edge.frontage_half_width_m(-side)`

`Edge::frontage_half_width_m(side)` is the distance from the centreline to that side's kerb:
`edge.width * 0.5` bit for bit on any road without a turn pocket; on a pocket edge, whose
carriageway lies `kerb_shift_m` off its centreline, half the width moved by that shift, so both
points stand on the true kerbs (`ROAD-95` round R5d3). The building's side offset, its lot's
front gaps and its site's road tie-in probes read the same per-side kerb.

Then:

- if `vehicle_frontage_access == SameSideOnly`, car local access is always same-side
- if `vehicle_frontage_access == BothSides` and the chosen car lane id equals `same_side_car_lane_id`, car local access is same-side
- if `vehicle_frontage_access == BothSides` and the chosen car lane id equals `opposite_side_car_lane_id`, car local access is an opposite-side crossover
- if the chosen car lane id is neither `same_side_car_lane_id` nor `opposite_side_car_lane_id`, the access plan is invalid and must not be built

Exact local path shapes:

- same-side car local access:
  - `door_pos -> chosen lane point`
- opposite-side crossover car local access (`PARK-32`):
  - `door_pos -> same_side_cross_point -> chosen lane point`, square to the road; with
    `door_pos` inside the kerb (a kerb stop), `same_side_cross_point` is `door_pos` itself.
    Before `PARK-32` the shape ran on to `opposite_side_cross_point` first.

No diagonal fallback is allowed for opposite-side `BothSides` access, even if one of the directional frontage lane groups is missing. The crossover anchor points are derived from edge geometry, not from the existence of an intermediate same-side drive lane.

This rule applies identically to both:

- `ACCESS_EGRESS` from building to network
- `ACCESS_INGRESS` from network to building

The crossover remains off-network and allocation-free. It is not a lane change, not a temporary network insertion, and not a CCH path segment.

#### 3. Concrete SoA migration

The redesign should not try to preserve the current agent field layout unchanged.

The present SoA is still the right storage model, but building access becomes much simpler if the SoA carries an explicit compact trip/access plan instead of overloading:

- `current_building`
- `target_building`
- `current_node`
- `target_node`
- `current_lane_id`
- `current_path`

with multiple meanings at once.

The recommended migration is targeted expansion, not a wholesale structure change.

##### Keep these existing fields in the final model

These continue to make sense and should remain after the redesign:

- household/building identity: `home_building`, `household_id`, `work_building`
- world state: `pos_x`, `pos_y`
- agent status: `activity`, `planned_activity`, `money`, `journey_start_time`
- location references: `current_building`, `target_building`, `planned_target_building`
- live network state: `current_edge`, `current_lane_id`, `lane_distance`, `speed`, `transit_mode`
- route buffer: `current_path`, `current_path_index`
- mobility/visual state: `has_car`, `vehicle_type`, `pedestrian_type`, `walk_phase`

##### Keep these existing fields only during migration

These are useful while old and new code paths coexist, but they should not survive as authoritative state in the final entrance/exit model:

- `target_node`
- `is_visible`

##### Reuse the existing `transit: u8` slot, but change its meaning

Do not add a second transit-state field.

Instead, replace the current building-access meanings with:

- `0 = TRANSIT_IN_BUILDING`
- `1 = TRANSIT_ACCESS_EGRESS`
- `2 = TRANSIT_NETWORK`
- `3 = TRANSIT_ACCESS_INGRESS`
- `4 = TRANSIT_IMMIGRATING`
- `5 = TRANSIT_INTERSECTION`

This keeps the SoA compact and avoids save/load churn from adding another per-agent state field.

`TRANSIT_IMMIGRATING` is not a building-origin access phase. It is a network-origin border-entry state for agents spawned at a border connection with no origin `BuildingEntrance`.

##### Activity and household shopping intent

`activity` and `planned_activity` describe the owned task, including its in-building stops:

- `0 = home`
- `1 = work`
- `2 = shopping task or other visit`

Household replenishment shopping must not add a new `TRANSIT_*` state. The economy selects one
eligible household member, records that carrier on the household request, writes
`planned_target_building` to the store, and writes `planned_activity = 2`. The normal trip planner
then moves the agent through `IN_BUILDING -> ACCESS_EGRESS -> NETWORK -> ACCESS_INGRESS ->
IN_BUILDING`.

After store arrival, the household economy pass observes the carrier in-building at the store,
updates the household request, and schedules the same agent back home with `planned_target_building`
set to the home building and `planned_activity = 2`. Shopping activity survives home arrival until
the household pass credits the delivered stock and restores home activity, clearing any queued
return reminder. Work scheduling must not interrupt either pickup or delivery acknowledgement.
Cancellation also releases the task through the normal home-return path. Movement code is
responsible only for the trip; household stock, store inventory, budget reservation, refunds, and store revenue are owned by
[`economy.md`](economy.md).

##### Add these new SoA fields

Each active trip needs exact, preplanned local-access targets.

Add:

- `planned_attach_node: u32`
- `planned_detach_node: u32`
- `planned_attach_lane_id: u32`
- `planned_detach_lane_id: u32`
- `planned_attach_lane_d: f32`
- `planned_detach_lane_d: f32`
- `access_flags: u8`
- `next_replan_time: f32`
- `network_replan_failures: u8`

Purpose:

- `planned_attach_node`: chosen road-graph endpoint toward which the origin frontage departure is routed
- `planned_detach_node`: chosen road-graph endpoint from which the destination frontage approach begins
- `planned_attach_lane_id`: exact frontage-side lane to enter after `ACCESS_EGRESS`
- `planned_detach_lane_id`: exact frontage-side lane used for the final destination-side network approach and the exact network exit point
- `planned_attach_lane_d`: exact lane distance where the agent leaves short egress and enters the origin frontage lane
- `planned_detach_lane_d`: exact lane distance where the agent leaves the destination frontage lane and enters short ingress
- `access_flags`: compact authoritative trip metadata for plan validity, zero-hop routing, flow-field provenance, immigration-origin handling, and freight border destinations
- `next_replan_time`: absolute `sim_time` gate; the planner may only build or rebuild a trip when `sim_time >= next_replan_time`
- `network_replan_failures`: watchdog counter for consecutive failed live network/access replans; reset on successful planning, trip completion, recovery and road-edit route invalidation; preserved by format-75 save/load

This is the minimum set that turns building access into exact planned legs, while also preventing failed trips from calling pathfinding every tick.

Use `u32` rather than `usize` for the planned lane IDs:

- `LaneSystem::lanes` still uses `Vec<Lane>` and is indexed with `usize` at the implementation boundary
- the SoA field should store a compact lane ID with `u32::MAX` as the invalid sentinel
- convert `u32 -> usize` only after a bounds check when reading from `LaneSystem::lanes`

For this project, `u32` is the correct tradeoff. Road lane counts per edge are already tiny, active lane counts are nowhere near 4 billion, and if long-session tombstone growth ever makes lane IDs uncomfortably large, the right fix is lane compaction/remapping or slot reuse, not widening every agent field to `usize`.

Use `u32::MAX` as the invalid sentinel for `planned_attach_node` and `planned_detach_node` too.

##### Exact flag layouts

`BuildingEntrance.flags` is derived cache state. It must use this exact bit layout:

- `0x01 = ENTRANCE_FOOT_VALID`
- `0x02 = ENTRANCE_CAR_VALID`
- `0x04 = ENTRANCE_FOOT_FWD_VALID`
- `0x08 = ENTRANCE_FOOT_BKW_VALID`
- `0x10 = ENTRANCE_CAR_FWD_VALID`
- `0x20 = ENTRANCE_CAR_BKW_VALID`
- `0x40 = reserved`, must be zero
- `0x80 = reserved`, must be zero

Consistency rules:

- `ENTRANCE_FOOT_VALID` is set iff either `ENTRANCE_FOOT_FWD_VALID` or `ENTRANCE_FOOT_BKW_VALID` is set
- `ENTRANCE_CAR_VALID` is set iff either `ENTRANCE_CAR_FWD_VALID` or `ENTRANCE_CAR_BKW_VALID` is set

Reset and save rules:

- rebuild starts from `flags = 0`
- rebuild recomputes every flag from authoritative building + edge + lane data in one pass
- `BuildingEntrance.flags` is derived cache state and must never be saved

`access_flags` is authoritative per-trip agent state. It must use this exact bit layout:

- `0x01 = ACCESS_PLAN_VALID`
- `0x02 = ACCESS_ZERO_HOP_NODE_PATH`
- `0x04 = ACCESS_PATH_FROM_FLOW_FIELD`
- `0x08 = ACCESS_IMMIGRATION_ORIGIN`
- `0x10 = ACCESS_FREIGHT_BORDER_DESTINATION`
- `0x20 = reserved`, must be zero
- `0x40 = reserved`, must be zero
- `0x80 = reserved`, must be zero

Reset and save rules:

- `access_flags = 0` in `spawn_housed_agent()` and `spawn_border_arrival_agent()`
- `access_flags = 0` in `kill_agent()`
- `access_flags = 0` whenever the agent returns to `IN_BUILDING`
- failed planning and failed replanning must clear `ACCESS_PLAN_VALID`
- successful plan build must rewrite the full used bitset from scratch
- successful `NETWORK` replan must rewrite `ACCESS_ZERO_HOP_NODE_PATH` and `ACCESS_PATH_FROM_FLOW_FIELD`
- successful immigration planning must set `ACCESS_IMMIGRATION_ORIGIN`
- successful freight export planning or freight border replanning must set `ACCESS_FREIGHT_BORDER_DESTINATION`
- `access_flags` must be saved and loaded together with the other trip-plan SoA fields

##### Exact planned-node sentinel and lifecycle rules

Use `u32::MAX` as the invalid sentinel for both `planned_attach_node` and `planned_detach_node`.

Use these exact lifecycle rules:

- if `access_flags & ACCESS_PLAN_VALID == 0`, then both planned nodes must be `u32::MAX`
- if `access_flags & ACCESS_PLAN_VALID != 0` and `ACCESS_FREIGHT_BORDER_DESTINATION == 0`, then both planned nodes must be `< graph.node_count()`
- for an ordinary building-origin trip:
  - `planned_attach_node` must equal either `origin_edge.start_node` or `origin_edge.end_node`
  - `planned_detach_node` must equal either `destination_edge.start_node` or `destination_edge.end_node`
- for an immigration trip:
  - `planned_attach_node = border_node`
  - `planned_detach_node` follows the ordinary destination rule
- for a freight export trip with `ACCESS_FREIGHT_BORDER_DESTINATION`:
  - `target_building = usize::MAX`
  - `freight_target_border_node = planned_detach_node`
  - `planned_detach_node < graph.node_count()`
  - `planned_detach_lane_id = u32::MAX`
  - during the initial building-origin export plan, `planned_attach_node` follows the ordinary origin rule
  - after road-edit route invalidation, `planned_attach_node` and `planned_attach_lane_id` may be `u32::MAX` while `ACCESS_PLAN_VALID | ACCESS_FREIGHT_BORDER_DESTINATION` remains set; the current lane or node anchor plus `freight_target_border_node` is then the authoritative replan context
- `planned_attach_node` is written once on successful initial planning and remains immutable until the trip completes, aborts, or is cancelled
- `planned_detach_node` is written on successful initial planning and may be replaced by successful `NETWORK` replans
- entering `IN_BUILDING`, trip cancellation, trip completion, `ACCESS_EGRESS` abort back to building, and `kill_agent()` must clear both planned nodes to `u32::MAX`

##### Do not add these to SoA

These belong in the per-building entrance cache, not on every agent:

- `door_pos`
- `curb_pos`
- `entrance_s_m`
- lane candidate lists
- side-specific geometry vectors
- any other entrance shape data

The building cache is shared O(B) data. Putting it in SoA would multiply memory traffic by agent count for no gain.

##### Field semantics after migration

After the migration, the important fields should mean exactly this:

- `current_building`: valid while the agent is inside a building and during `ACCESS_EGRESS` from that origin building; invalid otherwise
- `target_building`: the building being approached or reserved as the current destination
- `current_node`: last graph node physically reached on the live network
- `current_lane_id` and `lane_distance`: live network position only, never a planned access target
- `current_path`: network leg only, never local building access
- `planned_*`: immutable trip-plan scalars for the current trip until a replan occurs
- `next_replan_time`: earliest allowed retry time after a planning or replanning failure

##### Exact `current_node` contract

`current_node` has one meaning only:

- the last graph node physically reached by the agent on the live road/path network

Use this exact rule:

1. `current_node` is authoritative only while the agent is on the live network in `TRANSIT_NETWORK`, `TRANSIT_IMMIGRATING`, or `TRANSIT_INTERSECTION`.
2. While the agent is in `TRANSIT_IN_BUILDING`, `TRANSIT_ACCESS_EGRESS`, or `TRANSIT_ACCESS_INGRESS`, `current_node = u32::MAX`.
3. While the agent is lane-bound between two graph nodes, `current_node` remains the last node actually reached. It must not advance early just because `current_lane_id` implies a future terminal node.
4. `current_node` advances only when the agent actually reaches a graph node and consumes that hop in network movement.
5. Replanning from a lane may compute a future `replan_start_node`, but that does not mutate `current_node` by itself.
6. Save/load must preserve this exact meaning. `current_node` is never a synonym for "next node", "planned detach node", or "current lane terminal node".
7. When the agent leaves the live network and enters `TRANSIT_ACCESS_INGRESS` or `TRANSIT_IN_BUILDING`, clear `current_node` back to `u32::MAX`.

In the final model:

- `target_node` should be deleted once network planning and replanning read from `planned_detach_node` plus `current_path`
- `is_visible` should be deleted once rendering derives visibility from transit state

The intended visibility rule is simple:

- `TRANSIT_IN_BUILDING` => hidden
- `TRANSIT_ACCESS_EGRESS`, `TRANSIT_NETWORK`, `TRANSIT_ACCESS_INGRESS`, `TRANSIT_IMMIGRATING`, `TRANSIT_INTERSECTION` => visible

The intended visible-model rule is also simple:

- `MODE_WALK` => render a character
- `MODE_CAR` => render a car

The entrance/exit rewrite is mode-preserving:

- `MODE_WALK` remains a character during `ACCESS_EGRESS`, `NETWORK`, and `ACCESS_INGRESS`
- `MODE_CAR` remains a car during `ACCESS_EGRESS`, `NETWORK`, and `ACCESS_INGRESS`

The local access phases must not silently swap a car trip into a pedestrian visual or a foot trip into a vehicle visual.

##### Render-height ownership

Local access movement owns XZ positions; it does not cache an independent elevation profile.
For both cars and pedestrians, `ACCESS_EGRESS` and `ACCESS_INGRESS` use the same current
world-surface query: owned road top, then flat building support, then accepted generation-matched
graded terrain/CDT, with visual terrain as the unowned fallback. Pedestrians sample at their
origin; rigid vehicles sample their footprint as described below. Keep 0.02 m clearance above
the supporting surface. Original source terrain and a maximum of road,
pad and terrain heights are not valid substitutes: terrain cut away beneath a yard must not
lift an agent above that yard. This applies equally to zoned and explicitly placed buildings.

Network-bound agents retain lane geometry heights; sidewalk walkers retain the existing curb
step offset. Ground heights are resampled when snapshots are built, so new terrain/site
products need no route rewrite or cached-access-height invalidation. Terrain publication and
pending-product limitations remain owned by [`earthworks.md`](earthworks.md).

Off-lane vehicles use one Rust rigid-footprint support solver in snapshots and after visual
interpolation. Mesh loading registers model-local bounds and bottom contacts once; it does not
change simulation movement or save data. Four yaw-aligned footprint corners define a least-squares
pitch/roll plane. Preserve the existing XZ heading when constructing its orthonormal basis;
model -Z still faces travel. Query the final rotated XZ of the prepared contacts, then choose the
smallest origin height that clears them all by 0.02 m. Contacts include a 3×3 bounds grid and up
to 64 distinct mesh-bottom vertices. Registration rejects invalid geometry; the renderer then
uses its matching procedural fallback instead of mismatched dimensions.

A centre height and triangle normal alone cannot support a rigid car spanning road/apron/pad
grade breaks. The footprint contract applies to both sides and both access directions, remains
level when the entire footprint is on a level pad, and permits rigid-body clearance above lower
parts of a concave transition. It is not suspension simulation or continuous chassis collision.
Lane-bound cars retain lane geometry; pedestrians retain their existing orientation.
The superseded optional-normal query pipeline is removed. The production ownership query returns
height only; vehicle orientation continues to derive from the footprint, not a centre-face normal.
The old direct, non-snapshot car/pedestrian exporters are removed; they had no callers and bypassed
the shared surface contract. Instance rendering consumes the coherent snapshot exports only.

Car transforms, stable IDs and off-lane flags are exported from a single snapshot read. After
interpolating XZ and yaw, Godot requests the same Rust solve for flagged cars. This read uses a
nonblocking core lock: if busy/unprepared, only those cars use their supported snapshot poses;
ordinary lane interpolation continues. Interpolation caches the pose actually uploaded. Changes
between lane and access ownership snap to the target pose instead of blending unsupported
geometry across owners. No per-agent persistent height cache or additional route state is added.

The allocator prepares its existing site/chunk index once before the snapshot loop. Repeated
off-lane height queries allocate nothing, compile nothing and visit only local road owners,
nearby indexed sites and containing fixed terrain tiles, not the entire building or terrain
store. Each vehicle solve performs four fit queries plus at most 73 contact queries, independent
of city population. Rayon fills existing transform buffers in parallel without changing instance
order or allocating per vehicle; the snapshot iterator borrows buckets without a staging vector.
Existing camera culling happens before those queries; lane-bound agents avoid footprint probes.
Since `SIM-02-K` part 2 the snapshot culls before posing, on each lane agent's lane bounds; each
site query skips a site whose lot centre lies beyond the largest site radius plus 0.5 m, and a
vehicle's contact samples share one gathered set of nearby sites, with unchanged answers (see
the [step results](simulation.md#step-results)).

If a later feature needs temporary render suppression unrelated to transit state, add a narrowly scoped visual/debug flag then. Do not keep `is_visible` as a general-purpose state bucket just because the old system used it.

That separation is the main reason to accept the SoA edit.

##### Memory budget

At 1,000,000 agents, the added raw field cost is approximately:

- `u32 × 4` = about 16 MB
- `f32 × 3` = about 12 MB
- `u8 × 1` = about 1 MB

Total: about 29 MB plus normal `Vec` overhead.

That is a meaningful increase, but it is still cheap compared to the cost of keeping ambiguous access state and rebuilding it in the hot path every tick.

##### Save/load and lifecycle impact

Save format 58 remaps both planned lane IDs through the saved directed lane identities, alongside
the active lane. Building entrances rebuild using the borrowed asset catalogue before agent
restoration; no catalogue clone is required. Network and ingress trips may have no origin attach
after a network replan, but must retain a valid destination detach. Version 57 destination lanes
are reconstructed from the target building's legal frontage lanes and planned directed node;
stale runtime-array IDs are never interpreted as rebuilt lane IDs.

The SoA migration requires coordinated updates in all agent lifecycle code:

- `spawn_housed_agent()` and `spawn_border_arrival_agent()`
- `kill_agent()`
- save/load of agent state
- benchmark/test setup that manually populates agent fields
- any code that assumes the old transit-state names or meanings
- render/snapshot code that currently reads `is_visible`
- any pathing or replanning code that currently reads `target_node`

There will be two save/load passes:

- migration pass: support both the legacy fields and the new trip-plan fields while the old and new logic overlap
- cleanup pass: drop `target_node` and `is_visible` from the authoritative agent save schema once all readers are removed

The SoA invariant remains unchanged: every field must still have exactly `self.count` elements at all times.

##### Migration rule

The rule for this redesign is:

- accept new compact scalar SoA fields when they encode exact trip/access state
- reject new SoA fields when they duplicate building geometry or derived lane topology already cached elsewhere

### Proposed execution model

Replace the current building access behavior with four explicit phases:

1. `IN_BUILDING`
2. `ACCESS_EGRESS`
3. `NETWORK`
4. `ACCESS_INGRESS`

`INTERSECTION` can remain as the vehicle-only junction phase inside `NETWORK`.

##### Replan timing contract

Trip planning and replanning must follow one deterministic timing rule:

- at most one planning attempt per agent per tick
- planning is only allowed when `sim_time >= next_replan_time`
- `next_replan_time` uses the same time base as `journey_start_time` and `AgentSystem::sim_time`

Use these fixed retry delays:

- `BUILDING_REPLAN_DELAY_S = 30.0`
- `NETWORK_REPLAN_DELAY_S = 5.0`

The longer building delay is acceptable because the agent is hidden inside a building. The shorter network delay keeps stranded visible agents responsive without reintroducing per-tick CCH thrash.

Successful planning or replanning must:

- write a complete new trip plan
- clear any stale failure state
- set `next_replan_time = 0.0`

Failed planning or replanning must:

- clear the invalid active network/path targets for that failed attempt
- set `next_replan_time = sim_time + retry_delay`
- never immediately loop into a second planning attempt in the same tick
- for live network/access replans, increment `network_replan_failures`; after three consecutive failures, cancel the active trip via watchdog recovery instead of retrying forever

#### `IN_BUILDING`

- Agent is hidden or represented as inside the building.
- `current_building` is valid.
- No local path is being reconstructed.
- When home and work are the same farm, the authored shift changes activity in place. A same-building
  target clears the pending transition without entering `ACCESS_EGRESS` or planning a road path.
  Changing that job preserves any home-bound shopping trip and returns an on-site idle worker to
  home activity. Home/work assignment changes invalidate the existing schedule cache (`ECON-08`).
- If the economy has selected a destination and `sim_time >= next_replan_time`, the agent may attempt exactly one trip plan build at the start of the tick.
- For household shopping, the economy-owned request must already have selected this agent as the
  carrier before writing `planned_target_building`; the entrance/exit system does not choose the
  shopper.
- A successful ordinary building-origin plan build from `IN_BUILDING` must perform these exact writes before the agent begins `ACCESS_EGRESS`:
  - `target_building = chosen destination building`
  - `planned_attach_node`, `planned_detach_node`, `planned_attach_lane_id`, `planned_detach_lane_id`, `planned_attach_lane_d`, and `planned_detach_lane_d` from the chosen candidate
  - `access_flags = ACCESS_PLAN_VALID`, plus:
    - `ACCESS_ZERO_HOP_NODE_PATH` iff the chosen node-path portion is zero-hop
    - `ACCESS_PATH_FROM_FLOW_FIELD` iff the accepted `current_path` came from the flow-field fast path
    - `ACCESS_IMMIGRATION_ORIGIN` cleared
  - `current_path = chosen node path including both endpoint nodes`, or `[]` if the node-path portion is zero-hop
  - `current_path_index = 1` iff `current_path.len() >= 2`; otherwise `0`
  - `current_node = u32::MAX`
  - `current_edge = usize::MAX`
  - `current_lane_id = usize::MAX`
  - `lane_distance = 0.0`
  - `speed = 0.0`
  - `pos_x`, `pos_y = origin door_pos`
  - `transit = TRANSIT_ACCESS_EGRESS`
- If that plan build fails, the agent stays in `IN_BUILDING`, keeps its requested destination/activity, and sets `next_replan_time = sim_time + BUILDING_REPLAN_DELAY_S`.
- A save keeps that retry time: the loader recognises an agent in `IN_BUILDING` with no plan and `next_replan_time > 0` (`save/agents.rs::loaded_departure_backoff`) and keeps the timer while it clears the plan fields, so a game loaded mid-backoff retries at the same tick as the unsaved one (`SAVE-03`). Before, the loader zeroed the timer and the agent retried at once.

#### `IMMIGRATING`

- `IMMIGRATING` starts at an external border-node origin, not at a building door.
- It has no origin entrance cache and never enters `ACCESS_EGRESS`.
- The destination is the immigrant's claimed home building, which uses the ordinary destination entrance cache and destination-side `planned_detach_*` fields.
- Immigration trips are node-anchored at spawn:
  - `current_building = usize::MAX`
  - `target_building = home_building`
  - `current_node = border_node`
  - `planned_attach_node = border_node`
  - `planned_attach_lane_id = u32::MAX`
  - `planned_attach_lane_d = 0.0`
- A move-in with a car and a reserved place in its home catchment plans with `MODE_CAR` to that
  place; one without plans with `MODE_WALK` to the home door. The carrier is spawned with
  `MODE_CAR`, and the walk plan's mode replaces it before it sets out.
- Immigration planning uses CCH only. Flow fields are never used for the initial immigrant trip because the destination is a specific home building and the origin is not `IN_BUILDING`.
- The origin local-access cost is exactly `0.0`.
- If the initial immigration plan succeeds, transition immediately from `IMMIGRATING` to `NETWORK` with these exact writes:
  - `access_flags = ACCESS_PLAN_VALID | ACCESS_IMMIGRATION_ORIGIN`
  - additionally set `ACCESS_ZERO_HOP_NODE_PATH` iff `planned_attach_node == planned_detach_node`; otherwise clear it
  - clear `ACCESS_PATH_FROM_FLOW_FIELD`
  - `current_path = chosen node path including both endpoint nodes`, or `[]` if the node-path portion is zero-hop
  - `current_path_index = 1` iff `current_path.len() >= 2`; otherwise `0`
  - `current_node = border_node`
  - `current_edge = usize::MAX`
  - `current_lane_id = usize::MAX`
  - `lane_distance = 0.0`
  - `speed = 0.0`
  - `pos_x`, `pos_y = border_node position`
  - `transit = TRANSIT_NETWORK`
- If the initial immigration plan fails, remain visible at the border node, keep `current_node = border_node`, and set `next_replan_time = sim_time + NETWORK_REPLAN_DELAY_S`.
- After the handoff to `NETWORK`, all normal `NETWORK`, zero-hop, and `ACCESS_INGRESS` rules apply.

#### `ACCESS_EGRESS`

- Agent moves from `door_pos` to the exact mode-specific local access handoff point.
- `ACCESS_EGRESS` covers only that short local building-to-outside segment.
- The target lane id and target lane distance are already known from the trip plan.
- For `MODE_WALK`, the local handoff point is the sidewalk or foot-lane access point implied by `planned_attach_lane_id` and `planned_attach_lane_d`, and the visible model remains a character.
- For `MODE_CAR`, no additional side filtering happens during movement. The planned attach lane already reflects the parent edge's `vehicle_frontage_access` policy, so `SameSideOnly` and `BothSides` are both handled by trip planning rather than by per-tick egress heuristics.
- For `MODE_CAR`, the final local handoff target is the exact vehicle-lane attach point implied by `planned_attach_lane_id` and `planned_attach_lane_d`, and the visible model remains a car.
- For opposite-side `BothSides` car access, the local movement path must follow the deterministic crossover polyline from the rule above rather than a single straight diagonal segment.
- When the local access target is reached, the agent attaches to the exact lane and exact distance from the plan.
- No replanning is allowed during ordinary egress movement.
- If the origin entrance cache becomes invalid, or the planned attach lane/node is no longer legal before attachment, abort the trip.
- Trip abort from `ACCESS_EGRESS` is exact:
  - snap the agent back to the origin building's cached `door_pos`
  - `current_building` remains the origin building
  - `target_building = usize::MAX`
  - clear `current_path`
  - `current_path_index = 0`
  - `current_node = u32::MAX`
  - `current_edge = usize::MAX`
  - clear `current_lane_id` and live network position
  - `lane_distance = 0.0`
  - `speed = 0.0`
  - `planned_attach_node = u32::MAX`
  - `planned_detach_node = u32::MAX`
  - `planned_attach_lane_id = u32::MAX`
  - `planned_detach_lane_id = u32::MAX`
  - `planned_attach_lane_d = 0.0`
  - `planned_detach_lane_d = 0.0`
  - `access_flags = 0`
  - transition to `IN_BUILDING`
  - set `next_replan_time = sim_time + BUILDING_REPLAN_DELAY_S`

No midpoint heuristics are needed here.

#### `NETWORK`

- Agent travels the road/pathing network normally.
- The network leg starts from the exact planned attach point, not from a guessed endpoint-only abstraction.
- The network leg owns the origin frontage-lane travel from the exact attach point on `planned_attach_lane_id` at `planned_attach_lane_d` to `planned_attach_node`.
- The network leg also owns the destination frontage-lane travel from `planned_detach_node` to the exact detach point on `planned_detach_lane_id` at `planned_detach_lane_d`.
- For `MODE_CAR`, a same-edge direct frontage candidate is also valid when all of these are true:
  - `planned_attach_lane_id == planned_detach_lane_id`
  - `planned_attach_lane_d <= planned_detach_lane_d`
  - both buildings use that same legal frontage lane
  - in that case, the network leg is the direct lane segment from `planned_attach_lane_d` to `planned_detach_lane_d` on that lane, with no endpoint wrap
  - the node-path portion of `current_path` is intentionally empty even though `planned_attach_node != planned_detach_node`
- If `planned_attach_node == planned_detach_node`, the trip has a zero-hop network leg:
  - the node-path portion of `current_path` is intentionally empty
  - this is not a planning failure
  - the agent still enters `NETWORK` after the origin-side handoff and follows any remaining planned frontage/network segments for that trip
- Replanning is checked at the start of the tick, before movement.
- A `NETWORK` replan is triggered only when one of these becomes true:
  - `current_path` is empty before the trip has reached its detach target, unless this is either:
    - the valid zero-hop case with `planned_attach_node == planned_detach_node`
    - the valid same-edge direct frontage case where the agent is already attached to `planned_detach_lane_id` and still has not reached `planned_detach_lane_d`
  - the next unread path hop references a deleted or non-adjacent graph element
  - the current lane or current node anchor is no longer valid
  - the destination entrance cache no longer provides the planned detach lane/node
- If a trigger fires and `sim_time >= next_replan_time`, attempt exactly one replan from the current network anchor:
  - use `(current_lane_id, lane_distance)` when the current lane is still valid
  - otherwise use `current_node`
- If that replan succeeds, replace the full network leg and the destination-side `planned_detach_*` fields with these exact writes:
  - if replanning from a valid current lane:
    - `replan_start_node = lane_terminal_node(current_lane_id)`
    - `current_path = chosen node path including replan_start_node and planned_detach_node`, or `[]` if that node-path portion is zero-hop
  - if replanning from `current_node`:
    - `replan_start_node = current_node`
    - `current_path = chosen node path including replan_start_node and planned_detach_node`, or `[]` if that node-path portion is zero-hop
  - `current_path_index = 1` iff `current_path.len() >= 2`; otherwise `0`
  - do not mutate `current_node` during replan success unless the agent has physically reached a new node during movement earlier in the same tick
  - overwrite `planned_detach_node`, `planned_detach_lane_id`, and `planned_detach_lane_d`
  - preserve `planned_attach_node`
  - clear `ACCESS_PATH_FROM_FLOW_FIELD`
  - set `ACCESS_ZERO_HOP_NODE_PATH` iff `current_path.is_empty()`
  - keep `ACCESS_PLAN_VALID`
  - keep the current lane/node anchor unchanged
  - keep `speed` unchanged
  - remain in `NETWORK`
- If that replan fails, the fallback is exact:
  - clear `current_path`
  - keep the agent at its current valid lane/node anchor
  - keep the current travel mode
  - keep the current destination
  - set movement speed to zero until the next allowed retry
  - set `next_replan_time = sim_time + NETWORK_REPLAN_DELAY_S`
- If repeated live network/access replans hit the watchdog threshold, cancel the active trip instead of preserving the visible stall:
  - for ordinary housed non-freight citizens, place the agent back inside `home_building`, clear destination/access/path/lane state, set home activity, and reset `next_replan_time` plus `network_replan_failures`
  - for freight carriers, immigrant carriers, pending household arrivals, or agents without a valid home, recover to a connected border node, preferring the freight target border/current anchor/planned anchors before the first connected border; keep a valid building target in `TRANSIT_IMMIGRATING`, otherwise remain route-less in `TRANSIT_NETWORK`
- If `sim_time < next_replan_time`, do not attempt another replan and do not hide the agent.
- Each failed replan, the recovery and its target, junction turn or road misses, invalid access plans and departures that cannot be planned are logged on `events` with the planner's own rejection reasons ([trip failures](debug.md#trip-failures), `DEBUG-06`).

#### `ACCESS_INGRESS`

- Agent begins ingress from the exact mode-specific local access handoff point derived from `planned_detach_lane_id` and `planned_detach_lane_d`.
- The destination frontage segment is no longer part of `ACCESS_INGRESS`; it has already been consumed by `NETWORK`.
- `ACCESS_INGRESS` covers only the short outside-to-`door_pos` local access segment.
- For `MODE_WALK`, the ingress origin is the sidewalk or foot-lane handoff point and the visible model remains a character.
- For `MODE_CAR`, no additional side filtering happens during movement. The planned detach lane already reflects the parent edge's `vehicle_frontage_access` policy, so `SameSideOnly` and `BothSides` are both handled by trip planning rather than by per-tick ingress heuristics.
- For `MODE_CAR`, the ingress origin is the exact vehicle-lane detach point and the visible model remains a car.
- For opposite-side `BothSides` car access, the local movement path must follow the deterministic crossover polyline from the rule above rather than a single straight diagonal segment.
- When the door is reached, the agent becomes `IN_BUILDING` with these exact writes:
  - `pos_x`, `pos_y = door_pos`
  - `current_building = target_building`
  - `target_building = usize::MAX`
  - clear `current_path`
  - `current_path_index = 0`
  - `current_node = u32::MAX`
  - `current_edge = usize::MAX`
  - `current_lane_id = usize::MAX`
  - `lane_distance = 0.0`
  - `speed = 0.0`
  - `planned_attach_node = u32::MAX`
  - `planned_detach_node = u32::MAX`
  - `planned_attach_lane_id = u32::MAX`
  - `planned_detach_lane_id = u32::MAX`
  - `planned_attach_lane_d = 0.0`
  - `planned_detach_lane_d = 0.0`
  - `access_flags = 0`
  - `transit = TRANSIT_IN_BUILDING`
- No replanning is allowed during ordinary ingress movement.
- Arrival preserves shopping activity at both the store and home until the economy acknowledges
  pickup or delivery. Other arrivals at home set home activity; other destinations preserve purpose.
- Arrival only changes the agent's location and activity state. Economy-specific side effects such
  as household-stock fulfillment, store revenue, reservation release, or return-trip scheduling must
  be applied by the owning economy pass after it observes the agent in `TRANSIT_IN_BUILDING`.
- If the destination entrance cache becomes invalid before the door is reached, abort ingress and return to the last network-side detach anchor:
  - restore the agent to the exact detach point on `planned_detach_lane_id` at `planned_detach_lane_d`
  - `current_node = planned_detach_node`
  - `current_edge = parent road edge of planned_detach_lane_id`
  - `current_lane_id = planned_detach_lane_id`
  - `lane_distance = planned_detach_lane_d`
  - `speed = 0.0`
  - clear `current_path`
  - transition to `NETWORK`
  - if `sim_time >= next_replan_time`, attempt exactly one `NETWORK` replan immediately
  - otherwise wait in `NETWORK` until `next_replan_time`
- If that immediate `NETWORK` replan fails, apply the normal `NETWORK` fallback and cooldown.

No `abs(agent_prog - frontage_t * edge_len) < 4.0` arrival test is needed.

##### Exact `NETWORK -> ACCESS_INGRESS` trigger

The final design keeps the long destination frontage approach inside `NETWORK`. `ACCESS_INGRESS` is only the short outside-to-building-entry phase.

Use this exact rule:

1. `current_path` is authoritative only for the road-network leg between `planned_attach_node` and `planned_detach_node`.
2. After the node-path portion is exhausted, `NETWORK` continues to own the destination frontage-lane segment from `planned_detach_node` to `planned_detach_lane_d` on `planned_detach_lane_id`.
3. Transition from `NETWORK` to `ACCESS_INGRESS` occurs exactly when both are true:
   - `current_lane_id == planned_detach_lane_id`
   - `lane_distance >= planned_detach_lane_d`
4. If the node-path portion is exhausted at `planned_detach_node`, the agent must stay in `NETWORK` until the destination frontage-lane segment is also consumed.
5. If `current_path` is exhausted at any other node and this is not the valid zero-hop case, do not enter `ACCESS_INGRESS`.
   - stay in `NETWORK`
   - clear the invalid path
   - follow the normal `NETWORK` replan policy
6. On the transition tick:
   - compute the exact local ingress origin from `planned_detach_lane_id` and `planned_detach_lane_d`
   - if `transit_mode == MODE_WALK`, use the sidewalk or foot-lane handoff point
   - if `transit_mode == MODE_CAR`, use the exact vehicle-lane detach point
   - snap the world position to that exact local ingress origin
   - clear `current_path`
   - `current_node = u32::MAX`
   - `current_edge = usize::MAX`
   - `current_lane_id = usize::MAX`
   - `lane_distance = 0.0`
   - `speed = 0.0`
   - keep the already chosen `planned_detach_lane_id` and `planned_detach_lane_d` as the ingress origin reference
   - enter `ACCESS_INGRESS`
7. During `ACCESS_INGRESS`, the agent moves from that exact local ingress origin to `door_pos` without changing `transit_mode` or render model. No second network insertion occurs.

This removes the old "reach frontage node, then push back onto frontage edge" hack completely while also keeping `ACCESS_INGRESS` short. The frontage edge is now an explicit planned network-side approach primitive, and ingress begins only at the exact mode-specific local access origin.

##### Exact `ACCESS_EGRESS -> NETWORK` trigger

The final design also keeps the long origin frontage departure inside `NETWORK`. `ACCESS_EGRESS` is only the short building-entry-to-outside phase.

Use this exact rule:

1. `ACCESS_EGRESS` ends when the agent reaches the exact mode-specific local handoff point implied by `planned_attach_lane_id` and `planned_attach_lane_d`.
   - if `transit_mode == MODE_WALK`, this is the sidewalk or foot-lane handoff point
   - if `transit_mode == MODE_CAR`, this is the exact vehicle-lane attach point
2. On the transition tick:
   - snap the world position to that exact attach point
   - `current_building = usize::MAX`
   - `current_node = lane_origin_node(planned_attach_lane_id)`
   - set `current_lane_id = planned_attach_lane_id`
   - `current_edge = parent road edge of planned_attach_lane_id`
   - set `lane_distance = planned_attach_lane_d`
   - if `transit_mode == MODE_CAR`, set `speed = min(AGENT_DRIVEWAY_SPEED_MS, parent edge speed limit of planned_attach_lane_id)`
   - if `transit_mode == MODE_WALK`, set `speed = 0.0`
   - clear any stale local-only state
   - enter `NETWORK`
3. After the transition, `NETWORK` continues along the origin frontage lane until `planned_attach_node`, then follows the node-path portion of `current_path`, then performs the destination frontage-lane approach.
4. `ACCESS_EGRESS` must not absorb the long origin frontage segment from the attach point to `planned_attach_node`.

This keeps egress symmetric with ingress:

- `ACCESS_EGRESS` = short `door -> exact outside handoff point`
- `NETWORK` = origin frontage departure + node path + destination frontage approach
- `ACCESS_INGRESS` = short `exact outside handoff point -> door`

At both boundaries, `current_node` stays a last-reached-node anchor:

- on `ACCESS_EGRESS -> NETWORK`, it becomes the origin node of the attached lane because the agent has entered that lane segment but has not yet reached its terminal node
- on `NETWORK -> ACCESS_INGRESS`, the agent has already physically consumed the detach-node approach while still in `NETWORK`, so after detaching into local ingress `current_node` is cleared back to `u32::MAX` with the rest of the live-network anchor state

##### Exact local-access geometry, distance, and time rules

Planning and runtime movement must use the same local-access math.

Use these exact helper definitions:

- `local_access_point(mode, lane_id, lane_d, curb_pos) -> Vector2`
- `local_access_speed(mode) -> f32`
- `local_access_distance(...) -> f32`
- `local_access_time_s(distance, mode) -> f32`

Rules:

1. `local_access_point(MODE_WALK, ..., curb_pos) = curb_pos`
2. `local_access_point(MODE_CAR, lane_id, lane_d, ...) = sample_pos_on_lane(lane_id, lane_d)`
3. `local_access_speed(MODE_WALK) = AGENT_WALK_SPEED_MS = 4.0` for plans; a walker steps at that times its own pace
4. `local_access_speed(MODE_CAR) = AGENT_DRIVEWAY_SPEED_MS = 5.0` (a freight carrier on its dock's route steps at `FREIGHT_YARD_SPEED_MS = 3.0`; no plan prices that route)
5. Segment distance is planar Euclidean distance in XZ:
   - `segment_distance(a, b) = sqrt((a.x - b.x)^2 + (a.y - b.y)^2)`
6. `local_access_distance` must use the exact local path shape for the chosen mode and lane:
   - `MODE_WALK`: `segment_distance(door_pos, curb_pos)`
   - `MODE_CAR` with same-side access: `segment_distance(door_pos, chosen lane point)`
   - `MODE_CAR` with opposite-side `BothSides` crossover: `segment_distance(door_pos, same_side_cross_point) + segment_distance(same_side_cross_point, opposite_side_cross_point) + segment_distance(opposite_side_cross_point, chosen lane point)`
7. `local_access_time_s(distance, mode) = distance / local_access_speed(mode)`
8. Local-access cost is identical to local-access time in seconds.
9. `ACCESS_EGRESS` movement must follow the exact local path shape above at constant `local_access_speed(mode)`, clamping the final step onto the last segment endpoint.
10. `ACCESS_INGRESS` movement must follow the same exact local path shape in reverse at constant `local_access_speed(mode)`, clamping the final step onto the last segment endpoint.
11. No pathfinding, lane search, or heuristic offset is allowed inside `ACCESS_EGRESS` or `ACCESS_INGRESS`.

##### Local-access capacity policy

V1 of the generic entrance/exit system has no building-side reservation, queue, or contention model.

Use this exact rule:

1. Every `BuildingEntrance` used by this spec has effectively unlimited local-access throughput.
2. `ACCESS_EGRESS` never waits for a driveway slot, bay reservation, or building-side queue token.
3. `ACCESS_INGRESS` never waits for a driveway slot, bay reservation, or building-side queue token.
4. No per-building or per-anchor occupancy counter participates in trip legality, trip start, or local-access movement.
5. Multiple agents may traverse the same local-access segment at the same time. This is accepted v1 behavior.
6. If a future freight or service system needs building-side contention, it must be added as a separate extension that binds to asset-authored anchors rather than changing the base local-access geometry rules in this document.
7. Until that future extension exists, optional `service` anchors are ignored by the generic entrance/exit system; ordinary trips use only the required `entrance` anchor named `main`.

This keeps the base rewrite cheap and deterministic. Building-side queues, bay reservations, and spillback are explicitly deferred instead of being approximated implicitly.

##### Exact frontage-lane legality and cost rules

Candidate legality and frontage-lane cost must use the lane's directed origin/terminal nodes.

Define:

- `lane_origin_node = edge.start_node` if `lane.is_fwd == true`; otherwise `edge.end_node`
- `lane_terminal_node = edge.end_node` if `lane.is_fwd == true`; otherwise `edge.start_node`

Use these exact rules:

1. An origin attach candidate is legal only if `planned_attach_node == lane_terminal_node(planned_attach_lane_id)`.
2. A destination detach candidate is legal only if `planned_detach_node == lane_origin_node(planned_detach_lane_id)`.
3. Origin frontage-lane travel distance is `lane.length - planned_attach_lane_d`.
4. Destination frontage-lane travel distance is `planned_detach_lane_d`.
5. Origin frontage-lane free-flow time is:
   - `origin_frontage_free_flow_time_s = (lane.length - planned_attach_lane_d) / edge.speed_limit` for `MODE_CAR`
   - `origin_frontage_free_flow_time_s = (lane.length - planned_attach_lane_d) / AGENT_WALK_SPEED_MS` for `MODE_WALK`
6. Destination frontage-lane free-flow time is:
   - `destination_frontage_free_flow_time_s = planned_detach_lane_d / edge.speed_limit` for `MODE_CAR`
   - `destination_frontage_free_flow_time_s = planned_detach_lane_d / AGENT_WALK_SPEED_MS` for `MODE_WALK`
7. If the required frontage segment distance is `<= 1e-6`, its frontage cost is exactly `0.0`.
8. If the required travel speed is non-finite or `<= 1e-6`, the candidate is illegal and must be skipped.
9. For `MODE_WALK`, frontage congestion penalty is always `0.0`.
10. For `MODE_CAR`, frontage congestion penalty is:
   - if `lane.length <= 1e-6`, both frontage penalty terms are exactly `0.0`
   - if `lane.length > 1e-6`:
     - `origin_frontage_penalty_time_s = ((lane.length - planned_attach_lane_d) / lane.length) * lane.live_frontage_delay_s`
     - `destination_frontage_penalty_time_s = (planned_detach_lane_d / lane.length) * lane.live_frontage_delay_s`
11. Final frontage travel time is free-flow plus penalty:
   - `origin_frontage_time_s = origin_frontage_free_flow_time_s + origin_frontage_penalty_time_s`
   - `destination_frontage_time_s = destination_frontage_free_flow_time_s + destination_frontage_penalty_time_s`
12. A candidate with an invalid lane id is illegal and must be skipped before cost comparison.
13. `MODE_CAR` has one additional same-edge direct frontage candidate:
   - if `planned_attach_lane_id == planned_detach_lane_id`
   - and `planned_attach_lane_d <= planned_detach_lane_d`
   - then do not price that candidate as `(lane.length - planned_attach_lane_d) + planned_detach_lane_d` plus a node-path between endpoints
   - instead price the live network segment directly as `planned_detach_lane_d - planned_attach_lane_d`
   - free-flow direct frontage time is `(planned_detach_lane_d - planned_attach_lane_d) / edge.speed_limit`
   - direct frontage penalty time is `((planned_detach_lane_d - planned_attach_lane_d) / lane.length) * lane.live_frontage_delay_s` when `lane.length > 1e-6`; otherwise `0.0`
   - the node-path portion of `current_path` for that candidate is empty, but `ACCESS_ZERO_HOP_NODE_PATH` remains clear because `planned_attach_node != planned_detach_node`
   - this rule exists to allow same-edge same-lane travel between the exact attach and detach points without forcing a fake endpoint wrap

##### Exact frontage congestion-penalty cache

The authoritative road-graph path cost remains free-flow. Only `MODE_CAR` frontage-segment candidate cost incorporates aggregated live congestion.

Use this exact rule:

1. Each vehicle lane owns one derived scalar:
   - `lane.live_frontage_delay_s: f32`
2. `lane.live_frontage_delay_s` is updated at fixed cadence:
   - `FRONTAGE_DELAY_UPDATE_S = 1.0`
3. Only `lane_type == Vehicle` lanes participate. All foot lanes always have `live_frontage_delay_s = 0.0`.
4. At each update, derive one raw observed lane delay from live lane traffic:
   - `lane_vehicle_count = number of MODE_CAR agents currently on that lane`
   - `lane_mean_speed_mps = arithmetic mean of current agent speeds for those cars`
5. If `lane_vehicle_count == 0`, `raw_lane_delay_penalty_s = 0.0`.
6. Otherwise:
   - `observed_speed_mps = clamp(lane_mean_speed_mps, 1.0, edge.speed_limit)`
   - `free_flow_lane_time_s = lane.length / edge.speed_limit`
   - `observed_lane_time_s = lane.length / observed_speed_mps`
   - `raw_lane_delay_penalty_s = clamp(observed_lane_time_s - free_flow_lane_time_s, 0.0, 30.0)`
7. Smooth the cached penalty with a fixed deterministic low-pass filter:
   - `lane.live_frontage_delay_s = 0.75 * lane.live_frontage_delay_s + 0.25 * raw_lane_delay_penalty_s`
8. If `edge.speed_limit <= 1e-6` or `lane.length <= 1e-6`, `lane.live_frontage_delay_s = 0.0`.
9. Candidate evaluation uses only the latest cached `lane.live_frontage_delay_s`. It must not inspect raw live IDM neighbors, gap state, or leader-follower chains during planning.
10. `network_path_time_s` remains the exact CCH or accepted flow-field node-path cost in seconds with no dynamic congestion multiplier.

This keeps dynamic traffic influence cheap and stable: full-network pricing stays free-flow and deterministic, while building-adjacent car choices still see a low-frequency congestion signal. A car's chosen route itself reads the separate car-congestion metric (`TRAFFIC-17`, [`traffic.md`](traffic.md#congestion-aware-car-routing-traffic-17)); no price does.

Economy prices use a second scalar, `lane.frontage_delay_penalty_s`, with the same frontage
formulas. Freight, customer and construction quotes read it. `TransitNetwork::publish_frontage_prices`
copies every lane's live delay into it at the start of each operational hour, before the hourly
economy runs. `frontage_delay_revision` advances only when a published value changes. The live delay
changes almost every simulated second, so pricing it directly would rebuild citywide censuses for
every queued-construction check (`ECON-13-D`). Agent trip planning, including job-search commutes,
keeps reading the live delay.

Save format 75 preserves each live lane's smoothed delay and the network's fractional delay-update
clock. Restore delays through the existing directed-lane/connector identity remap, after rebuilding
lanes. The smoothing history and clock are continuation state: recreating them as zero shifts
traffic sampling and therefore freight quotes even when road geometry and current traffic agree.
Older saves lack this history and initialize it to zero. Save/load remains O(live lanes).
Save format 85 stores the live and published delays separately; formats 75–84 load both from the
single saved delay. Save format 119 also stores each lane's routing delay (`route_delay_s`,
`TRAFFIC-17`); format 118 loads it as 0. Publication advances the quote revision only when a published value changes,
without another traffic scan or allocation. Hiring refreshes its border quotes on that revision.

CCH customization uses `edge.base_cost` alone, matching flow-field costs and the free-flow
contract above. `TRAFFIC-17` adds one car metric beside the free-flow profiles: customized from
`base_cost` plus each edge direction's measured lane delay as a quarter-hourly pure job, with its
own `congestion_revision`, and read only when a car's route is materialized (trip paths,
replans, parking legs, the gridlock detour). Every quote, sweep, bucket join and bound in this
section reads the free-flow metric and `metric_revision`, which an adoption never moves
([`traffic.md`](traffic.md#congestion-aware-car-routing-traffic-17)). Freight caches border sweeps and node-to-node costs. Complete quotes carry the
traffic revision at which they were priced: unchanged traffic reuses them in expected O(1), while
a changed revision lazily reprices only requested quotes, without clearing or reallocating the
whole cache. A warmed cache and a cache rebuilt after load therefore price the same current
traffic. Repricing a local quote evaluates at most four entrance combinations, with expected O(1)
cached node-pair lookups; border quotes use the existing sweep plus at most two entrance options.
Node-pair retention is bounded by O(roads + nodes) prepared storage. Missing pairs, including
misses after that cache fills, use the exact cost-only CCH search with reusable generation-stamped
labels and heaps; no unused node path is built. Complete building/building and border/building
maps likewise have prepared O(roads + nodes + buildings) capacity; saturation computes an exact
uncached quote. Entrance/index invalidation advances their generation in O(1), with a storage
clear only on generation wrap. Border sweeps are prepared before the quotation loop, including
physical dispatch, rather than allocated by a border quote. The saturation regression compares
every directed fixture pair with independent CCH/border costs across invalidation and changing
frontage delays, while all map capacities stay fixed. Recurring supply distinguishes geometry
revisions from CCH metric revisions: price changes retain source/resource/component buckets and
prepared replacement doors, but still invalidate quote freshness and refresh the maximum-speed
search bound. Proposed suppliers use their own directed door route and current frontage delays
through the same prepared node-cost scratch; their private supply handles never enter allocator-ID
route caches. Exact rollback restores their quantity eligibility. The 453-test release economy run
includes different proposed doors, unreachable variants, changing frontage delay and warm reuse
across a CCH metric change. Runtime replacement admission still requires its affected-buyer proof
before activating these projected sources. Clearing query labels is O(1), not a scan over the
prepared city capacity. Household customer feasibility preserves the ordinary direct frontage/node
rules and checks directed pedestrian component reachability with a reusable stack when the
existing constant-time cyclic-component proof does not apply. Base-cost customization invalidates
those tables through a separate CCH metric revision.

Freight delivery quotations also retain fixed lane projection and local access geometry in
indexed, revision-stamped route-cache slots. Batch preparation reserves only added slots;
quotations lazily prepare each requested entrance once per revision without allocation. Road
or entrance invalidation advances the existing generation; it does not sweep building slots.
Business-customer quotes reuse live building endpoints only when their supplied doors match
exactly, so replacement owner IDs cannot alias proposed geometry. Frontage prices remain live.
The same rank order, local access arithmetic and directed route checks price cached and proposed
doors. `demand.md` owns the current tests, timing comparisons and remaining acceptance work.

Commute quotations retain the ordinary planner's path and connector costs while reusing
thread-local CCH search/reconstruction buffers and generation-stamped pedestrian lane labels.
Cold sizing walks O(roads + CCH arcs + lanes/connectors) per caller/Rayon thread. Heap capacity
additionally reflects boundary-edge states: its CCH bound is the sum over nodes of
`(road degree + 1) * upward arc count`, rather than just the number of arcs. Subsequent
queries reuse that storage, including the exact directed connector fallback; actual agent plans
still own their returned path. Commute quotations additionally retain exact network-leg results
in direct slots bounded by O(roads + nodes) per worker. Keys include mode and both nodes.
Pedestrian fallback retains both lane constraints. Car legs, and walking legs covered by the
complete-turn proof below, use the CCH's canonical incoming-edge context and no arrival-lane
constraint: pure CCH costs do not depend on the arrival lane, unrestricted origins ignore the
incoming edge, and FOOT queries ignore vehicle turns. Restricted vehicle origins retain the
exact incoming edge. Source bucket queries share that same context. A collision or miss runs
the ordinary exact query. Topology, CCH metric and physical-lane revisions clear
these results, while door-local and frontage costs remain priced separately. Repeated job scans
retain visited labels per worker instead of allocating them per Rayon task. Prepared-storage
regressions compare paths/costs across metric changes and broken pedestrian connectors, test
cached failures and changed door/frontage terms, and check that query buffers do not grow.
Positive shopping and household-customer walking proofs prepare only pedestrian entrance
ends, sharing each projection across departure and arrival while pricing each direction's
frontage separately. Full candidate searches likewise prepare their four distinct ends once,
retaining the original rank-comparison order. A failed proof lazily prepares the ordinary walking/driving ends and retains its exact
fallback. This avoids car-lane projection when proving a walking trip; it does not remove car
choices from ordinary trip planning. Directed connectivity is scoped to the CCH/lane revision,
while callers validate their current building entrances separately.
Cost forecasts also prepare an ordered, compact copy of pedestrian connector targets per
worker and topology revision, in O(roads + lanes + connections) time/storage. An exhaustive
positive proof skips witness traversal only when every physical incoming foot lane connects
to every outgoing foot lane at its junction, and every live road edge has both pedestrian
directions. This covers the node-pair representative used for parallel edges too. Distinct-target
counts prevent duplicate connectors from concealing a missing turn. The proof preserves a
nonempty lane frontier by induction along any CCH node path and reaches the exact destination
lane at its final junction. Otherwise forecasts retain the complete connector check and
fallback. Stored routes still materialize and validate their witness. The routing oracle checks
exact cost bits across complete, incomplete and rebuilt lane graphs; economy measurements are
in the [ECON-13 follow-up](economy.md#routing-follow-up-2026-10-11).
Full trip selection now uses the same prepared exact quotations. Only the winning building
trip reconstructs an owned route; border and network-replan candidates retain their winning
path in worker scratch and copy it once after selection. Pedestrian fallback predecessors,
connector frontiers and flow-field paths also reuse prepared buffers. Cost-only callers do not
prepare these additional full-route buffers, and invalid/zero-hop requests avoid graph-sized
preparation. Warm storage remains bounded by roads, nodes, lanes and connector links, alongside
the existing degree-weighted CCH query bound. The final stored agent route remains an owned
product. A test-only copy of the former allocating planner compares exact cost bits, ranks,
paths and access flags; the current source audit finds owned query wrappers only in tests.
`demand.md` records validation for the active follow-up; the figures below are historical.

The current DEM-02 performance follow-up, with 25 passing pathing tests, indexes CCH labels directly
by the original road endpoint. Each direction prepares two slots per road plus one slot for
its exact query-origin context, including nonincident incoming edges. Generation stamps keep
warm clearing and lookup O(1), with no hash lookup or allocation. Owned-path callers reuse
thread-local search/reconstruction scratch as well; their returned node vector remains owned.
Existing graph-generation checks rebuild this derived storage after topology changes. Invalid
and same-node requests bypass city-sized preparation. The final build passes 2,264 library tests,
all growth/reload checks and the unchanged saved-town year, with only the known utility assertion
failing. Matched hourly timing improves 7.1613 → 6.9396 ms; daily timing shows no significant
change. The larger DEM-02 performance regression remains open.
`demand.md` owns the measured profile, correctness results and performance acceptance boundary.

Format 75 also preserves each agent's speed, planned target/activity, network-replan failure
count, active lane-change origin/distance/length, overtaking timers and employment lock/unpaid
day counters. These affect arrival or employment decisions and are continuation state. Replacing
them with initial defaults changes shopping completion and freight timing after load. Lane-change
origins use the same lane identity remap as current/attach/detach lanes; building targets use the
existing snapshot building map. This adds O(agents) scalar save/load work and no simulation-tick
work. Exact continuation is validated for freshly written format-75 saves; older saves do not
contain the missing history.

### Path planning strategy

Do not reintroduce building nodes into the road graph.

Instead, treat each building entrance as up to two possible edge-endpoint access options per mode:

- toward `start_node`
- toward `end_node`

The actual number of legal options depends on the cached frontage lanes:

- walking on a valid sidewalk frontage exposes exactly two options
- driving on a `SameSideOnly` road frontage exposes exactly one direct option when car access is valid
- driving on a `BothSides` road frontage may expose up to two direct options
- invalid frontage access exposes zero options

For an ordinary building-origin trip, the planner must:

1. Read the origin entrance cache.
2. Read the destination entrance cache.
3. Enumerate legal access options for the chosen mode.
   - For `MODE_CAR`, origin attach candidates and destination detach candidates must both be generated under the same `vehicle_frontage_access` rule on their respective parent edges.
4. Evaluate the cheapest total trip using:
   - short egress cost from `door_pos` to `local_access_point(mode, planned_attach_lane_id, planned_attach_lane_d, curb_pos)`
   - origin frontage-lane travel cost from the exact attach point to `planned_attach_node`
   - network path cost between `planned_attach_node` and `planned_detach_node`
   - destination frontage-lane travel cost from `planned_detach_node` to the exact detach point
   - short ingress cost from `local_access_point(mode, planned_detach_lane_id, planned_detach_lane_d, curb_pos)` to `door_pos`
5. Store the selected access legs and network path in the trip plan.

A resident inside a building that is neither its home nor its workplace first gets an ordinary trip
home from the schedule: its job ended or changed there, or its household moved while it was on its
way (`PARK-54`). Shopping activities are not overridden. Demand-owned demolition evacuates
physical occupants with the existing street-handoff routine before deleting the origin entrance;
zero employment slots do not prove physical vacancy. Route targets and building-index remaps must
remain valid together, so a displaced worker can return home and become a household shopper.

This keeps the road graph unchanged while still planning with exact building access costs. Full node-path pricing stays free-flow (car routes read the `TRAFFIC-17` congestion metric only when materialized), while only car frontage segments receive the low-frequency cached congestion penalty defined above.

The exact total-cost formula for one legal candidate is:

- `total_cost_s = egress_local_time_s + origin_frontage_time_s + network_path_time_s + destination_frontage_time_s + ingress_local_time_s`

Where:

- `egress_local_time_s = local_access_time_s(local_access_distance(door_pos, local_access_point(mode, planned_attach_lane_id, planned_attach_lane_d, curb_pos)), mode)`
- `origin_frontage_time_s` follows the frontage rule above
- `network_path_time_s` is the exact CCH or accepted flow-field node-path cost in seconds
- `destination_frontage_time_s` follows the frontage rule above
- `ingress_local_time_s = local_access_time_s(local_access_distance(local_access_point(mode, planned_detach_lane_id, planned_detach_lane_d, curb_pos), door_pos), mode)`

For the origin side, the chosen endpoint is `planned_attach_node`. The agent performs short egress to `planned_attach_lane_id` at `planned_attach_lane_d`, then `NETWORK` continues along that frontage lane until `planned_attach_node`.

For the destination side, the chosen endpoint is `planned_detach_node`. `NETWORK` reaches that endpoint and then continues along `planned_detach_lane_id` until `planned_detach_lane_d`. Only the short local access segment from the exact mode-specific handoff point to `door_pos` is executed by `ACCESS_INGRESS`.

##### External-origin immigration rule

Immigration is the one supported case where a trip has no origin `BuildingEntrance`.

Use this exact rule:

1. The origin anchor is the chosen border node.
2. Origin endpoint enumeration is skipped entirely.
3. `planned_attach_node = border_node`.
4. `planned_attach_lane_id = u32::MAX`.
5. `planned_attach_lane_d = 0.0`.
6. `origin_local_access_cost = 0.0`.
7. Destination-side candidate selection is still performed normally from the claimed home building's entrance cache.
8. The initial immigration network path is built with CCH only, from `border_node` to `planned_detach_node`.
9. Flow fields are not consulted for immigration.
10. If the claimed home sits mid-edge, the final frontage-lane approach from `planned_detach_node` to `planned_detach_lane_d` is still executed inside `NETWORK`; immigration does not skip directly from the node to `ACCESS_INGRESS`.

This keeps immigration compatible with the entrance model without inventing a fake origin building or a fake origin entrance cache.

##### Future outside-gateway household arrival and departure model

This is a later explicit extension, not the baseline `v0.1` transport contract.

When the city later supports multiple outside-connection types for people as well as freight, the
transport layer should generalize narrow `TRANSIT_IMMIGRATING` into a shared outside-gateway model.

Recommended future model:

- compile every connected external people/freight connection into one `OutsideGateway` runtime
  record
- an `OutsideGateway` may be `road`, `rail`, `ship`, `air`, or a later authored external mode
- each gateway should declare which external flows it supports:
  - household arrival
  - household departure
  - freight import
  - freight export
- the same physical outside connection may serve both household movement and `OWA` freight, but
  those remain different consumers of the same gateway rather than one merged subsystem

Recommended future transport states:

- `TRANSIT_EXTERNAL_ARRIVAL`
  - generalized replacement for narrow border-road `TRANSIT_IMMIGRATING`
  - used when an admitted household is visualized as entering the map through a chosen
    `OutsideGateway`
  - starts from the chosen gateway rather than from a building door
  - keeps the current rule that demand already decided admission and economy already created the
    household record and claimed its destination home before transport visualization begins
- `TRANSIT_EXTERNAL_DEPARTURE`
  - used when a household already selected for whole-city removal is visualized as leaving through
    a chosen `OutsideGateway`
  - transport does not decide whether departure happens; it only executes the already-decided trip
  - once the departure handoff at the chosen gateway is complete, the household members are removed
    from live simulation

Ownership boundary for this future model:

- [`docs/demand.md`](demand.md) decides whether households are admitted or removed and how many
- [`docs/economy.md`](economy.md) owns the admitted household record, claimed home, and the
  underlying bad-state reasons that may lead to later removal
- this document owns only the physical outside-gateway arrival/departure trip semantics, gateway
  choice, and visible transport behavior

Shared-gateway rule:

- if the same outside connection also serves the `OWA`, it should do so through the same
  `OutsideGateway` abstraction
- freight import/export remains economy-owned `OWA` behavior
- household arrival/departure remains transport-owned movement behavior
- the shared abstraction is the gateway, not the business logic

##### Exact same-endpoint rule

If the selected candidate has `planned_attach_node == planned_detach_node`, the trip has a zero-hop network leg.

Use this exact rule:

1. The node-path portion of `network_path_cost = 0.0`.
2. `current_path` is stored empty by design for the node-path portion.
3. This does not skip `NETWORK` automatically.
4. After `ACCESS_EGRESS` reaches the exact planned attach point, the agent enters `NETWORK` normally.
5. In `NETWORK`, the agent still consumes any required origin-side and destination-side frontage-lane segments.
6. `ACCESS_INGRESS` still begins only when the exact detach target on `planned_detach_lane_id` at `planned_detach_lane_d` is reached.

The old system's "same node means skip the road phase entirely" shortcut should not be copied forward blindly. In the new model, the agent may still need to consume origin-side and destination-side frontage-lane segments even when the node-path portion is zero, so the correct abstraction is a zero-hop node path inside a still-real `NETWORK` phase, not a teleport from departure to arrival.

##### Stable candidate ordering and tie-breaks

For one chosen mode, each legal trip candidate is defined by:

- one origin endpoint choice: `start_node` or `end_node`
- one destination endpoint choice: `start_node` or `end_node`
- one exact attach lane id and attach lane distance
- one exact detach lane id and detach lane distance

Candidate enumeration must use this exact nested order:

1. origin toward `start_node`, destination toward `start_node`
2. origin toward `start_node`, destination toward `end_node`
3. origin toward `end_node`, destination toward `start_node`
4. origin toward `end_node`, destination toward `end_node`

Illegal candidates are skipped, but the surviving candidates keep that same relative order.

The planner must compare candidates by this exact lexicographic key:

1. lower `total_cost`
2. lower `origin endpoint rank`
   - `start_node = 0`
   - `end_node = 1`
3. lower `destination endpoint rank`
   - `start_node = 0`
   - `end_node = 1`
4. lower `planned_attach_lane_id`
5. lower `planned_detach_lane_id`
6. lower `planned_attach_lane_d`
7. lower `planned_detach_lane_d`

If two legal candidates have equal `total_cost`, the earlier value in this ordering wins.

This gives the planner one stable answer even when:

- both sidewalk directions are equally cheap
- the same edge can be reached from either endpoint with identical network cost
- future asset types introduce more than one legal lane-level access candidate on the same frontage

##### Flow-field nearest-building tie-break

If a flow field stores `nearest_building`, equal-cost source competition must use this exact lexicographic key:

1. lower total reverse-Dijkstra cost
2. lower source building id
3. lower source endpoint node id

`nearest_building[node]` must always be the building id from the winning tuple above. No hash-map iteration order, insertion order, or floating-point epsilon comparison may affect this result.

##### CCH routing performance track (`NET-02`–`NET-05`)

The routing follow-up to `ECON-13-B` proceeds in order: exact hot-path layout and turn-cache
improvements (`NET-02`), nested dissection and a turn-aware elimination-tree query (`NET-03`),
bucket many-to-many commute queries (`NET-04`), then restricted CPU sweeps (`NET-05`).
`NET-02` must preserve cost bits, distance bits, paths, economic records and growth reports.
Its baseline is `03c1cf45`, which contains the earlier hourly frontage-price/profit-proof work.
The hierarchy change can alter f32 summation and equal-cost path choices. The user approved
`NET-03` and the confirmed `NET-06` fix after the `NET-02` measurements, then deferred 1M runs
for this pass. Bucket joins must use compatible turn states and preserve the complete
frontage/entrance and 24-option ranking contracts.
The existing one-to-all sweep is the base for RPHAST; its float summation difference from point
queries must remain explicit. GPU work, funding-census changes and job-lock scheduling are
outside this routing implementation. The [roadmap](roadmap.md) owns each stage's exit criteria.

`NET-02` compiles the exact vehicle whitelist into sorted unique `(incoming edge, outgoing edge)`
pairs at hierarchy construction. An empty vehicle entry still activates whitelist mode; only
source lane IDs ±100 are ignored, preserving the existing target-lane semantics. Sentinel query
edges and FOOT-only queries retain their bypass. Open-node checks are O(1), restricted checks
O(log T) for T permitted edge pairs, and both allocate nothing. Turn tables retain O(nodes + T)
storage; independent node compilation uses Rayon. Live lane edits already rebuild the hierarchy,
so the table and shortcuts share the same topology revision. Metric customization leaves both
unchanged; the standalone path validator continues checking the authoritative graph.

Upward adjacency uses node offsets into flat shortcut-ID arrays. Construction scatters in the
former insertion order, in O(nodes + shortcuts); queries borrow a node's slice in O(1). Costs
occupy a separate f32 array indexed by the same shortcut IDs. Customization order, addition
order, selected boundaries, heap ordering, meeting ties and predecessor updates are unchanged.
The ordinary prepared-query storage bound still applies; no query allocation is introduced.

The ignored `benchmark_populated_cch_queries` builds the existing economy fixture outside query
timing, then measures 4,096 seeded CAR/FOOT queries with and without path materialization. Set
`METRUM_CCH_BENCH_RESIDENTS=10000|100000` and `METRUM_CCH_QUERY_REPORT` for exact cost/distance-bit,
node-path and initial city-record comparisons. The existing build/storage benchmark preserves
its topology/metric fingerprint across the layout change.

Fresh matched query measurements (2026-10-11), `03c1cf45` versus the `NET-02` working tree
(source fingerprint `0f14270494525f3dc6117e266d451ab7ea103d9c50ed7b33a667f68ad5c4dfdb`):
release, i9-12900K, `RAYON_NUM_THREADS=8`, `taskset -c 0,2,4,6,8,10,12,14`, no concurrent
builds/tests/benchmarks. The baseline adds only the identical populated-query measurement harness.
Both builds use Rust 1.98.1 and Cargo from the repository root with
`--manifest-path rust/Cargo.toml`: `cargo test --release --lib --test growth_scenario --no-run`,
`cargo bench -p metrum_rise_checks --bench economy_tick_benchmark --no-run` and `cargo build --release`, with that
manifest option on each command. `CARGO_TARGET_DIR` and `TMPDIR` point to local build storage.
This root invocation uses the default target CPU, not the nested Cargo configuration's
`x86-64-v2` override; the two measured builds have identical compiler settings.
Two pairs per tier run baseline/candidate then candidate/baseline. Each run averages eleven
passes over the same 4,096 queries; the table averages those two run means. City setup and report
generation are outside query timing. Run command:

```bash
METRUM_CCH_BENCH_RESIDENTS=10000 METRUM_CCH_QUERY_REPORT="$ARTIFACTS/net02/queries.txt" \
  RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 \
  "$TEST_BINARY" --ignored --nocapture benchmark_populated_cch_queries
```

Repeat with `100000` and separate outputs for each build/run. Logs, exact reports and raw samples
are retained under `$ARTIFACTS/net02`.

| Fixture | Query | Baseline µs | NET-02 µs | Time reduction |
|---|---|---:|---:|---:|
| 10k: 247 nodes, 446 edges | Cost only | 31.29 | 19.49 | 37.7% |
| 10k | Reconstructed path | 31.40 | 19.72 | 37.2% |
| 100k: 2,220 nodes, 4,283 edges | Cost only | 192.24 | 124.29 | 35.3% |
| 100k | Reconstructed path | 191.01 | 124.80 | 34.7% |

All four reports within each tier are byte-identical, including every cost/distance bit, node
path and initial city record. The existing `benchmark_cch_build_storage`, run with
`METRUM_CCH_BENCH_GRAPH=car|mixed|restricted|one_way`, also preserves every topology/metric
fingerprint at sides 8/16/32. At side 32 its retained-storage accounting changes from
5,076,752 → 4,969,936 bytes (car/mixed), 6,810,816 → 6,694,952 (restricted) and
9,036,144 → 8,868,832 (one-way). This accounting excludes allocator metadata and the pre-existing
node-order buffer on both builds. These isolated query gains do not establish `ECON-13-B`;
the full 100k economy hour/day benchmark has not been rerun for this stage.

The same builds also complete four alternating 10k economy pairs with the standard recipe:
`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$BENCH_BINARY" --bench --noplot /10k`.
Mean operational hour: **35.50 → 25.13 ms (29.2% lower)**; mean daily settlement:
**9.22 → 9.01 ms (2.2% lower)**. The two-sided exact permutation test over the four run means
per build gives **p = 0.0286** for each phase (70 assignments). Hourly run means are
35.547/35.251/35.409/35.795 ms versus 25.164/25.114/24.946/25.288 ms; daily run means are
9.289/9.137/9.151/9.304 ms versus 8.958/9.049/9.029/9.019 ms. Every run ends with the same
day-15 record: 5,341 households, 10,668 residents, 7,134 employed, 13,777 jobs and 7,395 buildings.
`NET-02` meets its exact-result and measured-performance exit criteria; `ECON-13-A` passes on
this build. `ECON-13-B` remains open, and the earlier C/D measurements remain historical evidence
for their own build rather than freshly rerun acceptance here.

Fresh correctness validation (2026-10-11): `cargo test --release --lib`'s executable passes
2,298 tests (112 ignored); all four `growth_scenario` tests pass. The ordinary routing filter
passes 27 tests. Against a freshly compiled `03c1cf45` baseline, all five growth reports
(`METRUM_GROWTH_REPORT`, `METRUM_GROWTH_LONG_REPORT`, `METRUM_PRODUCER_TOWN_REPORT`,
`METRUM_GROWTH_RECOVERY_REPORT`, `METRUM_GROWTH_EXPANSION_REPORT`) compare byte-identically.
`cargo build --release` and the economy benchmark build produce no warnings. `cargo doc --no-deps`
reports zero missing-doc warnings and the existing unresolved `VegetationGenerator` link.
`./run.sh --test` was not run: the handover reports existing terrain-fixture and unrelated
benchmark-compilation blockers, which were not revalidated here. No real Godot profile was used.

**`NET-06`: confirmed pre-existing positive-cost self-loop bug.** An independent isolated probe
uses three nodes and three bidirectional CAR edges: `e0: 0→2` costs 1 s, `e1: 2→2` costs 5 s,
and `e2: 2→1` costs 1 s. Node 2 whitelists only `e0→e1` and `e1→e2`. The only legal route from
0 to 1 is `[0, 2, 2, 1]`, costing **7 s**. Both an extracted `03c1cf45` CCH and the frozen
`NET-02` library return that path but report **2 s**. The probe's independent expected-cost assertion
fails on both; its source/output are under `$ARTIFACTS/net02/loop_probe.rs` and
`$ARTIFACTS/net02/loop-probe.log`. This is correctness evidence, not a timing measurement.
Contraction excludes equal-rank endpoints from `customization_order`, so direct self-loops
retain their initial zero cost, while backward queries can still traverse them. The existing
loop test compares point queries with the sweep, which shares the same wrong metric.
Fixing this changes route costs and belongs with the explicitly approved semantic work after
`NET-02`; it must gain an independent regression before the fix. The ordinary suite's passing
status does not establish correctness for this newly exposed case.

Historical `NET-03` design checkpoint (approved 2026-10-11; implemented below): the
[turn-aware CCH paper, sections 3–4](https://drops.dagstuhl.de/entities/document/10.4230/OASIcs.ATMOS.2020.9)
distinguishes expanded edge-state graphs, on which standard CCH applies, from compact turn-table
graphs, for which its elimination-tree query is not applicable. The current node hierarchy with
boundary-edge labels must therefore not be treated as textbook node-only CCH. The proposed next
stage is deterministic nested dissection, followed by a proved turn-state query model (explicit
directed-edge states if the compact representation cannot support that proof), then allocation-free
elimination-tree queries. Preserve source-edge context, directed FOOT traversal, mode filtering,
unpacking and all derived quote invalidations. Keep f32 seconds; any changed addition order and
equal-cost paths require explainable growth-report differences. Validate against independent
edge-state Dijkstra, resolve `NET-06`, cover restricted detours and loops, and measure preprocessing memory as
well as queries at 10k/100k before acceptance. The user approved this stage and `NET-06` on
2026-10-11, then deferred all 1M runs for this pass; 1M acceptance remains unverified.

`NET-03` implementation and correctness argument (validated 2026-10-11):

- The road-node order is deterministic nested dissection. For each median x/z partition,
  collect the endpoints covering every crossing edge and choose the smaller separator;
  coordinate/ID ties and the x-before-z comparison are stable. Recurse into the disconnected
  halves before the separator, lifting each node to its arrival states. Each surviving half
  contains at most half the vertices rounded up. Coordinates select only an ordering; they
  never approximate route costs or discard roads. Independent large halves use Rayon.
- Restricted junctions have one state per incident incoming edge. Unrestricted junctions
  have one state: all incoming edges permit exactly the same exits there. Thus merging those
  arrivals is an exact quotient of the edge-state automaton. A transition traverses one
  directed road and pays its base cost. A required self-loop changes arrival state and pays
  its full cost; a nonnegative same-state loop cannot improve any route. A restricted query
  origin seeds only departures permitted by its supplied incoming edge. Targets accept every
  arrival state; a zero-hop query remains zero.
- Fill every higher-neighbor clique in this graph and customize both directed costs using
  every lower triangle. Parent is the lowest higher neighbor, computed before metric filtering.
  Higher-neighbor clique induction puts every higher neighbor on the ancestor chain. Therefore
  an ascending pass over the union of seed ancestor chains settles the complete upward DAG.
  Lower-triangle elimination converts a shortest route into an up/down route, so the minimum
  forward/backward meeting recovers the shortest cost in exact arithmetic. Concrete witnesses
  unpack to permitted original roads. No node-only elimination-tree assumption is applied to
  the old compact turn-table hierarchy.
- Metric profiles share storage only when every directed road-type decision and the turn
  bypass agree. FOOT-only queries bypass vehicle rules. Other masks require permitted turns;
  each traversed road must intersect the mask. Costs stay f32. Strict improvement, ascending
  state/arc order and lowest-state meeting ties are deterministic. Independent f64 Dijkstra
  tests use relative tolerance `2e-5` (absolute `2e-5` below one second); integer fixtures match
  exactly. This is a tested numeric contract, not a claim that floating-point sums are associative.
- With N road nodes, E roads, S arrival states, A filled edges, T lower triangles and P distinct
  profiles, ordering costs O((N log N + E) log N), fill visits O(T) higher-neighbor pairs plus
  ordered-set maintenance, and customization costs O(E + P(A + T + base transitions)).
  For H visited ancestors and A_H outgoing arcs, a prepared point query costs
  O(source degree + target states + H log H + A_H), with no heap or query allocation.
  Worker labels occupy O(S). The one-to-all sweep costs O(S + A) after its upward phase;
  its outward f32 summation may differ from a point query. Source/target parallel work uses Rayon.
- A worker's scratch keeps its last four forward and two backward sweeps (`ECON-22` round E22-C3),
  least recently used replaced first, each under its exact key: metric and revision, mode,
  endpoint and turn context. One sweep a side lies in the dense labels; every kept one also has a
  compact copy of its ancestor list and labels, and a hit writes that copy back under a new epoch
  in O(H), relaxing no arc, so costs, ties and witnesses keep their bits. A lookup compares at
  most four keys. A forward sweep with a first-hop restriction is never kept, and a new hierarchy
  drops all six. The hierarchy's build finds the longest union of ancestor chains one node's
  arrival states or departure targets give (`retained_chain_bound`, once per build); `prepare`
  reserves each copy for it, so a prepared query still allocates nothing. On the 30k parcels city (3,018 states) that is 168 states, 44 KB a scratch
  beside 266 KB of dense labels; the bound takes about 0.3 ms of the hierarchy's build. One
  baseline day's store scans run 105,579 sweeps for 145,205 searches, 221,898 with one kept sweep
  a side (counted in the same run).

Fresh release validation on the frozen `NET-03` build: 32 active routing tests and all 2,303
library tests pass (112 library tests ignored); all four growth integration tests pass. All five
growth/recovery/expansion reports are byte-identical to `NET-02`. Release and benchmark builds
produce no warnings; rustdoc has zero missing-doc warnings and only the existing unresolved
`VegetationGenerator` link. The independent positive-loop regression fails with 2 s before the
change and passes at 7 s after it, including recustomization to other positive loop costs.
The required return-detour regression also agrees with independent Dijkstra.

Matched, unprofiled `NET-02` → `NET-03` results (same compiler/worker/affinity settings and commands
as above; no concurrent compilation/tests). Baseline source fingerprint is the `NET-02` identity
above; `NET-03` is `a74f85b09b46370bcb8a29bb9e66a964bafed6320717f027d0ffa5eb4124c7e7`.
Source diff/new files, binaries, raw logs, query reports and analysis are under
`$ARTIFACTS/net03/{baseline,candidate}` and `$ARTIFACTS/net03/summary.json`.

| Workload | NET-02 | NET-03 | Comparison |
| --- | ---: | ---: | --- |
| 10k cost query, µs | 19.40 | 0.677 | 28.6× faster |
| 10k path query, µs | 19.62 | 0.871 | 22.5× faster |
| 100k cost query, µs | 127.09 | 5.368 | 23.7× faster |
| 100k path query, µs | 126.64 | 6.158 | 20.6× faster |
| 10k operational hour, ms | 24.99 | 11.14 | 55.4% lower |
| 10k daily settlement, ms | 9.09 | 14.15 | **55.6% higher; fails ECON-13-A's 10 ms daily bound** |

Queries use two matched pairs per tier, with reversed build order for the second pair and
11 samples of 4,096 queries per process. Both repeat reports are identical within each build.
Economy uses four alternating pairs and the ordinary 23-hour/10-day Criterion recipe;
exact two-sided permutation p = 0.0286 for both hour and day run means. These economy timings
compare the same configured fixture, **not identical evolved simulation states**. The daily
regression is retained as an open performance finding; faster routing alone does not accept
ECON-13. In the first candidate run its last sampled settlement costs 66.76 ms; the other nine
range from 5.89 to 14.82 ms. Phase diagnostics and the subsequent bucket stage must resolve this.

Query changes are limited to route choices and f32 sums on the sampled populated graphs:
all 4,096 queries at each tier preserve reachability and physical distance. At 10k, 2,018 cost
bit patterns and 3,081 node paths differ; at 100k, 1,952 costs and 3,776 paths differ. Maximum
cost deltas are 5 ULP / 0.00003815 s and 4 ULP / 0.00024414 s, respectively. The largest relative
delta is 3.42e-7, below the independent-oracle tolerance. A concrete rounding boundary is the
FOOT query 35→5 with incoming edge 416: 108.00000762939453 s becomes 108 s, changing the integer
ceiling. Changed path ties also distribute physical traffic differently. These are the approved
mechanisms by which the populated city can evolve differently; economic logic and balancing
parameters were not changed. The separate five growth reports do not differ.

The 10k populated day-3 record changes from 10,612 residents / 7,225 employed to 10,594 / 7,224.
At day 15 it changes from 5,341 households, 10,668 residents, 7,134 employed and 13,777 jobs to
5,330 households, 10,647 residents, 7,134 employed and 13,803 jobs. Buildings remain 7,395;
both have zero open jobs, unhoused households and departures. The 100k day-3 record changes
from 104,716 residents / 71,644 employed to 104,563 / 71,484, with identical road/building counts.
All records repeat exactly within their build. `NET-04` must preserve the new hierarchy's records.

Preprocessing/storage tradeoff, side-32 synthetic fixtures (1,024 nodes; 21 builds per process):

| Graph | Retained bytes NET-02 / NET-03 | Build median ms NET-02 / NET-03 |
| --- | ---: | ---: |
| CAR | 4,969,936 / 6,610,304 | 13.72 / 8.04 |
| Mixed modes | 4,969,936 / 6,610,304 | 13.73 / 7.98 |
| Restricted | 6,694,952 / 7,585,608 | 17.02 / 7.98 |
| One-way | 8,868,832 / 7,574,208 | 24.14 / 8.20 |

Retained capacity rises 33% on open grids and 13% on the restricted grid, and falls 15% on the
one-way grid. The replacement retains a filled-edge topology, lower triangles and per-profile
witnesses. Counts exclude allocator metadata and are not peak RSS; the new count also includes
the small road-node order array omitted by the old benchmark. The table is one matched process
pair per case, not a significance claim about construction. The 1M tier remains unmeasured by
user instruction.

`NET-04` implementation (correctness and workload measurements complete):

- Each distinct open-workplace attachment node runs the same backward ancestor search as a
  point query. Per-state buckets retain its finite cost and a backward path witness. A source
  runs one forward ancestor search, then joins matching state buckets in ascending state order.
  Strict improvement preserves the point query's lowest-state meeting tie, exact f32 operands
  and reconstructed node path. Invalid and zero-hop cases keep their ordinary query semantics.
  Since `PERF-47` the labels are kept per target instead of per state and joined only for the
  targets asked for, in the same state order; a changed open-workplace set adds its new targets
  and rebuilds nothing ([job board](simulation.md#snapshots)).
- `SharedNetworkQuotes` owns target tables per walking/driving mode, alongside its existing
  exact leg cache. Topology, customized costs or lane rebuilds invalidate both; a changed
  open-workplace set rebuilds tables while retaining valid pair quotes. The shared leg cache
  now uses two exact entries per fixed bucket, bounded by O(lanes), with O(1) lookup/replacement
  and no query allocation. It survives midnight; complete door-to-door quotes still expire daily
  to preserve their original frontage-pricing cadence. Save format 86 retains complete quotes
  with valid topology stamps: these contain historical frontage prices, so recomputing them
  after loading would change workplace choices. Rebuilt network-leg caches remain transient.
  Lane epochs cover terrain-driven rebuilds
  even when lane count and CCH generation are unchanged. Worker scratch caches
  the two source attachment ranks per mode. A prepared source query allocates nothing and costs
  O(H log H + A_H + visited bucket entries + targets); retained tables cost O(sum of target
  ancestor labels), and each worker costs O(states + targets) per source slot.
- `PERF-01` now gives sorted workplace-query slices stable ownership of this scratch.
  Shared network quotes remain read-only during each parallel phase; shards publish the last
  retained value in each changed local slot in fixed shard order between phases. Quote values
  and complete frontage-sensitive cache insertion order stay unchanged. Movement likewise
  owns route scratch by fixed agent ranges, with a separate serial scratch. This removes
  scheduling-dependent memoization work without making route selection approximate or adding
  an unbounded pair cache; fresh work-count and memory evidence lives in `economy.md`.
- Full frontage arithmetic, entrance combinations, the exact 24-option ranking, current-job
  fallback and rounded commute seconds remain unchanged. Pedestrian forecasts use the exhaustive
  turn-completeness proof above when available; otherwise they materialize the identical witness
  and retain the existing directed lane-connector check/fallback. The
  optimization replaces network searches; it does not relax pedestrian feasibility.
- Fresh frozen-build validation: all 2,304 library tests and four growth integration tests pass.
  All five growth reports are byte-identical to `NET-03`. Seeded mixed-mode/whitelist tests
  compare bucket costs and paths exactly with point queries; the targeted 43-workplace test
  compares every estimate and all 24 ranked options for walking/car-owning homes. It includes
  rounded costs, capped commute penalties and wage/capacity/ID ties. Prepared scratch capacities
  do not grow. Targeted entrance tests cover connector fallback and metric/lane invalidation.

The frozen measurement build has source fingerprint
`7a2098c94cc69dc99bc5593582c40fdeeb1efc85ff3486d333c756df24caf9f5`;
its source, binaries, raw logs and reports are retained under `$ARTIFACTS/net04/candidate`.
Matched timings compare it with the frozen `NET-03` build, using the compiler/worker/affinity
settings above. Four alternating 10k pairs and one complete 100k pair run the ordinary
`"$BENCH_BINARY" --bench --noplot /10k` or `/100k` recipe; setup is excluded from tick timings.
Raw Criterion samples, logs and analysis are under `$ARTIFACTS/net04`.

| Tick | NET-03 mean ms | NET-04 mean ms | Evidence |
| --- | ---: | ---: | --- |
| 10k hour | 10.858 | 10.789 | Four run means per build; p = 0.429 |
| 10k day | 14.368 | 14.333 | Four run means per build; p = 0.914 |
| 100k hour | 214.444 | 219.810 | One pair; descriptive, no significance claim |
| 100k day | 1,286.162 | 1,206.616 | One pair; 6.2% lower, all ten days lower |

The 100k daily samples cover days 6–15, including initial job-lock expiry. NET-03 / NET-04
milliseconds by day are 355/276, 186/168, 230/210, 445/319, 528/439, 728/647, 480/475,
2,494/2,441, 3,869/3,728 and 3,545/3,365. The large days 13–15 remain expensive.
Both builds finish with exactly the same 100k record: 54,388 households, 108,669 residents,
69,963 employed, 138,091 jobs, 76,039 buildings, treasury 1,000,000,017,473,930.5,
3,239 vacant homes, reserve 5,439, two unhoused households, zero open jobs and zero departures.
All eight 10k final records also match exactly. These comparisons establish no 10k timing
change and a descriptive late-day improvement, not an overall hourly speedup from batching.

`ECON-13` remains unaccepted: A's daily mean exceeds 10 ms, and B's same-build ratios are
20.37× for hours and 84.18× for days. B has one current pair, not the two repeated accepted
runs required to close it. C/D were rerun on this same frozen production revision:
`benchmark_combined_financing_cascades` retains two censuses at lengths 4/16/64, cold and warm;
`benchmark_queued_project_validation` measures 0.946 / 1.012 ms for 1,024 warm checks at
16,384 / 131,072 background buildings (1.07×). Cold first checks are 1.425 / 14.202 ms;
checks after publication are 1.505 / 14.272 ms. Logs are under `$ARTIFACTS/net05/econ13-c.log`
and `$ARTIFACTS/net05/econ13-d.log`; those two tests use the frozen `NET-04` test executable.

Diagnostic logging uses `economy_phase` and `economy_workplace` separately
from unprofiled acceptance runs. The 10k day-15 spike is in midnight demand work
(62.03 ms): dirty cell-lot regeneration takes 55.97 ms, planning 5.97 ms and execution
0.05 ms; household settlement takes 5.33 ms. Temporary phase timers were removed after
measurement; their patch and logs are retained under `$ARTIFACTS/net05-block`.

`NET-05` prototype (test-only; measured production no-go): collect every target arrival
state's elimination-tree ancestors, then run the ordinary upward source search followed by a
descending pass restricted to that closure. Every higher filled neighbor is an ancestor, so
every dependency of a retained descending label is also retained. Descending rank order and
the existing higher-neighbor order therefore reproduce the full PHAST arithmetic at requested
targets; omitted labels cannot feed a retained label. The independent Dijkstra regression also
checks restricted source-edge contexts, while the full-sweep comparison requires identical bits.
The closure is topology-dependent, so customization does not require rebuilding it.

Prepared restricted queries cost O(H log H + A_H + closure arcs + target arrival states), with
O(states + targets) reusable worker scratch and O(closure + targets) retained target storage.
Closure construction additionally uses O(states) temporary marks. The ignored
`benchmark_populated_cch_batches` compares buckets, restricted sweeps and the existing full
PHAST API using actual populated-city borders, open-workplace nodes and dense funded-workplace
nodes. It samples at most 512 distinct home attachment/context pairs across the whole city.
Preparation, worker reservation and repeated queries are reported separately; source batches
use Rayon. Cost-bit and rounded-second differences against bucket queries are explicit outputs.
Freight already caches full border sweeps per routing revision: repeated O(buildings × borders)
frontage quotations are outside these network-query measurements and cannot be credited as
RPHAST savings. Proposed building doors also consume the full cached tables.

The prototype also processes eight sources per block, storing eight contiguous f32 labels per
state. Each arc broadcasts its cost across those lanes; Rayon distributes independent blocks.
It preserves scalar restricted-sweep bits, including incoming-edge contexts, without unsafe
code or explicit SIMD dependencies. Both variants match full PHAST bits and the independent
turn-aware Dijkstra tolerance; prepared scratch capacities remain fixed.

Fresh measurements use the same release/worker/affinity settings as above, two independent
processes per tier, eleven samples of eight repetitions per process. The table reports the
mean of the two process means in microseconds for each complete source/target batch; setup
is excluded and measured separately. Source fingerprint:
`162f1096bd39043f293c5e672fed9788ebcae6cdc5621337ffea7fabd20d8ff1`.
Source snapshots, binaries, logs and analysis are under `$ARTIFACTS/net05-block`.
Command: `METRUM_CCH_BENCH_RESIDENTS=100000 RAYON_NUM_THREADS=8 taskset -c
0,2,4,6,8,10,12,14 "$TEST_BINARY" --ignored --nocapture benchmark_populated_cch_batches`
(use `10000` for 10k). Optional post-measurement diagnostic hours are excluded from timings.

| Tier / workload | Sources / targets | Buckets µs | Scalar RPHAST µs | Eight-source RPHAST µs | Existing point/full µs |
| --- | ---: | ---: | ---: | ---: | ---: |
| 10k freight | 1 / 246 | 0.69 | 4.31 | 5.08 | Full: 4.54 |
| 10k open jobs | 271 / 4 | 25.30 | 38.02 | 23.62 | Point: 105.28 |
| 10k dense jobs | 271 / 63 | 67.04 | 153.45 | 45.03 | — |
| 100k freight | 10 / 2,210 | 125.32 | 195.26 | 130.64 | Full: 220.26 |
| 100k open jobs | 480 / 77 | 345.94 | 1,141.07 | 356.41 | Point: 21,097.08 |
| 100k dense jobs | 480 / 407 | 1,072.95 | 4,761.84 | 918.67 | — |

NET-04's open-job matrix reduces 36,960 point searches to 480 forward plus 77 target
searches (66× fewer), taking 61× less query time at 100k. Runtime pair-cache hits reduce
how often that full saving applies; the full economy measurements above remain decisive.

RPHAST is not adopted in production. Although blocking improves dense throughput, PHAST's
f32 grouping differs from the point/bucket contract: at 100k, 88 open-job and 286 dense-job
pairs change rounded seconds (maximum cost delta 0.0003052 s). This violates exact commute
ranking. Freight's closure contains 2,210 of 2,220 states, and target discovery plus closure
construction costs 12.30 + 0.99 ms, compared with 0.220 ms for the existing cached full sweep.
Its warm query saving does not repay preparation or preserve proposed-door coverage. Keep
the scalar/block implementations and comparison harness test-only; GPU and 1M remain deferred.

After removing the temporary phase timers, the routing build freshly passes all 2,304 library
and four growth integration tests (113 library diagnostics ignored). Its source fingerprint is
`92c59a1562167df4069c3e94d51e7cb456e23e53f273c0634a5421033d3c0c95`;
source snapshots, executables and the test log are under `$ARTIFACTS/routing-final`.
This validates the routing cleanup; subsequent ECON-13 fixes require their own checks.

##### Vehicle U-turn routing contract (`NET-07`, `NET-08`)

**Rule.** A car may reverse onto the road it arrived on only at a dead end (one arm). Bends,
pass-throughs and junctions of any size have no U-turn. Roundabouts are ordinary junctions,
so driving around one is the legal way to turn back. Junctions with explicit vehicle turn
connections keep following their whitelist. The lane builder already implements this rule
(`vehicle_junctions.rs` creates a same-edge connector only when the node has one arm).

**Mismatch (`NET-07`).** The router does not follow it. NET-03 keeps one CCH state per
unrestricted node because "unrestricted arrivals are equivalent". That holds only if every
turn, including the U-turn, is legal there. As a result, routes U-turn for free at every open
node, while movement finds no connector. Car routes also never check the final turn into the
detach lane: `network_path` skips connector validation for cars, and
`path_has_valid_vehicle_turns` checks only interior nodes. Cars whose attach and detach nodes
match are priced as a free zero hop without any connector check, and outbound border trips
quote without their origin edge. Each failed car drops its route and replans from the same
position, receiving the same route again.

Evidence: debug dump `dump-2026-10-14_20-28-16` (road generation 13) logs repeated
`trip failed ... no turn` events at 15 nodes over about 240 s, many repeating for the same
agents. At node 2 (three arms: edges 1, 2, 9), vehicle lanes 60/61 of edge 9 connect only to
lanes 8, 14 and 15. Routes ask for lane 61 → 63 (edge 9's opposite direction) and edge 9 →
edge 9. Nodes 16 and 26 are two-arm bends with the same pattern. The dumped graph has 125
nodes: 36 dead ends, 25 bends, 52 three-arm and 12 four-arm junctions.

**Why endpoint checks alone are insufficient.** Banning the U-turn only at the first or last
node moves it: the cheapest route then turns into a neighbouring open node, U-turns there for
free, and comes back. An exact route must forbid U-turns wherever the lanes do. In the CCH
that means every non-dead-end node needs one arrival state per incoming edge, the existing
restricted-node model with an "every turn except the U-turn" rule.

**Cost with the current ordering (2026-10-14).** Matched unprofiled release runs of
`benchmark_populated_cch_queries` at 10k residents with temporary hierarchy-size/build timers
(not retained), two alternating pairs, `RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14`,
working tree based on `abb37aa5` with the pending `TRAFFIC-02` changes:

| Variant | States | Filled arcs | Build ms | Cost query µs | Path query µs |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline (one state per open node) | 247 | 1,770 | ~0.8 | 0.68 | 0.85 |
| Split every non-dead-end node (this rule) | 892 | 23,564 | 16–18 | 6.5 | 6.8 |
| Split two-arm bends only | 251 | 1,778 | ~0.8 | 0.68 | 0.86 |

On the dump's road graph (temporary ignored test; 4,096 random car queries), splitting bends
only changes 125 → 150 states, 344 → 473 arcs, 0.17 → 0.22 µs per query and 0.21 → 0.24 ms
per build. The dead-end-only rule is therefore unaffordable with the current ordering.

**Ordering (`NET-08`).** `order.rs` runs nested dissection on road nodes, using median
coordinate cuts with junction separators. `topology.rs` then places each restricted node's
arrival states consecutively at that node's rank. That is appropriate for one state per
node. When junctions split, every separator junction contributes three or four states and
filled arcs grow roughly quadratically. A turn-aware ordering must order the expanded state
graph, so that separators cut roads (one or two states) rather than junctions. Turn-expanded
CCH in the literature typically costs about 2–3× the node-based query. That figure is
unverified here and is what `NET-08` must measure.

**`NET-08` first pass (2026-10-14, branch `u-turns`, uncommitted on `0ba23dc8`).** The router
splits every node with more than one arm, using `RegionGraph::open_node_allows_u_turn`. The
lane builder, trip ends and planner are unchanged (`NET-07`). Three ordering changes were
measured in sequence:

1. **State order.** `topology.rs` orders the arrival states themselves: nested dissection over
   the state transition graph, with each state placed 0.5 m inside its node along the arrival
   edge. Before, states inherited their node's rank.
2. **Minimum-cover separators.** The median cut's separator is the minimum vertex cover of the
   crossing links (maximum bipartite matching, König). Before, it was the smaller side's whole
   boundary. A cut across one road then costs that road's two arrival states.
3. **Flow cuts.** Four directions (x, z and both diagonals) per level. For each, the smallest
   vertex separator between the first and last quarter of the vertices, by unit-capacity max
   flow (inertial flow). It is kept when smaller than the median cover, or equally small and
   better balanced.

All are exact and deterministic: the ordering changes speed, never legality. The 35 pathing
tests pass at each step, including the randomized edge-state Dijkstra oracles, which now apply
the dead-end-only rule. The final state also passes 2,418 release library tests and the 4
growth integration tests.

Measurements:
- `benchmark_populated_cch_queries`: populated 10k/30k fixtures.
- `benchmark_saved_cch_queries`: a save's road graph, read-only via `METRUM_CCH_GRAPH_SAVE`,
  run on a copy.
- Both print `CCH_HIERARCHY`, `CCH_POPULATED_BENCH` and `CCH_BUCKET_BENCH`, each run as
  `RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" <test> --exact --ignored
  --nocapture --test-threads=1`.
- Medians of 11 passes: 4,096 mixed car/foot point queries; car buckets with 64 targets and
  256 sources (per-source µs).
- Baseline and the final variant ran twice in alternating order (shown: the second round,
  within about 5% of the first). The intermediate variants ran once.

| Variant | Graph | States | Arcs | Build ms | Cost µs | Path µs | Bucket µs |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Baseline (no split, node order) | 10k | 247 | 1,770 | 0.68 | 0.667 | 0.837 | 0.97 |
| | 30k | 642 | 6,321 | 2.66 | 1.632 | 1.961 | 1.88 |
| | dump | 125 | 344 | 0.19 | 0.176 | 0.289 | 0.23 |
| | 26-days | 161 | 396 | 0.24 | 0.174 | 0.296 | 0.25 |
| Split, node order | 10k | 892 | 23,564 | 16.0 | 6.546 | 6.797 | 5.10 |
| | 30k | 2,402 | 89,808 | 101.2 | 15.56 | 16.13 | 10.54 |
| | dump | 290 | 2,373 | 0.91 | 0.892 | 1.051 | 0.73 |
| | 26-days | 362 | 3,031 | 1.22 | 1.003 | 1.183 | 0.85 |
| Split, state order | 10k | 892 | 18,926 | 11.6 | 5.612 | 5.868 | 4.16 |
| | 30k | 2,402 | 62,626 | 50.6 | 12.15 | 12.60 | 8.34 |
| + minimum-cover separators | 10k | 892 | 15,517 | 10.0 | 3.761 | 4.026 | 2.83 |
| | 30k | 2,402 | 50,962 | 33.9 | 8.602 | 8.953 | 5.80 |
| + flow cuts (final) | 10k | 892 | 14,640 | 14.0 | 3.447 | 3.694 | 2.75 |
| | 30k | 2,402 | 48,435 | 51.7 | 7.864 | 8.341 | 5.58 |
| | dump | 290 | 1,766 | 2.35 | 0.637 | 0.775 | 0.44 |
| | 26-days | 362 | 2,165 | 2.86 | 0.623 | 0.786 | 0.48 |
| Final ordering, no split | 10k | 247 | 1,755 | 2.30 | 0.670 | 0.847 | 1.06 |
| | 30k | 642 | 6,163 | 5.68 | 1.751 | 2.022 | 2.05 |
| | dump | 125 | 264 | 0.78 | 0.133 | 0.240 | 0.18 |
| | 26-days | 161 | 313 | 1.08 | 0.133 | 0.249 | 0.18 |

The intermediate rows' saved-city values are in the same run logs and follow the same trend.
The final ordering cuts the split's cost from 9.5× to 4.8× the baseline at 30k (5.2× at 10k;
3.6× on the saved cities). Bucket sources cost 3.0× and builds about 20× (52 ms at 30k).
Without the split, the new ordering is neutral on the fixtures, 24% faster on the saved
cities, and builds 2–4× slower. This is still above the 2–3× literature range, and acceptance
is the user's decision. Further options:
- A stronger partitioner (repeated/multi-direction flow cuts, FlowCutter-style refinement).
- Contracting chains of two-arm bends before ordering.
- Running the `--perf-contract` runner to see what 5× routing cost means for whole-city
  hourly and daily time.

**Whole-city cost (`--perf-contract`, 2026-10-14).** Command:
`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 python3 tools/perf_contract.py --binary
"$TEST_BINARY" --artifacts "$ARTIFACTS/<run>"`, two alternating pairs. Both executables read
identical copies of the existing snapshot cache, which was reused, not regenerated.

| Workload | Baseline (pair 1 / pair 2) | Final split variant | Change |
| --- | --- | --- | ---: |
| 10k hour | 17.57 / 16.91 ms | 18.98 / 18.99 ms | +10% |
| 10k day | 7.19 / 6.75 ms | 7.04 / 7.01 ms | ≈0 |
| 30k hour | 52.41 / 52.81 ms | 62.46 / 62.47 ms | +18% |
| 30k day | 35.46 / 34.58 ms | 41.63 / 41.05 ms | +18% |
| Fiscal stress 10k/30k hour | 27.6 / 76.5 ms | 27.8 / 78.1 ms | +1–2% |
| Isolated routing phase 10k/30k (4,096 queries) | 2.84 / 6.76 ms | 13.34 / 29.83 ms | 4.4–4.7× |

The failure list is unchanged: the pre-existing `PERF-03`–`PERF-05` budget and scaling
failures. The 30k daily budget, already failing at 35 ms against 30 ms, rises to 41 ms. CCH point
searches rise 11–12% in the baseline day (30k: 288,059 → 319,613). Arrival-specific source
contexts at every non-dead-end origin split the quote and endpoint caches, which previously
shared one key per node. Growth records differ only in treasury cents and, under fiscal stress at
30k, one vacant home and one unhoused household: different legal routes change commutes.

**`NET-07` implementation (2026-10-14, branch `u-turns`).** One rule,
`RegionGraph::open_node_allows_u_turn`, is read by the lane builder
(`vehicle_junctions.rs`) and the router (`VehicleTurns`, which `NET-08` already splits at
every non-dead-end node). Every addition below is O(1) or O(degree) per query and allocates
nothing.

- **Exit turn at the destination.** Point queries (`find_cost`, `find_path_in`, `find_path`)
  take `outgoing`, the edge left on after `end`. The backward search seeds only the arrival
  states whose turn onto it is legal. `CchGraph::target_context` canonicalizes it like
  `source_context`, so retained backward labels and quote keys stay exact. A start equal to
  its end costs zero only when the turn between the two ends is legal; otherwise the search
  returns the shortest legal loop.
- **Buckets.** Targets are (node, canonical exit context) pairs.
  `BuildingTripEnds::network_targets` supplies each end's frontage edge. Same-node targets
  are zero only when the turn is legal. The NET-05 RPHAST comparison benchmark keeps
  unconstrained exits, so it still compares like with like.
- **Planner.** Every car query passes both trip-end edges: quote keys and
  `network_seconds`, `network_path`, `cch_cost` (immigration now passes the destination
  frontage, border-out trips the origin frontage), and `network_leg_is_reachable`.
  Node-to-node logistics pricing, the benchmark helper and the debug car keep unconstrained
  ends.
- **Same-node car trips.** Pricing (`combine_trip_ends`, `price_trip_without_network`), route
  building (`build_exact_path_for_candidate`) and replanning (`plan_network_replan`) treat a
  shared node as a free zero hop only when `CchGraph::vehicle_turn_permitted` allows the
  turn. Otherwise the trip goes through the network query as the shortest legal loop, and
  replanning keeps that loop path.
- **Flow-field paths.** `path_has_valid_vehicle_turns(path, from_edge, to_edge, graph)` also
  checks the attach and detach turns.
- **Saved routes.** `AgentSystem::clear_routes_with_illegal_turns` runs after load. It drops
  any car route on the road whose remaining turns, including the final turn into its exit
  lane, the current rules forbid. The car then replans before reaching that turn. A car saved
  on a junction connector has committed to the one lane the connector leads into, so that
  lane's road is the incoming road at its next turn. Road edits already clear routes through
  edited nodes.

Correction to the earlier diagnosis: on a straight frontage road, banning junction U-turns
does not change which way a car departs. A door on the opposite-direction lane must be
reached through the far junction in either case. What changes is where the car turns
around: a dead end or a loop instead of a free U-turn at the nearest junction (building 651
in the dump). The departure direction flips when the cheap direction needs an illegal turn
into the exit lane further on, as in the departure regression below.

Tests (all pass; the four marked "fails before" fail on `9e70526f`, the commit before these
changes):
- `exit_constrained_routes_match_dijkstra_in_point_and_bucket_queries`: random graphs with
  whitelists, deleted edges, self-loops and one-way roads; every arrival and exit edge. Point
  costs match the edge-state Dijkstra oracle with the exit constraint. Witness paths have
  only legal turns, both trip ends included. Bucket paths equal point paths.
- `across_the_road_at_a_three_arm_junction_turns_at_a_dead_end` (fails before): building
  651's shape.
- `bend_never_hosts_a_u_turn` (fails before).
- `departure_direction_flips_when_the_cheap_side_needs_a_u_turn` (fails before): the door is
  on the next road B–C, served only by the C→B lane. Leaving east and turning back at the
  three-arm junction C is about 200 m but illegal. The car now leaves west around the block
  (about 500 m) instead of the 4.2 km stub loop. Every departure and arrival rank pair yields
  a lane-drivable plan.
- `car_facing_away_from_its_destination_turns_back_legally` (fails before): end-to-end
  movement; the car drives home with no trip failure.
- `loaded_routes_needing_a_forbidden_turn_are_dropped_for_replanning`.
- `loaded_routes_from_a_junction_connector_check_their_next_turn` (fails before the
  2026-10-15 follow-up below).
- The planner tests' `drivable` check follows only the lanes' own continuations and junction
  connectors.

Dump replay: `replay_saved_city_without_impossible_turns` (`METRUM_REPLAY_SAVE`,
`METRUM_REPLAY_MODS`, `METRUM_REPLAY_DAYS`). It loads a copy of a save with copied asset
packs and runs ordinary frames. On `dump-2026-10-14_20-28-16` (a byte-identical copy,
checked by SHA-256, with a byte-identical copy of its asset packs), the final build gives 0
trip failures over 1 and 3 simulated days. Without the load-time route check, the same replay logged 4 `no turn`
failures, once per car with a route saved by the old planner, then replanned cleanly.

Follow-up (2026-10-15). Replaying copies of two further saves, `zoned-city-23-days` and
`zoned-city-26-days`, the first logged one `no turn` failure: a car saved on a junction
connector, entering the road to node 2, whose old route U-turned at node 2 into its exit
lane. The load check treated a connector's incoming road as unknown and skipped that turn.
It now uses the road of the lane the connector leads into. All three saves then replay 1 and
3 simulated days with 0 trip failures, and `perf_contract_saved_agent_plans` passes on each.

Cost (2026-10-15). Matched unprofiled release runs, two alternating rounds, `9e70526f` against
the `NET-07` working tree, `RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14`:
- **Hierarchy and point queries** (`benchmark_populated_cch_queries`,
  `benchmark_saved_cch_queries`): states, arcs and build time are identical. Point queries
  are unchanged to 6% faster (30k cost: 7.74/7.84 → 7.65/7.77 µs; dump: 0.63/0.64 →
  0.59/0.60 µs).
- **Bucket sources** cost 9–10% more on the fixtures and about 20% more on saved cities.
  The synthetic targets now carry exit edges, so one node can hold several target rows; the
  two versions' bucket workloads are therefore not identical.
- **`--perf-contract`** (identical snapshot copies, reused not regenerated): whole-city time
  is unchanged within noise. 30k baseline hour 62.69/62.43 → 62.53/62.56 ms, day
  41.13/41.47 → 42.49/40.86 ms; 10k hour 19.34/18.92 → 18.66/18.90 ms; fiscal stress
  −1–3%; isolated routing phase 29.83/29.78 → 29.75/29.49 ms at 30k.
- The failure list is unchanged (the pre-existing `PERF-03`–`PERF-05` limits). CCH point
  searches rise 8% (30k day: 319,613 → 346,350), from exit-specific quote keys and legal
  loops. Fiscal-stress growth records are identical; baseline records differ in treasury
  cents.

##### Flow-field and CCH precedence

In this redesign, CCH is the authoritative router. Flow fields are an optional fast path only.
The current `NET-03` implementation and validation status are described above. The following
`AUDIT-01` construction/query descriptions and measurements record the preceding hierarchy;
they are historical evidence, not validation of the replacement.

CCH construction maintains exact neighbour-triangle counts for minimum-fill ordering, rejects
stale heap scores in both directions, and updates every affected score only after completing a
contraction. Node-ID ties are deterministic. Independent initial counts use Rayon; dependent
elimination stays sequential. A full-recount oracle checks the incremental accounting.

Shortcut topology retains all lower-triangle alternatives instead of keeping the first path or
discarding a detour merely because a direct arc exists. Boundary-edge states merge only where an
unrestricted endpoint makes them equivalent; restricted endpoints and travel-mode masks remain
distinct. Metric customization evaluates choices in lower-endpoint-rank order, restores the selected
concrete boundary edges, and allocates nothing: O(base edges + shortcuts + retained alternatives).
Queries stop each search frontier independently. All-pairs grid, weighted/mode/direction,
re-customization and turn-aware Dijkstra regressions protect exact costs and turn legality.

`AUDIT-01-P1` corrects nondeterministic query meetings: a five-node junction fixture with two
equally cheap permitted turns returned either `[0, 4, 1, 3]` or `[0, 4, 2, 3]` for identical inputs.
Meeting checks now reuse graph adjacency and look up only incident concrete boundary-edge states,
plus the initial origin/destination state. This costs O(degree) expected map lookups per expanded
state, replacing a scan of the entire opposite search map. The graph and CCH must share a topology
revision. Equal discovered meeting costs use node, incoming-edge and outgoing-edge IDs; heap ties
use cost, node and edge IDs with consistent total ordering/equality. Strict predecessor improvement
and independent frontier stopping remain unchanged.

`CchGraph::costs_from_each` gives the costs from a few start nodes to every node (`ALLOC-04`). For
each start it runs `find_path`'s forward search to exhaustion, then one pass down the hierarchy in
decreasing rank. That pass covers the backward query's states, with the same turn checks and the
same meeting rule (a loop at a node is relaxed to a fixed point). Each cost matches the point
query except for float summation order, because the pass adds arcs from the start outward.
Shared setup is O(A log A) over the A downward arcs, plus O(A × node degree) turn checks per start;
starts run in parallel. A regression compares it with `find_path` for every pair on restricted,
looped, one-way, mixed-mode and re-customized grids.

Both search directions share one `HashMap::entry` update and retain the already-read expansion
distance. Both path halves reuse one shortcut stack and output buffer; per-shortcut temporary
vectors are removed, and the final node vector reserves its exact size. Query heaps/maps and the
returned path still allocate; this change does not claim allocation-free routing. The obsolete
public A* state, duplicate queue priority and unused maximum-speed field/scan are removed.

All 1,757 release tests pass (53 ignored), including repeatable route identity, heap-order contracts,
and the independent turn-aware Dijkstra comparison expanded to every incident origin edge and the
origin sentinel. The regression fails against the preceding implementation.

Five alternating unprofiled release pairs run
`simulation::pathing::cch::ordering_tests::benchmark_cch_queries`. Each connected grid has 16 fixed
queries, one validation/warm-up pass and 21 measured batches. Graph/hierarchy construction is outside
timing. Every query is checked against Manhattan cost/distance; all builds/runs match shortcut count,
aggregate route cost, distance and path-node count.

| Grid side | Nodes | Before median µs/query | After median µs/query |
| ---: | ---: | ---: | ---: |
| 8 | 64 | 5.205 | 4.969 |
| 16 | 256 | 22.162 | 20.658 |
| 32 | 1,024 | 171.257 | 156.323 |

These are medians of process medians, using Rust 1.98.1, release lib-test executables,
`RAYON_NUM_THREADS=1`, `METRUM_DEBUG=0`, CPU affinity `0`, with no competing compilation/tests.
Before/after executable SHA-256 values are
`fb8709ef79dfa43214ef50124c0c471baf8a7c7681bd76b67c297b97a7a7e296` and
`e4afc9be6f64b21e5800dda4b5060f6df8e18d0bf1cb7a87099f057c4d6f5b9d`. The measurements cover these CCH
queries, not hierarchy rebuilds, whole movement ticks or city-wide road edits. Initial
meeting/stack-only revisions regressed smaller queries; separate `perf record` runs located repeated
hashing before the shared entry update. Those preliminary timings and profiles are retained for
traceability and are not acceptance timings.

`AUDIT-01-P2` keeps order/rank arrays and shortcut endpoint indices local to construction. The
unused elimination tree and its per-shortcut maintenance are removed. Finished routers retain
only shortcuts, upward query indices, metric alternatives/order and the debug generation. Direct
edge directions share one creation loop, preserving forward-then-backward ID order. The existing
full-recount oracle also checks the returned order/rank inverse. Query and customization algorithms
are unchanged; all 1,757 release tests pass (54 ignored).

Five alternating release pairs run
`simulation::pathing::cch::ordering_tests::benchmark_cch_build_storage` with eight Rayon workers
on CPUs `0,2,4,6,8,10,12,14`. Each case builds the source grid outside timing, performs one warm-up,
then measures 21 builds and build/drop cycles. The latter includes destruction because construction
scratch now drops before the router is returned. Every process fingerprints all shortcut fields,
upward indices, metric alternatives and customization order; those products match across builds.

| Grid side | Retained bytes before / after | Build median ms before / after | Build/drop median ms before / after |
| ---: | ---: | ---: | ---: |
| 8 | 156,920 / 139,200 | 0.17645 / 0.17201 | 0.18727 / 0.18090 |
| 16 | 904,376 / 807,872 | 1.24830 / 1.24711 | 1.31684 / 1.30704 |
| 32 | 7,969,016 / 7,448,768 | 11.08564 / 11.11961 | 11.60445 / 11.65710 |

Retained bytes count the router header and vector capacities, including nested vector payloads;
they exclude allocator metadata and are not RSS or peak-memory measurements. The reduction is
6.5–11.3%; construction/cycle costs remain approximately unchanged, with a 0.45% increase in the
largest cycle median. This is a storage cleanup, not a demonstrated construction speedup.

Five separate CPU-0/single-worker query pairs reuse `benchmark_cch_queries`. Before/after medians
are 4.857/5.004, 20.747/20.808 and 156.667/157.759 µs for sides 8/16/32, respectively; cost,
distance, path-node count and shortcut count match. Query differences range from 0.3–3%; no query
speedup is claimed. All runs use Rust 1.98.1, release lib-test builds, `METRUM_DEBUG=0`, and no
competing compilation/tests. Before/after executable SHA-256 values are
`1b0e02280c2bd55bb87434a111e0721d5c99405f9aaa386b281646376653ed33` and
`c81df2ef71f842235e3c8d2979ee404492645f7bd8def4544a2b02924b608a4f`.

`AUDIT-01-P3` separates vehicle whitelists from pedestrian routing. Previously a vehicle rule sent
a walking trip with shortest cost 12 onto a route costing 60. Contraction now retains pedestrian-only
alternatives across blocked vehicle turns; those alternatives do not need vehicle boundary keys.
Queries for the pedestrian mode bypass vehicle turn checks, including the supplied origin edge.
Car queries retain their turn restrictions. The flow-field fast path applies
`path_has_valid_vehicle_turns` only to cars and continues to validate actual sidewalk connectors
for walkers. The regression compares all pedestrian pairs against independent shortest costs,
all incoming-edge car contexts against turn-aware Dijkstra, and both modes after customization.
The existing connector regression now also checks successful pedestrian flow-field reuse across
a vehicle-restricted junction before rejecting the same route when its sidewalk is disconnected.

Completed hierarchies return spare construction capacity because customization never grows their
topology arrays. This adds O(nodes + shortcuts + alternatives) build finalization, with possible
allocator moves, and no work or allocation in queries/customization. Finalization stays on the
constructing thread: an eight-worker shrinking implementation was measured and rejected because
it increased construction costs substantially. Independent ordering setup still uses Rayon.

Three alternating release pairs reuse the construction/storage and query benchmarks above, with
`METRUM_CCH_BENCH_GRAPH=car`, `mixed` and `restricted`. `mixed` enables both road modes; `restricted`
also limits the central junction to one explicit vehicle turn. Construction uses eight physical
P-cores / Rayon workers; queries use CPU 0 and one worker. Graph setup, oracle checks and product
fingerprints remain outside timing; each process takes 21 samples. All car cost/distance/path-size
products match. Unrestricted hierarchy fingerprints also match; restricted topology intentionally
gains the formerly missing pedestrian alternatives.

| Graph | Side | Retained bytes before / after | Build median ms before / after | Car query median µs before / after |
| --- | ---: | ---: | ---: | ---: |
| Mixed, open | 8 | 139,200 / 90,448 | 0.18845 / 0.17485 | 4.952 / 5.039 |
| Mixed, open | 16 | 807,872 / 657,344 | 1.36365 / 1.28718 | 20.531 / 20.693 |
| Mixed, open | 32 | 7,448,768 / 5,076,720 | 12.36192 / 11.28989 | 157.870 / 157.240 |
| Mixed, restricted | 8 | 144,512 / 107,824 | 0.20476 / 0.21238 | 5.448 / 5.495 |
| Mixed, restricted | 16 | 797,104 / 850,352 | 1.35109 / 1.69383 | 20.479 / 21.167 |
| Mixed, restricted | 32 | 7,454,368 / 6,810,784 | 12.04200 / 13.83924 | 157.214 / 164.527 |

The car-only control has the same retained byte counts as the open mixed graph, build medians
0.18291/0.17950, 1.36780/1.29123 and 12.36306/11.27561 ms, and query differences of +0.5–1.3%.
The accepted tradeoff is additional mode-correct routing topology at restricted junctions:
the 16-side fixture retains 6.7% more memory and builds 25.4% slower; the 32-side fixture retains
8.6% less memory and builds 14.9% slower, with car queries 4.7% slower. This is not a claim of a
universal speedup or city-scale timing acceptance. The memory accounting excludes allocator
metadata, RSS and peak build storage. Initial fixes without capacity finalization and the slower
parallel finalizer are preserved separately, rather than reported as the accepted build.

The final executable hashes are `be6be668c03ade4dae20adb401ba06f30ce2e25b2475c35fb2f374cbb9137417`
before and `c0095bb8ab4f07de42d4b45587c21c2d90225db7eb2da48f2fd96194f78d264d` after. Commands use
Rust 1.98.1, `METRUM_DEBUG=0`, offline release lib-test builds and no concurrent builds/tests.

##### Routing after a topology edit (`ROAD-68-G`, D7)

Every query reads costs and turns from the live graph through the hierarchy's state and arc
indices, so the two must describe one topology: a split keeps the first half's edge id and
appends the second, and an old hierarchy indexes the new graph wrongly. A road commit, an undo
and a road bulldoze ([`roads.md`](roads.md) D7) therefore never route between them:

- The edit rebuilds the hierarchy as a [pure job](simulation.md#pure-jobs) on an immutable copy of
  the edited graph. A commit uses its road-tool snapshot's copy, so it copies the graph once.
- A commit whose edit queued cell-lot regions leaves its lots, attachment repair and entrance
  update to a pure job adopted by the next frame, the hold's, before anything else
  (`ROAD-68-G` part 7, [pure jobs](simulation.md#pure-jobs)); its routing rebuild starts when
  that lot plan ends (part 8), and the sim thread ticks one frame after such a commit
  ([`roads.md`](roads.md) question 58 (b)). The repair tests only the buildings in the 512 m
  chunks the edit reaches (part 9). No route reader runs before the adoption, so none sees the
  entrances before they are updated.
- For `CCH_ADOPTION_FRAMES` (1) frame the simulation frame holds: no flow-field refresh, agent
  tick, timed event or slot runs, and the clock stays. Those are all the route readers inside
  the simulation, so queries wait by not being issued. The next frame adopts the result and
  runs normally. A result still building then is waited for by the sim thread before it takes
  the core lock, so Godot's acknowledgements and editor calls never queue behind the wait.
- Adoption gives the hierarchy a fresh build generation. Everything keyed on it refreshes as
  after any rebuild: the flow fields at that frame through `flow_graph_revision`, the census
  key, the destination and supplier rolls, workplace quotes, border arrival costs and query
  scratch at their first reader.
- Outside the frame, a reader that routes during the hold installs the result first, waiting for
  it: the debug car spawn, whose hold then still runs to its frame, and the save, which also ends
  the hold. The clock is held, so installing early or ending the hold changes no outcome.
- `TransitNetwork::cch_current()` is false while a result waits to be installed or an edited
  chunk waits for a rebuild. Saved rolls, saved workplace quotes and border arrival costs treat
  that state as stale, as they treated dirty chunks.
- **A route is queried only while `cch_current()` holds** (`TRAFFIC-47`). A query unpacks the
  hierarchy's arcs to edge ids and walks those ids on the graph it is given, so on another
  graph's hierarchy the walk leaves the route: a split's first half keeps its id and ends at the
  new node. An edit's land take removes buildings after the edit changed the graph and before
  its rebuild is installed; their occupants leave at the street with no route
  (`AgentSystem::evacuate_referencing`), and the agent tick plans their trips after the
  adoption. Until round T47 the take's evacuation planned those trips on the old hierarchy: in
  the failing town, a walk from node 2 to node 4 over road 1, which the commit had split, ended
  at the new node 11. A debug build stopped at the walk's assertion; a release build gave the
  walk to the trip's pricing (`TripQueryScratch::network_seconds`), which priced it at the old
  road's cost, or by the pedestrian connector search where the sidewalks along it missed the
  destination's lane, and could store it as the evacuee's route. The query now keeps its
  contract in release too: a walk that does not end at its end node is no path
  (`CchGraph::find_path_in`, `CchBuckets::path_in`), one comparison after the walk.
  *Timed* (round TM1, 2026-12-11 05:56-06:00, one boot, the machine otherwise idle; level F's
  own benchmarks in `./run.sh --timing`, 3 alternated rounds a side; release library test
  executables of `parcel` `eb766bdbd` (SHA-256 `a8c93e7795486fad`) against `0dfa79e38`
  (`297632849e34695d`), the commit before the fix's landing; pinned to the performance cores,
  `METRUM_DEBUG=0`; medians of the three rounds, control then branch). No doc states a bar for
  these: a first record with no verdict.

  | Benchmark (workers) | Value | Control | Branch |
  | --- | --- | --- | --- |
  | `benchmark_cch_queries` (1, one CPU) | µs a query, grids 8, 16, 32 | 1.143, 4.564, 15.86 | 1.169, 4.517, 15.64 |
  | `benchmark_cch_endpoint_sweeps` (1, one CPU) | ns a query, groups 1, 2, 16, retained | 7,694, 5,770, 3,943 | 7,739, 5,777, 3,965 |
  | `benchmark_populated_cch_queries` (8, 10k city) | µs: point cost, point path, bucket a source | 4.138, 4.321, 3.41 | 4.172, 4.325, 3.62 |
  | `benchmark_saved_cch_queries` (8, the Kuopio reference save) | µs: point cost, point path, bucket a source | 0.148, 0.121, 0.070 | 0.158, 0.125, 0.070 |
  | `benchmark_populated_cch_batches` (8, 10k city) | µs: freight bucket, open jobs blocked, dense jobs bucket, dense restricted | 11.84, 110.2, 285.4, 892.6 | 12.08, 110.3, 296.6, 898.7 |

  Everything within 2.3 % but two rows: the populated city's bucket batch reads 6.2 % slower a
  source (3.40 to 3.41 µs on every control round, 3.61 to 3.63 on every branch round; the saved
  city's, 50 targets on 80 nodes, level), and the dense jobs' bucket batch 3.9 % (its rounds
  spread 275 to 414 µs). The bucket batch prices costs and runs no walk, so the comparison
  `CchBuckets::path_in` added is not in it; a layout or inlining effect of the change is the
  likely reading, not profiled in the round. The whole-city frame rows of the same session are
  level ([`parcels.md` 19.26](parcels.md#1926-landing-level-timing-of-the-branch-round-l1)).
  `--bench 'simulation::pathing::cch::ordering_tests::benchmark_cch_queries;RAYON_NUM_THREADS=1;cpus=one'`,
  the same for `benchmark_cch_endpoint_sweeps`; `--bench benchmark_populated_cch_queries`,
  `--bench benchmark_populated_cch_batches` (10k, the default) and `--bench
  'benchmark_saved_cch_queries;METRUM_CCH_GRAPH_SAVE=$ARTIFACTS/kuopio-terrain-map.sqlite'` (a copy).
- Lane connection edits, crosswalk toggles, edge class changes and border
  connections schedule the same job on a copy of the live graph (since `ROAD-68-G` part 2).
  The allocator's cache repair and a frame's marked chunks still rebuild synchronously; such a
  rebuild replaces a pending job's result with a build of the live graph, and the hold still
  runs out. Load builds synchronously and drops a pending job with the replaced network.
- The hold lasts at least the full rebuild, whatever the offset: 311 ms at 100k residents, so
  agents pause about 0.3 s per road edit there. [`NET-09`](roadmap.md) replaces the full rebuild with an incremental
  update whose latency follows the edit.

##### Pedestrian direction audit measurements

`AUDIT-01-P4` shares `Edge::traversal_flags` between CCH and flow fields. Every allowed
walking edge is bidirectional, including sidewalks on one-way roads and dedicated footpaths
with zero vehicle lanes. Other modes require a vehicle lane in the requested direction.
Direct CCH arcs store that direction's mask, so adding a legal reverse walking arc cannot
accidentally admit a car. Vehicle turn restrictions and actual pedestrian connector validation
remain part of the preceding contracts.

If the direct graph contains walking-only arcs, compound states use disjoint walking/vehicle
masks. This combines walking alternatives that previously differed only in whether their
constituent roads also admitted cars. Fully shared bidirectional networks retain their combined
hierarchy. The direct-mask pass is O(E), with no new persistent index; contraction and metric
customization retain their existing per-triangle/per-alternative complexity.

The existing small-grid oracle now independently allows both walking directions and checks
all pairs through three congestion phases. The flow regression covers forward-only and
backward-only roads, zero-lane footpaths, both modes, both destinations and deleted edges.
Both routers fail the corresponding baseline tests. Exact source-building/endpoint ties are
also checked in both source insertion orders. Five unused APIs are removed: three edge-sampling
methods, `next_hop` and the unconnected `look_ahead` IDM hook. The path test now owns the
linear-chain assertions; copied setup and the machine-dependent 5 ms unit assertion are removed.

An initial attempt to walk the existing adjacency directly preserved flow products but slowed
the 99,856-node fixture from 9.856 to 15.748 ms. The compact reverse-edge cache is therefore
retained: its endpoint/cost records avoid random reads of the much larger `Edge` records.
This is temporary search data, with O(V + E) storage, and is not a second authoritative graph.
Five final alternating CPU-0 / one-worker release pairs give:

| Nodes | Flow build before / after (ms) |
| --- | --- |
| 1,024 | 0.067 / 0.068 |
| 10,000 | 0.807 / 0.818 |
| 99,856 | 9.667 / 9.717 |

Each sample includes the complete field build and temporary-cache destruction, with graph setup,
field-result destruction and functional checks outside timing. All next-node/nearest-building
fingerprints match. Each process records 21 samples; graph setup is reported separately.

Three separate alternating CCH pairs use eight physical P-cores for construction and CPU 0 for
queries, with 21 samples and independent car-cost checks outside timing. The one-way fixture
makes every fourth edge forward-only for vehicles; all edges permit walking.

| Modes / grid | Retained bytes before / after | Build before / after (ms) | Car query before / after (µs) |
| --- | --- | --- | --- |
| car / 8×8 | 90,448 / 90,448 | 0.174 / 0.176 | 5.124 / 5.000 |
| car / 16×16 | 657,344 / 657,344 | 1.274 / 1.302 | 20.928 / 20.895 |
| car / 32×32 | 5,076,720 / 5,076,720 | 11.687 / 11.623 | 158.804 / 158.416 |
| mixed / 8×8 | 90,448 / 90,448 | 0.176 / 0.172 | 5.075 / 5.076 |
| mixed / 16×16 | 657,344 / 657,344 | 1.286 / 1.306 | 20.955 / 20.964 |
| mixed / 32×32 | 5,076,720 / 5,076,720 | 11.235 / 11.758 | 159.242 / 158.571 |
| one_way / 8×8 | 71,456 / 138,320 | 0.157 / 0.261 | 4.008 / 4.234 |
| one_way / 16×16 | 545,072 / 1,102,640 | 1.143 / 2.286 | 19.881 / 22.869 |
| one_way / 32×32 | 4,369,760 / 9,036,112 | 10.247 / 20.961 | 130.549 / 156.627 |

Bidirectional hierarchy fingerprints and retained sizes match; car query cost/distance/path-length
products match in every variant. Correct one-way walking requires a distinct set of alternatives:
the largest fixture retains about twice the storage and adds 10.7 ms to construction and 26.1 µs
to a car query. Partitioning removes roughly one third of the initial corrected hierarchy's
13,511,504 retained bytes. These are cold routing-build/query measurements, not a whole-city
frame-time or million-population performance acceptance. No RSS or peak-memory claim is made.

The final test executable hashes are
`9ffdce6b1549ceba631d35ba5d763b025f75aee70b959ae04a9dd3ed9eafed9c` before and
`b89ee741845d301fb02e831bc8c3226389c049d5e1c5b8ff2f9e263338d4f519` after. Runs use Rust 1.98.1,
`METRUM_DEBUG=0`, offline release lib-test builds, `RAYON_NUM_THREADS=1` / `taskset -c 0` for flow
and queries, and `RAYON_NUM_THREADS=8` / `taskset -c 0,2,4,6,8,10,12,14` for CCH construction. The
exact ignored entries are `simulation::pathing::flow_field::tests::benchmark_flow_field_build` and
`simulation::pathing::cch::ordering_tests::{benchmark_cch_build_storage,benchmark_cch_queries}`; CCH
variants use `METRUM_CCH_BENCH_GRAPH=car|mixed|one_way`. No builds, tests or source mutations run
concurrently with accepted measurements.

Use this exact precedence:

1. Choose `target_building`, travel mode, origin endpoint, and destination endpoint first.
   - `target_building` is authoritative before any network path is written.
   - mode selection uses the exact CCH-based totals defined below in `Mode policy`.
   - access-candidate selection uses the deterministic ordering defined above.
2. After those choices are fixed, try a flow-field path only if all of these are true:
   - the agent is starting a new trip from `IN_BUILDING`
   - this is not a mid-trip replan
   - the chosen mode has a built flow field for the destination zone
   - the chosen origin anchor has no incoming-edge turn-restriction context
   - `flow_field.nearest_building[planned_attach_node] == target_building`
   - `flow_field.build_path(planned_attach_node, ...)` succeeds
   - the resulting path ends at `planned_detach_node`
   - car paths pass `CchGraph::path_has_valid_vehicle_turns(path, graph)`
   - pedestrian paths have the actual lane connectors required for their selected approaches
3. If every check above passes, accept the flow-field path as `current_path`.
4. Otherwise, call CCH and use the CCH result as `current_path`.
5. During `NETWORK` replans and `ACCESS_INGRESS` recovery, skip flow fields entirely and use CCH only.

This gives one stable owner per decision:

- CCH owns exact travel cost, turn legality, and all replans.
- Flow fields may only reuse a precomputed node chain when it already matches the exact chosen building and exact chosen destination approach node.

Flow fields must not:

- change `target_building`
- change travel mode
- change `planned_detach_node`
- bypass the deterministic access-candidate selection
- become the authoritative path source during replans

If flow fields are retained for this redesign, their source sets must be rebuilt from the legal destination endpoint nodes that correspond to the final entrance model. Legacy `building_depart_node()` sources are not precise enough for the final system.

### Mode policy

The current "has_car means car, otherwise walk" rule is too coarse for a purged system.

Recommended deterministic policy for ordinary building-origin trips:

1. Resolve legality first.
   - `walk_legal = origin entrance has foot access AND destination entrance has foot access`
   - `car_legal = agent.has_car AND origin entrance has car access AND destination entrance has car access`
2. If neither mode is legal, do not start the trip.
   - The agent remains in `IN_BUILDING` and retries later under the failure policy.
3. If exactly one mode is legal, choose that mode.
4. If both modes are legal, evaluate both candidate trips using exact CCH travel cost for mode selection.
   - `walk_total = walk_access_egress_cost + walk_network_cch_cost + walk_access_ingress_cost`
   - `car_total = car_access_egress_cost + car_network_cch_cost + car_access_ingress_cost`
5. Choose the lower total cost.
6. If the two totals are exactly equal, choose walking.

Walking network cost is priced at walking pace (`TRAFFIC-05`): each walkable arc costs
`base_cost * max(speed_limit, MIN_ROUTE_SPEED_MS) / AGENT_WALK_SPEED_MS`, its length over the
walking speed (4 m/s since `TRAFFIC-41`, a gameplay speed; 1.4 m/s before).
The CCH keeps a second, walking metric beside the driving one, customized once per build without
congestion, and `FOOT`-only queries, sweeps, flow fields and the sidewalk-connector fallback
searches read it. The exact `FOOT` mask always gets its own CCH profile, and walkers leaving a
restricted junction are seeded from the per-edge walking cost. Before, walkers were priced at the road's speed limit, as fast as a car, so with
`CAR_MODE_CHOICE_OVERHEAD_S` (then 180 s) on top of driving, walking won nearly every trip. With
walking priced at 1.4 m/s driving won once the trip was longer than about 280 m.

Since `TRAFFIC-41` and `TRAFFIC-43` walking is priced at 4 m/s and the overhead is 35 s. A trip
drives once its walk exceeds the car trip's own walking legs by `AGENT_WALK_SPEED_MS * (drive and
manoeuvre seconds + 35)` metres: 320 m for a 45 s drive and 620 m for a 120 s one, where the old
pair gave 315 m and 420 m. The overhead is sized for the boundary of a short drive; the measured
shares are in [`traffic.md`](traffic.md#one-walking-code-path-and-the-walking-speed-traffic-41-traffic-42).

The required tie-break order is:

- lower total cost
- `MODE_WALK` over `MODE_CAR`

Rationale:

- walking is the safer fallback in a system without parking ownership, driveway reservation, or vehicle storage state
- tie-breaking to walking avoids unnecessary vehicle insertion when both plans are effectively equivalent
- using exact CCH cost for mode selection keeps the decision aligned with the authoritative exact-building router; flow fields are only an optional fast path after that choice is already fixed

Trip mode is chosen exactly once, at trip start, and written into the agent state.

Replans do not change travel mode. They only rebuild the access legs and network leg for the already chosen mode.

This removes a class of fallback bugs where the agent decides to drive and later discovers there is nowhere sensible to merge, while also preventing mode-flapping during replans.

Immigration is the exception: it does not run this mode-selection policy and instead uses the fixed external-origin rule above.

### Failure policy

Do not hide agents as the default failure response.

Use explicit failure states and exact fallback anchors:

- if the trip has not yet attached to the network, abort back to the origin door and return to `IN_BUILDING`
- if the trip has already attached to the network, remain on the network or at the detach node and retry later from that anchor
- do not switch modes during replan or fallback
- do not hide the agent for ordinary routing failure

Invisible cleanup should be reserved for true invalid data, not ordinary routing failure.

## What To Purge

If the current system is being intentionally replaced, these are the pieces worth deleting rather than carrying forward:

- `building_depart_node()` as the primary building-to-network abstraction for trips
- the `frontage_t < 0.5` endpoint decision rule in trip planning
- direct center-to-curb departure as the canonical source of local access truth
- the 4 meter frontage-edge arrival snap heuristic
- the "reach frontage node, then push back onto frontage edge" special case
- car frontage access that ignores `building.side` and accepts any vehicle lane on the chosen edge direction
- "cars do not enter buildings" behavior where vehicle travel ends at the curb and the final building entry is always converted into a walk-to-center phase
- flow-field nearest-building substitution that may replace the economy-selected destination building with a different zone-nearest building during trip start
- "hide the agent" as the normal answer to path or access failure
- `target_node` as an authoritative trip-destination field once `planned_detach_node` and `current_path` cover the network leg
- `is_visible` as authoritative agent state once visibility is derived from transit state

What should remain:

- building edge attachment without frontage split nodes
- side-specific pedestrian access constraints
- lane-based road movement
- SoA agent storage, expanded with explicit trip/access scalars
- CCH and flow fields on the road graph

## Suggested Implementation Order

### Phase 1 - Lock authoritative inputs and persistence

- Add the required `entrance` anchor named `main` to every building asset and make runtime asset lookup expose it as authoritative entry metadata.
- Add `vehicle_frontage_access: VehicleFrontageAccess` to `network::graph::Edge`.
- Persist `vehicle_frontage_access` through save/load with the documented migration default for older saves.
- Make road creation, split/merge, save/load, and existing editor/history flows preserve `vehicle_frontage_access` exactly as specified.

Goal: make the two authoritative inputs to the entrance model real before any derived cache or planner depends on them.

### Phase 2 - Introduce entrance cache without changing movement

- Add derived `BuildingEntrance` data to `BuildingAllocator`.
- Derive `door_pos` from the asset-authored `main` entrance anchor, not from frontage midpoint fallback logic.
- Copy `vehicle_frontage_access` from the authoritative parent edge into the derived cache.
- Rebuild the cache after building placement, load, lane rebuilds, and road edits that recreate or modify edges.
- Keep the old FSM temporarily.

Goal: make access geometry explicit and deterministic before changing planner or movement behavior.

### Phase 3 - Perform the SoA migration

- Add the new `planned_attach_*`, `planned_detach_*`, `access_flags`, and `next_replan_time` fields.
- Rename the transit-state semantics to `IN_BUILDING`, `ACCESS_EGRESS`, `NETWORK`, `ACCESS_INGRESS`, `IMMIGRATING`, and `INTERSECTION`.
- Keep `target_node` and `is_visible` temporarily while old and new readers still exist.
- Update `spawn_housed_agent()`, `spawn_border_arrival_agent()`, save/load, tests, benchmarks,
  and any manual SoA setup to initialise all new fields.
- Keep `current_path` for the network leg only.

Goal: make the trip/access contract explicit in the data model before changing planner or movement code.

### Phase 4 - Add the frontage-delay cache used by planning

- Add the low-frequency per-lane `frontage_delay_penalty_s` cache for vehicle lanes.
- Update it from aggregate lane traffic at the fixed cadence defined in the spec.
- Keep full road-graph path cost free-flow; only frontage-segment candidate cost should read this cache.

Goal: make the planner inputs match the final spec before exact trip planning starts using them.

### Phase 5 - Start writing the new trip plans

- Populate the new SoA trip-plan fields during departure planning.
- Stop using `building_depart_node()` as the main trip abstraction.
- Choose exact attach/detach lanes and endpoint nodes from the entrance cache.
- Apply the exact mode-selection, tie-break, and frontage-cost rules from this document.

Goal: move local access decisions out of per-tick reconstruction and into one explicit trip plan.

### Phase 6 - Replace `DEPARTING` and `ARRIVING`

- Rewrite movement states as exact `ACCESS_EGRESS` and `ACCESS_INGRESS`.
- Read the SoA trip-plan scalars instead of rebuilding frontage logic each tick.
- Enforce the exact `current_node` lifecycle contract at attach/detach boundaries and during lane-based replans.
- Remove midpoint arrival checks and curb snap heuristics.
- Remove node-only building attachment logic from normal trips.

Goal: one coherent trip from door to door.

### Phase 7 - Remove legacy fallbacks

- Delete the node-only building fallback paths that were only needed by the old model.
- Delete "hide on failure" for ordinary replannable situations.
- Delete any remaining `building_depart_node()` / frontage-node compatibility branches from tick logic, render/debug helpers, and test scaffolding once the exact entrance-plan movement is live.
- Delete the remaining no-plan compatibility branches kept only for old trips, old saves, or migration overlap, so valid runtime behavior no longer depends on "if `ACCESS_PLAN_VALID` is missing, fall back to the pre-Phase-5 frontage/curb model".
- Delete the remaining `NETWORK`-side midpoint-arrival, frontage-node arrival-lane reinsertion, and other destination frontage compatibility branches that can still bypass the exact `planned_detach_lane_id` / `planned_detach_lane_d` handoff.
- Delete any path-missing or path-exhausted compatibility handlers that rebuild a node-only destination approach for trips that already carry a valid exact access plan.
- Delete legacy arrival-side mode conversion and center-based ingress assumptions, including the old "`MODE_CAR` trip becomes `MODE_WALK` on final arrival" behavior and any fallback that still treats building center as the canonical ingress target for valid assets.
- Rewrite or delete the legacy departure/arrival tests that assume heuristic curb insertion from `current_node`, `target_node`, or frontage-node shortcuts; replace them with exact entrance-cache and planned-lane assertions.
- Remove direct-line render/debug assumptions that still treat egress as "current position -> current node" or ingress as "current position -> building center" once `ACCESS_EGRESS` and `ACCESS_INGRESS` use the exact planned local handoff points.
- Simplify tests around deterministic entrance access instead of heuristics.
- Keep non-agent systems on the same entrance-cache abstraction as ordinary trips. Freight/shipment ETA, supplier choice, `OWA` border-terminal choice, and helper-path spawning should continue to use exact entrance-side car access rather than regressing to any edge-endpoint proxy.
- `TRANSIT_IMMIGRATING` should stay transport-layer-only if retained. Ownership of whether the city admits households belongs to `docs/demand.md`; `docs/economy.md` owns the admitted household record; this document owns only the movement semantics for an optional border-origin transport trip.
- If later gameplay upgrades border-only immigration into a full multi-mode outside-gateway system,
  replace narrow `TRANSIT_IMMIGRATING` with explicit `TRANSIT_EXTERNAL_ARRIVAL` and
  `TRANSIT_EXTERNAL_DEPARTURE` states rather than overloading ordinary building ingress or direct
  household deletion.
- Write a dedicated destruction/eviction contract for agents whose current or target building disappears, then remove the out-of-band `TRANSIT_ACCESS_INGRESS` "dump onto rubble/street" behavior from `AgentSystem::evict_building()`.
- Audit any remaining debug logs, tests, and tooling helpers that still speak in terms of legacy "home_node" or edge-endpoint semantics even though ordinary trips now run on entrance-cache plans.

Goal: no ghost legacy behavior left in the movement loop or its adjacent helper, exceptional, and tooling paths.

### Phase 8 - Remove redundant SoA fields

- Remove `target_node` from agent state once network replanning uses `planned_detach_node` plus `current_path`.
- Remove `is_visible` from agent state once render/snapshot code derives visibility from transit state.
- Remove both fields from save/load, benchmarks, tests, and any compatibility shims.

Goal: finish the redesign with a smaller, clearer SoA instead of carrying legacy fields forever.

## Complexity And Performance Notes

- Entrance-cache rebuild: O(B) over buildings after placement/load/topology changes.
- Frontage-delay cache update: O(L_vehicle) over vehicle lanes at fixed low cadence (`FRONTAGE_DELAY_UPDATE_S = 1.0`), not per-agent.
- Trip planning: O(1) local access evaluation plus the existing road-path query cost.
- Per-agent tick: O(1) local access movement and existing lane movement; no hot-path allocation should be introduced.

This is compatible with the project's performance rules because:

- no extra graph mutation is required for buildings
- no extra spatial index is required
- local access data is cached, not recomputed expensively every tick
- SoA growth is limited to compact scalar trip-plan state
- two legacy SoA fields (`target_node`, `is_visible`) can be deleted at the end of the migration
- the pathing backend stays on the existing road graph

### Earlier Centre-Surface Orientation Verification (2026-09-10)

These measurements describe the earlier centre-sample implementation, not current footprint
support. Its planar orientation tests passed, but later road/apron breakover diagnostics showed
buried mesh contacts despite a correctly grounded origin.

That implementation used the same supporting surface for height and basis, with no
extra spatial index, geometry rebuild, route field or per-query allocation. Work stays bounded
to nearby road/site owners and triangles in containing CDT cells. Height-only specializations
skip normals; camera-culled and lane-bound agents do not pay the new off-lane orientation cost.

At that revision, `cargo test --release`: **1,652 passed, 7 ignored**. Tests covered both windings and
highest-triangle selection, analytic visual-heightfield gradients with world-unit scaling,
orthonormal pitch/roll bases with unchanged yaw, and 128 entry/exit transforms against exported
Kuopio yard triangles. Pending terrain still cannot tilt a flat support pad. The portable yard
asset now uses the required `entrance/main` name; directional tests explicitly rebuild entrances
and supply valid lane attachments. The reference SQLite remains unchanged. `cargo check
--all-targets`, `cargo doc --no-deps`, release build, formatting and diff checks pass without Rust
warnings. The deployed library passes the headless `road_junction_preview_test.gd` bridge smoke
test; vehicle orientation itself is checked in Rust snapshot transforms, not by that road test.

Matched unprofiled runs used Rust 1.98.1, `RAYON_NUM_THREADS=24`, working-tree base
`91af8afca4eb2e9a493ab3bc7f2025a2b87195d9`, with no concurrent builds or Godot runs.
Final `$TEST_BINARY` SHA-256:
`3e8806fc9b647b0aaf2e82f828021a8478d3238c4b4b94cf7a4a885b4dfbf901`.

```bash
for measurement in graded_yard_access_snapshot_benchmark graded_yard_height_query_benchmark populated_paved_road_plan_scaling; do
  RAYON_NUM_THREADS=24 $ARTIFACTS/metrum-angle-baseline-tests "$measurement" --ignored --nocapture --test-threads=1
  RAYON_NUM_THREADS=24 $TEST_BINARY "$measurement" --ignored --nocapture --test-threads=1
done
```

Snapshot workload retains the existing 76 Kuopio positions, equal cars/walkers and ingress/egress,
10 warmups and 100 recycled snapshots per count, with setup/compilation outside timing. Its
minimal agents have no cached route attachments; real directional headings are covered by the
new correctness test separately. The asset anchor-name correction changes no fixture geometry.

| Visible access agents | Baseline p50 / p90 (ms) | Final p50 / p90 (ms) |
| --- | --- | --- |
| 100 | 0.2297 / 0.2383 | 0.2384 / 0.2457 |
| 1,000 | 0.9269 / 0.9404 | 0.9408 / 0.9727 |
| 10,000 | 7.9157 / 7.9827 | 7.9367 / 8.1087 |

The 76-point height-only query workload (10 × 100,000 queries) measures 749.1 → 582.7 ns p50,
751.0 → 595.9 ns p90. Snapshot overhead is small in this workload; these are not full-game
frame-rate guarantees. The populated-road check repeats 100 local plans at 0/1,000/10,000/100,000
background buildings, up to 600,024 agents, 100,004 parcels and 391 roads. All local products
remain identical. Compile p50 before → after is 20.078 → 20.694 / 20.128 → 20.200 /
20.638 → 20.458 / 21.258 → 21.792 ms, respectively; final worker p50 spans 21.41–22.88 ms,
compile p95 22.80–30.08 ms. Separate one-time edit snapshots cost 0.0064/0.0511/0.3698/3.3858 ms.
Repeated local work does not grow proportionally with the background city.

Deployed library SHA-256:
`7874b0f50ac54935ead1638f676278abf9661290630fa22e102bd0d56c1de1d0`.

### Rigid Vehicle Support Verification (2026-09-10)

Current verification: `RAYON_NUM_THREADS=24 cargo test --release --lib` passes **1,655 tests,
8 ignored**. Footprint tests cover mirrored rising/falling road–apron–pad transitions, asymmetric
model bounds, exact planar grades and yaw, compiled Kuopio paving contacts, post-interpolation
XZ, unchanged lane transforms, malformed batch rejection, and recycled snapshot/ID/flag alignment.
`cargo check --all-targets`, `cargo doc --no-deps`, formatting and diff checks pass without Rust
warnings. The original Kuopio SQLite is unchanged; no new saved city is needed.

`godot/tests/vehicle_ground_support_test.gd` loads all five real vehicle meshes and exercises the
production renderer plus native solver. Both headless and Xvfb/OpenGL runs pass **4,840 poses**
on mirrored uphill/downhill transitions, entry/exit, busy-core fallback and ownership handoff.
2,480 poses are tilted; minimum actual mesh-bottom contact clearance is 0.020000 m. The fixture
requires up to 0.4236 m origin lift above its centre surface, so it cannot pass with the earlier
centre-only solve. The rendered run also checks actual MultiMesh transform readback. The test
is included in `./run.sh --test`; headless mode checks cached uploaded poses, not dummy-renderer
GPU readback. Each model's contacts are its 8 distinct bottom corners; its 32 triangle corners
repeat them, and checking each once cut the headless run from 150 s to 47 s (`CODE-21`). These
are geometric regressions, not an exact replay of the screenshot's trip.

Matched unprofiled snapshot comparison uses the same 76-position mixed-access workload above, Rust
1.98.1, 24 Rayon workers and base `91af8afca4eb2e9a493ab3bc7f2025a2b87195d9` plus working-tree
changes, with builds and other engine/benchmark runs stopped during timing.

| Visible mixed access agents | Centre-only p50 / p90 (ms) | Footprint p50 / p90 (ms) |
| --- | --- | --- |
| 100 | 0.2339 / 0.2419 | 0.4144 / 0.5665 |
| 1,000 | 0.9373 / 0.9600 | 1.3178 / 1.7300 |
| 10,000 | 7.9435 / 8.0123 | 8.3231 / 10.6078 |

The added footprint queries increase CPU work and tail latency; parallel buffer filling keeps
this workload's snapshot median increase below 0.4 ms. This is not a claim of zero overhead.
The separate current Kuopio support-batch benchmark (all cars, default support bounds, 10 warmups,
100 samples, setup excluded) measures p50 / p90 **0.4985 / 0.7690**, **1.0178 / 1.2914** and
**5.8277 / 6.2374 ms** for 100/1,000/10,000 cars. It excludes GDScript and GPU work.

The rendered update benchmark includes production GDScript interpolation/cache work, native
support and MultiMesh buffer upload, using the real sedan over the synthetic transition rather
than CDT yards. Godot 4.7.2, Xvfb, OpenGL compatibility, llvmpipe; 10 warmups and 100 attempts.
At 100/1,000/10,000 all-access cars, p50 / p90 is **0.286 / 0.380**, **2.601 / 5.558** and
**15.872 / 17.957 ms**. Busy-core attempts (1/0/1) are excluded from these grounding timings and
reported separately; correctness tests exercise the supported-snapshot fallback. The 10,000-car
stress case consumes roughly a frame budget by itself, so these are not full-city FPS guarantees.
Ordinary lane cars skip footprint probes. No road-planning path changed; the earlier populated
locality result above is historical, not rerun for this rendering-only correction.

```bash
RAYON_NUM_THREADS=24 $ARTIFACTS/metrum-support-baseline-tests graded_yard_access_snapshot_benchmark --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 $TEST_BINARY graded_yard_access_snapshot_benchmark --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 $TEST_BINARY graded_yard_vehicle_support_batch_benchmark --ignored --nocapture --test-threads=1
RAYON_NUM_THREADS=24 xvfb-run -a godot --display-driver x11 --path godot --rendering-method gl_compatibility --script res://tests/vehicle_ground_support_test.gd -- --benchmark-vehicle-support
```

Deployed library SHA-256: `7e17c3d1fe490619bd2cf86a1c36cacf42b87b80391a0c493ba0344abee16d68`.

## Access Movement Audit Measurements (2026-09-12)

`AUDIT-01-A8/A9` consolidate the movement column constructor, route application and recovery
resets, and remove a redundant segment-selection loop. Selection already skips reached vertices;
the remaining movement code keeps the same direction, distance and completion arithmetic. The
new constructor exposes the same fifty columns without allocation and is inlined at dispatch.
Route application moves the existing path buffer. Local access still examines at most four
points, so its per-agent complexity remains O(1); no population-sized state is added.

The existing `agent_benchmark` access fixtures run one 0.016-second tick from a fresh legal
opposite-side car access state. Setup, graph/lane construction and allocation are outside the
measured closure. These fixtures concentrate all agents at the same building; they measure
movement dispatch/access work, not normal city density or whole-game frame rate. The unchanged
Criterion settings use one second of warmup, twenty samples and five seconds of measurement.
Three alternating release process pairs run for each worker setting, with no concurrent builds
or other benchmarks. The table reports the median of the three process medians.

| Workers | Agents | Egress before → after, ms | Ingress before → after, ms |
| --- | --- | --- | --- |
| 8 | 1,000 | 0.087666 → 0.078476 | 0.047699 → 0.046742 |
| 8 | 100,000 | 5.394964 → 4.505677 | 0.974405 → 0.892640 |
| 1 | 1,000 | 0.080095 → 0.066453 | 0.072790 → 0.062632 |
| 1 | 100,000 | 6.035963 → 4.730587 | 5.330591 → 4.437969 |

Run `BINARY --bench 'AgentSystem::tick_access/access_(egress|ingress)_car/(1000|100000)$'
--noplot` with `RAYON_NUM_THREADS=8` and `taskset -c 0,2,4,6,8,10,12,14`, or one worker on CPU 0.
Set `CRITERION_HOME` to a separate output directory for each process. Correctness is verified
separately by the 1,753-test release suite, including repeated vertices, exact corners,
zero/multi-segment steps, reverse traversal, watchdog and border-route recovery.

## Recommended Direction

If the system is being purged, the best direction is:

- keep the no-frontage-split graph architecture
- make entrances explicit
- make trips entrance-to-entrance
- accept a small, targeted SoA expansion for exact trip/access state
- cache access geometry once
- derive visibility from transit state instead of storing it separately
- remove `target_node` once the network leg is fully encoded by the trip plan and `current_path`
- remove all midpoint/node/curb heuristics from the hot path

That gives the project a stable base for later features like explicit doors, driveways, loading bays, parking, and richer pedestrian behavior without poisoning the road graph or breaking the 1M-agent design constraints.
