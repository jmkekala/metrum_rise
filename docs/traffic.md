# Metrum Rise - Traffic Movement

This document owns lane-bound vehicle movement behavior: car following, junction connector
traversal, lane changes, conservative overtaking, parking, render smoothing, and traffic debug
output.

It does not own:

- road surface / roadbed geometry; see [`roads.md`](roads.md)
- building entrance planning and exact attach / detach selection; see
  [`entrance_and_exit.md`](entrance_and_exit.md)
- vehicle models, sizes, lamps and the vehicle asset contract; see [`vehicles.md`](vehicles.md)
- stable constants tables and buffer formats; see [`reference.md`](reference.md)
- future public transport mode design; see `TRANSIT-*` rows in [`roadmap.md`](roadmap.md)

Implementation lives mainly in:

- `rust/economy/src/simulation/economy/agents/tick.rs`
- `rust/economy/src/simulation/economy/agents/data.rs`
- `rust/sim/src/simulation/network/lanes/vehicle_junctions.rs`
- `rust/game/src/nodes/sim/render/lane_pose.rs`
- `rust/game/src/nodes/sim/core/snapshot.rs`
- `rust/game/src/nodes/sim/render/agents.rs`
- `godot/scripts/renderers/agents.gd`
- `rust/sim/src/simulation/parking.rs` and `rust/sim/src/simulation/parking/`, see [Parking](#parking)

## Current Scope

### External vehicles

Only the player's vehicle and what stands with it on the road are external: the city's own vehicles are
agents. `AgentSystem::set_road_bodies` replaces them all. Give each
vehicle a distinct id (`u32::MAX` belongs to the player's own), a centre, unit XZ heading,
half dimensions in metres and speed in m/s. Drive mode publishes yaw to
`set_player_vehicle` or calls `clear_player_vehicle`, and gives what else stands on the
road to `set_player_scene`: a landed helicopter or parked car beside the one in use, the medics
and passengers on foot, and the way between the medics' vehicle and the patient. Nobody passes
a helicopter while it is flown or its medics work. The simulation thread reads the
latest value from a separate mailbox before its next frame. The inputs are absent on load. The cars on
their way past the vehicle are saved: such a pass outlives it by the way back into the lane, at its own
pace and with the other lane reserved, so a town saved just after the player left goes on the same.

The road R-tree selects nearby
edges. Projecting each rectangle onto the local lane tangent and normal catches
crosswise vehicles and leaves the centre free when the vehicle is far enough onto
the kerb. Traffic reads a sorted list of these spans. Work per body is an indexed
edge query plus the points on candidate lanes and turns. Sorting S spans takes
O(S log S). Lookup is O(log S + spans on that lane).

**Sirens.** A siren reaches 80 m ahead along its current road edge. A binary search
finds the start of the affected interval in each parallel or opposing lane. Cars ahead
slow to at most 4 m/s and move right. Opposing cars take half the offset and keep up to
three quarters of the speed limit. The travel lane reserves 1.1 m either side of a car
or 1.35 m beside a longer freight vehicle, plus a 0.1 m margin. No new lane changes
start in the corridor. The response moves at most 0.5 m/s sideways, including the
return after a siren passes or disappears. A siren that overtakes in the oncoming lane counts
the same way. The snapshot adds that offset along the
right normal. Approaches hold for an emergency vehicle behind or on a conflicting
approach within reach. For K affected bucket entries and R retained responses,
updates cost O((K + R) log(K + R)) plus the lane projections. Multiple sirens pick
the stronger response. These temporary offsets are keyed by runtime render id.

Of two vehicles that overlap, as after a join, the one whose middle is ahead goes first. A car
leaves its yard only where no body stands or arrives within 2.5 s (`join_clear`).

**Behind and past a body.** A car stops 4.5 m short of an external vehicle (`BODY_STAND_OFF_M`), from
where it can steer out. It passes at most 5 m/s faster than the vehicle drives (`PASS_GAIN_MS`) and
keeps that pace until it is back in its lane, so a pass needs a short free stretch rather than one for
the street's full speed. It moves across only by the metres it drives, over 6.5 m or 1.8 s of driving,
whichever is longer (`STEER_M`, `STEER_S`), and is drawn pointing where it steers (`road_slope`).

A pass is planned anew every tick and its reservation of the borrowed lane moves with the vehicle. If
the vehicle drives on so that the street, the lane's end or an oncoming car leaves no room, the car
gives up: one beside it falls back 5 m/s slower (`FALL_BACK_MS`), turns in behind it and opens its
usual distance over 6 s, and does not try again before. In the borrowed lane it brakes for what stands
there. Behind a vehicle that stopped right before it, it steers out of the tight space after 8 s.

It sets out only where it can be clear of the vehicle's side 0.7 m before the bumper (`steer_out`, from its
gap, the vehicle's width and place, and at least 2.5 m for a whole lane), and slowly enough for it. One that is
up against the bumper with the vehicle still in its way is behind it, not beside it, and goes back
(`TRAFFIC-61`): it used to count as beside, neither gave up nor got on, and closed both lanes for good. Beside
a vehicle that stands at the stop line there is no room to turn in before it: the car goes on over the junction
and turns in on the way (`turn_in`). Nobody enters the junction for a lane that a car passes a body through
within 6 m of its start (`CLEAR_MOUTH_M`). One case is left: a player who drives on while being passed and
stops beside the car, with somebody already in the other lane, holds the two nose to nose until driving on.

**Who goes first past a body (`TRAFFIC-59`).** The car that is out passing goes before everybody who
waits off the road to join it, and both sides read that from its reservation. Nobody joins the
borrowed lane within the reserved stretch (`RoadBodies::may_join`: a vehicle held at its lane point, one
at its lane point on its access leg, one at its mouth for its far lane; one already across the road goes
on). The stop lines of those who wait ([`TRAFFIC-45`](entrance_and_exit.md#joining-a-queued-lane-traffic-45-as-built))
do not hold it: in the borrowed lane it reads bodies only, and in its own a line stands at its rear until
it is by (`passer_before`), as for any body that is let through. Before a car sets out it is the other
way round: a stop line in the stretch keeps it behind the body. O(log passes) for each join asked, no
state saved.

### Service vehicles

A waste station (`jateasema`) has four garbage trucks and a depot (`katuvarikko`) four street sweepers, one for
each loading bay of its asset (`service_bays`, `TRAFFIC-58`).
They cost nothing, and what they do is part of the day (`SAVE-21`): they read nothing of what is drawn
or looked at, and are [saved](simulation.md#save-bytes-road-68-k16).

**Both kinds are carriers** (`TRAFFIC-61`, `rust/game/src/nodes/sim/core/service_rounds.rs`), the agents
that delivery lorries and [hearses](economy.md#cemeteries-econ-74) are. A garbage truck is a lorry and a
sweeper a van in every rule of the traffic, and no rule names one on the road but for a sweeper's pace and
the side it comes to a kerb from, below. One dispatcher says where each goes next.

A hospital's [ambulances](economy.md#the-ambulances) (`CIV-04`, `VEHICLE_AMBULANCE`), one a loading bay, are
vans in every rule too, but drive up to [1.4 times the limit](#car-following). They queue behind slower
cars, which do not make way for them yet (`TRAFFIC-69`). They are no part of this dispatcher: they fetch a patient
from its home as a hearse fetches a body, by the same open fetches (`simulation/economy/fetches.rs`), and use
the home's kerb stop and their own bay as it does.

- **Bays.** The station and the depot have four loading bays each: the depot's are in its garage, before the shut
  door, and two side by side in the yard's front corner. Each vehicle has one of its own, and a base loaded with
  fewer vehicles than its asset has bays has the others an hour later.
  At home it is no agent: it is drawn parked there, as a hearse is. A base whose bays no road reaches sends
  its vehicles out from its kerb.
- **The stop.** At any building but its base a vehicle uses the kerb stop beside the lane and never a yard
  or a dock (one condition in `plan_freight_from_building`), so nobody waits behind it or passes it. A truck
  empties the full and the spilled bins of that building, and those of the neighbours on that side of the
  street whose bins are brought to the kerb within 9 m of it. A trip of the helper takes 9 s, two trips a
  stop at most, and a spilled bin 3 s more.
- **Where a truck goes.** It sets out for bins that have been full for 8 hours (`LEFT_FULL_MIN`), so the player finds
  full ones too, or spilled for one. From a kerb it goes to the next building ahead with such bins on the
  same side of the same street, else, and from home, to the nearest in a straight line from where it stands,
  however long others have waited and spilled or not (`TRAFFIC-65`). The buildings within 512 m are looked at
  first, the whole city when none of them has such bins. What a station does not reach stays dirty; another
  station cures that. No truck sets out for the same building twice in a day. With 40 aboard, or no bins left, it drives home into its own bay and tips there for 14 s, then sets
  out again or stays.
- **When.** One event where each leg ends (`TripEvent::ServiceCheck`), and once a game hour for those at
  home, which is also when a new base gets its vehicles. Nothing polls. While the player drives a garbage
  truck, the city's leave the bins alone and drive home.
- **Where a sweeper goes.** Out from 21 to 6 alone (`SWEEP_FROM_H`, `SWEEP_TO_H`), as cars cannot pass one.
  It takes the street served longest ago of those with a building within 700 m of the depot, then the
  nearest, and drives to the farthest building along it, on that building's side of the road (`own_side`):
  what lies on its way is swept too, so every street of its route counts as served. It
  drives on from the kerb at once. A street is one direction of a road, known by where the middle of its
  kerb lane is; one served over seven days ago counts as never served, and a new one as served when it
  is built (`LaneSystem::take_new_streets`), so a depot takes the streets that were there before first. It takes only a building from which
  its route home ends an hour before the night does (`freight_way_m`, `SPARE_MIN`), and with none
  such among the first 8 streets it drives home.
- **A sweeper's pace** is 6 m/s at most on every road (`top_speed`), so others queue behind it. Two a depot
  left the streets dirtier than the old fleet had, whose sweepers were out day and night (a mean share of dirt of
  0.09 within 700 m of the depot). Four come near it, as measured below.
- **What they get done** (`TRAFFIC-58`, 2026-12-31). The served town, 400 people, days 13 to 26; a street is one
  direction of a road, and the 16 with a building within 700 m of the depot are counted:

  | | two sweepers | four |
  |---|---|---|
  | Mean dirt within 700 m of the depot | 0.43 | 0.16 |
  | Streets swept every night | 25 % | 88 % |
  | Streets never unswept two nights running | 100 % | 100 % |
  | Nights a street was swept, of all | 64 % | 99 % |
  | Unswept nights in a row, median and worst street | 1 and 1 | 0 and 1 |
  | Longest queue behind a sweeper | 3 cars | 4 cars |

  The benchmark cities with a station on a border road, days 11 to 20; "left" are homes whose garbage has lain for
  two days, as [happiness](happiness.md) counts them:

  | | two trucks | four | four, nearest first | two stations, four each | two stations, nearest first |
  |---|---|---|---|---|---|
  | 1,600 people: left within 1 km, and 1 to 2 km away | 18 %, 15 % | 0, 0 | 0, 0 | | |
  | 1,600 people: bins emptied a day | 74 | 112 | 110 | | |
  | 13,000 people: left within 1 km | 97 % | 94 % | 0 | 87 % | 0.2 % |
  | 13,000 people: left 1 to 2 km away | 97 % | 91 % | 72 % | 87 % | 70 % |
  | 13,000 people: left 3 to 5 km away | 96 % | 95 % | 99 % | 85 % | 79 % |
  | 13,000 people: bins emptied a day | 24 | 52 | 129 | 51 and 52 | 130 and 138 |

  Distances are from the first station; the second is 3.7 km from it. "Nearest first" is the rule since
  `TRAFFIC-65`; before it a truck went from its base to the bins that had waited longest anywhere, so in the large
  city it drove most of the day and emptied 13 bins, against 28 in the small one. Now it empties 32. One station
  keeps a town of 1,600 clean, and in a city of 13,000 the homes within 1 km of it; beyond that it reaches less the
  farther off they are, and each further station cleans its own surroundings. No vehicle stood over 240 s in any
  of these towns while the base worked.
- **What an edit takes away.** A vehicle whose base or next building is demolished, or that has lost its way,
  is at home again, as a hearse is; what it had aboard is gone.
- **Drawn** as their own models, or a box truck and a van without one, a truck with its beacon on at the
  bins and a sweeper wherever it is out. While the view is near a helper is drawn carrying them
  (`city_garbage.gd`); the truck neither waits for them nor leaves the emptying to them.
- **Cost.** A check is O(buildings of the chunks near), O(buildings) when none near has full bins, and one
  route plan; at most 8 buildings without a way are tried. A truck at home costs the same once an hour, O(buildings)
  while no bins wait. A sweeper's pick is O(n log n) in the buildings within 700 m and two route plans for
  each of at most 8 streets. On the road they cost what a lorry or a van does.
- **Dirt** is drawn, not simulated. Near the view the sweepers clean what their brushes touch. Swept ground
  is dirty again after 1,400 to 2,800 s of play, and a city with a depot is less dirty overall (0.55 instead
  of 0.8), never clean. A family is less happy when its own street has not been swept for three days
  ([dirty streets](happiness.md#the-causes), `CIV-10`), by the minutes kept here, never by what is drawn.

**The player in the way.** The city's cars, lorries and service vehicles alike stop 4.5 m behind the
player's standing vehicle, honk, and pass it as [above](#external-vehicles); behind one within 15 m of the end
of its street, which may be giving way, they honk 4 s later (`patience_at`).

### Shared lane occupancy contract (TRAFFIC-02)

All live lane acquisitions use `agents/lane_state.rs`: building egress and ingress rollback,
network entry, connector entry/exit, direct continuations, lane changes, road-edit reattachment,
building-origin recovery, and debug spawning. The shared writer validates the lane ID and travel
mode, finite nonnegative distance, and connector junction ownership before publishing lane,
edge, node, distance, and transit state together. Routing, access legality, and traffic claims
remain the responsibility of the requesting subsystem. Leaving a lane and clearing/replanning
a route remain separate operations.

The contract costs O(1) per acquisition and allocates nothing on success. It uses safe disjoint
field references, including at the existing parallel movement boundary; it adds no unsafe blocks.
A violated runtime invariant panics at the caller with agent/mode, previous occupancy, requested
lane and network revision. It does not silently change travel mode or relocate the agent.
`./run.sh --release` enables the existing crash diagnostics by default, so a rejected transition
is captured with its caller and the simulation flight recorder under `logs/` (see
[`debug.md`](debug.md)). This is a fail-fast invariant, including in release builds.
Save and load share the mode/owner checks. A rejected save retains the previous file through the
existing transactional replacement mechanism.

The `zoned-city-26-days.sqlite` investigation found 14 walkers assigned to vehicle lanes; lane 61
held five walkers ahead of nine cars. Their pedestrian destination plans and saved positions
confirm inconsistent runtime occupancy. Nearby road additions are a possible trigger, but the
original corrupting transition has not been reproduced. This contract refactor does not repair
that already-invalid snapshot or establish the historical root cause.

Performance acceptance (2026-10-14): matched unprofiled release executables, baseline
`abb37aa5` (SHA-256 `eabe4dc799995762e66b84552deb5865133b31fc19d59b8f5dee797da221136d`)
and the contract working tree (`11e08f2a3a59097cca794527c1741edbcbfa2451b6d8d0d53ba0f2678167c3a3`),
each run as `RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" <test> --exact
--ignored --nocapture --test-threads=1` in alternating order with nothing else running.

- `benchmark_lane_transitions` (five pairs): transition counts match in every scenario. At
  65,536 groups the median deltas are clear +1.3%, merge +1.6%, blocked +1.4%, cruise +2.9% and
  lateral −4.0% (at most +0.08 ms); smaller tiers stay within pair-to-pair noise.
- `benchmark_agent_tick_contract` (`PERF-06`, 25 pairs): work counts are identical. Medians at
  10k/30k: network 0.228→0.237/0.494→0.494 ms, egress 0.478→0.471/1.415→1.381 ms; ingress
  (0.230→0.265/0.443→0.361 ms) has overlapping interquartile ranges in both directions.
- `python3 tools/perf_contract.py --binary "$TEST_BINARY" --artifacts "$ARTIFACTS"` on both
  executables reports the same pre-existing `PERF-03`–`PERF-05` budget and scaling failures,
  with every non-timing field identical. Daily ticks are 6.98→6.62/34.45→34.56 ms
  (baseline) and 22.01→21.72/73.88→70.96 ms (fiscal stress) at 10k/30k.

The shared contract therefore adds no measurable cost beyond about 2% on transition-dominated
microbenchmarks and leaves simulation work unchanged.

Save format 58 stores one identity row per live lane: road edge, direction and local lane index,
or junction node plus incoming/outgoing road lanes. Current and planned agent references resolve
through these identities after graph compaction and lane rebuilds. Tombstoned lanes are excluded.
Loading rebuilds final visible-surface lane heights before restoring distances and references,
and validates each current lane against its owner and travel mode. A live session lifts lanes the
same way without waiting for the renderer: rebuilds only append lanes, so `LaneSystem` keeps a
watermark of lanes already on the visible surface, and `TransitNetwork::sync_new_lane_heights`
lifts the lanes past it at the start of every simulation frame and after each road mesh
precompute (O(new lane points); a frame with nothing pending returns at once). Before this, a lane
rebuilt outside a drawn road chunk, such as a crosswalk connector rebuilt by a building edit, kept
its flat build heights and so a shorter length until the next load, and a session continued
differently after save and reload. Pedestrian lanes remain active
through load, including final frontage legs with an exhausted graph-node path.
An empty network path can also be a pending immediate replan after demolition. With valid
node, edge and destination references, loading preserves its planned target and path cursor
even when retry time and failure count are zero. An agent in network transit at a valid node
stays there and replans from the node whatever its mode, as the running game does: a road edit
that rebuilds the junction lane a walker is crossing leaves it at the node with no edge (found in
`SIM-02-I` part 3, when loading sent such walkers straight into their destination). Delayed
retries retain their backoff. A load repairs only a row whose saved references it could not
restore: that agent goes on towards its home. A row the running game keeps loads as it stands,
however little it holds, so a loaded game cannot differ from the one that kept running
(`TRAFFIC-29`; the repair of bare rows had grown a guard for each state the game keeps, the last
`PARK-08`, a car in the slot a timed retry fires).

Version 57 saves recover sidewalk direction from the saved road/node and connector identity from
the saved junction, outgoing route and authoritative position (including the pedestrian offset).
Recovery only inspects that edge or junction's indexed lanes and rejects unmatched connector
poses. Equivalent matching route prefixes use stable lane order. New saves use explicit identities.
This work occurs only during save/load; current-lane pose sampling remains allocation-free O(log P)
in the lane's point count, and agent restoration uses local owner lookups rather than city-wide scans.

The current traffic model is intentionally local and deterministic. Cars are independent agents
travelling along lane centerlines with per-lane occupancy buckets used for local gap checks.
There is no global microscopic traffic assignment, signal timing, parking search, multi-car
negotiation, or stochastic driver personality model yet.

Supported live behavior:

- car following with simplified IDM
- road speed limits
- junction connector lanes with smooth cubic geometry
- curve-based junction turn speed caps
- acceleration and braking limits
- connector entry spacing so multiple cars can use a junction when safely separated
- planned same-edge lane changes for reaching the correct destination frontage lane
- conservative same-edge overtaking and return-to-cruise-lane behavior
- render-side position and rotation smoothing by stable car render ID
- `./run.sh --debug traffic` logging and visual traffic debug overlays

## Core State

Traffic state is stored in the agent SoA. The traffic-owned continuation fields are:

- `current_lane_id`: the lane currently governing longitudinal movement
- `lane_distance`: metres travelled along `current_lane_id`
- `speed`: current car speed in m/s
- `lane_change_from_lane_id`: source lane for an active S-curve lane change, or `u32::MAX`
- `lane_change_start_d`: lane distance where the active lane change started
- `lane_change_length_m`: longitudinal length of the active lane-change S-curve
- `overtake_blocked_time_s`: time spent held below free-flow speed by lane traffic
- `overtake_cooldown_s`: cooldown before another discretionary overtake / return lane change

Save format 75 preserves speed, `lane_change_*` and `overtake_*`: they affect occupied lanes,
arrival times and later transactions. Active lane-change origins are remapped through saved lane
identities. New benchmark agents may still start with inactive defaults.

## Lane Buckets

The buckets hold `(lane_distance, agent_index)` per lane, sorted by distance with an index
tiebreak. The tick keeps them across ticks: the end of each tick fills them from every live lane
agent on the shared pool (agents grouped by lane range in one pass over 4,096-agent chunks, then
each lane range fills, sorts and overlap-corrects its own lanes in agent order), appended agents
join at the next tick start, and swap-removes patch them in place (`SIM-02-K` part 4,
[simulation.md](simulation.md#sim-02-k-part-4--agent-tick-2026-10-20-first-commit)). A bucket is
sorted again after an overlap clamp, so the snapshot is always the function of the agents' state
that a rebuild gives. These buckets are the hot-path structure for:

- nearest-car-ahead gap lookup
- connector entry slot checks
- lane-change target gap checks
- post-movement overlap correction

The bucket fill reuses retained scratch buffers and allocates nothing per agent once they have
grown. This is required for the 1M-agent scale target; traffic logic must not allocate per agent
in the tick hot path.

Active lane-changing cars are inserted into their target lane bucket and, before movement, also
into their source lane bucket while the S-curve is still active. This lets cars in both lanes react
to the crossing car during the IDM speed pass. Post-movement overlap correction clamps the current
authoritative lane.

Removing the last agent also retires dirty lane occupancy before the
empty-agent tick returns (`AUDIT-01-A5`). Cleanup reuses the existing dirty-lane list and
buffers. Once these are empty, later empty ticks skip the occupancy rebuild. The separate
low-frequency frontage-delay cache continues its existing decay from live agent speeds. Its
once-a-simulated-second update notes each agent's lane in parallel, then sums each lane range's
cars in agent order on the pool, so the delays are bit-identical for any worker count
(`SIM-02-K` part 5).
Save format 75 preserves that smoothed delay and its fractional update clock, restoring lane
values through saved lane identities; see [frontage delay persistence](entrance_and_exit.md#exact-frontage-congestion-penalty-cache).

Claim preparation classifies each agent independently into the retained byte per agent
(`AUDIT-01-A4`, `AUDIT-01-A12`). Large collections use contiguous 4,096-agent Rayon batches; smaller collections
and single-worker execution use the same direct loop. Lane-change selection is shared with
movement (`AUDIT-01-A12`): it inspects the current edge's lanes and sorted local occupancy, with
O(D + log K) work for D local lanes and K occupants. The byte distinguishes ordinary parallel
movement, fixed lateral candidates and dynamic handoffs, so ordinary movement skips a second
lane-change decision. There are no per-agent allocations or additional per-agent buffers.

A lateral move that cannot reach another lane end or frontage handoff this tick reserves its
target in the existing per-lane array. Atomic minimum selects the lowest agent index independently
of worker scheduling; these cars then move in parallel. Dynamic handoffs execute afterward in
stable agent-index order and use the remaining unreserved lanes. A car on its way out of a lot,
not crossing a lane, is `Egress` (`PERF-33`): the parallel part runs its step when the step stays
off every lane (it neither reaches its lane point, nor starts or gives up a crossing, nor ends
with its wait to join at 30 s or more, when it may take or move a hold in its lane, `TRAFFIC-45`,
and a crossing test fails on the buckets alone), and otherwise leaves its row untouched and notes it in
the worker's list; the serial part runs those steps whole, merged with the dynamic handoffs in
agent-index order. Such a car is in no bucket and reads no other agent's row, so the part that
runs it changes nothing; the order of every claim is the one it had when every car egress was
dynamic. O(D log D) a tick for the D steps left to the serial part, no allocation past the
largest tick. Fixed lateral reservations
therefore have priority over connector/frontage arrivals for that tick. Reusing one's own
reservation is allowed, including entry followed by a frontage detach.

Each lane stores one owner index (`usize::MAX` when free), replacing the former boolean. On a
64-bit target this adds seven bytes per retained lane; reset remains O(L) in retained lanes, in
parallel 4,096-lane chunks from 65,536 lanes.
Connector choices retain their existing `stable_index` algorithm and seeds.

## Car Following

Cars use a simplified Intelligent Driver Model in `idm_new_speed()`:

- free-flow speed is the current road edge speed limit, or the connector turn speed in junctions
- gap is bumper-to-bumper distance to the next car in the lane bucket: the centre distance less
  both bodies' half lengths (`TRAFFIC-38`, below)
- the full approach-speed IDM term is not implemented yet because per-agent lead speed is not
  tracked, so following does not stop a fast car in time (`TRAFFIC-70`, below)

Current constants:

- `IDM_A_MAX = 6.0 m/s^2`
- `IDM_B = 6.0 m/s^2`
- `IDM_T_HEAD = 0.5 s`
- `IDM_S_MIN = 0.1 m`
- body lengths by class (`TRAFFIC-38`): `CAR_BODY_LENGTH_M = 4.5 m`, `VAN_BODY_LENGTH_M = 6.0 m`,
  `TRUCK_BODY_LENGTH_M = 8.0 m`, walkers `WALKER_BODY_LENGTH_M = 0.5 m`

**Body length in a lane (`TRAFFIC-38`, as built 2026-11-21).** An agent's lane distance is the
centre of its body (the drawn model's origin and a parking bay's centre are the body centre too).
Its class comes from two saved columns, so nothing new is stored or saved: a walker
(`transit_mode == MODE_WALK`) takes 0.5 m, a freight truck (`vehicle_type ==
VEHICLE_FREIGHT_DELIVERY`, whether loaded or not) the `truck` class's 8.0 m, a delivery van
(`VEHICLE_FREIGHT_VAN`) the `van` class's 6.0 m, and every other vehicle the `car` class's 4.5 m.
The `bus` (12.0 m) class has no simulated vehicle yet. A lane bucket entry is `(distance, agent,
half length)` (`LaneEntry`): the half length fills the padding of the old `(f32, usize)` pair, so
an entry stays 16 bytes and a test reads its neighbour's length from the entry it already loads.
`lane_body(transit_mode, vehicle_type)` is the one source; the fill and every patch write it, and
the test-build rebuild check compares it. A truck and trailer (`VEHICLE_FREIGHT_COMBINATION`, 25 m)
is the one class whose lane distance is not its centre, and the one whose tail is looked for across
a lane end: [`vehicles.md`](vehicles.md#truck-and-trailer-in-its-lane-traffic-50).

Every spacing is pairwise, the centre distance against both half lengths:

| Test | Two bodies are clear when their centres differ by at least |
| --- | --- |
| Following gap (`idm_gap_bucket`), the speed pass and lane-change choice | the gap is centre distance - both halves, floored at 0.1 m |
| Attach and entry slot (`lane_attach_slot_clear`, `lane_entry_slot_clear`): lane and connector entry, driveway and kerb attach, a connector head's exit, the gridlock check's waits | both halves + `IDM_S_MIN` |
| Lane-change gap (`lane_change_gap_clear`) | both halves + `IDM_S_MIN` + speed x `IDM_T_HEAD`; to a vehicle on a call behind at least 0.6 s of its full speed |
| Ring entry, arriving head (`ring_entry_blocker`) | the head's distance to its lane end is at most both halves + `IDM_S_MIN` + 20 km/h x `IDM_T_HEAD` |
| Overlap correction at the end of the tick | both halves + `IDM_S_MIN` (the rear body moves back); two walkers only behind one standing or held in its queue ([walkers](#walker-pace-passing-and-queueing-traffic-40)) |
| Overtaking pressure (`overtake_follow_gap`) | the bumper gap is under the car's own length + `IDM_S_MIN` + speed x `IDM_T_HEAD` + 8 m |

So a jammed car queue packs one car per 4.6 m, a truck takes 8.1 m, a car behind a truck stands
6.35 m from it, and walkers queue single file 0.6 m apart behind one standing still. The entering body is the one asking:
a truck needs 4.0 + 2.25 + 0.1 m of free lane ahead of the entry point to enter behind a car.
Hot-path cost: none in memory (the entry size is unchanged, no new agent column) and one byte
read per car in the speed pass (`vehicle_type`, at the pass's own index); the fill reads
`transit_mode` and `vehicle_type` at the index whose distance it already reads. Every lookup stays
O(log bucket), no allocation. A city saved with denser queues settles on its first tick: the
overlap correction pushes each rear car back to the new spacing, clamped at the lane start
(`traffic38_loaded_jam_at_old_spacing_settles_on_its_lane`).

After IDM proposes a target speed, `limit_speed_change()` clamps the change by acceleration and
comfortable braking. This prevents cars from snapping instantly between stopped and free-flow
speed.

**No closing speed (`TRAFFIC-70`, open).** A car that comes up fast to a standing one brakes too late: it
reaches the bumper still moving, and the overlap correction at the end of the tick holds it there. Where
one tick's step is longer than the two bodies, it drives through. Measured 2026-12-31 on a hand-built
500 m lane, not in a town: at 1x a van arrives at 9 m/s on a limit of 50 km/h and at 17 on 80, and
drives through at 32x on 80 and at 16x and 32x on 120. A car that changes lanes right before one that drives at the
limit is driven through as well, on limits from 80 up: 174 of 2,520 starts (limits 50, 80 and 120, seven
game speeds, 120 distances). A vehicle on a call does neither (next).

**A vehicle on a call (`CIV-04`).** `on_call` names the vehicle types that drive up to 1.4 times a road's
limit (`ON_CALL_SPEED_FACTOR`), now the city's ambulances, which are agents only while they are out.
`lane_speed_limit` applies it on a road, never on a connector or a roundabout's ring. It follows, brakes
and gives way as every car, with these consequences, each one comparison of the type for any other
vehicle and nothing stored:

- its step in a tick is at most its gap to the vehicle ahead in its lane, so it stops behind a standing
  one at every game speed. It may still arrive fast and stop short, as cars do;
- a car changes into its lane before it only with 0.6 s of its full speed between them
  (`on_call_gap_m`): more than the longest tick, as the changing car is seen a tick later. This is the
  ordinary safe gap to a faster vehicle behind, not making way for a siren (`TRAFFIC-69`);
- where a vehicle's speed cannot be read, the most it may drive counts: at the crossing of a lane into
  a yard, and for the oncoming lane of a pass round a body;
- in a lane's congestion it counts at the limit at most, so it hides no queue.

A pass round a body it drives at the ordinary pace, and routes and trip estimates stay at the limit. A
town without such a vehicle runs bit for bit as before: 15,204 hourly states of 24 town tests and a day of
2,000 residents with its saves, before and after (2026-12-31).

The speed pass writes each result directly to that agent's SoA slot (`AUDIT-01-A7`). This is
independent because the shared lane snapshot contains distances and the current IDM model reads
no other agent's speed. The duplicate speed array and its final serial copy are removed. Non-car
and inactive agents retain their current speed while their existing traffic-timer rules run.

A car in the network with no lane does not move, so its speed is 0 until it enters a lane
(`TRAFFIC-33`, 2026-11-10): one standing at a node (dropped off a connector by a road edit, or past
the end of its path), held for its attach slot (`ACCESS_LANE_ATTACH_PENDING`), frozen for its
parking leg's recovery, or off the network. Before, the pass took it for a car with a free road
and accelerated it towards the road's limit while it stood (the `TRAFFIC-31` dump's car read
13.89 m/s in the junction). Nothing drew or moved it by that speed: poses come from the lane, lane
buckets and the gridlock check hold only cars on lanes, and an attach or a lane entry sets the
speed itself. What changes is the speed a car enters its first lane with: a lane entry from a node
seeds the road's limit only when the car stands at 0, as it now always does, where it kept the
speed the pass had built up meanwhile. The inspector and the traffic labels show 0. O(1) per
agent in the existing pass, one branch.

If a car is approaching a blocked connector or a required lane change whose target gap is blocked,
the speed pass computes a braking speed for the remaining distance. This makes the car slow before
the conflict instead of teleporting or stopping only at the exact handoff point.

### Walker pace, passing and queueing (`TRAFFIC-40`)

**As built (Veeti Reis's branch, ported onto `dev` 2026-11-22).** Code:
`simulation/economy/agents/walker_gait.rs` (the pace and the walker's own speed),
`walker_crowd.rs` (passing), `tick/movement/network.rs` (`walker_network_speed`),
`tick/movement/access_state.rs` (`step_along_access_path`), the overlap correction in
`tick/lane_buckets/occupancy.rs`.

- **Pace.** Each walker walks at its own pace, `1 ± 0.18` of the shared speed (`PACE_SPREAD`),
  the sum of two uniform draws from its saved `schedule_seed`, so most keep near the mean: on a
  foot lane, a crossing, a building's access path, the walk to a sidewalk and the walk from a
  car to the doors (`PARK-35`) alike it walks `AGENT_WALK_SPEED_MS` (4 m/s) times the pace,
  3.3 to 4.7 m/s (`walker_gait::walker_speed`). Trips, the parking choice and the walk-limit
  quotes are planned at `AGENT_WALK_SPEED_MS`, the mean. No agent column and no save change:
  the pace is a pure function of a saved seed.
- **Passing.** A walker with a slower walker less than 3 m ahead on its foot lane overtakes it
  when the walkway beside it is clear: no walker on the opposing foot lane of the same walkway
  (`LaneSystem::opposing_foot_lane`, the other direction's lane of the same `lane_idx`) from 1 m
  behind the overtaker to 4 m ahead of the one overtaken, and no second walker within 0.8 m of the
  slower one (two abreast fill the walkway). Otherwise it follows at the slower walker's pace. The
  rule reads only the tick's lane buckets and the seeds, never another walker's live state, so it
  is the same under any worker count.
- **Queueing.** Moving walkers pass through each other's lane distance. The overlap correction
  spaces two walkers (both half lengths and `IDM_S_MIN`, 0.6 m) only when the one ahead stands
  (speed under `WALKER_STANDING_MS`, 0.05 m/s) or was itself moved back by the same pass: a held
  walker's speed is still the step it took before the hold, so without the second condition only
  the first walker of a queue was held and the rest walked into the standing one's body
  (`walkers_queue_behind_one_standing_and_walk_through_moving_ones`). A walker's `speed` column
  holds the speed it walked this tick, 0 until it steps, so a walker held anywhere (a lane end, an
  entry slot) is standing to the walkers behind it.
- **Claims.** A walker's claim reach this tick is its pace speed, an upper bound of its step.
- **Cost.** Per walker on a foot lane and tick: one binary search in its bucket; with a slower
  walker within 3 m ahead, the opposing lane's lookup (a hash lookup and a scan of the edge's
  lanes) and one more binary search. The fill reads one more column per bucket pair. No
  allocation, no new spatial structure, the movement pass's existing Rayon split. Not timed at
  the port: the agent tick's movement and fill rows are timed at the landing.
- **Proof (2026-11-22, release test binary of the port).** `tools/sim02_gate.py envelope
  determinism`: PASS, determinism identical (repeat, 1 and 3 threads, reload). Against `dev`'s
  records the four envelope runs differ from day 4, as each walker's own pace moves arrival,
  shopping and work times: no household or home lost (households plus vacant homes equal in every
  run), no reference violation, nobody unhoused, no trip failure; 30k baseline out-of-stock rate
  0.0782 to 0.0790, net income per resident and day 11.62 to 11.62 (rebased on `PARK-34`'s
  records); 10k baseline one bankruptcy
  in 14 days where `dev` has none, employment 0.684 to 0.682; one note, the fiscal-stress 10k
  final employment (0.0191, band to 0.0188), a metric `dev`'s own run notes too. The
  `TRAFFIC-38` flow check (15 fresh days, days 7-18, before the rebase): walked trips mean 329 to 335 s at 30k and
  245 to 237 s at 10k, medians unchanged, no walker standing an hour, walkers en route 4,215 to
  4,234 and 1,235 to 1,283. Unit tests: `walker_crowd` and `walker_gait` (passing, following,
  sides, smoothness, pace range), `tests/walker_crowds.rs` (a sidewalk pass, a held pass while
  someone comes the other way), `walkers_queue_behind_one_standing_and_walk_through_moving_ones`.

### Cycling (`ROAD-153`)

A cyclist is a walker with a bicycle or an e-scooter: its trip is planned, routed, charged and saved
as a walk, on the same foot lanes ([split paths](roads.md#walking-and-cycling-paths-road-153)). One
rule holds for both vehicles. Code: `agents/cycling.rs`.

- **When.** A trip on foot under 500 m is walked. From 500 m on, whoever has a bicycle or an e-scooter
  rides it, however far and with or without cycling halves. The length is the planned walk's, door
  to door, and the choice is made once, as the resident sets off, in constant time (`takes_bicycle`).
  The walks to and from a car are walked. Who gives up a trip on the way goes home as it set out, and
  someone who shops rides too, bag or no bag.
- **Who.** By their seed 22 % of the residents have an e-scooter as adults and nothing before or after; of
  the others two adults in three, half of the children and a third of the elders have a bicycle. A
  student at a university, in the child group until 22, counts as an adult here (`rider_group`).
- **Speed.** 1.5 times the walking speed on a plain sidewalk (6 m/s) and 2 times on a cycling half
  (8 m/s), each resident within 4.5 % of it; walking pace over crossings, round junction corners and
  between the lane and a door. On a plain sidewalk they pass the walkers by the walkers' own rules
  for overtaking. The drawn sides use the same paces as the step.
- **The plan (`ROAD-154`).** Whoever goes to work or school on foot sets off by what its own way takes
  it: sidewalks and paths at its riding or walking speed, crossings, junction corners and the ways to
  the doors at its walking speed (`FootTrip::seconds`). The route query that prices the way adds up
  both lengths beside its cost, so there is no second search. A road's crossing length at each of its
  ends is the mean over its walking lanes there and the roads they lead to, taken from the built
  lanes and never saved (`RegionGraph::foot_metres`). Every sidewalk counts as a plain one: a rider on
  cycling halves is there earlier. The plan counts no wait behind slower walkers.
  The choice between car and foot, the job, school, shop and service searches, shopping's leg deadline
  and the land's accessibility keep the walk's price, so the lower bounds of the searches, which use
  the walking speed, hold.
  In the populated 10,000 city over one day with schools (2026-12-28), the median commuter from a home
  without a car, against the minute it is due and with the share that is late:

  | On foot | before | after |
  |---|---|---|
  | workers, walked, under 500 m | 6 early, 19 % | 10 early, 0.1 % |
  | workers, walked, from 500 m | 6 early, 35 % | 8 early, 6 % |
  | workers, ridden | 56 early, 0 % | 7 early, 11 % |
  | pupils, walked, under 500 m | 1 late, 54 % | 3 early, 9 % |
  | pupils, walked, from 500 m | 5 late, 91 % | 2 late, 62 % |
  | pupils, ridden | 54 early, 2 % | 4 late, 75 % |

  Pupils have no spare minutes in their plan, so what it misses shows: from 500 m their metres take a
  median of 4 s more than planned, and riding pupils spend a median of 9 s behind slower walkers.
  Route searches of that day: 44,387 before and 44,325 after, 3.5 a trip on foot in both.
- **Place.** On a cycling half cyclists are drawn on it, to the right of its middle, and walkers on the
  other half. Each minds only its own kind there. The shift eases in and out over the ends of
  the lane. A cyclist counts a sidewalk without cycling as 30 m longer when it picks the side of a road.
- **Not done.** Mode choice and the route are the walk's: a cycle path draws no trip from the car and
  no longer way round. A cyclist standing still stays on the saddle. Bicycles and scooters go
  indoors with their riders: none is left parked.
- **Save.** Bit 2 of a resident's saved `transit_mode` says it is cycling; older saves have none.

### One walking code path and the walking speed (`TRAFFIC-41`, `TRAFFIC-42`)

**The clock.** Speeds are metres per real second at 1x, and one game minute is one real second
(`operational_clock.seconds_per_day = 1440`; the frame's `dt` moves the agents and advances the
clock alike). The calendar therefore runs 60 times faster than what the eye sees:

| Speed | Per game hour | Per game day |
| --- | --- | --- |
| A walker at 4 m/s | 240 m | 5.8 km |
| A walker at 1.4 m/s (5 km/h) | 84 m | 2.0 km |
| A car at 50 km/h | 833 m | 20 km |

Route costs, quotes, the car's mode overhead (`CAR_MODE_CHOICE_OVERHEAD_S`, 180 s) and the
parking walk limit are real seconds; work windows, consumption, wages, restock checks and trip
checks are game time. Schedules convert an estimate with the day's length.

**The owner's decision (2026-11-22).** Walking is not slowed down: one mean walking speed,
4 m/s, on lanes, off them and in every plan, as a gameplay speed. Walking the lanes at the
1.4 m/s that trips were planned at had failed the gate (the growth scenarios' households ran out
of food, 85 and 435 empty household days where none is allowed; 30k out-of-stock rate 0.079 to
0.129).

**The unified code (2026-11-22, behaviour-preserving).**
- A walker's own speed is decided in `walker_gait.rs`: `walker_speed`, the mean times the
  walker's pace. Six places computed such a product themselves (the lane step, the lane claim,
  access egress and ingress, the walk to a sidewalk twice), over two means.
- An off-lane step is decided in `step_along_access_path` (`tick/movement/access_state.rs`): a
  vehicle at the driveway speed, a carrier on its dock's route at the yard speed, a walker at
  its own speed, along the polyline. Access egress, access ingress and the walk to a sidewalk
  call it; the family stepping out of its car and the drop-off arrival walk through access
  egress.
- Walking is planned at one constant: `WALK_CONNECTOR_COST_SPEED_MS`, a second copy of
  `AGENT_WALK_SPEED_MS` for crossings, is gone.
- Two steppers remain on purpose. A lane step moves along a lane with buckets, passing, claims
  and detach points; an off-lane step follows a private polyline with no neighbours. They share
  the speed function and nothing else.
- Proof against the release test binary of `dev` `41ba56490`: `tools/sim02_gate.py envelope
  determinism` passes with every day record of the four cities and the determinism record
  equal; `vehicle_products_on_a_prepared_city` at 10k and 30k gives the same 2,400 hashes a
  city (each covers the walker rows: transform, walk phase and look).

**The speed (2026-11-22).** Three constants changed, each its own commit:

| Constant | Before | Now | Why |
| --- | --- | --- | --- |
| `AGENT_WALK_SPEED_MS` | 1.4 m/s off the lanes and in plans, 4 m/s on lanes (`AGENT_SIDEWALK_SPEED_MS`) | 4 m/s everywhere | The owner's decision; one constant |
| `CAR_MODE_CHOICE_OVERHEAD_S` (`TRAFFIC-43`) | 180 s | 35 s | Sized for the walk-or-drive boundary, see below |
| `AGENT_DRIVEWAY_SPEED_MS` (`TRAFFIC-43`) | 3 m/s | 5 m/s | A car off the lanes is not slower than the fastest walker's 4.72 m/s; under a junction connector's 6 m/s |

`FREIGHT_YARD_SPEED_MS` (3 m/s) is new: a freight carrier on its dock's route, in and out,
keeps the old speed, because it backs the whole route out and 5 m/s would read as 18 km/h in
reverse. No plan prices a dock's route, so nothing is planned at one speed and driven at
another. A carrier driving to a door, and any vehicle joining its lane, takes the driveway speed.

*The walk-or-drive boundary.* A trip walks when the walk takes no longer than the car plus the
overhead. With `D` the car's drive and manoeuvre seconds, it drives once its walk exceeds the
car trip's own walking legs by `v * (D + overhead)` metres, `v` the planned walking speed:

| `D` | 1.4 m/s and 180 s (before) | 4 m/s and 180 s | 4 m/s and 35 s (now) |
| --- | --- | --- | --- |
| 45 s | 315 m | 900 m | 320 m |
| 70 s | 350 m | 1,000 m | 420 m |
| 120 s | 420 m | 1,200 m | 620 m |

With 180 s kept, four trips in five were made on foot at 30k (departures that drove 40.9 % to
16.1 %) and 52 parking fixtures stopped driving. At 35 s the boundary of a short drive is where
it was; it grows by 4 m for each second of drive where it grew by 1.4 m, because walking is now
planned only 3.5 times slower than a car drives.

*Measured* (fresh cities, release test binary of the three commits, against `dev` `dbbec3ee9`):

| | `dev` | Now |
| --- | --- | --- |
| `sim02_gate.py envelope determinism` | passes | passes, no note |
| Out-of-stock rate, 10k / 30k baseline | 0.0989 / 0.0790 | 0.0995 / 0.0788 |
| Employed on the last day, 10k / 30k | 7,833 / 21,341 | 7,849 / 21,353 |
| Net income a resident and day, 10k / 30k | 11.44 / 11.62 | 11.51 / 11.62 |
| Bankruptcies in 14 days, 10k / 30k / stress 10k / stress 30k | 2 / 0 / 1,622 / 4,239 | 2 / 0 / 1,620 / 4,224 |
| Trip failures | 0 | 0 |
| 30k, days 7-18: trips a day on foot / by car | 26,065 / 23,508 | 31,240 / 18,341 |
| Departures that drove | 40.9 % | 31.6 % |
| Departures that walked because walking was quicker / the car was away / parking was full | 33.1 / 15.8 / 3.9 % | 45.9 / 11.8 / 4.9 % |
| Walkers / cars / trucks on the road, day mean | 4,275 / 3,380 / 967 | 4,214 / 3,133 / 961 |
| Walker trips under way older than 4 h / 12 h / a day | 1,635 / 391 / 34 | 1,607 / 390 / 63 |
| Mean trip on foot to work / home / elsewhere | 157 / 213 / 403 s | 128 / 183 / 366 s |
| Walkers / cars / trucks standing an hour, day mean | 0 / 3.9 / 89 | 0 / 10.6 / 95 |
| Leg cycles a second at 1x, sidewalk / access path | 3.18 / 1.11 | 3.18 / 3.18 |
| Leg cycles a metre at 4x (the per-tick cap binds), sidewalk / access path | 0.26 / 0.72 | 0.26 / 0.26 |

- Every envelope record differs from day 4, as arrival, shopping and work times move. Homes
  and households are kept: households plus vacant homes are equal on every day but the days a
  household is unhoused at midnight (30k baseline: three on day 4, one on days 6 and 8; 30k
  fiscal stress: one on day 4; none later, see `ECON-31`) and day 4's arrivals under way. No
  household leaves, money is conserved (largest residual 0.39).
- Driving fell by nine points where the 35 s were meant to keep it. By the table above the
  boundary of a longer drive lies farther out than before (not measured trip by trip). A lower
  overhead moves the share back; the owner's to weigh against the road load (cars on the road
  3,380 to 3,133).
- The gait rows are `walker_gait_on_a_prepared_city` (30k from 07:30, 1,800 frames): the walk
  phase follows the distance walked at 0.8 cycles a metre of the walker's size, so one speed
  gives one leg rate, on a driveway as on a sidewalk; at 1x 99.6 % of access-path frames and
  99.98 % of sidewalk frames advance at that rate (the rest are frames in which the stored
  position stepped onto the next lane).
- The growth scenarios pass. Tests re-derived, not relaxed: the walking metric's pinned bits
  (only the `FOOT` profile differs, checked profile by profile), the family arrival's mid-walk
  save point (taken from the walk's own length), the same-edge car trip tests (they now assert
  the drive).

**`TRAFFIC-42`.** A resident evicted at home is settled with no building and, when its household
is rehoused, enters the new home through the access step
(`relocate_household_member_home`). That resume kept the journey start of the resident's last
real trip, so its arrival was charged days on the road (the happiness charge, the trip check
cadence, the audit's trip time: 8,981 s for an arrival at 30k). The resume now starts the
journey, and the lane-entry audit no longer counts the settling as a trip. The audit also files
trips by how they were made (on foot or by car) and where they ended: its older `walked` and
`drove` kinds read `has_car`, which says whether a resident may use the household's car.

## Road Speeds

The current urban road presets use `50 km/h`, stored as:

- `DEFAULT_URBAN_ROAD_SPEED_MS = 13.89 m/s`

The simulation stores speeds in m/s. `KMH_TO_MPS = 1 / 3.6`.

Normal road bends do not currently receive a curvature speed cap. A car on a curved road lane
keeps the road speed limit unless traffic or upcoming connector / lane-change constraints slow it.

### Route cost (`TRAFFIC-46`)

An edge's free-flow route cost (`Edge::base_cost`, `CostCalculator::calculate_costs`) is its 3D
length over its speed limit (at least `MIN_ROUTE_SPEED_MS`), in seconds; walking prices the same
length at `AGENT_WALK_SPEED_MS` (`CostCalculator::walk_cost_s`). Grade adds nothing: no vehicle or
walker moves slower on a slope, so a grade term would make the router avoid hills for time nobody
loses. Before `TRAFFIC-46` (2026-11-29) the whole edge's time was multiplied by
1 + (5 x its steepest segment's slope)^2 above a 10 % slope (x1.56 at 15 %, x2 at 20 %, x3.25 at
30 %), and walking inherited it; on the Kuopio reference city a 15 m ramp added 53 s to a
1,174 m road. The congestion metric (`TRAFFIC-17`) and every quote, sweep and flow field build on
this cost, so they lost the term with it.

A save stores each edge's cost. Save format 134 marks costs without the term; a format-133 or
older save loads with every live edge's cost recomputed from its geometry and speed limit
(`network::reprice_edges`, O(edges + geometry points), once at load) and without its saved
workplace commute quotes, which were priced on the old costs and are rebuilt on demand. A
format-134 save loads its costs as saved, so a game saved and loaded on this build continues
as it would have.

**Round S1 record (2026-11-29, branch `traffic-46`, against `dev` c045c7d1a).** Every grep hit
for a grade in routing was this one function: CCH weights, walk costs, flow fields, freight
quotes and the congestion metric all read `base_cost`; the road tool's slope and cost chips and
the 1:3 grade rule are placement, not routing. Freshly run:
- The recorded baselines did not change. The populated test cities (envelope, determinism,
  economy contract, K22, `PERF-07`) lie on flat terrain, so no edge was penalised: the
  `SIM-02` envelope's 14 day records of all four workloads (baseline and fiscal, 10k and 30k)
  are identical to `dev`'s, with the same 8 band notes as `dev`; the `PERF-07` cities' day-13
  records are identical (16,115 households, 32,349 residents, 21,980 employed). No digest or
  fingerprint was re-recorded. Three unit tests asserted the penalty and now assert the plain
  cost (a 30 % edge costs exactly length over speed; the router takes a short steep road over
  a longer flat one; a node edit on a 20 % edge prices 10.198 s, not 20.396 s).
- Determinism on the branch build: no difference on reload, repeat, 1 and 3 threads
  (`sim02_gate.py determinism`, 10k, 64 hours).
- A hilly city, static: on the 2026-11-15 Kuopio save (194 edges, 129 of them penalised, up to
  x3.72; a pre-grid save the game no longer loads, so its saved graph was routed by the
  analysis probe, not replayed), 410 of 890 car commutes and 71 of 257 shipments change route;
  the mean network leg shortens from 1,942 to 1,845 m (commutes) and 1,784 to 1,698 m
  (shipments), and its flat travel time from 86.8 to 81.4 s and 66.0 to 63.4 s.

Level L timing (`./run.sh --timing --level L`, P-cores, 8 workers, `$ARTIFACTS/art-timing`, one
rerun of the noisy 1x day and the two control rows the cache lacked):

| Row | Target | Branch | Control |
| --- | --- | --- | --- |
| 30k 32x C B B C, worst unpreempted / p99.9 ms | 8 / 8 | 8.38, 7.87 / 7.90, 7.65 | 7.73, 7.63 / 8.40, 8.25 |
| 30k 32x mean / agent ms | level | 4.013 / 1.871 | 4.025 / 1.872 |
| 30k 1x day, worst unpreempted / p99.9 ms | 8 / 8 | 4.59, 4.82 / 3.97, 4.34 | 6.23 / 3.95 |
| 30k 1x mean / agent ms | level | 1.579 / 0.973 | 1.589 / 0.973 |
| K22 30k click-to-ack / commit ms | reported | 7.86 / 7.83 | 7.53 / 7.49 |
| Economy contract, hour mean ms (10k / 30k) | limits | pass, 0.8 / 3.1 | pass, 0.8 / 3.1 |

Every comparison is level (30k 1x worst unpreempted better). The 30k 32x tier misses on both
sides: the control fails both runs on p99.9, and one branch run reads an 8.38 ms unpreempted
agent frame (day 12 minute 1307, agent 4.6 ms) while the other passes. With the same city and
bit-identical simulation work, that frame is run spread, not this change; the miss is attributed
to `dev`'s 32x tier and stays a miss.

## Junction Connectors

Vehicle junction movement uses explicit connector lanes generated in
`network/lanes/vehicle_junctions.rs`.

For every allowed inbound-to-outbound vehicle lane pair at a node, the lane system creates a
connection lane. A pair is allowed by the node's whitelist when it has user vehicle connections,
else by the [default junction lane use](roads.md#default-junction-lane-use-road-94) (`ROAD-94`):
one connector per pair the approach lane's movement share and the target fan allow, not every
pair. Each connector has:

- `edge_id = usize::MAX`
- `lane_type = LaneType::Vehicle`
- `node_id = junction node`
- `next_lanes = [target road lane]`
- geometry from the inbound lane's end to the outbound lane's start, as below
- samples at most `1 m` apart along the path and at most `0.15 rad` apart along an arc

**Lane ends come from the roadbed's mouth frames (`TRAFFIC-12`).** Every vehicle lane ends at a
node on its arm's `MouthFrame` (`roadbed/walkways.rs`): the arm's cross-section line at the edge's
clip there (`start_clip` / `end_clip`, the station every system that maps edge stations to lanes
reads), built from the arm's own knots exactly as the junction layout collects them
(`NodeArms::single`, `ArmInput::section_line`). The graph sets the clip to the layout's mouth
station at a bend or junction, where the node piece ends and the span begins (rounded to `f32`, so
a lane end lies within a micrometre of the mouth row), and to zero at a terminal, a pass-through
node and a node whose layout fails. A lane's end point is its lateral offset on that line (the
lane's offset, centred on one-way and uneven roads by `Edge::lane_group_offset`, `ROAD-100` in
`roads.md`), at the centreline height there; the lane polyline ends exactly on it (`LaneEnd::Mouth`), keeping only
the points more than `1 mm` beyond the station, since the roadbed profile puts a knot at every
mouth station that would otherwise stay as a zero-length end piece. The connector leaves and joins
along the frame's direction, square to the line, and never reads a lane polyline's end piece:
those pieces were zero-length, millimetres long or reversed at mouths and sharp bends, and a
zero-length one sent the old connector off along `+x`. Building a frame is `O(edge points)`, once
per edge end in the lane rebuild and once per incident edge end in the connector builder.

**Curve.** One construction that always exists (`vehicle_junctions/turn.rs`, `VehicleTurn`), of
straights and circular arcs only, so the heading is continuous and the curvature piecewise constant:

- **Tangent arc**, where the entry direction and the exit direction meet ahead of both ends: a
  straight along the entry, one arc and a straight along the exit, a fillet of the two tangent
  lines. Its radius is the largest that fits between the ends, reduced by bisection (24 halvings)
  until the arc keeps half a lane from every kerb corner of the layout (the fitted carriageway-edge
  circles of its concave sectors): at a right-angle kerb-lane turn that is the arc concentric with
  the kerb, and a large fillet no longer cuts a skewed junction's obtuse corner. The longer lead
  keeps its straight. The arc never reaches past the tangent lines' intersection, so it neither
  overshoots nor counter-steers. Construction and kerb bound from Veeti's road-chain branch
  (`1ae3b22f`).
- **Biarc** otherwise: straight on, a lateral shift, directions that meet behind an end, a U-turn,
  or a tangent arc that no radius keeps off the kerbs (none on the swept maps). Two arcs with a
  common tangent at their joint; the joint is the equal-tangent choice: both ends' tangent lines
  are cut at the same distance `d > 0`, the joint is the midpoint of the two cut points and its
  tangent runs between them. `d` exists for every pair of ends except parallel directions with the
  exit level with or behind the entry, which no junction produces; coincident ends (a user
  connection through a degree-two node) give a zero-length connector.

There is no cubic and no fallback; the old junction-span cubic, whose handles (`0.55` of the
footprint span) overshot short turns, is gone. Building a connector is `O(c)` for `c` kerb corners at
the node, `O(24 c)` when the radius is reduced, only on a lane rebuild, and allocates nothing but
its polyline.

**Check.** Each connector is checked once per lane rebuild against the node's kerb corners
(`NodeWalkways::collect_with_kerbs`, from the same layout as the walkways): the
smallest distance from a corner's centre to the connector's straights and arcs, less the corner's
radius, must not be negative (`O(c)`). A violation is logged on the `traffic` debug channel with the
node and both lane ids and is counted by the save sweep; nothing clamps or repairs the curve.

Acceptance record (`TRAFFIC-12`, 2026-10-31; commands and results; the artifact folders stay
local):

- Save sweep: `junction_connector_save_sweep` (ignored; `METRUM_SWEEP_SAVE=<save> $TEST_BINARY
  nodes::sim::core::tests::junction_connector_sweep --ignored --nocapture`, optional
  `METRUM_SWEEP_OUT=<file>` for one line per failing connector and the node layouts) loads a save,
  whose load rebuilds every lane, and measures every vehicle connector at every node with
  `lanes::trajectory_tests::measure_connectors`: the farthest probe (every `0.25 m`) outside the
  compiled carriageway, a step heading against the chord (against both lane directions in turns
  sharper than a right angle, whose exit heads against the chord), a counter-steer where the arm
  directions meet ahead of both ends (beyond `1 mrad` and the f32 resolution of the two steps: the
  demo save lies `8.5 km` from the origin, where f32 rounds points by `0.5 mm`), and a kink (a turn
  over `0.2 rad` between steps or against a lane's end piece); and every lane end against its mouth
  frame. `dev` against the fix (failing connectors, then outside / backward / counter-steer / kinks):

  | Map | `dev` | Fix |
  | --- | --- | --- |
  | Demo save copy (39 nodes) | 117 of 156: 44 (max 4.75 m) / 31 / 89 / 103 | 0 of 161 |
  | Kuopio reference save (80 nodes) | 335 of 440: 80 (max 5.65 m) / 65 / 206 / 288 | 0 of 440 |
  | Saved 100k city (2,220 nodes) | 8,282 of 24,834: 0 / 0 / 8,272 / 8,282 | 0 of 24,834 |

  Causes on `dev` (first match): a lane end piece under `3.2 mm`, so the builder used `+x` as its
  direction (82 demo, 179 Kuopio; the knot the profile puts at every mouth station, cut on exactly);
  an end piece off its arm by more than `0.05 rad` (4 demo); a lane end more than `1 cm` off its mouth
  line, the trim by 3D lane length on curved and sloped arms (14 demo, 62 Kuopio; up to `0.71 m`);
  and the junction-span cubic with good lane ends (17 demo, 94 Kuopio, every failure of the 100k city:
  its right turns counter-steer and kink by `0.24 rad`). With the fix every lane end lies on its mouth
  line, measured against the compiled roadbed's own mouth station (largest distance `0.0000 m`,
  tolerance `1 cm`), its end piece within
  `0.0077 rad` of the arm (tolerance `0.05 rad`) and at least `9.5 mm` long; no kerb violation is
  logged; the largest step is `0.150 rad`; the tightest non-U-turn is a `1.73 m` tangent arc across a
  pass-through node's slight kink (demo node 33) and the tightest junction turn a `3.58 m` biarc at a
  50-degree bend (Kuopio node 29). RJ's six fixtures (`trajectory_tests`) are clean. The 45-degree
  bend now gets two connectors: `dev`'s `+x` end directions made its inner lanes look collinear and
  overlapping, so they were linked straight across the node piece. Span lanes (the mitred offset
  inside a span): no vehicle lane of the demo or Kuopio save turns more than `0.014 rad` between steps
  of at least `1 cm`, so no mitre spike or reversal was found inside a span.
- Product probes: only the lanes component changes (20 of 20 reference entries, 133 of 141 roadbed
  fixture entries); graph, nodes, layouts, spans, walkways and queries hashes stay bitwise equal.
- Rendered top-down shots (`road_junction_reference_test.gd` with `METRUM_ROAD_JUNCTION_CONNECTORS=1`
  and `METRUM_ROAD_JUNCTION_SAVE` / `METRUM_ROAD_JUNCTION_SAVE_FOCI` on a copy of the demo save,
  gamescope headless, isolated profile) of a 90-degree bend with a zebra on one arm (node 19), the
  skewed X (node 5) and a T (node 7): on `dev` connectors hook over the zebras and the sidewalk and
  loop at both acute corners; with the fix every connector stays inside the carriageway between
  the zebras' outer edges.
- Gates: `cargo clippy --all-targets` warning set identical to `dev`; `./run.sh --test` exit 0 with
  the debug library suite at 1,851 passed, 0 failed, 179 ignored, no Godot script skipped.
- Road-edit preview: the connector build does not run in the preview path (lanes rebuild on
  commit). `benchmark_road_preview_stages` (`RAYON_NUM_THREADS=4`, cores `0,2,..,14`, `dev`, fix,
  fix, `dev` in one session): identical vertex counts; total p50 `sloped_t` 2.920, 2.770 ms (`dev`)
  against 2.973, 2.891 ms, `sloped_branch` 2.787, 2.520 against 2.556, 2.603 ms.
- `PERF-06` (`tools/perf_contract.py --agents`, 8 workers, one run each in the same session; its
  fixture has no junction): identical work counts; network 10k 0.271 against 0.245 ms, 30k 0.861
  against 0.631 ms; egress 0.729 / 1.436 against 0.567 / 1.474 ms; ingress 0.307 / 0.272 against
  0.313 / 0.290 ms; single runs at a load average near 2 (another round shared the machine), so
  within noise and not a speed claim.
- 100k lane audit (`traffic07_lane_entry_audit`, day 12 at 32×, 8 workers, each engine its own
  city): `dev` reproduces the `TRAFFIC-11` record exactly (0 lanes over capacity and 0 stacked cars
  at every sample; 2,579 and 3,385 vehicles held at nodes, 96 and 234 vehicles at attach points at
  00:00 and 24:00). The fix: 0 lanes over capacity and 0 stacked cars at every sample; 2,682 and
  3,664 held at nodes, 140 and 192 at attach points (a different city, so the holds are not
  attributed). This city was prepared with the fix's first build, whose lane ends took the layout's
  `f64` mouth station instead of the edge's `f32` clip (at most a micrometre apart).
- Envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
  departures,settlements`, `RAYON_NUM_THREADS=6`, both engines in one session): both PASS,
  determinism identical (repeat, 1 and 3 threads, reload). Both raise the same 13 notes of the stale
  baseline; the fix moves them by at most 2.6% apart from tiny rates (`dev` against fix): 10k
  baseline out-of-stock 0.1944 / 0.1943; 10k fiscal stress deliveries 8.89 / 8.69, employment
  0.07446 / 0.07450, final employment 0.00602 / 0.00592, net income 27.31 / 27.28, out-of-stock
  0.8062 / 0.8080; 30k baseline bankruptcies 1.610 / 1.652, deliveries 128.5 / 129.4, employment
  0.6004 / 0.6021, final employment 0.5418 / 0.5436, net income 8.53 / 8.58; 30k fiscal stress
  employment 0.07682 / 0.07686, final employment 0.00624 / 0.00684. The 30k arrivals workload
  moves by at most 3% on its main metrics (out-of-stock 0.218 / 0.225).

Allowed turns are derived from `Node::lane_connections`:

- if the node has no user vehicle connections, all non-U-turn outbound lanes are open
- if the node has any user vehicle connection, the node is in whitelist mode and unspecified turns
  are blocked
- terminal nodes may connect back to the same edge

Strict degree-two corridor splits may skip materializing a vehicle connector and directly link the
aligned incoming physical lane to the outgoing physical lane. This direct pass-through is allowed
only when the node has exactly two incident vehicle arms, no user-authored vehicle lane connections,
their XZ tangents are near-collinear, and the lane mouths are coincident or overlap (on the inside of
a slight bend the outgoing lane starts behind the incoming lane's end, so any connector would run
backwards).

The pass-through degree here counts only arms with vehicle lanes (`TRAFFIC-03`), so a footpath
joining a road leaves it a pass-through for cars. The U-turn rule is the shared
`open_node_allows_u_turn` (`NET-07`), which counts every arm: a road ending in a footpath is not a
dead end, and cars do not turn around there. Counting the footpath once turned such a node into a three-arm junction: the road's
coincident lane ends got a junction-span Bézier connector that ran about 3 m backwards, so cars
turned around for a moment. Saves holding such a connector still load: a saved connector whose
incoming lane now links straight to its outgoing lane is dropped, and agents on it replan. True junctions and all
user-authored vehicle connection nodes must keep explicit connector lanes so junction speed,
spacing, and whitelist semantics still apply.

Cars enter connector lanes through `TRANSIT_INTERSECTION`. Connector lanes are lane-bucketed like
road lanes, so multiple cars may occupy the same connector when they respect separation. Connector
entry also uses a per-tick claim to avoid two cars grabbing the same zero-distance entry slot.
Car exits check outgoing-lane occupancy and acquire the same reservation (`AUDIT-01-A11`). A
blocked car waits at the connector end with its route intact until the outgoing entry clears.

**Ordinary junctions (`TRAFFIC-06`, `TRAFFIC-09`, `TRAFFIC-18`).** At nodes with three or
more vehicle arms outside rings, lane construction clips each pair of 2.1 m wide connector
ribbons in XZ. A table indexed by lane id holds the first and last shared stations on both
turns, including merges, and the crossing stations on zebra lanes. Rebuilds retire and
remap the table with the connectors. Neither lane size nor the save format changes.

Each tick groups the nearest car on each occupied approach within 80 m by node. A car
waits until the rear on a conflicting movement clears the shared stretch, including a
rear overhanging from its exit. It also waits for a walker occupying a shared zebra
stretch. Cars on the same connector follow normally. A blocked exit slot holds a new
arrival only if the exit tail is stopped and the entering car would still cover a
conflict at the connector end. The claim checks occupancy and conflicting claims again.

For overlapping arrival windows, more traffic lanes across both directions win. Between
opposing approaches straight traffic wins over a turn. Otherwise the car on the right
goes first. Arrival uses the approach speed or the turn speed, whichever is higher,
then the turn speed through the shared stretch. Blocked heads drop out before arbitration.
A four-way cycle or equal priority goes to the longest wait, then the lower agent index.
After one connector traversal plus a body length of waiting, seniority also beats fresh
arrivals. The saved blocked timer counts this wait inside the no-overtake buffer, from the first
tick the head yields at the line until it has left its lane: a tick with its way clear is no start
yet, since the car still drives half its length to the connector.
A yielding head brakes to put its front at the mouth. The gridlock check follows the
blocking lane at that line.

**Following over the mouth (`TRAFFIC-51`, part).** A body is in its centre's bucket only, so a
car that has just crossed the mouth is no longer in the lane its rear stands on. The head of an
approach therefore follows, bumper to bumper, the rearmost car on its own connector or on another
connector from the same lane (`Movement::partings`) while that car's rear is short of the station
where the two part, and enters only with the standstill gap to it. The speed pass drives no further
in a tick than that gap. A head standing right behind such a car waits for its connector in the
gridlock check. O(connectors out of the lane) per head.

Pairs of vehicles whose drawn boxes overlap by more than 0.2 m in and near junctions, three
mornings of the 10,000 city, 06:00 to 10:00 at 1x (`junction_overlaps`, 2026-12-27; vehicles that
entered a junction, waits per vehicle over its last 80 m):

| | No conflicts (before) | Right of way, blind over the mouth | Following over the mouth, waits kept (now) |
| --- | --- | --- | --- |
| Entered | 43,901 | 43,861 | 46,758 |
| Crossing / merge | 2,391 / 1,721 | 36 / 21 | 76 / 29 |
| Follower in its leader, same turn / parting turns | 24 / 6 | 1,189 / 112 | 8 / 1 |
| All pairs | 4,226 | 1,439 | 175 |
| Wait, 95th at 07:00 / longest, s | 0 / 20 | 26 / 163 | 7 / 40 |
| Waited over 60 s | 0 | 274 | 0 |

The median wait is 0 in every full hour of all three. Every crossing and merge pair now left has a
car that went out of a jam or its patience (below).

**Jams.** The head of a standing queue, six more vehicles within 70 m of the junction (`JAM_BEHIND`,
`JAM_M`), goes without regard to crossing vehicles, and so does a head that waited 12 s
(`PATIENCE_S`). It still lets walkers over and follows in its own turn, and everybody else gives
way to it. Without this, border roads bring in more vehicles than strict right of way lets
through. One day from the same saved city, freight deliveries and vehicles stationary for an hour
at its end (`traffic07_lane_entry_audit`, 2026-12-26):

| Rule | 10k | 30k | Confirmed locks |
| --- | --- | --- | --- |
| No conflicts (before) | 1,932 | 5,650 / 322 | 0 |
| Strict right of way | 1,130 | 3,711 / 2,576 | 1 |
| With jams, 6 in 70 m, 12 s (chosen) | 1,865 / 123 | 5,469 / 338 | 0 |
| 8 in 90 m, 20 s | 1,853 / 136 | 5,417 / 318 | 0 |
| 12 in 130 m, 30 s | 1,810 / 139 | 4,781 / 745 | 1 |

With the chosen values 3 % of the entries at 30k meet a vehicle on the shared stretch and drive
through it, all of them out of jams.

Grouping costs O(occupied lanes): the shared pool looks each lane's junction up in a table made
anew when the lanes are rebuilt, and the heads found are grouped in the order of the lanes. A
junction is judged only while one of its heads must brake for the line in this tick or the next:
no verdict acts on a head further off, and the next tick judges again (`PERF-51`). There the work
per head is linear in local successors and conflicts, with binary search per zebra bucket.
Breaking a cycle scans the remaining heads at that node. Scratch retains capacity across ticks.

**Tried and rejected: don't block the box (`TRAFFIC-14`, round R14C, 2026-10-31).** A rule that
let a car onto a connector only while the connector's exit lane had room, from its start to its
tail car, for every car already on the connector plus this one (tail distance at least `(cars on
the connector + 1) × (CAR_LENGTH + IDM_S_MIN)`, an empty exit always passing), tested in the
connector claim and in the road-lane brake of the speed pass, was built and measured, then
dropped by the user's decision. It reads positions only, so a moving exit queue whose tail has
just entered counts as full: in flow a connector admits a car only after the previous one has
cleared `(cars on the connector + 1)` slots, and a car waits at the stop line and starts from 0
instead of rolling up the connector. Envelope against the same-session `dev` control
(`bcbb148f`), rule alone: 30k baseline deliveries 135.7 to 79.8 (-41%), net income 9.89 to 4.69,
bankruptcies 1.26 to 2.48, out-of-stock 0.21 to 0.46; 10k baseline deliveries 173.4 to 153.2
and bankruptcies 0.03 to 0.57; 19 notes against 14. The claim test alone (no brake) still cut
30k deliveries to 88.6 (-35%). On the 1-day 100k audit 40-46k cars stood unmoved per 6 hours
against 29-30k. With it the 100k city formed no cycle at all to day 12 (68,436 cars on road,
3,652 held at nodes, 371 at attach points; with `TRAFFIC-16` as well 70,575 / 3,710 / 376). A
rule against a standing exit queue only, which needs the exit's speeds at the tick's start, is
now restricted to exits that would leave a shared stretch occupied.

A car that starts at a node (border-origin freight, an arrival carrier, a replan at a node, or a
zero-hop route onto its planned detach lane) enters its first lane under the same two checks
(`TRAFFIC-07`): `lane_entry_slot_clear` on the candidate lanes of the first edge, starting at
the stable choice and wrapping, then `claim_lane_entry` on the first clear one. A car that finds
no lane it may enter holds at its node with its path, access plan, freight shipment, target and
scheduler state untouched, and stays in the raw network counts. The claim classification marks a
car with a valid plan, no lane and no clear first lane `HeldEntry`: it skips the serial handoff
pass and is not processed at all that tick (speed 0), so a queue at a border costs one gap test per
lane of the first edge, per held car and tick (O(node degree + lanes on the first edge) lookups
and one O(log bucket) test per lane, no allocation), done in the parallel classification. The
first tick the slot is clear it classifies `Dynamic` again and takes the entry in the serial
phase. An occupancy snapshot taken at the start of the tick decides both the hold and the entry,
so the result does not depend on the worker count. Pedestrians keep entering unchecked.

Acceptance record (`TRAFFIC-07`, 2026-10-30; commands and results; the artifact folders stay local):

- Regression: `movement_pass::tests::node_origin_cars_wait_for_an_entry_gap` puts 64 trucks at the
  start node of each of 80 one-lane roads (the 5,120 agents cross the parallel classification
  chunk) and ticks 24 times with 1 and 8 workers. On `dev` all 64 trucks of a road stack at
  distance 0; with the hold none do, the waiting trucks keep path, plan, shipment id and speed 0,
  and the lane state is bit-identical for 1 and 8 workers. Debug `cargo test --lib`: 1,847 passed,
  178 ignored, 0 failed.
- Lane audit: `frame_budget::lane_entry_audit::traffic07_lane_entry_audit` (ignored, release)
  loads a prepared snapshot, runs one game day and counts, every `METRUM_AUDIT_EVERY_MINUTES`
  (default 240), the lanes holding more cars than fit (`floor(length / 2.7) + 1`), the cars within
  0.5 m of a lane's start, and the vehicles held at nodes; `METRUM_AUDIT_TRACE=1` lists every car that
  steps onto a lane that was already full in the previous frame, with its previous state. Each engine
  builds its own 100k city (`perf_contract_prepare`, `RAYON_NUM_THREADS=8`, cores `0,2,..,14`), day
  12 at 32×. (Its freight count and its trace's "truck" label tested `freight_shipment_id != 0`,
  but a vehicle with no shipment holds `u64::MAX`, so every vehicle counted as a truck; fixed in
  round R14A. The held and traced counts below are vehicles.) `dev`: 11 lanes over capacity at 00:00 and 14 at 24:00 (one lane held 868 cars where
  197 fit, then 925), 685 and 754 cars within 0.5 m of one lane start, 2,872 and 3,708 cars
  stacked on 14 and 15 lanes, 12 and 5 vehicles held. With the hold: 0 lanes over capacity and 0
  stacked cars at 00:00, 2 lanes over at 24:00 (200 cars where 140 fit; 81 cars stacked), 2,636 and
  3,463 vehicles held at nodes. None of the 81 entries that took a lane above capacity came from node
  entry (on `dev` 255 of the first 400 entries onto a full lane did, within 40 game minutes); all
  81 were vehicles that left the access-egress state onto one lane in one tick (22 and 59 vehicles at
  a single attach point), tracked as `TRAFFIC-11`.
- `PERF-06` agent contract (`tools/perf_contract.py --agents`, 3 alternating `dev`/fix pairs, cores
  `0,2,..,14`, 8 workers): identical work counts; 10k network tick 0.255, 0.238, 0.255 ms
  (`dev`) against 0.239, 0.240, 0.235 ms; 30k network 0.718, 0.533, 0.468 against 0.663, 0.462,
  0.545 ms. Same fix-built 100k city, first two game hours at 1×, 3 alternating pairs: mean agent
  tick 5.065–5.091 ms with `HeldEntry` against 5.300–5.315 ms with held cars left on the serial
  pass (the earlier prototype's approach), 0.22 ms less. Each engine's own city at 1×: 4.925 and
  4.948 ms (`dev`, 12 held vehicles) against 5.044 and 5.026 ms (fix, 2,636 held); the cities
  differ, so that pair does not isolate the hold.
- `./run.sh --test`: Rust suite plus the headless and rendered Godot scripts.
- Envelope (`tools/sim02_gate.py envelope determinism --bursts departures,settlements`,
  `RAYON_NUM_THREADS=6`, fresh cities): PASS with no failures; determinism identical (repeat, 1
  and 3 threads, reload). The committed baseline is stale on `dev`: the unmodified `dev` tip raises
  13 notes of its own (10k baseline out-of-stock 0.173 against a band of 0.055–0.114; 30k baseline
  employment 0.600, net income 8.45 and deliveries 127 against 0.65–0.69, 12.2–13.6 and
  164–177), so the comparison is fix against `dev` in one session. At 30k the main metrics move
  by 1.5% or less in the baseline workload apart from out-of-stock (+3.8%), by at most 5.1% in
  fiscal stress and by at most 2.2% in the arrivals workload; at 10k the fix raises the
  out-of-stock rate in all three city sizes (0.97×, 1.00×, 1.03×) by +0.021, +0.021, +0.017 in the
  baseline workload (0.173 to 0.194 at 1.00×) and by +0.024, +0.020, +0.018 in fiscal stress (0.786
  to 0.806 at 1.00×, which crosses its band edge at 0.787): the two 10k out-of-stock notes of the
  earlier prototype. Cause: the hold shows the border's real throughput. One single-lane trunk per
  10,000 residents cannot pass the imports; the fix-built 10k city has 1,404 vehicles waiting at its
  border at 00:00 of day 12 and 1,919 at 24:00 (the road holds 1,100–2,600 vehicles), which the
  stacking used to hide. Border throughput stays a fixture question (`TRAFFIC-07` does not change
  it).

A vehicle placed on the road outside the movement pass waits at its attach point the same way
(`TRAFFIC-11`). `AgentVec::hold_for_lane_attach` leaves it off every lane (`TRANSIT_NETWORK`, no
lane, edge and origin node of the attach lane) with the attach lane and distance in
`planned_attach_lane_id` / `planned_attach_lane_d` and `ACCESS_LANE_ATTACH_PENDING` set. The claim
classification marks it `HeldEntry` while `lane_attach_slot_clear` fails at that distance (one
O(log bucket) test per held car and tick, no allocation, off the serial pass) and `Dynamic` once
the slot is clear; the serial phase then claims the lane with `claim_lane_entry` and attaches at
the driveway speed, exactly as egress does, so at most one car takes a lane per tick. Three
placements use it: a building removal's evacuation (`start_building_origin_plan_on_network`), a
road edit's reattachment when a rebuilt lane's spot is already taken by a car reattached earlier
in the same pass (every car on the edit's lanes is detached, so those cars are the lane's whole
occupancy; O(reattached × log) per edit), and a car whose ingress plan turns invalid on its
driveway (it returns to its detach point). Walkers keep entering at once. Trip-plan clears and
replans keep the hold with its attach point; a hold whose lane no longer exists, or no longer
belongs to the car's edge, is dropped and the car repairs from the lane's origin node.

Diagnosis (`TRAFFIC-11`, 2026-10-30). On the `TRAFFIC-07` branch (`3532b612`) the traced 100k
audit (`METRUM_AUDIT_TRACE=1`, which now also records the buildings removed in the frame and each
car's previous building) shows both bulk entries in a frame in which the economy removed buildings:
at game minute 16,024, 14 removals, 22 vehicles step onto lane 13,362 (edge 2,227, 380 m, 141 cars
where 140 fit) at one distance, 296.98 m; at 16,504, 13 removals, 59 vehicles onto lane 13,357 (edge
2,226) at 343.02 m. Every vehicle of a group was in `TRANSIT_ACCESS_EGRESS` at the same building
(57,760 and 57,711) the frame before, has its home as its new target and the driveway speed 3 m/s.
That is the evacuation of a removed building: `remove_evacuated_building`
(`buildings/allocator/lifecycle.rs:870`) calls `evacuate_referencing`
(`agents/building_refs.rs:415`), which plans each occupant's trip home and calls
`start_building_origin_plan_on_network` (`building_refs.rs:481`, `:509`, defined at `:601`). Its
`enter_lane` (`building_refs.rs:644`) put every occupant on the building's attach lane at the
attach distance without `lane_attach_slot_clear` or `claim_lane_entry`. The vehicles were the egress
queue waiting at that full attach slot, so a business failing beside a jammed road dumps its whole
queue onto one point. The same unchecked placement existed in the road-edit reattachment
(`agents/remap.rs:331`) and the invalid-ingress rollback (`movement/access_state/ingress.rs:168`);
the audit day has no road edit and showed no ingress rollback.

Acceptance record (`TRAFFIC-11`, 2026-10-30; the artifact folders stay local):

- Regression: `building_refs::tests::evacuated_egress_queue_waits_for_attach_gaps` puts 64 egress
  trucks at an origin building on each of 80 one-way 1 km roads (5,120 agents, across the parallel
  classification chunk), evacuates every origin and ticks 40 times with 1 and 8 workers. With
  `TRAFFIC-07` alone all 64 trucks of a road stand on the attach point after the evacuation
  ("cars stacked at 50 and 50 (64 on it)"); with the hold none does, the held trucks keep target,
  shipment id and speed 0, every lane keeps the static gap at every tick, and 1 and 8 workers give
  bit-identical lane state. `remap::tests::reattach_holds_a_car_whose_spot_is_taken` covers the
  road-edit hold.
- Save and load: `save::agents::lanes::tests::loaded_cars_held_at_an_attach_point_keep_waiting`.
  Load validation used to clear any access plan with a flag bit in `0xE0` and the plan fields of
  plan-less network cars; the first 100k prepare with the hold failed its exact save/load
  continuation check (`employed` 47,618 against 47,619 one hour after the reload) until load kept
  the hold like the running game does.
- Lane audit, same command as `TRAFFIC-07` (`perf_contract_prepare` then
  `traffic07_lane_entry_audit`, `RAYON_NUM_THREADS=8`, cores `0,2,..,14`, day 12 at 32×, the
  fix-built city): 0 lanes over capacity and 0 cars stacked at a lane start at 00:00, 06:00,
  12:00, 18:00 and 24:00; 2,579 vehicles held at nodes at 00:00 (2,349 of them carry freight,
  recounted in round R14A) and 3,385 at 24:00; 96 vehicles
  held at an attach point at 00:00 and 234 at 24:00. The trace lists 51 entries onto a lane that
  was full in the previous frame, all onto lanes of at most 100 m (connectors), at most 2 per lane
  and frame, none leaving a lane over capacity. On the `TRAFFIC-07` branch's own city the same
  binary ends the day with 0 lanes over capacity and 0 stacked cars (`TRAFFIC-07` alone: 2 lanes,
  81 stacked) and 136 vehicles held at attach points. The committed tree gives the same counts on
  the fix-built city; its held vehicles wait on 20 lanes at 00:00 and 27 at 24:00, only one of
  which holds as many cars as fit, so they mostly wait for a gap at the attach point itself (a
  queue standing through it) rather than for lane capacity. Whether any of them waits
  indefinitely is not established.
- `PERF-06` agent contract (`tools/perf_contract.py --agents`, 5 alternating pairs, cores
  `0,2,..,14`, 8 workers; control: release test binary of `3532b612` built in the same session,
  SHA-256 `b17c717a…`; fix `506daff0…`): identical work counts in all ten runs. The timings are
  not comparable this session: another round's runs shared the machine (load average 4-7) and the
  samples scatter 2-5× above the quiet `TRAFFIC-07` session in both binaries (10k network
  0.33-1.22 ms control, 0.40-1.12 ms fix; medians 0.62 against 0.55 ms at 10k and 1.06 against
  0.97 ms at 30k network, 0.67 against 0.80 and 1.39 against 1.92 ms egress, 0.30 against 0.48
  and 0.49 against 0.38 ms ingress). The contract's fixture holds no car at an attach point; the
  added per-tick work is one lane test per network car in `handle_network_movement` and a flag
  test per lane-less network car in the classification. Same `TRAFFIC-07` 100k city, first two
  game hours at 1×, 2 alternating pairs: mean agent tick 5.038 and 5.054 ms (control) against
  5.078 and 5.097 ms (fix), +0.04 ms (0.8%) in both pairs. The two runs diverge at the window's
  first evacuation, so the pair mixes the check's cost with different traffic.
- Envelope (`tools/sim02_gate.py envelope determinism --bursts departures,settlements`,
  `RAYON_NUM_THREADS=6`, fresh cities): PASS, determinism identical (repeat, 1 and 3 threads,
  reload). The same 13 notes as `TRAFFIC-07`'s run; the 10k and 30k fiscal-stress values are
  unchanged, and 30k baseline moves by at most 1.1% (bankruptcies 1.593 to 1.610 per 1,000
  buildings and day, deliveries 129.15 to 128.52, employment 0.6013 to 0.6004, net income 8.57
  to 8.53).
- `./run.sh --test` (headless, isolated profile): exit code 0; debug library suite 1,850 passed,
  0 failed, 178 ignored; no Godot script skipped and no script error.

### Walkers follow their route's sidewalks (`ROAD-74`)

A walking route is a node path; it is legal when some chain of sidewalk lanes and pedestrian
connectors walks it into the exit lane (`path_has_connectors_from`). Movement used to take any
connector onto the next road (the shortest, seeded among ties). With crossings off a junction
joins only some sidewalks to some arms, so that choice could leave a walker on a sidewalk from
which the rest of its route has no connector, and it waited at the mouth for ever (round R6b
trace: agent 4990, route 85, 86, 87, at node 86 the shortest connector kept it on sidewalk idx
100 of edge 84, and only idx -100 reaches its exit lane at node 87, a junction without
crossings).

- **The witness.** Each walk carries its route's lane witness, `AgentVec::walk_lanes`: one
  `Lane::lane_idx` per road of `current_path`, the cheapest chain of sidewalks along the node
  path into the planned exit lane by connector length (both sidewalks of a road cost the same to
  walk), ties within 1 mm broken by the agent's schedule seed (`tick/walk_lanes.rs`). It is built
  once per route, at its first junction from the lane the walker arrives on (or at node entry, for
  a walker with no lane yet), and cleared with every new route. At a node the walker takes the
  connector into the witness's sidewalk, never another one. The choice at a node depends only on
  the lane the walker arrives on and the rest of its route, so a witness rebuilt from any later
  lane of the chain repeats it: it is not saved, and a loaded walker continues the same walk.
- **No step at the node.** Where the witness names no connector from the walker's lane (a
  crossing removed under it without the editor), the walker waits at the mouth and replans from
  its own lane through the normal planner (`plan_network_replan` with the lane as
  `RouteStart::Lane`): a `NoTurnToEdge` or `NoTurnToLane` record with outcome `Replans`, and it
  walks the new route from the next tick. Walker replans from a road lane elsewhere (the editor
  clears every route through a toggled node, then the access-plan gate replans it; a stale exit)
  also start from that lane, not from any sidewalk of its road.
- **No route: home, or stranded (the user's option (c), 2026-11-01).** A walker on a road lane
  whose replan finds no route to its destination gives the trip up and plans a walk home from
  that lane (one `NoRoute` record, outcome `WalksHome`), then walks home: activity home, as the
  watchdog's move home sets it, but from where it stands. When home is out of reach too, or it
  was already walking home, it is stranded (`ACCESS_WALK_STRANDED`, one `NoRoute` record with
  outcome `Stranded`): path and exit lane cleared, it walks to the end of its lane and waits
  there, and its replan gate plans home from its lane after 5 s, 30 s, then every 2 min
  (`walk_home::STRANDED_RETRY_S`; the step in `network_replan_failures`, the time in
  `next_replan_time`), with no record per retry. It walks home as soon as a plan succeeds. No
  teleport, no crossing of its own, and the watchdog's move home does not apply. Cost: one route
  query per stranded walker per retry (at most one every 2 min once settled), O(1) per stranded
  walker and tick in between. A walker without a home keeps trying its destination on the same
  backoff. A driver who parked and finds no walk from its bay does not start this walk: it drives
  home, or stays in its bay on the same backoff ([recovery](#recovery-park-02), `TRAFFIC-34`); a
  car cut off from its bay waits at a lane's end on it too.
- **No teleport for walkers (`TRAFFIC-19`, 2026-11-02).** The stuck-agent watchdog
  (`movement/replan_watchdog.rs`, a move home or to a border node after three failed replans)
  never moves a walker. Every site that hands it a failed replan sends a walker to
  `walk_home::walker_lost` instead: the walker plans its destination again from where it stands
  (one record with the site's cause, outcome `Replans`), and with no route gives the trip up for a
  walk home or is stranded, as above, with no retries of the watchdog's. A walker on a crossing is
  stranded at once (one record) and plans home from the end of the sidewalk it reaches. Vehicles
  keep the watchdog unchanged (`TRAFFIC-20`).
  - *A walker with no lane* (left at a node by a dropped lane, or off the network when a road edit
    removes its road and finds no sidewalk to reattach it to) takes the sidewalk it stands on
    before any replan gate (`walk_home::stand_on_sidewalk`): of the foot lanes into its node, the
    one whose end is nearest its position, ties by lane id, entered at its end, when that end is
    within a road edit's own reattach reach (`LANE_REATTACH_MAX_DIST_M`, 30 m). Its position is
    not changed; it is drawn at the lane's end from the next pose (0.1 to 4.2 m away for the 26
    walkers at a node among the bulldoze probe's 40 sampled events, below). Its route is dropped
    (its exit kept) and planned again from that sidewalk by the rules above. With no sidewalk end
    in reach it plans from its node when it stands within 30 m of it and a road still meets there,
    and with no route is stranded there (no lane, reported at that node, the same backoff, its
    plans home from the node). Farther away, or at a junction whose roads were all removed or
    drawn anew (`TRAFFIC-68`, 2026-12-31: two walkers planned home from such junctions for good,
    beside the new street), off every sidewalk, it walks to the nearest one (*Off the network*,
    below), or, with none within 200 m, is stranded where it stands, one `NoPosition` record,
    and its backoff only looks for a sidewalk in reach: it is never planned from a node it is not
    at. Before, all of these planned from the node: a walker whose road was
    bulldozed stood 128 to 351 m from the nearest sidewalk end at its node (7 walkers in an
    earlier build of the same probe) and was drawn there by its first lane, or after three
    failures moved home; a walker at a node could enter either sidewalk of its first road, or an
    exit lane across the road from it, with no crossing. A walker with no trip keeps standing.
    Cost: O(arms × lanes per arm) once, then the replan; a stranded walker off the network repeats
    the lookup once per backoff step.
  - *End of path.* A walker whose route ends at a node that is not its exit keeps its lane and
    plans again from its end (`junction/walk.rs::replan_from_lane`; no record when a route is
    found) instead of dropping the lane and planning from the node. One with no plan waits at the
    end of its lane; its replan gate plans from there once it has a destination. Its lane end has
    moved its route cursor one past its (usually empty) path, and a save keeps it there: the loader
    took that cursor for a stale route and dropped the walker's lane, then the orphan repair sent
    it home, so a loaded game diverged from the unsaved one (`PERF-13`, fixed 2026-11-04). A
    walker whose trip was taken from it on the way (its job ends mid-walk: `assign_work_building`
    clears its destination, exit and route) reaches its lane end with no plan, no destination and
    no trip to recover. With a home it plans home from that lane end and walks home
    (`walk_home::head_home_without_trip`, `TRAFFIC-24`, 2026-11-04): the give-up rule's walk home
    from where it stands, along sidewalks and crossings as any walk, with no record since no trip
    failed; with no route home it is stranded there on the stranded backoff (one `NoRoute` record,
    outcome `Stranded`). With no home it keeps waiting at its lane end for its household's next
    home. Before, nothing gave such a walker a destination while its home stood, so it waited for
    good and the walkers behind it queued there. The rule fires at the lane-end event, never on a
    scan: one route query per such walker, once (it leaves with a plan or stranded), and O(1) per
    tick for a homeless walker waiting there; walkers already waiting in an older save go home on
    their first tick. The 100k lane audit (one day at 32x on the `dev` snapshot) counts 24 to 26
    walkers with a home waiting so on `dev` and 0 with the fix (29 walk home), and none without a
    home in either run, so stepping off the lane while waiting is not needed. Tests:
    `a_walker_whose_job_ends_on_the_way_walks_home_from_its_lane_end_and_frees_the_sidewalk`
    (fails without the fix: the walker never sets off) and
    `a_walker_with_no_home_whose_job_ends_on_the_way_waits_at_its_lane_end`. A walker standing
    with no lane and no trip (the `stand_on_sidewalk` early return) is unchanged. Traced case
    (`TRAFFIC-19` probe, 100k baseline, default crossings): resident 140399 walks home from a shop
    when its household loses that home (`evict_household_member_home`), which clears its
    destination, exit and route on road 2365. It walks to the lane's end at node 790, where the
    path ends, and the old rule dropped the lane: it stood lane-less at the node with no trip, and
    once rehoused would have planned from the node (with the watchdog's three retries and move
    home behind a failed plan).
  - *Standing walkers leave the lane buckets* (`TRAFFIC-37`, round FSTRAND, 2026-11-13). A walker
    that stands with no route, stranded (`ACCESS_WALK_STRANDED`) or with no plan (its trip taken
    and waiting for its household's next home, the case `TRAFFIC-24` left on its lane; or waiting
    for its replan gate), keeps its lane, distance and node, so its replans still start from its
    own sidewalk (the `TRAFFIC-19` rule), but holds no place in the lane's bucket: the bucket
    fill's overlap correction no longer stops the walkers behind it 2.7 m short, and they pass it,
    as traffic passes a car waiting off its lane (`TRAFFIC-29`, `TRAFFIC-31`; a car drops its lane
    for that, which a walker must not, so the cars' helper does not fit). One shared test,
    `lane_bucket_member(transit_mode, access_flags)`, beside `live_lane_bucket_transit`, serves the
    fill (`group_lane_agents`), its patches (`agent_bucket_lanes`: join, leave, swap-remove) and
    the test-only rebuild check, so they cannot disagree: O(1), two column reads per lane agent,
    no allocation, and the buckets get smaller. Membership changes in the tick (a plan set, a
    stranding) are read by the next fill; the mutators outside the tick that clear a walker's plan
    on the road (rehousing, eviction, a job's end) move its entries with it
    (`update_lane_bucket_membership`, O(entries on its lanes)), and an evacuation or road edit
    rebuilds the snapshot as before. A walker that gets a plan again rejoins at the next fill; one
    within 2.7 m behind is then pushed back once. The live lane-agent count is unchanged. Walkers
    draw through a standing one (no sideways offset). Found with round STRAND's dump: 77 walkers
    stood single file behind 5 homeless families on the district's only sidewalk from the border.
    Tests: `a_walker_waiting_for_a_home_at_its_lane_end_lets_the_walkers_behind_it_pass` and
    `a_moving_in_walker_whose_home_a_road_takes_becomes_an_unhoused_household_and_frees_its_sidewalk`
    (each fails without the rule: the walker behind never gets home). Timing (level F, one session
    against `dev` `7ecb1320`): 30k 1x level, acceptance passing; 30k 32x mean level, its worst
    unpreempted frame flagged +9.9% on spawn-minute frames of a differently prepared city. Settled
    at landing on one shared prepared city: worst unpreempted frame +0.2 % (level), mean -1.7 %
    (better) (`TRAFFIC-37` in the roadmap).
  - *Off the network* (round T19b, 2026-11-02, the user's decision; `walk_home::walk_to_sidewalk`).
    A walker off every sidewalk, its road removed under it and no sidewalk end into its node
    within 30 m, looks for the nearest sidewalk point within `OFF_NETWORK_WALK_MAX_M` (200 m,
    under 2.5 minutes at walking pace): the road edit's own reattach rule (the nearest point of
    any foot lane, ties by lane id) over the edges the road-edge R-tree finds in a box 250 m
    round it (`remap::nearest_sidewalk`; the box adds 50 m, more than any road's half width and
    sidewalk, because the tree holds centrelines). Independent of the tree's visiting order; no
    city scan, no allocation. It then walks there across the ground, one `NoPosition` record
    with outcome "walks N m to the nearest one": straight towards the point at its own walking
    speed (`walker_gait::walker_speed`, stepped by the access walk's
    `step_along_access_path`), never further in a tick. The access
    and egress walks themselves are tied to a building's door and entrance, so the walk is its
    own state: `ACCESS_WALK_TO_SIDEWALK` (access-flag bit 0x80, unused until now) with the target
    lane and distance in the attach-plan columns and the lane's edge as its edge. Its target is
    the lane's pose there (with the walker's sideways offset), so it steps onto the lane where it
    stands, at that distance, and plans its trip from the lane by the rules above: walks on, gives
    the trip up and walks home, or is stranded at the lane's end; with no trip it waits on the
    lane. No teleport: it is never placed anywhere it did not walk. A stranded walker off the
    network whose backoff runs out looks again, so a road built within 200 m later reaches it.
    The walk survives a trip-plan clear and a save (the bit and its columns are saved; both load
    validators keep it, as they keep a car's lane-attach hold); a road edit drops it, and a walk
    whose lane is gone or no longer on its edge is dropped at its next step, and the walker looks
    again from where it stands. Cost: one bounded R-tree query per walker that leaves the network
    (O(log edges + edges in the box × their lanes' vertices)), then O(1) a tick while it walks
    and one route query on arrival; every other agent pays one flag test a tick.
  - *Waiting for a home* (round T19b). The economy's rule for a household that loses its home
    (`households/relocation.rs::evict_household`, after failing its stay reserve for
    `stay_failure_days_before_eviction` with no affordable home nearby, or with no independent
    member) is: unhoused, it asks for a home through the hourly housing queue
    (`affordable_home`), and when none is found for `persistent_exit_max_unhoused_days` (7), or
    `persistent_exit_destitute_unhoused_days` (2) when destitute, it becomes exit-eligible and
    leaves through the departures queue, paced by the daily exit credit
    (`HouseholdExitPolicy`, `serve_departures`), which removes the household and every member
    wherever it is (`remove_households`, `kill_agent`).
    No walk or drive out exists for a departing household. So a walker whose trip home an
    eviction cancels (`evict_household_member_home`) waits at the end of its lane, as before,
    until one of those two happens: rehoused, it walks to the new home
    (`relocate_household_member_home` gives it the new home as its destination; the traced case
    test); departing, it leaves with its household as every member does. No new housing policy.
    The wait is no longer silent: the eviction puts the walker in the stranded set, and the report
    counts it as waiting for a home (a walker with no home, no destination and no next one, not
    stranded) until it is rehoused or gone; the notice adds "N residents waiting for a home"
    (`get_stranded_walkers_report`'s `waiting_for_home`). Cost: O(log set) per evicted walker,
    and the same report rebuild. A walker with no home whose job ends on the way
    (`assign_work_building` cancels its trip, `TRAFFIC-24`) waits at its lane end the same way and
    is put in the set the same way (2026-11-04, report-only: the economy envelope is
    byte-identical).
- **Measured (`TRAFFIC-19`, 2026-11-02; release test binaries of the control `3de19c2b` and the
  branch, each with R6's uncommitted crossings-off variant and the probe, one session; FRESH).**
  The probe is `populated_city::watchdog_probe` (ignored; `TRAFFIC19_RESIDENTS`, `TRAFFIC19_DAYS`,
  `TRAFFIC19_TOGGLES`, `TRAFFIC19_BULLDOZE`): a test-only tally of every trip-failure record and
  watchdog verdict by agent kind, lane state, site and outcome, off unless the probe turns it on,
  so no other run pays for it.
  - Fixtures, 3 game days after the build, `RAYON_NUM_THREADS=6`, 10k, 30k and 100k, default
    crossings and the variant: no watchdog verdict of any kind (walker, car or freight) and no
    trip-failure record, in both binaries. Vehicles reaching a path end that is not their exit:
    2,022, 4,105 and 9,733 (default), 2,034, 4,032 and 9,946 (variant), identical in the branch
    where it ran (all but the 100k variant). Walkers reaching one: only the traced case (100k
    default), which the branch keeps on its lane. The 100k variant run overflowed a background
    worker's 2 MB stack in the control (`metrum-bg-0`, while the variant toggled its 1,900
    crossing arms at build) and passed with `RUST_MIN_STACK=268435456`: a separate finding, not
    this round's.
  - Crossings turned off and on through the editor, a sixth of the four-way junctions every 30
    game minutes (13,500 toggles over 3 days at 10k): no watchdog verdict and no walker record in
    either binary.
  - A road bulldozed every 2 game hours (33 over 3 days at 10k): the control's walker verdicts
    were 2 retries and 1 move home (walker 9880, left 123 m out on a bulldozed road with its node
    87 behind it, planning from the node with no route). The branch has none: walkers left on
    bulldozed roads, 123 to 347 m along them from their nodes, are stranded where they stand and
    reported (14 `NoPosition` records from 7 walkers; a walker is recorded again when a later edit
    clears its plan), and the 26 walkers left at a node took their sidewalks 0.1 to 4.2 m away.
    Vehicles, the `TRAFFIC-20` evidence: control 65 cars sent home and 1,083 freight carriers sent
    to a border node (1,062 of them from the immigration bootstrap), branch 64 and 1,035; the runs
    diverge after the first walker's different outcome.
  - Envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
    departures,settlements`, `RAYON_NUM_THREADS=6`): all four runs PASS with the same 13 notes,
    deterministic (repeat, 1 and 3 threads, reload), no trip failure with default crossings and
    the variant's 0.014 and 0.007 per 1,000 residents a day at 30k in both binaries. The walks
    shift slightly after the first walker whose trip an eviction clears on the road: the branch
    keeps it on its lane at the path end and plans from that sidewalk once it has a destination,
    the control dropped the lane and planned from the node (14-day 10k probe: one such walker,
    agent 2750 on day 10, where the envelope's 10k baseline first differs; vehicle path ends then
    15,485 against 15,502). Control against branch, default: 10k baseline deliveries 172.26 to
    172.47 per 1,000 buildings a day, other metrics equal; 10k fiscal stress identical; 30k
    baseline deliveries 122.38 to 121.87, employment 0.6112 to 0.6101, net income 8.82 to 8.79,
    bankruptcies 1.77 to 1.80; 30k arrivals deliveries 127.44 to 126.40, net income 9.27 to 9.22;
    30k fiscal stress within 0.1%. Variant: 10k identical; 30k baseline deliveries 119.05 to
    120.10, net income 8.06 to 8.17, bankruptcies 1.91 to 1.92; 30k arrivals deliveries 119.2 to
    118.8.
  - `PERF-06` (`benchmark_agent_tick_contract`, C F F C, 5 samples a slot, `RAYON_NUM_THREADS=8`,
    P-cores, both locks, load 1.28): work counts identical in all 20 runs. Median ms per slot at
    10k/30k: network 0.49/0.90, 0.39/0.73, 0.59/0.78, 0.36/0.88; egress 0.49/1.60, 0.69/1.69,
    0.71/1.80, 0.79/2.26; ingress 0.42/0.45, 0.23/0.47, 0.31/0.64, 0.28/0.38. The slots scatter
    within each binary: no claim either way. Added per tick: one walker test per network agent
    without a lane before the gates; the rest runs only for a walker that has lost its lane or its
    route. No memory added: no column, no save change.
- **Stranded report.** `AgentVec`'s stranded walkers are a set (`tick/stranded.rs`): a walker
  enters with the record that strands it (O(new strandings) per tick) and leaves when the report
  finds it no longer stranded. The report, the places where stranded walkers stand and how
  many (all within 40 m of one another are one place, `TRAFFIC-64`; before, the junction each last
  came from, up to 700 m away), is rebuilt from the set in the `gridlock check` slot (once a game minute, O(stranded ×
  log)), published in the render snapshot and read by `get_stranded_walkers_report`; the game
  rings those places (`stranded_display.gd`, the gridlock display's poll and rings) and the
  [city's phone](ui.md) has a row, "N can't get home", which takes the camera to them
  (`city_to_do.gd`). Residents
  waiting on the road for a home after an eviction are a count of their own in it (round T19b):
  "N need a home". The stranded
  bit, step and time are saved columns already (no new column, save format unchanged at 110;
  the loader now keeps the bit, which it used to clear as unused); loading rebuilds the set and
  the report from them (one O(agents) scan).
- **Cost.** The witness is O(roads × sidewalks per road × connectors per lane) once per route,
  in thread-local scratch, with no allocation once the scratch and the walker's column have grown
  to its longest route; a junction step is one scan of the lane's connectors. Memory: one 24-byte
  `Vec` header per agent plus one byte per road of a walker's route, about 2.4 MB of headers and
  roughly 1-2 MB of witnesses at 100k agents (39,000-46,000 walkers on routes of a few dozen
  roads, `SIM-02-E`).
- **Measured (round R6b, 2026-11-01; release test binaries of the control `987c0ab6` and the
  branch, each with R6's uncommitted crossings-off variant behind `METRUM_R6_CROSSINGS_OFF`;
  `tools/sim02_gate.py envelope determinism --bursts departures,settlements`,
  `RAYON_NUM_THREADS=6`, one session).** Variant (every third four-way junction's crossings
  off, 208 toggles at 10k): trip-failure records per 1,000 residents a day, control against
  branch, 12,172 / 0 (10k baseline), 9,519 / 0 (10k fiscal stress), 14,570 / 0.014 (30k
  baseline), 12,028 / 0.007 (30k fiscal stress), 14,043 / 0 (30k arrivals). No walker fails:
  the branch's remaining 6 and 3 records over 14 days come three at a time on single days, as
  the control's do with default crossings (6, 3 and 3 at 30k baseline, fiscal stress and
  arrivals). An 11-day run of the 30k variant city logging every record (an uncommitted probe)
  finds the 6: two cars, each two retries and the watchdog's recovery, one a freight carrier
  with no road path to its border node, `u32::MAX`, sent to a border node, and one travelling
  with no plan, sent home; a 3-day run at 10k logs none. The variant's trip-failure notes are
  gone; its other notes are the default runs' 13.
  Default crossings: both pass with the same 13 notes, deterministic (repeat, 1 and 3 threads,
  reload); the branch has no trip failure (control 6, 3 and 3 at 30k) and walks shift: 30k
  baseline deliveries 117.3 to 122.4 per 1,000 buildings a day, employment 0.601 to 0.611,
  net income 8.27 to 8.82 per resident a day, bankruptcies 1.90 to 1.77; 10k fiscal-stress
  deliveries 8.48 to 8.87. Cause (inferred, not traced walker by walker): the witness takes the
  cheapest sidewalk chain to the exit (crossing where the route needs it) instead of the
  shortest connector at each node, so a walk's connector total is never longer than the old
  choice's, and the default network has incomplete junctions too (a degree-two node has one
  crossing, D8), where the old choice could also strand a walker; no other per-agent rule
  differs while a route exists.
- **`PERF-06` (same session, `RAYON_NUM_THREADS=8`, P-cores, load 1.37, C F F C).** Work counts
  identical between the binaries and exactly 3× from 10k to 30k (lane counts 16). Network tick
  ms at 10k/30k: control 0.69/1.90 and 0.44/0.49, branch 0.29/0.58 and 0.25/0.75; access egress
  0.54/1.41, 0.64/1.69 against 0.45/1.37, 0.59/1.24; ingress 0.24/0.45, 0.36/0.47 against
  0.34/0.53, 0.25/0.42. Single samples, scatter within each binary: no claim either way. The
  contract's fixture has no junction, so the witness itself is not timed there; its cost is the
  bound above, once per route.
- **Tests.** `simulation::economy::agents::tests::walk_witness`: the traced case (a walker whose
  exit needs the far sidewalk takes the longer connector across the road end; it fails under the
  old choice), a removed crossing replans round a road end without a teleport, walks identical
  for 1 and 8 workers. `tests::walk_home` (a block whose crossings are all off splits its inner
  and outer sidewalks): a walker whose shop becomes unreachable gives up and walks home; with no
  way home it is stranded, waits at its lane's end on the 5 s / 30 s / 2 min backoff with one
  record, the report gives its place, and it walks home once the crossings return; a walker
  already walking home is stranded at once; the report counts walkers per place, identical for
  1 and 8 workers. `test_walking_missing_crosswalk_route_waits_at_junction_mouth`: a walker with
  no destination and no home is stranded where it stands, one record, on its backoff.
  `nodes::sim::core::tests::stranded_fixture`: the stranded block city saved mid-backoff and
  loaded continues frame for frame as the unsaved one (walkers, timers, report); its ignored
  recorder writes the fixture `godot/tests/stranded_notice_test.gd` loads into the real game
  scene and `SimulationNode` (`./run.sh --test`).
- **Tests (`TRAFFIC-19`; each fails at `3de19c2b`).** `tests::walk_home`: a walker at a node with
  no lane takes the sidewalk it stands on (not moved), gives up the unreachable shop and walks
  home, one record; a walker at a node with no sidewalk is stranded there, reported at that node,
  plans home after 5 s, 30 s and 2 min, and walks home once the road gets sidewalks; a walker off
  every sidewalk is stranded where it stands, never moved, one `NoPosition` record; the traced
  case, an evicted walker that keeps its lane at its path end and, rehoused, walks from it to its
  new home; a crossing-free block with walkers left at every node and on sidewalks, no watchdog
  move and no step over 2 m on the road, identical for 1 and 8 workers. `stranded_fixture`:
  walkers stranded at nodes without a lane (two that took their sidewalks, one at a node with
  none) saved mid-backoff and loaded continue frame for frame; since `PERF-13`, two walkers whose
  trip ended mid-walk, one waiting at its lane's end and one behind it, do too
  (`walkers_kept_at_their_path_end_continue_across_a_save_file`, fails at `d0b29ce6`). The
  watchdog's own test now drives a car, and
  `trips::test_walking_agent_recovers_from_stale_edge_after_road_split` expects its walker at a
  dead end to turn back through the node's connector from the sidewalk it stands on.
- **Measured (round T19b, 2026-11-02; FRESH, one session; release test binaries: the control
  `br4`, `edb8a46f` with R6's variant and the probe, whose non-test Rust equals `8baa904f`'s, and
  the branch at `d4d577fb` (built before one doc comment was rewrapped) with the same; `RAYON_NUM_THREADS=6`, the default thread stack).**
  - Bulldoze probe (10k, a road every 2 game hours, 33 roads, 3 game days): the control strands
    7 walkers off the network (14 `NoPosition` records, walkers 123 to 347 m along their deleted
    roads); the branch has none: those 7 walk to a sidewalk (7 starts, 7 arrivals) and plan from
    it (walker 9880, the traced one, then walks home). At the end no walker is stranded with no
    lane, at a node or off the network, none is still walking and none waits for a home. No
    walker teleport in either binary's watchdog tally. Vehicles (`TRAFFIC-20`): control 64 cars
    sent home and 1,035 freight carriers sent to a border; branch 66 and 1,035, the runs diverging
    after the first walk.
  - 100k crossings-off variant (2,572 crossing arms toggled at build, 3 game days): runs to the
    end on the default stack (`CODE-18`; the control, run once under gdb this session, overflows
    `metrum-bg-0` at build, 156 rebuilds deep), with 1,260 routing rebuilds at build (the
    `TRAFFIC-19` control's 256 MB-stack run, historical: 2,520; superseded deferred starts run
    nothing); no watchdog verdict, no trip-failure record, 9,946 vehicle path ends short of the
    exit (that historical run: 9,946), 0 stranded, walking or waiting walkers.
  - `PERF-06` (`benchmark_agent_tick_contract`, C F F C, 5 samples a slot, `RAYON_NUM_THREADS=8`,
    P-cores, both locks, 1-minute load 1.75): work counts identical in all 20 runs. Median ms per
    slot at 10k/30k: network 0.40/0.75, 0.28/0.63, 0.33/0.72, 0.49/1.11; egress 0.84/1.44,
    0.65/1.95, 0.77/1.68, 1.05/1.46; ingress 0.25/0.53, 0.43/0.38, 0.40/0.31, 0.22/0.38. Scatter
    within each binary: no claim either way. Added per tick: one flag test per network agent.
  - Envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
    departures,settlements`, `RAYON_NUM_THREADS=6`), default crossings and the variant: all four
    runs PASS with the same 13 notes and the same values, deterministic (repeat, 1 and 3 threads,
    reload), and every day's fingerprint of every workload is identical between control and
    branch (trip failures 0 with default crossings; 6 and 3 at 30k with the variant in both). No
    envelope workload removes a road under a walker, and the waiting-for-home report is derived,
    so the economy is unchanged.
- **Tests (round T19b).** `tests::walk_home`: the bulldoze case, a walker 50 m from both nodes of
  its removed road, more than 30 m from every sidewalk end, walks to the nearest sidewalk at no
  more than the walking speed × 0.1 s a tick (over 30 m), steps onto a foot lane and walks on to its shop,
  one record, no teleport (fails at `8baa904f`: stranded in place); a walker 300 m from every
  sidewalk, beyond the bound, is stranded where it stands, never moved, reported; the traced
  eviction case now also checks the report counts the waiting walker as waiting for a home, not
  stranded, and drops it once rehoused (the category does not exist at `8baa904f`).
  `stranded_fixture`: a walker off every sidewalk in the middle of the block, saved mid-walk and
  loaded, continues frame for frame until it is on its sidewalk. `pure_job`: 10,000 chained jobs
  on a one-worker pool with a 2 MB stack run one at a time (the control aborts with a stack
  overflow). Godot `stranded_notice_test.gd`: the notice's "N residents waiting for a home"
  alone and beside the stranded count, and Rust's `waiting_for_home` on the block (0).

### Detach rule (`TRAFFIC-15`, `TRAFFIC-13`)

A car leaves the network for its destination's ingress in `try_network_detach`
(`tick/movement/network/detach.rs`), under one rule:

- It is on its planned detach lane, with a valid access plan.
- Its movement step has reached the planned detach distance. A step that ends inside the lane
  reaches the car's new `lane_d`. A step that reaches the lane's end passes every point left on
  the lane, so it reaches `length + ACCESS_LANE_D_TOLERANCE_M` (1e-4 m), the same bound the
  planner's access legality (`access/legality.rs`) accepts for `planned_detach_lane_d`. Every
  legal detach point is therefore reachable, the lane's end included, and the end-of-lane try
  runs before `handle_lane_end`.
- The route is on its last visit to the lane: no node of `current_path` is left beyond the lane's
  terminal node (`path_idx` names the next node, the lane's terminal while the car drives toward
  it, the same reading as `planned_next_connector`). A route that leaves its detach lane and comes
  back to a door behind the car does not detach on the first visit.
- A car claims the detach slot (`claim_lane_entry` on the detach lane). While another car holds
  it, the car waits at `min(planned_detach_lane_d, length)` with speed 0.

The speed pass does not brake for a detach point, mid-lane or at the lane's end: a car detaches in
the step that reaches the point, at the speed it has. Road-lane junction braking does not apply to
a car on its last visit to its detach lane either, since `planned_next_connector` finds no next
connector for it. Cost: O(1) per detach try (one terminal-node lookup), no allocation; the
end-of-lane try runs once per road-lane end event.

Before this rule a step had to end strictly inside the lane, so a door that projects onto the
lane's end (a corner store at `frontage_t` 0 seen from the opposite lane), or a step that crossed
the detach point and the lane's end together, was never reached: the car left the lane with a
finished route, replanned at the end node and drove round the block for ever. And a route that
came back to a door behind the car detached on its first visit and jumped back to the door.

Acceptance record (`TRAFFIC-15`, `TRAFFIC-13`, round R14B, 2026-10-31; commands and results, the
artifact folders stay local):

- Regressions (`agents::tests::detach`, debug test profile): `corner_store_door_at_the_lane_end_is_reached`
  drives 8 shoppers on each of 64 streets toward a corner store at `frontage_t` 0 of a 30 m
  street, whose door is the end of the lane they arrive on (`planned_detach_lane_d` = length).
  On `dev` the first shopper leaves that lane without detaching ("left its door's lane without
  detaching"); with the rule all 512 detach from that lane, and 1 and 8 workers give
  bit-identical outcomes. `looping_route_detaches_only_on_its_last_visit` attaches at 950 m of
  a 1 km lane with its door at 50 m of the same lane, route `[1, 0]`: on `dev` it detaches on
  the first tick; with the rule it drives to node 1, back to node 0 and detaches on the return.
- 100k built from scratch to day 12 (`lane_entry_audit::rings::traffic14_ring_formation`,
  release test binaries, `RAYON_NUM_THREADS=8`, cores `0,2,..,14`, one run at a time; wait-for
  cycles checked every 30 game minutes from day 1 08:00). Control: `dev` code with this round's
  diagnostics. The `TRAFFIC-15`/`TRAFFIC-13` commit alone:
  - `dev`: a 334-car ring from day 9 21:00 (absent at the day 10 07:30 check, back at 08:30,
    present at day 12 00:00). At day 12, 2,375 vehicles on the road plan a detach at their
    lane's end, which `dev` cannot reach (top targets: buildings 57645 578, 57646 555, 57644
    547, 57650 284, 57654 155); 68,955 vehicles on the road, 2,822 held at nodes, 140 at attach
    points.
  - With the rule: **0 cycles** at every check to day 12 00:00. At day 12, 491 vehicles plan a
    lane-end detach, all reachable (0 plan one beyond the end); 66,759 vehicles on the road,
    2,027 held at nodes, 60 at attach points.
- Looping routes (`TRAFFIC-13`), vehicles on the road whose remaining route visits the detach
  lane before its last visit, counted at each check: 0-2 during the `dev` build and 2-4 per
  6-hour checkpoint of the `dev` 100k day; 13 at day 12 with the rule (they now keep their
  route instead of detaching early).
- Envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
  departures,settlements`, `RAYON_NUM_THREADS=6`, same session as the `dev` control): PASS,
  determinism identical (repeat, 1 and 3 threads, reload). Doors are reached, so shopping and
  trips shift. 10k baseline out-of-stock 0.194 to 0.111, back inside its band (the `TRAFFIC-07`
  note is gone). 30k baseline: employment 0.602 to 0.623, final employment 0.544 to 0.583, net
  income 8.58 to 9.89, bankruptcies 1.65 to 1.26, deliveries 129.4 to 135.7, out-of-stock
  0.236 to 0.207, which is below its band: a new note in the good direction. 30k fiscal stress
  deliveries 10.97 to 10.90, a new note 0.1% under its band edge (10.91). Arrivals-30k:
  employment +2.3%, net income +7.4%, bankruptcies -10.2%, out-of-stock +7.4% (0.225 to
  0.242). 10k fiscal stress moves by at most 0.5% on its main metrics apart from final
  employment (0.0059 to 0.0052). 14 notes against `dev`'s 13, all of the stale baseline.
- `PERF-06` agent contract (`tools/perf_contract.py --agents`, 8 workers, cores `0,2,..,14`,
  exclusive timing lock, load average 1.7 at the start; control `dev` then the branch with both
  this rule and `TRAFFIC-16`, then the branch, then control): identical work counts in all four
  runs. Single samples, ms, control / branch / branch / control: network 10k 0.666 / 0.839 /
  0.280 / 1.226, 30k 0.840 / 0.638 / 0.620 / 2.046; egress 10k 0.540 / 0.475 / 0.485 / 0.795,
  30k 1.252 / 1.281 / 1.699 / 1.312; ingress 10k 0.705 / 0.295 / 0.521 / 0.194, 30k 0.340 /
  0.273 / 0.318 / 0.493. They scatter within each binary as widely as between them: no speed
  claim either way. The contract's fixture has no connector and no lane-end detach; the added
  work is one O(1) detach try per road-lane end event.

### Give-way on entry to a roundabout (`ROAD-62`)

Round R7c (2026-11-06, branch `port-r7c-giveway`, landed on `dev` 2026-11-06). A car entering a
[roundabout](roads.md#roundabouts-road-62) gives way to the ring, without waiting for `TRAFFIC-06`;
ordinary junctions now use the rules in [Junction Connectors](#junction-connectors).

**Data.** The connector builder gives each connector from an arm onto a ring lane a `RingEntry
{ circulating, ring_in }`: the connector from the ring lane into the same ring lane (a two-lane
ring's lanes run 1:1) and the ring lane it leaves. Both sit at the entry's node, so the rebuild that
replaces one replaces the entry too. The pair lives in a table on `LaneSystem`
(`LaneSystem::ring_entry(id)`) and `Lane::ring_entry` is a four-byte index into it: two ids on `Lane`
took every lane from 104 to 112 bytes and cost the 65,536-group transition rows 2-3.5% in L1d
misses, ring or no ring, where the index fits the struct's padding (the crosswalks' reasoning: few
lanes need it). Never saved: lanes are rebuilt on load. A retired connector clears its index; the
table's stale rows go with the next whole rebuild, as tombstoned lanes do. It is the fork's
`ControlledMovement.yields_to` restricted to ring entries; `TRAFFIC-06` can later fill the same
shape for priority roads and yield signs.

**Rule** (`ring_entry_blocker`, `tick/traffic/occupancy.rs`). An entry waits while, in last tick's
lane buckets:

- a car is on the circulating connector;
- the ring lane's head is arriving: within both bodies' half lengths + `IDM_S_MIN` + 20 km/h x
  `IDM_T_HEAD` of the lane's end (7.38 m for two cars; 5.48 m before `TRAFFIC-38`) and not
  standing at it;
- the ring lane's entry slot is blocked ("room ahead": `lane_entry_slot_clear`, the test a connector
  head makes at its exit, not the box rule the user dropped in round R14C).

`ring_entry_clear` is the same test as a yes or no. It is a pure function of the buckets: `O(log
bucket)`, no allocation, one read of the lane's index on an ordinary connector. The gap uses the ring's limit,
not the head's speed: the speed pass writes the speed column while it runs this test, so another
car's speed is not a stable input.

**Three readers.** The entry claim (`claim_connector_entry`'s candidate filter, so every connector
entry passes through it), the gridlock check (`entry_state`, which names the lane in the way) and the
speed pass's lane-end hold, which reads `entry_state` as well: a one-lane arm fans onto both lanes of a
two-lane ring, so the hold must test the claim's candidates, not the first connector. A car with no
lane at a ring node takes a road lane directly, as at any node (`first_entry_is_held`): no connector
is involved and nothing yields. Nothing but a replan after a failure puts a car there.

**Why it adds no lock.** An entry stands only for the ring lane it enters (the third hold, and the
first when the circulating car itself waits for that slot) or for a moving car (the second hold, and
the first otherwise). That is the wait a plain junction's connector head has at its exit, moved back
to the stop line, so a yielding head adds no edge to the wait-for graph that a plain junction lacks. The
head **standing** at the ring lane's end is excluded for that reason. Round R7c's first build followed
the plan's text, any head within the gap, and the populated day locked: with rings a block apart, a
link's head yielded to a ring head that was itself waiting to leave onto the opposite link, and the
pair of 3 m links, their exit connectors and the two ring lanes formed a cycle around nothing. The
check confirmed and detoured it 2,749 times in the day with 0 saturation reports, and the city
delivered 92 loads: a day that met the gate's two numbers and did not run. A standing head waits
either for the circulating connector or the ring lane's slot, which the rule tests anyway, or for
its exit, in which case it is not coming.

The ring itself can still fill: a ring locks when every head on it wants to go on and the next lane
is full, or when its exits back up. Those are ordinary `TRAFFIC-14` cycles of ring lanes and
circulating connectors, detoured through an exit or reported as usual. Giving way does not prevent
them, and does not cause them.

**Starvation** is real behaviour and is reported, not gated (the watchdog never moves a car): under
steady circulation an entry waits, and route search is free flow (`TRAFFIC-17`), so a starved entry
does not reroute. Crossing movements on the ring itself have no conflict test: the inner lane's exit
crosses the outer lane as a left turn crosses at any junction today (`TRAFFIC-09`).

Acceptance record (round R7c, 2026-11-06; release test binary of `51d68ccc`,
`traffic07_lane_entry_audit` one day at 32x, 60-minute samples, `METRUM_PERF_ROUNDABOUTS=8` on the
10k city and its 4-Lane variant, each against a ring-free run of the same city and binary; the
knob's rings go through the tool's transaction, and the prepared snapshots pass their continuation
check; artifact folders stay local):

| 10k day | 1+1, 8 rings | 1+1, no ring | 4-Lane, 8 rings (two-lane) | 4-Lane, no ring |
| --- | --- | --- | --- | --- |
| Saturation reports / detours / cycles (peak) | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| Trip failures, all / with a ring in the cause or at the car | 0 / 0 | 0 / - | 0 / 0 | 0 / - |
| Freight deliveries | 710 | 1,385 | 965 | 1,863 |
| Held at nodes, peak / end of day | 104 / 84 | 260 / 260 | 486 / 438 | 163 / 140 |
| Vehicles on lanes, peak | 2,418 | 2,869 | 3,006 | 3,082 |
| Missed turns | 0 | 0 | 65 | 10 |
| Stands at an entry: count, p50 / p95 / max (simulated s) | 1,424, 1.1 / 10.1 / 63.5 | - | 1,193, 1.1 / 12.8 / 68.8 | - |

The gate is the first two rows; the rest are measurements (`TRAFFIC-17`). A game day is 1,440
simulated seconds. The audit's oracle (`wait_cycles`, which follows a yielding head by its own test)
agrees: 0 cycles at every sample. 1, 4 and 8 workers give the same 51 report lines and the same hash
of every car's lane, distance and speed. Three days from the same snapshots: 0 / 0 / 0 and 0 / 0 on
both cities. `n` swept over 1, 2, 4, 8, 16 and 32 on both cities: 0 saturation reports, 0 detours, 0
cycles and 0 trip failures in all twelve, the 1+1 city's rings a block apart with 3.3 m links from
n = 3.

Deliveries roughly halve, and nearly all of it is one ring: the first junction in the knob's order is
the border trunk's, and that ring alone gives 769 (1+1) and 1,034 (4-Lane); 32 rings give 543 and
1,003. All border freight takes one path through it (`TRAFFIC-17`), and a plain junction has no
conflict test to pay for. It does not catch up: over three days the ring-free cities deliver 4,383 and
4,449 and clear their border queues (1 held car at the end), the 8-ring cities 2,137 and 2,851, with
66 and 588 held. A single-lane ring at 20 km/h on the only border trunk is a capacity limit of this
fixture, not a lock ([measured](#what-a-ring-carries-road-62-round-r7c2)).

Most of that is the ring, not the yielding. A measurement build with the rule switched off: 864
deliveries with the one ring, 605 with eight (710 with give-way), 1,333 on the 4-Lane city (965), and
the rings then do form cycles the check has to break: 74 and 117 detours on the 1+1 city, with held
peaks of 376 and 437 against 117 and 104. So give-way costs 11% at the one ring and 28% on the two-lane
rings, gains 17% across eight one-lane rings, and buys a ring that does not cut itself off.

Tests: `give_way_tests` (the three holds and the standing head; an ordinary connector owes nothing; a
head that enters only after the circulating car passes, 1 and 4 workers equal; the gridlock check's
wait-for edge; the fork's drain test, six uneven arms and 36 cars the long way round, on a one-lane
and a two-lane ring at 60 m, the fork's 70 m being over the conversion cap, 1 and 4 workers equal),
`roundabouts::tests` (every entry marked on 1+1, 2+2 and fan arms; an incremental rebuild),
`road_roundabouts` (a load; queues crossing two neighbouring rings both ways, the lock above).

Timing (2026-11-06 06:49, `.run.lock` and the exclusive timing lock, cores `0,2,..,14`, no cargo,
rustc, godot or restic, load 10.8 falling from the gate runs; control `6e1ebef7`, branch `51d68ccc`;
`$ARTIFACTS`-local tables): `PERF-06` (`tools/perf_contract.py --agents`, 8 workers, C B B C twice, then
12 alternating pairs of the test itself): work counts identical in every run, every row's ranges
overlap; medians of the 12 pairs, control / branch, ms: network 0.327 / 0.326 and 0.798 / 0.778 at
10k / 30k, egress 0.903 / 0.618 and 1.839 / 2.002, ingress 0.259 / 0.321 and 0.531 / 0.445. Its
fixture has no connector, so it does not reach this code. `benchmark_lane_transitions` (4 workers, 3
pairs, transition counts equal in every row), medians at 65,536 groups: clear +0.4%, merge +0.5%,
turn +1.4%, cruise -3.9%, inside the control's range or touching it; **blocked +1.8% and lateral +4.4%
outside it**. `benchmark_claim_preparation` checksums equal, 1,048,576 mixed 0.560 / 0.552 / 0.493 /
0.492 ms (C B C B). `perf_contract_day` on one private set of snapshots prepared by the control
(the control with the branch's fixture file, whose bytes key the snapshots), 8 workers, C B B C: record and work
counts identical; hourly 0.86 / 0.90 / 0.87 / 0.85 ms at 10k, 4.34 / 4.33 / 4.38 / 4.26 ms at 30k;
total 3.04 / 3.05 / 3.05 / 3.02 s and 10.60 / 10.57 / 10.57 / 10.55 s.

The rows outside spread, fixed-iteration `perf stat` of each row alone (the same test-only row filter on
both sides, C B B C): blocked 3.93 / 3.95 G instructions, 2.15-2.18 / 2.16-2.18 G cycles, overlapping;
lateral 7.19 / 7.18 G instructions, 1.176 / 1.181 G branches, 35.6 / 35.1 M L1d misses, but 2.95-2.96 /
3.05-3.07 G cycles. So lateral does no more work and takes 3.5% more cycles: a cycle profile puts
+360 of the +377 samples on `sibling_vehicle_lane_with_idx`, a function this round did not touch.
Round R7c2 tested the field shift below and it is not the cause. The whole benchmark runs 92.81 /
92.86 G instructions, cycles overlapping (39.97-40.64 / 40.20-40.51 G).

**The lateral row (round R7c2, 2026-11-06, fresh; lock, cores and workers as above).** `offset_of!`:
`Lane` is 104 bytes on both sides; only `is_fwd`, `lane_type` and `lane_idx` move, 96 / 97 / 98 to
100 / 101 / 102, with `ring_entry` at 96. A `repr(C)` build with the control's offsets and
`ring_entry` at 100 does **not** bring the row back: 65,536 groups, medians of six runs each in one
session (C, R7c's binary, the branch with this round's test code, the variant, in mirrored order):
5.234 / 5.540 / 5.231 / 5.476 ms. So the control's offsets are slow in one binary, and the moved
offsets are as fast as the control in another whose non-test source equals R7c's, with the same
instructions in the function. 17 binaries of this hot code fall into two groups, 5.16-5.22 ms and
5.34-5.56 ms, and both offset layouts appear in both (the three real control builds fast, the
control-offset variant slow, branch builds on either side); the function's address modulo 64 does
not sort them. The variant was dropped. Fixed-iteration counters on R7c's filtered builds, a fast
control and a slow branch binary (C B B C): cycles +2%, L1 load misses -2%, MITE uops
-13%, DSB uops -1%, store-forward blocks -5%, but stall cycles on L1d misses +5.6% and load-bound
cycles +5.3%. So it is no front-end loss and no extra work: the same loads overlap less well in
some link layouts. Which placement does that is not known. The row is link-layout variance of
about 5% on identical source, not a cost of the field, and it says little about either side.

### What a ring carries (`ROAD-62`, round R7c2)

Round R7c2 (2026-11-06, branch `port-r7c2-capacity`, landed on `dev` 2026-11-06). Fixture `ring_capacity_tests`: no
city, four arms, a source on every entry lane that places a car whenever the lane's entry slot is
clear, a sink near the end of each exit arm. Flows are cars per **simulated minute**, 600 s after a
120 s warm-up; the median and range of nine starts, because the symmetrical fixture settles into
different periodic orbits (one case: 72 to 82). Turns are by exit in the ring's sense of travel:
first = right, third = left. 1x is the agent step at game speed 1 (1/60 s), 32x the step of the day
runs (0.533 s). `$TEST_BINARY simulation::economy::agents::tick::ring_capacity_tests::measure_capacity
--ignored --nocapture`, `METRUM_CAPACITY_TRACE=1` for the lanes. All numbers fresh on `409272b9`;
the rule-off columns come from a measurement build that is not committed.

What the constants allow. The steady bumper gap at speed `v` under limit `v0` is `(s0 + vT) / sqrt(1
- (v / v0)^4)`, so a lane's flow `v / (L + gap)` tops out at:

| Limit | 13.89 m/s (50 km/h) | 6.00 (straight connector) | 5.56 (ring) | 4.47 (right turn) | 4.07 (ring entry and exit, 36 m) |
| --- | --- | --- | --- | --- | --- |
| Top of the curve, cars/min | 70.5 | 49.6 | 47.7 | 42.5 | 40.3 |

A queue starting from rest does not reach that on a free road: it discharges at 55.1 at 50 km/h and
40.7 (40.1-41.4) at 20 km/h. A connector is too short to settle, so a short turn runs slightly over
its figure. A ring of `a` arms whose cars each use `s` of its `a` sections carries at most `a x
lane / s`: with a lane of 49, 98 for through traffic, 65 for the third exit.

| Cars/min, all arms queued unless noted | 1x | 32x | No give-way, 1x | No give-way, 32x |
| --- | --- | --- | --- | --- |
| Road 1+1 at 50 / 20 km/h, one lane | 55.1 / 40.7 | 56.3 / 35.4 | | |
| Road 2+2 at 50 / 20 km/h, both lanes | 110.2 / 81.3 | 112.5 / 70.7 | | |
| Junction 1+1 through, one arm / four | 49.7 / 199.0 | 49.8 / 199.0 | | |
| Junction 1+1 right / left, four arms | 177.9 / 188.8 | 168.1 / 179.8 | | |
| Junction 1+1 mixed (arm's own discharge, no queue) | 220.5 | 225.0 | | |
| Junction 2+2 through, one arm / four | 99.0 / 396.2 | 95.7 / 383.1 | | |
| Junction 2+2 right / left (one lane each) | 180.1 / 197.3 | 168.9 / 192.0 | | |
| Junction 2+2 mixed (no queue) | 440.9 | 450.0 | | |
| Ring 36 m one lane, one arm through | 44.3 | 37.5 | 44.3 | 40.2 |
| through, four arms | 72.7 (72-82) | 66.4 (62-67) | 97.9 | 8.7 (8-12) |
| first exit | 140.0 (130-140) | 146.3 (135-146) | 177.1 | 160.7 |
| third exit | 51.9 (51-58) | 43.5 (43-47) | 10.5 (8-12) | 8.3 |
| mixed, a third each | 66.7 (66-68) | 56.6 (56-57) | 97.9 | 9.6 (8-40) |
| Ring 50 m two lanes, one arm through | 90.5 | 82.7 | 92.3 | 89.2 |
| through, four arms | 143.2 (138-146) | 132.3 (124-133) | 140 (108-194) | 41.5 (20-80) |
| first exit (arm's own discharge, no queue) | 220.4 | 225.0 | 220.5 | 225.0 |
| third exit (inner lane only) | 54.3 (54-58) | 39.4 (34-42) | 11.1 | 8.4 |
| mixed | 132.0 (132-135) | 117.0 (115-122) | 157 (141-172) | 138 (126-146) |
| Ring 50 m, 2+2 and 1+1 arms (the fan), through / mixed | 152.7 / 115.7 | 128.7 / 103.4 | 191 / 177 | 113 / 77 |

**One stream.** A single arm on a ring is what a plain right turn is: 44.3 against 44.5, because
every car entering a ring makes a right turn on a 4.07 m/s connector. Removing either the connector
speed or give-way alone changes nothing at 1x, removing both gives 49.0, a straight connector's
figure: the third hold, read at the line 9.5 m before the ring lane, lands on the same headway.

**All arms.** Without give-way a ring reaches its bound (97.9, a lane of 49). With it the ring lanes
are not full: in the mixed case they run 33.8 cars/min at 5.0 m/s, 71% of a lane, and the entries
stand. A trace of the heads at the line, through traffic at 1x: 82% of the ticks wait for a car on
the circulating connector, 13% for an arriving head, 4% for their own connector, 1% free. That
first hold closes for the whole connector, 10.75 m on the 36 m ring and 15-17.5 m on the 50 m, 2 to
3 s a car. Each hold switched off alone, in a measurement build, through / mixed at 1x:

| One lane | Rule | No circulating hold | No arriving-head hold | No slot hold | No rule |
| --- | --- | --- | --- | --- | --- |
| through | 72.7 | 88.3 | 87.5 | 81.4 | 97.9 |
| mixed | 66.7 | 89.9 | 77.5 | 78.4 | 97.9 |
| first exit | 140.0 | 140.0 | 177.2 | 158.7 | 177.1 |

So the rule takes a quarter to a third of a saturated ring and is what keeps it running: without it
the third exit falls to 10, and at 32x the one-lane ring's through and mixed cases fall to about 9. The first
exit's whole loss is the arriving head that leaves anyway (R7c's decision 8).

The city is less sensitive to any one hold than the fixture: a one-ring day from the same snapshot with one hold off gives 791, 830 and 841 deliveries on 1+1
(rule 769) and 1,114, 1,171 and 1,075 on 4-Lane (rule 1,034), 0 detours each; all three off 471 with
17 detours, and 1,243. R7c's rule-off day (864) was prepared without the rule as well, so the two
differ; days with the rule off are not stable. No hold brings the trunk near the ring-free 1,385 and
1,863.

What was ruled out, each on the same fixture: entry and exit connectors raised to 6 m/s: mixed 67.8,
through 82 (66-82), ranges overlapping; braking at ring nodes removed: 74.6 and 66.8, inside the ranges; lane-end
claims: 0 lost at 1x, 60 of 2,300 at 32x; a connector head waiting at the ring lane's slot: 5,464
ticks over 2,888 exits at 1x, 0.03 s a car; the fan: no loss of its own. **No defect was found on
ring lanes or connectors**, so nothing outside test code changed. Ring connectors do allow 6 m/s, 21.6
km/h, over 40% of the ring, above the ring's limit; it does not limit anything.

**Two lanes against one.** A two-lane ring carries twice a one-lane ring: 2.04 for one stream, 1.97
through, 1.98 mixed at 1x; 2.2, 2.0, 2.1 at 32x. The third exit, on one lane by construction, gains
nothing.

**What a plain junction does.** Four crossing through streams carry 199.0, exactly four times one
stream: they drive through each other. That is the missing conflict of `TRAFFIC-09`, not capacity.
Only two opposing streams can run at once, 99.4, before any lost time, so a one-lane ring's 72.7
through is about three quarters of what a crossing with conflicts could carry at best.

**The game speed.** At 32x the step is 0.533 s and a slot test reads the last tick, so one stream
onto a 4.07 m/s connector takes exactly three ticks a car: 37.5. At 6 m/s it gets 47.0. Speeds 1 to
16 give 44.3 to 46.9, 32 gives 37.5. A plain through stream does not lose (49.7, 49.8).

**The city.** `METRUM_AUDIT_JUNCTION=<nodes>` on `traffic07_lane_entry_audit` counts cars into each
connector by game hour (fresh, 32x, R7c's snapshots; a game day is 24 simulated minutes):

| Trunk junction, one day | 1+1, plain | 1+1, one ring | 4-Lane, plain | 4-Lane, one ring |
| --- | --- | --- | --- | --- |
| Deliveries | 1,385 | 769 | 1,863 | 1,034 |
| Those whose carrier crossed it | 1,221 (88%) | 610 (79%) | 1,703 (91%) | 875 (85%) |
| Cars through it (ring: entries), per minute | 2,853, 119 | 1,517, 63 | 3,751, 156 | 1,934, 81 |
| In from the trunk | 1,090 | 580 | 1,655 | 519 |

Every ring-free delivery but the local ones crosses this one node. With a ring the entries are flat
at every hour of the day, the trunk's lane holds 136-159 cars at all 24 hours (the 4-Lane city's
141-168) and the row's arm up to 122: **the ring is saturated all day**, at 63 cars a minute against
the fixture's 57-66 at 32x, and 70.5 at 1x against 67-73. The fixture and the city agree. Offering
the ring-free day's movements to the fixture in steps (`measure_city_movements`) gives the ceiling for
that traffic: the plain junction takes all of 140 to 150 a minute, a one-lane ring 47-50 at 1x and
39-40 at 32x, a two-lane ring with lanes used evenly about 110-125 at 1x and at best 110 at 32x,
unstable above that, against 119 and 156 wanted.
40% of the plain day's movements are third exits, and in the city routes then shift off them (free
flow costs the longer ring): the row's arm, 37 cars a day plain, sends 423 with a ring.

**Why two lanes lose as much as one in the city.** They are not used. 4-Lane trunk, one ring: the inner
lane carries 436 entries with a queue of 141-168, the outer 83 with a queue of at most 11. The ring's
exits to a two-lane arm run 1:1 (D10), so `preferred_entry_lanes` follows the route through the ring
to the next turn off it, and the block after the first exit needs the left lane. At a plain junction
the turn fans onto both target lanes and the choice ends there. The plan expected no preference. A
measurement build that stops the preference at a ring: both trunk lanes queue (782 and 473 entries),
ring entries 2,791 a day, 116 a minute, the fixture's figure and 1.84 times the one-lane ring;
deliveries 1,246; but 3,298 missed turns against 20, since those cars then stand in the wrong lane on a
short block. So not a fix: the capacity exists and the lane rule keeps it out of reach on this grid.

**Without the trunk junction.** `METRUM_PERF_RINGS_SKIP_TRUNK=1` leaves the junctions next to a border
plain; D17's default is unchanged (fresh: 710 and 965 again, hashes `9d1150dd...`, `14f11455...`).
One day at 32x, 8 workers:

| 10k day | 1+1, 1 ring | 1+1, 8 rings | 1+1, no ring | 4-Lane, 1 ring | 4-Lane, 8 rings | 4-Lane, no ring |
| --- | --- | --- | --- | --- | --- | --- |
| Saturation reports / detours / cycles | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| Trip failures, all / ring | 0 / 0 | 0 / 0 | 0 / - | 0 / 0 | 0 / 0 | 0 / - |
| Freight deliveries | 1,419 | 1,421 | 1,385 | 1,759 | 1,909 | 1,863 |
| Held at nodes, peak / end | 283 / 283 | 321 / 321 | 260 / 260 | 163 / 147 | 129 / 62 | 163 / 140 |
| Vehicles on lanes, peak | 2,896 | 3,134 | 2,869 | 3,098 | 3,202 | 3,082 |
| Missed turns | 0 | 0 | 0 | 148 | 199 | 10 |
| Cars into the rings | 51 | 1,704 | - | 126 | 1,094 | - |
| Stands at an entry: count, p50 / p95 / max (s) | 6, 0.5 / 0.5 / 0.5 | 557, 1.1 / 5.9 / 97.0 | - | 12, 1.1 / 3.2 / 4.8 | 193, 1.1 / 5.3 / 29.9 | - |

So the rings elsewhere cost nothing; the loss is the one ring on the one junction the city's freight
crosses. The single ring takes almost no traffic in either run, so that column says little. The
4-Lane city's missed turns rise, 148 and 199 against 10: rings on a grid of 30-40 m links, a
measurement.

**Game speed in the day.** R7c's table is at 32x. The same snapshots at 1x (86,400 frames): 1,386 no
ring, 826 one ring, 780 eight on 1+1; 1,889, 1,138, 1,062 on 4-Lane. The ring-free city moves 0-1.4%,
the rings 7-10%, so the 32x table understates a ring by that much, and the ratio is still 56-60%.

Not known: how the rule's windows would behave at other ring sizes (only 36 m and 50 m ran); what a
junction with `TRAFFIC-09` conflicts would carry on the trunk (the 99.4 is an upper bound, not a
measurement); what `TRAFFIC-17` routing would do to the trunk's load, since a single border trunk has no
other way in.

### Gridlock check (`TRAFFIC-14`)

A deterministic wait-for cycle check (`tick/gridlock.rs`, `AgentSystem::check_gridlock`) runs in
the SIM-02 fixed slot `gridlock check`, slot 4 of every game minute
([`simulation.md`](simulation.md#scheduler)), after the frame's agent tick. Contract:

- **Graph.** A lane waits when its head car (the last bucket entry, not a lane-change ghost) is a
  car in network or junction transit standing at the lane's end (within 0.05 m; a waiting head is
  placed at the end exactly) and the entry it needs next fails the test movement makes:
  - a connector head waits for its exit lane while the exit's entry slot is blocked
    (`exit_connector_lane`'s test);
  - a road-lane head reads its next target from its route as the speed pass does
    (`planned_next_target`, the road edge of its next path node or its zero-hop detach lane). A
    direct pass-through lane is tested by its entry slot; otherwise the connectors leading there
    (only the shortest ones toward an edge, as the claim keeps them) are tested in successor
    order: the head waits only when every one fails, for the first one's connector. A connector's
    test is its entry slot (`lane_entry_slot_clear`), as the claim's, and on a ring entry the
    [give-way test](#give-way-on-entry-to-a-roundabout-road-62) too; a head that yields waits for
    the lane that test names, the ring's, not for its own connector.

  Each lane waits for at most one lane, so the graph is functional: one walk per waiting lane,
  stamped with the check number and its start lane, finds every cycle once. Inputs are the lane
  buckets the last tick left (`rebuild_lanes` at the tick's end); the check is skipped while the
  bucket snapshot does not describe the current lanes. Parked and stored-off-map vehicles have
  no lane-bucket entries. A pull-out held by `ACCESS_LANE_ATTACH_PENDING` has no current lane;
  it is an entry wait and cannot supply a wait-for edge or confirm a cycle by itself. Nor do the
  player's vehicle, or a car beside it on its way past, which stand in mid-lane. The check needs no edge
  for them: the player waits for nobody, and a car on its way past goes before one that joins
  ([external vehicles](#external-vehicles), `TRAFFIC-59`).
- **Confirmation.** A cycle's identity is its lanes, rotated to start at the lowest lane id, plus
  every car on them as (agent handle, lane distance bits) in bucket order. A cycle is confirmed
  when the previous check held one with the same lanes and the same cars at the same distances:
  the same lanes, and no car in it moved. Exact comparison, no hash.
- **Detour.** For each confirmed cycle, in the order the walk found them, the road-lane heads of
  the cycle are ordered by the slot their head was first seen waiting (per-lane stamps carried
  from check to check while the same head waits), then by agent index. The first of them with a
  way out detours: another successor of its lane, toward an edge other than its planned one,
  whose entry passes the normal entry test now, queried in successor order, gets one route
  query from that exit's end to the car's destination (`plan_network_replan` for a
  building, `plan_border_network_replan` for a border-bound truck), with the exit as the incoming
  edge so turn rules apply. On success the remaining route becomes the junction, the exit's end
  and the planned route, with the planned detach; the car keeps standing and enters on a later
  tick through the normal speed pass and claim. Nothing is moved, despawned or timed out.
  Parking-bound cars use the existing parking endpoint override to retain the reserved bay's
  driveway, custody and reservation. Route replacement also clamps the saved preparation budget
  to the new route's guaranteed storage. This adds O(1) endpoint work per attempted detour,
  allocation-free; the check's scan/walk bounds and single route query remain unchanged.
  Connector heads never detour. A connector exists only for a turn the node's lane rules allow,
  so a detour never takes a banned turn.
- **Report.** A confirmed cycle with no such head is genuine saturation: it stays locked and its
  junctions (connector nodes and the terminal nodes of its road lanes) are reported, ascending
  and unique, in `GridlockReport::junctions`, with the counts of waiting lanes, cycles,
  confirmed and saturated cycles and the totals of detours and saturation reports. The bridge
  exposes it as `SimulationNode::get_gridlock_report()` (`junctions`, `positions` and the counts),
  read from the render snapshot (each frame copies the counts and the live junctions with their
  positions into the snapshot's recycled buffers, O(reported junctions), so the bridge never
  waits for the core). The game's `GridlockDisplay` (`godot/scripts/renderers/gridlock_display.gd`)
  reads it twice a second and, only when the junctions change, rings each reported junction; the
  [city's phone](ui.md) tells of them, "Traffic is stuck" (`city_to_do.gd`); GDScript decides nothing.
- **Cost.** Per check O(lanes / p) for the head scan (Rayon, 4,096 lanes a task; O(node degree)
  per head at its lane's end; the waiting heads' stamps are updated in the same pass), one
  serial O(lanes) pass over the flat waited-for array to start the walks, O(waiting lanes) for
  the walks, O(cars in cycles) for the fingerprints and one route query per detour. The
  per-lane arrays (waited-for lane, walk stamps, head stamps) are sized when the lane count or
  `LaneSystem::revision` changes, which also forgets the previous cycles; scratch keeps its
  capacity, so a steady state allocates nothing. A detour allocates its new route.
- **Save** (save format 109, [`simulation.md`](simulation.md#save-bytes-road-68-k16)). One
  `gridlock_state` row holds what the next check needs, never the per-lane arrays: the report,
  the stamps of the lanes whose head waited at the last check (lane, head handle, slot first seen
  waiting) and that check's cycles (lanes per cycle; lane and car count per cycle lane; handle
  and distance bits per car), packed little-endian. Lane ids are saved live and mapped on load
  through the lane-reference restore's map (a missing lane fails the load); each cycle is
  rotated back to start at its lowest loaded lane, its per-lane car groups with it; junctions
  are saved in saved node ids. A checker bound to other lanes than the save writes (a topology
  edit since the last check) saves no heads and no cycles, as its next check would forget them.
  Save O(lanes) for the stamps plus O(heads + cycle lanes + cycle cars) bytes; load O(heads +
  cycle lanes + cycle cars), one map lookup per saved lane; the arrays are sized when the loaded
  lanes are bound (`prepare_loaded_tick`).

Acceptance record (`TRAFFIC-14`, round R14D, 2026-10-31; branch `port-r14d`: `TRAFFIC-16`, the
check without the box rule, save format 109, the notice; release test binaries,
`RAYON_NUM_THREADS=8`, cores `0,2,..,14`, one run at a time, nothing else building or running;
control `dev` `bcbb148f`; the artifact folders stay local):

- Ring fixture: `traffic14_ring_with_exits_detours_out_of_its_lock` 13 detours in 60 checks, no
  cycle confirmed at two checks in a row, cars moving after every detour, 0 saturation reports,
  1 and 8 workers bit-identical; `traffic14_ring_without_exits_stays_locked_and_reports_saturation`
  0 detours, corners 0-3 reported (51 saturation reports), nobody moves after the lock, no car
  removed; `traffic14_gridlock_check_continues_across_a_reload` (now through the save file's
  `gridlock_state` row) matches the continuous run. Whole city:
  `traffic14_saturated_ring_continues_across_a_save_file` (a ring of four one-way roads in a 2 km
  world, 550 trucks, locked and reported at frame 1,103) saved one frame after a check, loaded,
  equals the unsaved city in reports and every car's lane, distance and speed bits at the next
  three checks.
- 100k city from scratch to day 12 (`traffic14_ring_formation`): the check commit's build and the
  final build print the same 523 `TRAFFIC14` lines, field for field apart from timings, as round
  R14C's build without the box rule: the R14B column cycle forms at day 10 and every confirmed
  one is detoured (21 detours, 18 on day 10 and 3 on day 11), 0 saturation reports, no cycle at
  day 12; day 12 71,336 cars on road, 1,485 held at nodes, 196 at attach points (`dev`: 66,759 /
  2,027 / 60, no cycle).
- Check cost at 100k (184,092 lanes, up to 5,300 waiting at a check), in frame
  (`FrameStepReport::gridlock_ms`, the final build's formation run, quiet machine): mean 0.21 ms
  on day 1, 0.32 on day 3, 0.63 on day 5, 0.68-0.71 ms on days 6-12; worst single check 1.51 ms
  (day 3), 6 of 15,302 checks took more than 1 ms (1.01-1.51 ms). Isolated
  (`traffic14_gridlock_check_cost` on a day-12 snapshot the final build prepared, 64 checks on the
  standing city, load average 3.5): median 0.28 ms, min 0.19, max 0.58. One profile (`perf record`,
  2,000 checks on the same city, median 0.32 ms, max 0.64 ms): of the check's own samples, reading
  the waiting heads' next targets (`planned_next_target`, `head_target`) takes 48%, the head scan
  and walks (`check_gridlock`) 32%, the entry tests (`entry_state`) 19%. No isolated check
  reaches 1 ms, so the six in-frame checks over it are not reproduced by the check's own work;
  they are unexplained (contention with the frame's other work is the likely cause, not shown).
- 1-day 100k audit of the snapshot `dev` built (`traffic07_lane_entry_audit`, 32×, 6-hour
  checkpoints; a format-108 snapshot, so the check commit's build, whose simulation the final
  build's equals), check build / `dev`: 0 lanes over capacity and 0 stacked cars at every
  checkpoint in both; unmoved cars reporting more than 0.5 m/s 35-56 (connector heads at their
  connector's end but one; heads that lost an entry claim in the sampled frame, `TRAFFIC-18`) /
  1,648-1,728; cars unmoved per 6 hours 26,152-28,428 / 28,904-30,327; 0 cycles at every
  checkpoint.
- Envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
  departures,settlements`, `RAYON_NUM_THREADS=6`, same session, final build against `dev`): both
  PASS and deterministic (repeat, 1 and 3 threads, reload); the control's metrics equal round
  R14C's control and the final build's equal R14C's build without the box rule, workload for
  workload. 13 notes against 14, the same metrics, every shift the `TRAFFIC-16` one (heads start
  from 0 at saturated junctions): 30k baseline deliveries 135.7 to 117.3, employment 0.623 to
  0.601, final employment 0.583 to 0.520, net income 9.89 to 8.27, bankruptcies 1.26 to 1.90 (all
  outside the band on `dev` already), out-of-stock 0.207 to 0.265 (back inside the band: the
  14th note goes); 30k arrivals deliveries 126.2 to 122.4; 10k fiscal stress deliveries 8.67 to
  8.48; 10k baseline deliveries 173.4 to 174.0; the other metrics move by at most 0.4%.
- `PERF-06` agent contract (`tools/perf_contract.py --agents`, 8 workers, cores `0,2,..,14`,
  exclusive timing lock, load average 1.5 at 19:46; control, final, final, control): identical
  work counts in all four runs. Single samples, ms: network 10k 0.320 / 0.243 / 0.452 / 0.505,
  30k 0.705 / 0.935 / 0.613 / 0.689; egress 10k 0.904 / 1.278 / 0.796 / 0.851, 30k 2.399 /
  1.293 / 1.658 / 1.651; ingress 10k 0.955 / 0.409 / 0.302 / 0.202, 30k 0.614 / 0.622 / 0.590 /
  0.365. They scatter within a binary as widely as between binaries: no speed claim. The
  contract's fixture has no connector, so `TRAFFIC-16`'s brake does not run in it, and the
  gridlock check is not part of the agent tick.
- Gates: `cargo clippy --all-targets` warning set equal to `dev` `bcbb148f`'s (59, diffed by file
  and message); `./run.sh --test` exit 0 (debug `cargo test --lib` 1,858 passed, 0 failed, 184
  ignored; every headless and rendered Godot script passed, `gridlock_notice_test` included).

Earlier record (round R14C, 2026-10-31; branch `port-r14c`, kept as evidence; release test
binaries, `RAYON_NUM_THREADS=8`, cores `0,2,..,14`, one run at a time; the artifact folders stay
local). Builds: control `dev` `bcbb148f`; box rule; box rule + `TRAFFIC-16`; final = box rule +
`TRAFFIC-16` + the check; and a variant without the box rule (`TRAFFIC-16` + the check).

- Ring fixture (`movement_pass::ring_tests`): `traffic14_ring_with_exits_detours_out_of_its_lock`
  (an escape spur at every corner, 60 one-minute checks): the ring locks at the fourth check, is
  confirmed and detoured at the fifth, and keeps re-forming as the corners refill it; 20 detours,
  each confirmed cycle detoured at its confirming check (no cycle confirmed at two checks in a
  row), cars moving in the interval after each detour, 0 saturation reports, 1 and 8 workers
  bit-identical. `traffic14_ring_without_exits_stays_locked_and_reports_saturation`: confirmed
  from the fifth check, 0 detours, corners 0-3 reported, nobody moves, no car removed.
  `traffic14_gridlock_check_continues_across_a_reload`: a restore between two checks matches the
  continuous run. Without the box rule the fixture's exits test detours 13 times and the locked
  test reports corners 0-3 as well.
- 100k city built from scratch to day 12 (`traffic14_ring_formation`, 30-minute checks):

  | build | wait-for cycles | detours / saturation reports | day 12: on road / held at nodes / held at attach points |
  | --- | --- | --- | --- |
  | `dev` control | 0 at every check | n/a | 66,759 / 2,027 / 60 |
  | box rule | 0 | n/a | 68,436 / 3,652 / 371 |
  | box rule + `TRAFFIC-16` | 0 | n/a | 70,575 / 3,710 / 376 |
  | final | 0 | 0 / 0 | 70,575 / 3,710 / 376 |
  | `TRAFFIC-16` + check, no box rule | the 1,690-car column cycle of round R14B forms at day 10 10:00-23:30 and keeps re-forming while it crawls; every confirmed one is detoured | 21 / 0 (18 on day 10, 3 on day 11) | 71,336 / 1,485 / 196 |

  The final build's check lines are identical, field for field apart from timings, before and
  after the cost refactor below. In the variant the column ring is a slowly moving cycle: the
  diagnostic sees it at 25 half-hour samples, the check confirms it only when nobody moved for a
  minute, and detours it then, so no locked cycle outlives two check intervals.
- Check cost at 100k (184,092 lanes, 5,000-6,600 waiting at a check): in frame
  (`FrameStepReport::gridlock_ms`, the formation run), variant without the box rule, a quiet
  machine: mean 0.21 ms on day 1, 0.69-0.74 ms on days 6-12, worst single check 1.64 ms. Final
  build: 0.24 ms on day 1, 0.79-1.14 ms on days 5-12 with worst checks of 2.9-4.6 ms; that run
  overlapped two release builds and its timings are not acceptance. Isolated
  (`traffic14_gridlock_check_cost`, the day-12 snapshot, 64 checks on the standing city, load
  average 5.6): median 0.34 ms, min 0.25, max 0.93; before the cost refactor (head stamps moved
  into the parallel scan, lane fields tested before agent columns) 0.52 / 0.36 / 1.39. The mean
  meets the 1 ms target; single checks do not always.
- 1-day 100k audit of the snapshot the control built (`traffic07_lane_entry_audit`, 32×, 6-hour
  checkpoints), control / box rule / final: 0 lanes over capacity and 0 stacked cars at every
  checkpoint in all three; unmoved cars reporting more than 0.5 m/s 1,648-1,728 / 2,355-2,625 /
  1-2; cars unmoved per 6 hours 28,904-30,327 / 40,201-45,785 / 40,058-45,882; 0 cycles.
- Envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
  departures,settlements`, `RAYON_NUM_THREADS=6`, same session): PASS and deterministic
  (repeat, 1 and 3 threads, reload) for control, box rule and final. The box rule's cost is
  above. `TRAFFIC-16` on top of it: 30k baseline deliveries 79.8 to 75.8, arrivals 60.9 to 70.1.
  Variant without the box rule (envelope only): 13 notes; 10k baseline unchanged (deliveries
  173.4 to 174.0); 30k baseline deliveries 135.7 to 117.3, net income 9.89 to 8.27,
  bankruptcies 1.26 to 1.90, final employment 0.583 to 0.520, the `TRAFFIC-16` shift round R14B
  measured.
- `PERF-06` agent contract (`tools/perf_contract.py --agents`, 8 workers, cores `0,2,..,14`,
  exclusive timing lock, load average 1.6; control, final, final, control): identical work
  counts in all four runs. Single samples, ms: network 10k 0.556 / 0.395 / 0.252 / 0.293, 30k
  1.007 / 0.647 / 0.730 / 0.599; egress 10k 0.598 / 0.487 / 0.483 / 0.490, 30k 1.441 / 1.687 /
  1.275 / 1.233; ingress 10k 0.249 / 0.300 / 0.365 / 0.264, 30k 0.310 / 0.509 / 0.568 / 0.427.
  They scatter within a binary as widely as between binaries: no speed claim. The contract's
  fixture has no connector, so the box rule's test does not run in it.

The `junction_connectors` debug view's stall detector (`agents/junction_stalls.rs`) is a separate
observer: it reports single cars that stand on a connector, not cycles, and runs only while the
view is on.

### Congestion-aware car routing (`TRAFFIC-17`)

Cars route on a second car metric that adds measured lane delay to the free-flow edge cost.
Everything the economy prices stays on the free-flow metric and its revisions
([`entrance_and_exit.md`](entrance_and_exit.md#cch-routing-performance-track-net-02net-05)), so
a new congestion metric reprices nothing. Round T1, landed on `dev` 2026-11-15 with every reviewed parameter as built (user decision).

**Signal.** The frontage pass's per-second lane aggregation (car speeds summed per lane in agent
order, worker-independent) also updates `Lane::route_delay_s`: raw = observed lane time at the
mean car speed (floored at 1 m/s) minus the free-flow lane time, clamped to
`ROUTE_DELAY_CAP_S` (120 s), 0 with no car on the lane; smoothed with 15/16 kept per simulated
second (time constant about 15.5 s). Foot lanes, connectors and degenerate lanes read 0. The
frontage delay keeps its own rule (retain 0.75, cap 30 s). One more multiply-add per lane per
second, no new pass.

**Weights.** One per edge direction: the edge's `base_cost` plus the mean `route_delay_s` of its
live vehicle lanes in that direction (`LaneSystem::edge_lanes`), `base_cost` alone without
lanes. Edges in id order, O((edges + lanes) / p), into a reused buffer. With every delay 0 the
congestion metric equals the free-flow car profile bit for bit.

**Metric.** `CchGraph` keeps one more car metric (`congested`), customized through the same
function as the free-flow profiles (base transitions, then lower triangles, serial,
O(base arcs + triangles), allocation-free into a displaced metric's storage) from the directed
weights. The inputs fixed for a build (base arcs with their road direction, triangles, edge
lengths) are shared with jobs through one `Arc`. Adoption advances only `congestion_revision`,
which only the retained route sweeps (`CchQueryScratch`) read; `metric_revision`,
`build_generation`, the frontage revisions and every economy cache key are untouched.

**Readers.** Only car route materialization reads it (`RouteMetric::Congested` through
`TripQueryScratch::network_path` and `cch_cost`): trip paths, border and immigration trips,
network replans, freight carriers' border replans, parking legs and the gridlock detour, which
calls the replan planners. Candidate pricing (`combine`, shared with commute quotes and
`SharedNetworkQuotes`), freight and customer quotes, supplier and door tables, border sweeps,
commute bounds, bucket joins, flow fields and demand planning read free flow. A replan compares
its doors on congested costs; a new trip picks doors and mode on free-flow quotes and routes the
chosen pair on congested costs. Once a congestion metric is adopted, car trips no longer take the
free-flow car flow-field shortcut (one CCH point query instead); walkers keep it. Walking routes
never read the car metric.

**Cadence (SIM-02 pure job).** `congestion routing` is the first declared `PureJob` kind:
`period` a quarter hour, launch at minute 7 slot 12 of each quarter (`CONGESTION_LAUNCH_SLOT`:
hour minutes 7, 22, 37, 52), adoption 80 slots (5 game minutes) later
(`CONGESTION_LATENCY`). The launch snapshots the weights and starts the customization on the
background pool; the adoption swaps it in (O(1)). Before a frame enters the pools it advances a
copy of the clock to its last slot and, when a pending job is adopted in that range, waits for
it there (`FrameStepReport::congestion_wait_ms`); a launch whose adoption slot the same frame
reaches, or a slot stepped outside a frame, customizes in the slot. Both are the same pure
function: no result depends on the worker count, the job's speed or the frame split.
Adoption triggers no replan; cars replan only on their existing events.

**Rebuilds.** A routing rebuild (the D7 job, a frame's dirty chunks, an editor rebuild) leaves
the new hierarchy without a congestion metric, and a job launched on the old one is dropped at
its adoption (build generation). The first running frame after it customizes one
synchronously from the lanes' current delays (`TransitNetwork::refresh_congestion`, after the
frame's pathing rebuild), so edited roads' new lanes read 0 and unchanged roads keep their
measured delay. A new game gets its first metric the same way.

**Save (format 119).** `saved_lanes.route_delay_s` keeps the smoother; one `congestion_routing`
row keeps the adopted metric's weights and, while a job is pending, its snapshot and adoption
slot (f32 little-endian, two per saved edge). A load customizes both again; the loaded game
adopts at the same slot and routes bit for bit like the saved one. Format 118, the format
before it, still loads by the user's request (2026-11-15, `PRE_CONGESTION_SAVE_VERSION`, one
version branch in the loader): every lane's `route_delay_s` is 0 and there is no congestion
state, so the first running frame customizes a metric equal to free flow and the first
periodic adoption brings measured delays. Tests: a played starter town stored as format 118
continues identically for 1 and 8 workers (`a_format_118_save_loads_on_free_flow_and_continues_alike_for_one_and_eight_workers`);
the ignored `a_format_118_save_of_the_pre_change_build_loads_and_continues`
(`METRUM_LEGACY_SAVE`, a copy) passed on the Kuopio reference city saved by `dev` 46aea5b1; the
committed format-118 Kuopio fixture keeps loading in its own tests.

**Measurements (round T1, 2026-11-15, freshly run).** Release test binaries of `dev` 46aea5b1
(control) and round T1 (`9d6e66d4`), eight workers on the performance cores.

- Customize (one car metric, median of 21 into a displaced metric): the 30k fixture's graph (713
  nodes, 1,342 edges, 57,481 filled arcs) 1.46 ms (max 2.86); the player's Kuopio save (139
  nodes, 194 edges) 0.03 ms. The bound stays O(base arcs + triangles) a job, one job a quarter
  hour; 1M customize scaling is deferred by the user (2026-11-15): the largest real city is a
  few thousand agents.
- `NET-09` partial customization, evaluated (`congestion_statistics_on_a_saved_city`, the 30k
  fixture at 32× for 6 game hours, 24 adoptions): of 2,684 edge directions 2,651-2,670 change
  bitwise between adoptions (the smoothed delays decay continuously), 666-858 by more than
  0.5 s and 151-279 by more than 2 s; 1,432-1,866 carry more than 0.5 s of delay and some
  reach the 120 s cap. Partial customization helps only with quantized weights, and the
  changed arcs are spread over the city. Not built.
- Frame cost at 30k 32× (same probe): 48 slot calls, median 0.042 ms, max 0.25 ms; no frame
  waited for a job.
- SIM-02 envelope and determinism gate (`tools/sim02_gate.py envelope determinism`, both
  binaries): the branch passes with no note (the control keeps its `fiscal_stress-10000` final
  employment note); determinism has no difference on reload, repeat, 1 and 3 threads. Car routes
  change by design, so every day fingerprint downstream of car trips differs from the control's.
  Against the control: 30k baseline net income +3.5%, deliveries +1.0%, employment +0.7%,
  bankruptcies -15%, out of stock -1.9%; 10k baseline deliveries +0.6%, the rest within 0.1%.
- `PERF-07` session (`./run.sh --timing --level F`, `$ARTIFACTS/art-t1-timing`): 30k 32× C B B
  C means 4.373 / 4.463 ms (+2.1%, tolerance 2.8%), p99 +2.7%, components level; the known
  `PERF-17` exception on both sides. 30k 1× (control one day, branch two): mean 2.202 / 2.282
  ms (+3.6%, tolerance 3.4%, the first branch day noisy), p99 +7.1% (level), agent +3.9% and
  snapshot +3.4% (level); the branch misses the 8 ms acceptance on the worst unpreempted frame,
  8.34 and 8.38 ms on both days, against the control's 7.62. That frame is day 12 minute 844
  (both days): a demand spawn (3.7 ms) beside a 3.1-3.3 ms render snapshot, with 0.4 ms of other
  slot work; the control's worst is the same kind (minute 364, 3.4 + 2.6 ms). Congested routing
  changes the city's course, so the spawn falls on another frame; the congestion code itself is
  not in that frame. The 1× rows again on a quiet machine (`--rerun`, 18:25-18:36, after the
  backup window): control 2.230 ms mean, branch 2.285 / 2.298 (+2.7%, tolerance 1.7%, worse),
  p99 +0.9% and p99.9 -0.5% (level), agent +3.3% (tolerance 3.1%, worse), snapshot +2.2%
  (level); worst unpreempted 7.51 against 8.25 / 8.35 ms, again day 12 minute 844, where the
  branch's spawn costs 3.4 ms and its snapshot 3.1 ms against the control's 1.3 and 2.4 ms at
  that minute. The branch's prepared city differs from the control's (its 12 days ran with
  congested routing): 20,900 employed against 20,538 (+1.8%), so the frames carry more cars;
  the render snapshot, which no part of this change touches, grows +2.2-3.4% with the agent
  tick. Matched city (`$ARTIFACTS/art-t1-samecity`, 18:39-18:49): the branch binary on the
  control's own 30k city (its format-118 snapshot given the branch's schema and key, so the
  congestion metric starts at free flow and its first adoption comes at minute 7 of the first
  quarter hour): control 2.246 ms mean, branch 2.223 / 2.213 (-1.3%, level), agent -1.5%,
  snapshot -0.9%, p99 -0.3%, worst unpreempted 7.88 against 7.79 / 7.54 ms: both pass. The
  frame cost of the code is below the noise at 30k 1×; the miss on the branch's own fixture is
  the busier city its 12 prepared days of congested routing produce. The first frame after the
  load customizes the congestion metric in its pathing stage (`max_pathing_ms` 2.57 against
  0.33), once. The user accepted the fixture city's workload change on 2026-11-15 as a
  recorded exception ([`TRAFFIC-17`](roadmap.md)).
- Landing verification (2026-11-15, rebased onto `dev` 4b5ba460 with `CODE-33`): the SIM-02
  envelope and determinism gate is identical to the pre-rebase tip's in every day fingerprint
  and day record; L session `$ARTIFACTS/art-land-timing`: 30k 32× level (+1.0%), 30k 1× on the
  own fixture +3.2% mean on a noisy evening (the control's own worst unpreempted frame 8.16 ms);
  matched city against `dev` (`$ARTIFACTS/art-land-samecity`) +2.0% mean, and against the
  pre-rebase tip on the same city (`$ARTIFACTS/art-land-prepost`) -2.1%, so the rebase moved no
  frame cost. The rebased build loads the 30k city 1.15 s slower from an inlining change in the
  load's serial reservation check (`PERF-26`).

## Junction Speeds

Junction movement uses a cap separate from the parent road speed:

- `CAR_JUNCTION_SPEED_MS = 6.0 m/s`
- `CAR_JUNCTION_LATERAL_ACCEL_MS2 = 2.2 m/s^2`
- `CAR_JUNCTION_MIN_SPEED_MS = 2.0 m/s`

`connector_turn_speed()` estimates turn severity from the angle between the connector's first and
last non-degenerate tangents. For straight or very gentle connectors, the cap is
`CAR_JUNCTION_SPEED_MS`. For tighter connectors, approximate radius is:

```text
radius = connector_length / turn_angle_radians
```

On a loop round a [turning circle](roads.md#turning-circles-road-149) it is at most the radius of the
loop's path: the connector's length there counts the way in and out.

The turn speed cap is:

```text
sqrt(CAR_JUNCTION_LATERAL_ACCEL_MS2 * radius)
```

clamped to `CAR_JUNCTION_MIN_SPEED_MS..CAR_JUNCTION_SPEED_MS`.

`CAR_JUNCTION_MIN_SPEED_MS` is the lower bound for the curvature-derived cap. It is not a rule that
boosts a stopped or slow car up to crawl speed when entering a connector.

The traffic reads the cap from a table by lane (`LaneSystem::turn_speed`), made anew by the first
tick after the lanes or their heights change (`PERF-51`).

Road-lane speed prediction looks ahead to the next connector and brakes early if the connector is
tight or blocked. Once in `TRANSIT_INTERSECTION`, the car remains capped by the connector's
curvature speed until it exits to the target road lane.

A connector head (no car ahead on its connector) brakes for its exit lane's entry slot the same
way (`TRAFFIC-16`): while `lane_entry_slot_clear` fails for the connector's exit lane (the lane
`exit_connector_lane` enters), its target speed is capped at `braking_speed_for_distance(0,
distance to the connector's end)`, so it stands at the end at speed 0 until the exit clears, and
starts from 0. One O(log bucket) slot test per connector head and tick, no allocation. Before,
connector cars followed only their own bucket, and the head standing at a full exit kept its
turn speed (the movement step re-clamps to the turn speed but never raises it).

Acceptance record (`TRAFFIC-16`, round R14B, 2026-10-31; the artifact folders stay local):

- Ring fixture (`movement_pass::ring_tests::traffic16_connector_heads_stop_at_a_blocked_exit`):
  the locked four-lane ring's four connector heads read 0; on `dev` all four report their turn
  speed. `traffic14_full_ring_locks` still locks (no ring rule yet) and stays ignored.
- 1-day 100k audit of the `dev`-built snapshot (`traffic07_lane_entry_audit`, day 12 at 32×,
  `RAYON_NUM_THREADS=8`, cores `0,2,..,14`): unmoved cars reporting more than 0.5 m/s at the
  6-hour checkpoints, `dev` against the fix: 2,003 / 10, 2,027 / 23, 2,119 / 36, 2,140 / 29
  (`dev`: 1,992-2,124 connector heads at the connector's end; fix: 10-34 connector heads and up
  to 2 road-lane heads). The two connector heads followed frame by frame (`METRUM_AUDIT_FOLLOW`)
  found their exit slot clear at the tick's start, accelerated (3.2 m/s) and lost the entry to
  another car in that frame (`TRAFFIC-18`); the next frame they read 0. The road-lane heads were
  not followed. Both engines: 0 lanes over capacity and 0 stacked
  cars at every checkpoint; held at nodes 2,682 at 00:00 (2,210 of them freight) and 3,742
  (fix) / 3,664 (`dev`) at 24:00. The snapshot already holds `dev`'s locked ring, which neither
  fix releases.
- **Traffic cost at saturation.** A head that stands at a blocked exit now starts from 0 when
  the slot clears; it used to leave at its turn speed from a standstill. The exit lane's entry
  slot therefore clears later and a saturated junction discharges more slowly. The 100k city
  built from scratch with both fixes forms a 1,690-car wait-for cycle at day 10 10:30: two
  columns of 35 full 30 m cross-street lanes, two full 380 m row lanes and their connectors.
  It is absent at two later checks, present without a break from day 10 19:30 and at all five
  checkpoints of that city's next day (47,630-50,086 cars unmoved per 6 hours, against
  33,400-36,865 in the `dev` city). With `TRAFFIC-15`/`TRAFFIC-13` alone the same build has no
  cycle. Envelope (both fixes, deterministic, PASS, 13 notes) against `TRAFFIC-15` alone: 30k
  baseline deliveries 135.7 to 117.3, employment 0.623 to 0.601, net income 9.89 to 8.27,
  bankruptcies 1.26 to 1.90, out-of-stock 0.207 to 0.265; 30k fiscal-stress deliveries 10.90
  to 10.79; the other workloads move by at most 2.3% on their main metrics. Landing this before
  the junction-box and gridlock rules of `TRAFFIC-14` is the user's decision (round R14B
  handoff).
- **Landed with the gridlock check (round R14D, 2026-10-31)**, the envelope shift accepted by
  the user; results in the [gridlock check record](#gridlock-check-traffic-14).
- **Round R14C (2026-10-31).** Built with the `TRAFFIC-14` gridlock check, the 100k city's
  column cycle still forms at day 10, but every confirmed one is detoured (21 detours to day 12,
  0 saturation reports) and day 12 ends with no cycle; with the box rule as well no cycle forms
  at all. The 1-day audit of the final build finds 1-2 unmoved cars over 0.5 m/s per checkpoint
  (box rule alone: 2,355-2,625, `dev` 1,648-1,728). The envelope shift is the one round R14B
  measured: heads start from 0 at saturated junctions, so 30k baseline deliveries fall 13.5%.
  Results in the [gridlock check record](#gridlock-check-traffic-14).

## Planned Lane Changes

Planned lane changes solve a different problem from overtaking: a car may need to move to a sibling
lane on the same edge to reach the exact `planned_detach_lane_id` for building access, or to a
lane that makes its next junction movement (`ROAD-94`).

### Advance lane choice (`ROAD-94`)

Junction lane use and target pairing are owned by
[`roads.md`](roads.md#default-junction-lane-use-road-94); this section owns how a car gets onto
a lane that makes its turn. Ported from Veeti's road-chain branch (`6ec0b858`, `1ae3b22f`),
re-derived onto `dev`'s lane-end handling.

- **Window.** A car on a road lane flagged by the lane use (`LaneSystem::needs_turn_preparation`)
  prepares its turn in the last `70 m x (count - 1) + 30 m` of the lane, `count` the lanes in its
  direction: 100 m on a 2+2 road, 170 m on a 3+3, 240 m on a 4+4. Fixed for every road speed
  (PLAN-R4 D2): 70 m is the longest lane-change S-curve, 30 m the 12 m road-end buffer plus room
  to start. The guard (`lane_nav.rs` `junction_approach_node`) reads the flag first, so a car on
  any other lane (every lane of a 1+1 road) pays one read of its lane (`Lane::solid_zone_m`, on
  the lane's own cache line since decision Q3-1 of `TRAFFIC-23`).
- **Selector.** Inside the window `junction_approach_lane` takes where the car goes next from
  `planned_next_target` (the next path edge, or the zero-hop detach lane's edge; one function
  with the route preview and the connector choice, D1) and picks the nearest same-direction lane
  that continues onto it (a direct pass-through or a connector), ties by `(|index delta|,
  |index|, lane id)`. The car's own lane wins when it already makes the movement, so it never
  weaves. Claim classification (`claims.rs` `agent_turn_lane_target`) and the movement step
  (`movement/network/lane_change.rs` `turn_lane_target`) call the same selector on the same
  inputs, both out of line behind the flag read.
- **The move.** `choose_lane_change` moves one adjacent lane toward the selected lane through the
  planned-change machinery (lateral claim, owner `fetch_min`, gap check, reservation, S-curve);
  no new agent column. A pending frontage change keeps priority, and no discretionary overtake or
  return starts inside a window. The budget divides the distance left before the solid zone over
  the steps still needed: `min(speed x 3.5 s, (available - 12 m) / steps - 0.25 m)`, never under
  the 18 m minimum (`turn_lane_change_length`).
- **Entry-lane choice (`TRAFFIC-23` (a)).** A car entering a road with more than one lane in its
  direction takes a lane from which it can follow its route without a lane change up to the
  route's next lane-selective movement (`lane_nav.rs` `preferred_entry_lanes`): the walk follows
  the path and narrows the usable ranks by the default lane use's group for the movement at each
  node (`lanes::approach_group`), carries them across every group that maps 1:1 onto the next
  road (straight on between equal counts, a pass-through, a one-lane turn onto a one-lane road),
  and stops at the first group that does not (a turn onto a wider road, a fan), at the planned
  detach lane on the road or its zero-hop turn, at a whitelisted node or a U-turn, or where the
  next group shares no lane with the ranks kept (the car must then change lanes on a later,
  longer road). No preference when every lane is usable. The lane end's connector choice keeps
  only the connectors onto a preferred lane when any reaches one, then the shortest as before
  (`collect_connector_lanes_to_edge`); a preferred connector that is occupied makes the car wait,
  as for any connector. The node entry (`prepare_lane_entry`, decision S1) rotates its seed over
  the preferred lanes only and waits while they are busy; the zero-hop fallback prefers the
  detach lane's own rank; the route preview passes the same inputs, so the inspector shows the
  lane the tick takes. It works because a single-lane turn group fans onto every lane of its
  target ([`roads.md`](roads.md#default-junction-lane-use-road-94)). The per-tick selector is
  unchanged (one node ahead, decision S6).
- **Turn pockets (`ROAD-95`, round R5a3).** A pocket lane is its turn's only lane, and the other
  lanes of the pocket edge do not make that turn ([`roads.md`](roads.md#turn-pockets-road-95), D4).
  The fork into it is a connector at the lane transition (D5: each base lane keeps its rank and the
  lane beside the pocket lane also forks into it), so a car picks the pocket at the fork and turns
  without a lane change. A pocket edge is one taper and a body long, about 30 m of lane at a 40 m
  body: too short to change lanes on. So the lane choice reads through the transition: the
  entry-lane walk continues past a transition's fan into a pocket edge to the movement at the
  pocket's junction, and a base approach of more than one lane to a transition is flagged when the
  pocket edge's approach needs a lane choice (`transition_needs_lane_choice`): its window selector
  targets the base lanes whose connectors reach the lanes making the movement
  (`pocket_fork_sources`), S8 keeps it there, and its last 20 m before the transition are a solid
  zone like any flagged approach (the paint reads the same rule). A 1+1 base road has one forward
  lane and needs none of this. A car that joins the base road from a frontage too close to the
  transition to change lanes misses the turn and replans (the populated record is in
  [`roads.md`](roads.md#pockets-in-traffic-round-r5a3)). Cost: at entry events the walk adds
  `O(degree + lanes)` at a transition; the window selector reads one edge (whether the next road
  has a pocket) on every other approach; the flag is written at connector rebuilds.
- **Discretionary changes keep the route's lanes (S8).** On a flagged lane a discretionary
  overtake or return whose target lies outside the lanes `preferred_entry_lanes` gives for the
  current road (`route_lane_group`, the route read as `planned_next_target` reads it) is refused:
  an overtake out of the chosen lane in a standing queue may find no gap to return before the
  junction. Evaluated only after every other condition of the change has passed (the target is
  useful and its gap clear), never otherwise; a 1+1 road is never flagged.
- **Solid approach zone.** No change of any kind (frontage, turn, overtake, return) starts in
  the last `APPROACH_SOLID_LENGTH_M` = 20 m of a flagged lane (`lane_change_end`); the turn budget
  extends its 12 m end buffer to the zone (8 m more) rather than charging both, and the window
  guard stops at the zone, so a queue at the stop line runs no selector. The lane lines there are
  painted solid ([`roads.md`](roads.md#default-junction-lane-use-road-94)). The route preview's
  preparation step uses the same zone.
- **Missed turn (D8).** A car that reaches the lane end on a lane without a connector to its
  planned road, while a sibling lane has one (a lane-use miss, not a missing road turn), takes its
  lane's first successor in stable order onto another road (`junction/enter.rs`
  `follow_missed_turn`), drops its node path and logs `[MISSED_TURN]` on `traffic`; a wait for
  that connector keeps the car and its path at the lane end. Right after that entry, the lane-end
  handler replans from the end of the road it entered (`replan.rs` `replan_after_missed_turn`:
  `plan_network_replan` with the car's access flags, or `plan_border_network_replan` for
  freight). A car whose plan is cleared on a connector starts from that same place, the end of the
  road the connector leads onto (`replan_start`, `TRAFFIC-30`): from the junction its route could
  leave by a road the connector does not reach. **Lane-aware (`TRAFFIC-23` (b)):** the onward road is the first successor (stable
  order) whose lane can host a turn preparation (`lane_hosts_turn_preparation`: one lane, or the
  18 m change and the end buffers fit before its solid zone from its start, more than 38.25 m on
  a flagged two-lane lane), else the first that is not the wanted one (S2); when the road the car
  entered cannot host a preparation, the replan's first hop is restricted to the roads its lane
  reaches (`plan_network_replan`'s `first_lane`, S3): `TripQueryScratch::network_path` builds the
  predicate (`vehicle_lane_reaches_edge`) and `CchGraph::find_path_in` seeds the origin per
  accepted departure, as a restricted origin; that forward sweep is never retained, so the next
  unrestricted query from the node is unchanged (S7). Every other caller passes `None` and is
  unchanged. A failed replan only sets the replan backoff; the car drives on and `dev`'s
  empty-path replan at the next lane end is the last resort, so nothing teleports. A destination
  turn may enter its road on any lane (a connector to the detach edge) and reach the exact detach
  lane by frontage changes. A missed turn is not a trip failure; a genuine missing connection
  keeps `dev`'s failure report.
- **Bounds.** Per tick, per car on a road lane: outside a window, one byte read in claims and
  one in movement, plus two compares in `choose_lane_change`; no other column read, no
  allocation, no route query. Inside a window: `O(D + L x C)` twice (`D` the node degree, `L`
  the lanes in the car's direction, `C` their successors), the existing `O(L)` adjacent-lane
  lookup and one `O(log K)` gap test. At a lane end, `follow_missed_turn` costs `O(L x C + C)`
  lookups only on a missing connection, and a missed turn costs one route query (an event, not
  per tick). The entry-lane choice costs `O(hops x degree)` per entry event on a multi-lane road
  (one edge read on a one-lane road), the S8 check the same walk only on a tick where a
  discretionary change on a flagged lane would otherwise start (a refused car is asked again on
  the next such tick while it stays blocked beside a clear, useful lane), the restricted replan one `O(successors)` predicate
  call per departure of the origin; no allocation, no extra route query, nothing per tick.

Acceptance record (`ROAD-94`, 2026-11-04, rounds R4a2 and R4a3; artifact folders stay local):

- `benchmark_lane_transitions` (4 workers, P-cores, alternating pairs against `dev` `9f2808bc`
  with the same test-only `turn` scenario): the five guard-only rows within noise after two
  inlining fixes (R4a2: the missed-turn recovery had made `enter_next_edge_connector` recursive
  and the added code had moved the movement pass's per-agent steps into other codegen units, so
  `handle_network_movement` called them out of line; `#[inline]` on the steps and a non-recursive
  entry restored it, and the fork's per-tick missed-turn gate moved to the lane end). The
  blocked row's remaining +2.6% (+0.16 ms at 65,536 groups) follows the codegen-unit partition: a
  test-only edit applied to both sides flips its sign (roads.md question 36). The `turn` row,
  the only measurement of the window's cost: 65,536 approach arms of 2+2 four-ways, every car
  in its window on the wrong lane: +12.1 ms, about 0.09 us per car per tick, the worst case
  (131,072 lane changes against the control's none). R4a3's session (12:52, `.run.lock` and the
  exclusive timing lock, P-cores, load 1.4, the same control binary against the final code, three
  alternating pairs, medians in ms at 65,536 groups): clear 5.10 / 5.04, merge 5.44 / 5.53,
  blocked 6.10 / 6.28 (+2.8%, as R4a2's +2.6%), lateral 5.20 / 5.15, cruise 3.66 / 3.85 (+5.2%;
  ranges 3.51-3.75 and 3.71-3.96 overlap), turn 3.52 / 15.31. Transition counts equal in every
  row. The cruise rise is not attributed: the zone adds two compares to every
  `choose_lane_change` call, and question 36's partition effect was not profiled this round.
- Economy envelope and determinism (`tools/sim02_gate.py envelope determinism --bursts
  departures,settlements`, `RAYON_NUM_THREADS=6`, the gate's tiers: baseline and fiscal_stress
  10k and 30k, arrivals 30k): branch and control (`dev` plus the same test-only harness) both
  PASS with the same 13 stale-baseline notes; all 70 `SIM02_DAY` records byte-identical; the
  built cities' lanes hashes (`SIM02_LANES`) equal (10k `9537bde0101110fd`, 30k
  `726f721b92d2abbc`): the envelope cities are 1+1 and the lane use changes none of their
  connectors. Determinism: no difference (repeat, 1 and 3 threads, reload) on both.
- Locality: `incremental_lane_rebuild_scaling` local products equal at 0 to 100,000 background
  edges and equal to the control's (`90ceffa5f4b95fd1`), median 0.030-0.034 ms, flat;
  `populated_road_plan_scaling` identical local products at 4 to 100,004 parcels, compile p50
  0.19-0.46 ms with no trend in size (the control alternates 0.17-0.51 ms the same way).
- Connector sweeps: the re-recorded Kuopio save 324 connectors (94 U-turns, `dev` 440), 0
  failing; the generated 100k city 24,834 (10 U-turns), 0 failing, equal to the control (a 1+1
  city).
- 100k lane audit (the prepared city, one day at 32x, 8 workers): every `TRAFFIC07_AUDIT` and
  `TRAFFIC14_CYCLES` line equal to the control's: 0 lanes over capacity, 0 stacked, held at
  node 1,841-2,614, 0 gridlock cycles at all 7 samples, 4,374 freight deliveries, 9 trip
  failures, 0 `[MISSED_TURN]`, 0 missing connections.
- **10k 4-Lane variant (`METRUM_PERF_ARTERIALS=4lane`, test builds only: the populated city's
  cross streets and border trunk as 2+2): failing, open as `TRAFFIC-23`.** One day at 32x:
  68,635 missed turns (2,994 cars, 1,435 of them ten times or more, at most 113), 0 missing
  connections, 0 trip failures, **19 freight deliveries against the control's 2,073**, about
  5,900 vehicles on lanes all day against 940-1,850, 300 lanes over their fit against 0-5, and
  557 cars waiting more than an hour at the border node. 98.5% of the misses are on 2+2
  approaches of 30-40 m, the cross streets' 50 m blocks between their mouths: a lane change
  needs `18 m + 12 m` (`38 m` with the solid zone's extra 8 m), and a car turning onto a cross
  street enters the lane the target fan gives it (a right turn the outer lane, D10), so a turn
  off on the other side one block later cannot be prepared; the replan from the next node often
  needs another such turn, and the circling cars saturate the grid. The same city without the
  solid zone (a diagnostic build) misses 54,839 turns with 24 deliveries, so the zone is not the
  cause. A diagnostic of the border hold found no claim starvation: each tick a held car loses
  the lane only to the car that entered it before it in the same pass. The 100k and envelope
  cities are 1+1, so no contract tier exercises this.

`TRAFFIC-23` record (round R4a4, 2026-11-04; fresh runs, artifact folders stay local; one day at
32x, 8 workers, each binary preparing its own city; control `dev` `9f2808bc` plus the same
test-only harness, whose audit lines equal R4a3's control's exactly): the fix ((a) entry-lane
choice, (b) lane-aware recovery, S8, the permissive masks, Q3-1) **meets the missed turns but not
the deliveries; deliveries were then made a measurement, not a gate (user decision, below).** Node entry run both ways (decision S1):

| | control (`dev`) | S1: wait for a preferred lane (shipped) | S1 alternative: any clear lane |
| --- | ---: | ---: | ---: |
| `[MISSED_TURN]` / day | 0 | **10** | 1,131 |
| freight deliveries | 2,073 | **1,863** (-10.1%) | 2,088 |
| vehicles on lanes (samples 0-1440) | 937-1,841 | 1,012-1,709 | 1,002-2,052 |
| held at node (7 samples) | 0, 1, 20, 115, 11, 0, 0 | 3, 0, 21, 15, 6, **129, 140** | 1, 11, 131, 184, 1, 1, 1 |
| waits over 1 h / over 4 h (worst) | 47 / 4 | 126 / 83 | 177 / 25 |
| lanes over fit | 0-5 | 0-2 | 0-5 |
| trip failures / missing connections / gridlock cycles | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| prepare continuation check | passes | passes | passes |

- **Misses attributed** (`[MISSED_TURN]` with the traffic channel, classified against the save):
  waiting, all 10 on the 373 m trunk (outer lane wanting a cross street, one per car, no
  chains): the trunk's lanes host a preparation, so each is the gap model's standing-queue limit,
  not a lane the car could not have chosen. Any clear lane: 553 on the 506 m border link (freight
  that took the other lane when its preferred lane's slot was busy) and 578 on the trunk, 479 cars,
  chains up to 12 (a car off its lane in a standing queue never merges back). A
  `RAYON_NUM_THREADS=1` repeat of the waiting run gives the same audit lines.
- **The border hold, exactly** (a test-only breakdown of the held cars at every sample, not
  committed): waiting, every held car at minutes 1200 and 1440 (129 and 140) stands at the border
  node entering the 506 m border link with the outer lane preferred: the route turns right at the
  link's far junction (a 2+2 four-way: the inner lane serves left and straight, the outer straight
  and right). The outer lane holds 116-131 cars with its entry slot occupied (nearest car
  0.8-4.9 m from the start) while the inner lane holds 3-5 cars (nearest 24-61 m). So it is the
  single right-turn lane carrying the whole southbound border flow (on `dev` both lanes turn
  right), with S1 refusing the free lane; the deliveries missing at the day's end are the queue on
  that lane and the held freight. The alternative's peak (184 at minute 720) is both lanes' queues
  of the same flow, then cleared.
- Diagnostics (not shipped, test-only builds): with S8 off the waiting run makes 1,968
  deliveries and 226 misses, holds up to 225 cars and 148 wait over 4 h, so S8 is not the cause
  of the shortfall. **With R4a3's lane masks instead of the permissive ones** (everything else
  as shipped) it makes **2,074 deliveries with 8 misses**; its border hold (the same node, lane
  and movement) peaks at 167 cars at minute 720 with 72 waiting over 4 h at minute 960 (`dev` 115
  and 4), then clears (0 from minute 1200). So the delivery shortfall comes with the permissive
  masks (user decision), which on this grid let straight traffic share the turn lanes (two-lane
  approaches with two movements, L+S / S and S / S+R, at the border cross streets' T junctions);
  the hold itself is the single right-turn lane in both.
- Other gates, fresh: economy envelope and determinism (`RAYON_NUM_THREADS=6`) PASS on both with
  the same 13 notes, all 70 `SIM02_DAY` records byte-identical to the control's (md5
  `35345ab0110821f9`, as R4a3), lanes hashes equal (10k `9537bde0101110fd`, 30k
  `726f721b92d2abbc`), no determinism difference; the 100k one-day audit identical to the
  control's line for line (4,374 deliveries, 0 missed turns); connector sweeps 0 failing: Kuopio
  352 connectors (94 U-turns; R4a3 324, `dev` 440), the 100k city 24,834 (equal to the control);
  locality: `incremental_lane_rebuild_scaling` local products `90ceffa5f4b95fd1` at 0 to 100,000
  background edges, median 0.030-0.084 ms with no trend in size (the control 0.030-0.034 ms),
  `populated_road_plan_scaling` identical local products, compile p50 0.18-0.31 ms (control
  0.19-0.34 ms).
- Timing (one session, 15:23, `.run.lock` and the exclusive timing lock, P-cores, load 3.6 after
  the gate runs with no cargo, rustc or godot; three alternating pairs against the control, 4
  workers; medians in ms at 65,536 groups): clear 5.09 / 5.13, merge 5.48 / 5.50, blocked 6.07 /
  6.11, lateral 5.16 / 5.28 (+2.3%), cruise 3.53 / 3.53, turn 3.54 / 17.07; transition counts
  equal in every row. The turn row's window cost rose from R4a3's 15.31 ms (+12%): the
  selector scans every sibling lane's successors (`O(L x C)`) and one-lane turn groups now have
  a connector to each target lane (instruction samples in `junction_approach_lane`'s filter
  2.40% against 1.63%). PERF-06 (C F F C) work counts equal; network 30k 0.49 / 0.75 / 0.81 /
  0.59 ms, sub-millisecond rows within their usual spread only loosely (noted, not a claim).
  `benchmark_claim_preparation` checksums equal, 1,048,576 mixed 0.51 / 0.54 / 0.52 / 0.55 ms.
  Decision Q3-1's check (`perf stat`, the 65,536 cruise row alone, two runs each, the same
  test-only row filter): the new code 5.676 G instructions, 0.959 G branches, 2.04-2.05 G cycles;
  R4a3's code 5.652-5.658 G, 0.953-0.954 G, 2.05-2.09 G; `dev` 5.843 G, 0.983 G, 2.11 G. The
  new binary carries all of this round's code, so the field's own saving is not isolated: the
  row runs 0.4% more instructions than R4a3's and 1% fewer cycles, 2.9% fewer instructions and
  3% fewer cycles than `dev`.
- **Decision (user, 2026-11-04): on this grid deliveries are a measurement, not a gate.** Route
  search is free flow (`TRAFFIC-17`), so all border freight takes one path, and the comparison with
  `dev`'s every-lane connectors measures that one movement's lane capacity, not the lane rules.
  `TRAFFIC-23` is accepted on missed turns, missing connections, gridlock cycles, lanes over fit,
  determinism, 1+1 cities unchanged, the sweeps and the per-tick cost; deliveries are re-measured
  once `TRAFFIC-17` lets traffic spread over routes. Two-day runs (fresh, test-only diagnostic
  builds whose first-day audit lines equal the shipped code's and the control's exactly; deliveries
  counted from the start): `dev` 2,073 after day one and 3,113 after day two, the shipped code
  1,863 and **3,156**, R4a3's masks (a comparator only) 2,074 and 3,130. The shipped code's border
  queue (140 held at midnight, 98 at day two's first sample) clears early on day two (0-2 held at
  the later samples), with 22 missed turns over the two days. So the day-one shortfall is the
  queue's timing at the funnel, not lost throughput. Open, not attributed: the `PERF-06` network
  30,000 row above; the turn row's sibling scan has a candidate fix (a per-lane set of the exits
  each lane reaches, built with the connectors).

Ownership split:

- [`entrance_and_exit.md`](entrance_and_exit.md) owns choosing `planned_detach_lane_id` and
  `planned_detach_lane_d`
- this document owns how the car physically changes lanes once that plan requires it

Rules:

- only cars in `TRANSIT_NETWORK` may start a planned lane change
- source and target lanes must be same-edge, same-direction vehicle lanes
- movement advances one adjacent lane at a time toward the final planned detach lane
- the target lane must have a speed-scaled safe gap at the current distance
- the car must own the target lane's reservation before starting the maneuver
- clear target lane means no intentional speed penalty
- blocked target lane is traffic and may force braking before the detach point
- planned lane changes take priority over discretionary overtaking

Lane-change length is speed-scaled:

```text
length = speed * 3.5 s
```

clamped to:

- minimum `18 m`
- maximum `70 m`

The car's authoritative longitudinal lane becomes the target lane when the maneuver starts, while
rendering blends from the source lane to the target lane over the S-curve. This keeps traffic gap
checks and destination detach checks tied to the lane the car is entering, without creating a
temporary lane object per car.

## Conservative Overtaking

For a stopped or slow external body the first following car can borrow an adjacent
lane after the usual two seconds of following. It prefers the same direction. Across
the centreline it needs an undivided road. The check covers acceleration, two
seconds each way for the sideways moves, travel by the slow body and approaching
traffic at the speed limit. The car keeps its route and home bucket. It reserves
the borrowed interval, which follows the body, until its rear has passed and it has eased back. Passing
decisions run in lane, station and body-id order. With P active passes the reservation
checks cost O(P) per candidate plus local lane projections and bucket searches.
Buffers retain their high-water capacity.

For ordinary agent-to-agent overtaking the rules are

- only cars in `TRANSIT_NETWORK`
- only same-edge, same-direction sibling vehicle lanes
- never while a planned lane change is pending
- never while already lane-changing
- never near the current edge end
- never near a planned building detach point
- target lane must have a safe speed-scaled gap at the current distance
- target lane must have meaningfully more space ahead
- one adjacent lane at a time
- cooldown after each discretionary overtake / return

Current constants:

- stuck time before passing: `2.0 s`
- cooldown: `8.0 s`
- minimum speed-gain condition: `2.0 m/s`
- minimum gap gain over current lane: `12 m`
- target ahead gap for passing: `30 m`
- target ahead gap for returning: `20 m`
- edge-end buffer: `12 m`
- detach buffer: `25 m`

Lane direction convention:

- forward lanes use non-negative lane indices; lane `0` is closest to the road center
- backward lanes use negative lane indices; lane `-1` is closest to the road center
- overtaking moves toward the center lane
- return-to-cruise moves outward

This rule intentionally avoids weaving:

- a car must be traffic-blocked before passing
- a car returns only when the outward lane is clear and the overtake cooldown has expired
- planned destination-lane changes override overtaking

## Parking

A resident's car is a persistent thing: it stands in a bay, a trip walks to it, drives, parks and
walks on, and it stays where it was left. `PARK-01` is the supply and the parked cars, `PARK-05`
the kerbside lanes, `PARK-02` the resident trips and what the economy quotes for them. Freight
still drives door to door (`PARK-02` round 2b, [below](#freight-and-round-2b)). The work is
Veeti's `feat/parking` branch with its fix rounds, landed on `dev` on 2026-11-07 at save format 118;
[acceptance](#parking-acceptance-park-01-park-02-park-05) is under the
performance contract. Implementation: `simulation/parking.rs` and `simulation/parking/`,
`economy/agents/tick/parking.rs` and `tick/parking/`, `tick/planning/parking.rs`,
`nodes/sim/core/parking.rs`, `godot/scripts/renderers/parked_cars.gd`.

### Parking supply (`PARK-01`)

`simulation/parking.rs` owns SoA place and vehicle rows behind generational handle tables,
per-source lists and signed, floor-divided 512 m chunks. A place is one bay with one occupant or
reservation, and its `PlaceSource` says who hosts it: a building's `parking` anchor or one parking
lane of a road.

**Whose place it is (`PARK-56`, the user's rule of 2026-12-24).** A place on a building's lot is
taken only for a trip to that building: at a home by the households that live there, at a shop,
workplace, factory, farm or service by its workers and visitors. Kerb places and the places of
parking lots (a building of the service class `parking`, `BuildingAllocator::is_parking_lot`) are
open to every trip. The [door catchments](#door-catchments-park-02) carry the rule, so no choice
tests it again. A car that stood in another building's place when the rule came stays there until
its next trip; nothing is towed and nothing new is saved.

A car keeps its model, one of five colours, the
bay it holds, the bay it has reserved and a home point. The fleet exists only through households
([below](#household-cars-and-custody-park-02)), or through the explicit `debug_fill_parking()`
bridge command, which ordinary gameplay never calls.

| Operation | Cost and boundary |
| --- | --- |
| Resolve, reserve, occupy, release | O(1), allocation-free; dirty capacity prepared with supply |
| Source reconciliation | O(old log old + new) per anchor source; O(old × new anchors) building dispatch, plus local tow queries |
| Off-map retry | O(W log W + W × local candidates), W local waiting cars; supply and release events |
| Parked publication | Per dirty chunk O(C log C) for C parked cars, empty bays never visited: a copy of cached poses on the sim thread, parallel over chunks, in reused buffers, plus one support solve per car on a place with no pose for its model. O(1) and no allocation per custody event. Nothing when no chunk is dirty |
| Sleeping parked cars | No simulation-tick iteration |

The trip column (`ParkingTrip`, 56 bytes, asserted) shrinks under `PARK-06`.

### Kerbside parking lanes (`PARK-05`)

A road edge carries `parking: RoadParking { left, right }`, its kerbs looking along the forward
direction. Each parking lane is `PARKING_LANE_WIDTH_M` (2.5 m) and is part of `edge.width`
(`Edge::cross_section_width_m`); the traffic lanes keep their widths and
`Edge::lane_group_offset` moves them half a parking lane off a one-sided parking kerb. Only a
road with a car lane may park (`parking_requires_vehicle_road`), and a kerb only with a sidewalk
on its own side (`layout_parking_needs_sidewalk`, D4): a kerb bay's walking access is on its own
side, so on a shoulder it would be supply nobody reaches. `check_layout` and
`Edge::validate_parking` hold both rules side by side, on the stroke, in place (a sidewalk cannot
be taken from under its parking lane) and on load. Splits copy the setting; no graph operation
reverses an edge. A parking lane weighs 0.2 per side in `road_weight`, between a sidewalk's 0.1
and a lane ([road costs](economy.md#road-costs-road-101)). A ring refuses cross-section edits
(`roundabout_fixed`), so a ring never parks; its arms may.

The road builder (`ROAD-101`) has a Parking lane part, allowed only at a kerb next to a sidewalk
(`layout_parking_at_kerb`; outermost on a side with no sidewalk it is
`layout_parking_needs_sidewalk`), so at most one per side; a type's parking reaches the road tool
through `set_road_tool_parking` and travels with the stroke through preview, commit and the
refusal report like the median. Road types store it as the `parking` part kind. A clicked
Parking tile always lands at a kerb: the one on the selected slot's side, the right on a tie, the
other when that kerb already parks. Picking a part selects the slot on its kerb side, so the pick
survives the click outside that closes its popup. A dragged tile lands where it is dropped.

Road Properties changes parking in place (`set_edge_cross_section`'s `parking` code, checked by
`Edge::validate_cross_section` with the other in-place rules): a picked road type brings its
parking, and the Parking lane row's Left and Right boxes switch one kerb. The edit rebuilds the
roadbed, and its publication reconciles the kerb's bays like any road edit.

On the roadbed the parking lane is part of the carriageway bands: the same ground-level asphalt,
so kerbs, junction mouths, crossings and the roadbed queries need no new band kind, and the
reserved `BandKind::Parking` stays unused. The markings set it off: a solid 0.10 m line a parking
lane's width in from each parking kerb, drawn on every road with parking (an unmarked 1 + 1
street included), and the lane dividers split only the traffic lanes' share of the carriageway.
It stops where a ring entry's give-way row begins, as the dividers do (`ROAD-62`, R7d's triangles),
and it stops at the taper to a turn pocket on its side: the span ends there, the taper lying in
the transition's node piece, and a pocket edge paints no line on a kerb its pocket moves
(`Edge::pocket_moves_kerb`, D5).

The asphalt shader gets the parking sides and the median's width (half metres) in spare bits of
the lane-count channels (`road_space_color`), so the parking lane draws as the same asphalt, not
as the gravel shoulder past the traffic lanes' width, and wheel paths stay in the traffic lanes.
That repack is the one product exception to `dev`, accepted as a fix (D6: the far carriageway of a
divided road drew as shoulder). Measured on real meshes
(`the_repack_moves_only_a_divided_roads_green_channel`): a road with no median and no parking is
bit for bit what it was; a divided road moves green alone, on every carriageway vertex of its
spans, by the median's width in half metres, with red, blue and alpha untouched and junction
asphalt (zero alpha) unchanged. The R8 probe holds no median, so it does not see this.

Kerbside bays are places in the shared pool (`parking/kerb.rs`), one `PlaceSource::Kerb { edge,
right }` per parking lane, saved with the other places. The save drops deleted edges and
renumbers the rest, and a kerb place's edge is renumbered with them; a retired place whose edge
was deleted saves a placeholder edge, which load validation skips with the inactive place. A save
written before this fix (round `VM`, 2026-11-10) by a city with an active kerb bay on a road
numbered past a deleted one names a later road: load refuses it with "parking place has a
missing source" (an error, not a panic) unless that road has a parking lane on the same side, and
the renumbering is a shift, so the last such bay names a missing road or one without such a lane
unless a later road has the lane but no active bay (a lane too short for one), in which case the
bays load under the wrong roads. The format did not change; a city whose kerb bays all stand on
roads numbered before every deletion saved correctly. Each is 6 m long (`KERB_BAY_LENGTH_M`)
and 2.5 m wide, centred half a parking lane in from the carriageway's edge of the span's
`RoadSection` bands, never `edge.width` or mesh triangles. Bays run end to end, whole bays only,
centred in each free stretch. A stretch starts 5 m past the span's first section or its start
crossing strip and ends 5 m before the last section or its end crossing strip, because Finnish
rules forbid parking within 5 m of a junction or crossing. A turn pocket takes the kerb it moves
(D5): a pocket edge holds no bays on that side, a divided road's left pocket, which takes the
median, moves neither kerb, and the far kerb keeps its bays. The base road's bays end 5 m short of
the span's end, so short of the taper. The moved kerb keeps its 2.5 m strip, unmarked and without
bays: the width rule does not change on a pocket edge. A pocket added under existing bays goes
through the normal edit path: the rebuilt owners reconcile, the bays go and their cars are towed;
undo returns them.

A building's driveways and its street-entered lot bays cut a gap of their half width plus 1 m each
side on their own kerb; a building without driveway anchors keeps a 3 m drive clear opposite its
main entrance, where its deliveries and drop-offs pull in, so parked cars never wall off a
frontage (`KerbBlocker`, indexed per building and per edge, derived and unsaved). Every kerb
re-lay reads an edge's blockers whole, so the load rebuilds those of every building on a road with
a parking lane from its lot layout (`rebuild_loaded_kerb_blockers`, `PARK-15`), a site's whole
layout as its edits do; a road without one lays no kerb, and the edit that adds its lane
revalidates the buildings along it first. Before, a load left none, and the first site edit
beside a parking lane laid that kerb from the edited building's blockers alone, so bays filled
the other driveways. Cars park facing the traffic beside them: a two-way road's left kerb faces backward,
and a one-way road's lanes serve both kerbs. Access is the bay's own side (`SameSideOnly`) when
its direction has lanes; otherwise from across the road where a vehicle may cross there
([lanes to cross](entrance_and_exit.md#lanes-to-cross-park-32-as-built), `PARK-32`), entered from
the lane beside the bay's rear along the bay's swept path. Pull-out and pull-in are those of a lot bay, [below](#the-itinerary-park-02).
Bay paint and signs are `PARK-04`.

### Anchor lots (`PARK-01`)

Each fitting `parking` anchor is supply, for its building's trips or, on a parking lot, for all. Its `position` is the bay's entry edge and the bay
runs `length_m` along `forward`, as asset validation and the asset editor draw it. Existing
building transforms, paving, structure footprints and validated frontage driveways are reused. A
bay whose entry edge lies on the lot's street edge (within 0.6 m) and points into the lot opens
straight onto the street: the car turns in from the road and needs no `driveway` anchor. Other
bays use fixed driveway–aisle–bay paths that check full 1.8 × 4.5 m translated rectangles and
conservative 4.85 m turn envelopes squared to the bay, so a lot on an off-axis road keeps the
envelope inside its yard. Coverage ignores an uncovered remainder under 0.01 m², the float
slivers left where the yard abuts the road surface along an off-axis seam. The envelope is
required at the driveway and at the aisle corner only when the path bends there by more than 30°;
through a slighter bend the two corridors, each extended 2.25 m past the corner, already cover the
car's sweep. Paved support allows 5 cm at each bay edge. Bays painted side by side may share an
edge: the bay-on-bay check uses the same 5 cm inset. `loading_bay` anchors are excluded. Mesh parts
no taller than 0.15 m (`GROUND_DRESSING_MAX_HEIGHT_M`: paint, kerbs) are ground dressing and block
neither cars nor yard hedges.

A rejected anchor publishes no bay and a plain-language reason naming the failing part (the way to
the front of the spot, the way into it, or either turn) and its cause (unpaved, structure or
another bay), with the room that part needs. The asset editor and the building inspector call the
same Rust validator: the editor draws the failing shape for the selected spot and lists each
rejected spot as a validation issue that blocks export, working from the asset alone; only the
placed inspector can check the road-to-driveway segment and neighbouring structures, and it shows
the building's valid-place count.

Cars reach every bay from the building's frontage edge, so a frontage without cars (a walkway)
publishes no bay, and the inspector says that parking needs a road cars can drive on. A parking
lot (`service_class = "parking"`) is refused on such a frontage in its placement preview and
commit (`NoCarAccess`), with the same words; another building with a few bays may still stand on a
walkway, its bays unused. The check reads the frontage edge's car flag, O(1).

**Corner buildings (`ZONE-15`).** A corner asset has two streets: its front road and the side
street it records (`Building::side_road`). Each Driveway serves the street whose lot edge it lies
on (`Building::street_road`): the lot proof tests it inward against that edge, connects it to that
road and, for a corner building, adds the side street's span to the support; a bay whose entry
edge lies on the side edge opens onto the side street (a bay entered straight from a street tries
the front street first). A place records whether it is reached from the side street (`side_street`
on the place rows, saved in format 132 only when set), from which its access, its kerb blockers
and a freight gate's arrival take the side road; a dock's exit takes its exit Driveway's street
(`ParkingSystem::dock_streets`), so a truck may arrive by one street and leave by the other. A
corner asset's kerb cut lies wholly on its road's span between the junction mouths (`start_clip`
to `length - end_clip`, `kerb_cut_clear_of_junctions`); otherwise its bays are rejected with
`KERB_CUT_IN_JUNCTION` and placement refuses the asset for that lot. Routing and walking read the
same access rows; a far-side access near a junction is already same-side only
(`CROSSING_JUNCTION_CLEARANCE_M`). Ordinary assets keep one street. The trial
`grocery_store_1_corner` reaches all 17 of its spots with a side Driveway at the aisle; the stills
and their record are in [zoning.md](zoning.md), "Corner lots and corner assets".

The bundled `parking` pack follows Finnish practice: 2.5 × 5 m bays at right angles to a central
7 m two-way aisle, kerb stones at the bay heads, one two-socket engine-heater post per pair of bays
on the strip behind the kerb, and a P sign at the entrance. Its bay lines are the generated ones
([bay markings](#bay-markings-park-30-as-built)): the lots model no paint. The small lot
(20 × 20 m) holds 12 bays and the larger one (20 × 30 m) 20. Both are explicitly placed sites
with zero workers and households and no economy profile, and their site surfaces render the
asphalt. The pack is enabled by default (`mod_pack_config.gd`).

Coverage retains exact ordered polygon differences, filtering support polygons by AABB before
any overlay. With S support vertices and K overlapping contours, each footprint costs
O(S + K overlay cost); no overlap performs no overlay or contour allocation. Bays, swept paths
and turn envelopes share the filter. Structure checks already use the site-cell index and
`PolygonFootprint` AABB rejection before exact overlay, with an early exit once blocked.
For A bays and D driveways the bound is O(A² D + A D (S + L + K overlay cost)), L local
structure vertices. This is edit and load work and has no dependency on total city buildings.

#### Drive-line routes (`PARK-24`), as built

Stages C1a and C1b of the car routes plan. A bay whose straight path fails through every Driveway is
routed along the lot's **drive lines**, straight lines its own layout gives: the **gate line**
through a Driveway along its forward; the **row line** of a bay, through its aisle point (2.5 m
in front of its entry edge) square to the bay, and for a bay angled to its lot also along either
lot axis; and the **place line** through the bay along its forward. A route bends only where two
lines cross and keeps the row's four points, so storage, saves and the tick are unchanged:

- along a row: `[connection, J, aisle, stop]`, down the gate line to J where it crosses a row
  line, along the row line to the aisle point and into the bay;
- along the place line: `[connection, J', P, stop]`, down the gate line to J' where it crosses the
  place line, then straight in; P is the aisle point when J' lies before it, else halfway from J'
  to the stop. A bay in line with the gate (its stop within 1 cm of the gate line) has no crossing:
  its two points lie at thirds of the straight way from the gate to the stop.

A turn off the gate line must lie past the gate; lines within a sine of 0.001 of parallel never
cross. Each candidate is proven by the drive-through rules (`PARK-21`) with the car row: a
1.8 m corridor per leg reaching 2.25 m past both ends, the 4.85 m square at every bend over 30°,
the last leg along the bay, legs of at least 0.1 m that touch only their neighbours. No square is
required just inside the gate unless the route bends there: the car turns off the street on the
road, as a street-edge bay's car and a truck do (owner decision). The shortest valid route over
all gates and candidates wins, lengths compared in whole millimetres; a tie goes to the lower gate
index, then the lower candidate index. Only `+ − × ÷` and square roots are used, so the routes add
nothing to the cross-platform limit `SIM-03`.

Owner decisions: the straight path is tried first, exactly as before, so every bay it proves keeps
its path bits; a car leaves along its way in, nose first, as before; cars meeting in an aisle stay
ignored. A bay no candidate reaches is still rejected, in plain words naming the straight way's
failure: "no way to drive to this spot: straight from the Driveway, {part} {cause}, and no way
along the row or straight down from the Driveway is clear (a car needs a 1.8 m strip of clear
paving to drive on and about 5 m by 5 m of it where it turns): clear the way, move the spot, or
draw this spot's own route (Edit this route)" (the last clause since `PARK-26`).
The rejection carries the shortest failed candidate's route and the shape that blocked it, for
the editor to draw. The asset editor and the placed lot (its inspector included) call the same
validator (`validate_bay` with `DriveLines`; the editor proves in the lot frame, the placed lot
in the world). The editor payload lists each accepted spot's route as `spots` (`street`,
`straight` or `auto`, its Driveway index and the turn squares its proof checked); the editor
draws them (stage C1b, [asset editor](asset_editor.md#lot-checks-docks-and-passages-in-the-editor-park-18-park-19-park-21)).

**The pin is gone (`PARK-43`, 2026-12-03).** Until the `PARK-07` rebaseline the Kenney test pack
carried `[building] car_routes = "direct"`, which kept its lots on the straight path so the
populated fixtures stood still (unpinned, every `small_grocery_store` of the old populated
fixture gained one place, 1,905 to 1,960). `TOOLS-57` TP3 moved the cities to the frozen Kuopio
stock, which pinned nothing, and deleted the Kenney pack; `PARK-43` deleted the key, its
straight-only branches in the placed lot and the editor, and its export round trip. Every car
place is proven as above. A manifest still naming `car_routes` is refused as any unknown key is
("unknown field `car_routes`"), and the asset scanner skips it with that warning; no shipped,
fixture or player asset names it.

Cost: unchanged for a bay whose straight path proves. A bay whose straight path fails pays at most
four candidates per gate, each at most five shape tests (three corridors and up to two squares,
stopping at the first blocked shape), and a candidate no shorter than the best found is not
proven: O(D × c) more per failing bay, c one shape test, so the lot bound keeps its order. A
failing candidate formats its (unread) rejection, as the drive-through proof does. Edit and load
work only; nothing per tick, nothing that reads the city.

#### Long ways (`PARK-25`), as built

Stage C2 of the car routes plan: storage, saving and movement for a car place's way of more than
four points (up to `MAX_ROUTE_POINTS`, 24, the dock route's limit). At C2 nothing produced one;
a place's own route (`PARK-26`, below) is the first producer, lot lanes (`PARK-27`) the next. No
existing lot or fixture has one, so every one is unchanged, bit for bit.

- **Storage.** The place row gains a `way: u32` column (4 bytes a row): `NO_WAY`, or the id of a
  span in the parking system's `car_ways`. A span is 12 bytes (start, point count, length in
  metres) over one shared pool of `[f32; 2]` points (8 bytes a point). The row's `path` keeps the
  way's first, second, second to last and last points, as a dock's row does, so every reader of
  `path` (the road connection, the access, the kerb blockers, the editor) is unchanged. Not
  `DockWay`'s 392 inline bytes: a city with a few long ways pays 4 bytes a place and
  12 + 8 × points bytes a way, nothing else. `ParkingTrip` stays 56 bytes; no progress is stored.
- **Pool rule.** Freed runs go on a free list per point count and freed span ids on their own
  list; a new way of N points takes the newest freed run of N, else appends. Adding and freeing are
  O(points); nothing is moved or compacted, so an edit touches only its own lot's ways. The pool's
  high-water mark is the sum over point counts of the most ways of that count alive at once. A
  test-build audit checks that every live span is in bounds, no two live spans or freed runs share
  a point, and every id is held once or freed once; it runs at every load in test builds.
- **Edits.** `replace_building` takes the ways by anchor beside the bays (the lot reconcile passes
  `LotProof::car_ways`, filled by own routes since `PARK-26`). A kept place (unchanged pose) whose way changes is journalled for its
  doors as a changed path is, and its old run is freed first, so a new way of the same count takes
  the same run and id back; an unchanged way, or the same four points again, journals and writes
  nothing. A removed row frees its way before the swap removal (the column moves with the row);
  a row retired for the car still driving it keeps its way until the car lets it go, as its path.
  A way changed under a pulling car leaves the car on no leg of the new way: its manoeuvre ends
  at the place, as for a changed path (not the dock rule, which retires a held row).
- **Movement.** `maneuver_path` builds `ManeuverPath::Way` on the stack, the lane point and the
  way, reversed for a pull-out, as for a dock's drive. Phases stay `PullIn` and `PullOut`; the car
  faces its next point and leaves along its way in, nose first. Cost per access step for a car:
  one column read more than before; with a long way a copy of at most 25 points and the O(points)
  leg scan a drive-through truck pays. No allocation, no new arithmetic beyond the existing walk.
- **Time.** The way's length is summed once, when it is stored, leg by leg as the four-point
  path's is; `maneuver_seconds` (inside the catchment ordering predicate and the quote stamp)
  reads it, O(1). A place without a long way sums its four points exactly as before.
- **Saves.** Format 126 writes a car row's way as the existing row field `way.route_in` (the dock
  drive's field), only on a row that has one, so a city without a long way writes the parking
  JSON of format 125. A load refuses a way of four points or fewer, more than 24, with a way out,
  with a non-finite point, or whose ends are not its row's path; the pool takes the saved ways in
  row order (ids and offsets are derived, never saved or compared). Format 125
  (`PRE_CAR_WAYS_SAVE_VERSION`) loads as 126 does: it can hold no long way.
- **Memory at scale** (estimates, not measured): 4 bytes a place, about 2.4 to 3.6 MB at 0.6 to
  0.9 million places; with one place in ten on a long way of ten points, 5.5 to 8.3 MB more.

Tests: `simulation/parking/tests/long_ways.rs` (a four-point way stored exactly as before, saved
byte for byte and journalling nothing when republished; a nine-point way stored whole and timed
by its length; edits, a swap removal and a retired row reusing and freeing the pool; a save
round trip, and a row whose path is not its way's ends refused) and
`nodes/sim/core/tests/parking/drive_lines/long_ways.rs` (the drive-lines lots with every place on
an eight-point way with six bends: a resident leaves and parks within 5 cm of its ways and in no
other place, its time the stored length, a save on the way in continuing tick for tick; a format
125 save loading; a way removed under a pulling car ending its manoeuvre). Negative control (run
once, reverted): with the long-way lookup in `maneuver_path` switched off, the car leaves 0.15 m
off its way and the scenario fails.

Verification (fresh, 2026-11-21, rebased on `dev` `69efdd0ba`): `./run.sh --test` PASS (rust 3,105
passed, 244 skipped; godot-main, godot-vehicle); clippy `--all-targets` adds no warning. Against
a release library test binary of `dev` `d4abd72e1` (the branch point, `PARK-24` included), the
`SIM-02` envelope and determinism records (determinism and all 56 day records of the four
workloads, six workers) are byte-equal and the `PERF-06` work counts identical; the recorded
fixture digest test passes unchanged. Timing level F with K22 (the path rule's level; the save
files compare `load_s`, since the format step re-keys the snapshots) is prepared, not run.

#### A place's own route (`PARK-26`), as built

Stage C3 of the car routes plan: a parking place's route drawn by hand in the asset editor and
saved in the asset, for a place the automatic routes do not reach or reach badly. Nothing in the
game edits a route; the placed building's inspector shows the result and the reason only.

- **Data.** `route_in = [[x, z], ...]` on a `parking` anchor: the waypoints between a car
  Driveway's road connection and the place's stop (its centre), asset-local metres, at most 21
  (the loading bay's field and limit). Absent: the automatic route (`PARK-24`), which is never
  written to the file. Manifest validation refuses `exit`, `route_out` and `stand` on a parking
  anchor ("has exit or route_out, which only a loading_bay may carry: a car leaves its spot along
  its route_in"; a stand keeps its existing refusal). An asset without own routes exports byte for
  byte as before; an own route round-trips byte for byte.
- **Proof** (`validate_car_route`, `simulation/parking/validation/route.rs`). The place's own
  checks first (size, paving, structures, other places), then the route `[road connection,
  waypoints, stop]` through `prove_way` with the car row: at most 24 points, legs of at least
  0.1 m, the way never touching itself, a 1.8 m corridor per leg reaching 2.25 m past both ends,
  the 4.85 m square (squared to the place) at every waypoint bending more than 30°, and nothing
  just inside the gate unless the route bends there (as for `PARK-24`'s candidates). End rules:
  - **Start.** The route starts at a usable car Driveway (at least 1.8 m wide, pointing into the
    lot, on a live frontage): waypoint 1 lies inside the lot past the Driveway's mouth (one lead,
    2.5 m, before its approach), along its inward heading, and within 30° of straight ahead of
    its road connection. Of the Driveways it so starts at, the first in anchor order whose proof
    passes is its gate. None: "its own route starts at no Driveway: put waypoint 1 inside the lot
    straight ahead of a car Driveway that points into the lot (within 30° of the Driveway's
    direction)".
  - **End.** The route ends at the stop, appended by the proof; the last leg runs within 30° of
    the place's direction: "the way into the spot from waypoint N runs D° off the spot's
    direction: a car drives into its spot along it, so put the last waypoint in line behind the
    spot (within 30°)".
  - **Legs and bends.** "no room to drive in: the way in from waypoint 1 to waypoint 2 crosses
    another parking spot (a car needs a 1.8 m strip of clear paving along it, reaching half a car
    length (2.25 m) past both ends)"; "no room to drive in: the bend at waypoint 2 hits the
    building or another structure (a car needs about 5 m by 5 m of clear paving to change
    direction by more than 30°: bend by at most that much at each point, as chords of an arc, or
    give it the room)"; "the way in touches itself: ... (a way may not cross or touch itself)".
  - **No fallback.** Every route rejection ends with ". This spot follows its own route: move its
    waypoints, or choose Back to automatic", carries the route it was tried along and the failing
    leg or shape, and blocks export in the editor; no automatic route is tried for the place.
  The freight texts are unchanged; the row table gained `bend_limit_deg` (car 30, freight 15) for
  the words and the arc chords.
- **The pin.** `car_routes = "direct"` governed the automatic routes only: a place with its own
  route used it on any lot. The key is gone (`PARK-43`).
- **Row and way.** A proven own route of four points is the row's `path` itself; of three (one
  waypoint), the path splits the leg into the spot at its middle (the same line); of five or more,
  the path holds its ends and the whole route goes to the long-way pool (`PARK-25`) through
  `LotProof::car_ways` and the two lot reconciles; a site that holds no parking clears them with
  its bays. Movement, time and saves are `PARK-25`'s, unchanged.
- **Cost.** A place with its own route: O(gates × (points² + points × c)), points at most 23, at
  the lot proof's moments (completion, a road edit within 8 m, an asset reload, an undo); its
  automatic candidates are not run. A place without one: unchanged. Nothing per tick.

The editor ([asset editor](asset_editor.md#lot-checks-docks-and-passages-in-the-editor-park-18-park-19-park-21)):
the selected place's route panel offers **Edit this route** (`route` command, op `pin`: Rust takes
the route the lot check shows, or a rejected place's last tried route, else the straight path
through the first usable car Driveway, and writes its inner points, rounded to 0.1 mm, as
`route_in`; refused for a street-edge place and for one that already has its own), the loading
bay's waypoint tools for its way in, Add arc in 30° chords (`floor(angle / 30°) + 1`: four for a
quarter turn), and **Back to automatic** (op `unpin`, which removes `route_in`; deleting the last
waypoint does the same). Each is one undo step. The payload's `spots` gain kind `yours` with the
whole route; the preview draws it solid, an automatic one dashed.

Tests: `route/tests.rs` (a two-bend own route, its row path and a long one; a post in a bend's
square named; the start and end rules and a way touching itself), `editor/tests.rs` (every
fixture-pack spot reached from a Driveway pins its shown route, proves `yours` on the same points
and is restored exactly by Back to automatic; an own route drawn whole (on a pinned lot until
`PARK-43`), its arc in 30° chords, a failing one carrying the hint), `asset_export.rs` (round
trip; way out, exit and stand refused), `nodes/sim/core/tests/parking/drive_lines/long_ways.rs` (the `PARK-25` scenarios
now produced by own routes through the real lot reconcile: six-point ways, a resident leaving and
parking within 5 cm of them, a save on the way in continuing tick for tick, Back to automatic
under a pulling car; a two-waypoint route stored as the plain path the automatic route takes; a
failing route rejecting its place with the hint and no fallback) and the Godot
`asset_car_route_test` (the panel's commands and their undo steps, export round trips).

Verification (fresh, 2026-11-21): `./run.sh --test` PASS (rust 3,112 passed, 244 skipped;
godot-main, godot-vehicle); clippy `--all-targets` adds no warning. Against the release library
test binary of `dev` `d4abd72e1` that `PARK-25` was compared with (whose records the `PARK-25`
branch matched byte for byte), the `SIM-02` envelope and determinism records (determinism and all
56 day records of the four workloads, six workers) are byte-equal and the `PERF-06` work counts
identical; the recorded fixture digest test passes unchanged (no fixture asset has an own route).
Timing level F with K22 is prepared, not run.

#### Drawn turns (`PARK-29`), as built

A car or truck pulling into or out of a lot place or a dock is drawn round each bend of its
manoeuvre on a circular arc tangent to both legs, where it used to pivot at the point (the
renderer only slerped its heading). The drawn pose only: the simulation walks the polyline as
before, and positions, arrival ticks, saves and the determinism records are unchanged
(owner decision: a drawn arc of fixed radius, no proof, no storage).

- **Which bends.** Every interior point of the polyline the manoeuvre walks
  (`maneuver_path`: the lane point, then the place's route or way, reversed for a pull-out):
  four-point paths, long ways and own routes, automatic or hand-drawn, building lots and parking
  lots, and docks' paths and authored ways. The ends are not rounded here: the stop, and the
  lane point, which the gate turn rounds ([below](#the-gate-turn-park-31-as-built)).
  The road connection is an interior point (the hop from the lane meets the route there), so its
  bend is rounded too; at a gate square to the road it is under 5°. A bend under 5° keeps its
  corner; so does a reversal (180°). Kerbside places (`PARK-05`) are drawn as walked.
- **The arc.** Wanted radius R: 2.5 m for a car, 6 m for anything in a dock manoeuvre (every such
  vehicle, a van included, is proven with the freight body). Bend θ: tangent length
  `t = min(R tan(θ/2), half of either leg, 6 m)`, radius `t / tan(θ/2)`. Half a leg at most, so
  two arcs never overlap, each leg's midpoint stays on the stored route and a short leg shrinks the
  arc smoothly towards the old pivot (a 2 m leg between two right angles: radius 1 m). The 6 m cap
  binds only past 90° for a truck (past 135° for a car), and bounds how far the drawn pose lies
  from the simulated one: within 12.05 m (`MAX_DRAWN_OFFSET_M`, since `PARK-31` the larger
  bound of the gate turn's hop half, 34.3 m).
- **The mapping** (`simulation/parking/turns.rs`, `drawn_turn`). The snapshot's existing leg scan
  (`local_access_target_segment`) names the leg the vehicle is on; its progress is its position
  projected on that leg. The `2t` of route around a corner maps linearly onto the arc, so the
  vehicle stands at the arc's middle while it is at the corner, is drawn at its own position on
  every straight part (bit for bit, facing the leg's end as before), and slows to `θ / (2 tan
  (θ/2))` of its speed on an arc (0.79 at 90°). It faces along the arc. A reversing truck
  (`yard_pose_reversed`: backing out of a dock, or into one marked `tail_in`) is drawn on the same
  line facing the other way: the arcs depend on the polyline, not on the direction it is walked,
  so a truck backing out along its way in passes the poses it drove in through.
- **Freight ways.** A dock's authored way bends by at most 15° a point (chords of an arc,
  `arc_waypoints`): rounded with the truck's radius, the drawn line keeps within 6 cm of the chords
  and within 8° of each chord's heading. They look as before, with the heading steps between
  chords gone.
- **Cost.** Per posed manoeuvring vehicle, per snapshot: the polyline copy and leg scan the facing
  already made (O(points), at most 25), then O(1): the two bends at the current leg's ends, a
  `sin_cos` and an `atan2` each, no allocation. Other cars pay nothing new. The camera cull tests
  a manoeuvring car's stored position widened by `MAX_DRAWN_OFFSET_M` (a box, where it tested the
  point), so the culled pose stays the full pose bit for bit; a few more off-lane cars near the
  view's edge are posed. Per-frame work (the snapshot), so level F timing applies; not run (below).
- **Editor.** The lot payload's `spots` gain `drawn`, the line the car is drawn along
  (`rounded_line`: each arc sampled at least every 10°); the asset editor's Car routes draw it,
  dashed for an automatic route and solid for an own one, over the stored route as a fainter thin
  guide. Own routes keep their waypoint handles on the stored route. The editor's route starts at
  the gate's road connection, so its first bend in the game (from the hop) is not shown.

Known limits:

- The drawn body may overlap a neighbouring place, or leave the paving the lot proof proved, by up
  to about 0.6 m at a 90° bend (0.34 to 0.36 m at 30 to 45°): the proof proves a pivot square,
  which only fits a 0.2 to 0.35 m arc (the `PARK-29` analysis; accepted by the owner).
- Cars joined and left the lane with a turn on the spot at the lane point until
  [the gate turn](#the-gate-turn-park-31-as-built) (`PARK-31`).
- On an arc a vehicle is drawn slower than it moves (to 0.79 at 90°) and catches up on the next
  straight part; its simulated timing is unchanged.

Tests: `simulation/parking/turns.rs` (a right angle drawn on a circle of the wanted radius, facing
along it, coinciding with the route at its ends, leg midpoints and straight parts, the arc's middle
at the corner; short legs and slight bends; a chord-arc way within 6 cm; a reversed route on the
same line; the editor's sampled line), `nodes/sim/core/tests/parking/drive_lines/long_ways.rs`
(the own-route lots: on every tick of both manoeuvres the car is drawn on its way's rounded line
facing along it, where it is on straight parts, the snapshot's instance at the drawn point; its
positions, trip rows and arrival tick for tick as in a city that builds no snapshot),
`docks/drive_through.rs` (a drive-through truck drawn on its chords as before, facing its travel),
`docks/backs_in.rs` (a backed-into dock's truck drawn where the nose-first one is, bit for bit,
facing the other way) and the Godot `asset_car_route_test` (the routed spot's drawn line, rounded,
same start and stop).

Verification (fresh, 2026-11-21): `./run.sh --test` PASS (rust 3,120 passed, 244 skipped;
godot-main, godot-vehicle); clippy `--all-targets` adds no warning. Against the release library
test binary of `dev` `d4abd72e1` that `PARK-25` and `PARK-26` were compared with, the `SIM-02`
envelope and determinism records (determinism and all 56 day records of the four workloads, six
workers) are byte-equal and the `PERF-06` work counts identical; the recorded fixture digest test
passes unchanged. The populated-city snapshot equivalence (`culled_snapshot_matches_full_pose_on_a_populated_city`,
release, 6,002 compared frames) passes with the widened cull. Timing level F with K22 (the
snapshot is per-frame work) is prepared, not run.

#### Crossing the road (`PARK-32`), as built

A car or truck enters and leaves a lot, driveway, dock or freight gate from the far side of its
road where it may cross there: a road without a raised median, one lane crossed, 15 m from the
lanes' ends (built 2026-11-23 on branch `park-32`, not landed). A building door keeps its reach
from before (both sides of any road without a raised median) and is crossed to by the same rule
where it holds, untested as before elsewhere. Entering, it waits in its lane at
the detach point for a gap in the crossed lane (followers queue behind it) and gives up after 30 s
to come back on the near side; leaving, it waits at the access mouth off the road for a gap in the
crossed lane and its target lane, a gap measured at the speed of the body behind it, so a car can
join a standing or crawling queue where someone leaves room; a resident's car that has waited 30 s
there leaves on the near lane instead and lets routing turn it round. While it crosses it holds an entry in
the crossed lane's bucket, so lane traffic and every other crossing see it. Vehicles leaving
through one mouth wait one behind another on their way out, a body and 1 m apart, one at a time at
the mouth, and a parked one leaves its place only with room behind the line (the leaving line,
which also ends `dev`'s stack of same-side exits held on one lane point). Routing prices the far side by the straight
crossover plus 5 s. Rule, gap test, claim, bounds and save:
[`entrance_and_exit.md`](entrance_and_exit.md#lanes-to-cross-park-32-as-built).

#### The gate turn (`PARK-31`), as built

A car or truck joining or leaving its lane at a lot or yard gate is drawn on a quarter circle
between the lane and the hop, where it turned on the spot at the lane point (built 2026-11-22,
landed on `dev` 2026-11-22). Drawn pose only, as `PARK-29`: no saved state, nothing written back.
The rule, the predicates and the limits are in
[`entrance_and_exit.md`](entrance_and_exit.md#the-lane-hop-of-a-lot-or-yard-manoeuvre-park-29);
in short:

- **Radius** by body class: car 2.5 m, freight carrier 6 m, from `R` before the lane point
  (entering) or to `R` past it (leaving), the vehicle at the arc's middle at the lane point on
  either side of the switch (car 0.73 m, truck 1.76 m toward the kerb, 1.04 m and 2.49 m from the
  lane point, turned 45°). On the lane the arc is an offset from the car's lane pose in its own
  frame, so it bends with a curved lane and meets the lane pose where the reach begins; off it a
  cubic leads from the arc's middle onto the lot's rounded line `R` along the route.
- **Held and waiting.** A car held at its attach point, one waiting for a busy detach slot and a
  truck waiting at its gate for a dock stand at the arc's middle facing along it (the held car
  faced a fixed world direction before). Any other held car faces its lane.
- **Signals.** Steer from the arc's curvature on the lane as off it (`CarPath::Lane { gate }`),
  the estate and the pilot truck at the 35° lock on their arcs; indicators and brake as before;
  the roll follows the drawn travel, which no longer jumps at the switch.
- **Cost.** The test every lane car's pose takes is two column reads (the planned detach and
  attach lanes) compared with its lane; only within reach of its own lane point does it read its
  trip, route and class. O(1), no allocation, no new pass or structure. The cull widens car lane
  boxes by 2.5 m (`GATE_LANE_OFFSET_M`) and every off-lane car's stored position by
  `MAX_DRAWN_OFFSET_M` (34.3 m).

Measured (fresh, release lib test binary, `vehicle_rows_uploaded_on_a_prepared_city` on the
prepared 10k city, six workers, 1,190 measured frames per view, the method of `RENDER-66`): of
the city's 745 cars on a road lane a frame (738 in the district run), 4.4 (4.2) are on their gate
turn, 0.6 %; the gate test over every lane car costs 6.1 ns a car (7.4), about 5 µs a frame for
the whole city on one thread, where the snapshot tests only the cars it poses. The drawn cars and
rows a frame are those of stage 1b to the last decimal (street view 28.66 cars, 5.23 buckets and
28.66 rows uploaded; district 826.6, 6.0, 826.6); cars steering in the street view 1.17 a frame
(1b 1.11), the gate turn's.

Tests: `simulation/parking/turns/gate/tests.rs` (the lane half on its circle and meeting the lane
pose; a long square hop finishing the circle; every hop, a truck's 3.2 m one turning at once, a
car's, a skewed one and a straight-on one, continuous in position and heading both ways within
the offset bound; the hand-over to the lot's line; a 10 m crossing straight then arcing),
`nodes/sim/core/tests/parking/gate_turn.rs` (a resident's whole trip near both gates through the
snapshot's pose: no jump in position or heading at either switch, drawn on the arc on its lane;
held at its attach point it stands where it joined, 45° to its lane; on a 40 m curve the lane
half meets the lane pose and the arc's middle exactly, smooth between), `docks/backs_in.rs` (the
truck's round trip through two tail-in yards: no jump, on the arc on its lane at both gates,
within 3 m off it), `vehicle_signals/tests.rs` (a lane car on its gate turn steers by the arc).
The `PARK-29` tests that pin the lot's line skip the gate turn's reach.

Verification (fresh, 2026-11-22): `./run.sh --test` PASS (rust 3,146 passed, 245 skipped;
godot-main, godot-vehicle); clippy `--all-targets` adds no warning. Against the release library
test binary of `vehicles-1b` (`865772e1e`) as control, run fresh, the `SIM-02` envelope and
determinism records (determinism and the day records of the four workloads, six workers) are
equal, `envelope.json` apart from wall clock. Timing level F with K22 (per-frame work) is
prepared, not run.

#### Bay markings (`PARK-30`), as built

Every lot shows where its cars and trucks stand, drawn from the places the lot proof published,
so no asset models its own paint and a rejected place draws nothing (`simulation/parking/paint.rs`).
A car place gets a white line along each side, from its entry edge to its head, and one across its
head; the entry stays open to the aisle or street. A `loading_bay` gets an L at each of its four
corners: two legs along its edges from the corner, `CORNER_LEG_M` (0.8 m) each, or half the edge
when that is shorter. Lines are `LINE_WIDTH_M` (0.10 m, the Finnish lane line), clean white.

Every line lies inside the places (the owner, 2026-11-22), so no paint reaches a kerb, a walkway
or the ground beside the lot. Each mark is a piece of a place's edge with the direction into the
place; pieces on one edge line (directions within 1e-4 rad, offsets within 1 cm) that overlap or
touch (within 1 cm) merge. Where places lie on both sides of the edge (the side two neighbours
share, the heads of two rows parked head to head, the edge two docks share) the line is centred
on it, drawn once, half in each place. Where a place lies on one side only (a head line, the
outer side of a row, a lone place's sides, a dock's corner marks) the line lies inside it, its
outer edge on the place's edge and its 0.10 m inward. A row's heads are one line, the head line
spans the place's width (it no longer runs half a line past the sides), and the corners close
square where the side and head lines overlap. The result is sorted, independent of place order
(`paint::merge_marks`). Before (`PARK-30` as first built), lines were centred on the edges: half
the head line lay beyond the head, and outer sides and corner marks 0.05 m outside.
Kerbside bays draw nothing here: their bay paint is `PARK-04`, and the kerb's line stays the road
marking's.

Each merged line is one instance of a 1 × 1 m quad (`WorldMaterials.lot_paint_mesh()`, the road
marking material, so it takes the cloud shadow and the street lamps, receives shadows and casts
none). It lies on the visible surface (`GradedSurface::surface_height_at`, read through one graded
gather over the lot's lines, `gather_near` and `surface_height_near`, bit for bit the point
query's heights at a seventh of their cost) plus the road markings' 4 cm decal lift, tilted along
the line; where the surface bends under it by more than 2 cm, half
the lift (a place reaching a graded tie-in), the line is halved, down to 0.5 m pieces (the finest
graded lattice), so it never sinks into the ground, and on a level pad a line is one instance and
five height queries.

The store keeps each building's rows, and a 512 m parking chunk publishes its buildings' rows one
after another. A building is marked when one of its places or docks is added, removed or changed
(`replace_building`, `replace_docks`) and when the ground under one changes (`invalidate_ground`
finds them through the chunk lists; docks, in no car chunk list, have a list of their own per
chunk for this alone, `Place::chunk_slot` being a dock's slot there; a dense change and a load mark
every building; a new car profile marks none, its ground being unchanged); custody never marks one.
A snapshot lays the lines of the next marked buildings in parallel, O(P log P + lines) for a
building's P places and docks, up to `PLACES_PER_SNAPSHOT` (32) places and docks, in building id
order and one building at least; the others wait for the next snapshots, still drawn as they were.
A load or a ground reset rebuilds every building at once. The snapshot republishes, under a
revision, only the chunks whose buildings' rows changed bit for bit; a chunk publishes its
buildings' row lists, shared with the store, and only the bridge joins them (one copy on the
Godot side, as before); nothing runs on a frame without a change. `parked_cars.gd`
asks for the chunks changed since the revision it holds (one call a frame, empty when none) and
the stream node draws each chunk as one `MultiMesh` slot of a second parked layer
(`ParkedLayer::paint`): one draw call per chunk in range, none in the shadow pass, to
`PAINT_DRAW_DISTANCE_M` (400 m, where a 0.10 m line is a quarter pixel) plus the chunk's reach.
Render data only: nothing in the simulation reads it and nothing is saved.

The asset editor's lot check returns the same rows for the accepted spots and docks
(`paint_rows`, on the flat lot), drawn on the preview's paving
([asset editor](asset_editor.md)).

Measured 2026-11-22 (diagnostic, not acceptance timing; release `$TEST_BINARY` of the branch, 8
workers, prepared cities: `METRUM_PERF_RESIDENTS=<n> METRUM_PERF_CACHE=<cache> $TEST_BINARY
nodes::sim::core::populated_city::parking_supply::lot_paint_cost_on_a_prepared_city --exact
--ignored --nocapture`):

| City | Places | Merged lines | Instances (triangles) | Chunks | Largest chunk | Load build | One 12-place lot |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 10k | 11,860 | 33,120 | 79,075 (158,150) | 24 | 4,987 | 197 ms (point queries) | 0.47 ms (point queries) |
| 30k | 31,477 | 88,033 | 212,556 (425,112) | 64 | 4,937 | 70 ms (544 ms with point queries) | 0.14 ms (0.70 ms) |

The fixture's lots are mostly house driveways on graded ground, so a line averages 2.4 pieces; on
a level pad it is one. The load build runs once, at the first snapshot after a load. A first cut
that repainted a whole chunk per edit and split at 5 mm cost 74 ms for one edit in a dense 10k
chunk and 3.4 pieces a line. The 10k row predates the gathered heights (its prepared city was not
kept); its lines and instances are unchanged by them.

Frame tail (2026-11-22, round 2). The first build's level F session read the 30k 32x tail worse
than `dev` (p99.9 7.40 -> 8.81 ms, max unpreempted 8.71 -> 9.42 ms; the same city, its records
equal), all in the frames at minute 4 of an hour: the hour's construction publishes site changes,
and every lot within the graded change reach of them (`GRADED_CHANGE_REACH_M`, 67.5 m) is marked,
up to 46 lots and 107 places on that city, nearly all house driveways on graded ground. The next
snapshot repainted them all with a graded point query per height (2.4 ms of one worker, 1.4-2.0 ms
on eight) and copied the republished chunk's rows (0.2-0.3 ms): the snapshot of those frames went
from about 2.1 to 4.1 ms. Half of those hourly repaints changed nothing (the same lots, the ground
graded again to the same heights), which only a rebuild can tell. The fix: heights through one
gather a lot (a seventh of the work, bit for bit the same rows on every lot of the city), at most
`PLACES_PER_SNAPSHOT` places a snapshot (that burst paints over four snapshots, about 70 ms at
60 fps; a large road edit's lots, a few hundred places, within a second; the old lines stay drawn
meanwhile), and no row copy on the simulation thread. A new car profile no longer repaints every
lot (it moves no ground). Level F session after the fix (boot-matched, release library test
binaries, 8 workers on the P-cores, the control `dev`'s code; `./run.sh --timing --level F
--control <dev> --branch $TEST_BINARY --base dev --k22`, the noisy rows rerun with `--rerun`):

| 30k | `dev` | branch | Verdict |
| --- | --- | --- | --- |
| 32x p99.9 | 7.50 ms | 7.91 ms (+5.4 %) | level (was 8.81 ms, worse) |
| 32x max unpreempted | 8.48 ms | 8.39 ms (-1.1 %) | level (was 9.42 ms, worse) |
| 32x mean / mean snapshot | 4.29 / 1.25 ms | 4.23 / 1.22 ms | level / better |
| 1x max unpreempted | 5.69 ms | 5.01 ms (-12.0 %) | better |
| 1x mean snapshot | 0.853 ms | 0.845 ms | level |

The branch's worst unpreempted 32x frames are still the minute-4 frames, now with the control's
snapshot time (2.0-2.4 ms); the higher of its two p99.9 rows (8.16 ms against 7.65 ms) comes
from frames another task preempted (4.5 ms of run-queue wait).

### Edits and towing (`PARK-01`, `PARK-05`)

Road and building edits reconcile the affected sources at the existing publication and edit hooks.
`SimCore::reconcile_parking_frontages` takes the buildings within 8 m of the touched edges through
the site-cell index, revalidates their lots and blockers, then reconciles the kerbs of every
touched edge and of every edge whose blockers moved, through `replace_source`: an unmoved bay keeps
its car, and a removed one tows it. Splits, frontage changes, road demolition and detachment, asset
reload and undo all pass through this and the site journal. A building a road, road edit or
explicit placement demolishes when it takes zoned land (`ZONE-09`-`ZONE-11`) is a building
removal like a bulldoze: its lot places go through the same site journal and their cars are towed. Removing a bay never refuses the edit:
claims on it are cancelled and a car in it is towed to free supply near home, else stored off-map.
A resident's car is towed by its home door's catchment, the debug fleet's by the geometric
`nearest` (straight line, walking speed). Stable handles order the towing. Undo reconciles live
occupancy; it restores no fleet snapshot. Before it reads any parking it runs the commit's attachment
repair over the restored edges and the buildings that fronted the edges it removes, as a split left
them on an edge that no longer exists (`PARK-10`). Load validation rejects a kerb place whose edge is
missing, deleted or has no parking on that side, and a lot place whose building is gone. A
detached explicit site retains its rigid pose (`building_detached_poses`), so losing a driveway
road disables its supply without breaking a save.

A road edit whose lanes touch an agent's route clears its access plan
(`clear_route_plan_after_road_edit`), including an agent already on its access path. Access
ingress then ends the leg where it was going (`PARK-11`, fixed on `econ-28` in round `E3`,
2026-11-09): a pull-in in its
bay and a walk to the car at the car, both marked `ready` exactly as a leg that reaches its end,
so the parking phase occupies the bay and plans the next leg from there; only a leg that ends at
a door, a walk to the door or a trip without parking, arrives at it. Before, every agent without
a plan arrived at its target's door: a driver pulling into its bay went in with the car still on
the driveway, which debug builds stop on ("resident/move-in car leg must end at parking, never a
door") and release builds skip, seating the driver at the door with its leg still a pull-in.
Latent on `dev` too: `a_road_edit_under_a_pull_in_ends_it_in_its_bay` fails on `6d09be0c`.

Access egress has the same case for a resident leaving by car (`PARK-53`). On the walk to the car,
before the sidewalk, or on the pull-out, an agent with its plan dropped, or its way onto the road
gone stale, waits where it stands for the same tick's commit, which plans the leg again
(`leaves_by_car`, `recover_parking_leg`): the walk from the door or bay it left, the pull-out from
its bay. Before, it was put back indoors with its leg kept, and an agent indoors on a leg is never
a departure candidate: it stayed in for good, with the household's car and a bay taken. Any other
agent, on foot all the way, still goes back inside and leaves again.

A level change of a building tows no car of its lot (`BUILD-09`): it waits while a car stands in,
is booked into or leaves one of its places, or a truck holds a dock
([level changes](demand.md#level-changes)). A drop-off car holds no place, so it does not make the
change wait and may be moved with its stop; a car at the kerb where the new layout opens its drive
is towed as at a road edit. A walker does not make it wait: its door, walk way and kerb point move
under it, and it walks on without a jump. Off its access path it heads for the path's nearest point
at its own speed (`advance_along_local_access_path`, O(points)); leaving, it joins the sidewalk beside
the new kerb point; arriving, it leaves the sidewalk where it stands at the planned point and crosses from there
(`entrance_moved_along`). A door that has not moved gives the same steps to the bit. Only a change
that moves the building to another road edge drops the walk's plan, as a road edit does.

### Construction sites (`PERF-25`)

A building under construction has no parking (the user's decision of 2026-11-16): its lot is not
parking supply and its door holds no list until the building is finished. One predicate,
`holds_parking` (the building is operational), decides both halves. The site's lot is still laid
out for its kerb blockers, so its driveways and bay entries keep the kerb clear from the placement
on and completion moves no kerbside bay; its bays are never added, so no car reserves, parks in or
is towed to one and no door's list holds one. Nothing needs the site's own list: a site has no
household capacity and no job, is neither a shop nor a service, and freight and planning skip it.
Completion (`complete_construction`) journals the lot, and the `ConstructionComplete` event
publishes it at once (`complete_construction_site`) through the ordinary site publication: the
bays, the door's list and the near doors' gains, before anything reads the finished building. A
site bulldozed before completion leaves only its kerb blockers to remove. A save holds no bay of a
site; the load rebuilds every list but the sites', and the completion, rescheduled from the site's
deadline, publishes the lot as in the unbroken game. The building inspector shows a site's valid
place count as 0.

Every spawn's frame is cheaper for it: the new door's walking searches and table, its bays'
access and the near doors' additions move to the completion's frame, one game hour or more later.
A site completes half a game minute after its whole construction hours
(`CONSTRUCTION_COMPLETE_DELAY_SLOTS`): on the hour it would complete in the slot of that hour's
first construction start, and both publications would share a frame.

### Parked-car rendering (`PARK-01`, `PARK-02`)

Dirty chunks publish immutable versioned buffers: per vehicle look (`RENDER-65`, the catalogue's
pick from the car's handle, as when it drives) its cars' 12-float MultiMesh transforms, their
custom data (the paint; every lamp bit zero) and stable car IDs; the stream node draws each look
in its four tier buckets by visibility bands ([vehicles.md](vehicles.md#tiers)). Unchanged chunks
send nothing. Shared `vehicle_resources.gd` keeps moving meshes and materials identical; parked
meshes omit lamps and beams.

Parked cars have the moving cars' draw distance (`RENDER-48`, 2026-11-13): their materials fade a
car out by its own distance from the camera over the same band (`CAR_FADE_START_M` 2,000 m to
`CAR_DRAW_DISTANCE_M` 2,500 m, the one setting both read), and each parked bucket's batch ends its
visibility range where none of its cars can be within the draw distance, so the engine skips it
in the main and shadow passes. Every parked car is still published and installed; only what Godot
draws changes ([record](terrain.md#parked-cars-draw-distance-render-48-2026-11-13)).

Moving cars and parked chunks reach Godot from one `RenderSnapshot`, and the render path takes no
core lock for them:

- The sim thread rebuilds dirty chunks while it builds the snapshot, in the same lock as the
  agent poses (`SimCore::publish_parked_chunks`), and the snapshot lists every chunk Godot has not
  acknowledged as shared `Arc` buffers. The agents' frame job reads cars and chunks under one
  read of that snapshot and Godot installs both in the same frame (`advance_agent_frame`,
  `RENDER-47`; `get_vehicle_frame` reads them the same way for tests), so a car crossing a bay's
  edge is in exactly one of them on every frame Godot draws, including when it skips snapshots: a
  skipped chunk stays listed. There is no `busy`
  answer and no epoch to compare. Model and colour persist across the switch.
- Godot answers through atomics, never the lock. `acknowledge_parked_cars(epoch, serial)` says it
  installed everything up to a publication serial; an answer from a replaced world is dropped and
  a serial only rises, so a late answer cannot discard a newer chunk. A renderer reconnect asks for
  a full republication, and the next snapshot lists every chunk once more. The request carries the
  serial the renderer had installed (plus one), and the simulation serves each value once: the
  renderer keeps asking from the snapshots it still reads until the republication arrives, and
  such a repeat no longer starts a second republication (`PARK-13`, found 2026-11-12: the second
  one re-sent every chunk after the renderer had installed the first). The `parked` key is absent from the
  frame when nothing changed, and the listed `Arc` vector is rebuilt only when a chunk or an
  acknowledgement changes it, `O(listed chunks)` pointer copies.
- A chunk lists the bays its parked cars stand on (`Chunk::parked`, with `Place::parked_slot`: 12
  to 20 bytes a bay as the list's room doubles, derived, never saved, rebuilt at load). `occupy`,
  `release` and `set_moving` keep it in O(1) and allocate nothing, because `add_place` reserves the
  room. A rebuild reads that list and never an empty bay. It is O(C log C), not O(C), for a sort:
  the buffer's order is bay handle order within each bucket and the list has none. A sorted set
  would drop the sort, but allocate on custody events, and those are the hotter path.
- A steady rebuild allocates nothing on the sim thread. A publication is three flat buffers, and
  each chunk keeps the one its last publication replaced (`Chunk::spare`). The next rebuild writes
  into it once nothing else holds it, so a chunk owns at most two: 112 bytes per parked car at the
  chunk's peak. A snapshot's list is the only other holder, and the snapshot being rebuilt lets go
  of its list first; update lists take turns the same way, and rebuild slots and the pending list
  are reused. A buffer grows when its chunk has more cars than ever before, and a chunk's first two
  rebuilds make its buffers. Packing a chunk for Godot still allocates, on Godot's thread.
- A chunk's reuse never waits for an answer. Only the newest publication of a chunk is wanted, so
  one it replaced is free as soon as its last holder lets go, acknowledged or not. Headless, where
  nothing answers, a chunk is listed once and keeps one spare: list and pool stay bounded by the
  chunks ever touched, and each dirty frame copies that many pointers.
- One off-lane path still try-locks the core: the agents' frame job re-grounds interpolated
  off-lane cars (on the background pool since `RENDER-47`). It is `dev`'s, and failing it draws
  the snapshot's own validated pose, so the car still updates.

**A parked car stands on its own street or lot.** `SimCore::parked_ground_pose` reads its own
surface, not `dev`'s visible one: a bay on the ground takes the road on the ground
(`grounded_height_at`) or the graded ground, so a deck overhead never lifts it; a kerb bay on a
bridge or in a tunnel takes the road piece nearest its own height (`height_nearest_at`), so it
stands on its deck or tunnel floor. Same contacts and one gather, so the cost of the exact solve;
moving cars keep `dev`'s solve. A car in its pull-in or pull-out under a deck is such a moving
car, and takes `dev`'s top surface for those seconds.

**Parked poses are cached.** Each place keeps one grounded 12-float pose and the model it was
solved for (`Place::ground`, 49 bytes a bay, 4.9 MB at 100k bays), derived and never saved. A
pose belongs to a model, because each model has its own contacts, so a car of another model
arriving at a bay takes one solve, and a rebuild is otherwise a copy: a custody change solves
nothing for the other cars of its chunk. A full table of the five models would remove that one
solve per arrival for 241 bytes a bay and five solves per bay at every publication; an arrival
costs a car no more than one frame of off-lane grounding, so it is not worth that.

A pose goes stale only if the ground under it moves, and a bay is not re-added for that: the
pose key of `replace_source` holds the bay's own position and heading, not what a neighbouring
piece, pad or base edit does to the surface its contacts read. So invalidation does not rely on
reconcile. The four records of the graded edit journal (`record_graded_road_edit`, `_site_edit`,
`_base_edit`, `_reset`), which every graded ground change passes, forget the poses within the
change's reach plus the longest car's contacts and dirty the chunks with a car there. Road changes
cover every piece, bridges and tunnels too; a reset covers a load, a new world and a dense terrain
undo. Two paths outside the journal call the same invalidation: the undo of a bulldoze, whose
restored site records no site change, and a new car profile at mesh load. The next snapshot
solves what was forgotten, so the first publication after a load rebuilds every parked pose.

### Household cars and custody (`PARK-02`)

A household owns at most one car. The zoning registry's classification of
`Building.zone_profile_runtime_id` decides: low density 100%, medium 75%, high 50%; an explicit
home without a zoning profile counts as low density. The saved mobility seed and the stable
household handle pick the bucket, so dense storage indices and worker scheduling do not take part.
Household removal releases claims and deletes the car. A child never drives, in a household with
a car or not.

A new car reserves the first free fitting place of its home door's catchment before it drives in.
With no place it stays off-map and unavailable, and supply and release events wake only nearby
waiting home chunks. A woken car drives in from a border; with no border that reaches its home it is
towed into the free bay (`PARK-10`). A resident keeps the vehicle handle through an outing: `reserve_trip` takes
exclusive custody and the destination together, in the ordered phase. The driver holding the car
takes it along from every door it stands by ([the itinerary](#the-itinerary-park-02), `PARK-47`).
Returning home releases custody even if the car stays at a distant bay, as when no bay was
free near home or no car trip could be made.

### Door catchments (`PARK-02`)

Each door publishes one candidate list from two bounded directed searches over the pedestrian
lanes, one each way (`WalkField`), connector lengths and zebra links included, out to 400 m of
walking (`400 / AGENT_WALK_SPEED_MS` seconds). A place is a candidate if it lies within 400 m in a
straight line, which only rejects the impossible before the walk is read, its walk is within the
limit, and it is not on another building's lot, unless that is a parking lot (`PARK-56`,
`ParkingSystem::place_owner`: O(1) a bay, read once for all doors of a rebuild). Every door has foot access (`ROAD-109`: a building stands on a side with a sidewalk),
so a catchment reaches its bays on foot lanes and no walk leaves them. The list is ordered by
walking seconds, then the fixed free-flow bay manoeuvre, then the place handle: a single list
cannot order equal walks by an origin-dependent road trip, so the manoeuvre is its tie-break and
the departure quote prices the actual road route.

Existing site cells find the doors affected after a building, place or footpath publication. A
new placement is included at once, without rebuilding the economy's lazy vacancy and chunk index.
Occupancy never rebuilds these lists, and a departure never route-queries each candidate. A
place's cached driveway access keeps its edge, side, stations and positions; its lane ids are
derived live from that edge's lanes in O(lanes on the edge), because a terrain edit or a dense undo
renumbers every lane while republishing only the places near the edit.

**The invariant.** A load rebuilds every list, so a live list equals what a rebuild from scratch
gives, bit for bit, every time the simulation reads it. Test builds audit it after each
publication (`audit_candidates`): the doors the edit reached, sampled, and a sample of every other
door, with each reachable bay's access. A lane's label is the least left-to-right float sum over
every path to it, which depends on neither the settling order nor the search stopping once the
lanes it was asked about have settled.

**Rebuilding a door.** A rebuild derives what does not depend on the door once: each bay's foot
ends, driveway time and economy ends go into a table grouped by chunk, and the foot lanes in reach
of the rebuild's doors into a compact graph (`FootGraph`) with successors and predecessors read
once, so the searches never scan a junction for predecessors. A door then pays for its two searches
and the bays of its nine chunks. Its labels live in per-worker stamped arrays, so no door pays for
the size of the city.

**A site edit** leaves the lanes alone, so it rebuilds only the changed buildings' own doors. Any
other door can only gain or lose the changed bays, which `replace_source` and `remove_place`
journal: added, removed, reactivated, or on a new path, and the bays that follow a host's door to
another side of the road. The rest of its list keeps its bits. The doors within a changed bay's
straight-line reach take one test against a single search from all the changed bays, and those in
reach run their own searches, cut short once the bays' lanes have settled. Economy ends gain the
new bays' ends; a door that lost a bay keeps its ends if another bay on that edge still gives them,
since a target names its frontage edge, and otherwise reads them off its whole list, each bay's ends
derived once across all such doors. The changed buildings' own doors and the others run side by
side.

**A road commit** changes the foot lanes, so every door in reach is rebuilt, around 2,000 near a
long edge. Its supply and doors wait for the frame after it, which its routing hold leaves empty
([`roads.md`](roads.md) D7): no simulation phase runs in between, so none reads a stale list, and
the doors see the entrances that frame adopts. That order is the fix for a merge bug as well: the
rebuild used to run inside the commit, against entrances the lot adoption had not updated yet, and
left lists a rebuild from scratch disagreed with until the next edit nearby. A publication or a
save before that frame reconciles the edges first. A road bulldoze and an undo still publish
inline; a stale routing hierarchy leaves the economy ends to the adoption as before.

**Lanes on the roadbed first** (`PARK-14`). A walk's seconds and a door's kerb depend on lane
heights: a lane's length is its 3D length, and the kerb is sampled along it. A rebuild appends
lanes at flat build heights, and lifting them onto the roadbed
(`TransitNetwork::sync_new_lane_heights`) changes their lengths on graded or curved roads. Every
derivation a load makes reads lifted lanes, so an edit lifts its new lanes before it derives the
entrances along them or publishes a door's list. A commit and a road bulldoze lift them right
after their lane rebuilds (the commit's roadbed is installed by then, the bulldoze compiles its
own). Before that fix the bulldoze published lists from unlifted lanes, which went stale at the
next running frame's lift (or, in the game, the command's own publication rebuilt them, but the
entrances stayed derived from unlifted lanes, and the next building removal's entrance cache
rebuild moved a kerb by a rounding under an unchanged list). The other edit paths keep the same
order (`PARK-16`):

- An undo of a road edit restores its lanes first, then the roadbed: the pieces its record kept,
  or, when it kept none (a bulldoze's or an in-place edit's record) or they were rebuilt since,
  the restored owners compiled and published at once instead of at the command's publication.
  Then it lifts the restored lanes, derives the entrances along them, repairs the attachments
  and publishes the doors' lists. Its publication then compiles and lifts nothing, so the undo
  is exact with or without it.
- The in-place edits that rebuild lanes (cross-section, pocket, roundabout, crossing, lane
  rules) mark their roadbed dirty and leave its compile to their publication, which Godot runs
  under the same lock (`publish_road_edit`): the publication lifts the new lanes right after it
  installs the roadbed and before its entrance rebuild, then its road tool view publishes the
  lists. The entrances an edit derives before that are replaced by the publication's.
- An undo that restores dense terrain rebuilds every lane and clears the roadbed; its
  publication compiles it, lifts the lanes, rebuilds the entrances and publishes every edge's
  lists, in that order. Without that publication (tests) the next frame lifts the lanes before
  it rebuilds the dirty entrance cache, and the lists wait for a publication.
- A border connection rebuilds every lane: it lifts them and rebuilds the entrance cache (the
  rebuild renumbered every lane) before it publishes the lists (`ROAD-122` makes both local).
- Every surface publication lifts the lanes its edit rebuilt right after it installs the roadbed
  and before it publishes its terrain changes, whether or not it rebuilds entrances
  (`PARCEL-46`): a ramp the publication moves publishes the site changes waiting with it, and
  their doors' lists walk those lanes. Before, a publication that rebuilds no entrance (an
  undo's) lifted them only afterwards, and a site left waiting by a class change on a built
  parcel was listed on lanes at their build heights.

| Operation | Bound / retained storage |
| --- | --- |
| Catchment rebuild (a road edit, a load) | O(local lanes log local lanes + local adjacency + local bays × trip ends + local doors × (reached lanes log reached lanes + bays of nine chunks + reached bays log reached bays)); the table, the adjacency and the doors use Rayon, the two floods run side by side |
| Site edit | O(own doors' rebuild + bays of the hosts + doors within 512 m × changed bays + R × (searches cut at the changed bays' lanes + list length)), R the doors a changed bay enters or leaves; parallel by door |
| Commit stage | O(edges): the edge ids are kept for the next frame |
| Destination choice | O(k), first free fitting entry, no route query or allocation |
| Complete departure quote | O(k + Q), three exact leg quotes after selecting one place |
| Candidate storage at 100k nonempty doors | Approximately 9.6 MB map and header storage + 1.6 MB per mean candidate capacity + 0.4 MB per mean road-component count + 1.6 MB per mean distinct car target count; empty lists omitted. The kerbside fixture's mean is 433 entries a door, about 148 MB at its 30k tier's 21,415 doors (before `PARK-56`; the prepared 10k city's mean fell from 446 to 177 entries with it) |

### The itinerary (`PARK-02`)

The trip is `WalkToCar → PullOut → Drive → PullIn → WalkToDoor` inside the ordinary
access/network/access FSM, O(1) more phase and access work per agent. `quote_parking_trip` proves
walk-to-car, drive and walk-to-door before departure, both swept manoeuvres in the drive quote. It
takes the first free place of the destination's catchment and the car's actual bay. The walk to
the actual car may pass 400 m: exact pedestrian reachability decides that leg, and the 400 m bound
applies to the destination. The walking tie-break and the 180-second
`CAR_MODE_CHOICE_OVERHEAD_S` are unchanged from `dev`.

A resident walks instead when no adult-eligible car is free, when no bay is free within 400 m of
the destination, when no drive route joins the two bays, or when walking is quicker. Quicker
walking does not count for the driver who holds the car while it stands in the catchment of the
door they leave from (`PARK-47`): on a route that is short on foot and long by road they would
walk home and leave the car at work or at a shop. The check is O(1), plus one O(k) scan of that
catchment for such a driver, and adds no route query. A household
whose car is stored walks until supply appears. Each reason is counted in
`parking/stats.rs` since the last load and printed by the debug console. A failed claim walks or
waits for a saved timing-wheel event: route-buffer preparation takes the next eligible event slot,
an unavailable route 30 simulation seconds, converted through `seconds_per_minute`, so the slots
are the same at every speed. No per-agent countdown polls for supply.

A commute estimate quotes this whole itinerary, so on the compressed clock it can run to game
hours, past the time between midnight and the shift. Such a worker leaves the evening before at
the true minute, or at once if it has gone by ([`economy.md`](economy.md#schedules-and-departures);
`PERF-15`). The departure used to stop at 00:00, and every one of them left together.

Pull-out uses `lane_attach_slot_clear` and `claim_lane_entry` (the `TRAFFIC-11` hold), including
`ACCESS_LANE_ATTACH_PENDING`. Pull-in uses the shared `try_network_detach`, so the `TRAFFIC-13`
last-visit rule and the `TRAFFIC-15` lane-end reach apply to these legs too. Both use the place's
driveway curb, followed by its four-point swept path outside the network. Origin occupancy is
released after the pull-out reaches the network; the destination reservation becomes occupancy
before the last walk. No resident car leg finishes at a door: arrival asserts this in debug
builds. Parked and stored cars are out of the lane buckets and the gridlock check, and a held
pull-out counts as an entry wait, not a cycle. A confirmed gridlock detours a parking-bound car
with the same entrance override as an ordinary replan, so it keeps its reservation and driveway
station; replacement also clamps the saved route budget, O(1) and no allocation per detour.

### The parking tick (`PARK-02`)

The ordered resource phase, O(C log C + W + T × Q) for C candidates, W lost reservations watched
and T transitions, has no pass over the population; exclusive resource commits use ascending agent
order, and the routing runs ahead of them on every worker, below. It visits candidates only
(`tick/parking/candidates.rs`). An agent is due in it, with no
retry pending, when it is `ready`, when a departure is due, when it is inside on its `WalkToDoor`
leg, or when it drives with its old bay still held. The movement pass finds all four as it runs:
each agent's step ends in one check on the row it has just used, so a site that sets `ready` needs
no push of its own, and an agent `ready` freezes is noted instead of stepped, which also retries a
commit that could not finish. The notes go into the running shard's scratch, are merged and sorted,
and the phase walks them in ascending agent order, so 1 and 8 workers commit the same way. The
timing wheel's retry wakes its agent for the next commit, and a bay a replan kept from being
released carries to the next tick. The lists are reused and are never saved.

The walk stays serial because a visit can take or free a bay the next visit wants, but nearly all
of a visit's cost is routing, and routing reads nothing the commit writes: lanes, the hierarchy and
the entrances are fixed, an agent's row changes only in its own visit, and a live bay keeps its
access and its geometry, since the commit only removes bays already retired. So before walking each
block of candidates, every worker pulls candidates off one counter and answers the legs each visit
is expected to ask about (`tick/parking/prepared.rs`): a departure's walk, its car trip between the
car's bay and the first free bay as the block starts, a transition's next leg, and the route of the
leg the visit should start. The answers go into per-worker lists that keep their storage. That pass
decides nothing. The walk then runs as it always did, forms each question from the live state and
takes an answer only if it answers that question: a departure reads its bays itself, and when an
earlier visit of the block took or freed one it quotes the trip again on the spot. A departure that
turns out to walk after all finds no route for that leg and asks for one. So the answers change no
outcome at any worker count; a wrong expectation costs only time, and an answer pass over a block
of 96 costs about 0.1 ms beyond its routing. Debug test builds ask the router again for every answer
taken and compare the bits.

Network legs repeat: a commuter asks the same question every day. The phase keeps them in one
`SharedNetworkQuotes` from tick to tick, the striped cache the job search uses, emptied by a new
network revision. Every worker's quotes read it and fill it, and so do the economy's resident quotes
and the movement pass's commute estimates. A leg's seconds are a pure function of its key, so which
worker priced it first changes nothing.

Custody reaches agents the other way, through two event lists `ParkingSystem` fills at each custody
write. A borrower whose reservation ended joins a watch that sets `ready` and `replan_needed` before
movement, and stays on it while it drives a junction connector: its plan stands to the end of it,
where the bay's kept geometry still names a legal exit.
A car whose custody changed has `has_car` rewritten for its household's members, or its arrival
carrier, just before the tick, O(cars changed × household members), O(arrival carriers) for a car
no household owns yet. That moment matters: the economy reads `has_car` between ticks, so a
reservation made in a commit shows from the next tick, as it did when a pass rewrote the column.
Rows that change with no event, a load and an undo, ask the next tick for one O(agents) rebuild.
Debug test builds check every tick of every test against the full scans these lists replaced. The
same scan asserts that no agent is indoors on a car's leg: only `None`, and a walk to the door that
has just ended, may be found there.

### Recovery (`PARK-02`)

Removing a reserved bay cancels its claim. A bounded three-handle reverse link keeps disabled
endpoint geometry only while its borrower needs it; it is excluded from usable supply. Every
recovery that rewrites the itinerary drops the links it no longer names, in O(1)
(`retain_retired_places`), so a superseded destination gives its slot back. Edits in a paused game can still
tow a borrowed car through more bays than there are slots with no recovery between; with every
slot taken the newest bay goes unretained, since no trip names a bay it was towed through and a
destination recovery replaces anyway. Evicting the oldest instead would drop the bay the walker
is heading for. Removal never panics on a full set. Recovery walks to the car's actual new place,
replans from its actual lane position, or reverses an unfinished pull-in to the driveway before
choosing replacement supply. It never moves a travelling car by towing. A failed replan on a
parking leg asks for this ordered recovery, so the stuck-agent watchdog does not teleport the car
(`TRAFFIC-20`). The failure is recorded on `events` like any other trip failure, once, with what
the recovery then does (`TRAFFIC-32`, 2026-11-10: the movement pass records it with a placeholder
outcome and the same tick's commit fills in replans, a retry, or the cut-off rule's outcome below;
before, a parking leg's failure wrote no line). A displaced resident with a persistent car and no home left walks.

**A car whose bay goes stays with its driver (`TRAFFIC-66`, 2026-12-31).** Before, a removed bay
sent its parked car home while the driver was still out with it, and a driver put out of a removed
building walked. Where nobody can walk home, they stood for good. Now a parked car goes home by
itself only when nobody is out with it. An edit works in steps (the evacuation, the site's bays, the
kerbs), so none of them decides: such a car waits in no bay on `ParkingSystem::displaced`, the
drivers put out on `AgentSystem::put_out`, and `settle_displaced_cars` settles both once the edit is
over and its routing adopted, before the next tick, frame or save, so neither list is ever saved.

- The car is set down in the free bay nearest the lost one, within 300 m, that its driver can walk
  to and drive home from. With none, and the driver still in the building, it goes home as any
  other, and the driver walks home at the day's end.
- A driver put out of a building that goes makes the ordinary trip home from the car's bay, booked
  at home or bound for the kerb there (`TRAFFIC-64`). With no such bay it sets out in the car at
  once from the road by the door. One whose car already stands by its home walks, as does one with
  no home, and one for whom no road leads home.
- An undo that gives a driver's row back from before it drove off stops its car and settles it the
  same way.

The rule holds for every removal of a building or bay, since all pass through `evacuate_referencing`
and `remove_place`: the bulldozer, a road or walkpath, a wider road, rezoning, abandonment. The free
bays come from the nine parking chunks round the lost one, at most eight tried: O(bays of those
chunks) plus a few route queries per car, O(1) in a tick with nothing to settle. A walker on its way
to its car that comes back onto a sidewalk from open ground is planned to the car, not to a door.

A trip waiting for its retry shows the same replan time as a departure held at a border. A mover-in
whose new home went while its drive waited was therefore taken for one that never set out: it was
put on foot where it stood with its drive still running, and every later retry failed for want of a
lane. A carrier is held only while its trip has no phase (`held_at_border`, `TRAFFIC-54`,
2026-12-27). A drive found off the road with no lane, node or attach point ends there: the car goes
off the map until a bay takes it, and the driver walks on to its target.

Recovery replans from a lane, or, for a car on its drive standing at a node with none, from that
node (`TRAFFIC-31`). A road edit that clears a car's route while it crosses a junction drops it off
its connector at the junction's node (`clear_route_plan_after_road_edit`), and a car whose path's
next road went stands at the node its lane ended at. Recovery plans such a car from the node to its
bay as the movement pass's replan gate plans any car at a node (`replan_start`,
`plan_network_replan` with the bay's entrance), and the movement pass then enters the route's first
road lane from the node. Before, a car frozen there for recovery (its replan from the node failed
or its booking went) waited for a lane nothing gave it: every 30 game minute retry found none, and
it stood in the junction for good, in no lane bucket, so traffic drove past it. A car on its drive
that finds no route from its lane plans again from the lane's end node, as the replan gate plans a
car on a lane. With no route from either, the cut-off rule below decides. Any other car with no
lane to plan from waits for its retry. The check is O(1) in the commit's visit of the car, plus
one route query.

**A drive cut off from its bay: park nearby, walk on (`TRAFFIC-34`, the user's decision of
2026-11-10).** Before, a car whose replan found no road route to its booked bay stood where it was
(in the junction, for `TRAFFIC-31`'s car) until a 30 game minute retry found the bay again.
Recovery (`drive_cut_off`) now releases the booking and:

- **(a)** drives to the first free bay of its destination's catchment, in the catchment's own
  order (walking seconds, manoeuvre, handle), that it can reach by road from where it stands,
  books it and parks there; the driver walks on to the destination by the walker rules. Its old bay
  takes part in the order once released, unless it is the one the failed plan was for.
- **(b)** with none, gives the trip up and drives home: the first free bay of home's catchment it
  can reach, as (a), the trip turned home as a trip taken on the way turns (`parking_trip_target`).
- **(c)** with home cut off too, books the first free bay of the trip's end again (home, or with no
  home its destination), drops its route and drives to the end of a road lane, where it stands: the lane it is on, or
  held for, or, at a node, the vehicle road lane out of the node whose start is nearest the car
  (ties by lane id), which it enters as a held car enters its attach lane (`hold_for_lane_attach`,
  so it waits for a clear slot and is drawn on the lane's start from then; the `TRAFFIC-34` test
  car moves at most 3.6 m in a tick). The lane's end freezes it for its leg's recovery, as a car
  whose trip was taken (`car_trip_taken`). Its retry runs on the stranded walkers' backoff, 5 s,
  30 s, then every 2 min (`walk_home::retry_after_s`; the step in `network_replan_failures`, the
  wait in the parking retry wheel), and is the recovery again from the lane's end, by these same
  rules: with the road home back it drives home. While it waits out the backoff with no plan
  (`waits_out_cut_off`) no replan gate plans it, and a load keeps its step (`loaded_cut_off_backoff`,
  as the running game keeps it). A node with no road out leaves it standing there. It names no
  edge there: every road edit leaves an agent's `current_edge` `usize::MAX` or a live edge, so one
  left with no lane within reach on a removed road keeps its node and position, as a load leaves
  it, and drops the edge (`SAVE-04`; before, it kept the removed edge and every save failed).

It never stands in a junction while a road leads out and is never moved. The search asks the
router once per distinct exit lane (an exit lane the router has found unreachable from this start,
`cch_no_path`, is not asked again, which depends only on the start and that lane, so it skips
nothing reachable), O(k + R × Q) for k catchment entries and R exit lanes tried, once per failure
and per backoff step; O(1) per standing car and tick in between, no city scan. Each failure writes
one `events` record with what it did (`TRAFFIC-32`): `parks in the nearest free bay it can reach by
road, at (x, z), and walks on`, `gives up and drives home to building B`, or `no free bay in reach
and no way home: stops at the end of lane L, plans home again in 5 s`; a retry records nothing.
The rule needs a road route to fail, so it never runs where none failed: freight and border
carriers, which have no parking leg, keep `TRAFFIC-20`; a move-in's delivery car is a parking leg
and takes (a) or (c) to its new home's catchment.

**No free bay where it is going (`PARK-59`, 2026-12-26).** A booking goes with its bay when an
edit takes the bay, for example a new road joined to the street at the building's drive. With
another bay of the destination free the driver books that one. With none free, a car on its drive
does not wait in its lane for one (`no_free_bay`): the driver gives the trip up by the rule above,
planned from its lane's end or the node it stands at. (a) finds nothing, so it drives home (b);
with bays free at home but no road there, it waits as in (c).

With no free bay at home either there is none to wait for, and the driver goes home all the same
(`TRAFFIC-64`, 2026-12-30, the user's rule): it drives to the kerb by its door, gets out there and
walks in, and only then the car goes off the map, where the off-map retry brings it back once a bay
by its home is free. The stop is the drop-off's (`PARK-34`, `kerb_stop_entrance`), out of the lane;
such a trip is told by a car leg that names no bay (`bound_for_kerb`), so nothing new is saved. The
rule is one for every driver on its way home:

- **setting out** with every bay by its home taken, or losing the last one on the walk to the car,
  it walks home and leaves the car in its bay, as before, where its household can use it. Only
  with no walk home, as over a road without sidewalks, it takes the car (`kerb_departure`); before,
  it stayed inside until a bay was free. In the car already, pulling out, it drives home. Tried and
  dropped: taking the car home whatever the walk. The cars then stood off the map each night, and
  the producer town of the two-year test lost 2.1 % of its residents and the starter town's grocery
  its trade;
- **on the way** it books a home bay that comes free whenever its leg is planned again;
- **cut off** from home by road it waits at its lane's end as in (c), with no bay booked, and drives
  to the kerb once a road leads there;
- **parked with no walk on** (below) it drives home to the kerb too.

Nobody is put on foot on a road without a walkway in reach. `leave_the_road` puts a driver on foot
from four places: at the kerb by the door it drove to, whose road has a sidewalk as every building's
has; on its way into a bay by its own home, or caught on its way across a lane (`PARK-32`), only with
a sidewalk within the 200 m a walker crosses the ground, else it takes its lane again and follows
the rules here; and on its drive with no home and no free bay where it is going, likewise only with
a sidewalk in reach, else it drives on to the kerb by that door. A stored car on its way in carries
no driver: it waits off the map again and its carrier retires. A family moving in stops at the kerb
by its new home and walks in. Before (`PARK-59`), the car went off the map where it stood and the
driver walked from there: on a road without sidewalks it stood for good.

Between its lane and a bay (`PullOut`, `PullIn`) away from home, a car with nothing free stands off
the road and asks again every 30 game minutes, as before. The `events` line reads `no free parking
place at building B`, then `gives up and drives home to building H`, or without a home `no free bay
to drive home to: its car waits off the map for one, and the driver walks on to building B`; one per
failure. The cost is the rule's above, one route query to the kerb more: once per failure and per
backoff step, nothing per tick. Before, such a car stood in its lane and asked every 30 game minutes,
for good at a building with no parking left: in a played city two of them held about 150 cars.

**On a junction connector (`TRAFFIC-57`, 2026-12-28).** A car on its drive never stands on a
connector for a new plan. It has one way out, so its recovery plans from the end of the road that
connector leads onto, the start the replan gate takes (`car_route_start`, `TRAFFIC-30`), and it
drives on:

- with another bay booked, or for a drop-off car (`PARK-34`) the kerb stop before the door in place
  of its lost place, along the route from there;
- with no route or no free bay, by the rules above from that same start, and where they make it wait
  it waits at the end of the road ahead;
- a drop-off car no road takes to its stop drives to the end of the road ahead too and asks again
  every 30 game minutes. Each time it plans from its lane and then from the lane's end, as a
  resident's car does; before, only from its lane, which can fail from the lane's very end where a
  route from the end node exists. One dropped at a junction's node by a road edit leaves the
  junction the same way.

A drop-off holds no booking, so nothing keeps the geometry of a place that goes: its plan is stale
at once, wherever it is. A resident's lost bay keeps its geometry for the trip, so its car drives
off the connector by its old plan and is recovered on the road; only a replan that fails for another
reason stops it in the junction. Before, recovery found no road lane under such a car and asked
again every 30 game minutes, for good: in a played city one held a junction, with the cars behind
it, from the day its place went. A car saved like that frees itself at its next retry. Nothing new
is saved: a car on its way to wait keeps the backoff step the cut-off rule saves, and a load keeps
it on a connector too. The cost is the rule's above, at most its route queries once per failure and
per retry, nothing per tick.

**No walk on from the bay (the user's rule of 2026-11-10).** A driver whose pull-in ends in its bay
and who finds no walk from there to its destination (`walk_cut_off`, at the pull-in's next leg)
takes the car again and drives home: the first free bay of home, as a trip home books one, or with
none free the kerb by its door (`TRAFFIC-64`), the car parked in its bay and pulled out from it. With home cut off by road too, with home the place it
could not walk to, or with no home, the car stays in its bay, off the road, and that leg is planned
again on the walkers' backoff (5 s, 30 s, then every 2 min): the walk on if it is back, else the
drive home. One record (`no walk from its parking bay to building B`, then `gives up and drives
home to building H` or `stays parked in its bay, plans the drive home again in 5 s`), none per
retry. This replaces the walker rule's walk home or stranding for a driver who came by car; a walk
cut on the way, after the driver left the bay, still follows the walker rules. Cost: one car leg
quote per failure and per backoff step.

A trip can be taken from a driver on the way (`TRAFFIC-29`, the car's case of `TRAFFIC-24`): its
job ends (`assign_work_building`), its household loses or changes its home, or the building goes.
One rule covers them, read at the point the driver next needs the trip, so no caller that clears a
target has to know it:

- **On the road** the car drives on to the end of its lane, keeps the lane and asks this recovery
  (`walk_home::car_trip_taken`), which runs in the same tick's commit. The trip turns to the
  destination the agent holds, a demolition's move home; else its home; else, with no home, the
  building it was going to, which still shelters it until the household's next home. A car still
  on the road moves its reservation to the first free bay there, and with none free keeps the bay
  it booked, parks there and walks. With no bay at all it drives home to the kerb (`TRAFFIC-64`,
  above), which is a failure and writes its record; a turn alone writes none. Off a parking leg, in a city with no
  parking system, the car sets off for home through the replan gate from the node it reached, and
  with no home stands off the lane for its next one, as a walker waits.
- **On an access path** the trip stays (`on_access_path`): a pull-in ends in its own bay and a walk
  at its own door, where a replan has no lane to start from. Inside, the ordinary schedule sends
  the agent on, home from a job that ended. A move to a new home waits for that door the same way.
  So does a move, or the loss of the home, on the way out (`PARK-51`): the walk to the car and the
  pull-out go on, although the agent's row still names the home it left, or on a drive home the one
  it drives to. Only a member inside the old home moves with it at once.
- **A trip that ends where the driver has nothing to do** (`PARK-54`): with its household moved on
  the way, the car still parks in the bay it booked by the old home and the driver walks in there,
  which is neither its home, its workplace nor an errand. It leaves again at once for its home, a
  driver with the car. The schedule holds the rule in one place (`maybe_schedule_work_trip`), for
  every age and however the resident came to stand there: moved, evicted and housed again, or its job
  ended. A shopper or visitor on an errand is left to it; an eviction ends the errand. One comparison
  for a resident indoors who does not work, no more for one who does.
- **With nothing left**, no destination, no home and the building gone, the itinerary ends
  (`settle_without_car`): the car stays in its bay, or from the road goes off the map until a bay
  takes it, and the driver settles for the household's next home, as an evicted resident does. A
  stored car whose household has since moved waits for its old home's supply: a stored car's home
  is not updated on a move.

A recovery whose building has gone reaches the same choice, at any leg: it used to ask again every
30 game minutes for good, with the car standing on its lane. The cost is O(1) at the lane end and
one route query in the commit, plus O(k) for the bay; nothing scans or polls.

**A building removed with people inside (`TRAFFIC-63`, 2026-12-30).** Every removal puts its people
out at the street before the building goes, by one evacuation (`evacuate_building_among`): the
bulldozer, a road edit, a site cleared for another building, and a removal because the building no
longer fits its land (`remove_incompatible_building`: rezoned past its days of grace, its road gone,
its asset broken). Each walks home, or waits for a home when it has none; who came by car goes home
by it (`TRAFFIC-66`, above). The last kind used to
evict without it and left the people in no building with no trip, where no departure is ever
planned: they stood for good. A load sends home any resident with a home that a save holds like
that (`free_resident_left_by_its_building`); a running game makes none.

### Economy quotes (`PARK-02`)

Employment, shopping and service visits quote the same physical itinerary as departure. Jobs
reuse the existing component buckets and shared exact CCH quotes. Publication caches each door's
union of bay road components, distinct car arrival targets and maximum node slack, so hourly
searches never route-query all its candidates; pending doors finish after the next CCH adoption
(`refresh_economy_metadata`). Batch keys distinguish actual household cars. The bounded
home/work/mode cache stores the chosen source and destination handles and a geometry stamp;
occupancy or a local bay move replaces that value without adding availability-version keys.
Shopping and service folds share immutable component arrays without per-entry allocation. Their
walking proofs stay O(1); car fallbacks prove an outward itinerary and a hypothetical return from
the proposed destination bay, with the departure bay available on return. Accepted shopping-leg
timeouts use the same complete physical cost. A household without a car keeps its walking options:
the job search and the visits fall back to them. See
[the job search](economy.md#agents-supply-labor).

### Arrivals and stored cars (`PARK-02`)

A move-in decides its car once from the saved seed and its stable carrier identity, before a
household record exists; adoption keeps that decision and the original car. At its paced departure
it reserves one free place of the home catchment and goes `Drive → PullIn → WalkToDoor`; with
none free, the nearest free place it can reach beyond the catchment
([Drop-off arrival](#drop-off-arrival-park-34)). With no car, or with no place found at all, it
is driven in by a drop-off car and its own car, if any, stays off-map. Nobody walks in from the
border. Either way the household steps out of the stopped car
([Family arrival](#family-arrival-park-35)).

#### Family arrival (`PARK-35`)

A moving-in household arrives as one carrier: one car, one driving agent, the other members only
counts on it during the drive (no passengers in the simulation, no carpool). When the ordered
parking phase parks the car (`PullIn → WalkToDoor`, ascending agent order) it lists the carrier;
right after the agent tick, in the same frame, the household forms
(`HouseholdSystem::materialize_parked_carrier`), so the list is never saved:

- The household record is made once, as the arrival check made it before: the approved
  composition, an immigrant's budget and stock, off the pending count at once (`ECON-28`). The
  carrier is member 0 (`member_age_group(0)`), the others are spawned in member order with their
  approved age groups. The arrival check then finds nothing pending.
- Every member is an ordinary resident of its home from that frame: walking home from the car, it
  is counted once by demand, census and occupancy as any resident out of its home is.
- The carrier stands at the driver's door and each other member appears at its door, on a copy of
  the carrier's walk leg (same plan, same place, no custody of the car), and the access-egress
  walker moves all of them; walkers never wait for each other. A walker that starts off the
  place's access polyline (at a car door) heads straight for the polyline's second point.
- Doors: the simulation's own table for its car class, the bundled estate's doors
  ([Doors](vehicles.md#doors-sidecar-version-3-tools-43)), placed under the place's saved pose
  (position and heading). The renderer's look for the car never decides where anyone stands.
  The drive side is `config::LEFT_HAND_DRIVE` (default left-hand drive: the driver's door is
  `left`/`front`). Member 1 takes the front passenger door, members 2 and 3 the rear
  passenger-side and rear driver-side doors, every further member a rear side door round-robin
  from the passenger side (a vehicle with only front doors: the front passenger door). A door's
  later user stands 0.6 m toward the rear of its earlier one; everyone stands 0.5 m out from the
  door's centre. The cargo door is never used.
- Seats are not read: a household larger than the car's seats (the largest admission draws six,
  the estate seats five) still steps out of the one car, until households own more than one car
  (`PARK-33`). Without door data every member but the driver would be created in the home.
- Cost: O(household size × route length) at the park event (spawns and one route copy each);
  per tick one O(5) polyline test for `WalkToDoor` walkers, no allocation.
- A home removed during the walk evicts the household as any housed household: each member
  waits where its walk stopped (in no building, or a walker at its lane end, `TRAFFIC-24`). A home
  removed before the car parks follows `ECON-29`. A member walking from the car holds no custody:
  the driver's `WalkToDoor` end clears the car's retired places, and the save check accepts a
  household member walking to the door while the car is the driver's or nobody's.
- The stored-car delivery carrier and the prepopulated test cities (carrier placed in its home)
  are unchanged. The arrivals that walked in from the border are driven in since `PARK-34`.

Records (2026-11-22, branch `arrival-doors`, `$TEST_BINARY` of the branch head): `sim02_gate.py
envelope determinism` passes; determinism equals `dev`'s record. Every envelope record moves from
the first recorded day (day 4, when the test cities still admit households): a household now
forms when its car parks instead of minutes later at the arrival check, so its consumption,
shopping and labour count start earlier, and the hourly admission and freight decisions after it
diverge (10k baseline: 5,708 to 5,707 households at day 17, freight departures on day 4 236 to
278). Nothing is lost: households plus vacant homes are equal to `dev`'s in all four runs at the
end (6,066 at 10k, 15,750 at 30k), no reference violations, no unhoused household at the end. The
envelope baseline was re-recorded on the branch for the owner's review.

#### Drop-off arrival (`PARK-34`)

No household walks in from the border (2026-11-22, branch `arrival-doors`). At the paced
departure (`ArrivalDeparture`, ordered), a carrier with its own car takes the first free place
of its home catchment; with none free, the nearest free place it can reach beyond it: the eight
free places nearest the home in a straight line within 1,000 m (`WIDER_ARRIVAL_SEARCH_M`,
`WIDER_ARRIVAL_CANDIDATES`), over the nine place chunks around the home that
`nearest_with` reads, ties by handle, tried in that order until one is reachable by road from
the border and on foot to the door, and reserved as a catchment place is
(`ParkingSystem::nearest_free_places`), none of them on another building's lot (`PARK-56`).
Straight line, because a road distance per candidate
would be a route query per candidate; the two proofs then make the choice real. O(local places
+ 8 × 2Q) at the departure. The walk from it is the ordinary `WalkToDoor` leg: the 400 m bound
is the catchment's, not the walk's.

Otherwise the household is **dropped off**: a carrier with no car, or one whose car found no
place, rides a drop-off car (`ParkingTrip::drop_off`), a car that is no car of the store. The
carrier drives it, the household riding as the carrier's pending counts as on any car arrival;
its own car, if any, stays stored off the map and comes later as a stored car does. The drop-off
car is one concept a taxi service takes over (`TRANSIT-07`); until then it is an ordinary car of
the ordinary class and looks (its look is the agent's own render id, not the household car's).

- **Where it stops.** The first free place of the home catchment, in the catchment's order, when
  one is free: it pulls in with the place's manoeuvre and straight out again, holding no
  reservation and no occupancy (a reservation is a store car's; owner choice: a resident who
  takes the same place meanwhile shares the bay for the drop-off's in-and-out manoeuvre). Else
  the **kerb stop** at the home's door (`kerb_stop_entrance`): it leaves the driving lane at the
  door's road connection and pulls over to 1.0 m inside the home-side kerb
  (`DROP_OFF_KERB_INSET_M`) on the door's normal, the door's own access path with its door point
  at the kerb, at driveway speed. Out of the lane it is out of the lane buckets, so it never
  stands in the driving lane and following cars never wait for it; a car in the far lane of a
  two-sided frontage crosses to the home side as a car to a door does. Over a road side with a
  parking lane the stop lies in that lane and may overlap a parked car for the stop (owner
  choice). Every home has a sidewalk on its side (`ROAD-109`). A door no car reaches (a
  footpath frontage) takes the nearest free place a car reaches and a walk leads from, as the
  wider search finds one, on any building's lot, since the car only stops there (`PARK-56`); with none of the three the departure waits for its next check, as a
  carrier with no route did before.
- **The step-out.** In the ordered parking commit the stopped car lists itself; right after the
  tick (`SimCore::settle_parked_arrivals`) the household forms once as on a family arrival
  (`HouseholdSystem::materialize_dropped_off_carrier`): every member is a new resident at a
  door of the stopped car by the `PARK-35` table and order without the driver's door, since the
  drop-off driver is no member and stays in the car (`doors::exit_point`'s `driver_stays`, the
  owner's decision of 2026-11-22): member 0 at the front passenger door, then the rear
  passenger-side and rear driver-side doors, every further member a rear side door round-robin
  from the passenger side, a door's later user a step behind the earlier (a vehicle with only
  front doors: every member at the front passenger door, each a step further back). Under the
  place's pose or at the kerb under the car's own position and its lane's heading. Member 0 walks from the stop to the door
  on a planned walk leg; the others on copies. Member 0 carries the household's car decision to
  the household's publication.
- **The way back.** The carrier, a carrier no more, becomes the drop-off driver: no household,
  no home, `AGE_CHILD` (never a worker), no car of the store. In the same frame it plans from the
  stop to the border it came from, else to the connected border nearest in a straight line, the
  first the router reaches (`plan_entrance_to_border_trip`, O(B² + B × Q), typically one Q), and
  leaves by `PullOut` through the attach hold; once on the road only its flag is left, and it is a
  car bound for a border as an export carrier is: a road edit replans it to its border, and the
  stuck-car watchdog's border recovery applies to it. Its `ArrivalCheck` event chain goes on and
  removes it when it stands at its border, or in no building (an edit under its pull-out left it
  there). With no border reachable at the stop it is removed at once, as a freight carrier of an
  unreachable border is. It holds no place; nothing of it is saved after.
- **Books.** No `Vehicle` row: no ownership, custody, `has_car`, parking demand, occupancy or
  economy book sees the drop-off car. Traffic sees it as any car (`MODE_CAR`): lane buckets, car
  following, the gridlock check and the lane-entry audit count it as a car; the trip failure log
  records its failures as a car's. The envelope's `SIM02_WALKS` line counts drop-off arrivals,
  arrivals at a place beyond the catchment and border walks (always 0) per day.
- **Home removed** (`ECON-29`): on the way in, the household forms unhoused at the car, every
  member a resident in no building, and the car turns back to its border from where it is (held
  at its border, or pulling over, it is removed). While stopped: not possible, the step-out is
  in the stop's frame. After the step-out the members are residents, evicted as any; the car
  drives on, and a pull-out whose home went ends in no building, where its check removes it.
- **Road and lot edits.** On the way in a drop-off replans to its stop; its place gone, it stops at
  the kerb; cut off from its stop, it plans again every 30 s (it has no bay to park in and no home
  to turn to, so the `TRAFFIC-34` rules do not apply). On the way back the export carrier rules
  apply.
- **Save.** Format 128 writes the flag (only when set); formats 127 (`VEG-29`) and 126 load as
  128 does. A save taken with a carrier walking in from the border under the old rule keeps
  walking, and its household forms inside the home at the arrival check, the code kept for it
  (`older_saves_with_a_carrier_walking_in_load_and_the_household_forms_at_home`, formats 126 and
  127).
- **Cost.** At the departure O(k + 2Q) (drop-off) or O(local places + 8 × 2Q) (wider search); at
  the stop O(household size × route length + B × Q); per tick nothing new beyond one flag test in
  the access steps and the candidate checks, no allocation.

Records (2026-11-22, branch `arrival-doors`, `$TEST_BINARY` of the branch head, against the
`PARK-35` head's records): `sim02_gate.py envelope determinism` passes and determinism is equal.
The test cities have no drop-off at all: their homes are low density (every household owns a car)
and their catchments have free places, so the per-day counts (`SIM02_WALKS`) read 0 drop-offs, 0
wider-search arrivals and 0 border walks on every recorded day, also in the `arrivals` workload
(1,510 arrivals at 30k and 583 at 10k over its days 4 to 8). So the drop-off adds no car trip there.
Both 10k cities' records are equal to `PARK-35`'s. Both 30k cities' records move from the first
recorded day: in the city's build days (days 1 to 3, before the first record; `SIM02_BUILD_WALKS`)
533 families arrive and 24 of them find the catchment's first free place unreachable by road from
their border; under `PARK-35` they walked in from the border, now the wider search parks them at the
next free place (0 drop-offs, 0 border walks), so they settle earlier and the city diverges
(baseline: 31 to 32 arrivals on day 4 and 18 to 17 on day 5, households 15,562 to 15,563 on day 4;
fiscal stress: one family fewer admitted, 15,555 to 15,554 households). Nothing is lost: households
plus vacant homes are equal (15,750), no reference violations, no unhoused household at the end. The
`TRAFFIC-38` flow check (15 fresh days, 8 workers, 32×, days 7 to 18) still flows at both tiers: no
vehicle stationary a whole day, no wait-for cycle; at 10k equal to `PARK-35`, at 30k within the
day-to-day spread of the diverged city (trucks stationary 240 min, mean 59 against 49, full lanes 16
against 16, zero-throughput lane-hours 141 against 133).

Stored cars never become occupied places at supply publication or load. Only new supply wakes
them: an added or reactivated bay wakes its own chunk, and a catchment rebuild wakes the doors
whose list of reachable places changed. New lots, vacated bays, cancelled reservations and towing
queue deduplicated chunk events. An unchanged bay or catchment wakes nothing, so the full frontage
reconcile and catchment rebuild after a load schedule no arrivals the uninterrupted game did not.
Each event considers at most eight cars in stable handle order across the nine neighbouring home
chunks, continuing at the next eligible timing-wheel slot until that finite wake cycle ends. A car
that fails sleeps until the next supply event. The ordered sets reuse the home-chunk index; the
continuation cursor lives in the parking chunk, and both cursor and scheduled event survive saves.

Per event the bound is O(8 × (9 log W + k + BQ) + log S): W local waiting cars, k cached home
candidates, B connected external borders, Q one exact route query, S scheduled events. A car
selects one cached candidate before trying borders in stable order, reserves before spawning, and
goes `Drive → PullIn`. Its delivery-only carrier retires at the bay through the normal agent
lifecycle, without entering a building, and the household cannot use the car until pull-in commits
occupancy. The shared logistics topology refresh is unchanged, O(nodes + edges) once per revision,
prepared before delivery events; there is no further spatial or connectivity index.

### Parking in a save

Save format 118 ([`simulation.md`](simulation.md#save-bytes-road-68-k16)) holds handle generations,
places, cars, occupancy and reservations, ownership, custody, trip phases, claims, pending
household and release events, endpoint recovery links, quote stamps, rolling destination
memberships and the arrival decisions, with no migration. Edge parking is
`network_edges.parking` (bit 0 left, bit 1 right). Load validates reciprocal custody and building
owners, and rebuilds the source, chunk, waiting and render indices, the kerb blockers
along roads with a parking lane (`PARK-15`, O(buildings) plus those buildings' lot validation,
parallel), the catchments, the access endpoints and the route buffers' saved logical budgets; allocator spare capacity cannot change a
departure. The lot validation reasons (`ParkingSystem::diagnostics`, inspection only) are neither
saved nor rebuilt (`PARK-17`): rebuilding them would validate most lots, since most stock assets
reject an anchor on every site (`PARK-07`; 1,029 of the Kenney fixture's 1,091 buildings, none on the frozen Kuopio stock since `TOOLS-57` TP3), at
about the cost `PARK-15` measured for all buildings, a tenth of `load_s`. The inspector's
`parking_rejected` and the panel's `diagnostics` read the reasons through
`SimCore::parking_rejections` and `parking_rejection_lines`, which validate a lot the map lacks
when its saved supply shows a rejection: each parking anchor of a validated lot publishes one bay
or adds one issue, and only that validation activates a place, so an operational building with an
active place for every parking anchor had no issue; a site under construction publishes no bay, so
a site with parking anchors is validated. The inspector pays one lot validation; the panel, a
typed debug command, O(buildings) plus one per such lot, in parallel. Decided by the coordinator
under the user's delegation 2026-11-16, for review: derive on demand rather than at load. `households.shopping_has_car` is stored, not rebuilt from the agents: the flag changes
only at the hourly recount, while car custody changes every tick. So a loaded game saves the same
bytes and continues the same census as the uninterrupted one. A truck that has left a dock leaves its `freight_holder` recorded until the lot's next publication (`PARK-20`), and a load's first publication reconciles every lot, so the settled save clears every left holder first, in the running game too (`SAVE-17`, `SimCore::clear_every_left_dock_holder`); a retired dock row has the same gap (`SAVE-18`). SQLite stores opaque event payloads
as signed bit patterns, so negative chunk coordinates round-trip. The JSON columns are `PARK-06`.

### Freight and round 2b

Round 2b of `PARK-02` is not built: freight custody and wider watchdog and lifecycle handling.
Freight keeps the stuck-agent watchdog's teleport (`TRAFFIC-20`). Since `PARK-36` a truck never
enters a building: it delivers at a dock or at the building's kerb stop
([kerb deliveries](#kerb-deliveries-and-the-dock-queue-park-36-as-built)). `PARK-03` (authored yard supply and a parking-backed admission gate) and
`PARK-04` (paint and signs) are planned; see [`roadmap.md`](roadmap.md).

The freight half of round 2b is now planned as [freight yards](#freight-yards-park-19-to-park-22)
below (`PARK-19` to `PARK-22`): a truck drives into a yard and stops at a loading bay. That plan
replaces "freight custody" and "outside-door deliveries" as the next freight work. Since stage A2
(`PARK-20`) a truck inside a yard never reaches the watchdog; `TRAFFIC-20` stays on the road as it
is. A truck pulling into its dock whose plan a road edit dropped ends in its bay, as one whose
way in went stale does (`PARK-44`, 2026-12-03): the ingress step's freight branch had sent it back
to its lane point, which the edit's plan drop clears too, so it stood on the road with no place to
plan from and reached the watchdog (its debug assertion; release cleared its yard trip there).

### Freight yards (`PARK-19` to `PARK-22`)

**Stages A1 and A2 are built ([A1](#stage-a1-docks-park-19-as-built),
[A2](#stage-a2-trucks-use-docks-park-20-as-built)); stage B is in progress (round 1 of 3, below);
stage C is planned, not built.** The plan was written 2026-11-20 as a design round with no code run. Every statement
about the code before A1 was read in the source or the manifests at `dev` `579c4101` unless it
says *unverified*; every statement about A2, B and C is a specification. Owner decisions are
listed [at the end](#owner-decisions-freight-yards) with a recommendation each; the text assumes the
recommendations, and A1 was built on them.

#### What was true before A1

The baseline the plan was written against. A1 changed the last three points: `loading_bay` and
`vehicle_class` now have consumers, and a passage opens a part's rectangle.

- **A freight carrier is one agent per shipment** (`VEHICLE_FREIGHT_DELIVERY`,
  `freight_shipment_id`), spawned at its source building's door (`spawn_freight_carrier_base`,
  `apply_building_origin_freight_plan`) or at a border node. Its plan ends at the entrance cache's
  car-access point (`plan_building_origin_trip` reads `allocator.entrances`). Off the lane it
  follows the two-point `LocalAccessPath` between that lane point and `door_pos` at
  `AGENT_DRIVEWAY_SPEED_MS` (5 m/s since `TRAFFIC-43`) and becomes `TRANSIT_IN_BUILDING`, where nothing draws it.
- **Delivery is settled by a polled event, not by the arrival.** `TripEvent::FreightCheck` runs
  `check_shipment` every 1 to 8 authored minutes (`TRIP_CHECK_SLOTS` to `TRIP_CHECK_MAX_SLOTS`, a
  quarter of the time on the road so far). It reads `transit == TRANSIT_IN_BUILDING &&
  current_building == destination` (`shipment_carrier_progress_to_endpoint`), delivers, and sends
  the same agent back (`start_return_trip`); the return is finished and the agent removed by a
  later check. So a truck already waits inside its destination for up to one check interval. That
  wait is the dwell this plan shows at the bay; no new timer is needed.
- **Freight is outside the parking machinery.** The parking tick's candidates, the departure
  check and the building departure all test `freight_shipment_id == u64::MAX`
  (`tick/parking/candidates.rs`, `tick/parking.rs`, `movement/building.rs`), and the watchdog
  excludes only residents on a parking leg (`replan_watchdog.rs`).
- **Vehicle size.** Every vehicle took `CAR_LENGTH` (2.6 m) plus `IDM_S_MIN` in a lane bucket
  when this was written; since `TRAFFIC-38` a freight carrier takes 8.0 m and a car 4.5 m
  ([car following](#car-following)). The freight model is the Kenney delivery van
  (`vehicle_resources.gd` model 4), drawn at its native scale; its lamp table puts the lamps 3.1 m
  apart along the body and at most 0.55 m off the centre line. Its mesh bounds (`delivery.glb`,
  read 2026-11-20 in `PARK-19` round 1) are 3.25 m long, 1.5 m wide and 1.65 m high, inside the
  car proof's body. Lot proofs use a 1.8 m by 4.5 m body and a
  4.85 m turn envelope, the body's diagonal (`parking/validation.rs`).
- **`loading_bay` has no consumer.** `site/derive.rs` matches it and adds nothing; `lot_bays`
  reads `parking` anchors only. `vehicle_class` is validated as `car`, `freight` or `service`
  (`assets/asset/validation.rs`) and read by nothing: `lot_bays` takes every `driveway` anchor
  whatever its class.
- **A building's walls are whole-part rectangles.** `structure_footprint` is the rectangle of a
  mesh part's imported bounds, eaves included, and the asset editor's structure boxes are the
  same rectangles. A lane through a part lies inside its rectangle.
- **The packs** (manifests read, nothing run). All twelve `driveway` anchors of the test pack
  (`godot/tests/mods/kenney`, ten assets) and the bundled `parking` pack (two) are
  `vehicle_class = "car"`; ten are 3 m wide and the two parking lots' are 6 m. Six test-pack
  assets carry a 3.5 m by 8 m `loading_bay` (`food_processing_plant`, `milling_machines`,
  `small_grocery_store`, `small_farm`, `coal.mine`, `coal_power_plant`). The owner's pack has one:
  `building.industrial.coal_mine_1`, with two 6 m `freight` driveways (`truck_in`, `truck_out`),
  the bay `coal_loading` inside the bunker's 5 m lane, and five car bays reached from `truck_in`.
  Its farm has one 4 m `car` driveway and no loading bay; its shops and factory have none.

#### Stages

| Stage | ID | Lands | Game after it |
| --- | --- | --- | --- |
| A1 | `PARK-19` | Vehicle classes in the lot proofs, passages, docks published and shown, the editor's checks, `PARK-18` closed | Trucks drive as today. Docks exist, are saved and are inspected |
| A2 | `PARK-20` | Trucks use docks at both ends of a trip, with the door fallback (replaced by the kerb queue, `PARK-36`) | A building with a published dock is served in its yard; every other building as today |
| B | `PARK-21` | Authored yard routes and a separate exit gate | Drive-through lanes: in at one gate, out at another, no reversing |
| C | `PARK-22` | Authored waiting positions and a bounded wait | A second truck waits in the yard instead of delivering at the door. Since `PARK-36` it waits at the kerb before the gate with no bound but the leg timeout |

The split of the proposed Stage A in two is the one change to the proposed staging: A1 is edit
and load work with no change to any trip, so it can land and be reviewed in the editor and the
inspector before any carrier changes course, and it carries the whole risk to the existing car
proofs on its own. Stage C stays optional.

#### Stage A1: docks (`PARK-19`), as built

**Built** on branch `freight-yards-a1` in two rounds (2026-11-20 and 2026-11-21). Nothing moves
differently: no trip, quote or tick reads a dock yet. A placed building publishes one *dock* for
each `loading_bay` anchor that passes the dock proof below, saves it, and shows it in the building
inspector; the asset editor runs the same proofs and draws them.

**A gate** is a `driveway` anchor with `vehicle_class = "freight"` (trimmed) and `width_m` of at
least 4.0 m. Cars keep using every driveway, a gate included. Freight uses gates only (owner
decision 11). An asset is proven for docks only when it has a freight driveway of any width and a
loading bay whose class is `freight` or absent (`lots::has_freight_anchors`); a freight driveway
under 4 m switches the proof on so that its narrow gate is reported. No asset of the test pack or
of the bundled pack has a freight driveway, so none is proven and every existing city is
unchanged (`no_fixture_pack_asset_publishes_a_dock`).

**Vehicle classes** (`parking/validation.rs`: `ProofClass`, `VehicleProof`, `CLASS_TABLE`). The
car row is the car proof's old constants; its products were recorded at `dev` `2c8b47bdd` before
the change and are asserted after it (`the_fixtures_car_bays_and_rejections_keep_their_recorded_digest`:
places `8576f0fdbbcced0d`, reasons `2ba3ad70d4efa643`, editor `bf687441d5fc8bfa`, unchanged by
both rounds).

| Class | Body (proof rectangle) | Turn envelope (square side) | Lead before a bay and after a gate | A bend needs an envelope above | Smallest bay | Smallest gate | Passage clear height |
| --- | --- | --- | --- | --- | --- | --- | --- |
| car | 1.8 × 4.5 m | 4.85 m | 2.5 m | 30° | 1.8 × 4.5 m | 1.8 m | 2.0 m |
| freight | 2.6 × 8.0 m | 8.45 m | 4.25 m | 15° | 3.0 × 8.0 m | 4.0 m | 4.0 m |
| combination ([`PARK-49`](#a-dock-for-a-truck-and-trailer-park-49-as-built)) | 9.0 × 10.0 m | none: refused above 15° | 4.25 m | never | 3.0 × 10.0 m | 16.0 m | 4.5 m |

The envelope is the body's diagonal rounded up (√(2.6² + 8.0²) = 8.41), as 4.85 is for the car.
Turning 15° about its centre an 8 m body leaves the two corridors by under 4 cm, against 14 cm at
30°. The freight body is a rigid truck, not today's van, which fits inside the car body (decision
1).

**The dock proof** (`validate_bay` with `ProofClass::Freight`, in `lots::lot_proof`), per dock
anchor in anchor order:

1. The bay is at least the smallest bay and, inset 5 cm, overlaps no structure of the freight set
   ("inside the building: mark the lane as a Passage on its mesh part"), no parking bay and no
   other loading bay, and lies on paving.
2. The route is the car proof's four points: the gate's road connection, the approach one lead
   inside the gate, the aisle one lead before the bay's entry edge, the stop at the bay's centre.
   Each leg's corridor is the body's width and the leg plus one body length; unpaved ground, a
   structure of the freight set, a parking bay or another loading bay blocks it.
3. An envelope is required at the approach and at the aisle only where the route bends there by
   more than 15° (`VehicleProof::turn_at_gate` is false for freight, decision 3); a car always
   needs one at the approach.
4. A dock always needs a gate: no loading bay opens onto the street.
5. One arrival gate per building (`validation::dock_routes`, shared by the placed lot and the
   editor): the first dock takes the first gate, in anchor order, that proves its route; every
   later dock is proven through that gate only. A later dock that fails there is rejected with the
   gate's failure, or with "its Driveway differs from the building's first loading bay's" when
   another gate would prove it.

Rejections are `"<asset> loading bay <anchor index>: <reason>"`, the car wording with "truck" and
the freight sizes, plus "needs a freight Driveway at least 4 m wide: trucks use no car Driveway"
and the Passage hint above. A site under construction publishes no dock, as it publishes no bay.

**Passages** (`assets/asset/model.rs` `Passage`, `assets/asset/passage.rs`). A mesh part may
declare openings a vehicle drives into or through:

```toml
[[mesh_parts.passages]]
name = "tunnel"
position = [-1.9, 0, 8.125]   # part-local, centre of the mouth at ground level
forward = [0, 0, -1]          # into the part
width_m = 5.0
length_m = 16.25
clear_height_m = 4.6
through = true                # open at the far end too
```

As built:

- The passage runs along a lot axis after its part's rotation: manifest validation refuses a
  forward that the part's Y rotation does not turn onto X or Z, so the cut is an exact rectangle
  difference (`subtract_rectangle`). The plan allowed any level forward.
- Its rectangle, `width_m` by `length_m` from the mouth, lengthened by 1.0 m
  (`PASSAGE_EAVES_MARGIN_M`) in front of the mouth and, when `through`, behind the far end, is cut
  from the part's structure rectangle for each class whose clear height it meets
  (`class_structure_footprints`). Ground dressing parts block nothing, as before.
- The site derivation keeps the cut sets per class, only for an asset with a passage or a
  footprint, beside the whole rectangles (yard hedges, planting, kerbs) in one point pool,
  `BuildingSiteClient::walls`, transformed from the registry's per-asset walls
  (`AssetEntry::walls`). `structure_collision` takes a class.
- **Footprints** (`BUILD-06` round F1, 2026-12-02; [walls](buildings.md#walls-build-06)): a part
  with a `footprint` meets each class with its footprint rings less the passages, cut through the
  polygon overlay, not its box: lawn, porches and chamfered corners inside the box are open to the
  lot check. Walls only shrink (a footprint lies inside its box), so no spot or dock accepted
  against the boxes can be rejected. A passage that cuts none of its part's footprint gets a
  note.
- Manifest validation refuses an empty or repeated name, a forward that is not a level unit
  vector, a forward off the lot axes and a non-positive size; a pack load whose part bounds are
  imported refuses a passage that leaves its part by more than the margin
  (`check_passages_in_bounds`, skipped with a warning as a bounds error is).
- The passage's floor needs paving like any other ground.

**Rows** (`parking/docks.rs`, `parking/data.rs`). A dock is a `Place` row with the source
`PlaceSource::Dock { building, anchor }`, appended last so the derived order of existing sources
is unchanged, and a new column `freight_holder` (none on every row in A1). It shares the handle
table, the per-source lists, the pose-key retention of an unmoved row and the cached access entrance
(`derive_place_entrance`, kerb `path[0]`), but it is reconciled by its own
`ParkingSystem::replace_docks`, not `replace_source`: a dock has no chunk slot (`NO_CHUNK`), no
supply count, no catchment journal and no towing, which `replace_source` carries. It is in no
chunk's `places`, not in `usable_places`, not counted by `building_place_count`, filled by no test
fleet, and test builds assert that no door's candidate list names it (`audit_candidates`,
`audit_docks`). `dock_diagnostics` holds the rejections by building, as `diagnostics` holds the
bays', for inspection only.

`SimCore::publish_docks` runs from both reconcile loops (`reconcile_parking_supply`,
`publish_parking_sites`) after the bays, so an edit, asset reload or undo that revalidates a lot
revalidates its docks. `allocator.freight_gates` (`FreightGate { arrive, leave }`, both
`parking_access_at` on the first dock's gate kerb) is rebuilt by the reconcile that changes the
rows and by the load; nothing reads it in A1. Its lane ids go stale on a lane rebuild like any
cached entrance and are refreshed on read in A2.

**Save** (format 123, `SAVE_VERSION`; the [save-format history](simulation.md#ids-are-saved-state-save-11)
ends with it). `parking_state` holds dock rows with the places; `freight_holder` is skipped when empty, so a city
without docks writes the parking JSON of format 122. A format 122 save has no dock: its load
validates, in parallel, the lots of the buildings whose asset has freight anchors and publishes
their docks once (decision 12). A format 123 load validates nothing and rebuilds the docks'
access and the gates from the rows.

**The building inspector** (`SimCore::dock_lines`, the `dock_usable`, `dock_bays` and
`dock_rejected` keys of the inspection payload, `building_inspector.gd`) shows, beside the parking
places and only for an asset with a freight driveway, "Loading bays: n of m usable" and each dock
rejection as a parking alert. As for bays (`PARK-17`), a load keeps no rejection: a building with
fewer docks than loading bays is validated again for its reasons when inspected.

**The asset editor** (`validation/editor.rs`, `parking_diagnostics_json`, the passage panel,
`building_preview.gd`) runs the placed proofs over the asset alone, on an assumed straight street:

- *Support and the road leg (`PARK-18`).* The site derivation extends paving only towards a street
  that leaves a front gap of at least 1 cm (`front_gap_at`, `MIN_FRONT_GAP_M`): a vertex drawn
  within 0.25 m of the lot's front line (`LOT_LINE_EPS_M`) moves out by the gap plus 0.1 m
  (`APRON_TUCK_M`), so on a curved street paving that stops up to 0.1 m short reaches under the
  road and paving that stops 0.1 to 0.25 m short leaves a strip of the shortfall less 0.1 m. On a
  straight street the gap is zero and nothing moves, and the road surface starts at the lot line
  (verified by `the_editor_rejects_the_way_in_from_the_driveway_as_the_placed_lot_does`: paving to
  the line passes, 2 cm short fails). The editor takes that straight street: the paving as authored
  plus an open street 8 m deep beyond the street edge and past both side edges, and each driveway's
  road connection on the street edge straight out from the anchor, 5 cm into the street
  (`BUILDING_SITE_ROAD_SAMPLE_INSET_M`), where the placed connection lies. Paving that stops short
  of the street edge is then rejected in the editor with the placed words ("the way in from the
  Driveway leaves the paved yard"). A curved street's verge and a real road's width stay with the
  placed building's inspector.
- *Walls.* The editor sends each mesh part's imported mesh-root bounds and its `footprint`; Rust
  cuts the class's walls from them with the parts' passages, as the registry does for a placed
  site (`walls::part_walls`). The payload carries `footprints` (each part's rings, asset-local, for
  the preview), `wall_issues` (a footprint that breaks its rules or leaves its bounds: blocking)
  and `wall_notes` (a passage that cuts no wall), each only when there is one.
- *Docks.* Loading bays are proven with the freight row and `dock_routes`. The payload carries the
  car rejections (`rejected`) and, for an asset with a truck's loading bay or a passage, `docks`
  (each dock's route), `dock_rejected` (with `blocks`), `passages` (their rectangles and ends) and
  `passage_issues` (a passage outside its part). An asset with neither gets the car payload alone.
- *The export rule.* A rejected loading bay blocks "Validate & export" only when the asset has a
  gate. Without one it is a note on the bay ("unused: no freight Driveway", or the narrow gate's
  reason for a freight driveway under 4 m), so the existing packs export as before.
- *Drawing.* The preview draws the selected loading bay's route from the gate's road connection,
  its failed shape when it has one, and every passage as a dashed rectangle with its open ends.
- *Passages* are listed on the selected mesh part (Model, "Passages"), added at the part's front
  face, moved, sized and deleted through the document's `passage` command, one undo step each, and
  carried by the editor's load JSON, drafts, the export TOML and publication.
- *Classes.* A driveway's and a loading bay's `vehicle_class` was already editable (car, freight,
  service).

**Complexity.** Edit and load only. With A bays and docks, D driveways, S support vertices, L
local structure vertices and P passages of the asset: O(A² D + A D (S + L + K overlay)) per lot,
plus O(parts × P²) rectangle differences once per site derivation; the inspector's dock lines
O(anchors), plus one lot validation after a load; the editor's payload the same over the asset
alone. No dependence on the city's size. Nothing in the tick.

**Which assets publish a dock.**

| Asset | Result | Why |
| --- | --- | --- |
| Test pack, all six with a `loading_bay` | none (verified: `no_fixture_pack_asset_publishes_a_dock`) | No gate: every driveway is `car`, 3 m. In the editor each bay is a note |
| Bundled `parking` lots | none | No `loading_bay` |
| Owner's `coal_mine_1`, the pack's layout (bunker unturned, bay entered from the street through `truck_in`) | yes once the bunker declares its passage (verified on a copy in the editor: without it "inside the building: mark the lane as a Passage on its mesh part"; with the passage above, added through the passage panel, a dock straight in from `truck_in`, published and reloaded with it) | A 2.6 m corridor on a 5 m lane, no bend, so no envelope |
| Owner's `coal_mine_1` relaid for the turned bunker (pack repository branch, 2026-11-21: lane centre x -2.475, mouths z 2.2 and 10.2, the bay entered from the back) | not in stage A, with the passage added (position `[-5.925, 0, -4.35]`, forward `[0, 0, 1]`, 8.7 m, through): through `truck_in` "the way to the front of the spot leaves the paved yard" (the straight leg from the approach to the aisle runs across the yard), through `truck_out` "the turn into the spot leaves the paved yard" (the route reverses behind the bunker and needs the 8.45 m square there; the lane paving is 6 m wide) | The intended route enters from the back after two turns: a drive-through route for Stage B. Entered from the street instead (bay at `[-2.475, 0, 10.2]` facing `-Z`) it proves straight in from `truck_out`, the truck reversing out in A |
| Owner's `grain_farm_1` | not as it is | No `loading_bay`, and its driveway is `car` |
| Owner's shops and factory | none | No `loading_bay` |

**Differences from the plan.** Docks reconcile through `replace_docks`, not `replace_source`
(above). A passage must run along a lot axis after its part's rotation. A later dock is proven
through the building's gate and rejected as differing only if another gate would prove it. A
loading bay overlapping any structure rectangle of its class's set gets the Passage hint, not only
one inside a part. A site under construction publishes no dock. A freight driveway under 4 m
switches the proof on so that its narrow gate is reported. The editor's road leg assumes a
straight street; the plan left the reach of the paving extension unverified.

#### Stage A2: trucks use docks (`PARK-20`), as built

**Built** on branch `freight-yards-a2` in three rounds (2026-11-21). A building with a published
dock is served in its yard at both ends of a trip; every other building, every border end, the
lane model, the freight price, the reservation and refund rules, the leg timeouts and `TRAFFIC-20`
on the road are as before.

**Behaviour.**

- *Arriving.* A carrier bound for a building with a freight gate plans to the gate's lane point
  instead of the door's. At its first access step there it stands (`ready`), and the parking
  phase's ordered commit, in ascending agent order, grants it the building's first free dock in
  anchor order. It drives the dock's proven route (lane point, gate, approach, aisle, stop) at
  3 m/s (`FREIGHT_YARD_SPEED_MS`, kept apart from the cars' 5 m/s driveway speed since
  `TRAFFIC-43`) and stands in the bay, drawn as an off-lane car facing along the route's last leg.
- *Refused.* As built in A2, with every dock held it drove the plain access path from the gate's
  lane point to the door and entered the building, never waiting. **Replaced by `PARK-36`:** it
  goes on to the building's kerb stop and waits there for a dock, granted in arrival order
  ([the dock queue](#kerb-deliveries-and-the-dock-queue-park-36-as-built)); no truck takes the
  door of a building with a dock.
- *Standing.* The shipment's next `FreightCheck` delivers, exactly as for a truck inside the
  building (`shipment_carrier_progress_to_endpoint` counts `AtDock` at the destination as
  arrived), and turns it back. The stand is the wait it had before: none to one check interval
  (decision 9).
- *Leaving.* It backs out along the whole route reversed, nose into the bay, from the stop to the
  gate's lane point, at 3 m/s, and joins the lane through the existing attach hold. The plan's
  "reverse to the nearest corner with a proven envelope, then forward" is not built (below).
- *Loading at the source.* A dispatch from a building with a free dock spawns its truck standing
  in the first free dock in anchor order, which it takes, and it backs out at once (decision 10).
  With none free, or no road from the gate, the dispatch is the door's, bit for bit. A returning
  truck bound for a source with a gate plans to that gate, takes a dock there like any arrival,
  and is removed by its last check where it stands. Import carriers spawn at a border as before.

**State.** No new column: the `ParkingTrip` row stays 56 bytes (55 used, one byte free). A
carrier's yard trip has `vehicle` empty and the flag `freight_gate` set (in the row's padding: the
access flags byte has no free bit; serde default and skipped when false, so an idle row saves as
before). `held_dock()` names the dock a yard trip holds.

| Phase (with `freight_gate`) | Meaning | `target` | Dock | Set by | Tick phase |
| --- | --- | --- | --- | --- | --- |
| `None` | On the road to the gate's lane point, or standing there (`ready`) | the building's handle | none | the plan sites (`set_freight_trip`, `lifecycle.rs`); the lane point after a pull-out bound for another yard | serial event; movement |
| `PullIn` | Lane point to stop along the dock's route | the building's handle | `destination` | the gate commit that grants the dock | parking ordered phase |
| `AtDock` | Standing in the bay; the access step returns at once | the building's handle | `destination` | the commit after the route's end | parking ordered phase |
| `GateToDoor` | As built in A2: the refused carrier's access path from the gate's lane point to the door. Replaced by `ToKerb` and `AtKerb` (`PARK-36`) | the building's handle | none | the gate commit that refuses | parking ordered phase |
| `PullOut` | Stop to the gate's lane point, the route reversed, drawn reversing | the handle of the building whose gate its plan ends at, or `NO_FREIGHT_GATE` (`Handle::NONE`'s bits) for a door or a border | `source` | dispatch (`start_freight_trip_at_dock`), the return (`pull_out_of_dock`), recovery | egress, own row |

The yard trip ends, and with it any hold, at the door (`arrive_in_building`), at a new plan
(`set_freight_trip`), when the pull-out reaches the lane point (`after_freight_pull_out`, which
keeps only a next gate), when the building goes, and at removal.

**The fallback rule, in full** (as built in A2; the second condition's door fallback is replaced
by the kerb queue of `PARK-36`, and a door is a kerb stop). A delivery used the yard if and only if
both held:

- at the plan, the destination building has a freight gate (an active dock row; the gate record
  `allocator.freight_gates` is rebuilt from the rows by every reconcile and by the load) and a car
  route reaches the gate's lane point;
- at the gate commit, one of its docks is free.

Otherwise it uses the door: planned to the door's lane point when the first fails, from the
gate's lane point when only the second does. A truck spawns in a dock if and only if, at its
dispatch event, its source has a free dock and a car route leaves the gate. The dock rows, the
holders, the trip rows and the flag are saved; commits run in ascending agent order and
dispatches in event order, so the choice is the same at any worker count and after a load.
Nothing reads live traffic, the clock or a derived cache to make it.

**Where a dock is held and released.** A dock's saved `freight_holder` counts only while
`holds_freight_dock(holder, dock)`: the holder resolves and its trip, flagged, names the dock in
`PullIn`, `AtDock` or `PullOut`. The gate commit and the dispatch spawn record the holder; nothing
clears it on release. So the dock is free from the moment the trip stops naming it: at the gate's
lane point when the pull-out gets there, whether it attaches at once or waits in the attach hold;
at removal (finished, expired, cancelled), for which the agent removal path has no parking hook
(`remove_freight_carrier` is reached from logistics and from the allocator's building removal,
neither holding the parking system); and at any new plan or arrival. The site reconcile clears
such stale holders before it reconciles the rows (`clear_left_dock_holders`), so a retired row
held by nobody is removed. Explicit release happens only in the commit's own exits
(`leave_freight_yard`).

**Edits, recovery and the watchdog, as built.**

| Event | Phase | What happens |
| --- | --- | --- |
| A road edit drops the plan (`clear_route_plan_after_road_edit`) | `None` on the road | Plans again as any carrier; `replan_entrance` gives the gate, or the door when the gate went |
| | `None` at the gate, `GateToDoor` | Entered at the door as a door carrier whose plan dropped did. Since `PARK-36`: back on the lane at its lane point, planning again (`return_to_lane`) |
| | `PullIn` | Ends in its bay at the route's stop (`AtDock`), as a resident's pull-in does (`PARK-11`) |
| | `AtDock` | Stands; only the return reads a plan, and it plans afresh |
| | `PullOut` | Stops where it is on its route and keeps the dock (`stand_in_yard`, `access_state.rs`); the same tick's ordered commit plans its way out again from the dock's own access (`plan_way_out_of_dock`, `yard.rs`; `replan_freight_pull_out`, `lifecycle.rs`), keeping its place on the route and its journey clock |
| A stale lane (no legal exit or entry, no route geometry) | `PullIn` | Ends in its bay; never put back on the road |
| | `PullOut` | As a dropped plan, recorded once as `StaleEntry` whose outcome the commit writes |
| | `GateToDoor` | Back on the lane at its lane point, planning to the gate again (`replan_entrance` keeps the gate for `GateToDoor`). Since `PARK-36` `ToKerb` plans to the kerb stop |
| The frontage road goes | `PullOut` | Stops in the yard; the commit plans nothing while the building's road is deleted and retries |
| No road leaves the gate for a pull-out | `PullOut` | Stays, holding the dock, and retries on the parking retry wheel (`TripEvent::ParkingRetry`) with the stranded walkers' backoff: 5 s, 30 s, then every 2 min (the step in `network_replan_failures`). Recorded once on `events`: "no road from its loading bay's gate to building n" (or "border node n"); "stops in the yard, keeps its loading bay and plans the way out again in 5 s, until its delivery times out". The other trucks of the building deliver at the door meanwhile (since `PARK-36`: use its other docks or wait at the kerb stop) |
| The shipment's leg runs out while it waits | any | The check that finds the leg overdue expires a dispatch (with its refund) or finishes a return, and removes the truck where it stands, which frees the dock. This is the bound on the wait: at most the leg's timeout divided by 2 min retries, one plan each, nothing per tick |
| A dock stops proving, or its asset drops it, with a holder | `PullIn`, `AtDock`, `PullOut` | The row goes inactive and stays with its route, refreshed access included; the truck finishes its yard trip on it. No new grant is made on it. The next reconcile of the building after the truck has left removes it |
| The building's last dock goes, so its gate record goes | `AtDock` at the return | The truck backs out of its dock all the same: it waits in the bay (`back_out_without_a_gate`) for the commit to plan its way out from the dock's own access, by the rows above |
| | `None` on the road, `PullOut` bound for it | Loses its plan in one pass over the shipments (`replan_carriers_bound_for_gate`, `nodes/sim/core/parking.rs`) and plans again to the door; also when the gate moves, to the new gate. O(shipments), only on a reconcile that moves or removes a dock building's gate |
| | `None` at the gate, `GateToDoor` | Goes on: the gate commit reads the current gate (no gate: the door, from where it stands). Since `PARK-36`, waiting at the kerb stop (`AtKerb`): its yard trip ends and it delivers there |
| A dock moves | `AtDock` | The new row is added and active; the old one stays inactive for the truck standing in it, which leaves along the old route. The next truck is granted the new dock |
| A revalidation that leaves a dock's pose | any | The row, its handle and its holder are kept |
| The building is bulldozed | any | Its shipments are cancelled and their trucks removed, as for door carriers; the dock rows go with the building |
| The frontage road is bulldozed | `PullIn` | Ends in its bay; a pull-out waits by the rows above |
| A carrier is removed | any | Its dock is free (the holder rule); tested in `PullIn`, `AtDock` and `PullOut`, spawned and delivered |
| Undo | | The restored building's docks are published again with no holder; shipments are not restored, as before |

The watchdog never sees a truck in a yard: standing in a dock or backing out of one it does not
plan on the road, and a pull-in whose way goes ends in its bay. The one yard phase that can reach
it is `GateToDoor` after a stale lane put the truck back on the road: it holds no dock, its yard
trip ends there, and `TRAFFIC-20` applies to it as to any carrier on the road.

**Saves.** No format change: format 123 (`PARK-19`) already carried `freight_holder`, written
only when set; a carrier's trip row writes `freight_gate` only when set. A city without docks
writes the bytes it wrote before A2. Load validation accepts a yard trip that names a dock row
(active or retired) in `PullIn`, `AtDock` or `PullOut`. Verified: a save at every phase continues
tick for tick as the live city (`a_truck_round_trips_a_save_at_every_phase_of_its_yard_trip`: on
the road to the gate, pulling in, standing, sent from the gate to the door;
`a_truck_backing_out_of_a_dock_round_trips_a_save`; `a_truck_spawned_in_a_dock_round_trips_a_save`);
a format 122 save still derives its docks at load
(`an_older_save_derives_the_docks_a_fresh_validation_gives`); and a save taken with a truck in a
yard loads as saved after an edit to the asset retired its dock, since a format 123 load validates
nothing, the edit taking effect at the next revalidation of the lot, which retires the row under
the truck as any edit does (`a_save_with_a_truck_in_a_yard_loads_after_an_edit_retired_its_dock`).

**Timing and the economy.** Quotes and the route cache keep the entrance cache (decision 5;
`the_quote_of_a_dock_building_equals_its_quote_without_the_dock`). No `journal_*` call site is
added; `deliver_shipment` and the settlement are untouched; `check_shipment` keeps its signature
(the return needs only the trip row, the standing position and the allocator's gate record, and a
truck whose gate record went defers its plan to the parking commit instead of threading the
parking system through `deliver_shipment`). `dispatch_shipment` takes the parking system. A city
without a published dock is bit-identical: the determinism gate's records and the `PERF-06` work
counts equal `dev`'s (below).

**What a carrier without a dock pays.** Plan time: one emptiness test of `freight_gates` per
dispatch, return or border-origin plan, and one phase compare at the return. Access ingress: one
byte of the row the step reads (twice, short-circuit). Access egress: nothing on the step's path;
the yard tests sit on its failure branches and inside the existing `PullOut` branch residents take
once per pull-out. Arrival: one byte test. Parking commit: one byte test per candidate. Failure
paths (`reset_invalid_access_plan`, the watchdog, the border bootstrap): one byte test each.
Render: one byte and phase test per access agent per frame. A site reconcile: two lookups in the
gate map, usually empty.

**Complexity.**

| Path | Bound |
| --- | --- |
| Network step, any agent | Unchanged: no new test |
| Access step of a carrier | O(1): one byte test; a flagged carrier one gate map read, then the path advance |
| `AtDock` | O(1) per standing truck and tick, no candidate note |
| Gate commit, arrival commit, release | O(docks of one building), O(1), O(1) with no write |
| Dispatch and return | The plan as before, plus O(docks of one building) |
| A pull-out planned again | One plan per commit visit, only after a failure or a wheel wake; no per-tick retry |
| The gate pass | O(shipments) per reconcile that moves or removes a dock building's gate |
| Site reconcile | O(the building's dock rows), retired ones included |
| Render | A truck in a yard is an off-lane car, grounded per frame as any car on an access path |

No allocation in a per-tick or per-agent path: rows and the gate map exist before the tick, a
grant writes columns, and a plan allocates its route only when it is made.

**Differences from the plan, with their reasons.**

1. *The flag* is a byte in the row's padding (`ParkingTrip::freight_gate`), not an access flag:
   the flags byte has no free bit.
2. *Release* is at the gate's lane point, whether the truck attaches or waits in the attach hold,
   not at the attach: the egress step that reaches the lane point is the last step that knows the
   yard trip; the dock is behind the truck from there.
3. *No removal hook*: a hold counts only while its truck's trip names the dock, so removal, a new
   plan and an arrival release it with no parking write (the agent removal path holds no parking
   system).
4. *A pull-out's `target`* names the far end's gate building or `NO_FREIGHT_GATE`, since the row
   has no other place for the trip's far end.
5. *`check_shipment` and `deliver_shipment` keep their signatures*: the return reads the trip row,
   the standing position and the gate record; a truck whose gate record went is planned by the
   parking commit instead (difference 9).
6. *The truck reverses the whole route* in stage A, not to the nearest corner with a proven
   envelope and forward from there: the decision taken for stage A, since a forward turn at a
   corner is a manoeuvre the four-point route does not carry; stage B's drive-through routes
   give the forward way out.
7. *A building removed under a homebound truck* cancels its shipment and removes the truck, as for
   door carriers; the plan's "keeps the inactive row and drives out" is not built (owner's
   decision for A2).
8. *A retired row* stays until the next reconcile of its building after its truck left, not until
   the release itself: release is implicit, and the reconcile is where rows change.
9. *Recovery plans from the dock's own access*, not the gate record, so it outlives a gate that
   went; a truck turned back while its building has no gate record waits in the bay for that plan.
10. *A stale pull-in ends in its bay*, as a dropped plan does; the plan named only the dropped
    plan.
11. *The watchdog* needs no skip: no yard phase reaches it but `GateToDoor` back on the road,
    which ends its yard trip and takes the road's rules.
12. *The gate pass* covers carriers on the road and pull-outs bound for the gate; one standing at
    the old gate or in the yard goes on by the gate commit and its own dock's route.
13. *Round 2 rule replaced*: round 2 ended a pull-out whose plan went at the door; round 3 builds
    the plan's stand and retry.

**Liveness run** (the plan's gate; `freight_yards_keep_deliveries_alive_for_14_days`, ignored,
manual, `nodes/sim/core/scenario/freight_yard_cases.rs`). The producer town (`ECON-12`) for 14
days, its six loading-bay assets (coal mine, farm, power plant, food processing plant, milling
machines, grocery store) given in memory a 4.5 m freight gate straight in front of the bay, the bay
turned into the lot, at the first position where the editor's dock proof passes (car spots in the
gate's line removed and the lot paved whole where needed), beside a control with the same variants
whose gates are car Driveways (no dock). Run 2026-11-21 on `freight-yards-a2`:

| Count | With docks | Control |
| --- | --- | --- |
| Deliveries in a yard (stood in a dock) | 132 | 0 |
| Deliveries at the door after the gate commit refused (every dock held) | 10 | 0 |
| Deliveries at the door of a building with a dock, planned there | 0 | 0 |
| Deliveries at a door without a dock | 0 | 133 |
| Deliveries to a border | 136 | 136 |
| Carriers that started in their source's dock | 179 | 0 |
| Failed, expired, vanished in transit | 0, 0, 0 | 0, 0, 0 |
| Dock buildings, docks at the end | 17, 17 | 0, 0 |
| Dock occupancy: held dock-frames of all dock-frames; most held at once | 7,852 of 598,658 (1.3 %); 8 | |
| Trip failure lines naming a yard | 0 | 0 |

Every delivery to a dock building went through its yard or, refused at the gate, to its door;
none waited and none failed.

#### Stage B: drive-through routes (`PARK-21`), as built

**Built** on branch `freight-yards-b` in three rounds (2026-11-21). A loading bay may name an exit
gate and carry waypoints. A truck for such a dock enters at the arrival gate, drives its proven
way in to the stop, stands, and leaves forward along its proven way out to the exit gate, facing
its travel all the way; a dock without an exit backs out along its way in, as in A2. For the
coal mine (layout 1): in at `truck_in`, 16 m to the stop under the hoppers, out of the lane's far
end, round the half circle behind the bunker and back to `truck_out`. Every other dock, every
other building, the fallback rule, the economy and the save of a city without such a dock are as
in A2.

**Format**, on the `loading_bay` anchor, all optional:

```toml
exit = "truck_out"                      # a freight Driveway's name; absent: leave by the arrival gate
route_in = [[-7.8, 14.0]]               # waypoints between the gate's approach and the stop
route_out = [[-7.8, -9.85], [-8.0034, -11.5252]]  # waypoints between the stop and the exit's
                                        # approach (the first two of the coal mine's 13-chord arc)
```

Manifest validation keeps the fields on loading bays, finite, at most 21 waypoints a way
(`MAX_ROUTE_POINTS` 24 less the gate's connection and approach and the stop), `route_out` only with
an `exit`, and the exit naming exactly one Driveway. One anchor with an exit and waypoints, not a
second anchor type (decision 6).

**Proof** (`parking/validation/route.rs`). A way in is the arrival gate's road connection, its
approach, the waypoints (without any, the derived aisle) and the stop at the bay's centre; a way
out is the stop, the waypoints, the exit gate's approach and its road connection. Each way is
checked in this order, the first failure being the rejection, which names the leg or bend:

1. at most 24 points;
2. no leg under 0.1 m;
3. the leg into the stop and the leg out of it within 15° of the bay's direction (a truck stands
   in its bay and leaves it forward, or in reverse, see below);
4. simple: no two legs that share no point within 0.1 m (the tick finds a truck's leg from its
   position); the way in and the way out may cross each other;
5. every leg's corridor (2.6 m wide, the leg plus 8 m long, centred on it) paved and clear of the
   freight structure set (passages cut), the other loading bays and the parking spots;
6. the 8.45 m square, squared to the bay, at every inner point bending more than 15°, and at the
   stop when the drive turns there.

The exit must name a usable gate of the asset. A bay without an exit and without waypoints is
proven by the A1 rule unchanged. Every dock of a building arrives by the first dock's arrival gate
and leaves by its departure gate (the exit, or the arrival gate for a dock backed out of): "its
exit differs from the building's first loading bay's" otherwise. An arc is authored as chords
bending by *under* 15°: the freight row's bend test (`straight_through_cos` 0.965926) counts a bend
from 14.99996° as over the limit, so chords of exactly 15° sit on the float boundary, and the
12-chord half circle rounded to 0.1 mm (bends of 15.0000 to 15.0031°) is refused for want of an
envelope; 13 chords a half circle, 7 a quarter turn, prove (owner's decision: the limit stays
strict). A 7 m radius needs no envelope then.

**Storage and saves.** The drive lives beside the dock row in a side table,
`ParkingSystem::dock_ways`, by the row's handle: one `DockWay { route_in, route_out }` per dock
that has a drive, each way `[[f32; 2]; 24]` and a count (`DockRoute`), world points; the place
rows are unchanged. It is set with the row (`replace_docks`), removed with a removed row and kept
with a retired one. Each row with a way out also keeps its exit's access (`dock_exits`, derived,
unsaved, refreshed with the row's access and so at load). Save format 124 writes `way` on such a
row only, so a city without a drive-through writes the parking JSON of format 123 and only
`save_meta.version` differs ([saves](simulation.md)).

**Movement.** No trip row change: `ParkingTrip` stays 56 bytes and stores no progress (one bit since
`PARK-61`, below).

- *The path.* `maneuver_path` returns the dock's five points as before, or, only for a freight
  trip (the row's flag) in a dock with a drive, a polyline of at most 25 points built on the stack
  per access step: ingress, the gate's lane point and the whole way in; egress with a way out, the
  way out forward and the exit's lane point; egress without one (waypoints, no exit), the way in
  reversed and the lane point. The truck's leg is found from its position by the existing
  O(points) segment scan (`local_access_target_segment`), which takes the next leg within 5 cm of
  a corner, so a truck keeps within 5 cm of its way (measured on the coal mine: under 1 cm).
- *The pose.* The snapshot draws the reversing pose only for a pull-out from a dock without a way
  out (`dock_leaves_forward`); the standing heading reads the way in's last leg.
- *The departure gate.* `FreightGate::leave` is the access at the first active dock's departure
  kerb (`dock_departure_kerb`: the way out's last point, else the route's first point).
  `FreightGate::elsewhere` lists the building's retired dock rows whose departure kerb differs
  from it (empty, unallocated, normally). Returns and dispatches plan from `leave`; a pull-out's
  attach check reads the dock's own departure (`dock_departure`).
- *Release* is unchanged: the egress step at the lane point, now the exit's, runs
  `after_freight_pull_out`, and the A2 holder rule frees the dock there.

**Out in reverse, then forward** (`PARK-61`, 2026-12-31). A bay with walls behind it is entered nose
first and may still name another gate as its exit: the vehicle backs out of the bay, stops, and
drives forward to that gate. The hospital's four [ambulance bays](vehicles.md#hospital) do so.

- *Authoring.* No key of its own: a `route_out` whose first leg runs back out of the bay, within 15°,
  starts in reverse, and reversing ends at its first bend of more than 90°.
- *Proof.* The rules above, for each stretch by itself: the forward stretch may cross or cover the
  reverse one. The vehicle keeps its heading where it stops, within 15°, so it never turns on the
  spot and that point needs no envelope. A rejection names the stretch ("the way out in reverse",
  "the way out forward") and its leg. A way that runs backward all the way to the street is refused,
  and so is one that leaves the bay sideways. Trucks with a trailer do not back out.
- *The mark.* `DockWay::back_to` is the point of the way out where reversing ends, 0 for a way driven
  forward throughout. Every other dock has 0, its saved row has no such field, and its way, checks
  and motion are unchanged.
- *Movement.* The trip keeps one bit, `ParkingTrip::backed_out`, in the row's padding (still 56
  bytes): the two stretches can lie over each other, so the position alone does not tell which one a
  vehicle is on. It drives one stretch, ends the tick where it stops, sets the bit and drives the
  other. A new plan after a road edit keeps the bit. Save format 158.
- *Room.* A parked vehicle starts to back out only when the last one under way to the exit is a body
  length and 1 m clear of its whole reverse stretch; of two bays that would leave at once, one goes
  first. Vehicles for such a dock never queue on the way in, where one would stand behind it: they
  wait before the gate, as at a dock that is backed out of today.
- *Drawing.* Reversed on the first stretch, forward on the second. The nose turns evenly about the
  stop, half before it and half after, so neither place nor heading jumps.

The bound is unchanged: O(points) an access step, and for the room O(vehicles under way in the yard).

**Edits and recovery** (each case tested unless noted; A2's table applies to every other case):

| Event | Phase | Behaviour |
| --- | --- | --- |
| A road edit drops the plan, or the attach lane is stale | way out | Stands, plans again from the exit (`plan_way_out_of_dock` from `dock_departure`), keeps its attach and goes on forward; a stale lane is recorded once as `StaleEntry` |
| A road edit drops the plan | way in | Ends in its bay, as in A2 |
| No road from the exit | way out | Waits where it stopped on the parking retry wheel, then leaves by the exit |
| The exit and the way out removed by an asset edit (the departure moves to the arrival gate) | way in, standing, way out | The held row is retired with its way; the truck finishes on it; turned back, it is `elsewhere`, so the commit plans from the dock's own exit, and it leaves forward by the old exit; the next reconcile removes or takes up the row |
| The exit moved, not removed (round 3) | way in, standing, way out | As above: the new row takes the new way and the departure moves to the new exit; the truck leaves by the old one |
| The dock dropped (the lane's passage removed; the gate record goes) | way in, standing, way out | As above, by A2's no-gate deferral |
| A stage A dock's route changes under its truck, the pose staying (its arrival gate moved; round 3) | pulling in, standing, backing out | The held row is retired with its route, as a moved dock is, and a new row takes the new route; the truck drives its old route, moving no farther in a tick than it drives, and leaves through the old gate; the next reconcile removes or takes up the row. **A2 behaviour changed here only**: A2 overwrote the row's route under the truck, which then found no leg and jumped to the route's end |
| A revalidation leaving the dock as it was | standing | Row, way and holder kept; `elsewhere` empty |
| The carrier removed | way in, standing, way out | The dock is free (the holder rule) |
| The gate pass | | Unchanged trigger (the arrival kerb). An exit change needs no pass: a truck on its way out drives its row's way from a plan made at that way's end, and one standing in a retired row with another exit is `elsewhere` |
| The watchdog | | No new path: a yard truck never plans on the road (not separately tested) |
| Bulldozing | any | As A2 (not re-tested for a drive-through) |
| Save and reload | spawned on the way out, on the road, way in, standing, way out after a delivery | Tick for tick equal |

**The editor** ([asset editor](asset_editor.md#lot-checks-docks-and-passages-in-the-editor-park-18-park-19-park-21)).
A loading bay's Drive-through section sets its exit and adds, inserts, moves and deletes the
waypoints of each way, each change one undo step through the document's `route` command; Add arc
sends a radius, an angle and a side, and Rust lays `floor(angle / 15°) + 1` chords on the circle
from the heading of the leg arriving at the selected waypoint (`arc_waypoints`, `route_arc`). The
preview draws the proven way in and way out, the envelopes at their bends, a rejection's failing
corridor, envelope or leg, and the authored waypoints, from the Rust payload; a rejected loading
bay blocks export only when the asset has a freight gate (A1's rule). The building inspector's
dock lines name a drive-through's exit ("coal_loading: drive-through, leaves forward by
'truck_out'") or say the dock backs out.

**The models repository's sidecar.** The game's reader accepts an optional `passages` array in
schema version 1: each entry is a mesh part passage's fields in the `.glb`'s frame (`id`,
`position`, `forward`, `width_m`, `length_m`, `clear_height_m`, `through`), the draft puts them on
the drafted part, and the stale report compares them with an existing asset's
([spec](buildings.md#passages-and-vehicle-lanes)). The draft derives no loading bay, exit or way (decision
8); the models repository is not touched.

**Complexity.**

| Path | Bound |
| --- | --- |
| Access step of a car or a stage A dock's truck | Unchanged: one byte test for the flag |
| Access step of a drive-through truck | O(points), at most 25, on the stack; the leg scan O(points) |
| Dock proof | O(gates × (points² + points × local overlay work)), points at most 24; an edit or load boundary |
| `replace_dock_source` | O(rows of the source), at most two; the round 3 check adds a four-point compare |
| Gate record rebuild (`leave`, `elsewhere`) | O(the building's dock rows) per reconcile |
| Arc helper | O(anchors + waypoints + chords), chords at most 21; an edit |
| Inspector dock lines | O(the building's docks), on opening the inspector |
| Sidecar passages | O(passages log passages) per read or report |

No allocation in a per-tick or per-agent path: the drive is in the table before the tick and the
polyline is a stack array.

**Differences from the plan, with their reasons** (all three rounds).

1. *A side table, not a column* (round 1): `dock_ways` by handle holds a drive only for a dock
   that has one, so no place row grows; the plan's "beside the place row" holds.
2. *`maneuver_path` builds the polyline per access step* (round 2), not a borrowed slice of the
   stored way: the lane point is not part of the stored way. Only a drive-through truck pays it.
3. *Recovery plans from the way out's last point* (round 2), the exit's road connection, not its
   first, which is the stop.
4. *Chords under 15°, 13 a half circle, 7 a quarter turn* (round 1), not 12 and 6 of exactly 15°:
   those sit on the float boundary of the strict limit and are refused. The owner kept the strict
   limit.
5. *No stored progress* (round 2): the leg comes from the position, as for every access path, so
   the trip row is unchanged.
6. *The exit handled by retired rows and `elsewhere`* (round 2): the plan said only that
   `FreightGate::leave` becomes the exit. A held row whose way changes is retired with its way, its
   truck finishes on it, and a truck turned back in a retired row whose exit is no longer the
   building's plans from its dock, as one with no gate record does in A2.
7. *A stage A row whose route changes is retired too* (round 3, the fix above), changing A2 in
   that one case, so the rule is one for every held row: kept only if its pose, route and drive
   are all unchanged.
8. *The sidecar field* is the passage's own (`forward` into the model, `clear_height_m`, `id`),
   not the plan's `facing` outward and `height_m`: the draft copies the entry unchanged, so one
   spelling and one set of rules serve both. It is optional in version 1. The draft report lists
   no suggested loading bay per `vehicle` door: docks are never derived (decision 8).
9. *`tools/model_draft.py` is unchanged*: it hands the sidecar to the Rust reader, which is the
   one that reads `passages`.
10. *The way in's arc start* is the arrival gate taken as the first usable freight Driveway that is
    not the bay's exit; the proof takes the first gate that proves the way, the same gate on every
    asset seen.

**Decisions taken.** The strict 15° limit (the owner's); a side table for the ways; a retired row
keeps its way for its truck; the exit handled by retired rows and `elsewhere`; the stage A fix
(retire a held row whose route changes), which changes A2 behaviour in that one case.

**Evidence.**

- *Through the real editor path* (2026-11-21, headless, an isolated profile with a copy of the
  owner's pack; nothing written to the pack or its repository): on a copy of each coal mine
  layout, the pack folder's (layout 1) and the pack repository's relaid one (layout 2, its own
  bunker and headframe models), the tunnel was authored through the passage panel, the exit and
  the waypoints through the route panel and the arc helper (layout 1: one waypoint at the lane's
  far end and a 180° arc of 7 m to the left; layout 2: a waypoint, a 90° arc of 7 m to the right, a
  waypoint and another such arc), validated with no issue, published and loaded back: the dock
  proves before and after, and each published `asset.toml` equals, byte for byte, the variant
  round 1 wrote by hand and proved (layout 1, way out of 17 points; layout 2, way in of 19). A
  layout 2 still save made from it places two copies, each with its dock proven by the placed lot.
- *Movement* (round 2): a truck driven through each layout keeps within 1 cm of its proven way,
  facing its travel every tick.

**Liveness run** (`drive_through_yards_keep_deliveries_alive_for_14_days`, ignored, manual,
`nodes/sim/core/scenario/freight_yard_cases.rs`; run 2026-11-21 on `freight-yards-b`). A2's run
with each loading-bay asset first tried as a drive-through: an exit 14 m across the street edge
and a way out straight on past the bay and round a half circle of 7 m in 13 chords, the turning
point scanned past the bay. The coal mine, the farm and the power plant prove one (one building
each in the town); the other three keep their stage A dock. Beside it the same geometry with car
gates:

| Count | With docks | Control |
| --- | --- | --- |
| Deliveries in a yard: at a drive-through dock / at a dock backed out of | 9 / 122 | 0 / 0 |
| Deliveries at the door after the gate commit refused (every dock held) | 10 | 0 |
| Deliveries at the door of a building with a dock, planned there | 0 | 0 |
| Deliveries at a door without a dock | 0 | 133 |
| Deliveries to a border | 135 | 136 |
| Carriers that started in their source's dock | 180 | 0 |
| Failed, expired, vanished in transit | 0, 0, 0 | 0, 0, 0 |
| Dock buildings, of them drive-throughs, docks at the end | 17, 3, 17 | 0, 0, 0 |
| Dock occupancy: held dock-frames of all dock-frames; most held at once | 8,930 of 598,658 (1.5 %); 8 | |
| Trip failure lines naming a yard | 0 | 0 |

Deliveries stayed alive, none waited and none failed; no shipment was starved (none expired or
vanished).

#### Backed-into docks (`PARK-23`), as built

**Built** on branch `reverse-in` (2026-11-21), from the owner's need at the food factory's roller
door: a truck stands with its tail at a loading door, so it reverses into the bay and drives out
forward. Until then a truck always drove in nose first and backed out, nose to the door.

**Format.** A `loading_bay` anchor may carry `stand`:

```toml
stand = "tail_in"   # absent or "nose_in": drive in, back out (stages A2 and B)
```

Any other value is refused (serde), `stand` on another anchor type is refused, and `"tail_in"`
with an `exit` is refused: the truck leaves a bay it backed into forward by the way it came, so it
cannot also leave through the bay's far end ("a truck that backs into its bay leaves it forward
the way it came in, so the bay names no exit"). `"tail_in"` with `route_in` waypoints is valid: the
truck reverses along the whole authored way in. The model draft pipeline derives no loading bay
(stage B decision 8), so it needs no change.

**Behaviour.** The same proven way in, the same corridor, the same timing, hold and release; only
which end leads changes. The truck reverses from the gate's lane point along the way in (tail
first), stands in the bay with its tail at the bay's far end (the door the bay was laid against),
and leaves by the way in reversed, nose first, to the gate's lane point. A dispatch spawned in
such a dock stands tail in and drives out forward. Positions do not read the stand:
`maneuver_path`, the access step, the commits and the release are untouched, so a truck at a
`tail_in` dock takes exactly the positions it takes at the same dock `nose_in`, tick for tick.

**Proof.** Unchanged and direction-free: every rule names geometry, not travel. A leg's corridor
is centred on it (the leg plus one body length), the envelope is a square at the bend, and the
15° rule at the stop is about the leg's line arriving from the bay's entry side, which is the same
leg whichever end of the truck leads. A reversing truck sweeps the same body.

**Where a truck's facing is derived** (all through one pose rule,
`ParkingSystem::yard_pose_reversed`, read by `access_phase_direction`, which both snapshot paths
use for an off-lane car):

| Case | Nose in (as before) | Tail in |
| --- | --- | --- |
| Pull-in (`PullIn`, the trip's `destination`) | along travel | against travel |
| Standing (`AtDock`): the way in's last leg, `access_phase_target` | into the bay | out of the bay |
| Pull-out (`PullOut`, the trip's `source`), after a delivery or a dispatch spawn | against travel (backs out), or along it with a way out | along travel |
| A way out replanned (`stand_in_yard`, `plan_way_out_of_dock`) | the pull-out rule | the pull-out rule |
| A retired row | its own stand (kept with it) | its own stand |

`access_phase_target` (the travel target, also drawn by the debug overlay) is unchanged.

**State and saves.** The stand belongs to the dock: `ParkingSystem::dock_tail_in`, a set of dock
row handles beside `dock_ways`, set with the row (`replace_docks`, from the lot proof's
`LotProof::tail_in`), removed with a removed row and kept with a retired one. A held row whose
stand changes is retired for its truck, as one whose route or drive changes (stage B round 3), so
a truck never turns about under an edit; the next truck takes the new row. `ParkingTrip` is
unchanged (56 bytes). Save format 125 writes `tail_in: true` on such a row only, so a city without
one writes the parking JSON of format 124 and only `save_meta.version` differs; a format 124 save
(`PRE_STANDS_SAVE_VERSION`) loads as 125 does with every dock nose in, as its format could hold
no other. The stand is saved, not derived from the asset at load: a load validates no lot
(format 123 onwards), and a retired row keeps its stand for its truck after the asset changed.

**What it costs.** A carrier without a dock: nothing new (the pose's flag byte test was there).
A nose-in truck: one emptiness test of `dock_tail_in` per pose of a pull-in or a stand, and one
more after the existing `dock_ways` lookup per pose of a pull-out. A site reconcile: one set
lookup and one insert or remove per dock row, an edit or load boundary. A tail-in truck: one hash
lookup per pose. Nothing in the tick reads it; no
allocation in a per-tick or per-agent path.

**Editor and inspector.** Site → Access points, a loading bay's "Truck stands" choice (the
document's `route` command, op `stand`); the preview draws the standing truck's outline with its
cab at the nose end and labels the bay "· backs in"
([asset editor](asset_editor.md#lot-checks-docks-and-passages-in-the-editor-park-18-park-19-park-21)).
The building inspector's dock line reads "<bay>: backs in, leaves forward through its gate".

**Evidence** (2026-11-21, scratch, nothing written to the owner's pack). A copy of the owner's
food factory (`building.industrial.food_processing_factory_1`, its plain dock `loading_door` laid
against the west gable's roller door, entered along an authored arc from `truck_gate`) opened in
the asset editor in an isolated profile: Truck stands set to tail in through the route panel (one
undo step), the dock proves as before with no issue, the preview draws the truck's cab at the
bay's entry, and the published `asset.toml` differs from the copy by the one line
`stand = "tail_in"`; loaded back, the bay is still tail in and proves. The still save fixture
(`write_the_freight_yard_still_save`) places explicit industry buildings, and the factory is zoned,
so the rendered city uses a stand-in: the same published copy made an explicit extractor (its
placement and economy lines only; model, yard and dock unchanged). Under gamescope headless the
source's truck stands tail to the gable and drives out forward round the arc, and at the other
copy it reverses along the arc into the bay, stands tail to the roller door (the Kenney van is
3.25 m long, so it stands centred in the 8 m bay, 2.4 m short of the door) and drives out forward.

**Verification** (fresh, 2026-11-21). Tests: the stand's manifest refusals and round trip
(`a_loading_bay_names_its_exit_and_carries_waypoints_and_nothing_else_does`,
`round_trip_keeps_a_loading_bays_stand`); on the yard of the dock tests, a whole round trip run
once nose in and once tail in with every position, transit and trip row bit-equal each tick and the
pose the exact reverse in every yard phase (`a_backed_into_dock_moves_its_truck_as_before_and_turns_only_its_pose`);
a dispatch spawned tail in leaving forward; saves while standing and while leaving, and a format
124 save; the inspector line; a stand changed under a standing truck (its row retired with its
pose); the Godot `asset_passage_test` for the panel, the preview and the exit refusal. The full
`./run.sh --test` gate (3,076 Rust tests, both Godot chains) and clippy `--all-targets` (no warning
in a touched file) on the branch rebased onto `dev` `e4f0f225f`. The `SIM-02` envelope and
determinism records (`RAYON_NUM_THREADS=6`, release test binaries of the rebased branch and of
`dev` `e4f0f225f`): every `SIM02_DAY` record (4 workloads × 14
days) and the `SIM02_DETERMINISM` record byte-equal, `envelope.json` equal apart from wall clock;
the `PERF-06` work counts byte-equal (one untimed run a side). No fixture asset has a freight
Driveway, so no existing city has a dock and none changes.

**Timing level.** F by the path rule: the pose rule is read per frame by the snapshot
(`nodes/sim/core/snapshot`, `simulation/parking`, per-frame paths), and K22 is added because the
lot proof's reconcile runs on every edit.

#### A dock for a truck and trailer (`PARK-49`), as built

**Built** 2026-12-23. A `loading_bay` with `vehicle_class =
"combination"` is a dock the 25 m truck and trailer
([`TRAFFIC-50`](vehicles.md#truck-and-trailer-in-its-lane-traffic-50)) may use, and so may every
truck and van. It uses no other dock. No shipped asset has one and no shipped resource goes by one,
so every existing city is unchanged. No save step.

**The proof** (`ProofClass::Combination`, `parking/validation/route.rs`) is the drive-through proof
of [`PARK-21`](#stage-b-drive-through-routes-park-21-as-built) with the third row of the
[class table](#stage-a1-docks-park-19-as-built) and four rules of its own (`LongDrive`), each refused
with its leg:

- the bay names an `exit`: a truck and trailer never backs;
- the arrival gate and the exit are `freight` Driveways at least 16 m wide;
- no bend of the way in, of the way out or at the stop is over 15° (no turn square stands in for
  it), and each turns on at least 12 m: the shorter of its two legs taken as a chord,
  `chord / (2 sin(bend / 2))`, 0.1 m allowed for `f32` world coordinates;
- the last 22 m before the stop run within 15° of the bay.

The row holds the path of the truck: on 12 m the trailer cuts 4.3 m inside it, so a 9 m corridor
covers the whole train. A gantry over it needs a Passage at least 4.5 m clear. The car and freight
rows, and every shipped asset's result, are bit for bit as before.

**Straight through a hall** (`PARK-50`, `route/straight.rs`). Walls must clear only 3.5 m where the
drive, way in and way out as one, has run straight for 28 m and runs straight on for 16 m: the bends
in that reach sum to at most 2°, the turn off and on to the street counting over the lot's first and
last 10 m. Legs are proven piece by piece. The 9 m stay for other bays and for the paving, which
follows the 3.5 m inside a Passage. A hall `h` long needs `44 + h` metres between its bends.

- *Run-in.* After a 12 m turn the trailer's axles lie 6.1 m off the lane and close on it by e every
  8.7 m: the tail is inside the strip after 15.5 m, 3 m later at 32x (1.6 m a frame), and 9.5 m more
  (8.7 ln 3) leave a third of what the strip allows it, the rest for bends of 2°: 28 m.
- *Run-out.* A bend swings the tail out before it: 11.3 m behind the turntable and the 4.6 m the
  truck's tow lies behind its centre, 16 m. The timber train drawn through the tightest hall the
  proof admits, on 24 drives at 0.05 to 1.6 m a frame, keeps 0.25 m from its walls.

**In the game.** A dock's class is derived from its anchor when the lot is published and after a
load (`SimCore::derive_dock_classes`); nothing is saved. A truck and trailer is planned to a freight
gate, granted a dock and spawned in one only where a dock takes its class; anywhere else it uses
the truck's [kerb stop](#kerb-deliveries-and-the-dock-queue-park-36-as-built), and while one is in
the city the building's freight inspection line says so. Waiting places in a line for such a dock
are 26 m apart, body and 1 m, for whoever stands in it, on the way in and at the kerb
(`LinePlaces`); the way in holds as many as fit with 20 m of body behind the place. At a building
with docks of both classes the kerb line keeps its order: no truck passes a truck and trailer that
waits for its dock.

**Its own side of the road.** A truck and trailer never crosses a lane to a gate or a door, for its
trailer would lie across it long after the truck has left it. Its plans enter and leave a building
from the near lane only (`near_side`, `lifecycle.rs`), and one that still reaches a gate on the far
lane takes the way round of [`PARK-32`](#crossing-the-road-park-32-as-built) at once, never the gap. Where no road
leads to the near lane it is not dispatched; one already under way asks again every 30 s until its
leg times out.

**Cost.** For any other carrier one compare at a plan, a grant and a detach. O(1) a grant and a
place; a proof is an edit or load boundary. No allocation in a tick path.

**Limits.** Vehicles dispatched at the same moment from a building without a dock still start 9 m
apart at its kerb, so two trucks and trailers would overlap there. The yard moves the truck's point
along its path; the trailer is a matter of the drawing.

#### Kerb deliveries and the dock queue (`PARK-36`), as built

**Built** on branch `kerb-freight` (2026-11-22, round 2 on 2026-11-23: freight always driven,
the drive-through line on the way in, same-moment dispatches in the kerb line) from two of the
owner's reports: "the truck goes
through the front door" (a delivery to a building without a dock drove off the lane to the
pedestrian door, vanished inside, `TRANSIT_IN_BUILDING`, for the wait until its shipment's next
check, and reappeared at the door), and "the fallback was to deliver through the front door when
the bay is busy. We need to change this so that the truck will queue for the access, and remove
the fallback through the front door." No freight carrier enters a building any more.

**A building without a dock: the kerb stop.** The `PARK-34` drop-off manoeuvre, generalised for
the truck body: `kerb_stop_entrance(door, graph, inset)` is the door's own entrance with its
door point moved to `inset` inside the door side's kerb, on the door's road connection;
`DROP_OFF_KERB_INSET_M` 1.0 m for the drop-off car (half its 1.8 m body and 0.1 m),
`FREIGHT_KERB_INSET_M` 1.4 m for a truck (half the lot proof's 2.6 m truck body and the same
0.1 m). The truck's plan is a car's plan to the door (`plan_car_trip_between_entrances`, the plan
a truck leaving a dock already had); only its access path ends at the kerb stop instead of the
door, so it detaches, pulls over to the kerb at
driveway speed and stands there, `AtKerb` (`stand_at_kerb`, `ingress.rs`), drawn, out of the
lane buckets, facing along its lane (`access_phase_target`). Its stand starts its
`journey_start_time`. The shipment's `FreightCheck` takes a truck standing at its destination's
kerb stop as arrived (`shipment_carrier_progress_to_endpoint`), so delivery, settlement,
timeouts, refunds and the return leg are the ones a truck inside the building had. A carrier
leaving a building, at its dispatch or after its delivery, starts standing at that building's
kerb stop and pulls out (`apply_building_origin_freight_plan`, the egress step's kerb entrance);
a returning truck stands at its home's kerb stop, where its check finishes the shipment and
removes it.

- **Always driven.** Before round 2 a truck between two buildings without a dock was planned by
  the residents' door-to-door planner (`plan_building_origin_trip`), which chooses to walk when
  walking is quicker: on a short trip the carrier walked the sidewalk, was drawn as a pedestrian
  and stood at the kerb stop in the road. This is why a city of two dockless buildings 120 m apart
  showed no truck, and why the owner never saw a truck deliver to a small shop: the delivery
  happened, on foot. Freight now always takes the car plan, from a dock or a door alike. Every
  delivery between buildings close enough to walk changes, so the envelope records move (below).
- **The floor.** A truck stands at least `KERB_STAND_FLOOR_MINUTES` (2 game minutes) at a kerb
  stop before its check takes it as arrived, so every delivery is seen. No new timer: a
  `FreightCheck` that finds the truck standing for less is put off to the minute the floor ends
  (`SimCore::kerb_stand_floor_slot`, `trips.rs`), and the next check after a delivery is
  scheduled as before. The stand's start is the saved `journey_start_time` and the put-off
  check is a saved event, so nothing new is saved for it. A truck that arrives just after a
  check has been scheduled for later still waits for that check, up to the 8-minute check
  spacing, as before; only its wait is now visible.
- **Where it stands.** On the building's side of the road always: the stop is on the door's
  normal at the door side's kerb. A truck whose plan leaves the road from the far lane of a
  two-sided frontage (the four-point path) crosses the road to the stop, off the lane, as a
  drop-off car and every car to a door do; routing is unchanged and does not prefer the near
  lane. On a road without a parking lane the stop's 2.6 m body reaches 2.7 m in from the kerb,
  over most of a 3.5 m kerbside lane: following traffic does not see it (it is in no lane
  bucket) and drives through it, as through a standing drop-off car. On a road side with a
  parking lane the stop lies in that lane and may overlap a parked car (accepted for now, as for
  the drop-off; not solved).
- **Several at one stop.** Trucks dispatched from one building at the same moment start in a line
  along its kerb, the first at the kerb stop and each next one place (9 m) behind
  (`start_in_line_at_kerb`, `kerb_queue_entrance`), and each pulls out from where it stands, as a
  truck granted a dock leaves the line; nobody waits, so the dispatch's timing is unchanged. Only
  that moment's starts count (a short list of building and time, emptied by a load and never
  saved), so a truck dispatched a moment later while an earlier one still pulls out starts at the
  stop again; they meet at most at the lane point, where the attach hold lets one on at a time.
  Trucks delivering to one building without a dock at the same time still stand at the same stop,
  drawn over each other (not changed).
- **Older saves.** A truck a save holds inside a building without a dock (format 128 and older)
  is still taken as arrived there; its check delivers and it leaves from the kerb stop.

**A building with docks: the line before the gate** (round 3, 2026-11-23, the owner's
"solution A"). Rounds 1 and 2 put the line at the building's kerb stop by its door. The owner's
report: "the building is on the right side of the road and the driveway for the truck is at the
right end of the frontage. The truck drives to the beginning, the left end of the frontage, thus
passing the driveway to the building. So the truck has to go round the block for re-entry when
the way to the loading bay clears up." A door downstream of the gate put the line past the gate,
so a granted truck looped round the block to come back to it; a door upstream of it sent every
refused truck from the gate round the block to the kerb. In the 14-day yard runs every queued
truck drove about 600 m between its grant and its dock. The line now lies before the gate, and
the decision is taken where the truck reaches the line, never at the gate.

- **Where the line stands.** On the gate's own side of its road only (a truck reaching the gate on
  the far lane, where crossing is allowed, `PARK-32`, crosses only holding a dock: refused at the
  end of its own line on the far lane, it plans on to the gate from the gate's side, drives round
  and joins this line in the order it reaches it), against the near lane's travel from the gate's
  lane point: place `k` is the kerb beside the near lane `(k + 1)` × 9 m (`KERB_QUEUE_SPACING_M`,
  the 8 m body and 1 m) short of the lane point (`gate_line_d`, the place `kerb_stop_beside` its
  lane point, 1.4 m inside the kerb). The mouth keeps the first 9 m: the first truck's front
  stands 5 m short of the gate's lane point (9 m less half its body), so a gate up to 10 m wide
  stays clear and a truck turning in has room. A building has one arrival gate (its docks
  share it, `rebuild_freight_gate`), so it has one line; the grant keeps arrival order across its
  docks as before.
- **What bounds it.** The near lane's start, where the road leaves its junction: places stop half
  a body past it, and every further truck stands at the last place, drawn over the one there. The
  line may stand before the neighbouring lots' frontages, which is public kerb. Not checked, as
  the parking-lane overlap is not: another building's gate mouth or lot access in that stretch (no
  per-edge index of accesses exists; a scan of every gate per place is not worth it), a parked
  car in a parking lane there, and a gate within a place of its lane's start, whose line then
  stands across its own mouth. A waiting truck is in no lane bucket and off every yard route, so
  none of these blocks anything; they are drawn over each other.
- **The decision at the line's end.** A truck bound for a gate with no dock granted stops on its
  lane at the end of the line (`try_network_detach`, `network/detach.rs`): the place behind the
  trucks waiting there at the last commit, the first place when none waits, never past the
  gate's lane point, and never back from where its step began. It keeps its speed and stands
  `ready` for that tick's gate commit (`commit_freight_gate`, `yard.rs`), in agent order after
  the grants of the tick. A dock free (no holder, no line on its way in): it takes the dock,
  holds it (`held_dock`, phase `None` with the dock) and drives on along its lane, leaving the
  lane at the gate's lane point and turning in as any truck (the `PARK-31` gate turn unchanged);
  the commit there sends it into its dock. None free: the commit takes it off the lane where it
  stopped (`leave_lane_into_line`, the detach's writes), onto a drive-through way in with room
  (below) or into the line at the kerb, `AtKerb`, `ready`, stamped with the moment it reached the
  line (`journey_start_time`). The queue pass pulls it over to the kerb beside where it left the
  lane from the next tick. Its lane point, where it left the lane, is its `planned_detach_lane_d`,
  which the queue pass moves with it as the line moves up.
- **How many wait, for the movement pass.** The number waiting at a building is what the
  movement pass needs, and the movement pass runs before the commit. The commit keeps, at its
  end, the trucks standing in the lines by building (`keep_kerb_lines`, `ParkingWork::kerb_lines`,
  sorted (building, agent handle) pairs from the tick's queue list; scratch, never saved), and
  the movement pass counts a building's entries by binary search. Before each movement pass the
  list is checked against the rows (a truck removed or changed between ticks, by its check's
  timeout or a returning truck's finish, no longer counts), and a load or undo rebuilds it from
  the rows (`rebuild_parking_lists`), so a loaded city continues as the live one. A stop on the
  lane never outlives its tick: the same tick's commit resolves it, so no save holds one.
- **The grant, in arrival order.** The waiting trucks stand `ready`, so each is among the parking
  phase's candidates every tick. Before any gate commit of the tick, `grant_docks_at_kerbs`
  sorts this tick's waiting trucks by (building, stamp, agent) and gives each building's free
  docks to its trucks in that order. A truck in the line granted a dock turns `PullIn` holding it
  and pulls forward from where it stands, with no plan: it heads for the gate's road connection
  (the pull-in's second point, as a walker leaving a car heads for its way,
  `step_out_along_local_access_path`) and follows the dock's route from there. It never passes
  its gate and never drives round the block: the drive from the first place is the 9 m to the
  gate and the dock's route. A truck that reaches the line's end while others wait finds the
  freed docks granted already and joins the line behind them.
- **Moving up.** Each tick the queue pass puts each building's waiting trucks in arrival order
  and moves each at driveway speed towards its place, forward only: one that stopped past its
  place (two arrivals in one tick, or a truck that joined the road within the line) waits there,
  drawn over the truck behind it, until the line moves up to it. No slot is stored: the place is
  the truck's rank among the trucks of the line, and its position is saved. A truck moves up only
  as far as a body and 1 m (9 m, `KERB_QUEUE_SPACING_M`) behind the truck ahead of it: along the
  lane behind the one before it in the line, which has moved already that tick, and in a straight
  line from any truck pulling into one of the building's docks, the one that has just left the
  line for the gate (or one turning in from the lane); short of that it stands where it is
  (`clear_of_pull_ins`, `yard.rs`; the hold the ways in and the leaving lines of `PARK-32` use).
  Before this (follow-up of 2026-11-24) the next truck started at once and was drawn over the
  leaving one for about a second. A pull-in always ends in its bay, so the hold always ends. The
  hold does not resolve a truck that stopped past its place: it cannot move back, so it stays
  drawn over the truck behind it as before; resolving it would need the second arrival of a tick
  to know the first's stop (new state), so it is left as it is.
- **Older saves.** A truck a format 129 save left at the door's kerb stop past the gate, or
  across the road, is not in the line (it left the gate's near lane past the gate's lane point,
  or another lane): it stays where it stands, keeps its rank in the grant order, and granted a
  dock drives to the gate as round 1 planned it (`drive_from_kerb_to_gate`, round the block once
  at most; with no road there it pulls in from where it stands). One a save left at the door's
  kerb stop before the gate is in the line and moves up to its place, forward. One a save holds
  on its way from the gate to the door's kerb stop (`ToKerb`) arrives there as before and is
  then one of these. No format change.
- **Drive-through yards: the line on the way in** (round 2, the owner's rule "trucks could queue
  at the drive-through; if the truck reverses in or out, then at the kerb side"). A dock with a
  way out to its own exit gate, entered nose first (`PARK-21`; not one a truck backs into,
  `PARK-23`), has a line on its way in. A truck the commit at the line's end finds every dock held
  for, while no truck of the building waits at the kerb or was sent there this tick, takes the
  first such dock in anchor order whose way in holds one more truck: it leaves the lane where it
  stopped (round 3: the first place before the gate, since nobody waits at the kerb) and stands
  there as `AtKerb` naming that dock in `destination` (the row's existing field; not held, so the
  holder rule is untouched), `ready`, stamped with the time it reached the line like a truck in
  the kerb line. From the next tick the queue pass moves it at the yard speed along the dock's own
  pull-in polyline from that lane point (`maneuver_path`: on along the kerb to the gate, then the
  proven way in) to its place: place `k` of the line is `k`
  × 9 m back from the stop, so the first stands 1 m behind the truck in the bay; it never comes
  nearer than a body and 1 m behind the truck just ahead of it, the one before it in the line or
  the one pulling into the bay (it holds short while that one is still on its way up). Capacity is
  what the way in holds: a place fits while half a body behind it is still on the way in, short of
  the gate's road connection (`floor((L - 4) / 9)` places for a way in `L` metres long; 1 for a
  20 m way in, 4 for the kuopio coal mine's). With the way in full, or a dock that is backed out
  of, the truck joins the kerb line where it stopped. A truck on the way in waits for its own dock
  only: when the dock is free (its holder's pull-out has reached the exit's lane point), the grant
  gives it to the first truck of its line, which turns `PullIn` holding it and drives on into the
  bay from where it stands, on the same polyline. A truck at the kerb never takes a dock with a
  line on its way in, so it cannot drive through the waiting trucks. No new state, no new phase,
  no save format change; the line is the trucks' ranks, its places their positions.
- **Several docks of both kinds.** Per dock by the same rule: a drive-through dock with room takes
  the arrival, anchor order first; reversing docks keep the kerb line. The grant goes by arrival
  across both waiting places with one restriction the geometry forces: a truck on a way in waits
  for that dock (it cannot back out to another), and the kerb line takes any free dock without a
  line. A truck joins a way in only while nobody of the building waits at the kerb, so every truck
  on a way in reached the line before every truck at the kerb; a truck
  at the kerb can be granted a reversing dock while earlier trucks wait on a way in for theirs.
- **Leaving the middle of the line.** A truck on a way in whose shipment's leg times out is removed
  where it stands by its check (expired, the buyer refunded), as a truck waiting at the kerb or
  standing in a bay is; it does not drive out. The trucks behind it move up into its place. A
  returning truck waiting on its home's way in counts as home and is removed the same way. A
  truck whose dock an asset edit retires while it waits joins the kerb line (driven straight to
  its place; rare). A gate that goes ends its yard trip: it goes back to the gate's lane point and
  on to the kerb stop as a truck without a yard (`return_to_lane`).
- **Starvation and deadlock.** A dock is released by the truck that holds it when its pull-out
  reaches its gate's lane point, or by its removal (`PARK-20`'s holder rule); nothing a waiting
  truck does can stop that. On a drive-through way in the waiting trucks stand behind the bay and
  the truck in it leaves forward by the other gate, so none of them is on its way out; the grant
  to the first of the line needs no plan and cannot fail; a truck behind waits only on the truck
  ahead of it, which waits only on the dock, which waits only on the truck leaving by the exit: a
  chain, never a cycle. A timeout removes a truck from the middle without anyone moving for it.
  A truck waiting at the kerb stands out of every lane bucket and off the yard's route: the
  leaving truck's way out (its route reversed to the gate's lane point for a stage A dock, or the
  exit for a drive-through) and its attach hold read only the lane buckets, so the waiting truck
  cannot block it (round 3: the line keeps the mouth's 9 m clear; a truck that stopped past its
  place may stand nearer, drawn over the trucks turning in and out for the seconds they pass). A
  truck stopped on the lane at the line's end stands for one tick only, its commit taking it off
  the lane or on to the gate the same tick. A granted truck pulls in only once the dock is free,
  so it never meets the truck it waited for in the yard. The wait is bounded by the shipment's leg timeout (`max(6, 4 × eta + 2)` hours): the
  check that finds it overdue expires the shipment, refunds the buyer and removes the truck at
  the kerb, as for any truck; a returning truck waiting at its own home's kerb stop counts as
  home and is removed by its check.
- **The window, closed** (round 3). Rounds 1 and 2 decided at the gate and sent a refused truck
  on to the kerb stop, a drive of up to a minute during which it was in no order: a dock freed
  then went to the next truck to reach the gate, which could also join a way in ahead of it. The
  decision is now taken where the truck reaches the line and the refused truck stands in the line
  from that tick (`AtKerb`, in the queue list), so the next grant already sees it: no truck is
  ever on its way into the line. Trucks reaching the line's end in the same tick are decided in
  agent order, as two trucks at a gate always were.
- **Convoys at a drive-through gate.** Trucks reaching the line faster than the way in's line
  moves up (the yard speed is 3 m/s) stand where they left the lane, the first place before the
  gate, off the lane buckets, until the truck ahead is a body and 1 m in; several arriving within
  a few seconds are drawn over each other there for those seconds.

**State and saves.** `ParkingTripPhase` gains `ToKerb` (format 128's `GateToDoor`, loaded by a
serde alias) and `AtKerb`; the row stays 56 bytes. A truck waiting on a drive-through way in is
`AtKerb` with the dock in `destination` (round 2: the row's existing field, saved as before).
Save format 129 (`PRE_KERB_FREIGHT_SAVE_VERSION` 128 loads as 129 does): a 128 reader cannot read `AtKerb`. A format 128 truck in `GateToDoor`
loads as `ToKerb`: on its access path from the gate it is taken to the kerb stop and waits there.
Load validation accepts an `AtKerb` row, which holds no car and no place. Round 3 adds no saved
field: a truck in the line before the gate is an `AtKerb` row whose lane point is where it waits.

**Recovery.** A freight carrier never enters a building on a failure either: one whose ingress
plan a road edit dropped goes back onto its lane at the lane point and plans again (`return_to_lane`,
the invalid-ingress path), instead of arriving inside. The edit drops the lane point with the plan,
so the truck takes the near lane beside where it stands, waits there for a gap as at any attach and
plans from there (`PARK-57`, `near_lane_beside`; O(lane points), only for a truck without its lane
point). Where the edit splits the road between the lot's middle and its door, the door's lane is the
other half's and ends short of the truck, which then joins at that end: 38 m back at the
test's 70 m wide lot. Where that lane is gone too, it is left without a place on the road and the
watchdog moves it to a border node after three failed plans; without a border it stands. A carrier
the watchdog sends to a border with a yard trip goes back to its gate with a plain yard trip (a granted dock is given up). The
egress step's dropped-plan path (a road edit under a truck pulling out of a kerb stop) still puts
it inside the building it was leaving, as before; not changed.

**Cost.** Ingress and egress: one test of the carrier's shipment id and the row's phase per
access step, and the kerb stop's O(edge points) construction per step of a truck on its access
path (as the drop-off). The parking phase: one emptiness test in a city without docks; with docks
O(C + W log W + W × (docks of one building × W + way points) + G × Q) per tick for C candidates,
W waiting trucks and G grants, the list reused; a truck on a way in costs one pull-in polyline
(O(way points), on the stack) per tick, and the gate commit one per drive-through dock. A dispatch
from a building without a dock: one pass over that moment's kerb starts. The check: one row read
for the floor. No per-tick allocation. Round 3: the movement pass reads the trip row of a car on
its planned detach lane (before, only at its detach), and for a truck bound for a gate counts its
building's waiting trucks in the kept list, O(log W); the queue pass finds each building's gate
line once per tick (its gate entrance, O(lanes on the gate's edge + lane points)) and each kerb
truck's place beside its lane point (O(edge points)) and its hold behind the trucks pulling
into the building's docks (O(docks of the building)); the kept list costs O(W log W) at the
commit's end and O(W) before the movement pass, its storage reused; a load rebuilds it in the
existing O(agents) pass. A city without docks keeps an empty list.

**Liveness runs** (the ignored 14-day producer-town runs of `PARK-20` and `PARK-21`,
`scenario/freight_yard_cases.rs`, release `$TEST_BINARY` of the branch, 2026-11-23; the same
counts from the branch's test-profile binary). With docks on all six loading-bay assets: 163
deliveries in a dock, 0 at a dock building outside its docks, 156 to a border, 0 failed, expired
or vanished; 2 trucks queued at a kerb stop, both later granted a dock, waiting 98 and 58 game
minutes from the gate to the grant (mean 78; the wait includes the drives from the gate to the kerb
and back). With drive-through docks: 153 in a dock (13 driven through), 0 outside, 150 to a
border, 0 failed, expired or vanished; 5 queued, all granted, longest wait 100, mean 61 game
minutes. The car-gate controls deliver at kerb stops (152 each), 0 failed. Before this round the
run counted a truck as delivered in its dock only when a frame caught it standing there; a frame
of the fastest speed can hold the end of the pull-in, the stand and the delivering check, so 16
and 17 dock deliveries were counted as door deliveries (each was seen pulling in, then returning);
it now counts a truck seen pulling into a dock. A2's and B's "10 at the door after a refusal" may
have held such deliveries too.

**Records** (2026-11-23, `sim02_gate.py envelope determinism`, release `$TEST_BINARY` of the
branch at `RAYON_NUM_THREADS=6`, against `dev` `180f28bcc`'s records): PASS; the determinism
record is equal to `dev`'s. Every envelope record moves from the first recorded day (day 4), in
all four cities: the test cities have no dock, so every delivery is now a kerb delivery, and a
truck now stands at least 2 game minutes before its check delivers (before, the first check after
it went inside delivered), and its access path is the kerb stop's, so deliveries land minutes later and the hourly freight
and stock decisions after them diverge. Day 4 deliveries: 420 to 360 (10k), 798 to 745 (30k), 355
to 303 and 672 to 628 (fiscal stress). Over the 14 recorded days, freight deliveries a day: 10k
1,422.9 to 1,432.2, 30k 3,917.6 to 3,914.0, fiscal stress 10k 73.5 to 69.4 and 30k 242.6 to 247.1;
households with an out-of-stock store, mean of the days: 568 to 563, 1,229 to 1,244, 4,400 to
4,398, 11,632 to 11,631. Nothing is lost: households plus vacant homes are equal in all four (6,066
and 15,750), no unhoused household at the end, 0 trip failures on every day. One band note: fiscal
stress 10k's final employment rate 0.0160 outside [0.0119, 0.0152] (base 0.0140), a 14-day-end
value of a diverged city. Expired and refunded shipments are not part of the envelope records;
the liveness runs above had none. The `TRAFFIC-38` flow check (30k, 15 fresh days, 8 workers,
32×, days 7 to 18, mean (max) of day ends, branch against `dev`'s release binary): still flows, no
vehicle stationary a whole day, no wait-for cycle; trucks stationary over 4 hours 54 (406)
against 53 (404), over 12 hours 6 (49) against 5 (40); full lanes 18 (53) against 16 (57);
zero-throughput lane-hours 104 (594) against 89 (340); cars over 4 hours 0 (1) against 0 (0). The
check's freight trips read 4,321 a day against 5,893, 363 s mean against 267 s: it times a
carrier from the frame it leaves a building to the frame it is gone, and a truck no longer goes
inside at its destination, so an out-and-back delivery is one trip now where it was two. At 10k
the branch alone (no `dev` run beside it this round): no vehicle stationary a day, no cycle,
trucks over 4 hours 22 (255), over 12 hours 0, full lanes 2 (9), zero-throughput lane-hours 1 (9);
`PARK-34`'s 10k record read trucks over 4 hours 17 (193), full lanes 4 (20).

**Round 2 checks** (2026-11-23, release `$TEST_BINARY` of the branch, `RAYON_NUM_THREADS=6`).
The liveness runs again: with docks 163 in a dock, 0 outside, 156 to a border, 0 failed, expired
or vanished, 2 queued at a kerb stop (both granted; longest wait 98, mean 78 game minutes, as in
round 1). With drive-through docks: 163 in a dock (13 driven through), 0 outside, 156 to a border,
0 failed, expired or vanished; 3 queued, 1 of them on a way in, all granted, longest wait 98, mean
52 game minutes. Controls (car gates): 149 kerb deliveries each (152 in round 1: short trips now
drive), 0 failed. `sim02_gate.py envelope determinism` against round 1's records: PASS with no
band note; the determinism record is equal; every envelope record moves from day 4 in all four
cities (short deliveries drive instead of walking, and same-moment dispatches start apart). Over
the 14 days, against round 1: freight deliveries a day 10k 1,432.2 to 1,427.8, 30k 3,914.0 to
3,919.0, fiscal stress 10k 69.4 to 69.3 and 30k 247.1 to 247.4; households with an out-of-stock
store, mean of the days, 563 to 569, 1,244 to 1,235, 4,398 to 4,398, 11,631 to 11,632; households
plus vacant homes equal (6,066 and 15,750), no unhoused household, 0 trip failures. Fiscal stress
10k's final employment rate reads 0.0155 (round 1 0.0160, `dev` 0.0140); round 1's band note on it
was a 14-day-end value of a diverged city (the metric is the one earlier rounds' notes name most
often; `dev`'s own run at its own baseline has no note), and round 1's re-recorded baseline is the
band this round is inside. The baseline is re-recorded again from this round's binary.

**Round 3 checks** (2026-11-23, the line before the gate; release `$TEST_BINARY` of the branch,
`RAYON_NUM_THREADS=6`). `sim02_gate.py envelope determinism`: PASS, and every record, the
determinism record included, equal to `dev`'s own run: the four test cities have no dock, so no
truck stops at a line. The 14-day yard runs, before (`dev` with the runs' new measure, the sum of
a queued truck's moves between frames from its grant to its dock) and after: with docks, 163 in a
dock before and 171 after, 0 outside docks, 0 failed, expired or vanished both; queued 2 before,
1 after; the drive from grant to dock 599 m before (both trucks: round the block), 18 m after.
With drive-through docks: 163 (13 driven through) before, 162 (13) after, 0 failed, expired or
vanished; queued 3 (1 on a way in) before, 2 (1) after; drive from grant to dock longest 599 m
and mean 404 m before, 18 m and 17 m after. The longest queue wait the runs print (stamp to pull-in, the
figure rounds 1 and 2 report) falls from 98 to 3.2, the loops having been most of it. Controls (car gates) 149 kerb
deliveries, 0 failed. The runs diverge after the first queued truck, so their other counts
differ by a few deliveries.

**Hold while moving up: checks** (follow-up, 2026-11-24, release `$TEST_BINARY` of the branch
against `dev` `59c8b0494`'s). `sim02_gate.py envelope determinism` (`RAYON_NUM_THREADS=6`):
PASS, every record equal to `dev`'s (the test cities have no dock). The 14-day yard runs equal
`dev`'s count for count: with docks 153 in a dock, 0 outside, 0 failed, expired or vanished, 8
queued and granted, printed queue wait longest 11.7 and mean 5.5, drive from grant to dock longest 32 m;
drive-through 154 in a dock (13 driven through), 0 failed, expired or vanished, 9 queued (1 on a
way in), wait longest 19.2 and mean 8.4; controls 155 kerb deliveries. In these runs no line held
two trucks when a dock was granted, so the hold never acted. Tests: three trucks in a line keep
9 m between every two while the line moves up and take the dock in arrival order (without the
hold two of them came within 8.5 m); a save while the line moves up continues equally. Stills
of the gate queue round's owner example (rendered with the branch's library) show the next
truck holding its place while the granted one turns in, then moving up behind it.

**Owner's choices.**

1. The floor: 2 game minutes (`KERB_STAND_FLOOR_MINUTES`).
2. Where a queued truck waits: since round 3 (the owner's "solution A", 2026-11-23) in a line at
   the kerb before the freight gate, the first place 9 m short of the gate's lane point (its front
   5 m short), the next ones 9 m apart against the traffic, moving up forward as the first leaves;
   past the near lane's start they stand at the last place. Rounds 1 and 2 put it at the door's
   kerb stop (owner's decision 2026-11-22). Open: the 9 m kept for the mouth; another lot's
   access within the line is not avoided. Moving up holds 9 m behind the truck ahead (follow-up
   2026-11-24); a truck that stopped past its place still stands over the one behind it.
3. Drive-through yards: queue on the yard's way in (owner's rule 2026-11-22), built in round 2:
   9 m per place (the kerb line's spacing), holding short of the truck ahead; a timed-out truck is
   removed where it stands; the kerb line takes the rest. Convoys stand at the first place before
   the gate for the seconds the line needs to move up.
4. The truck's inset: 1.4 m, the body half-width plus 0.1 m; the stop lies over most of the
   kerbside lane where there is no parking lane.

#### Stage C: waiting (`PARK-22`)

Since `PARK-36` a truck refused a dock waits at the kerb before the building's freight gate, in
arrival order, and never goes to the door ([the dock queue](#kerb-deliveries-and-the-dock-queue-park-36-as-built)).
The plan below is kept for its authored waiting positions; its bounded wait and its door are
superseded.

**Behaviour.** A `loading_bay` anchor with `role = "waiting"` is a waiting position, proven like
a dock. A carrier refused a dock takes the first free waiting position and stands there. A
released dock goes to the waiting carrier with the oldest claim, on that building's release
event. A carrier that has waited 10 authored minutes (a tuning value) drives to the door from
where it stands and delivers there. With no free waiting position it goes to the door at once.
A2 and B have no release event: a dock is free as soon as its truck's trip stops naming it, with
no parking write (the holder rule), at the lane point where its pull-out ends, which for a
drive-through is the exit's. C's hand-over therefore needs one: the egress step that ends a
pull-out would note the building for the ordered phase, which hands the dock to its oldest
waiting claim. A dock's departure in B is its own (`dock_departure`) and a retired row may leave
by another gate than the building's (`FreightGate::elsewhere`); a waiting position takes no part
in either, but C's hand-over must not grant a retired row.

**The guard against starvation** is that bound: a delivery is late by at most the wait, and
never waits on another truck's progress beyond it. A building without waiting positions behaves
as in Stage B. The wait is a saved timing-wheel event (`TripEvent::ParkingRetry`), not a
countdown. Stage C also releases a dock when its truck has left the bay, for docks whose in- and
out-routes' swept shapes are disjoint (proven at validation), so a drive-through serves the next
truck sooner. As built in B a drive-through truck holds its dock along its whole way out (the
coal mine's 69 m), so this early release is where C gains most; it needs a release point on the
way out, found from the position as the leg is (B stores no progress), and the proof of the
disjoint sweeps, which B's corridors give per leg.

**Complexity.** One event per waiting carrier; the hand-over is O(waiting positions of one
building) in the ordered phase; nothing per tick.

#### Tests

In the repository's styles: unit tests beside the code, Godot tests only for what scripts show.

| Stage | Tests |
| --- | --- |
| A1 | `validation.rs`: the car table reproduces every existing test's result; a straight freight route needs no envelope; a bend over 15° needs the 8.45 m square and names it; a 3.9 m gate is refused. `yard_hedge.rs` or the site derivation: a through passage splits a rectangle in two and the eaves margin clears the mouth; a low passage cuts for cars only. `parking/tests`: a dock is in no chunk list, no candidate list and no supply count; `replace_source` keeps an unmoved dock; save and load round-trip a dock; an older save derives the same rows as a fresh validation. A pack test: no asset of the test and bundled packs publishes a dock. The editor payload: the road-to-Driveway rejection matches the placed one (`PARK-18`); an asset without a gate exports. One Godot asset-editor test: the Passage object and the loading bay issue list |
| A2 (built) | `economy/agents/tests/freight_yards.rs` on a minimal graph (no gameplay constructor): arrive, stand, deliver, pull out; two carriers and one dock, the second delivers at the door, at 1 and 8 workers with equal products; a refusal meeting a pull-out at 1 and 8 workers; spawn in a dock at dispatch and back to it; a pull-out whose plan goes stands and plans again; one with no way out waits on the retry wheel, reported once, never moved; a stale pull-in ends in its bay; removal frees the dock in every holding phase; the leg timeout ends a wait; the quote of a dock building equals its quote without the dock. `nodes/sim/core/tests/parking/docks.rs`: save and reload at every phase; a dock retired under each holding phase; a dock moved and revalidated under a standing truck; a gate that goes under a truck on the road; a save that loads after an edit retired its dock; bulldozing with a truck standing or backing out. The ignored 14-day liveness run (`scenario/freight_yard_cases.rs`) and the still fixture (`write_the_freight_yard_still_save`) |
| B (built) | `parking/validation/route/tests.rs`: a half circle out to the exit proves and names both gates; a sharp bend needs its envelope and says where; a self-touching or askew way is refused; every dock arrives and leaves by the first dock's gates. `editor/tests.rs`: the arc helper lays 13 chords for a half circle that proves with no envelope, a way in's arc starts at the arrival gate, a sharp first leg is rejected on its leg; every arc bends under 15°. `nodes/sim/core/tests/parking/docks/drive_through.rs`: a truck faces its travel and leaves by the exit; save and reload at every phase; an edit removing the exit or the dock, and an exit moved, under a truck in each phase; a revalidation keeps the row; the inspector's dock lines. `docks.rs`: a stage A row whose route changes under a truck in each phase. `agents/tests/freight_yards/drive_through.rs`: recovery on the way out and in, no road from the exit, removal. `model_draft/tests.rs`: the sidecar reader takes or refuses `passages`, the draft declares them, the stale report compares them. Godot `asset_passage_test`: the route panel and the `route` command, one undo step each. The ignored 14-day run `drive_through_yards_keep_deliveries_alive_for_14_days` |
| C | A waiting carrier takes the released dock in claim order; the bound sends it to the door; save and reload while waiting |

The populated-city locality check applies to A1 only (a lot's dock validation must follow the
lot, not the city) and is `benchmark_parking_locality` with its lots unchanged; the dock pass
visits no fixture building.

#### Performance acceptance

The 30k city is the acceptance; no 100k and no 1M measurement. Levels and rows are those of
[the session runner](simulation.md#timing-levels-and-the-session-runner-perf-19).

| Stage | Level | Rows that can move | Acceptance |
| --- | --- | --- | --- |
| A1 | F by the path rule (`simulation/parking`, `simulation/buildings`), though the work is edit and load | `load_s`; the K22 30k edit rows; `benchmark_parking_locality` | No row beyond the runner's tolerance against the control; locality flat from 0 to 100k background buildings as before; the car bays and rejections of the fixtures equal the control's (hash recorded before the change) |
| A2 | F | `PERF-06` access ingress and egress; `PERF-07` 30k 32× agent and snapshot components; the 30k 1× day | `PERF-06` work counts identical and no median above the control's third quartile; `PERF-07` within tolerance, `PERF-17` the known exception; the determinism gate's records identical |
| B | F | `PERF-06` access ingress and egress, since every access step takes the slice path | As A2 |
| C | F | The parking phase's candidate counts | As A2; candidate counts identical in the fixtures |
| Each landing | L | The 30k acceptance, K22, the economy contract `--diff` | The landing rule |

**A1, measured** (2026-11-21 00:30-00:38, one session, one boot; level F by the path rule).
Control: release test binary of `dev` `2c8b47bdd` (SHA-256 `8ce2996c5fdaf62e`); branch:
`freight-yards-a1` at `8e8f93b59` (`e369a4ebd2141286`). Pinned to the eight performance cores,
eight workers, no Godot, no build, nothing else heavy running:

```bash
./run.sh --timing --level F --control "$CONTROL_TEST_BINARY" --branch "$TEST_BINARY" \
    --branch-cache "$ARTIFACTS/snapshots-park19" --base dev --k22 \
    --bench 'nodes::sim::core::populated_city::commit_locality::benchmark_parking_locality;METRUM_LOCALITY_TIERS=0,1000,10000,100000' \
    --artifacts "$ARTIFACTS"
```

The branch needs its own snapshot cache: the economy snapshots are keyed by the fixture revision,
not `SAVE_VERSION`, so a format 123 binary and a format 122 one share a file name and the runner
refused the first attempt in its prepare check.

| Row | Control | Branch | Reading |
| --- | --- | --- | --- |
| 30k 32×, C B B C: mean / p99 / p99.9 / worst unpreempted, ms | 4.234 / 6.344 / 8.734 / 8.474 | 4.253 / 6.374 / 7.786 / 8.197 | level (p99.9 "better", noise); every run a known `PERF-17` exception |
| 30k 1×, one day a side: mean / p99 / p99.9 / worst unpreempted, ms | 2.069 / 3.265 / 3.677 / 4.911 | 2.090 / 3.289 / 3.658 / 5.099 | level; `PERF-07` passes on both |
| `load_s` (30k 32× and 1× loads) | 2.299, 2.302 | 2.283, 2.286 | level |
| K22 30k: click-to-ack / commit, ms | 6.74 / 6.70 | 6.63 / 6.60 | level |
| `benchmark_parking_locality`, three runs a side: per lot, ms, at 0 / 1k / 10k / 100k background | 0.273 / 0.276 / 0.279 / 0.281 | 0.270 / 0.273 / 0.277 / 0.279 | flat with the city, level; products identical, 72 places and 1,656 candidate entries at every tier |
| same: site publication, ms | 1.279 / 1.279 / 1.335 / 1.373 | 1.257 / 1.269 / 1.295 / 1.470 | level within the runs' spread (+7% at 100k, three runs) |

No row is beyond the runner's tolerance; the fixtures' car products equal the control's (the
recorded digest), and the `SIM-02` envelope and determinism records are byte-equal to `dev`'s
(`tools/sim02_gate.py envelope determinism`, six workers, branch rerun 2026-11-21 against the
control's records of 2026-11-20 from the same binary).

**A2, measured** (2026-11-21 02:54-03:06, one session, one boot, level F by the path rule).
Control: release test binary of `dev` `b5af1f1b1` (SHA-256 `d98ec5d95527de2e`); branch:
`freight-yards-a2` at `8e4119f7d` (`7d88c2fe6cfb1f6a`). Pinned to the eight performance cores,
eight workers, no Godot, no build, nothing else heavy running. Both binaries write format 123; their
economy snapshot keys differ (the branch's fixture revision moved with its new scenario module), so
each prepared its own files in one cache directory before the locks:

```bash
./run.sh --timing --level F --control "$CONTROL_TEST_BINARY" --branch "$TEST_BINARY" \
    --control-cache "$ARTIFACTS/snapshots-park19" --branch-cache "$ARTIFACTS/snapshots-park19" \
    --base dev --k22 --artifacts "$ARTIFACTS"
```

| Row | Control | Branch | Reading |
| --- | --- | --- | --- |
| 30k 32×, C B B C: mean / p99 / p99.9 / worst unpreempted, ms | 4.275 / 6.313 / 7.623 / 8.953 | 4.265 / 6.365 / 7.244 / 8.504 | level on every metric and component (agent +0.9 %, snapshot -1.1 %, slot -1.0 %, tolerance 2.5 %); every run a known `PERF-17` exception |
| 30k 1×, one day a side: mean / p99 / p99.9 / worst unpreempted, ms | 2.090 / 3.323 / 3.782 / 4.891 | 2.098 / 3.327 / 3.724 / 5.171 | level (agent +1.2 % of 3.5 %); `PERF-07` passes on both |
| `load_s` (30k 32× and 1×) | 2.289, 2.297 | 2.305, 2.315 | level |
| K22 30k: click-to-ack / commit, ms | 6.47 / 6.44 | 6.62 / 6.58 | one run a side, within run-to-run spread |

`PERF-06` (`benchmark_agent_tick_contract`, eight workers, the same cores, run straight after the
session under the timing lock, eleven alternated runs a side; the runner has no reader for its
`PERF_AGENT` lines): the work counts are identical on every run, and the branch's median is inside
the control's interquartile range on all six rows.

| Mode, tier | Control median (Q1-Q3), ms | Branch median, ms |
| --- | --- | --- |
| network 10k / 30k | 0.761 (0.575-0.993) / 0.837 (0.679-1.749) | 0.406 / 0.810 |
| access egress 10k / 30k | 0.772 (0.587-1.312) / 2.404 (1.526-3.546) | 0.847 / 1.811 |
| access ingress 10k / 30k | 0.302 (0.253-0.457) / 0.542 (0.448-0.784) | 0.282 / 0.611 |

The single-tick samples spread widely (one timed tick per run); they show no regression, not a
speedup. The plan's A2 acceptance holds: `PERF-06` work counts identical and medians within the
control's quartiles, `PERF-07` within tolerance with `PERF-17` the known exception, and the
determinism gate's records identical (`tools/sim02_gate.py envelope determinism`, six workers,
`8e4119f7d` against the control's records of the same `dev` binary).

**A2, landing session at level L** (2026-11-21 03:07-03:16, the same boot as "A2, measured",
same binaries: control `dev` `b5af1f1b1` `d98ec5d95527de2e`, branch `8e4119f7d` `7d88c2fe6cfb1f6a`,
eight performance cores, eight workers, nothing else running; no build during the session).

```bash
./run.sh --timing --level L --control "$CONTROL_TEST_BINARY" --branch "$TEST_BINARY" \
    --control-cache "$ARTIFACTS/snapshots-park19" --branch-cache "$ARTIFACTS/snapshots-park19" \
    --base dev --artifacts "$ARTIFACTS"
```

Reused by the runner's rules: the control's 30k 1× day and its K22 row, from the level F session
of this boot (the calibration on the first control 32× run passed: +0.3 % mean, +1.3 % p99,
-5.2 % p99.9). Measured fresh: 30k 32× C B B C, the branch's two 1× days, the branch's K22 row and
the branch's economy contract (`--diff dev`, full days). The control's contract row is cache-only
at L and had no cached row, so the runner skipped it; the control's contract was then run once
outside the timed phase (same cores and lock, untimed use) for its work counts.

| Row | Control | Branch | Acceptance | Reading |
| --- | --- | --- | --- | --- |
| 30k 32×, C B B C: mean / p99 / p99.9 / worst unpreempted, ms | 4.279 / 6.376 / 7.248 / 8.125 | 4.267 / 6.371 / 7.613 / 8.550 | `PERF-07`, `PERF-17` the known exception | level on every metric and component; branch runs both the known `PERF-17` exception, control one pass and one exception |
| 30k 1×, control one day (reused), branch two: mean / p99 / p99.9 / worst unpreempted, ms | 2.090 / 3.323 / 3.782 / 4.891 | 2.074 / 3.288 / 3.715 / 4.965 | `PERF-07` | passes on every day (branch 5.16 and 4.77 ms worst unpreempted, p99.9 3.72 and 3.71); level |
| `load_s` (30k 32× and 1×) | 2.299, 2.297 | 2.300, 2.305 | | level |
| K22 30k: click-to-ack / commit, ms | 6.47 / 6.44 (reused) | 7.27 / 7.24 | | one run a side; the branch's level F run was 6.62 / 6.58 |
| Economy contract, hour means: baseline 10k / 30k, fiscal 10k / 30k, ms | 0.92 / 3.19 / 6.30 / 13.87 (untimed reference) | 0.94 / 3.18 / 6.36 / 13.90 | the contract's limits | level; no time limit fails |
| Economy contract, work-count limits | the same five fail | baseline `buyer_sites_built` 10 -> 48, `staffing_trials` 41,070 -> 176,857, `supplier_searches` 12,996 -> 65,998, `supplier_routes` 218,285 -> 1,177,406, `job_search_keys` 0 -> 988 (limit 3.28×) | | pre-existing: the control's counts are identical; these are the four parked scaling limits and the `staffing_trials` measurement effect the user accepted on 2026-11-09 ([economy](economy.md#performance-contract-perf-01perf-05)) |

Every other work count of the contract is identical between control and branch except
`cch_point_searches`, which differs by a few in either direction (63,587 against 63,593 at 10k)
and differs the same way between two runs of the branch binary: it depends on the worker
schedule and is no regression. The absolute acceptances measured here (the 30k acceptance and the
economy contract) also cover stage A1 (`PARK-19`), which landed on its level F rows only: the
branch contains A1's code, and so does the control, whose rows equal the branch's. No row misses
beyond the known exceptions above, all pre-existing on `dev` before A1 (`PERF-17` accepted
2026-11-07; the contract's five limits recorded before A1).

**B, landing session at level L** (2026-11-21 05:30-05:41, one session; nothing else heavy
running; no build during it). Control: release test binary of `dev` `120565121` (SHA-256
`4e44b9d78f02da05`, format 123); branch: `freight-yards-b` at `d2782d3f8` (`8446ecbd5f9afb74`,
format 124; the docs commits after it change no code). Pinned to the eight performance cores,
eight workers. The economy snapshots are keyed by the fixture revision, not `SAVE_VERSION`, so the
branch prepared its own cache, as A1's did; the control used A2's:

```bash
./run.sh --timing --level L --control "$CONTROL_TEST_BINARY" --branch "$TEST_BINARY" \
    --control-cache "$ARTIFACTS/snapshots-park19" --branch-cache "$ARTIFACTS/snapshots-park21" \
    --base dev --artifacts "$ARTIFACTS"
```

The control binary had no cached rows in this boot, so its 1× day was timed (the runner's rule)
and its K22 and contract rows, cache-only at L, were skipped. Measured fresh in the session: 30k
32× C B B C, the control's 1× day, the branch's two 1× days, the branch's K22 row and the branch's
economy contract (`--diff dev`, full days). After the session, outside the timed phase, on the same
cores under the timing lock: the K22 rows again by the runner (`--rerun k22-1-ctl,k22-2-br`, the
control refused as its commit city was not prepared), so the K22 test alternated by hand, control
and branch C C B B C B C (the first control run made the control's commit city and is not
counted), and the control's contract once for its work counts, as for A2.

| Row | Control | Branch | Acceptance | Reading |
| --- | --- | --- | --- | --- |
| 30k 32×, C B B C: mean / p99 / p99.9 / worst unpreempted, ms | 4.275 / 6.403 / 7.632 / 8.583 | 4.287 / 6.386 / 7.540 / 8.505 | `PERF-07`, `PERF-17` the known exception | level on every metric and component (agent +0.0 %, snapshot +0.1 %, slot +0.9 % of 2.5 %); all four runs the known `PERF-17` exception |
| 30k 1×, control one day, branch two: mean / p99 / p99.9 / worst unpreempted, ms | 2.094 / 3.296 / 3.728 / 5.124 | 2.072 / 3.276 / 3.644 / 5.136 | `PERF-07` | passes on every day (branch 4.99 and 5.28 ms worst unpreempted, p99.9 3.64 and 3.65); level on every metric and component |
| `load_s` (30k 32× and 1×) | 2.294, 2.289 | 2.293, 2.283 | | level |
| K22 30k click-to-ack, ms | after the session: 6.86, 6.61, 6.52 | in the session 6.94, its rerun 6.80; after: 6.69, 7.26, 6.73 | | level: medians 6.61 against 6.73 (+0.12 ms), inside either side's run-to-run spread (0.34 ms control, 0.57 ms branch) |
| Economy contract, hour means: baseline 10k / 30k, fiscal 10k / 30k, ms | 0.94 / 3.27 / 6.30 / 13.89 (untimed reference) | 0.89 / 3.20 / 6.24 / 13.75 | the contract's limits | level; no time limit fails |
| Economy contract, work-count limits | the same five fail | baseline `buyer_sites_built` 10 -> 48, `staffing_trials` 41,070 -> 176,857, `supplier_searches` 12,996 -> 65,998, `supplier_routes` 218,285 -> 1,177,406, `job_search_keys` 0 -> 988 (limit 3.28×) | | pre-existing: identical to the control's and to A2's session; the four parked scaling limits and the `staffing_trials` measurement effect accepted on 2026-11-09 ([economy](economy.md#performance-contract-perf-01perf-05)) |

Every other work count of the contract is identical between control and branch except
`cch_point_searches` (63,594 against 63,591 at 10k, 186,342 against 186,346 at 30k), which depends
on the worker schedule (A2's session). K22, read again as the A2 landing asked: A2's level L
session read the branch at 7.27 ms against 6.47 ms for the control reused from the level F
session an hour before; here,
control and branch alternated in one sitting, the branch read 6.69, 7.26 and 6.73 ms and the
control 6.86, 6.61 and 6.52 ms, so a single branch run near 7.3 ms recurs within the branch's
spread while its median sits 0.12 ms above the control's. Stage B adds no work to that path in a
city without docks (the dock reconcile of an edited building finds no row). The plan's B row
(level F: `PERF-06` access ingress and egress) is covered by the identical `PERF-06` work counts
(untimed, one run a side) and this session's 30k agent components; no timed `PERF-06` medians were
taken. No row misses beyond the known exceptions, all pre-existing on `dev`.

#### Risks

1. **Freight stuck in yards starves shops.** Guards: no waiting in A and B; a refused truck
   delivers at the door in the same minute; a truck that cannot leave holds one dock, not the
   building; the shipment's leg timeout removes it; Stage C's wait is bounded and optional.
2. **Existing economies move.** Guards: the gate opt-in, the pack test, quotes untouched, and
   the byte-for-byte determinism gate in A1 and A2.
3. **A dock leaks into parking supply** (a resident parks in it, a stored car wakes for it).
   Guards: no chunk membership, the exhaustive `PlaceSource` matches, the extended
   `audit_candidates`.
4. **The car proofs change.** Guard: A1 records every fixture bay and rejection before the
   generalisation and asserts them after.
5. **Live state differs from a loaded one.** Guards: dock rows and holders are saved, not
   derived; `freight_gates` has one explicit rebuild; the reload tests at each phase.
6. **Trucks and cars pass through each other in a yard.** Cars do so among themselves today:
   access paths have no collision. Not solved here; a shared gate (the coal mine's `truck_in`)
   shows it most. Tracked as a known limit.
7. **A reversing truck on the street.** It waits for a lane slot off the lane, like every
   pull-out. The picture, not the traffic, is the cost (decision 2).
8. **The proof body is not the drawn van.** Yards are proven for a truck 2.5 times the van's
   length. Nothing breaks; small yards are refused that the van would fit.

#### Out of scope

Truck models and per-class lane lengths; collision between vehicles in a yard; `service` class
stops; docks opening onto the street; freight on kerbside parking lanes; a minimum loading time;
freight prices that read the yard; `TRAFFIC-20` on the road; `PARK-03`'s yard supply and
admission gate; `PARK-04`'s paint; pedestrians and yard routes; any change to the models
repository.

#### Owner decisions (freight yards)

| # | Decision | Recommendation | Alternative | Cost of the alternative |
| --- | --- | --- | --- | --- |
| 1 | The freight proof body | 2.6 × 8.0 m, envelope 8.45 m | 3.6 × 8.0 m (the coal mine's authored sweep), or the car body | 3.6 m refuses any lane under 3.6 m of clear paving and needs 8.8 m envelopes; the car body proves yards a real truck would not fit, which later truck models then clip |
| 2 | May a truck reverse out through its gate | Yes in A, up to the nearest proven turn | Docks need a proven turn in the yard or a through route | The coal mine has no dock until Stage B, and a straight farm bay never |
| 3 | The truck's turn off the street | Not proven in the lot; the gate is at least 4 m | An 8.45 m envelope just inside every gate | The coal mine's 6 m gate fails; gates need about 9 m of paving across |
| 4 | May yard capacity ever delay a delivery | Never in A and B; in C by at most the bounded wait | Trucks queue for the dock | A blocked dock starves its building; needs queue recovery |
| 5 | Does the freight price read the yard | No: quotes keep the entrance cache | Quote the gate and the route | Every quote cache and its `PERF-01`–`PERF-05` acceptance is touched, and prices move in dock cities |
| 6 | A drive-through's shape in `asset.toml` | The bay names an `exit` gate and carries waypoints | A new through-lane anchor with two ends | A second anchor kind in the format, the editor and the validator for the same facts |
| 7 | How a lane through a building is declared | A Passage on the mesh part | Exempt a dock from its own building's walls; or ground footprints per part from the sidecar | The exemption lets a route cross any wall of its building; footprints need the sidecar's outline in the manifest and still hold no lane |
| 8 | May a dock be derived for an asset without a `loading_bay` | No, never at runtime; the draft report may suggest one per `vehicle` door | Derive at load | Unreviewed stops in every pack, and existing cities change |
| 9 | A minimum stand at the bay | None | A fixed number of authored minutes | Deliveries to dock buildings are later by it; a new saved timer |
| 10 | Do trucks load at the source's dock | Yes: spawn in the dock, return to it | Docks serve deliveries only | The coal mine's bunker is never used by its own coal |
| 11 | May freight use a `car` driveway | No | Any driveway of 4 m | Test-pack assets could then publish docks (`small_farm` plausibly), so fixture economies could move. The recommendation costs one edit to the farm's driveway |
| 12 | Docks in saves made before the format | Derived once at load | Appear at the next edit near the building | A loaded city differs from a new one until edited |
| 13 | Stage C at all | Decide after B is played | Build with B | Two rounds, and the only stage that can delay a delivery |

#### Implementation outline

Each stage is a branch from `dev` with its own gate (`./run.sh --test`, clippy, the debug suite)
and timing at its level. Estimates are in agent rounds and are estimates.

**A1 (`PARK-19`), 2 rounds.**

- *Files:* `simulation/parking/validation.rs` (class table, `validate_bay` by class, the dock
  proof, `editor_payload`), `parking/lots.rs` (docks from the same pass, gates), `parking/data.rs`
  and `parking.rs` (`PlaceSource::Dock`, `freight_holder`, `add_place` without a chunk),
  `parking/edits.rs`, `parking/saved.rs`, `parking/candidates.rs` (the audit), `parking/geometry.rs`
  (class structure set), `assets/asset/model.rs` and `validation.rs` (passages, gate rules),
  `assets/asset/yard_hedge.rs` (the cut beside `structure_footprint`),
  `buildings/allocator/site/derive.rs` and the allocator (`structure_world` per class,
  `freight_gates`), `nodes/sim/asset_export.rs`, `nodes/asset_document/commands.rs`,
  `assets/authoring/edits.rs`, the inspector's parking payload (`nodes/sim/core/parking.rs`),
  `simulation/save/schema.rs` and the parking load, the editor scripts.
- *Order:* (1) record the fixtures' bays and rejections; (2) the class table with the car row
  only, products equal; (3) passages in the manifest, the site derivation and the editor's walls;
  (4) the freight row and the dock proof; (5) dock rows, reconcile, the audit, `freight_gates`;
  (6) save and the older-save load; (7) editor and inspector, `PARK-18`; (8) docs.
- *Round split:* 1 to 6, then 7 and 8.
- *Gate:* the tests above; the recorded car products equal; the determinism gate's records equal
  the control's.
- *Hand-back:* the car product hashes before and after; the pack test's list; the coal mine's
  dock and route as the validator prints them, from a copy of the owner's asset with the passage
  added; an editor screenshot of that route and of a rejection; the F timing.

**A2 (`PARK-20`), 3 rounds, done** ([as built](#stage-a2-trucks-use-docks-park-20-as-built)).
The outline as planned:

- *Files:* `agents/tick/planning/trip.rs`, `agents/lifecycle.rs`, `movement/network/replan.rs`,
  `movement/replan_watchdog.rs`, `movement/access_state/ingress.rs` and `egress.rs`,
  `movement/building.rs`, `tick/parking.rs`, `tick/parking/candidates.rs` and `recovery.rs`,
  `parking/trips.rs` (phases, the dock claim and release), `logistics/progress.rs`,
  `nodes/sim/core/trips.rs`, `nodes/sim/core/snapshot.rs` (the standing heading and reversing),
  the agent removal path, `trip_failures/text.rs`.
- *Order:* (1) the gate entrance at plan sites and the flag, with no dock taken: trucks stop at
  the gate's lane point and take `GateToDoor`; (2) the gate commit, `PullIn`, `AtDock`, the
  arrival reading; (3) the return and the dispatch spawn, `PullOut`, release; (4) edits,
  recovery, the watchdog, removal; (5) save and reload at each phase; (6) docs.
- *Round split:* 1 and 2; 3; 4 to 6.
- *Gate:* the tests above; the determinism gate identical in the fixtures; a 14-day run of a
  small city with the coal mine and one dock per store asset built for the test, with deliveries
  alive and no trip failure.
- *Hand-back:* that run's delivery counts by yard and by door; `PERF-06` counts; the F timing; a
  clip of a truck entering, standing and reversing out.

**B (`PARK-21`), 3 rounds, done** ([as built](#stage-b-drive-through-routes-park-21-as-built)).
The outline as planned: *Files:* `assets/asset/model.rs` and `validation.rs`,
`parking/validation.rs` and `lots.rs`, the route table beside the places and `saved.rs`,
`tick/access/path.rs` and its callers, `parking/trips.rs`, the editor's route waypoints,
`tools/model_draft.py` and the sidecar reader for `passages`. *Order:* slice paths with equal
products first, then the format and proof, then the exit gate, then the editor, then the
sidecar reader. *Gate and hand-back:* as A2, plus the coal mine's two routes as proven and a clip
of the drive-through.
*Round split* (defined in round 1, 2026-11-21): (1) slice paths with equal products, the format
and proof, the drive stored on the dock row and saved (format 124), the editor's Rust payload and
document command; (2) the exit gate: `FreightGate::leave`, movement along the stored ways
(`maneuver_path` over the drive, no reversing on a way out, `access_phase_direction`), dispatch
and recovery from the way out, the tests that a truck leaves by its exit; (3) the editor's
authoring UI and drawing, the sidecar reader and `tools/model_draft.py`, the as-built write-up;
round 3 also fixed the stage A held-row case and tested an exit moved under a truck.

**C (`PARK-22`), 2 rounds,** only on decision 13. *Files:* the format's `role`, `parking/trips.rs`,
`tick/parking.rs`, `nodes/sim/core/trips.rs`. *Gate:* as A2, plus a run where a dock is held for
a day and its building's stock stays above its reorder level.

Total: 9 to 10 rounds, plus one landing session per stage.

## Render Movement

Rust produces car transforms from lane poses in `nodes/sim/core/snapshot.rs`; the former direct
car/pedestrian exporters are removed. `nodes/sim/render/agents.rs` owns path debug overlays only.
The snapshot samples an active car lane-change curve only when source and destination lanes have
matching road, direction and lane type. Invalid/stale sources use the current lane pose. This
reuses the existing allocation-free lane sampler; it adds one bounded source-lane lookup and, for
active changes, source-lane sampling, not a scan over agents or roads. The snapshot regression
`car_snapshot_keeps_lane_change_curve_in_both_directions` checks start/midpoint/end positions,
sloped lane heights, lateral orientation, ownership flags and mismatched-source rejection.

The final audit's `lane_change_snapshot_benchmark` measures 100/1,000/10,000 cars on two sloped
lanes, with fixture setup excluded, ten warmups and 100 recycled snapshots per workload. Release
p50 for inactive versus all-active lane changes is 0.0316/0.0363, 0.1189/0.1507 and 0.8272/0.9872
ms respectively (`RAYON_NUM_THREADS=24`). This isolates the snapshot sampling cost; it is not a
gameplay frame-time benchmark.

Lane pose sampling in `nodes/sim/render/lane_pose.rs`:

- samples position by distance along lane geometry
- samples tangent using a `2 m` look-behind / look-ahead window
- falls back to the local segment tangent when the look window degenerates
- samples active lane-change S-curves by smoothstep blending source-lane and target-lane positions
- derives S-curve tangent from blended lane tangents plus the lateral blend derivative

Render-side car interpolation runs in Rust (`nodes/sim/render/car_visual.rs`, `RENDER-14`).
Each frame `godot/scripts/renderers/agents.gd` calls `advance_agent_frame(delta, full)`, which
installs the frame a background-pool job prepared from the snapshot in the frame before (walkers,
smoothed and grounded cars, the snapshot's parked chunks) and starts the next job; the script
uploads the changed per-bucket buffers (`RENDER-47`, `nodes/sim/render/agent_frame.rs`; record
[Car smoothing a frame ahead](terrain.md#car-smoothing-a-frame-ahead-and-near-only-agent-shadow-casters-render-47-render-15-round-r47-2026-11-13)).
Frame N+1 draws the poses the main thread drew in frame N before: one frame of added latency,
the drawn sequence unchanged; a job still running when the next frame asks leaves that frame
drawing what it drew and carries its delta into the next job. `smooth_car_render_data(car_data,
delta)` runs the same frame synchronously for tests that feed their own poses:

- cars have stable render IDs from Rust; drawn poses are presentation state the frame job keeps,
  never saved or read by the simulation
- pedestrian and vehicle MultiMeshes draw every agent in the main pass and cast no shadow: the
  stream node's shadow-only twins cast for the agents within reach of the sun's shadow range
  (`RENDER-15`, round R47)
- origin interpolation smooths per-tick position updates
- basis interpolation smooths rotation (Godot's `Basis.slerp` formula, reimplemented on `glam`;
  godot-rust's `Quaternion::slerp` is an engine call per car)
- large jumps above `80 m` snap instead of interpolating across the map
- a change between lane and off-lane height owners snaps instead of blending
- off-lane cars are grounded by the shared support solve after interpolation; when the core is
  busy they show their validated snapshot pose, never an unsupported interpolated one
- a car absent from one frame is forgotten; degenerate or non-finite snapshot poses pass through
  unchanged and are not remembered
- poses are smoothed every render frame so fast sim multipliers do not quantize cars to the
  simulation tick rate
- a car or truck in a lot or yard manoeuvre is posed on its route's arcs, not at its simulated
  point ([Drawn turns](#drawn-turns-park-29-as-built))
- **rest** (`RENDER-28`, `RENDER-32-G`): a car whose drawn pose has reached its snapshot pose to
  `f32` resolution (within 8 units in the last place; an off-lane car compares the inputs of its
  solve, XZ and horizontal heading) is drawn exactly as it was while its snapshot pose stays bit
  for bit, with no smoothing and no ground solve. The solve it keeps grounded that very pose, so
  it equals a fresh solve while the snapshot's `vehicle_ground_key` (world, the core's
  `vehicle_ground_generation`, counted at every record of the graded edit journal and a new
  support profile, and the full-detail radius) and the car's side of that radius stay. Without
  this the smoothing never settles: on a fixed snapshot pose it wanders 1-2 units in the last
  place every frame, so a paused city re-solved and re-uploaded every car every frame. A busy
  core restores the snapshot pose only of the cars it could not solve; resting ones keep theirs.
- a bucket whose snapshot inputs are bit for bit last frame's and whose cars all rest is not
  touched; `get_changed_car_buckets()` lists the buckets whose drawn buffer changed, and only those
  upload
- the off-lane cars of every bucket are solved in one parallel pass a frame under one core
  attempt, and a bucket under 2,048 cars smooths on the calling thread: a pool wait per bucket
  (about 25 at 30k, twice each) cost more than the cars did
- the camera rectangle the snapshot culls agents to comes from the camera in Rust
  (`update_agent_view`: the viewport's corner rays down to the ground, as the GDScript did)

Current render interpolation constants:

- `INTERPOLATION_RATE = 24.0`
- `ROTATION_INTERPOLATION_RATE = 18.0`
- `SNAP_DISTANCE_M = 80.0`

**Cost (`RENDER-14`, 2026-09-30).** Smoothing is O(visible cars) with one hash lookup and insert
per car. Buckets of at least 2,048 cars interpolate in parallel on the global Rayon pool, the pool
the support solve already used from the main thread. A populated-city run should confirm that the
main thread does not wait on a pool the simulation tick is saturating.

Matched A/B, `godot/tests/vehicle_ground_support_test.gd -- --benchmark-vehicle-support`: 100 timed
`update_swarm` frames with cars advancing every frame. Baseline is `HEAD` `eedd0094` GDScript;
both sides load the same release library (SHA-256 `92a4c47b…94841fda`), whose only change is the
new function. Runs were interleaved, two per side, headless and windowed 640×360, with
`RAYON_NUM_THREADS=4` on an i9-12900K / RX 7900 XTX. Windowed p50 ranges in milliseconds:

| Cars | Lane cars | Off-lane cars |
| --- | --- | --- |
| 1,000 | 1.22 → 0.074 | 1.87–1.96 → 0.60–0.63 |
| 5,000 | 6.06–6.12 → 0.34–0.49 | 8.74–9.28 → 2.23–2.37 |
| 20,000 | 24.9–25.3 → 1.19–1.25 | 34.8–35.3 → 8.22–8.26 |

Headless numbers agree (lane cars at 20,000: 24.6–24.8 → 0.82–0.88 ms). Off-lane cars keep the
unchanged native support solve, about 0.4 µs per car, which is now their dominant cost. Real
off-lane counts are limited to cars in an access phase. The Rust-only kernel
(`car_smoothing_frame_cost`, ignored test) measures 0.045 / 0.17 / 0.66 ms for 1,000 / 5,000 /
20,000 lane cars. After the runs, a clippy cleanup (`as_chunks` in place of `chunks_exact`, with no
behaviour change) produced the deployed `godot/bin` library `7a09021d…bb31156e`. The native tests
and the headless and windowed vehicle grounding test were rerun on it.

**Correctness checks:**
- Native `car_visual` tests cover:
  - a first sighting shows the snapshot pose;
  - origin and heading close their gaps at 24/s and 18/s, and the next frame starts from the drawn
    pose;
  - long jumps and height-owner changes snap;
  - absent cars are forgotten;
  - degenerate and non-finite poses pass through unrecorded;
  - a busy support solve restores only the off-lane snapshot poses.
- The 156 related release vehicle, car and render tests pass. Rustdoc reports no warnings. Clippy
  reports nothing new in the touched files.
- `vehicle_ground_support_test.gd` drives the production `agents.gd` update through the native
  call with real vehicle meshes, and passes headless and windowed. It checks 4,840 poses: no buried
  contact, windowed MultiMesh buffers equal to the drawn pose, and the height-owner snap within the
  snap distance.

Vehicle models, their night lamps and headlights (`RENDER-26`) are specified in
[`vehicles.md`](vehicles.md#vehicle-models-and-lamps-render-26).

### Walker drawing (`RENDER-71`)

**As built (Veeti Reis's branch, ported onto `dev` 2026-11-22).** Presentation only: the
snapshot (`nodes/sim/core/snapshot/agents.rs`, `walker_side_pose`) computes everything from the
walkers' lane state, speeds and saved seeds, stores nothing, and the simulation never reads it.

The side reads the retained lane buckets, which name agents by index, so only while they are
current (`lane_bucket_snapshot_valid`): after agents are removed outside the tick they are stale
until the next tick, and a walker keeps its own side meanwhile (`RENDER-73`: reading them then
indexed the agents past their end, a panic in the snapshot).

- **Side of the walkway.** A walker on a foot lane is drawn beside the lane's centre line: on an
  empty walkway at its own side, `±0.5 m` from its seed (`walker_side_offset_m`). It keeps
  `0.42 m` to the traffic side (the right where traffic drives on the right) for a walker coming
  the other way on the opposing foot lane, from 10 m out (fully by 4 m), holds it until 1 m past
  and drifts back over 6 m. Of two walkers on the same lane within 5 m (fully by 1.5 m), the
  faster takes the other side and the slower keeps its side, equal paces split by agent index.
  Up to three neighbours each way are read (`walker_crowd::walker_lateral_m`). Within 3 m of its
  door's attach or detach point a walker eases to the centre line its access path meets.
- **Turning.** A walker faster than 0.2 m/s faces where its side takes it half a second on, with
  everyone at their last speed, turned at most 20 degrees from the lane, so it steps aside
  instead of sliding.
- **Size, stride, beat (`RENDER-72`).** An adult or an elder is drawn at `1 ± 0.11` of the 1.8 m
  model's size, 1.60 to 2.00 m (`walker_gait::walker_size`, `SIZE_SPREAD`). The draw sums a wide
  and a narrow uniform draw from the seed, three parts to one: sizes are spread evenly over the
  middle of the range (1.70 to 1.90 m holds two thirds of the walkers) and thin out linearly to
  its ends (each outer fifth of the range about 11 %, the middle fifths about 26 % each). Before,
  walkers spanned `1 ± 0.05` (1.71 to 1.89 m) as the sum of two equal uniform draws, a triangle
  peaked at the mean: three in four within 2.5 % and half within 1.5 %, too narrow to see at game
  distance. A child of a household (`age_group` `AGE_CHILD` and a household,
  `walker_gait::walker_is_child`) is drawn at 0.60 to 0.75 of the model, 1.08 to 1.35 m, from
  the same draw, so a child's place in its range is the one it would have as an adult. The
  agents that carry `AGE_CHILD` only to stay out of employment (a stored car's delivery carrier,
  a drop-off's driver after it leaves the household at the door, `PARK-34`, and freight carriers)
  have no household and drive: they are never drawn on foot (a delivery carrier that loses its
  building is set walking and removed after the same tick, before any snapshot), and would be
  drawn at an adult's size if one ever were. The model is scaled uniformly: a child keeps adult
  proportions (no child model yet). A walker's walk cycle advances per metre over its size, so a
  taller walker takes fewer steps and a child more, quicker ones at the same speed; the per-tick
  cap on fast-forwarded legs is in cycles of a model-sized walker over the size, so no walker at
  any size or pace is capped at 1x. Each is offset by a per-walker beat so walkers set off
  together do not step in time. Sizes change nothing in the simulation: lane spacing, speeds
  and queueing never read them (envelope and determinism records equal to the build before).
- **Figures.** Four, one per `pedestrian_type`: a man in a jacket, a man in a hoodie, a woman in a
  coat, a woman in a skirt (`tools/people/export_crowd.py`, about 900 points each, the people of
  `tools/people` thinned). The men are 1.80 m tall and the women 1.67 m before the size above. A walk
  cycle covers 1.5 m. The shader blends the two baked frames either side of the phase.
- **Clothes and hair.** The instance custom data's `.y` carries a look in `[0, 1)` from the seed
  (`.x` is the walk phase; rows stay 16 floats). `pedestrian_walk.gdshader` recolours the palette
  texels of `GARMENT_SLOTS`: top from 14 colours, trousers from 6, hair from 6, skin from 3 near
  tones, each picked by one digit of the look. The lit material keeps the cloud shadow
  (`standard_light.gdshaderinc`).
- **Body.** `.z` is heavy above 0 and bent with age below, `.w` muscular
  (`walker_gait::walker_build`, from the seed and the age group). The shader adds that much of the
  figure's body shapes (`<figure>_shapes.exr`, a row each) to the pose. A third of the adults are
  heavier than the plain figure, one in twelve shows some training, every elder is bent a little,
  and children are plain.
- **Gym.** Living by the gym `leisure:building.parks.leposyke` changes bodies: in full within 200 m of
  it and fading to nothing at 700 m. In full, two adults in five train and harder than elsewhere, the
  heavy are half as heavy and one in 150 is a giant. `snapshot/gyms.rs` keeps the gyms' places and
  measures from the walker's home; nothing is saved and the simulation never reads it.
- **Umbrellas.** In rain 72 % of the walkers, by their look, hold an umbrella; each opens its own as
  the rain (`weather_rain.x`) goes from 0.02 to 0.16. The figure bends its right arm by a second
  baked walk (`<figure>_vat_umbrella.exr`, blended in by how far the umbrella is open), and
  `umbrellas.gd` draws one 96-triangle mesh per walker from the walkers' own rows, in ten
  cloth colours. `umbrella.gdshaderinc` holds the rule both shaders share. Nothing is drawn or
  uploaded for them in dry weather; they cast no shadow, as the sun is behind the deck. Riders,
  the player's own figure and people at work have none.
- **What it does not do.** Children are the adult model scaled down.
  The palettes are shader constants, not pack data. On a crossing
  (a junction's foot connector) walkers coming the other way do not make room: a connector has
  no opposing lane, so only the walkers on the same connector are read.
- **Cost.** Per drawn walker on a foot lane: two evaluations of its side (now and half a second
  on) when it moves, one when it stands; each is the opposing lane's lookup (a hash lookup and a
  scan of the edge's lanes), three binary searches and at most nine neighbours; its size, one
  hash of its seed, two byte and word reads for a child and a multiply. A walker's cull box
  widens by `0.5 m`; the bucket nodes' bounds follow the scaled rows, and the shadow casters'
  30 m margin is the shadow of a 2 m agent, the tallest drawn. No allocation, no new storage,
  rows unchanged in size.

## Debugging

Run:

```bash
./run.sh --debug traffic
```

or:

```bash
./run.sh --debug-traffic
```

Traffic debug logging goes to stdout through `traffic_log!` on the `traffic` debug channel, each
line prefixed `[DEBUG:traffic]`. The channel can also be switched on in game from the debug
console; see [`debug.md`](debug.md).

Important log markers:

- `[JUNCTION_ENTER]`
- `[JUNCTION_BYPASS]`
- `[JUNCTION_EXIT]`
- `[JUNCTION_WAIT]`
- `[JUNCTION_MISSING_CONN]`
- `[JUNCTION_MISSING_EDGE]`
- `[JUNCTION_MISSING_EXIT]`
- `[LANE_CHANGE_START]`
- `[LANE_CHANGE_WAIT]`
- `[OVERTAKE_START]`
- `[OVERTAKE_RETURN]`
- `[ACCESS_EGRESS_ATTACH]`
- `[ACCESS_INGRESS_DETACH]`
- `[ACCESS_INGRESS_WAIT]`

When traffic debug is enabled, the agent path overlay (`P`) also shows each car's lane and
junction labels and the connector it will take. To see every connector at nearby junctions,
colored by whitelist, turn speed or occupancy, and to log cars stuck on a connector, use the
`junction_connectors` visual mode ([debug.md](debug.md#junction-connectors)).

## Performance Contract

Traffic code is a hot path. New traffic behavior must preserve these rules:

- no allocation inside per-agent tick loops
- reuse existing lane buckets and scratch buffers
- use `rayon` through existing dispatch helpers for independent agent work
- keep per-agent decisions O(1) or bounded by tiny per-edge lane counts
- do not add a new spatial structure when lane buckets, edge lanes, the road graph, or existing
  indices answer the query
- keep route planning and traffic movement separate; local traffic behavior must not trigger
  per-tick CCH pathfinding

### Short agent-tick contract (`PERF-06`)

Routine traffic changes use the ignored release test
`simulation::economy::agents::tick::contract::benchmark_agent_tick_contract`. It warms each isolated
lane fixture once, then records one setup-free timed tick for the 10k and 30k agent tiers. The
test emits one `PERF_AGENT` JSON line per mode and tier with deterministic row counts for lane
bucket preparation, speed updates, lane claims, movement, the end-of-tick lane fill and frontage-delay
aggregation. The fixture uses one long straight lane, fixed 16 m spacing and no route-planning
work; construction and buffer allocation stay outside the timed tick.

The bounded counts are the contract's first diagnostic. Every emitted phase count must grow by at
most `1.2 × (30k / 10k) = 3.6×`; a zero count at 10k must remain zero at 30k. A failed count is
investigated before any timing comparison.
The one timing sample per tier is a routine regression signal, not a speedup claim. Keep a
release baseline executable beside the current executable and report both build identities when
the contract runs. Matched alternating process pairs remain reserved for milestone comparisons
and claimed speedups. The short contract is run serially with no concurrent build or measurement;
the 30-minute Criterion `agent_benchmark` is no longer a routine gate.

Movement now owns route-query scratch by shards that each take every shards-th chunk of 256
agents (`SIM-02-K` part 4), retaining the existing
small-city serial threshold and separate ordered dynamic movement. Scoped TLS access restores
the previous scratch on return or unwind; this preserves planner entry points while making
memoization independent of which Rayon worker executes a range. Storage is prepared outside
agent loops and bounded by worker count and graph size. The 2026-10-14 owned-scratch build
(`c7ca3b0bf9514d00a0e89d5c7f02a16b47fc0489da9536418073c08de8a2d66a`) passes the short
agent contract: network 0.205/0.587 ms, egress 0.472/1.334 ms, ingress 0.404/0.427 ms at
10k/30k. Agent work is exactly 3× and lane work stays constant. These single samples are
routine validation, not speedup evidence. See `economy.md` for repeatable whole-day CCH counts.

Fresh infrastructure check (2026-10-13): the release test above passed with eight Rayon
workers and inherited CPU affinity, run serially as
`RAYON_NUM_THREADS=8 "$TEST_BINARY" simulation::economy::agents::tick::contract::benchmark_agent_tick_contract --exact --ignored --nocapture --test-threads=1`.
Executable SHA-256: `b660a61e02aa320874e141994a55a518dcdf78efd60569bdba60694dd111c84e`
(working tree based on `395b810f6575ac8c73eee0ff1cbc1d5c5b2b9ad3`).
Network ticks measured 0.417/1.077 ms at 10k/30k, access egress 0.556/1.368 ms,
and access ingress 0.211/0.316 ms. All exercised agent-row counts grew exactly 3×,
lane counts stayed at 16, and fresh-fixture counter repeats matched. The complete test
took 0.05 seconds including setup. These single samples validate the short runner and
work bounds; they establish no speedup against the retained baseline.

`PERF-06` acceptance (2026-10-14): the complete performance runner passes all six agent samples
and deterministic repeats with eight Rayon workers pinned to CPUs `0,2,4,6,8,10,12,14`.
Current executable SHA-256 is `06e8aa0a4a2899a89cff7ad78bcfea5a6c2eb32ee2bdabbd3f2c33449347074c`;
the retained baseline executable's verified SHA-256 is
`b34a0bedb12609c2b1fb8382d2e4f2cabc5e0102553fcd59fca46944fd88d546`.
Network ticks measure 0.242/0.507 ms, access egress 0.458/1.342 ms and ingress 0.143/0.313 ms
at 10k/30k. Every exercised agent count is exactly 3×; lane counts remain 16. The 36 targeted
agent-tick regression tests pass (eight manual tests ignored). These are routine contract
samples, not a measured speedup against the baseline.

Current known bounded scans:

- adjacent lane lookup scans the current edge's lane list, whose count is tiny for supported road
  presets
- connector selection scans `next_lanes` from the current lane, bounded by junction fan-out
- direct pass-through detection scans only the candidate `next_lanes` of the current lane, bounded
  by degree-two split fan-out
- lane bucket gap checks use sorted vectors and `partition_point`

### Parking acceptance (`PARK-01`, `PARK-02`, `PARK-05`)

The landing's session, 2026-11-07 19:22-20:03, one boot, `port-park-merge` tree `c9dda717` (`324d6dde`
and later add docs only), on the fixture with kerbside supply: exclusive locks, P-cores, 8 workers, no
Godot, no build, a browser open. `dev` was not run (the user: no commits since this work began): its
figures are round M7c's samples from the same boot, same binary, SHA-256 `139c9563`, not a same-session
control. The frame budget and the 100k load are in
[`simulation.md`](simulation.md#parking-frame-and-load-acceptance-park-02), the economy contract in
[`economy.md`](economy.md#parking-contract-acceptance-park-02) and the commit breakdown and
`benchmark_parking_locality` in [`roads.md`](roads.md#parking-commit-acceptance-park-02).

`PERF-06`, idle fixtures, two slots of 60 samples, 120 a side, the command below: no final median is
above `dev`'s third quartile. Five sit inside `dev`'s quartiles and network at 30k below them. Every
median reads under round M7c's for the same work counts, by 9 to 31%, which is why this table is no
evidence of a gain: with no control in the session the machine cannot be told from the code.

| State | Agents | `dev` q1 / median / q3 (M7c's) | M7c's tree median | Final median |
| --- | ---: | --- | --- | --- |
| network | 10,000 | 0.270 / 0.368 / 0.537 | 0.383 | 0.281 |
| network | 30,000 | 0.601 / 0.762 / 1.105 | 0.803 | 0.555 |
| access_egress | 10,000 | 0.520 / 0.655 / 0.909 | 0.719 | 0.613 |
| access_egress | 30,000 | 1.350 / 1.620 / 2.241 | 1.812 | 1.648 |
| access_ingress | 10,000 | 0.205 / 0.264 / 0.362 | 0.252 | 0.220 |
| access_ingress | 30,000 | 0.334 / 0.428 / 0.577 | 0.462 | 0.389 |

The populated peak of the phase: 73 candidates a tick, 194 at most, at 30k 32×; 6.4 and 57 at 100k
1× (round M7c). The parked rebuild's share is 5.1% of frame time at 30k 32×, 0.9% at 100k 1× (M7c).

Round M7c's reading, not rerun: `parking_employment_reach`, 10k, within 900 s: **82.6%**, 28,134 of 34,048 pairs, against 46.7% with
no kerbside supply; 24 of 32 sampled workers had an available car.

**Correctness**, `tools/sim02_gate.py envelope determinism --bursts departures,settlements`, 14
days, the shift probe in the binary, rerun on the final tree: saturation, detours, trip failures, lanes over capacity and
stacked cars read **0** at 10k and 30k, with deliveries alive at 1,389 and 3,701 a day. 0 violations
in every workload, including fiscal stress and arrivals. Departures at 10k / 30k: drove 43.7 / 41.4%,
walking quicker 35.8 / 33.1, car away 15.9 / 16.0, "no drive route" 4.5 / 5.9, destination full 0.2 /
3.6, stored 0, no parking within 400 m 0. Every day and lane record equals round M7c's byte for
byte. Connector sweeps on the Kuopio map and the fresh 100k city: 352 and 24,834 connectors, 0 failing.

60 days at 10k, the same counts: 0 on `dev`, and **0 on final** in round M8's run (tree `c9dda717`,
the same probe, 8 workers), with 1,554 deliveries a day over the last 14. Round M7c read one trip failure
on day 59 (`TRAFFIC-30`): a car replanned on a connector from the junction, then drove the connector's
road to a far end its route never named. The fix moves no day of the record before it.

**Determinism.** The same gate, 10k at 8 workers: repeat, 1 and 3 workers and reload all null, rerun on the final tree. Round M7b's product probe at 1, 4 and 8 workers at each
speed on its tree, and round M8's at 1 and 8 on the final tree: identical across workers. The two speeds
differ by design.

Measured earlier, round M2, before the fixture supply, on the idle `PERF-06` fixtures (2026-11-06,
`port-park-merge`, release test binaries, 8 workers, P-cores, nothing else running): the parking
phases count 0 rows where the merged branch counted N, and the tick is back with `dev`. Slots ran `dev`, B1, final, final, B1, `dev`, 60 samples
a slot, one measured tick a sample; quartiles of the two slots of each binary, in ms. `dev` is
SHA-256 `139c9563`, the final build `b71f08f9`, B1 without the leg check below `b5a25d1c`.

```sh
RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" simulation::economy::agents::tick::contract::benchmark_agent_tick_contract --exact --ignored --nocapture --test-threads=1
```

| State | Agents | `dev` q1 / median / q3 | Final q1 / median / q3 |
| --- | ---: | --- | --- |
| network | 10,000 | 0.330 / 0.463 / 0.668 | 0.310 / 0.431 / 0.598 |
| network | 30,000 | 0.651 / 0.917 / 1.235 | 0.602 / 0.778 / 1.007 |
| access_egress | 10,000 | 0.589 / 0.778 / 1.048 | 0.610 / 0.795 / 1.071 |
| access_egress | 30,000 | 1.449 / 1.780 / 2.474 | 1.521 / 1.831 / 2.462 |
| access_ingress | 10,000 | 0.226 / 0.296 / 0.400 | 0.203 / 0.254 / 0.333 |
| access_ingress | 30,000 | 0.358 / 0.443 / 0.572 | 0.377 / 0.478 / 0.567 |

An earlier session the same night, same method, set the merged branch before B1 (`c6939703`) beside
B1: medians at 30k network 1.023 against 0.877, ingress 0.606 against 0.481, egress 1.980 against
1.979. So the two passes were not all of the egress cost: every access step also copied the 56-byte
trip row into a lookup that returns nothing off a parking leg, which the phase check now skips
(30k egress 1.958 to 1.831). The samples spread widely at these sub-millisecond ticks; read the
columns as overlapping, not as a ranking.

Historical, the branch's own figures: Veeti's Apple M2 Pro, his builds from round 1b `bdf31d2b` to
round 2a `df1cf178`, against `upstream/dev` `727dd7f2` and `c2d49902`, before `ROAD-107` and
`ROAD-62`; evidence for those builds only. Twelve lots stayed at 0.14-0.15 ms a lot and under
0.5 ms a publication from 0 to 100k background buildings, the twelve candidate lists at
0.74-0.75 ms, and a road or site publication with the nearby door catchments at about 20 ms, all
flat. At 30k, 21 `PERF-06` pairs before the candidate lists read access egress 1.681 to 2.255 ms,
ingress 0.732 to 0.871 and network 1.051 to 1.142. The economy's hourly budgets passed, on a
different warm-up economy, so that pair was no control. On the dense 10k district's day-12
snapshot, with no kerbside supply, 17 of 32 sampled workers had an available car, job reach within
900 s fell from 100% to 46.7%, and employment fell 0.72%.

### Claim Preparation Audit Measurements (2026-09-12)

Five alternating unprofiled release process pairs used eight physical cores (`taskset -c
0,2,4,6,8,10,12,14`, `RAYON_NUM_THREADS=8`); three pairs used CPU 0 and one worker. The isolated
SoA fixture includes idle agents, walking/car egress, normal road travel, imminent lane endings,
stopped cars, invalid lanes and junction travel. One lane is sufficient for these classification
branches; placement, route planning, fixture allocation and checksum validation are outside timing.
Each process warms up three times, then records 21 samples of eight preparations. Every output
flag matches across versions and worker counts.

| Agents | Eight-core idle before → after, ms | Eight-core mixed before → after, ms |
| --- | --- | --- |
| 1,024 | 0.000631 → 0.000693 | 0.001533 → 0.001574 |
| 16,384 | 0.009895 → 0.010659 | 0.025071 → 0.024581 |
| 131,072 | 0.080190 → 0.014952 | 0.200441 → 0.030323 |
| 1,048,576 | 0.648757 → 0.094635 | 1.621333 → 0.225566 |

| Agents | Single-core idle before → after, ms | Single-core mixed before → after, ms |
| --- | --- | --- |
| 1,024 | 0.000631 → 0.000694 | 0.001604 → 0.001548 |
| 16,384 | 0.009894 → 0.010864 | 0.024039 → 0.024992 |
| 131,072 | 0.080474 → 0.089581 | 0.199360 → 0.200038 |
| 1,048,576 | 0.648518 → 0.687894 | 1.607550 → 1.636986 |

The accepted tradeoff is a small serial cost: the largest single-worker idle case adds about
0.039 ms and the mixed case adds 0.029 ms per preparation. Small-city differences remain below
0.001 ms in these runs. These are classification timings, not full-frame or full-movement timings.
The existing lane-claim order, actual movement, legal detach checks and lane-gap rules are unchanged.

Run `BINARY --exact simulation::economy::agents::tick::claims::tests::benchmark_claim_preparation
--ignored --nocapture --test-threads=1` with the affinity/worker settings above. Both hot predicates
explicitly retain their original in-loop execution in the accepted build.

### Speed Update Audit Measurements (2026-09-12)

The isolated speed-phase fixture uses one straight road lane and one straight connector, with
fixed 16 m spacing and the final agent at least 1,000 m from the lane end. It exercises road cars,
a mix of road cars/walkers/inactive agents/junction cars, and an all-inactive case. Placement,
route planning, occupancy construction, allocation and result hashing are outside timing. Each
process performs three warmups and 21 samples of eight updates; the same fixed sequence produces
identical speed, blocked-time and cooldown bits across builds and worker counts.

Five alternating release process pairs use eight physical cores (`taskset -c
0,2,4,6,8,10,12,14`, `RAYON_NUM_THREADS=8`); three pairs use CPU 0 with one worker.

| Agents | Eight-core road before → after, ms | Eight-core mixed before → after, ms |
| --- | --- | --- |
| 1,024 | 0.013677 → 0.012956 | 0.012443 → 0.011602 |
| 16,384 | 0.081637 → 0.068452 | 0.055334 → 0.043820 |
| 131,072 | 0.613947 → 0.551550 | 0.335940 → 0.280316 |
| 1,048,576 | 5.971705 → 6.180697 | 3.360615 → 2.515615 |

At 1,048,576 agents, single-core road timing is 43.944670 → 46.577261 ms and mixed timing is
31.389801 → 24.839429 ms. The fully occupied single-lane stress case therefore has an accepted
3.5% eight-core / 6% single-core cost; the change is not a universal timing improvement. Idle
work retains comparable timings.

The change removes one retained `f32` per speed-buffer slot (4 MiB in the largest fixture) and an
O(A) serial copy. Existing per-agent gap lookup remains O(log K) in that lane's occupancy, with
bounded per-edge lane queries. This fixture intentionally concentrates traffic in very long
lanes; it measures the speed phase rather than gameplay frame time or ordinary city density.

Run `BINARY --exact simulation::economy::agents::tick::speed::tests::benchmark_speed_update
--ignored --nocapture --test-threads=1` with the settings above. The regression
independently reverses agent storage and runs with one/eight workers, comparing every speed
and timer bit after six updates.

### Lane Reservation Audit Measurements (2026-09-12)

`AUDIT-01-A11/A12` closes collisions at connector exits and lateral lane changes. The movement
fixture isolates dispatch, including claim preparation, with 512, 8,192 and 65,536 independent
lane groups. Each connector group has two 10 m connectors entering one 100 m road lane; cases
cover an available exit, competing exits and a stationary blocker. Lateral groups have three
100 m road lanes, competing return/overtake maneuvers into the middle lane and a stopped leader.
Cruising groups have three cars 20 m apart with no maneuver. Cars move at 4 m/s in 0.25 s steps.
Fixture creation, occupancy construction and resets are outside timing. Each process uses three
warmups and 21 single-step samples; no road-end route query occurs in this minimal lane fixture.

Five alternating unprofiled release pairs use eight physical cores (`taskset -c
0,2,4,6,8,10,12,14`, `RAYON_NUM_THREADS=8`); three pairs use CPU 0 and one worker. Source and
binaries remain fixed, with no concurrent builds or other benchmark jobs. Median process medians:

| Workload | Agents or retained lanes | Eight-core before → after, ms | Single-core before → after, ms |
| --- | --- | --- | --- |
| Clear connector exits | 131,072 agents | 4.176683 → 4.231970 | 7.400009 → 7.498916 |
| Competing connector exits | 131,072 agents | 5.973477 → 5.260708 | 7.990074 → 7.279029 |
| Blocked connector exits | 196,608 agents | 6.598414 → 6.290669 | 10.158671 → 9.745280 |
| Competing lateral moves | 196,608 agents | 2.500647 → 3.442970 | 13.851123 → 19.403899 |
| Cruising | 1,536 agents | 0.026580 → 0.055582 | 0.051212 → 0.066385 |
| Cruising | 24,576 agents | 0.216818 → 0.237956 | 0.834715 → 1.090162 |
| Cruising | 196,608 agents | 2.064773 → 2.301867 | 11.618839 → 13.034764 |
| Idle classification | 1,048,576 agents | 0.093443 → 0.078447 | 0.633645 → 0.558090 |
| Mixed classification | 1,048,576 agents | 0.234366 → 0.224720 | 1.670352 → 1.637971 |
| Empty occupancy/claim reset | 1,048,576 lanes | 0.122143 → 0.188869 | 0.122626 → 0.202618 |

The corrected contested cases intentionally admit fewer cars: one winner instead of two, or
zero when blocked. Those timing differences are not equivalent-output throughput improvements.
The runner verifies the expected transition counts separately for each build. Classification
checksums match across builds and worker counts; that fixture has no eligible lateral moves.
Classification/reset timings use 21 samples of eight preparations after three warmups. The
empty-agent reset fixture warms all buffers and isolates the wider owner array; reset is serial
under both worker settings.

The accepted eight-core cost is about 0.24 ms for 196,608 cruising agents and 0.94 ms for the
extreme lateral case, which attempts 131,072 lane changes at once. Small cruising batches show
a 0.029 ms increase; the 24,576-agent single-core case costs 30.6% more. These are movement-phase
measurements, not full-city frame timings. The retained classification buffer stays one byte
per agent. On 64-bit targets, replacing a boolean claim with an owner adds seven bytes per
retained lane (7 MiB at 1,048,576 lanes), with O(L) reset work and no per-agent allocation.

The first correct implementation serialized all lane changes and increased the eight-core
lateral case from 2.601286 to 13.154782 ms; it was rejected. The accepted version reserves fixed
lateral targets in parallel using minimum agent ID, then executes those moves in parallel.
Three classification modes in the existing byte avoid repeating the decision for ordinary
movement. Dynamic handoffs retain stable serial order.

The measured ignored tests are
`tick::movement_pass::tests::benchmark_lane_transitions`,
`tick::claims::tests::benchmark_claim_preparation`, and
`tick::movement_pass::tests::benchmark_empty_lane_claim_reset` under
`simulation::economy::agents`, with `METRUM_DEBUG=0` and the worker settings above. Rust is
1.98.1 (`48a229cea`, 2026-09-01). Baseline binary SHA-256
`ed8ee8df8150244d3637cbebbf74318d1e0676a887e6c2e36ab17df7f280e138`; accepted binary SHA-256
`71402a5b38110a6ce1b15ff553e012d0d9814dc52530fe9a0ba292cac6ca18fc`.

## Known Limits

- a body blocking both lanes, a short approach without room to return, or a vehicle
  parked on a conflict can keep traffic waiting. A controller can also move an
  external vehicle into an already reserved space. The player's vehicle supplies no route,
  so approach checks consider possible turns.
- normal road bends do not yet use curvature speed limits
- full IDM approach-speed interaction is not implemented because lead-vehicle speed is not tracked
  (`TRAFFIC-70`)
- sirens have no route beyond the current edge. Offsets use nominal vehicle envelopes
  and lane widths. Arbitrary asset overhangs, sharp curves and an external controller
  driving into a car cannot be guaranteed clear. The offset alone does not make
  space for a full emergency vehicle within one lane.
- traffic lights and explicit priority, yield and stop signs remain open. Ring nodes keep
  their [entry rule](#give-way-on-entry-to-a-roundabout-road-62). The ordinary junction
  rule uses lane count and does not predict a walker stepping onto a crossing later.
- lane changes are centerline S-curves, not full swept-body collision geometry
- resident parking trips, curb queues and building entrance reservations are not yet modeled; physical supply and parked test cars are described above
- connector lanes are generated from lane necks; if road geometry changes materially, lane rebuild
  must keep connector lanes and `next_lanes` in sync
- a border queue of held cars is not shortened by the entry hold: a border admits its arrivals
  only as fast as its trunk's lanes take them. The perf fixture has one 1 + 1 trunk per 5,000
  residents since `TRAFFIC-38` (one per 10,000 before, which held 250-1,100 freight carriers at
  the 30k borders at each day end once vehicles took their real lengths)
- walkers walking a route queue single file 0.6 m apart (`TRAFFIC-38`) in lane buckets,
  connector entry claims and overlap correction; a walker standing with no route is in no bucket
  (`TRAFFIC-37`)
