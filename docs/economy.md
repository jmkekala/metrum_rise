# Economy

This is the current specification of household and business finances, production, services,
trade, labor and freight. It describes the runtime as it is. Dated diagnoses, measurements and
superseded designs up to 2026-10-10 are preserved in
[`archive/economy_history_2026-10-10.md`](archive/economy_history_2026-10-10.md).

## Purpose and ownership

Buildings produce and employ; households earn, spend and consume; the city collects revenue and
pays for infrastructure, services and transfers. Growth must be supported by those recurring
flows after starter savings and owner startup capital are spent.

| Concern | Owner |
| --- | --- |
| Household, business and city money; production; services; utilities; freight; labor; housing affordability; level-change viability | This document |
| Whether households arrive or leave, which private projects start, level changes and failed-site clearance | [`demand.md`](demand.md) |
| Legal zones, densities and level families | [`zoning.md`](zoning.md) |
| Build-site discovery, placement and removal execution | [`building_allocator.md`](building_allocator.md) |
| Door-to-door trip semantics | [`entrance_and_exit.md`](entrance_and_exit.md) |
| Asset metadata and the profile reference stored on assets | [`asset_editor.md`](asset_editor.md) |

Economy data is authored in `economy/profiles.toml` and checked with Rust balance tests and
headless scenarios. There is no in-game or developer economy editor.

## Growth redesign (`ECON-11`–`ECON-12`, `DEM-02`)

Status, 2026-10-10. The healthy-growth redesign agreed on 2026-10-05 is largely implemented:

- businesses enter only when recurring sales cover their operating costs and assets cover their
  working capital; owner equity is capital, never sales;
- one funding census ([below](#funding-census-econ-17)) drives hiring, payroll, store output,
  construction viability and household admission;
- each new project reserves its workers, ready homes, customers and inputs against every other
  project in the same pass;
- imports are 1.25× and export bids 1.0× catalog price, freight is priced per trip and outside
  trade has no quotas;
- failed businesses are cleared and replaced; households leave through one individual exit
  policy.

`DEM-02` closed on 2026-10-11 ([`demand.md`](demand.md#exit-criteria)). What remains is tracked by
runnable checks: runtime performance under the [performance contract](#performance-contract-perf-01perf-05).
Healthy-growth acceptance is defined [below](#healthy-growth-acceptance).

## Core principles

1. **Buildings are the economic actors.** Agents supply labor, carry household shopping and make
   visible trips; production and trade happen between buildings.
2. **Households replenish periodically.** Each household holds one shared supply reserve. One
   member at a time makes an ordinary `Home → Store → Home` trip to refill it. Residents never
   buy food individually every day.
3. **Goods move physically.** Local and outside freight travels as lane-bound trucks. Networked
   utilities (power, water, sewage) use a separate service layer, and emergency liquidation is
   an explicit cash-settlement exception.
4. **Data is hand-authored text.** Profiles, recipes, prices, wages and tuning live in TOML and
   are validated at startup; invalid data fails loudly instead of falling back to defaults.
5. **Cost scales with buildings, households and shipments.** No per-tick per-agent inventory
   search, market scan or per-resident shopping trip. Every hot path has a stated bound and uses
   the existing spatial indices.
6. **Determinism.** Same save, inputs and tick sequence give the same result. Parallel folds use
   fixed chunks and ordered merges; ties break by stable IDs.

## Time and cadence

This section describes the current cadence. Its replacement is planned in
[`simulation.md`](simulation.md#sim-02-scheduler-refactor) (`SIM-02`).

### Clocks and day length

- **Operational clock:** travel, work, deliveries, consumption, wages and production. At 1×
  speed one game day is 24 real minutes (`seconds_per_day = 1440`), so one game hour is 60 real
  seconds and one game minute is one real second. Supported speeds are 0–32×.
- **Demographic clock:** the operational day count: one game day is one year of a resident's age
  ([ages](#ages-econ-69)). There is no schooling yet.
- The saved day duration is authoritative for an existing world; configuration supplies the
  default for new worlds. Day durations must be finite and at least 60 seconds.
- Trip estimators return physical seconds. Schedules convert them to operational minutes with the
  live day duration.

### Order of operations

`SimCore::step_frame` advances agents by one frame, then runs every authored minute the clock
crossed:

1. Each minute: the next queued private construction start, at most one per minute, and any
   construction site whose deadline falls in that slot completes
   ([`simulation.md`](simulation.md#deadlines-and-timed-events)).
2. Each whole hour: the **operational hour**: the pooled household hour (below), then the **hourly
   demand pass**: project planning, the household admission decision and the building actions'
   proofs ([`demand.md`](demand.md#cadence-and-handoff)). The households whose exit was claimed at
   their daily phase leave through the `departures` queue in slots 65–479, the admitted households
   are created over the hour by the `admissions` queue, and level changes and clearances are applied
   by their queues from slot 64 for clearances and slot 65 for level changes (`SIM-02-J`). 00:00 is an ordinary hour (`SIM-02-G`).
3. At 00:00, after the hour, the **calendar close**: the day's running totals become the
   budget report, the tax window rolls, road upkeep is charged from the rolling weighted road
   length ([road costs](#road-costs-road-101)) and
   the day's exit budget resets. It costs O(zones); the 00:00 hour still belongs to the closing
   day.
4. Each slot, after everything above: the **hourly phases** of the buildings, households and
   agents whose phase falls in it (`SIM-02-F`), then their **daily phases** (`SIM-02-G`), then
   at most one dirty cell-lot region (`SIM-02-H`) and the freight, housing, restock, visit and
   job request queues (`SIM-02-J`), then one chunk of the rolling road-length
   sum and one of the day's pollution and noise sweep
   ([`simulation.md`](simulation.md#snapshots)). Each entity has one hourly phase per hour,
   about 1/960 of the city per slot, and one daily phase per day, about 1/23,040. Readers see
   the environment grids the previous day's sweep finished at its last slot.

Household hour (`households/tick.rs`): count the households still arriving; logistics clock;
the commute-quote expiry. Freight, housing, restock, visits and job search are request queues
served each slot, except in the hour's seven queue-free slots, whose share the next slot serves
(`SIM-02-J`, `SIM-02-K`, [`simulation.md`](simulation.md#request-queues)).
The funding census is no longer part of the hour (`SIM-02-I`,
[`simulation.md`](simulation.md#pure-jobs)): its inputs are copied over each hour's first half,
it runs in steps over the second half, and it publishes at the next hour's first slot, just
before this pass, copying funded jobs and activity onto the buildings. Every reader that hour
sees that census; its copy is 31–60 minutes old when it publishes. Membership is a maintained
list of each household's members (`SIM-02-I`): each household recounts its members, car access, stock days, employed adults and expected wages at its own
hourly phase, a job change or a workplace's removal (`ECON-79`) also updates the household's employed adults at once, and
buildings' worker counts follow every job change.

Hourly phases (`nodes/sim/core/entity_phases.rs`): a building sets its activity floor from the
hour's census, produces and consumes its recipe inputs, and a farm or mine adds its output; a
service store then draws its sales and the building meters its electricity, a power plant
generating at the last hour's dispatch. A household recounts its members, buys services, meters
its electricity, consumes supplies, pays utilities and times out a stalled shopping leg; an
agent free to look for work queues its job search. Phases read the city totals of the last
finished hour: power dispatch and coverage, and the residents, store capacity and prices of
service sales. The hour's last slot folds the hour's own totals for the next hour (`city
hour`, `SIM-02-I`).

Trips do not leave when they are decided (`SIM-02-E`,
[`simulation.md`](simulation.md#deadlines-and-timed-events)). Freight carriers and shoppers leave
near a target slot in the hour ahead, in the least busy minute within 15 minutes of it, and a
visible service visitor leaves at the next slot (`SIM-02-J`). Household arrival carriers leave paced
from their household's creation: the actions slot (minute 3, slot 56) decides the admissions and
the `admissions` queue creates the households evenly over the hour that follows (`SIM-02-I` part 4,
`SIM-02-J` part 3). Each trip is then checked as it travels (every one to eight minutes, growing
with its time on the road) and settles when it arrives: a delivery, a store pickup, a shopper's
return or a household moving in no longer waits for the next hour. Leg timeouts still count
operational hours.

Daily phases (`nodes/sim/core/entity_days.rs`), each over the entity's own 24-hour window:

1. **Building:** the zoning compatibility check and its rezoning grace; then the bankruptcy check
   (a building that ended its last window in distress and is still negative), property tax,
   water, sewage and electricity bills, distress liquidation of a negative private budget, and
   business profit tax. Its daily accumulators then roll into the `recent_*` values.
2. **Household:** transfers, residential property tax, water, sewage and electricity bills; the
   ledger window closes and the next opens. The household then queues a housing review
   (affordability, relocation, eviction) and, if it may leave, claims its share of the day's
   exit budget.
3. **Agent:** the wage, paid while the workplace has paid fewer than its funded jobs in its own
   window.

The `housing requests` queue serves the housing reviews a few per slot, and the `departures` queue
removes the claimed exits, one a slot in slots 65–479, each walking the household's member list
(`SIM-02-J`). Wages read
the funded jobs the last hourly census copied onto each building; water and sewage coverage is
whether a provider settled operational in the last closed day. Complete commute quotes expire 24 workplace passes after they were added; bounded
network-only legs remain valid until their CCH or lane revision changes. Every payment also
posts into the calendar day's totals, which the close reports in O(1).

Demand never reads half-updated economy state. Buildings or households changed by a demand pass
take effect in the next operational hour.

### Schedules and departures

Work and freight timing are authored as minute windows in
`runtime_tuning.operational_clock`:

- `daytime_work` (commercial): arrive 07:00–09:00, leave 16:00–18:00, 15-minute reliability
  buffer.
- `three_shift_work` (industry, farms, mines, utilities): three arrival and departure windows,
  10-minute buffer.
- `school_day` (pupils and students, [schools](#schools-econ-78)): arrive 08:05–08:55, leave
  14:00–15:00, 5-minute buffer.
- Freight profiles `always_open`, `daytime_receive` and `early_morning_preferred` are soft
  preferences: deliveries outside the window pay a cost multiplier (1.10 and 1.05) and an ETA
  penalty.

Workers hold stable offsets inside their windows. Departure is
`target_arrival − estimated_travel − reliability_buffer`; the estimate is cached and refreshed
every `travel_estimate_refresh_minutes` (360), never re-queried per frame. A commute longer than
the morning leaves on the evening before, at the true minute (`PERF-15`). The target is today's
arrival until its window ends, then tomorrow's, so a true minute is today or already past: a
worker past it leaves at once, and a worker with an estimate of a day or more always does. A
departure that fits the morning is unchanged, and no rule moves a departure to spread a crowd. A
cached departure leaves
at its seed's slot of its minute, `floor(frac(seed/φ) × 16)` of the minute's 16 slots, so the
agents due in one minute plan over the minute instead of all in its first frame; the day's last
minute keeps slot 0. Rush hour emerges from overlapping windows.

### Trip arrivals (`PERF-40`)

A trip is checked when its agent gets where the leg ends, not polled while it travels
(`agents/tick/arrivals.rs`, `nodes/sim/core/trips.rs`):

- **Notes.** The agent tick notes an agent a trip check waits on (a freight carrier, a shopper or
  service visitor, an arrival carrier or drop-off driver) when its movement step or its parking
  commit enters a place where a leg ends: inside a building, in a dock or at a kerb stop, or at
  its target border node with no lane and no path left. Notes use the parking candidates'
  per-shard lists, are merged in agent order and become handles before anything removes an
  agent. O(1) a step on bytes it reads anyway, O(A log A) for A notes, no allocation a tick.
- **Checks.** `SimCore::schedule_trip_arrivals` drains the notes after the tick and schedules
  the owner's existing check at the next slot when it would settle the leg: `FreightCheck` for a
  carrier at its shipment's endpoint (a truck at a kerb stop at its stand's floor),
  `ArrivalCheck` for a carrier at its home or a drop-off done, `ShopperCheck` for a shopper where
  its leg ends, `VisitReturn` for a visitor whose visit ran its hour on the way. O(log S) an
  event, so a trip costs a fixed handful of events and a day O(trips).
- **Deadlines.** A freight check that finds its carrier on a leg re-arms at the slot after the
  hour tick that times the leg out (`leg_hours_left`); the arrival's check takes the shipment's
  one live event, so the deadline's event is a leftover. A shopping leg times out in the
  household's hourly phase as before; that phase also checks at the next slot a shopper it finds
  arrived with no check taken (counted as `shopper_arrivals_at_phase` in test builds). A visit
  that ran its hour on the way joins `AgentSystem::overdue_visits` and ends at the arrival.
- **Saves.** Notes are drained after the tick that takes them, after the frame's slots, at a
  frame's start and before a settled save (for notes an edit or undo takes between frames), so a
  save holds none, and nothing new is saved: an arrival after the load is noted by the loaded game's own steps, freight
  deadlines are saved events, shopping timeouts saved household state, and the overdue visits
  are rebuilt at the load from the travelling visitors and the pending `VisitReturn` events. A
  row an undo restores is noted as an arrival would be.
- **Outcome.** Deliveries, pickups and move-ins settle in the next slot instead of up to eight
  game minutes later (the poll's cap), and a freight leg that never arrives times out at its
  hour instead of at the first poll after it; `SIM-02` was recorded again.
- **Record** (2026-12-03, branch `perf-40` `e02c054bc` on `dev` `d2a6966df`, fresh, release
  `$TEST_BINARY`, P-cores, eight workers):
  - Check events a trip, the contract's 1x day (`trip:` phases, test builds only): freight
    checks 3.00 a dispatch at 10k and 2.93 at 30k (the arrival's check, the deadline's leftover,
    the same for the return), shopper checks 2.01 and 1.98 a trip, visit returns 1.96 and 1.99 a
    visit; 35,220 check events a 30k day, where `dev` polled 1.1 to 1.2 million (the analysis's
    32x days on the city before and after `ZONE-27`). Every check settles a leg except the deadlines' leftovers. Shopper and freight
    checks cost 260 and 131 ms a 30k day, almost all the pickup budgets' and return legs' route
    searches (23,391 and 10,929 searches at about 10.6 µs); the rest, settlement and leftovers
    included, is at most 27 ms.
  - `SIM-02`: all 56 envelope days move; envelope bands, invariants and money hold, trip
    failures stay 0, repeat, reload and 1 and 3 workers identical. Over the 14 days freight
    deliveries rise 0.5 % at 10k and 2.7 % at 30k and out-of-stock household-days fall 21 % and
    26 % (baseline workload; the fiscal-stress runs move within their noise). A diagnostic count
    (uncommitted) over days 5 to 17 of the baseline runs: at 30k `dev` picks up 84,967 purchases
    and fails 2,820 shopping trips by timeout or cancellation (3.3 %), the branch picks up 91,650
    and fails 1,088 (1.2 %); at 10k 31,400 against 32,045, with 108 and 136 failures. So the moved
    outcomes are trips the poll lost: a shopper who reached its store or home and left again
    before the next poll is never settled and times out (our reading; not traced trip by trip).
  - Timing level F against `dev` (each side on its own city): 30k 32x mean frame 4.11 to 3.92 ms,
    slot work 8.5 % less; 30k 1x mean 1.82 to 1.68 ms, the agent tick 9 % less; K22 level. The
    worst frames rise (32x unpreempted 10.7 to 15.9 ms, 1x 8.5 to 14.0 ms), all at minute 1, the
    commercial planning slot (`PERF-38`): the contract's planning hour alone costs 7.4 ms on
    `dev`'s city and 12.7 ms on this one, whose code it does not touch. Attributed the same day
    (`dev`'s and this branch's code each on both cities, five interleaved repeats): 6.9 and
    7.4 ms on `dev`'s city, 13.3 and 13.4 ms on this one, so the city costs it. Here 21
    households keep a personal-services budget the existing stores leave unclaimed, and each of
    the 1,647 free commercial lots' store proofs scans the category's index out to them (2,175
    proofs, 3.6 of 80 units claimed, all rejected for customers); on `dev`'s city every budget is
    spent and the empty index rejects a proof at once (`PERF-38`).

## Authored data

### Economy profiles file

`economy/profiles.toml` holds resources, economy profiles and `runtime_tuning`. It is loaded once
by `load_runtime_economy_catalog`, which validates and compiles it into the runtime catalog
(`definitions.rs`). Demand pacing lives separately in `demand/growth_profiles.toml`. Both files,
like `zoning/profiles.toml`, are compiled into the library (`TOOLS-15`): a shipped game has no
repository to read them from, and editing one rebuilds the crate.

Validation rejects non-finite or negative rates, wages, prices and stock settings, duplicate IDs,
invalid quantity units, freight batches on non-physical resources, oversized batches, and
processing or retail recipes that create net material mass. Each resource appears at most once
per port direction. A resource may appear on both sides for self-upkeep.

A `demand_sink` may state `home_level_min` (1 to 3, default 1): only residents of homes of that
level or higher buy it ([services](#services), `ECON-67`). Load failures, each naming the
profile: a value outside the range; a value above 1 on `basic_household_demand`, on any other
kind or on a sink whose resource is not a service; two sinks of one resource with different
values.

Resource `runtime_id`s are explicit, contiguous from 1 and persisted in saves: append new IDs and
never renumber. Profile runtime IDs are append-only by authored order. Import-only resources may
declare `import_unit_price_currency` until a producing profile owns their price. A service that
residents are seen visiting states `visits = true` ([visits](#services), `ECON-67`); the flag on a
resource that is not a service fails the load.

### Resource units and freight payload

Quantities are canonical per resource and compiled once. Production rates are per operational
day.

| Resource | Unit | Min. freight batch | Notes |
| --- | --- | ---: | --- |
| `household_supplies` (1) | kg | 40 | Retail basket; 1 kg per resident/day |
| `packaged_food` (2) | kg | 50 | |
| `grain` (3) | kg | 50 | |
| `coal` (4) | kg | 40 | Extracted from finite deposits; a power plant's fuel (`power_fuel`) |
| `health_essentials` (5) | service | — | Aggregate service capacity, never freight |
| `personal_services` (6) | service | — | Aggregate service capacity, never freight |
| `machinery` (7) | kg | 40 | Equipment and spare parts |
| `steel` (8) | kg | 100 | Made by `steel_mill_basic`, which owns the 3.2/kg price; a city without a mill buys it at the outside 4.0 |
| `metals` (9) | kg | 100 | Import-only, 6.4/kg reference price |
| `iron_ore` (10) | kg | 100 | Import-only, 0.4/kg reference price (`ECON-35` chain 1) |
| `components` (11) | kg | 100 | Made by `components_factory_basic`, which owns the 24/kg price; no import price (`ECON-35` chain 2, `ECON-47`) |
| `electronics` (12) | kg | 10 | Made by `electronics_plant_basic`, which owns the 83/kg price; no import price, export only |
| `logs` (13) | kg | 40,000 | Harvested from standing forest by `forestry_basic` ([forestry](#forestry-econ-82)), which owns the 0.10/kg price; no import price, so bought logs cost 0.10 x 1.25 = 0.125/kg; full loads of a truck and trailer only (`carrier = "combination"`, `ECON-47`) |
| `sawn_timber` (14) | kg | 100 | Made by `sawmill_basic`, which owns the 0.53/kg price |
| `pulp` (15) | kg | 100 | Made by `pulp_mill_basic`, which owns the 0.83/kg price |
| `paper` (16) | kg | 100 | Made by `paper_mill_small`, which owns the 1.85/kg price; no import price, export only |
| `furniture` (17) | kg | 100 | Made by `furniture_factory_basic`, which owns the 4.8/kg price; no import price, export only |
| `business_services` (18) | service | — | Sold by `office_small`, which owns the 40 price; bought by businesses, never freight |
| `peat` (19) | kg | 40 | Extracted from finite peat ground by `peat_field_basic`, which owns the 0.04/kg price; no import price, so bought peat costs 0.04 x 1.25 = 0.05/kg; a power plant's fuel (`power_fuel`, `ECON-51`); goes by truck and trailer (`carrier = "bulk_combination"`) |
| `dining` (20) | service | — | Sold by `restaurant_small`, which owns the 30 price; bought by residents of level 2 and higher homes, visited |
| `health_care` (21) | service | — | Sold by `clinic_small`, which owns the 60 price; bought by residents of level 2 and higher homes, visited |
| `car_services` (22) | service | — | Sold by `service_station`, which owns the 20 price, and `car_repair_small`; bought by residents of level 2 and higher homes, visited |
| `home_goods` (23) | service | — | Sold by `home_goods_store`, which owns the 30 price; bought by residents of level 2 and higher homes, visited |
| `printed_goods` (24) | kg | 100 | Made by `print_shop_small`, which owns the 6.2/kg price; no import price, export only (`ECON-84`) |
| `wall_elements` (25) | kg | 2,000 | Made by `element_factory_basic`, which owns the 1.8/kg price; no import price, export only; a batch above the van's 1,200 kg, so every load goes by truck (`ECON-84`) |
| Electricity | kWh | — | Utility layer; MWh in large displays |
| Water / sewage | m³ | — | Utility layer |

A shipment is capped by its resource's payload: `runtime_tuning.logistics.truck_payload_kg = 20000`,
or `combination_payload_kg = 40000` for a resource that ships by truck and trailer. The catalog
compiles it onto the resource measure and every port beside the batch (`payload_kg`), where the
planners, the funding quotes, the supplier index and the save's check read it in O(1); a batch above
its resource's payload fails the load. `shipment_batch_kg` is
the per-resource minimum and rounding quantum: a 400 kg order travels in one vehicle without waiting
for a full load. Quantization rounds down the smallest of requested stock, available stock,
affordability and payload, with O(1) arithmetic per candidate. A shipment of at most
`runtime_tuning.logistics.van_payload_kg = 1200` goes by delivery van, any other by truck: one
comparison when the shipment is created (`CarrierClass::for_load`), saved with it. The quote and the
timeout do not depend on the vehicle; the van's lane length and picture are in
[`vehicles.md`](vehicles.md#lane-length-by-body-class-traffic-38). A resource with `carrier =
"combination"` in `profiles.toml` goes by truck and trailer whatever its mass (`TRAFFIC-50`);
`"bulk_combination"` is the same vehicle and payload drawn with closed bulk bodies
([`vehicles.md`](vehicles.md#truck-and-trailer-in-its-lane-traffic-50)); any other word fails the load.
`logs` sets the first, with a batch equal to the payload: the vehicle never drives part loaded, and a
mill that cannot pay a full load and its freight orders none. `peat` sets the second and keeps its
40 kg batch, so a plant with a small store is still refilled, by a part load.
Vehicle volume is not modeled.

### Profile kinds

| Kind | Meaning |
| --- | --- |
| `processor` | Converts inputs to stored goods (food processor, machinery factory) |
| `store` | Retail goods sold to household shoppers (grocery, kiosk) |
| `service_store` | Aggregate service capacity (barber, pharmacy), on commercial land or, sold to households, on [industrial](#a-service-store-on-industrial-land-econ-85); it may need goods, no shipped one does ([goods](#goods-of-a-service-store-econ-81)) |
| `field_producer` | Player-drawn field or forest area; output and staffing scale with area (grain farm, log landing) |
| `extractor` | Player-drawn extraction area over a finite deposit (coal mine, peat field) |
| `utility_producer`, `utility_processor` | Power, water and sewage providers |
| `cemetery` | Jobs and electricity of a cemetery or churchyard; no inputs, outputs or sales (`ECON-74`) |
| `school` | Places, jobs and electricity of a school; no inputs, outputs or sales (`ECON-78`) |
| `demand_sink` | Household consumption profiles; not bound to assets |
| `unsupported` | Electricity fallback for occupied buildings without a recipe |

### Shipped catalog

At full operation, before staffing, input, stock, deposit and customer limits:

| Profile | Workers | Inputs per day | Output per day | Price |
| --- | ---: | --- | --- | ---: |
| `grain_farm_basic` | 2–6 by area | 0.1 kg machinery per ha | 20 kg grain per ha | 4.8 |
| `coal_mine_basic` | 5 per ha | 4 kg machinery per ha | 9,600 kg coal per ha | 0.1 |
| `peat_field_basic` | 1 per 10 ha, at most 12 | 0.05 kg machinery per ha | 400 kg peat per ha | 0.04 |
| `forestry_basic` | 1 per 10 ha of forest, at most 12 | 0.05 kg machinery per ha | 400 kg logs per ha | 0.10 |
| `food_processor_basic` | 24 | 600 kg grain + 6 kg machinery | 600 kg packaged food | 12 |
| `grocery_basic` | 15 | 200 kg packaged food | 200 kg household supplies | 27 |
| `grocery_kiosk` | 2 | 25 kg packaged food | 25 kg household supplies | 27 |
| `machinery_factory_basic` | 16 | 120 kg steel + 40 kg metals + 8 kg machinery | 168 kg machinery (160 net) | 20 |
| `steel_mill_basic` | 18 | 2,400 kg iron ore + 1,200 kg coal + 6 kg machinery | 1,500 kg steel | 3.2 |
| `electronics_plant_basic` | 20 | 60 kg components + 20 kg metals + 1 kg machinery | 80 kg electronics | 83 |
| `sawmill_basic` | 24 | 40,000 kg logs + 6 kg machinery | 16,000 kg sawn timber | 0.53 |
| `pulp_mill_basic` | 36 | 80,000 kg logs + 10 kg machinery | 20,000 kg pulp | 0.83 |
| `paper_mill_small` | 16 | 5,000 kg pulp + 6 kg machinery | 5,000 kg paper | 1.85 |
| `furniture_factory_basic` | 14 | 600 kg sawn timber + 1 kg machinery | 500 kg furniture | 4.8 |
| `personal_service_small` | 4 | — | 80 service | 20 |
| `health_essentials_small` | 6 | — | 120 service | 14 |
| `restaurant_small` | 6 | 50 kg packaged food | 90 service (dining) | 30 |
| `clinic_small` | 12 | — | 60 service (health care) | 60 |
| `service_station` | 4 | 8 kg machinery | 80 service (car services) | 20 |
| `car_repair_small` | 4 | 8 kg machinery | 80 service (car services) | 20 |
| `home_goods_store` | 8 | 100 kg furniture + 5 kg electronics | 120 service (home goods) | 30 |
| `power_plant_basic` | 20 | up to 10,800 kg coal + 4 kg machinery | up to 24,000 kWh (1,000 kW) | 0.20/kWh |
| `peat_power_plant_basic` | 20 | up to 24,000 kg peat + 4 kg machinery | up to 24,000 kWh (1,000 kW) | 0.20/kWh |
| `water_plant_basic` | 9 | 0.5 kg machinery | provider presence | 2.0/m³ |
| `wastewater_treatment_basic` | 12 | 0.5 kg machinery | provider presence | 1.5/m³ |
| `fuel_station_small` | 3 | 45 kg packaged food | 45 kg household supplies | 27 |
| `office_small` | 20 | 20 kg paper | 125 service (business services) | 40 |
| `components_factory_basic` | 16 | 130 kg metals + 80 kg steel + 1 kg machinery | 180 kg components | 24 |
| `print_shop_small` | 12 | 600 kg paper + 1 kg machinery | 540 kg printed goods | 6.2 |
| `element_factory_basic` | 16 | 2,400 kg sawn timber + 1 kg machinery | 2,200 kg wall elements | 1.8 |
| `machine_shop_small` | 6 | 45 kg steel + 15 kg metals + 3 kg machinery | 63 kg machinery (60 net) | 20 |
| `joinery_small` | 6 | 252 kg sawn timber + 0.4 kg machinery | 210 kg furniture | 4.8 |
| `bakery_small` | 8 | 200 kg grain + 2 kg machinery | 200 kg packaged food | 12 |

Wages are authored ranges for a job without schooling (80–100 everywhere but 50–70 barber and 70–95
pharmacy and restaurant); a job that asks for schooling pays its [level's factor](#job-levels-econ-35)
of that, and that section's table has each profile's shares. Each processor, store and service store but
the office also buys [business services](#business-services-econ-41) (`ECON-41`), 0.25 a worker a
day. The two water plants' workers are their full crews; they open
positions [by load](#utility-service-layer). Household demand sinks: 1 kg supplies, 0.10 personal-service
and 0.16 health equivalents per resident/day; in homes of level 2 and higher also 0.15 dining,
0.05 health-care, 0.10 car-service and 0.05 home-goods units (`ECON-67`).

**Why household supplies cost 27.** At 25 the grocery's business services, 187.5 a day at full
crew, left even a full grocery short of the [contest gate](demand.md#contest-rounds-econ-36), which
prices its food at the dearest receiving hour and asks for one more day's wage: no grocery opened
beside a farther one. In the small far district 26 fails as well and 27 passes. The grocery, the
kiosk and the gas station sell the one good at the one price (2026-12-23).

**Kiosk (`ECON-32`).** `grocery_kiosk` is the grocery's goods at a small scale: two workers (the
owner asked for one to three), 25 kg a day (12.5 kg a worker against the grocery's 13.3), the
grocery's price 27 and wages 80-100, the `daytime_work` and `daytime_receive` profiles, and
electricity idle 2 and operating 3 kWh a day (a fridge, a till and lights; about a quarter of the
grocery's 8/12, as its one lot cell is a quarter of the grocery's four). Its stock target is 4
days and its reorder line 2 days: the 2 days between them are 50 kg, one packaged-food batch, so a
kiosk orders 50 kg about every two days (with the grocery's 3 and 2 days it would order only once
down to one day). Freight has one vehicle type: the delivery is a box truck carrying 50 kg, at the
kiosk's door from the kerb lane, since a kiosk has no loading bay ([freight
yards](traffic.md#freight-yards-park-19-to-park-22)). The price stays the grocery's because a
good's price is read per resource in places (`price_by_resource` keeps the first seller's); a
dearer kiosk would need those readers moved to the seller's price first. The profile is appended
after every other profile, so no profile's runtime id moves. Which size of store opens is a demand
rule ([store sizes](demand.md#store-sizes-econ-32)).

**Small industries (`ECON-84`).** The print shop and the element factory make two goods nothing
in the city buys yet. The machine shop, the joinery and the bakery are the large factories' recipes
at a small crew, at their price; the first two work by day, the bakery keeps three shifts. The chain
model of the balance tests counts the largest producer of a good with several sizes. No asset binds
any of the five yet.

The reference chain is grain farm → food processor → grocery → households. Farms, mines,
processors and utilities consume machinery; the machinery factory imports steel and metals and
keeps 2 kg of its own output for upkeep. A profile without a matching asset cannot be built.

### Asset binding and failure states

- An asset stores one `economy_profile` reference; the profile defines behavior. Its workers come
  from the bound profile, and an asset's own `worker_capacity` is never read for it: the editor
  shows the profile's number and export drops the asset's (`TOOLS-38`). A building without a
  profile hires no one; its manifest `worker_capacity` is only shown. Household capacity and
  `flat_size_m2` remain asset metadata.
- Explicit farms and mines are industry-area assets placed by the player, followed by a drawn
  polygon within 10 m of the building.
- A **placed processor** (`ECON-66`) is a factory whose asset says `private_business`
  ([the key](asset_editor.md#v1-building-assettoml-schema)): the player chooses its site, a
  private owner runs it. It stands without a zone and a parcel, as a mine does, and has no drawn
  area. The simulation knows it by its zone `None` and its profile's kind `processor`
  (`EconomyProfileRuntime::runs_placed`, one comparison, no asset lookup), and it produces, hires,
  buys, sells and pays as a grown factory of its profile does. Growth and level changes never
  offer the asset. Placing refuses a profile that is no processor or that lacks workers, inputs,
  outputs, `freight_timing_profile` or `work_schedule_profile`: a site without a zone has no
  timing to fall back on.
  - The Industry menu lists it beside the farms and mines, and its price is theirs and the
    services': 2,500 a lot cell, paid once by the city when it is placed and not returned
    (8 x 7 cells 140,000, 12 x 7 cells 210,000). The firm's equity is its owner's.
  - The hover of every explicit building carries `warnings`, short notes on what the place lacks
    that refuse nothing. "N jobs, M people without work", while the last admission pass found
    fewer people without work than the profile has workers (O(1), a kept count). "no truck route
    to a border", for a profile that buys or sells goods, when no truck from a border reaches the
    door by the border tables freight quotes read. The quote reads the door's lanes on both sides
    of the road; the note reads the near lane alone when any of the profile's goods go by truck
    and trailer, which never crosses a lane to a door
    ([`traffic.md`](traffic.md), `PARK-49`). O(ports + lanes at the door), no sweep.
    - Limit: the route note is silent while the border tables are not of the present roads. The
      hourly planning prepares them, so it says nothing from a road edit to the next planning
      slot, and never while the game stays paused after one.
- **Missing asset:** the building becomes a *broken asset*: placement is preserved, it takes no
  part in the economy, and it recovers if the pack returns.
- **Missing profile:** the building becomes *economy-broken*: it stays visible but inert, and
  recovers if the profile returns.
- Nothing is ever silently remapped to another asset or profile.
- One building is one business today. Buildings with several tenants (shops behind separate
  doors, malls, flats over shops) are planned as `ECON-30` and not built.

### Runtime tuning

`[runtime_tuning]` holds trade multipliers, the startup treasury, transfer defaults and the
logistics, construction, fiscal, operational-clock, household and viability tables. Shipped
values are quoted in the sections that use them. City fiscal values become live
`CityFiscalPolicy` state ([fiscal policy](#fiscal-policy)).

## Money model

### Households

Households own the money for essentials. Net wages and transfers enter one shared budget;
shopping, utilities and residential property tax leave it. There is one budget per household,
never one per resident.

### Buildings

Each private commercial, industrial, field, extractor or privately operated utility building holds
an `operating_budget`. Sales, export receipts, liquidation receipts and private utility revenue
enter it; wages, input purchases, utilities and business taxes leave it.

- **Startup capital.** A new private business receives owner equity once, at creation:
  `max(full crew's daily wages × 7 + first imported input buffer, 500)`. A farm or mine receives its
  area-scaled payroll, utilities and opening inputs on its first area commit; resizing never adds
  equity. A placed processor receives a grown factory's equity when it is placed. Equity is capital, not revenue, and there is no refill.
- **City-owned facilities** (player-placed utilities and services) pay wages, construction and
  inputs from the treasury, deposit local fees into the treasury, and never enter the private
  bankruptcy loop.

### City treasury

One ledger, separate from households and buildings. It starts at `startup_treasury_balance =
500,000`; saved balances stay authoritative.

- **In:** income tax, household VAT, business profit tax, property tax, city-owned utility fees and
  [hospital fees](#the-hospital-fee).
- **Out:** road construction and upkeep by road type ([road costs](#road-costs-road-101): the
  2-Lane Road 15/m and 0.1/m/day), city facility construction and operation, and household
  transfers.
- The treasury may go negative for obligations other than transfers. A negative balance is a
  valid state.

### Road costs (`ROAD-101`)

A road's build and upkeep cost per metre follow its type (`simulation/network/road_types/cost.rs`,
one rule for the stroke preview, the commit, the in-place edit, the road builder's cost line and
the upkeep roll). The **weight** is in 2-lane-road units, so the 2-Lane Road at 50 km/h is
exactly 1.0 and the old flat constants stay the anchors:

```
weight = structure x (lanes x 0.4 x f(v) + median x f(v) + sidewalks + parking)
  f(v)       = 1 + (v_kmh - 50) / 50        (30 -> 0.6, 80 -> 1.6, 100 -> 2.0, 120 -> 2.4)
  median     = painted 0.05; kerbed grass or paving 0.1 + 0.1 x width_m
  sidewalks  = 0.1 per side with one: 0.2 both, 0.1 one (`ROAD-107`, D3), 0 none
  parking    = 0.2 per side with a parking lane: 0.4 both, 0.2 one (`PARK-05`), 0 none
  structure  = ground 1, bridge 3, tunnel 5 (the stroke's prepared class, its whole length)
  walkway    = structure x 0.25 (a footpath: no lanes, no speed)
build / m = 15 x weight      upkeep / m / day = 0.1 x weight
```

Lanes and speed multiply, sidewalks and parking lanes add, zoning costs nothing. `O(1)`, allocation-free.

| Type | weight | build / m | upkeep / m / day |
|---|---:|---:|---:|
| Walkway (2 m footpath) | 0.25 | 3.75 | 0.025 |
| 2-Lane Road, 50 km/h (bitwise the old 15 and 0.1) | 1.00 | 15 | 0.10 |
| 4-Lane Road, 50 | 1.80 | 27 | 0.18 |
| One-Way 1L / 2L, 50 | 0.60 / 1.00 | 9 / 15 | 0.06 / 0.10 |
| 1 + 1 residential, 30 | 0.68 | 10.2 | 0.068 |
| 1 + 1, 50, one sidewalk (`ROAD-107`) | 0.90 | 13.5 | 0.090 |
| 1 + 1 painted 1 m, 50 | 1.05 | 15.75 | 0.105 |
| 2 + 2 grass 3 m, 50 | 2.20 | 33 | 0.22 |
| 1 + 1, 80, no sidewalks | 1.28 | 19.2 | 0.128 |
| 2 + 2 grass 3 m, 100, no sidewalks | 4.00 | 60 | 0.40 |
| 2 + 2 paving 2 m, 120, no sidewalks | 4.56 | 68.4 | 0.456 |
| 2-Lane Road on a bridge / in a tunnel | 3.0 / 5.0 | 45 / 75 | 0.30 / 0.50 |

- **Build:** a stroke is charged its length times `build_per_m` of its weight (skipped in
  `benchmark_mode`); the preview's `build_cost` is the same number.
- **Changing a built road's type** (the user's decision, 2026-11-03): Road Properties charges
  the difference, `max(0, new weight - current weight) x 15 x` the road's length, and shows it
  on Apply ("Apply (+1,230)"); a cheaper type refunds nothing and undo keeps the charge, as
  undoing a road refunds nothing. A class change in place charges nothing
  (its upkeep follows the roll at once).
- **Upkeep:** the rolling sum folds `round(length_mm x weight)` per edge
  (`RoadUpkeepRoll`, "2-lane-equivalent millimetres", order-independent, `O(edges / slots per
  day)` per slot); the calendar close charges 0.1 per equivalent metre. A city of 2-lane 50 km/h
  ground roads folds exactly the old integers. Save format 112 renamed the five scheduler
  columns to `road_upkeep_*`.
- The `SIM-02` envelope cities hold only 2-lane 50 km/h ground roads: their daily records and
  treasury were byte-identical across the change (round RB3b), so no fixture was re-baselined.
- The walking proof's fix for roads without sidewalks (round RB3a) was timed on the isolated
  hourly phases at 10k only as a diagnosis on an unpublished snapshot (`PERF-13` blocks the
  published contract snapshot); it established no contract number.

### Fiscal policy

`CityFiscalPolicy` is the single live policy object, initialized from `runtime_tuning.fiscal` and
the transfer defaults, saved with the world and changed through the Economy Overview Policy tab
(`set_economy_policy_value`, clamped to authored bounds). Every tax and transfer call site reads
the live policy.

| Policy | Default | Rule |
| --- | ---: | --- |
| Income tax | 12% | Withheld from gross wages. An employer that cannot pay the gross wage pays neither wage nor tax. |
| Household VAT | 8% | Added to store purchases, reserved with the shopping payment and collected at pickup. Seller revenue excludes it. Business purchases pay none. |
| Business profit tax | 10% | At the building's daily phase, on `max(0, operating_budget − baseline)` after its window's flows; the baseline then resets. No loss carryforward; startup equity is never taxed. |
| Property tax | 2 / 25 / 35 per day | Per occupied home / active commercial / active industrial building, × 1.75 per level above 1. A farm, a mine and a placed processor pay the industrial rate; city-owned and other unzoned buildings pay none. |
| Unemployment benefit | 35/day | Per unemployed adult, for at most `unemployment_max_days` (30) |
| Pension | 35/day | Per elder |
| Child support | 30/day | Per child |
| Hospital fee | 0 (free) | 0 to 300 in steps of 10, for one treatment: paid by the patient's household when it is [healed in a bed](#the-hospital-fee) |

Daily budget history keeps separate buckets for each tax, each property class, each transfer and the
hospital fees.
Pending transaction taxes roll into the report at the daily close.

### Household transfer payments

Transfers are paid at each household's daily phase, before its property tax and bills and
before its housing review (`households/benefits.rs`, `SIM-02-G`). Unemployed adults are the
household's adults minus the members paid a wage in its 24-hour window, so a worker whose
insolvent employer could not pay draws the benefit at once. When the treasury runs short, slot
order decides who is paid.

- Unemployment benefit stops once every adult is employed (resetting the counter) or after the
  maximum duration. Exhausting it does not by itself cause departure.
- Pension and child support depend only on age composition and need no valid home. Child support is
  30 a child a day (`ECON-55`): with the benefit of 35 a jobless adult with one child has 65 a day for
  supplies of 58.32.
- Benefit and pension are 35 a day since supplies cost 27 (2026-12-23; 30 before): one member's
  supplies cost 29.16. The benefit stays below the lowest net wage, the barber's 52.80. Neither
  opens a level 2 home: a lone pensioner's income is 0.85 of its essential cost there, not 2.0.

#### Money source

Transfers come from the existing treasury and are cash-limited: they pay in full while the balance
covers them, pay the remainder when it does not, and never deepen a deficit. Admission treats
transfers as reliable only in proportion to treasury coverage of all current claims for
`move_in_benefit_treasury_coverage_days` (7).

## Outside world exchange (`OWA`)

The `OWA` is the external buyer and seller: a startup source of goods and households, a sink for
surplus, and a paid fallback for missing utility service. It is not a local factory.

- Trade requires at least one connected border road.
- Local supply is tried first; the `OWA` is used only when no valid local source exists.
- Prices are `catalog price × owa_import_price_multiplier` (1.25) for imports and × 1.0 for
  export bids. Imports always cost more than exports, so buy-and-resell is unprofitable.
  Freight-window modifiers apply to goods.
- There are no buying quotas, saturation or price decay. Physical delivery, payload, roads,
  labor, inputs, cash and stock limit trade.
- Only industrial-zone producers, explicit field or extractor businesses and placed processors
  (`ECON-66`) export. Stores and services never export inventory.
- Local buyers have priority: before exporting, a producer holds stock for reachable local
  buyers that can afford it, using the same batching, supplier index and route checks as inbound
  freight. Open inbound shipments already count toward a buyer's coverage.
- Export accumulation: output above a one-day buffer (after local holds and the producer's own
  input reserve) ships once a day's net output, rounded up to a batch and capped at one payload,
  has accumulated. Field and extractor buffers use current staffed output.

### Border connections and physical freight

Imports start at the fastest connected border node and drive to the buyer; exports drive to the
nearest valid border node. Border terminals accept every load at once. There is no per-border job
limit or queue, so road traffic is the only throughput limit (the former four-job cap was removed
on 2026-10-09). Utility fallback is a service purchase, not freight.

A border with no road left loses its trade at once (`SAVE-06`). Every edit that can take a
border node's last road, merge the node into another or drop it (the bulldoze, a ring's build
and removal, a road commit and undo) settles the shipments that name it, as a building's removal
settles its own: an open import refunds its buyer, a loaded export's cargo goes back to its
source, their carriers leave, and closed shipments naming the node leave the list. A shipment is
not moved to another border; later requests plan over the borders left. Undoing the edit brings
the road back, not the shipments: trade over the border starts again with new requests. The
check is `O(shipments)` per such edit. The save refuses a shipment that names a node it does not
keep, naming the shipment and node.

### Freight pricing

Each accepted contract stores a carrier quote:

```text
round_trip_vehicle_hours = cached_one_way_movement_seconds × 48 / seconds_per_day
freight_cost = dispatch_fee (4) + round_trip_vehicle_hours × vehicle_hour_cost (4)
```

- Local and import buyers must afford goods plus freight before stock is reserved. The seller
  receives the goods value; the carrier fee leaves the economy.
- Exports require gross sales above the fee and are credited net of freight on delivery.
- Failed inputs refund everything; failed exports earn nothing and pay nothing.
- The quote stays fixed through queueing, delivery and return. Queues and windows add no
  vehicle-hour cost.

## Households

### Representation and composition

- Households are explicit runtime records anchored to a residential home or a farm's single home
  slot. Linked resident agents are the authoritative membership; each household's cached
  counts are recounted from its member list at its hourly phase.
- Age groups: a **child** consumes and cannot work or shop; an **adult** works and shops; an
  **elder** shops and does not work.
- Composition is deterministic at admission:
  - at most two adults and two elders, and no child cap;
  - any household with children has an adult;
  - one-person households are an adult or an elder.
- Household size is capped by the home's `flat_size_m2`: 25 m² baseline, 22 m² per extra
  adult-equivalent and 12 m² per extra child-weighted member. It is not set by household
  capacity.
- A child-only household cannot hold a home.
- Arriving households receive 15 currency per member (at least 10) and 3 days of supplies.

### Household replenishment

`households/replenishment.rs`; `basic_household_demand`: target 5 days of supplies, reorder at
2.5, critical at 1.

- Checks run every 6 hours at a stable per-household offset hashed from home and household IDs,
  so households spread evenly over the check slots (`ECON-19`). A household at zero days may skip
  its offset if a store has stock.
- A sale is claimed only together with an eligible shopper. An eligible shopper is an adult or
  elder, in the home building, idle and not carrying another task, or else an adult at work near the
  end of its shift (`ECON-38` below). Otherwise the household waits for a shopper without reserving
  stock or money.
- Candidate stores must pass both directed trips, `Home → Store` and `Store → Home`, under the
  shopper's real trip planner. Walking proofs answer most candidates from cached pedestrian
  components with identical results.
- The household's census claimer comes first (`ECON-22` part C and part S step 1): the store
  whose receipts give it the most household supplies in the census last published (ties to the
  lower building index), written at the publication, saved in the household row (`supply_store`,
  save format 140) and kept in step as the reserved store (cleared when the store is removed,
  retargeted on a building remap, also in the census input copy). If it sells supplies now and
  the round trip passes, it is the only candidate: one round-trip test, no scan.
- Otherwise the quickest stocked stores replace nearest-first (`ECON-22` part S step 2): the
  ring scan of the hour's stocked-store index keeps the four with the lowest estimated trip
  seconds in the shopper's mode (car when the household's car can be borrowed now, else foot;
  the estimate the leg deadline reads), ties to the lower building index, among stores whose
  round trip passes; the purchase tries them in that order. A store is not estimated when its
  door-to-door straight line at the mode's top speed (`HouseholdTopology::max_commute_speeds`)
  cannot beat the fourth kept time, and the scan stops when the next ring's nearest point,
  less the home's and the largest listed store's centre-to-door offsets, cannot either. The
  kept stores equal a ranking of every stocked store by the same estimate (oracle test
  `quickest_store_scan_matches_a_ranking_of_every_stocked_store`). Cost per search: one
  estimate per store inside that bound and the existing inspection caps, no allocation (a
  stack shortlist, the worker's reused visit labels and trip scratch); the batch reads the
  stores' offsets once, O(stores). Measured before step 2 (round B2, the 10k | 30k
  baseline cities at day 17): shopping legs at the household's claimer 36.0 | 24.9 % (5.1 |
  5.2 % at any claiming store in round B1); the rest came from the nearest-first search, with
  30 | 76 groceries holding stock at the reading of 61 | 171 funded (`ECON-25`); zero-stock
  households 365 | 1,602 (B1 362 | 1,451; `dev` 409 | 1,847), `failed_terminal` 319 | 1,489
  (B1 311 | 1,293).
- A household waits for its car when that brings the supplies home sooner (`ECON-37`). When the
  shopper is at home and the household's car is out with another member, the dispatch reads
  `wait`, the car's return: the driver's shift end plus the driver's commute estimate, less now
  (`car_return_minutes`, from the scheduler's own seeded shift minutes and cached commute, all
  saved), in the trip estimates' clock seconds (`seconds_per_day / 1440` per authored minute).
  Without one (no live driver, no commuting job, no work schedule, or the driver off the shift
  and not on the road home: out on another errand, kept late, or the return time passed) the
  shopper walks now, as before. Else `walk` is the quickest store's time on foot from the usual
  search (the claimer's estimate on the claimer path; no store on foot is an endless walk), and
  when `wait < 2 x walk`, `drive` is the same search by car with the car taken as parked free at
  home, in the bay a driver arriving now would book (`ResidentMobility::assumed_at_home`; no
  free bay or no store by car walks). The household waits when `wait + 2 x drive < 2 x walk`
  (strict): it stays in `waiting_for_shopper`, no stock or money reserved, no failure counted,
  and its next hourly phase decides again with the clock moved on; a car back home makes the
  ordinary car trip, a late car (past its estimate) means walking. Nothing new is saved. Cost:
  O(1) for the estimate, plus at most one more store search (the same bounds as above) while
  the wait could still win. Unsaved counters since load in the `shoppers` query summary
  (`car_wait_work`), and each household row's `car_return_s` (or `car_return_none`, the cause).
- Waiting for the car is not failing (`ECON-37`). A household already in `waiting_for_shopper`
  whose car is still away with a return estimate, and whose hourly dispatch finds no store selling
  on foot or by car, stays there while it has supplies: no failure, no cooldown. At zero stock, or
  without an estimate, such a dispatch counts as a failure, so an empty wait ends with the pantry.
  The state is read alone: a household that waited for a member to come home counts too.
- The household decides again at the shopper's paced departure, up to 75 minutes after the
  reservation. When the car is out with another member then, however the trip was planned, the
  same comparison is taken to the reserved store. When waiting wins (strict), the stock goes back
  to the store, the money to the household and the day's spending ledger, the shopper to its own
  schedule, and the household waits for its car without a failure; otherwise the shopper leaves as
  before. Cost: O(1), plus at most one walk and one car estimate at a departure with the car away.
- An adult at work shops on the way home (`ECON-38`). A restock that would otherwise wait, because
  no member is free at home or for the car (`ECON-37`), goes to the first member in agent order that
  stands at work in its workplace, may shop, has no trip planned and has its shift ending within 60
  minutes (`households/worker_shopping.rs`), the period of a waiting household's dispatches. A
  member free at home goes first and at once, whoever is at work. The stock and the money are
  reserved as usual; the worker works on, leaves at the very slot the scheduler would have sent it
  home at (`agent_shift_end_slot`) and goes work, store, home. It leaves whatever the household's
  car does: the comparison at the departure is a home shopper's.
  - The store is the claimer when the way work, claimer, home exists, else the quickest by work to
    store plus store to home, in the worker's mode with the car where it stands
    (`ResidentMobility::chain_seconds`). A store is skipped when the two straight lines at top speed
    cannot beat the fourth kept time; the scan stops at a ring `r` when `r + max(0, r - D)` cannot
    either (`D` the line from work to home). With no store on the way the household waits as it would
    have, without a failure; a sale refused at the reservation is an ordinary failure.
  - A purchase cancelled while its worker is held (the store closed or removed, the household
    evicted) is refunded and the worker works on to its shift end. A job lost or a home moved
    meanwhile does not end the trip. A worker whose store is its own workplace picks up when its
    shift ends.
  - Nothing new is saved: the trip is the household row, the agent's plan and hold, and the
    departure event, as for a shopper at home. Cost: O(members) at a due phase or dispatch with no
    member free at home and at a wait for the car, and at most one more store search in the last
    hour of a shift. Unsaved counts since load in the `shoppers` query summary (`worker_trip_work`),
    and each household row's `from` (home or work; null for a home shopper on its way).
- An unaffordable full refill becomes the largest affordable partial basket; it costs at most the
  budget, also where amount times price rounds above it (`ECON-46`).
- The reservation moves stock and money; supplies rise only when the shopper returns home.
  Shopping owns both legs and the wait for pickup and delivery acknowledgement; the work
  scheduler skips it. A shopper at home waits there for its departure slot, picks up as soon as
  it reaches the store (VAT is collected then) and delivers as soon as it is home (`SIM-02-E`).
- Each leg's deadline is its travel estimate plus the authored allowance. A timeout before pickup
  refunds; one after pickup records a failure. After 3 failures the household enters
  `failed_terminal` and retries only on its normal cadence.
- States: `stable`, `needs_replenishment`, `waiting_for_shopper`, `shopping_to_store`,
  `shopping_returning`, `fulfilled`, `cooldown`, `failed_terminal`.

### Services

Service stores sell aggregate capacity each hour. Resident demand is capped by staffed capacity,
households are debited proportionally, and revenue goes to service stores by capacity share.
Since `SIM-02-I` this runs through a money pool (`households/service_sales.rs`): each housed
household pays at its hourly phase its members' share of the gross revenue the last finished
hour's residents and store capacity allowed, up to its budget; each store at its phase draws its
share of the pool the last hour collected, by the capacity it recorded in that hour, which sets
its activity for its electricity meter. Money a removed store did not draw carries into the next
pool. The pool is saved and counted with city cash by the money-conservation checks.

**Services by home level (`ECON-67`, 2026-12-24).** A resident buys a demand sink's service only
in a home of its `home_level_min` or higher. Shipped: `dining_demand`, `health_care_demand`,
`car_services_demand` and `home_goods_demand` state 2; no shipped asset is a restaurant, a clinic,
a service station or a home goods store yet. One comparison, no household state:
- **Never an essential.** A gated service is paid from what the essentials leave. The income test
  for a home level (`ECON-40`), the reserve days, admission, job choice and the store labour an
  arrival is charged read the sinks of level 1 only.
- **Classes.** Resident counts are kept by home class: class `c` holds the homes of level `c + 1`
  or higher, so class 0 is the count of all residents. `RuntimeEconomyCatalog::home_class_min`
  names a resource's class, one for all its sinks.
- **Pool.** The hour's end prices a resource on the residents of its class and sums the gross per
  class. A household pays its members' share of each class up to its home's: at most three terms.
  A family that moves down pays the lower home's share from its next phase. The collections are
  split between the resources by gross, exact while households pay in full.
- **Census.** The basket and each category's budget share are per home class, and a family's row
  carries its class. A category above it gets an empty account, which no ring index holds, so no
  claim visits it; the last category the class buys takes the remainder.
- **Planner.** The demand snapshot folds housed residents and affordable baskets by class; a
  resource's demand and unmet demand read its class. The setup fill of a prepared city knows no
  home levels and counts its residents for ungated goods only.
- **Cost.** O(1) more per household in the hourly payment, the budget walk and the snapshot's
  chunk; O(resources) at the hour's end as before; no allocation.
- **Saved** (format 144): the pool's class table `service_sales_classes` and the snapshot
  buffers' class counts.

**The four services in a grown town (`ECON-67`, round L8-T, 2026-12-24).** Scenes of
`service_town_cases.rs`: full row houses on streets off a main street, factories for their
residents, a level 2 row house in the pack (a test twin), free land for it and for shops, one test
building of each service. Families move up as in `ECON-52`. The assets are registered after five
days, so all waiting families move within a day, or after one, so they move as they come to pass.
The town of level 1 homes (451 and 682 residents, 218 and 304 families passing level 2's test)
started no store of the four in 60 days. The others, 60 days:

| Level 2 residents at the end, move | Restaurants: crews of 6 | Clinics: of 12 | Service stations: of 4 | Home goods stores: of 8 |
| ---: | --- | --- | --- | --- |
| 119, slow | 2 | none | none | none |
| 202, in a day | 3, **0** | 2 | 2 | 1 |
| 333, slow | 4 | 4 | 2 | 2 |
| 426, in a day | 4, 1 | 5 | 3 | 2 |
| 962, slow | 6, 4 | 10 | 4, 1 | 4 |
| 1,075, in a day | 6, 4, 2, **0** | 11 | 4, 2 | 4 |

- **Opening.** A first store opens on far less than half a crew's need: restaurants were started
  with 36 to 129 level 2 residents, the others with 84 to 267.
- **Money.** Every store with customers earned more than its costs from its tenth open day (151 to
  1,728 a day); none went bankrupt. No family left level 2 or failed its stay rule, with the four
  or without them; level 2 held 426 residents against 414 and 1,075 against 1,082 without.
- **One store too many, closed by `ECON-70` (2026-12-24).** The two restaurants marked 0 never had
  a customer and lost 30.9 a day of 3,465 in owner capital. A store in the pipeline is proven again in the
  [contest rounds](demand.md#contest-rounds-econ-36) and holds what the first round that funds it
  quotes. A restaurant is funded by one worker's few units from the nearest rings, so while level 2
  grew it held 8.1 of the 13.2 units a day needed, and today's proof, which had no fill bar, opened
  a second restaurant on the rest. The next census then gave the first store everything. Beside
  another store of its good, a new one must now fill half its volume there too
  ([demand](demand.md#contest-rounds-econ-36)). Run again over 60 days, the town of 202 has one
  store of each service with crews of 3, 2, 2 and 1, earning 536, 165, 153 and 154 a day after
  their tenth open day; the town that had 1,075 has 1,051 level 2 residents, two restaurants (crews
  of 6 and 5), a clinic (11), a service station (4) and a home goods store (4), all of them paying.

Permanent tests: the level 1 town, the town of 333 over its first 12 days with one paying store of
each service, and a town with 228 residents at level 2 on the day its stores open (`ECON-70`; in the
town of 202 the restaurant's goods, `ECON-81`, leave no second one to refuse).
`better_homes_services_report` (ignored) prints a scene day by day.

A service store's active worker slots follow its own funded census activity: the share of output
its reachable, affordable households reserved. A service itself has no inventory, freight, VAT or
liquidation.

#### Goods of a service store (`ECON-81`)

A service store may state inputs in kilograms. The restaurant (packaged food), the home goods store
(furniture and electronics), the service station and the car repair (machinery, as spare parts) and the small office
(paper) do; the rule's own tests stand on a test
catalog (`TestEconomy::GoodsBarber`). Each holds 4 days of its full crew's use, orders below 2 and
is critical below half a day, and receives by day. The store buys, stocks and pays for them as a factory
does, with the same code: orders below the reorder line, a local supplier first, else an import,
delivery at its dock or its kerb stop, inputs priced in its opening proof and in the census.
- **It opens without goods.** Its owner's equity holds the first buffer at the import price; it
  sells nothing until the first load is there. A positive `starting_inventory_days` on a service
  store fails the load.
- **Less goods, less sale; none of one good, no sale.** The capacity it records for the next hour
  is its staffed share times the scarcest good's share of an hour's need.
- **Goods are used for what it sold.** Its draw of the pool uses them for its share of full sale in
  the hour, not for what its crew, rounded up to whole workers, could have sold. Hourly production
  leaves a service store's stock alone.
- **It never sells beyond its stock.** The pool can hold money priced on a larger capacity than
  the store has left: its own of an hour before, or that of a store that ran out. A store with
  goods draws at most its recorded capacity and what its stock covers; the rest stays in the pool
  for the next hour, neither lost nor paid twice. Every share is of the money fixed at the hour's
  start, so the order of the stores does not matter. A store without goods draws as before.
- **Stock lines** follow the full crew, not the sales: a store with one worker holds the same stock
  as a full one and orders less often.
- **Cost.** O(inputs + outputs) per store-hour, no allocation, nothing more saved.

#### A service store on industrial land (`ECON-85`)

A business is run as a shop when its land is commercial, or when its land is industrial and its
profile's kind is `service_store` (`EconomyProfileRuntime::sells_as_shop`: O(1), no state, nothing
saved). `car_repair_small` is the shipped one: the service station's twin in volume, crew, parts and
price, with one trained mechanic (0 / 1 / 3 jobs), 4 + 16 kWh a day idle and operating and the
industrial land's property tax. A workshop hall of the Kuopio pack is one.
- **What reads it:** the hourly capacity and draw of the pool, the active worker slots, the visible
  visits, the planner's committed store capacity, the queued and constructing projects, the open
  shops of the growth bar, the asset editor's profile list and the `stores` query. On commercial
  land each of them reads what it read before.
- **What the land still decides:** the property tax, the construction hours, the use its projects are
  counted under and the growth slot. A repair on a free lot is proven by today's proof alone, so it
  opens only on demand no store holds; once queued it is proven again in the
  [contest rounds](demand.md#contest-rounds-econ-36) first, as any store.
- **One market with the station:** one demand, one capacity sum and one pool. Beside a store of car
  services a second of either kind needs 40 unheld units a day (`ECON-70`), 400 residents of level 2
  homes.
- **Visitors drive** to both shops and home again, even next door. Families with and without a
  car still pay for car services on the same terms. Neither the draw nor a missed visit moves money.
- **An asset** on industrial land may name a producer, a processor or a service store that sells to
  households; a store of goods and an office stay on commercial land.
- **Cost.** One comparison more in each reader. A store's proof is always priced (`PERF-45` spares
  factories alone), so an industrial lot that comes to a repair, as its first asset or after a
  factory's proposal there failed, costs one priced proof a planning pass while the city lacks no car
  service.
- **Town test** (`repair_and_station_share_the_towns_car_services`, 2026-12-27). Over 60 days,
  the station opens for 59 days and the repair shop for 60. The peak is two stores at 105 units
  of demand a day, with no excess stores, closures or days without customers after day ten.
  Distinct visitors fall from 128 to 20 at the station and from 36 to 3 at the repair shop.
  Since 2026-12-30 (`CIV-03`) the town has a school, a churchyard, a waste station and two streets more
  ([happiness](happiness.md#the-town-tests)). Since 2026-12-31 it is watched for 30 days: the station opens
  for 26 of them and the repair shop for 30, two stores at most, none closed and none without customers
  after its tenth day, 260 and 290 distinct visitors.
- **Commercial town without repairs** (`commercial_town_keeps_its_growth_record_without_repairs`).
  Its station receives 32 visits instead of 56. Days 3–6 match and days 7–14 change, moving the
  digest from `77355901b052ce6f` to `e047e0e929b57f9d`. Both runs deliver 82 local, 277 import
  and 289 export loads with no bankruptcies. With the same three services since 2026-12-30 (`CIV-03`):
  digest `c9f0127b25336a60` since the town has a hospital (`CIV-04`), `2c9f0397ef85703d` since ill workers make nothing (`CIV-04`; `1620353309713e65` since residents
  fall ill, `CIV-04`; `946458e170c5efe1` since dirty streets
  count, `CIV-10`; `1580e68b0566b2eb` since the trucks go to the
  nearest bins first, `TRAFFIC-65`; `30e5ebd087a6d368` with four
  trucks, `TRAFFIC-58`; `adc71c4ce64e9f47` with two, `TRAFFIC-61`;
  `2079c4b598815133`, `TRAFFIC-59`; `57d0dfffe602954d` before it, with 39 visits, 81 local, 277 import and 289 export loads), no bankruptcies.
  The manual `repair_town_report` prints the daily
  records with `METRUM_TOWN_REPAIRS=0 METRUM_TOWN_WARM=1 METRUM_TOWN_DAYS=12 METRUM_TOWN_DIGEST=1`.

**Landing record of the shops' goods (`ECON-81`, 2026-12-26).** Unprofiled release builds, the same
boot, level L on the frozen Kuopio city of 30,000 residents; the control is the landing of the growth
bars (`UI-21`). Each build made its own city.

| Row | Control | Shops' goods |
| --- | --- | --- |
| 1x, worst unpreempted frame (limit 8 ms) | 7.15 ms | 7.25 and 7.09 ms |
| 1x, mean | 0.952 ms | 0.973 ms |
| 32x, worst unpreempted frame (limit 8 ms) | 16.98 and 17.01 ms | 18.67 and 18.65 ms, missed (`PERF-48`) |
| 32x, mean | 3.811 ms | 3.892 ms |
| 32x, mean slot work | 1.394 ms | 1.464 ms |
| K22, click to acknowledgement | not timed | 8.43 ms |
| Economy contract | not timed | passed |

The worst 32x frame is the funding census at 00:31 in every run, 14.7 ms of slot work before and 16.7
after. The recorded `SIM-02` days all move and were recorded anew: over the 14 days of each city the
deliveries rise by 0.4, 0.1, 0.9 and 0.9 %; the two ordinary cities have no bankruptcy, as before, and
the two under heavy taxes 695 and 2,401 against 701 and 2,437. In the test town with the five factories
the shops buy all of their goods there, 2,200 kg in 25 days, and none closes. The full gate passed with
only the stale tree impostor test left out (`VEG-43`).

**Visible visits (`households/service_visits.rs`).** Services whose resource states `visits = true`
also schedule capped representative visits for visible city life; these never change accounting.
Shipped: `personal_services`, `dining`,
`health_care`, `car_services` and `home_goods`. A home of level 2 or higher draws over all five, so
its barber visits fall in other hours than with the barber alone, at the same expected rate, also
while no store sells the other four.
- **Draw** (`ECON-67`, 2026-12-24). At its hourly phase a household draws one visit at the summed
  rate of the visited services its home's level buys, by a stable hash of household, home and
  hour. Other bits of the same hash pick the service, each in proportion to its rate. With one
  visited service every draw is as before the flag.
- **Queue.** At most 64 requests wait and 64 are served an hour, for all visited services
  together. A request whose service has no store in the hour's front is not queued. A request does
  not name its service: when served, the slot it was queued in gives the same draw again, among
  what the home buys by then.
- **Store.** The hour's destination front has one list of stores per visited service. The visit
  goes to the quickest hosting store of its service in the visitor's mode by the same scan as the
  restock's (`ECON-22` part S step 2, its own eight kept, no claimer).
- **Car-only visits** (`ECON-85`). Only `car_services` sets `visits_by_car = true`. Loading requires
  `visits = true` and agreement among a store's visited outputs, since the trip names only the
  store. When served, the visitor must be eligible to take the household car under the shopping
  rule. Otherwise the request counts as `no_car` and ends without a retry or another draw.
  The search reads only car lists and ranks the outward drive after proving both directions,
  including the walks between doors and bays. If the car goes before departure, the visitor
  stays free at home; if the drive home is impossible, it walks home as any driver, and with no walk
  there it drives to the kerb by its door (`TRAFFIC-64`). Store profile and activity determine the mode without new saved state.
- **Cost.** O(visited services) a household-hour. The catalog compiles the rates and driving rule.
  The rule adds O(1) per request or departure and no allocation. Each car candidate uses at most
  two drive quotes within the existing scan cap. The sweep tests each building once per visited service.
- **Saved** (format 144): `household_destinations.kind` is 0 for a grocery store, else the runtime
  id of the visited service.

### Household housing affordability, relocation, and eviction

`households/relocation.rs`. Household poverty moves the household; it never downgrades the
building.

```text
household_daily_essential_cost = supply cost per day + service cost per day + daily utility charges
paid_supplies = (pantry stock + the basket a shopper has paid for) × supply catalog price
household_reserve_days = (household_budget − power arrears + paid_supplies)
                         / max(household_daily_essential_cost, ε)
```

Supplies the household has paid for are part of its reserve (`ECON-31`): a purchase turns cash
into pantry at the catalog price and leaves the reserve unchanged (less the VAT), and the reserve
falls as the family eats the pantry. Every reader of the reserve (staying, moving in, rehousing,
the residential upgrade's occupant check, displaced workforce matching and the destitute exit)
reads this one measure. O(1).

- **Staying:** `reserve_days ≥ stay threshold[level]` (0.5 / 3 / 6 days for levels 1–3).
- **Moving in:** `reserve_days ≥ move-in threshold[level]` (0.5 / 6 / 12 days), and the recurring
  income of [the income test](#income-test-for-a-home-level-econ-40) (`ECON-40`).
- After 2 consecutive stay failures (`stay_failure_days_before_eviction`), the household moves to
  the first affordable vacant home. Candidates are ordered by higher level, then shorter
  distance, then lower building ID, and found by chunk-ring search. A household that still
  passes may move only to a strictly higher level.
- With no affordable vacancy the household is evicted and becomes unhoused. Eviction cancels an
  active shopping trip through the normal refund rules and releases the shopper; once the
  household is rehoused, a member away from home and work goes to the new home after its
  current trip.
- An unhoused household with an independent member queues its rehousing at its hourly phase;
  the `housing requests` queue serves rehousings and the daily phases' housing reviews oldest
  first, a few per slot. Rehousing claims the highest affordable vacancy by level and lowest
  building ID, which the next hour's admission may already have taken (`SIM-02-J`).
- `unhoused_days_elapsed` counts consecutive settled days without a home. Demand's exit policy
  interprets it ([`demand.md`](demand.md#household-removal)).
- While unhoused, members keep their jobs and wages; residents at home wait in no building,
  and a resident away finishes its trip and waits where it ends
  ([`traffic.md`](traffic.md#one-walking-code-path-and-the-walking-speed-traffic-41-traffic-42)).
  An unhoused household buys no services. The record of a day counts a household unhoused only
  if it is unhoused at that midnight, so a household evicted and rehoused within the same day
  does not show in it.

#### Income test for a home level (`ECON-40`)

A home's level means wealth, but reserves only grow, so on savings alone every household that saves
reaches level 3 sooner or later. Moving into a home of level `L` therefore also asks for the income
that sustains it (`households/home_level.rs`):

```text
qualifies(household, L) = reserve_days ≥ move-in threshold[L]
                          and recurring_net_income ≥ income_ratio[L] × essential_cost(L)

recurring_net_income = gross daily wages × (1 − income tax)
                       + pension × elders + child support × children
essential_cost(L)    = members × essentials + home electricity + residential property tax at L
```

The essentials are `HouseholdEssentials`, the figures admission and `ECON-23` price a family with;
unemployment benefit and savings do not count. The ratios are
`runtime_tuning.households.residential_income_ratio_min_by_level`, shipped `[0.0, 1.9, 3.5]`: one
finite, non-negative entry per move-in level, at most three. Level 1 asks for no income. Level 2
asked for 2.0 until 2026-12-23: with household supplies at 27 a single adult on 90 has 1.92 (2.03
at 25), and the bar of 1.9 gives every household of the test's table the level it had at 25.

| Household | Income / essential cost | Level |
|---|---:|---:|
| Single adult, wage 90 | 79.2 / 41.2 = 1.92 | 2 |
| Single pensioner | 35.0 / 41.2 = 0.85 | 1 |
| Couple and two children, both 90 | 218.4 / 153.7 = 1.42 | 1 |
| Couple, both 180 | 316.8 / 81.4 = 3.89 | 3 |

- **Staying is unchanged** (reserve days only): the test opens a door and never evicts. It never
  changes a building's level by itself.
- **Families of shared homes** that pass wait in their home until growth builds a building of the
  level for them ([demand.md](demand.md#residential), `ECON-52`). Arriving families are offered
  first-level homes only: their starting reserves are below every other level's threshold.
- It holds wherever a household may take a home of a level: rehousing, the housing review's moves,
  the residential upgrade's occupant check and the workforce calendar's displaced households.
  Admission offers homes to arriving families by its own rule
  ([`demand.md`](demand.md#household-admission)) and does not ask it.
- The demand snapshot holds the answer as one bit per level (`income_levels`): of a displaced
  household its own, of a building the AND over its households, so an upgrade needs every household
  in it to pass. Both are folded by the function a move calls, O(levels) per household, under the
  fiscal policy at the fold; they are saved with the snapshot (save format 142).
- The calendar matches displaced households through one maxima tree per level, holding only the
  households that pass it: O(levels × U) to build and O(levels × log U) a claim for `U` displaced
  households, in reused buffers.

#### The eviction cycle of solvent families (`ECON-31`)

Before 2026-11-22 the reserve counted cash only. Shopping spends up to the whole budget on the
largest affordable basket ([household replenishment](#household-replenishment)), and the
housing review runs at the household's daily phase, right after its settlement. A family whose
shop came between its payday and its review met the review with only the settlement's credit in
cash, while its pantry held two to three days of supplies. The `SIM-02` envelope's evicted
families on `dev` 180f28bcc (traced at every review, eviction and rehousing) were all of this
kind:

- A family of four with one worker earns 79.20 net a day and nets about +61 from its daily
  settlement (transfers less bills); its essentials cost 129.16 a day (137.16 since supplies
  cost 27), so its income covers them. Its review found 61 in cash, 0.47 days against the level-1
  stay reserve of 0.5, two days running, and evicted it with no level-1 home it could move into
  on 0.47 days. Its next wage lifted it to 1.07 days and the hourly rehousing put it into the lowest-ID level-1 vacancy (in
  three of ten rehousings the very home it had left). Its next shop emptied the purse again:
  evicted every other day, unhoused one to seven hours each time.
- In the 30,000 baseline city ten evictions of seven such families (one family three times, one
  twice) between days 3 and 7; in the 30,000 fiscal-stress city two; none in the 10,000 cities
  on that build. Every evicted family's last 24 hours of wages and settlement covered its
  essential cost per day, every one had a pantry of 1.6 to 3.3 days, and most had a paid basket
  on its way home. Only an eviction in the day's last hours shows at a midnight record: the 3, 1
  and 1 unhoused households of days 4, 6 and 8 and the one of day 4 under fiscal stress.

Supplies counted as reserve end the cycle at its cause: the family's reserve no longer drops
when it shops, so a review after a shop reads what the family really holds. Rehousing was never
at fault: it applies the same move-in test (0.5 days at level 1) as the review that evicted, but
at the family's hourly phase, after its payday. Measured on the same four cities (release
envelope runs, `RAYON_NUM_THREADS=6`, the fix built on `dev` 180f28bcc):

| City | Stay failures | Evictions | Unhoused at midnights, 14 days | Records against `dev` |
|---|---:|---:|---:|---|
| 10,000 baseline | 104 → 0 | 0 → 0 | 0 → 0 | identical, all 14 days |
| 10,000 fiscal stress | 158 → 0 | 0 → 0 | 0 → 0 | identical, all 14 days |
| 30,000 baseline | 150 → 0 | 10 → 0 | 5 → 0 | from day 4: admissions a home apart until day 6, final households, residents, employed and vacant homes equal |
| 30,000 fiscal stress | 583 → 0 | 2 → 0 | 1 → 0 | from day 4: employed 417 → 425 and out-of-stock households 14,376 → 14,346 at the end |

Most stay failures were new families on days 2 to 5: an immigrant's starting cash (15 a member)
is under half a day of essentials (about 32 a member, 34 since supplies cost 27), its starting
pantry (3 days) is not, so a new family now passes its first reviews, and a family whose home goes
on its way in (`ECON-29`, [`demand.md`](demand.md#household-admission)) is rehoused at its next hourly phase
instead of waiting for a wage.
No reference violations, departures or trip failures in either build. Upgrade moves and the
residential upgrade's occupant check read the same reserve, so a family with a full pantry now
reaches a higher level's move-in reserve with fewer days of cash. In these cities that changed
nothing (the 10,000 cities' records are identical); a longer or richer city will upgrade some
families earlier.

Other rules that would answer the cycle, not chosen (for the owner's review of `ECON-31`):

- Count the pantry only in the stay comparison, and keep moving in, upgrades and the upgrade
  check on cash. Narrower, but the reserve then means two things, and an evicted family's
  rehousing still waits for a payday.
- Keep the cash reserve and let shopping keep the stay reserve in cash (buy only what leaves
  it). Smaller baskets and more shopping trips for the poorest families, so more trips and
  store traffic; the reserve still swings with every payday.
- Keep both rules and accept the cycle at the edge of affordability. Measured above: a few
  families unhoused for hours every other day in the 30,000 cities, never at the end.

### Farm households (`ECON-08`)

Each explicit farm provides exactly one household slot, filled by ordinary admission or
relocation. Resident adults claim on-site jobs first with zero commute and switch activity at
shift times without a road trip. Shrinking a field reduces jobs but keeps the household. A
bankrupt farm withdraws its vacancy; removing a farm leaves its family unhoused through the normal
lifecycle.

## Funding census (`ECON-17`)

`JobFunding` (`hiring.rs`) is rebuilt in every hourly workplace pass. It is the single
answer to "how much of this operation can run":

- **Capacities:** the largest workforce whose forecast recurring sales cover operating costs, and
  whose cash, usable stock and paid in-transit cargo cover working capital
  (`operation.rs`). Owner equity is capital, never sales.
- **Activities:** accepted recipe activity, as a share of full output. Sales-scaled stores,
  service stores, farms and mines produce, restock and staff to it.
- **Refill crew (`ECON-24`):** a sales-scaled store (`store` kind in a commercial zone; of the
  shipped profiles only `grocery_basic`) staffs the smallest whole crew whose staffed output
  exceeds its sales (`sales_store_crew`), at the same activity. That is its sales rounded up to
  whole workers, except where they land exactly on a whole crew: there the census funds one more
  worker. Staffed to its sales alone, such a store holds its shelf where it is and never
  recovers from a dip (round M1b: 12 of 15 grocery workers made exactly the 160 units a day of
  160 residents, and the shelf sat near 16 against a target of 480). The extra worker refills the
  shelf at the full staffed rate and, once the shelf holds its target, the store produces its
  sales. It is an ordinary funded job: the census funds it only while the plan with it pays (every
  smaller plan keeps the same activity, so a store that cannot pay it keeps the crew its sales
  need), it opens and closes with the sales, never with the shelf, and the
  [workforce calendar](demand.md#workforce-calendar) and new-store plans read it like any other
  job. The refill goods are stock, not a recurring cost: the plan buys inputs for its sales. O(1)
  per store. A crew a fraction of a worker above its sales still refills, in proportion to that
  fraction (one resident short of a whole crew of the shipped grocery: 1 unit a day).
  Round M1c's rule (one worker above the sales between the reorder line and the stock target)
  opened and closed that job with the shelf; its worker's family then lost its wage, and the
  calendar never charged the job, so the scarce-labour expansion ended one adult short.
- **Customers:** stores claim their output in rounds of rising ring (`ECON-22`, below): in each
  round every store with room, in stable building order, claims from the nearest reachable
  households within the round's ring cap around its own chunk, with exact directed shopping
  access (`reserve_consumer_outputs` → `ConsumerMarket::claim_reachable_in_rings`,
  `customers/routing.rs`), from after-tax wages and the transfers the treasury pays after
  housing and utility costs. The unemployment benefit counts while it is paid (`ECON-25`): the
  budget walk (`ConsumerBudgetTerms::budget`) claims it on its running treasury in settlement
  order, for a housed family's adults without a job while `unemployment_days_elapsed` is below
  `unemployment_max_days`, and a short treasury pays less and counts what it pays. It is income
  the family spends at its store every day; when it ends, the claim leaves in the next census.
  Savings count when they last (`ECON-73`, decided 2026-12-24, reversing `ECON-25`'s choice to
  leave them out): with `gap = members × basket − (income after bills, not clamped at zero)`, a
  family with a gap whose cash pays it for `customer_savings_days` (7) has the whole basket as its
  budget, and counts for all its members; with less cash it counts by its income. The cash is the
  household's money before the transfers the walk pays it, and the gap holds the bills its income
  leaves open. The reason: such a family buys all it eats at the till, so a census without its
  savings staffs the stores below what they sell. In the ageing starter town, where a pensioner has
  35 a day against essentials of about 41, that was 18 units a day, and the shelves ran empty.
  A family whose income pays its basket is counted as before to the bit. `customer_savings_days`
  is authored in `[runtime_tuning.households]` of `economy/profiles.toml`. O(1) per household in
  the existing walk, no state; the demand snapshot folds every household afresh each hour, so a
  family that crosses the line needs no mark. The last round has no
  cap, so there is no distance limit: a household is claimed by a near store with room, and by
  a far one only when no nearer store had room. Service stores keep their own step.
- **Business buyers:** business buyers claim inputs from local suppliers in recipe order, with
  jointly checked financing (`customers/business.rs`). Suppliers of buyers that cannot pay are
  withdrawn; cyclic groups resolve in stable building order (`hiring/closure.rs`).
- **One share expression (`ECON-22`):** a store's activity is its customers' share of its full
  output. For an output with no staffed business need, the provisional share and the joint proof
  both compute it as `min(quota as f32, full) / full` (`household_units`, `output_share`), so an
  unchanged household quota never reads as a lost customer and costs no second closure pass. An
  output businesses need keeps the provisional `(household + business) / capacity`, and a
  business service (`ECON-41`) its aggregate share. O(1), no state.
- **Up-front proofs:** an operation gets a zero ceiling before the first pass when it cannot fund
  one worker, or when its best possible revenue per unit of activity does not exceed its
  cheapest possible purchased inputs. The best revenue counts every net output at the better of
  the local and export price. The cheapest input takes the cheapest authored seller or the
  outside price, at the site's goods multiplier. These prices are fixed for the census, so full
  replay could never fund such an operation either. Its suppliers then lose that possible buyer
  through customer propagation, which prepares the business layout itself when a pass ended
  before validation. A loss-making dependency cycle therefore resolves in two censuses at any
  length (`ECON-13-C`).
- **City services:** they use their explicit fiscal funding limit. Unfinished and inactive
  private employers advertise no live jobs.
- **Unfunded shoppers (`ECON-28`):** the households its copy holds and, from the same budget walk,
  the residents of housed families with an adult whose wage it does not count (no job, or hired
  since the family last counted its wages) whose basket the family's budget, the unemployment
  benefit included, leaves unfunded. The
  [workforce calendar](demand.md#workforce-calendar) charges their store labor, and that of
  every family that arrived after the copy, until a census funds them. O(1) per household,
  derived with each census and never saved.

**Claims in rounds (`ECON-22`).** The household-claims step (`census_household_claims`,
`hiring/claim_rounds.rs`) runs passes over the buildings with ring caps of 0, 1, 2 chunks
(512 m), then doubling while the cap is below the widest household index's extent in chunks,
then one pass with no cap: at most log2(extent) + 3 passes, 8 for an 18 km city. Each consumer
store is in one of three stages between passes:

- **Open** (no accepted claim): it claims its whole output, nearest first, from the households
  with budget left in rings 0 to the cap, then today's financing decision. Accepted, it is
  full (every consumed port at its output, done) or holds a partial claim. Refused, its claims
  go back exactly; refused at full output it is done for the census (more customers cannot
  help), otherwise it claims again at the next cap.
- **Held** (a partial claim): it keeps what it holds and claims only the missing units, from the
  rings past the cap of its last accepted claim up to the new cap (it took everything it could
  reach inside that cap); the pass with no cap scans from ring 0 again. Financing decides on
  the total; a refusal leaves the held claim and its financing standing (the funded workers,
  activity, headroom, import plan row and shares, import memo). A top-up that finds nothing
  new skips financing. A store never releases and claims again what it holds.
- **Done:** full, refused at full output, or not a live consumer store.

A household is left unclaimed only when no reachable store has output and financing left, as
before. Inside one cap the lower building index claims first. Determinism: fixed caps, building
order, the index's own ring and bucket order, no sort. The ring range is a parameter of the
household index's existing ring traversal (`ReachableBucketIndex::scan_nearest_in_rings`); the
extent is its member envelope, fixed for the census. A top-up's commit appends its receipts after
the owner's held ones (`accept_adding_for`).

Slices: the step's cursor runs over passes x buildings and the stages are census scratch, so
nothing is saved; a census in progress is recomputed whole on load, as before. The first pass
counts every row's work, later passes only the stores still claiming. The quote replay
(`HouseholdQuotes`) records the sequence of (pass, building) quotes with each quote's rings and
asked units, and the rejected-quote memo's key carries the rings. Cost per census: O(buildings +
passes x consumer stores) calls, each O(1) when no budget is left in reach, plus the claim
visits, which the economy performance contract counts.
Measured (round B1, the 10k | 30k baseline cities at day 17, `metrum-game query SAVE
stores|shoppers`): claimed supplies units beyond a 10 minute walk from their claimer 0 % |
0.03 % (`dev` 14.7 | 51.6 %), mean 2.5 | 2.4 min; unclaimed units 742 | 3,226 (790 | 3,360);
funded groceries 61 | 171 (47 | 134), pharmacies 40 | 120 (13 | 36), barbers 41 | 120
(12 | 34); employed 6,722 | 18,725 (6,648 | 18,546); claim work over the load and two
censuses 33,162 | 97,640 households visited (33,108 | 97,464) in 8,704 | 26,538 claim calls.

**Claim tags and class masks (`ECON-36` round A).** The census also leaves two products on the
customer book, which nothing but the tools and tests reads yet. Each household account (household
x consumed category, beside its funds) carries a tag, the claim pass that first claimed it in
this census (255 for a whole claim of the staffing sweeps, so it ranks last), and the funds its
accepted claims hold; the book keeps the census's pass count. Only the household-claims step's
accepts write them (`household_claims.rs`, whole claims and top-ups alike; a refused claim
changes neither, the planner's accepts never touch them); the claims' reset clears them with the
funds, and they live and die with the receipts, never saved. At the census's publication each
category's two mode indices get class masks from the tags (bit `min(tag, 63)`, none while the
account holds nothing; an index rebuild sets them again), and a debug check asserts that every
account's held funds equal its receipts. `ReachableBucketIndex::scan_class_in_rings` visits the
members of given classes in the ring order of `scan_nearest_in_rings`, pruned by the class masks
alone, not by availability, and stops at the components' last class member. Costs: O(1) per
accepted claim, O(H x K) for the masks at publication, 17 bytes an account.

**Contest rounds (`ECON-36` round B).** A store the planner proposes is proven in the census's
own rounds when today's proof refuses it ([demand](demand.md#contest-rounds-econ-36)). The
customer book gives such a proof, in contest round `a`, first the free budget of rings 0 to the
census's cap of pass `a`, then the **contested claim**: the households the class visit finds in
those rings with a class above `a` (`ConsumerMarket::claim_contested`, the free claim's reach test,
visit stamp and ring order, both modes), each giving at most what its held funds afford at the
store's price, when the census first claimed the account in a later pass than `a`. Those units
move from the account's held funds to its free funds and are claimed there; the journals of a
quote, a revalidation and the planning pass keep the held funds beside the free ones, so a
rejection and the end of every pass restore the book bit for bit (the test builds' live-book
fingerprints after each pass include `tags` and `held`). The class masks are not touched in a
pass: a stale bit costs one visit. A release of an incumbent's receipts (a replacement's proof)
gives each account its receipt back in full, less what contests have moved off that account in
this pass (`customers/contested.rs`), so budget a contest has moved to a new store is not brought
back twice; without a contest the release is exact for every receipt. A new store proven in round
`a` is Open in pass `a` of the next census and claims, after every older store's turn, what is
unclaimed in those rings: the budget the proof contested is what the census then offers it.

**The gate rule.** The census finances a household claim at import prices of its own hour, while
the proof may quote a cheaper local source at the proof's hour. A store the census refused there
would lose the contested households to the top-up of the store that held them, so a contest proof
must also pay its own plan at that gate **plus one worker's daily wage**:
`OperatingCosts::for_plan`, the census's own cost function, with the proof's workers, activity,
utilities, tax and carrier quote and with inputs at the dearest receiving hour, the import tariff
times max(1, the freight profile's `outside_window_cost_multiplier`), and the profile's average
daily wage, which the census pays every worker, the first one included
(`SiteSupply::pays_census_gate`). It is one comparison a proof, O(recipe ports), with no state. A
store proven on free budget is proven as before: nobody else claims its households.

The margin is for the units a census quotes the store later: wages, and so the households' budgets,
move with the staffing the store changes itself. A store on the gate's edge would then be refused
outside the receiving window (without the margin the starter town opened a second grocery on 26.0
units against about 25.9, refused every second night). A contest store keeps its claim at every hour
while the sales a census quotes it fall short of the proof's by less than one daily wage at the
same carrier fee.

A limit is open (`ECON-36`): the book can hold less for a store than the next census gives it, and
offer the difference to the next lot. It happens in three ways.

- A proof in round `a` holds only that round's budget, while the census gives the open store the
  later rounds' budget too. Since the rounds come first for a store in the pipeline
  ([demand](demand.md#contest-rounds-econ-36)), this also holds for one that today's proof would
  have funded on more free budget from farther rings. In the starter town's first four days no
  accepted store had anything left to claim in a later round.
- A store accepted with a part crew takes only that crew's share of the output, while the census
  claims the whole output for it: the starter town's second grocery took 53 of 137.6 units with 4
  workers in the hour it was accepted.
- A new store on free budget (phase 1) holds only its free quote, without what the census moves to
  it from later rounds.

Cost of a round: a contested visit is O(1) plus an ordinary claim's reach test; a round walks only
the rings inside its cap, and the caps double. The book counts contested households visited and
contest proofs quoted (`contest_work`, monotonic like `claim_work`; `metrum-game query SAVE
stores`).

Hiring, daily payroll, worker shedding, store output, construction viability and household
admission all read this census. Each census copies every building's funded jobs onto it
(`funded_job_capacity`, saved). A worker is paid at its own daily phase while its workplace has
paid fewer than those jobs, bounded by the physical workplace, in the workplace's own window
(`SIM-02-G`). Service stores and explicit work areas release the workers whose phases come after
their funded jobs were paid; other unpaid workers quit after 2 unpaid days.

Costs: market aggregation is O(B·ports + households·categories) in fixed parallel chunks.
Household and supplier claims commit serially through the existing component and chunk indices.
Pending household purchases reduce authoritative balances immediately but defer downward
availability-index updates until owner acceptance. Rejection of an ordinary quote restores only
balances; releasing an incumbent still publishes restored eligibility immediately and rolls it
back on rejection. Thus a pending index can overestimate availability but cannot hide a buyer.
Repeated queries check balances before routing. With `Q` resource queries and `S` staged accounts
in a proposal, deferral can add at most `O(Q*S)` candidate checks; it adds no route queries or
allocations and avoids tree updates for rejected purchases. `Q` follows proposal recipe size,
not city population. Acceptance and enclosing transaction rollback publish exact eligibility.
Consumers read capacities in O(1).

## Labor

### Buildings demand labor

Workplaces expose funded job slots and fixed authored wage ranges. There are no dynamic wages.
Work schedules come from the profile or zone (`work_profile_by_zone_type`).

### Ages (`ECON-69`)

Residents are born, come of age, move out of their parents' home, retire and die by their age in
days (rounds AE-A1 to AE-A3b); new families still come from the border.

- **Birth day.** `day − age`, given on the day its household is created, in the four places an
  arrival becomes a household (at its door, beside its car, at a drop-off, unhoused when its home
  went), O(members). Vehicles, arrival carriers and agents spawned outside admission have none
  (`NO_BIRTH_DAY`, `i32::MIN`).
- **Age.** Drawn evenly from the member's saved `schedule_seed`: an adult 18 to 64, an elder 65 to
  the day before its death age, a child `max(0, a − 52)` to `min(17, a − 18)`, `a` the age of the
  household's youngest adult, so that adult was 18 or older at the birth and lives until the child
  is grown. The death age is 70 to 90, from the same seed (`death_age`), not saved.
- **Saved** (format 145): the agent columns `birth_day`, `education`, `schooling` and `job_level`,
  7 bytes a person (`education` and `job_level` are [job levels](#job-levels-econ-35), `schooling`
  the [school days](#schools-econ-78)); `household_member_requests`, the queues of deaths and of
  grown children moving out as agent handles, in order; and the day totals' counts of lives.
- **As built (round AE-A2): the daily phase.** After its wage, a resident with a birth day has its
  age compared once (`HouseholdSystem::age_resident`), O(1), O(members) on a change:
  - a child of 18 becomes an adult: its household is recounted and its car's custody republished, so
    the new adult may drive; its next hourly phase looks for work. Its schooling is what it earned
    at school; a [university student](#schools-econ-78) stays in the child group until 22;
  - an adult of 65 has its last wage, loses its job, then becomes an elder, and its household is
    recounted. The job goes first because the workplace's and the household's counts follow workers
    of working age only. One inside its workplace goes home as any worker whose job ends there; one
    held to shop on its way home still shops (`ECON-38`). The pension starts at the household's next
    daily phase;
  - an elder at its death age joins the `deaths` queue, once. Its household's children of 18 come of
    age first, whatever the order of the phases (students go on while another adult stays): an
    adult who arrived with a child 52 years younger may die on the child's eighteenth birthday, and
    no household is ever left with children only.
- **Death.** The queue is served with the departures, in the hour's removal window, two residents a
  slot (19,968 a day). One in a trip, held for one, shopping, or out with the household car goes back
  to the tail; one idle at home, or with no home and in no trip, dies: it leaves the city's records,
  and its household is recounted, O(members). The last member's household leaves as a departing one
  does: its home is free, its car goes and its money leaves the city (`DepartedHouseholdCash`), at
  the cost of a departure's index remap.
- **As built (round AE-A3a): births.** After its age (`HouseholdSystem::bear_child`), an adult of 20
  to 39 is due a child one day in twenty, by the hash of its `schedule_seed` and the day: one
  expected child per adult per life, so births replace the dead at most. A due child is born when
  the household has a home, holds at most two adults and fewer than six members:
  - the flat's size is not read. A family may outgrow its home, up to six people; the shipped flats
    hold two, so with the admission rule nine births in ten would fail;
  - a third adult is a grown child at home, which has no children there, so no parent will be the
    one to move out from its child;
  - the child stands inside the home, with `birth_day` the day, the household's car and no access to
    it, and the household is recounted. Its own daily phase starts the next time its handle's phase
    comes. It has no cost or gift of its own: child support, upkeep and supplies follow the new
    member count.
  - O(1) per resident a day, O(members) on a birth; nothing is allocated but the resident.
- **Refused births counted** (`BirthTotals`): the day's due births that did not come, each at the
  first test it failed (no home, a third adult, six members), for the running and the last closed
  day; `births_day` logs the closed one after the day's births. They are not saved: a loaded city
  counts from zero.
- **As built (round AE-A3b): moving out.** A household keeps two adults. After its births, the
  youngest adult beyond them (the latest birth day, ties to the lower handle; an elder is no adult)
  asks at its daily phase to move out, if it has a job (`HouseholdSystem::request_move_out`): O(1),
  O(members) in a household of more than two adults.
  - **Service** (`serve_move_outs`): the `housing requests` queue's slots, with what its rehousings
    and reviews leave of the slot's 64, so their order and share are as before. The request is
    tested again; a refused one is dropped, and the person's next daily phase asks again.
  - **Home:** the first vacancy an arriving family would be offered
    (`BuildingAllocator::arrival_vacancy` from the hour's applicant seed): a basic home, never one
    of a higher level. It is claimed when the person's equal share of the household's money and
    supplies, alone in it with its own wage, passes the ordinary
    [move-in test](#income-test-for-a-home-level-econ-40).
  - **The new household** is a newcomer's in every counter. The share leaves the old household and
    the two parts add up to the bit; unpaid electricity stays with the parents. A wage already paid
    in the open 24-hour window goes with the person, so neither home draws a benefit for it. The
    job, birth day, handle and trip stay. Its car is decided at the parking publication, as every
    new household's; the parents keep theirs.
  - **Where it is:** the household's own member move ([`PARK-51`, `PARK-54`](traffic.md#recovery-park-02)):
    indoors at the old home it stands in the new one, on foot or at work it goes there next.
  - **Busy:** shopping or visiting, held for such a trip, out with the household car or walking
    from it, or in a household without a home: it stays until a later day. The daily phase comes at
    one time of day, so a person who has the car out at that hour each day waits for a day without it.
  - A due child comes only to at most two adults, so the youngest beyond two has none, and no parent
    moves away from its child.
  - Cost: O(members + sizes x log V) a request, O(1) in a slot without one; nothing is allocated but
    the household's record.
- **Moves counted** (`MoveOutTotals`): the day's requests, those moved and those refused, each at the
  first test it failed (no job, busy, no home, too little to take along, no longer the youngest),
  for the running and the last closed day; `move_outs_day` logs the closed one. Not saved.
- **Measured** over a hundred days of the starter town (now checked in
  `a_town_lives_a_hundred_days_and_its_books_stay_whole`, `CODE-45`;
  184 homes, no free residential land): 337 of 487 due births came (0.69; 0.62 before moving out),
  554 deaths, 404 comings of age. Of 1,561 requests 72 moved, 968 found no home (0.1 homes stand
  vacant on average), 322 were busy, 199 had no job. 7.9 % of households hold three adults or more;
  2.1 residents a home. In a full town the freed homes are few and go to arriving families first
  come, first served.
- **Closed by `ECON-73`: the groceries of an ageing town ran low.** Over two years of the starter town the two
  groceries make about 1.5 % less than the town eats (381 of 387 units a day around day 150), their
  shelves fall from some 650 units to 45 by day 120 and stay there, and 1 to 10 homes a day stand
  without food although they have money: the store has nothing left when they ask. The same towns
  with residents who never age hold 1,000 units and make exactly what is eaten. The shortfall came
  with aging (round AE-A2), and in the producer town the shelves drained before this round too, more
  slowly behind a third grocery (518 units on day 32 and 115 on day 272, against 561 and 45 now).
  The cause was the [census](#funding-census-econ-17): it left out what families buy from their
  savings, on average 11 of some 390 residents, pensioners most of all. With their savings counted
  (2026-12-24, the same two years, before -> after): the last year's stores make 394.6 of 395.3
  units eaten a day (382.5 of 389.2), empty pantries with money in the last year 725 -> 0, the
  lowest shelf after day 20 is 364 units, and the crews are permitted below the need on 431 -> 4 of
  the days after day 20 on which the stores are not both full. On those four one store is at its
  15 workers and the residents counted through the day pass the day's end by two or three, 0.1 of a
  worker at most. On 84 days the town eats more than two stores can make; the shelves carry it. Two
  further groceries opened on day 632, at 417 residents, and none after (one on day 617 before).
  A town whose residents never age keeps its homes, residents and jobs on every day.
- **The long-run towns (round TWN, 2026-12-24, `tests/growth_scenario.rs`).** A town that ages
  loses some workers once, one working life after it fills, and then keeps the rest. Both town
  tests compare the two halves of the run from 47 days (65 - 18) after the day the town is full:
  the second half's mean residents and employed are at most 2 % below the first's.

  | Town | Full on day | Mean of | First 30 full days | First half | Second half |
  |---|---|---|---|---|---|
  | Starter, two years | 9 | residents | 392.9 | 389.4 (-0.9 %) | 394.8 (+1.4 %) |
  | | | employed | 238.3 | 231.7 (-2.8 %) | 234.9 (+1.4 %) |
  | Producer, one year | 8 | residents | 400.4 | 389.6 (-2.7 %) | 391.7 (+0.5 %) |
  | | | employed | 244.3 | 233.7 (-4.3 %) | 232.2 (-0.6 %) |

  - The step's cause: the settlers arrive at working age, so the first retirements come in one
    wave. The full town starts with 74 to 76 elders and has about 94 from its third month on (82
    to 103 in single months). They keep their homes until they die, no home is free and no land is
    left, so no worker replaces them. All but 5 or 6 adults have a job, and 15 to 25 jobs in 256
    to 259 stand open: homes limit the town, not jobs. The tests print the step, with no bar.
  - Single 30-day means of the employed spread by 7 to 8 (one standard deviation, 3 %), too much
    for a bar of 2 % between two of them.
- **Counts.** The day totals count comings of age, retirements and deaths, saved with them;
  `death_requests_hour` logs the hour's service and the deaths still waiting at its end.
- A resident without a birth day never ages, so hand-built fixtures keep their people.
- **As built (round AE-V1a): what the player reads.**
  - **The day's counts** (`CityDayTotals`, saved for the running and the last closed day): born, died,
    arrived, departed, came of age and retired, in residents, each posted O(1) by the mutator that
    does it. Arrived counts a family's members when its household forms, the one way in from outside
    the city (`admit_carried_household`); departed counts the members a household leaves the city
    with (`remove_households`). A death is in died only, a move out inside the city in neither. So
    the residents, those without a home among them, change over a day by
    born + arrived − died − departed; the hundred-day town test asserts it every day.
  - **Population page** of the Economy Overview (`get_population_overview`): the residents of housed
    households by age group with count and share, their mean age, and the six counts of yesterday,
    the deaths with those [without care](#illness-and-hospitals-civ-04) and [where the dead were buried](#cemeteries-econ-74). One parallel pass, O(residents), made once a second and only while the page is the visible one;
    a household waiting for a home is not in the bars.
  - **Inspectors:** a person's age in whole years ("none" for a vehicle or a family on its way in);
    on a home's People page a line a household with its members' ages, oldest first, for the first
    twelve households.

### Illness and hospitals (`CIV-04`)

Residents fall ill, stay home and recover, sooner in a [hospital](#the-hospital) bed. As built in rounds
ILL-1, ILL-1b, ILL-2a, ILL-2b, ILL-2c, ILL-3b, ILL-4 and ILL-5. Care is free unless the player asks a
[fee](#the-hospital-fee) for it.

- **Falling ill.** Once a day, at its daily phase, a well resident with a birth day falls ill with a
  chance of 1 in 100, an elder of 3 in 100. The chance is doubled, once, by heavy smoke at home
  (`smoke_full` of the [happiness](happiness.md) numbers) or an empty pantry, and halved when the
  household is served health care. The draw is a hash of the resident's seed and the day
  (`illness_draw`), so the same city always has the same ill.
- **Its end.** An illness ends at the next daily phase in a staffed hospital's bed, else by itself after
  five days. The numbers stand in
  `[runtime_tuning.illness]`, the chances in 10,000.
- **Death** (round ILL-5). An illness that ran its five days without being healed, at home or in a bed of
  a hospital without half its staff, kills a resident of 65 or more with a chance of its age less 60 in
  100: 5 % at 65, 15 % at 75, 25 % at 85 (`dies_from_age`, `dies_years_over`). The draw is a hash of its
  seed and the day of its own (`untreated_draw`). Its bed is given up, and it joins the `deaths`
  queue as [one at its death age](#ages-econ-69) does: a grave, a hearse, one of the day's deaths. Until
  the queue takes it, idle at home, it is well for every other rule.
  - One who is at its death age that day, or past it, is queued by its age and not drawn.
  - **The last to raise a child is spared**: an elder with a child under 18 in its household and no
    grown member younger than itself. Arriving families are drawn so that their youngest adult lives
    until the children are grown, and nobody else would be left with them. It gets well.
  - Students of 18 or more come of age when no one else grown is to live on with them.
  - Measured 2026-12-31 (deaths without care a day for each 1,000 residents, 0.83 worked out for a town
    without a hospital): the starter town without its hospital 0.90 (225 of 4,255 deaths in two years,
    24 % elders), the hundred-day town, which has none, 0.70 (27); the starter and the producer town
    with their hospitals none in two years. In the hundred-day town the dead waited 0.20 hours in the
    queue in the mean and 1.05 at most.
- **Who is ill** starts no trip to work or school. At work or school it goes home; on the road it ends
  its trip as ever and then goes home. Without a bed it still shops, visits services and fetches food aid.
- **Work** (round ILL-1b). An ill worker keeps its job and its wage, nobody is hired instead, and what
  its employer makes falls by its share ([throughput](#building-throughput-depends-on-staffing)): farms,
  mines, works, stores, service stores, power, water and sewage plants. A church serves
  [food aid](#food-aid-econ-62) at the speed of those who are well. Jobs, hiring, dismissal,
  payroll, the census, orders of inputs and level changes read the jobs held. So does a school's
  half-staff rule.
- **School** (round ILL-1b). A pupil's or student's [school day](#schools-econ-78) does not count while it
  is ill, and it keeps its place. An illness healed within a day costs one day of eleven, one that ends
  by itself five; school asks nine and a university three of four. Who recovers in the morning goes to
  school at once and may be late.
- **Happiness.** "Ill without care", -8 from the second day on ([the cause](happiness.md#the-causes)).
- **State.** `Agent::ill`, one saved byte: 0 for a well resident, else the day of its illness, 1 to 5
  (`ill_day`), with bit 7 (`AMBULANCE_CALLED`) for who waits for an [ambulance](#the-ambulances).
  The day totals (`CityDayTotals`) count who fell ill, who recovered, who died without care and who,
  with a home, passed a daily phase ill since an earlier day without a bed (`ill_without_bed`), saved with
  them; who leaves the city or dies of age while ill is in neither the recovered nor the dead without care. The third is counted
  where the queue takes a resident younger than its death age, which only an illness queues, so it is
  part of the day's `died`; one drawn on the eve of its death age and taken after midnight counts as
  dead of age. `Building::ill_workers` is not saved: it
  changes where an illness starts or ends and where an ill person gets, loses or leaves a job, and is
  counted after a load; `assert_worker_counts_match_assignments` holds it to a recount.
- **Cost.** Falling ill, recovering and the draw to die: O(1) a resident a day, one hash, and O(members) for
  one drawn to die; only a draw below twice the
  usual chance reads a smoke cell, the pantry and the services. Staying home: one byte read where the
  schedule of a resident inside a building is looked at. Happiness: one walk of a household's members
  a day. The ill workers of a building: O(1) a change, one subtraction where its hour is made. No
  search and no allocation.

Five town tests without and with illness, from one build (2026-12-31, round ILL-1, before it cost any
output or school day). The means are of the days from day 10 on; ill is the share of the residents ill
at once.

| Town, last day | | Mean happiness at the end | Unhappy families | Treasury | Jobs filled, mean | Ill, mean | Export / import loads |
|---|---|---|---|---|---|---|---|
| Starter, 731 | without | 57.3 | 0 of 173 | 478,817 | 211.4 of 233.0 | 0 | 5,177 / 3,715 |
| | with | 56.6 | 0 of 173 | 476,046 | 209.7 of 232.6 | 6.5 % | 5,144 / 3,698 |
| Producer, 731 | without | 30.0 | 173 of 185 | 392,800 | 227.7 of 258.9 | 0 | 7,259 / 3,501 |
| | with | 28.7 | 171 of 182 | 351,229 | 224.0 of 258.6 | 9.1 % | 7,178 / 3,445 |
| Commercial, 14 | without | 54.3 | 5 of 378 | 1,000,085,083 | 616.2 of 616.8 | 0 | |
| | with | 54.0 | 8 of 382 | 1,000,085,142 | 618.2 of 619.2 | 5.8 % | |
| Repair, 37 | without | 53.0 | 2 of 1,089 | 1,000,856,514 | 1,744.2 of 1,748.2 | 0 | |
| | with | 52.2 | 16 of 1,103 | 1,000,845,093 | 1,746.5 of 1,750.4 | 4.5 % | |
| Garden, 2 | both | 50.0 | 0 of 1 | 443,852 | 0 of 146 | 0 | |

- The garden town has one family for a day, so nothing can show in it.
- In the producer town 8.0 residents fall ill a day, half as many again as its 295 younger residents
  and 81 elders would at the usual chances: smoke and empty pantries double the chance for some. Its
  food processor sells 8 % less (6.91 for 7.54 million) at 8 % less payroll: it holds 15.4 of 24 workers
  for 16.8 before, in a town with 7 residents fewer in the mean.
- In the hundred-day town 724 fell ill and 502 recovered, 8.1 % ill at once; the others left the city,
  died or were still ill at the end. Every day the test holds that nobody is ill for more than five
  days, and that who has been ill for a day is neither at work or school nor on the way there.

What the lost work and school days cost, from one build (2026-12-31, round ILL-1b): before, an ill worker
still made its share and an ill pupil's day counted. The means are of the days from day 10 on. Output is
what all workplaces make in a day at catalog prices, supplies what the food processors and stores
make; short of food are the families with less than a day of it at the day's end, and without food those
with none. Schooled is the share of those who turned 18 with secondary schooling.

| Town, last day | | Output a day | Supplies a day, kg | Families short of food, mean | Without food, mean and most | Treasury | Schooled at 18 |
|---|---|---|---|---|---|---|---|
| Starter, 731 | before | 59,742 | 351 | 0.02 | 0 and 0 | 476,456 | 98.5 % |
| | after | 56,605 | 338 | 7.11 | 4.30 and 19 of 173 | 389,192 | 88.2 % |
| Producer, 731 | before | 54,990 | 381 | 0 | 0 and 0 | 351,602 | 98.2 % |
| | after | 50,924 | 358 | 9.00 | 5.19 and 22 | 215,748 | 86.3 % |
| Commercial, 14 | before | 143,191 | 713 | 0 | 0 and 0 | 1,000,086,078 | 16 of 16 |
| | after | 140,139 | 706 | 0 | 0 and 0 | 1,000,084,947 | 16 of 18 |
| Repair, 37 | before | 432,178 | 2,084 | 1.00 | 0.18 | 1,000,847,639 | 98.9 % |
| | after | 428,318 | 2,053 | 1.07 | 0.18 | 1,000,850,816 | 90.8 % |
| Garden, 2 | both | 0 | 0 | 0 | 0 and 0 | 444,225 | nobody |

- These towns have no hospital. One runs short of food for it: its stores sell what their crews refill, and with 4 to
  7 % of the workers ill that is less than the families eat. Nothing is softened for it.
- Three town tests did not hold without a hospital (2026-12-31; with one, see [the fee](#the-hospital-fee)).
  `starter_town_funds_industry_services_households_and_city_for_four_years`, then over two years, wants no family without food in its
  last year and finds 1,897 family-days.
  `producer_town_grows_and_funds_its_firms_households_and_city_for_two_years` wants no bankruptcy: one of
  its food processors closes on day 227. `starter_mine_restocks_and_pays_workers_from_sales` wants the coal
  mine to earn money in its last 90 of 180 days: it earned 1,678.0 without illness, lost 64.5 with illness
  that cost no output, and loses 4,127.4 now.

#### The hospital

A hospital is a city service that has beds as a school has places. As built in rounds ILL-2a (the
building, its jobs, its ambulance bays) and ILL-2b (patients).

| Profile | Name | Beds | Workers | Jobs asking higher / secondary / none | Electricity, idle + operating kWh a day |
| --- | --- | ---: | ---: | --- | ---: |
| `hospital_city` | Hospital | 60 | 60 | 30 / 50 / 20 % | 20 + 100 |

It works the `daytime_work` schedule at basic wages of 80 to 100 a day, so a full crew costs 130.5 a
worker a day.

- **A hospital** has `service_class = "healthcare"` and a profile of the kind `hospital`. One function
  (`hospital_rule`, beside `school_rule`) refuses either without the other at export, in
  `metrum-asset check` and at placement. Its profile states `beds`, jobs, wages, `job_shares` and
  electricity; one without beds or jobs, or with inputs, outputs, sales or a utility, fails the
  catalog's load, and so do `beds` on another kind. The city pays it as it pays a school.
- **Its jobs follow its patients**: one for each bed held, at most its workers
  (`positions_for_people_served`, which gives a school's jobs too; O(1)), read by the hourly census.
  They serve households in the order in which adults choose jobs, and a hospital with more staff
  than funded jobs lets workers go as a school does.
- **A bed** (`Agent::care_building`, `households/care.rs`). At its hourly phase an ill resident idle inside
  its home without a bed asks for one and gets it at the hospital with a free bed that is the quickest on
  foot from its home, ties to the lower index, with no distance limit: the schools' search
  (`HouseholdSystem::quickest_place`). A resident without a home asks for none. With no free bed in the
  city it asks again the next hour. A new hospital is seen from the next hourly sweep on.
- **The way there.** One patient in three waits for an [ambulance](#the-ambulances). For the others the
  bed keeps no hours: the patient sets out at once by its schedule, on foot, by
  bicycle or in the household's car, as to work. It lies there (`ACTIVITY_CARE`) until the bed ends, does no
  shopping from the moment it has the bed, and its family's other rules stay.
- **Healing.** At a daily phase in the bed, after the day's school day, the patient is well when the
  hospital has at least half the workers its patients fund: `2 × workers ≥ min(patients, its workers)`,
  the schools' rule, by the jobs held. In a hospital without them the illness runs its five days.
- **The end of a bed.** `AgentSystem::set_care` ends it when the patient is healed or its five days are over,
  and when a patient not yet in the bed loses or changes its home or still sits at home at its next daily
  phase, so that nobody waits for good; it asks again. A death and a household that leaves give the bed up
  with the resident. The hospital's demolition ends all its beds, and the undo returns them. Whoever is inside or on the
  way goes home as the pupil of a demolished school does. A patient lying in its bed keeps it when its home
  goes or its family moves, and goes to the new home once healed.
- **The number of patients** (`Building::patients`) counts the beds held, those of patients on their way
  among them. Like `enrolled` it is not saved: it is counted from the agents after a load and an undo
  (`count_pupils_and_ill`), and `assert_worker_counts_match_assignments` holds it to a recount.
- **Saved** (format 158): `agents.care_building`, and the hospitals of the destination front as kind −2 of
  `household_destinations`. A bed of a resident who is not ill, or at no building, is refused.
- **Cost.** The ask: one byte a resident an hour, and for the ill without a bed the search among the
  hospitals inside its bound, or O(1) with every bed taken. A slot with a request sums the hospitals' free
  beds once. A city without a hospital does nothing. Healing: O(1) a patient a day. No allocation.
- **Its bays**, one for each of its ambulances, are in [`vehicles.md`](vehicles.md#hospital).

Three towns without and with a hospital that their player places beside the main street on the first day,
from one build (2026-12-31, round ILL-2b), with free care. The hospital costs their surplus.
Beds, staff, ill and the hires and departures of staff a day are means of the last 365 days, of all 180
in the mine town. Family-days without food are of the last year (mine town: all 180 days). Schooled is the
share of those who turned 18 with secondary schooling.

| Town, days | | Without food, family-days | Bankruptcies | Treasury at the end | City's balance, last 365 / 90 days | Ill at once | Beds held, mean and most | Staff | Hired / left a day | Schooled at 18 |
|---|---|---|---|---|---|---|---|---|---|---|
| Starter, 730 | without | 1,897 | 0 | 388,749 | 139,281 / 30,215 | 6.7 % | | | | 89.7 % |
| | with | 0 | 0 | 39,320 | -27,852 / -66 | 1.5 % | 4.7 and 16 | 4.9 | 1.23 / 1.25 | 100.0 % |
| Producer, 730 | without | 2,335 | 1 | 215,375 | 51,963 / 33,149 | 9.3 % | | | | 88.1 % |
| | with | 79 | 0 | -300 | -1,164 / -95 | 2.3 % | 8.3 and 28 | 7.6 | 1.21 / 1.22 | 99.7 % |
| Mine, 180 | without | 1,085 | 0 | 494,018 | 49,852 / 18,326 | 8.0 % | | | | 7.5 % |
| | with | 1 | 0 | 361,378 | -60,277 / -22,195 | 2.4 % | 8.0 and 28 | 7.2 | 1.47 / 1.45 | 5.6 % |

- The coal mine earns 1,479.0 in its last 90 days with the hospital, and loses 4,127.4 without.
- The producer town's treasury is empty with it, 411 below nothing at the lowest; the starter town's holds
  still at 39,000. A [fee](#the-hospital-fee) pays for both.
- The jobs follow the patients hour by hour, so of a crew of 5 to 8 about 1.2 to 1.5 come and as many go in
  a day; nearly all who go stay in the city.

#### The hospital fee

As built in round ILL-4.

- **The policy** `hospital_fee`: the price of one treatment, 0 to 300 in steps of 10, 0 ("Free") in a new
  city.
- **Paid** in `live_illness`, when a daily phase finds the patient healed in a bed: `min(fee, what the
  household has)` goes from its budget to the treasury. It is never pushed below 0, owes nothing and is
  treated all the same. An illness that ends by itself costs nothing, in a bed of a hospital without staff
  too. O(1) a healed patient.
- **Books.** The day totals sum the fees (`hospital_fees`); each closed day's entry of the budget history
  has them as a part of its income, the line "Hospital fees" of the Budget page and the sum beside the
  slider. All three and the policy are saved (format 158).
- **Happiness** has no cause of its own for it ([why](happiness.md#the-causes)).

What it does, from one build (2026-12-31, round ILL-4). The starter town has its hospital from the
first day and runs 730 days; the served town, a commercial town of row houses with room for level 2
homes and a treasury that cannot run out, runs 120. Families a day are means; broke are the patients
whose household paid less than the fee.

| Town, fee | Treasury at the end | City's balance, last 365 / 90 days | Fees a day | Patients healed | Broke, of them with nothing | Families moved down a level | Without a home, a day | On food aid, a day | Without food, a day | Unhappy, a day | Mean happiness |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Starter, 0 | 39,320 | -27,852 / -66 | 0 | 3,605 | | 0 | 0 | 0.00 | 0.00 | 0.00 of 172 | 57.6 |
| Starter, 140 | 506,637 | 204,756 / 50,789 | 687 | 3,602 | 62, 2 | 0 | 0 | 0.01 | 0.00 | 0.00 | 57.6 |
| Starter, 150 | 548,097 | 228,841 / 40,819 | 744 | 3,647 | 71, 3 | 0 | 0 | 0.01 | 0.00 | 0.00 | 57.7 |
| Starter, 300 | 1,090,897 | 510,905 / 124,051 | 1,477 | 3,714 | 268, 11 | 1 | 0 | 0.03 | 0.00 | 0.00 | 57.7 |
| Served, 0 | 1,000,429,450 | | 0 | 492 | | 14 | 0 | 0.00 | 0.68 | 2.41 of 244 | 54.6 |
| Served, 140 | 1,000,486,906 | | 571 | 493 | 10, 1 | 14 | 0 | 0.00 | 0.68 | 2.52 | 54.5 |
| Served, 300 | 1,000,575,742 | | 1,199 | 495 | 32, 1 | 14 | 0 | 0.02 | 0.68 | 2.47 | 54.4 |

- **Nobody is caught in a loop.** In the ten days after a fee of 140 took all it had, a family of the starter
  town was without food on 0.000 days and fell ill 0.08 times, against 0.29 times for the mean family;
  at 300 the figures are 0.000 and 0.26. Of about 1,900 families that lived there in the two
  years 9 were emptied twice at 140 and none more often; at 300 42 twice, 11 three times and one four times.
- The towns of the three tests have a hospital from the first day: the starter and the producer town with
  a fee of 140, the mine town with free care, which its treasury can pay. The producer town ends with 598,869
  (-300 without a fee), a balance of 68,094 in its last 90 days and no family without food; 84 of
  6,548 patients were broke. The coal mine earns 1,479.0 in its last 90 days. Both tests hold.
- `starter_town_funds_industry_services_households_and_city_for_four_years` ran two years until
  2026-12-31. It holds in food, money and firms, and failed over two years at its last bar: residents and
  employed of its second half at most 2 % below its first half's. At a fee of 140 they are 2.8 % and 3.7 % below, at 150 4.9 % and 5.7 %; with free
  care +0.1 % and -0.6 %, without a hospital -0.6 % and -0.8 %. The fee is not what shrinks it: no family
  moved down or lost its home, 172 of 173 homes are taken at any fee, and the means of 60 days swing between
  318 and 376 residents with who is born, dies and moves in. The residents of four years are 347.8, 340.0,
  340.9 and 348.3 at 140 and 354.6, 342.9, 341.2 and 350.9 at 150. The halves of three years differ by -0.9 %
  and -0.8 % at 140 and by -3.4 % and -3.6 % at 150, those of four by -0.1 % and +0.2 % and by -1.3 % and
  -1.6 %. So the test now runs four years, with the bar as it was, for more than twice the time: 14 to 17
  minutes alone on a machine that also builds, against 7.
- One family for one day without food stands in the last year of two of these runs, 300 over two years and
  150 over four, not within ten days of a fee that emptied it; the starter test asks for none.

#### The ambulances

A hospital has as many ambulances as loading bays, each with a bay of its own, and they fetch one patient
in three from home. Built in rounds ILL-3b (the trips), ILL-3c (their speed) and ILL-3d (how they are drawn). They bear on happiness only by who is in a bed sooner or later.

- **Who.** One illness in three (`ambulance_one_in` in `[runtime_tuning.illness]`), by a hash of the
  resident's seed and the day it fell ill (`needs_ambulance`), so it stands from the first day on.
- **The call** (`Hospitals`, `simulation/economy/hospitals.rs`). The patient gets its bed first, as
  everybody does; its hospital is then asked for an ambulance, and the patient waits at home and starts no
  trip. A hospital without a published bay has no ambulance, and its patients travel themselves.
- **The trip** is a [hearse's](#cemeteries-econ-74), by the same open fetches (`Fetches`): out of its own bay,
  in traffic as a van but up to [1.4 times the limit](traffic.md#car-following), a stand at the home's kerb stop, back into the same bay, and gone. The oldest waiting
  fetch goes when an ambulance is at home: after a call, at an ambulance's return and after the day close.
- **Its end.** When the ambulance is in its bay, the patient, idle inside its home, lies in its bed. One
  that is anywhere else keeps the bed and travels there itself. So does one whose ambulance finds no road
  there or back, or whose hospital loses its last bay. When the bed ends first, by the five days, a death
  or a household that leaves, a waiting fetch goes and an ambulance under way comes home for nobody.
  Demolishing the home or the hospital takes the ambulance off the road, and the undo gives back the
  buildings and the beds without it.
- **Nobody waits for good.** The mark and the fetch begin and end together (`Hospitals` alone writes
  either; `marks_match` holds them to each other in tests, at an undo and at a load). A family that moves
  is fetched from its new home. An ambulance still out a day after its patient's illness must have ended is
  taken off the road at the day close.
- **Drawn** (ILL-3d) as the shipped [ambulance](vehicles.md#ambulance), its blue lights flashing from leaving
  its bay until it stands in it again, and [parked in its bay](vehicles.md#hearses-at-home-econ-74) while it is
  not out, as a hearse is: each change of a hospital's ambulances marks it, and the next snapshot shows the
  marked ones (`Hospitals::take_changed`, `SimCore::show_changed_yards`). A placement, an undo, a load, an
  asset reload and docks published anew mark it too. O(1) without a mark, else O(log hospitals + bays ×
  ambulances out) a hospital marked. Nothing of it is saved.
- **Counted:** the patients who have waited since the day before, at their daily phase
  (`waited_a_day`, today and yesterday); yesterday's is the warning "Too few ambulances".
- **Saved** (format 158): `hospital_fetches`, `hospital_totals` and the mark in `agents.ill`. A mark without
  its fetch, or the reverse, is refused.
- **Cost.** O(log hospitals + the hospital's open fetches + bays × ambulances out) a call or a check, plus
  one route plan for each ambulance sent or turned back; O(hospitals + open fetches) at the day close. No
  search and no hourly work.

In the busy starter town, whose hospital has two ambulances some 500 m from the homes, they fetched 15
patients in the 69 hours after it opened (2026-12-31): 2.4 hours from the call to the bed in the mean and
4.3 at most, an ambulance out for 2.7 at most, and up to 4 waiting at once on the first day, when everybody
who was ill asked together. On a later day 3 patients took 1.8 hours in the mean and nobody waited. At the
road's limit, before round ILL-3c, it was 2.8, 5.3, 3.2 and 2.1 hours. No vehicle in the town stood longer than 29 s.

#### What the player reads

As built in round ILL-2c. Rust gives the numbers and the state (`households/care_card.rs`), the scripts
the words.

- **A hospital's inspector** (`HouseholdSystem::hospital_card`): "Patients 41 of 60 beds", the beds held;
  "Ambulances 2 of 4 out", one for each published bay, with ", 3 waiting" for the patients none is out
  for yet, and no such line without a bay; the jobs its patients fund and their holders, and the wages a
  day, as a school's. "Too few staff: nobody is healed today" while fewer than half of those jobs are
  held. An empty hospital has no jobs, so its workers' row says "No patients". Its own fees are not
  shown: they are kept for the city only, on the Budget page.
- **A person's inspector** (`CareState::of`): "Ill, day 2 of 5" and one of "At home without care", "Without care"
  (no bed and not at home), "Waiting for an ambulance", "On the way to hospital" and "In hospital". Who has a
  bed has its hospital as a link. "Waiting for an ambulance" lasts until the ambulance is back in its
  bay, as the patient is at home until then.
- **The Population page**: yesterday's "Fell ill", "Recovered" and "Died without care".
- **Two warnings** among the [phone's rows](ui.md#the-citys-phone) (`care_warnings`, O(1), copied into the
  render snapshot): "Too few hospital beds", "14 ill without a bed": yesterday's `ill_without_bed`, in a
  city without a hospital only from 100 on; and "Too few ambulances", "3 waited a day": yesterday's
  `waited_a_day`. Who falls ill at a daily phase is first counted a day later, so a free bed has had a day
  to take them in. A resident without a home asks for no bed and is not counted: more beds would not help.

### Cemeteries (`ECON-74`)

A death takes a grave in the nearest cemetery with a free one, and one of the cemetery's hearses
fetches the body from the home. As built in rounds CH-C1, CH-H1, CH-X1 and CH-S1.

Two profiles are shipped, both on the `daytime_work` schedule at wages of 80 to 100 a day:

| Profile | Name | Workers | Electricity, idle + operating kWh a day |
| --- | --- | ---: | ---: |
| `churchyard_basic` | Church and Churchyard | 5 | 2 + 8 |
| `cemetery_large` | Large Cemetery | 18 | 4 + 16 |

- **A cemetery** is a city service the player places, with `service_class = "cemetery"` and a profile
  of the kind `cemetery`, at least one grave bed and a freight loading bay for its hearses. One
  function (`cemetery_rule`) refuses anything else at export, in `metrum-asset check` and at
  placement (not at load, and a building already placed is left alone). Its profile gives jobs at
  its wages and electricity, no inputs, outputs, sales or utility (any
  of them, or no job, fails the catalog's load). The city pays it as it pays a utility: wages, water,
  sewage and electricity from the treasury, no property tax, no bankruptcy. Burials do not read its
  staff. Its jobs rank with those that serve households (`ECON-44`) and have
  [levels](#job-levels-econ-35) as any workplace's; the two shipped profiles state none, so theirs
  ask for no schooling.
- **Yard** (`Graveyards`, `simulation/economy/graveyards.rs`): one row a placed cemetery, in building
  index order: a ring of 25 counts, the graves taken on each day modulo 25. A cemetery holds the
  graves its asset's beds lay out (`AssetRegistry::graves`), read when it is placed, after a load and
  when the asset registry changes. An asset that loses its beds keeps the graves taken and takes no
  more.
- **Burial** (`Graveyards::bury`), at the death, inside the `deaths` service: of the yards with a free
  grave the one nearest the home in a straight line, ties to the lower building index; a resident
  without a home takes the first yard with room. With no free grave the death counts as buried outside
  the city, for today and yesterday. No money moves. O(yards) a death, no allocation.
- **Twenty-five days:** the calendar close frees the graves taken 25 days before, so a grave taken on
  day `d` is free from the start of day `d` + 25. O(yards) a day.
- **Hearse** (CH-H1): a cemetery has as many hearses as it has published loading bays, each belonging
  to one bay (CH-S1); one without a bay buries without a hearse. A burial from a home leaves a
  **fetch** in its yard: the home's handle, the day of the death, the hearse out for it and its bay
  (the asset's anchor), or none. The open fetches of a building, sending for them, the turn back and
  the giving up are a piece of their own that knows no graves (`Fetches`,
  `simulation/economy/fetches.rs`). No shipment is made: nothing enters the
  trade books, quotes or goods statistics, no money moves, and staff is not read.
- **The trip** is a delivery van's ([vehicles](vehicles.md#lane-length-by-body-class-traffic-38)): from
  its own bay in traffic to the home's kerb stop, a van's stand there (`KERB_STAND_FLOOR_MINUTES`),
  back into the same bay by the yard's way, and gone: the turn back names it the bay's dock
  (`name_dock_ahead`), which the gate commit gives it, and docks published anew name it again. Only
  hearses use these bays, so none is contested. A hearse whose bay an edit took away on its way
  takes a free one. Its arrivals are noted as a truck's (`PERF-40`) and
  checked by `TripEvent::FetchCheck` (saved kind 12, an ambulance's too; the vehicle's type says whose it
  is): at the home it turns back, in its bay the fetch is done. The agent's `freight_shipment_id` names
  its cemetery (`fetch_trip`), which no shipment id reaches.
- **Sending:** the oldest waiting fetch goes when a hearse is at home, with that of the first such
  bay: after a burial, at a hearse's return and after the day close. Nothing polls. O(yards) after a
  death, O(log yards + bays × hearses out) a check, each plus one route plan a hearse sent or turned
  back.
- **Drawn** (CH-S1): each change of a yard marks it, and the next snapshot shows the marked ones
  (`SimCore::show_changed_yards`, the one place that decides). A cemetery shows the first
  `ceil((used - open fetches) / 5)` [grave rows](asset_editor.md#grave-rows), so a row appears when
  its first body is in the ground and goes when its graves are free. Each bay whose hearse is not out
  shows a [parked hearse](vehicles.md#hearses-at-home-econ-74). O(1) without a mark. Nothing of it is
  saved; a load, an asset reload, a placement, an undo and docks published anew mark the yard.
- **Measured** (now checked in `a_town_lives_a_hundred_days_and_its_books_stay_whole`; the starter town, two cemeteries of
  two bays, 100 days): 120 burials, 120 trips of 2.5 hours in the mean and 3.8 at most, none given up.
- **The player's hearse** ([drive mode](vehicles.md#the-hearse)): while they drive one, or the
  [city's phone](ui.md#the-citys-phone) tells them of the dead, each cemetery leaves its latest waiting
  body of the day to them: the next death there or midnight sends its own hearse, a day before the
  body is given up. One they took is no hearse's and does not run out of time before its grave is free
  (`graveyards/player.rs`); who drives no longer gives theirs back. Neither reason is saved. O(yards +
  open fetches) a call, none a tick; nothing changes while neither holds.
- **Given up:** a fetch still open when the day after the death ends, at the day close; at once with no
  route there or back; and when the home or the cemetery is removed. The hearse is taken off the
  road, the grave is free again and the death counts as buried outside, not fetched
  (`outside_not_fetched`, today and yesterday). O(yards + open fetches) a day and a removal. A
  removal's undo brings no fetch and no hearse back.
- **Demolition** drops the row, and the graves with it; its undo returns an empty yard. The rows follow
  building removals as every household's building references do.
- **Shown** (CH-V1), all from the ring, the fetches and yesterday's counts, nothing new saved:
  - *Inspector*, tab Graves (`get_building_info_at`, O(log yards + bays)): "312 of 390 in use (80 %)";
    "Buried yesterday: 14, free again tomorrow: 13" (yesterday's entry of the ring, and the one the
    next close clears; a body given up at that close frees one grave more); "Hearses: 1 of 2 out, 2
    bodies waiting". Staff is the workers tile and the electricity bill the Power tab, as a
    utility's. Its wages are kept for the city only, not by building, so no wage line.
  - *Population page*: "Buried in the city" and "Buried outside the city": in the city are
    yesterday's dead who have a grave (O(yards)), outside the others.
  - *Two warnings*, rows of the [city's phone](ui.md) (`city_to_do.gd`): "No free graves", N buried
    outside the city, and "Too few hearses", N not fetched in time (`Graveyards::warnings`, in the render snapshot, O(1)). A city without a
    cemetery gets neither, nor the first while no grave was taken before today. The second counts
    every body given up yesterday: a late one died the day before, and those whose home or cemetery
    was removed or has no road are in it.
- **Saved** (format 146): `graveyards` (building, ring), `graveyard_fetches` (the open fetches of each,
  in order, each hearse out with its bay) and `graveyard_totals` (buried outside for want of a grave and not fetched, today and
  yesterday). A hearse is a saved agent, its check a saved event. A city without a cemetery runs as
  before.

### Food aid (`ECON-62`)

A family out of food and money gets a basket at a church, paid by the city. The people stand in one
line in front of the church and are served one family after another.

- **Who may come.** One test (`in_need`, `households/food_aid.rs`), shared with the count of
  families in need: under 1.5 days of food and less cash than one day of the family's food costs
  with VAT. Homeless families and families of children alone shop as ever.
- **The slider.** `food_aid_days` (0 to 7, default 3) is among the policies of the economy
  overview; 0 closes the service. What it costs is the budget line "Food Aid", part of the benefits.
- **Which church.** A building whose profile states `food_aid_serves_per_worker_hour`, that stands
  and has a worker who is not ill (`serves_now`). The family takes the nearest one, in a straight line and with ties to the lower
  building index, where its shopper is served before the hand-out ends: with a line too long at the
  nearest it goes on to the next.
- **The hours** are the profile's own (`food_aid_hours`): the baskets are handed out from 10:00 to
  16:00, whatever hours the workers keep.
- **The morning** is the usual time (`ChurchService::leaves`, since round AID-2b). A family leaves
  home so that the estimate brings it to the church between 08:00 and 10:00, spread over the two
  hours by its handle (`spread_over`) and levelled by a quarter of an hour either way as every
  shopper's departure. Nobody leaves before 06:00: who lives more than 209 minutes away leaves
  between 06:00 and 06:30 and joins the line when it comes. The hourly ask decides it afresh and
  nothing is saved: the ask from which the departure is 16 to 90 minutes away reserves the basket
  and holds the shopper until then. An ask too late for the family's own minute takes one of those
  left, and one from which no minute of the window can be reached waits for the next morning.
- **Who goes later.** A family of whom nobody is free for the morning at any of its asks of a day,
  but somebody for the hours after it (an early shift), goes then: within the hour after the ask, as
  for any purchase. So does, once this morning can no longer be reached, a family that has failed
  its last daily review and would lose its home at the next one
  (`stay_failure_days + 1 >= stay_failure_days_before_eviction`, `FoodAidService::is_urgent`). Any
  other can wait: at most one review lies before the next morning's basket, which counts as its food
  from the reservation on.
- **Who goes.** The first adult or elder free at home who is off work both when the family asks and
  when the church serves them: nobody misses a shift for a basket.
- **Who waits.** A family short of money waits, and does not shop, only while one of its members can
  be served at one of the family's hourly asks of a day, with the household car where it
  stands now. Any other family shops as ever with the cash it has, on the way home from work too: one
  whose adults all work in the church's hours, and one too far from a church.
- **The line** (`households/food_aid_line.rs` on `WaitLine`, `core/wait_line.rs`). Each church has a
  list in the order the people came; within one slot, the order of their checks. It serves
  `food_aid_serves_per_worker_hour` (12) x its workers families an hour, one at a time, with the
  workers it has at each serving who are not [ill](#illness-and-hospitals-civ-04): 5 workers a family a minute, 1 worker one in 5 minutes. What the
  whole slots leave of the interval is carried on, so every full hour serves exactly its number.
  Who comes before the hand-out begins waits in line, and the first is served as it begins.
- **How the line is drawn** (round AID-4, `core/snapshot/wait_lines.rs`). Place `k` stands
  `k` x 0.8 m (`PLACE_SPACING_M`) from the door along the building's own walked way
  (`allocator/walk_ways.rs`; the straight line where it has none) up to its kerb point, facing the
  door: the family's shopper in its own figure and clothes, standing. The way is derived, never
  saved, and any building with the service has one. For the simulation all of them are in the
  church. The church of the Kuopio pack has 23 places (18.2 m), its stone church 18 (13.7 m). A
  line with more people goes on along the street (below).
  - They stand on the ground, and before a door with steps on the steps, whose height the asset
    states ([steps before a door](asset_editor.md#steps-before-a-door-render-149), `RENDER-149`), as
    every walker does who comes to such a door.
  - After a serving the line walks up one place in 8 slots (half a second at 1x, 1.6 m/s), or in the
    serving interval when that is shorter. It is read off the clock and the line's last turn, so a
    paused game stands still in mid step. Whoever leaves the line unserved is not walked up for:
    those behind it stand one place nearer at once.
  - Who walks to the church goes no further than the place it will get: the end of the line, one
    place more for each one ahead of it on the way. Who parked on the church's lot walks over the
    paving onto the way and along it to that place, in the time the simulated walk to the door
    takes. The simulated walk itself still ends at the door.
  - Whoever else walks the way, those served among them, passes the line 0.65 m beside it.
    The line's end, in the yard and on the street, moves on with whoever comes to it (`reach_m`):
    it reaches that one's place once it stands there, and falls short of it before by what is
    left of its walk. So nobody who passes the end is moved aside in one frame.
  - The pose is the walk model's rest mesh, a person standing. The whole part of the drawn walk
    phase says how much of it a walker takes, in sixteenths (`pedestrian_walk.gdshader`).
  - The agent inspector marks a person in line at its place. A click finds agents on road and
    junction lanes only, so nobody in the yard can be picked, as nobody on a driveway can.
  - Cost a snapshot: one box test a church somebody waits at or is bound for. With such a way in
    the camera's view, one lookup an agent and `O(way points)` each person drawn on it. No church in
    view, no work; the buffers are reused.
- **The line along the street** (round AID-5, `core/snapshot/street_way.rs`). A line that does not
  fit the yard turns onto the sidewalk at the gate and goes on in one file, 0.8 m a person over the
  turn and the corners too, each facing along the line towards the church.
  - It stands 0.35 m inside the sidewalk's edge at the lots, on the church's side, and goes towards
    the road's lower end. Where that way holds fewer than 10 places it goes the other way, always.
  - It goes round the corners of the block, and past a side road's end or a crossing where the
    sidewalk goes on without a carriageway. It ends where only a carriageway leads on, at a dead
    end, where the road has no sidewalk on that side, back at its own gate, or at 420 places, those
    in the yard included. Whoever has no place on it is not drawn. A gravel road is a street as any
    other.
  - The mouths of driveways, the gates of the neighbours (0.75 m to each side) and footpaths stay
    free, with 0.3 m more: the line goes on behind them.
  - Who walks the sidewalk along the line passes it at the road's side, 0.65 m beside it, and moves
    over within 4 m before it and back after it. A sidewalk of 1.5 m has room for one file beside
    the line, so two who meet there walk through each other.
  - Who comes along the line stops at its own place. Who comes to the gate from the other side is
    drawn walking along the line to its place at its own pace, also when the simulated walk to the
    door is over. How far it got is remembered from frame to frame and not saved: after a load, or
    when the camera comes, everybody stands at their place.
  - The way is derived and never saved. It is traced when a line in view first needs it, and kept.
    After an edit of roads or buildings the parts it was traced from are compared, and only a change
    of one of them traces it again; an edit elsewhere leaves it.
  - Cost: a trace or a comparison is `O(lane points + sites along the way)`. A frame costs three
    compares a line, `O(1)` a person standing on the street, and one compare an agent to tell the
    walkers of the lanes along the line from the rest. A line that fits its yard costs none of it.
  - Not handled: the lines of two churches on one street may stand in each other, and right after a
    road edit in a paused game walkers are drawn without moving over until the game goes on.
- **In time.** One test (`ChurchService::served_at`) for who goes, who waits and the paced
  departure. The turn comes when the shopper is there by the estimate, the hand-out has begun and
  the families already bound for the church are done, who take one serving interval each from now or
  from the opening; one interval more for the family itself must end before closing. Families
  reserved earlier in the same slot count, today's line does not for tomorrow. The ask counts the
  trip from the latest minute the departure may take: 15 minutes after a morning's, else 75 after
  the ask (`LATEST_PACED_MINUTES`). A line that is gone when the shopper comes costs nothing; one
  that stood idle until people came may last longer than the estimate, and then the late are served
  after closing. The trip is the free-flow estimate, and a drive takes 1.06 to
  1.33 times as long (median 1.2; 183 drives in the city of 30,000 of round AID-1c): the farthest
  drivers may come after closing, and are served. A drive's estimate also follows the free bay
  nearest the church, so a shopper can be turned back at its departure.
- **The basket** is the slider's days of food for every member, reserved at the family's own
  grocery as the shopper is sent; a partial shelf gives a partial basket. None is sent while the
  treasury is empty.
- **The trip** is the shopping trip with the church as its goal. One that was sent in time and
  comes after closing is served in its turn: the line is served to its end after closing. A shopper
  that arrives between midnight and 06:00 was sent the day before and does not wait for the opening.
  The paced departure tests the time and the church's workers again.
- **The hand-out.** The treasury pays the basket at the store's price with VAT, in full while it
  can. If it holds less it pays what it has, the basket is cut to that and the rest goes back to
  the shelf; it never goes below 0. The store books a sale and the VAT returns to the city.
  With the treasury empty at a family's turn that family gets nothing and the line goes on.
- **The end of a line.** The slider at 0, the last worker gone, the church or the family's grocery
  removed: everybody concerned goes home without a basket, at the next serving or within the hour.
  A family that is evicted or leaves the city leaves the line, and those behind it move up.
- **No failure.** A trip that ends without its basket (the slider set to 0, no worker left, the church
  or the grocery removed, the way home cut, nothing to pay) puts the basket back on its shelf, and
  the family asks again an hour later. It counts as no failed shopping trip. A road cut after the
  hand-out loses the basket as it loses any purchase: at the end of the time a way home may take.
- **Counts.** The day totals hold what was paid, the families and people served, and the asks of
  families in need that were not served, by cause (an ask an hour, not a family).
- **What the player reads** (round AID-3; `households/food_aid_card.rs`, read when a window asks).
  There is no notice and no warning.
  - *The church's card* (`get_building_info_at`): "In line: 14, on the way: 6", where on the way is
    every family with a basket reserved and nobody in line yet, one about to leave home included;
    "Served today: 52 households", the day total, which is kept for the city and not by church, so
    with several churches it reads "Served today, all churches"; and "Open 10:00 to 16:00, 5 of 5
    workers", the hours being the profile's. In place of the hours stands the first of these that
    applies: "Closed by policy" (slider at 0), "Closed: no workers", "Stopped: the city has no
    money", "The shops have no food" (no grocery of the city has any on its shelf). A building
    without the service, or one out of use, shows none of it.
  - *Who is on food aid* (`Household::is_on_food_aid`), one rule for a home and the city: a family
    bound for a church now, or whose last basket is of today or of the slider's days less one before
    it, the days the basket is for (3 days: the day it was served and the two after). With the slider
    at 0 only those still bound count.
  - *A home's card*: "Food aid: Last on day 41", or "First basket on the way"; a house of several
    households "Food aid: 3 of 12 households"; nothing when none is.
  - *Means are called so.* In a house of several households the stock row reads "Supplies, average",
    and the money "Money per household" with "Poorest household" under it (`household_budget_min`).
  - *The population page*: "On food aid: 43 households (1.8%)" of the housed households, counted in
    the page's own pass over the residents.

Cost: nothing runs on a tick. A restock plan opens the service once a batch, O(cemeteries), and a
family short of money tests the churches nearest first, O(churches x members), with one trip estimate
and round-trip proof a church and the 24 asks of a day a member, most of them settled by the minute
of the departure alone. A departure
adds one trip estimate, a check of a shopper is O(1) and a hand-out adds one route-cost query. A
line has one pending event (`TripEvent::AidServe`), at the next turn, and none while nobody waits;
a turn is O(1), leaving the line in the middle O(line). Without a staffed church, or with the slider
at 0, no family asks and no event is ever armed. A church's card costs O(cemeteries) and the buildings
up to the first grocery with food, on opening it and once a game hour; a home's nothing beyond the
pass that finds its households.

### Schools (`ECON-78`)

A school the city builds takes children from their homes' neighbourhood, and its pupils decide its
jobs. As built in rounds AE-S1a (places, enrolment, jobs and wages), AE-S1b (the school day, the
schooling earned, the university), AE-S2 (the walk to school) and AE-V1b (what the player sees).

- **The walk to school.** Every pupil and student walks to its school and home every day, however
  far, whatever car the household has, and every one is shown. The scheduler that sends adults to
  work sends them (`maybe_schedule_work_trip`): only the destination and the work profile differ,
  `school_day`: arrive 08:05–08:55, leave 14:00–15:00, each at its own stable minute, 5-minute
  buffer, so that they are there from 08:00 to 09:00. A pupil leaves by its own walking pace, up to 18 % off the mean one a worker's departure
  is estimated at (`seconds_at_own_pace`, round AE-S2b); one who rides leaves as for the walk and is early ([cycling](traffic.md#cycling-road-153)). A student of 18 or more is drawn as an
  adult, though it stays in the child group. A catalog with a school and without that profile fails to load.
- **What ends the walk or the day.** Coming of age, a move, a household that leaves, a death and a
  demolished school take the paths a released worker takes (`leave_day_place`): who is inside goes
  home by the scheduler, who is on the road walks home from the end of its lane.
- **Schooling does not read the walk**: a pupil that is late has its school day.
- **Cost of the walk.** O(1) a child at its schedule check, no scan and no new saved column. A city
  without a school reads one column more (`school_building`) for a child, in the branch that already
  reads an adult's work; the 84 save tables of the 10,000 city after 14 days are those of round
  AE-S1b.
- **Measured** (2026-12-25) in a test town with a school and a university, 30 days: 1,859 walks of
  178 minutes on average and 356 at most, all home the same day. All 1,721 walks from a place and home
  held since midnight arrived within 08:00–09:00. In the 10,000 city with a place for every child
  93.9 % of 1,985 did (about 80 % with a worker's departure, 87.6 % with the window 08:00–09:00 and a
  1-minute buffer); the aim of 95 % is missed there by 1.1 points, and 36 pupils came after 09:10. The
  walk estimate counts each street from node to node and not the way over the crossings, 4 to 5
  minutes of a walk of two hours and more of a longer one, and one walk of twenty stands 7 minutes or
  more on the way. Who gets a place or moves in the morning leaves at once and is late, as a new
  worker is.

| Profile | Name | Gives | Places | Workers | Jobs asking higher / secondary / none | Electricity, idle + operating kWh a day |
| --- | --- | --- | ---: | ---: | --- | ---: |
| `school_town` | School | `secondary` | 150 | 15 | 50 / 40 / 10 % | 5 + 30 |
| `university` | University | `higher` | 520 | 52 | 60 / 30 / 10 % | 20 + 100 |

Both work the `daytime_work` schedule at basic wages of 80 to 100 a day, a schooled job at its
[level's wage](#job-levels-econ-35).

- **A school** is a city service the player places, with `service_class = "education"` and a profile
  of the kind `school`. One function (`school_rule`) refuses either without the other at export, in
  `metrum-asset check` and at placement. Its profile states `places`, what it `gives` (`secondary`
  or `higher`), jobs, wages, `job_shares` and electricity; one without places, a gift or jobs, or
  with inputs, outputs, sales or a utility, fails the catalog's load, and so do `places` or `gives`
  on another kind. The city pays it as it pays a utility: wages, water, sewage and electricity from
  the treasury, no property tax, no bankruptcy.
- **A child's place** (`households/enrolment.rs`). At its own daily phase, before its age is
  applied, a child of 7 to 17 without a school asks for one. It gets a place at the school giving
  `secondary` with a free one that is the quickest on foot from its home, ties to the lower building index,
  without a distance limit. The schools are one more kind of the hour's destination front, scanned
  as the shops are (`scan_quickest`, exact stop bound). When every place is taken, the request ends
  in O(1) and the child asks again the next day. A new school is seen from the next hourly sweep
  on; a place freed within a slot is given from the next slot on.
- **The school day** (`attend_school`). At its daily phase, before it may ask for a school, a pupil
  gains one school day (`schooling`, a byte of its saved record) when its school operates with at
  least half the workers its enrolment funds: `2 × workers ≥ min(ceil(enrolled / 10), its workers)`.
  A day at an understaffed school does not count, and neither does one on which the pupil or student is
  [ill](#illness-and-hospitals-civ-04), which costs no place. The days stay with a child whose school goes. A
  child that moves into the city brings `max(0, age − 7)` of them, at most 11, set where its age is
  drawn; one born here starts at none.
- **Leaving school.** On the day it turns 18, that day's school day counted, a child with 9 or more
  has secondary schooling (`education`), any other none; the days and the place are cleared.
- **The university.** Who finishes school asks on that day, once, for a place at a university (a
  profile that gives `higher`), by the scan above. Without a place, or without a home, it is an
  adult from that day and never asks again; nobody who arrives as an adult studies. With one it is a
  student: it stays in the child group until 22, so its household feeds it and draws child support
  for it as for a child, and it does not work, drive, shop, have children or move out. Its days
  count by the same rule from 0. At 22 it becomes an adult with higher education if it has 3 or
  more, else with secondary schooling. When its university goes it becomes an adult at its next daily
  phase with what its days have earned by the same rule.
- **A student whose last parent dies.** An elder's end makes adults of its household's children of
  18 and more ([ages](#ages-econ-69)). While another adult, or an elder with days to live, stays,
  students go on, and a child who may finish school that day waits for its own phase. Without one
  they are adults at once with what they have, so no home is ever children only.
- **It keeps the place** until it is 18 (a student 22), leaves the city, dies or the school goes
  (`AgentSystem::school_building`, kept through building removal as `work_building` is). When its
  home changes it asks anew (`school_asks`) and keeps its old place meanwhile: it moves to a
  quicker school with a free place, goes on asking while a quicker one is full, and stops when its
  own is the quickest. A student does the same among universities.
- **Its jobs follow its pupils**: `ceil(enrolled / 10)`, at most its workers, split by the job-level
  rule and read by the hourly census as a water plant's load is (`ServiceFunding::Positions`).
  Without pupils it has no jobs and costs its idle electricity. It serves households in the order
  in which adults choose jobs. A school with more staff than funded jobs lets workers go as a
  service store does.
- **The enrolled number** (`Building::enrolled`) changes only where an agent's school does, and is
  counted from the agents after a load and after an undone demolition, since a pupil may have
  found another school in between; one who came of age in between stays an adult. O(1) a change.
- **Cost.** O(1) a resident a day; a slot with a request sums the free places once, O(schools), and
  each request with a free place in the city is one ring scan. No city scan, no allocation in the
  loop. The loop is serial, as the residents' day is.
- **What the player sees** (round AE-V1b, 2026-12-25). Rust gives the numbers.
  - *A school's inspector* (`get_building_info_at`, O(1)), tab People: "Pupils: 132 of 150 places"
    ("Students" at a university) and "Wages: $1,312 a day", those of its present workers at their
    levels. The workers tile counts its funded jobs; its electricity is the Power tab, as a
    utility's. "Too few staff: today does not count" stands above while the half-staff rule fails.
    No stock, sales or profit.
  - *A workplace with jobs of more than one level* (`filled_jobs_by_level`), tab People, highest
    first: "University jobs: 1 of 2 filled", "School jobs: 3 of 4 filled", "Other jobs: 10 of 12
    filled", of its funded jobs; a level without jobs has no row.
  - *A person's inspector*: "Schooling: No schooling", "Secondary" or "University", and the name of
    a pupil's or student's school, a link to it.
  - *Education page* of the Economy Overview (`get_education_overview`): school places, children of
    7 to 17 and pupils; university places, students and yesterday's requests that got no place (such
    a person is an adult from that day, so nobody waits for one); adults of working age, open jobs
    and adults without a job by schooling. The residents are counted in the population page's own
    pass, for the visible page only; the places are summed over the hour's schools; jobs and jobless
    are the latest planning pass's count (`DemandSystem::labour_by_schooling`), and `unfillable_jobs`
    of the open ones are those no jobless adult has the schooling for (`jobs_nobody_may_hold`).
  - *A warning*, a row of the [city's phone](ui.md) and a band on the education page: "Too few schools",
    N children have no place, the children who asked yesterday and got none,
    only where a school operates or from 100 of them on. `get_schooling_warnings` also counts the open
    jobs above the lowest level left when every adult without a job takes the highest it may hold
    (`fill_jobs`), at the day's last planning pass; no notice shows them. O(1) a request, O(schools)
    at the day's close (`households/schooling.rs`).
  - *Not saved*: a load counts the children without a place and the jobs as they stand, which hold
    until the first whole day closes. The refused university requests start at none.
- **Saved** (format 147): `school_building` and `school_asks` of each agent, and the schools and
  universities of the destination front as kind −1 of `household_destinations`. A city without a
  school builds nothing for them. Its children who came with nine days or more still have secondary
  schooling at 18: 156 residents after 14 days of the 10,000 city, where `schooling` and `education`
  of the residents' table are the only cells that differ from round AE-S1a's; the other 83 tables
  are the same.
- **Measured** (round AE-S1b), a town of 1,600 residents in 834 homes after 90 days, with one school
  and one university of the shipped profiles, against the same town without them. Adults by schooling
  none / secondary / higher: 291 / 68 / 551 against 911 / 47 / 13. The school is full (149 or 150
  pupils), the university has 59 students. Over the last 30 days the city pays 2,923 a day in
  wages for the two, child support is 9,683 a day against 8,686, and the treasury gains 2,999 a day
  against 8,393. Homes without food: 3.5 against 5.3. A university with free places takes nearly
  everyone who finishes school, so the town ends with few adults of secondary schooling.

### Agents supply labor

Working-age adults without a job accept any reachable funded offer, regardless of savings. This
matches the labor pool admission assumes. Employed adults reconsider when their job lock expires
(5–9 days, spread per agent) or after 2 unpaid days, and switch only for a better score, to
[carry their household](#agents-supply-labor), to a job of a [higher level](#job-levels-econ-35) or
to a workplace that serves households:

```text
work_score = 0.35 × income_pressure + 0.35 × supply_pressure + 0.20 − 0.10 × commute_penalty
```

The commute penalty is commute seconds ÷ 1,800, capped at 1. Switching requires a score of at
least 0.45; unemployed adults take the best offer regardless.

**Carrying the household (`ECON-23`).** Job choice holds a wage to the figures admission priced
the family against ([`demand.md`](demand.md#household-admission)), `HouseholdEssentials`, instead of
the average open wage. One adult's required net wage is:

```text
required = (members × essentials + home electricity + property tax
            − pension − child support − net wages of the household's other adults)
           ÷ adults not yet earning, this one included
```

A job carries the household when its net wage reaches that. Unemployment benefit and savings do not
count, and transfers are their full rates, not scaled by treasury reliability as in admission. With
the shipped figures (37.49 a member, 0.25 a home, 2.00 property tax at level 1) a single adult needs
39.74 net and 7.49 more for each child, the part of its essentials that child support leaves. The
60-wage service job, 52.80 net, carries a parent of one and just not a parent of two (54.72 net,
gross 62.2). Beside a partner's 90 wage a second adult of a family of four needs 13.01.

- An adult without a job takes a carrying job first and otherwise, as before, the best it has: the
  rule never leaves anyone unemployed who had an option. A job that fills first falls through to
  the next option.
- An adult on a carrying job never moves to one that cannot carry the household.
- An adult on a job that cannot carry it moves to the best carrying option at its next search,
  whatever its savings or commute. The score threshold does not apply. Income only rises by such a
  move, so moves do not cycle.
- With no carrying option, everything is as before: a job below the line is still a job.

"Open" means on the home's ranked options below, and a worker looks only when its lock has run out.
A worker who stays is locked again for 5–9 days, so an adult on a job that cannot carry it sees a
job only if it is open at that search; unemployed adults search every hour and usually take it
first. In a full town no job opens and such a family stays where it is. The rule keeps a family off
that job, it does not swap it with a single adult on a better one.

The test is O(1) per searcher on top of the O(options) scan: no allocation and no route query.
`HouseholdEssentials` is built once per search batch, O(profile ports²), allocation-free.

**Jobs that serve households come first.** An opening at a workplace whose customers are the
city's households ranks before any other of its level, after the carrying rule and the
[job's level](#job-levels-econ-35): the order of choice is
`(carries, level, serves households, empty for a jobless adult, work score)`. Those workplaces are the stores, the service stores
that sell to households and the city utilities (`serves_households`); factories, farms, mines and
offices, which sell to businesses or the `OWA`, are the others. Such a shop's customers stand at
its door, so it would always pay what it takes to hire; the rank is that outcome without a moving
wage.
It decides who goes short when a city has more funded jobs than adults.

- An adult without a job takes such an opening first, wherever it is; there is no distance limit.
- Among the openings left equal by these, an adult without a job takes a workplace that has no worker
  before a nearer one that has some (`ECON-76`). Otherwise a lack of workers, which an ageing town
  has for good, leaves the workplace farthest from the homes, often a farm, with none. An employed
  adult's order does not read it, so nobody leaves a job for it. One comparison an option.
- An adult on another job moves to one at its next search after its lock ends, whatever its
  savings or commute, unless it would trade a carrying wage for one that does not carry.
- An adult on such a job leaves it only for another such job, by the score, for a job of a higher
  level, or under the carrying rule. After 2 unpaid days nothing holds it.
- Moves go one way, so they do not cycle. Nothing is saved.
- A job opened after the city's adults are all at work waits for the first lock to end, up to 9
  days.

**Job search.** Each searching resident key `(home, eligible household car, job level sought)` keeps the 24 best options, ranked by
whether the workplace serves households, then commute penalty, then higher wage, capacity, vacancy
and lower building ID. The job board's members are indexed in two disjoint groups, those that
serve households and the others; a search scans the first, then the second. At most 16 of the 24
options (`JOB_SEARCH_SERVING_CANDIDATES`) serve households while there are others for the rest, so
a farther job whose wage carries the household stays in the list however many shops have openings;
with fewer others than places left, serving jobs fill them. Each scan is nearest first, so a
search visits at most the household-serving members out to the 24th and the others out to the 24th,
or to the 8th where 16 serve. The groups are derived with the board's network side. Two exact
lower bounds keep each scan local:

- **Ring stop.** Scanning 512 m chunk rings outward stops once the next ring's bound (the home's
  door-to-network time plus straight-line travel at the top network speed) cannot beat the
  option a new one of the scanned group would push out. Resident parking uses the conservative door-to-door straight-line bound, because its
  actual bay may use different network nodes than the door.
- **Per-pair pruning.** Once 24 options are held, a workplace that would push out an option of its
  own group is routed only if one of its trip candidates can finish within that option's commute;
  candidates are routed in bound order.

Ranked options and commute seconds therefore match an exhaustive search; `commute_bounds.rs`
checks over 10,000 building-end pairs. Resident quotes use the complete parking itinerary,
including actual custody, the walk to the car, both maneuvers and the walk to the door. Driving
uses free-flow costs; walking wins the unchanged mode-cost tie. A resident parking quote applies
its physical-time budget after the exact mode choice. A home's ranked options are not reused
between hours because availability and funded slots can change.

Two caches serve the search:

- **Route cache:** commute seconds by `(home, work, car)`, cleared on any building, entrance or
  CCH change. Resident values also stamp the actual source bay, first free destination bay and
  their geometry, replacing the same bounded key when supply or a local bay move changes the
  itinerary. Each quote expires 24 workplace passes (hours) after it was added (`SIM-02-G`).
- **Network legs** (`SharedNetworkQuotes`): the road-network part of each commute, shared by
  every worker thread across hours. A car leg uses the cost-only CCH query; a walking leg keeps
  the path for the pedestrian connector check. It is emptied on a CCH or lane change. Loading
  sizes it and prepares the search's per-worker route scratch, so the first search after a load
  prepares nothing (`SIM-02-K` part 5).

Neither cache changes a result. Parking publication shares per-destination bay component unions
and exact car target contexts with the existing job/store/service bucket indices. Shopping and
service feasibility use actual borrower availability; a proposed car return starts at the proposed
destination bay. See [the resident trip contract](traffic.md#economy-quotes-park-02).

Searches run from the `job requests` queue, queued at each agent's hourly phase and served a
slot's searches together against the hourly job board (`SIM-02-J`,
[`simulation.md`](simulation.md#request-queues)). Within a slot, resident workers whose best
job is at home are assigned first; all others apply in agent order against live slot counts. A
worker who keeps its job, including one whose better options filled before it applied, is
locked again.

### Job levels (`ECON-35`)

A workplace may have jobs of three levels, and the job decides the pay. A person has a schooling
tier, `EducationTier`: `None`, `Secondary` or `Higher` (0, 1, 2), and may hold any job at or below
it. As built (rounds AE-T1a and AE-T1b, 2026-12-25); the shipped workplaces state their shares since
round AE-M1 (2026-12-25), the utilities' lowered in round AE-M2.

**The shipped shares**, pinned by `shipped_job_shares_and_wage_bands_match_the_table`:

| Profile | Jobs asking higher / secondary / none, % | Wage band |
| --- | --- | --- |
| food processor, grocery, machinery factory, sawmill, furniture factory, home goods store | 0 / 20 / 80 | 80–100 |
| restaurant | 0 / 20 / 80 | 70–95 |
| print shop | 10 / 40 / 50 | 80–100 |
| element factory, machine shop, joinery, bakery | 0 / 20 / 80 | 80–100 |
| steel mill, components factory, pulp mill | 10 / 40 / 50 | 80–100 (110–140 before) |
| electronics plant, paper mill | 30 / 40 / 30 | 80–100 (160–200 before) |
| power plant, peat power plant | 0 / 20 / 80 (10 / 60 / 30 in AE-M1) | 80–100 (100–130 before) |
| water plant, wastewater plant | 0 / 20 / 80 (10 / 60 / 30 in AE-M1) | 80–100 (90–110 before) |
| pharmacy | 40 / 40 / 20 | 70–95 |
| clinic | 40 / 50 / 10 | 80–100 (160–200 before) |
| office | 50 / 50 / 0 | 80–100 (160–200 before) |
| school | 50 / 40 / 10 | 80–100 |
| university | 60 / 30 / 10 | 80–100 |
| car repair | 0 / 25 / 75 | 80–100 |
| farm, mine, peat field, barber, kiosk, gas station, service station, churchyard, cemetery | 0 / 0 / 100 | barber 50–70, others 80–100 |

On the 80–100 band a job pays 90, 117 or 180 a day, at the pharmacy 82.5, 107.25 or 165.

**The jobs.** A profile's optional key `job_shares = { higher = 30, secondary = 40 }` gives whole
percents; their sum is at most 100, absent means none, and an unknown key fails the load. With `F`
the building's funded jobs (`SchoolingShares::split`, integers, O(1)):

```text
higher              = F × higher ÷ 100
higher or secondary = F × (higher + secondary) ÷ 100
none                = the rest
```

Every fraction falls to the lower level, so a crew of one has the lowest level its shares name.
None of the three sums falls when `F` rises.

**The pay.** A job without schooling pays the middle of the profile's wage band, a secondary one 1.3
times and a higher one 2.0 times that (`runtime_tuning.education`; a level's factor is never below
the one under it). `daily_wage(level)` is a worker's, `daily_payroll(workers)` a crew's by the
split above, `wages_of` that of the workers there are. The first pays wages and stands in a
household's income and every job option; the second sizes plans, opening equity and the first
worker's money; the third is what a business keeps back when it orders inputs.

**The people.** An adult of a family from the border draws its schooling from the offer that
brought the family, its home's and its own seed and the adult's number: 70 / 25 / 5 % none /
secondary / higher (`runtime_tuning.education.arrivals`, `arrival_schooling`). So admission and the
workforce calendar know it before the family sets out; the queued admission and the carrier keep it
(`AdultSchooling`, one byte) until the household forms. A child has none.

**The holders.** `job_level` is set at hiring and saved with the person. A building counts its
secondary and higher holders beside `worker_count` (`Building::schooled_workers`), changed by the same
hires and releases and counted from the residents at a load. Free jobs of a level are its jobs
less its holders, never more than all the building's free jobs, never below zero. After `F` fell a
level may hold more than its count: nobody is moved, and nobody is hired there until its holders
leave. Shedding goes by the total, as before.

**The search.**

- The level sought is part of the key: an adult without a job has one list of 24 options for each
  level up to its schooling, an employed one from its job's level up. That is one key for everyone
  without schooling and everyone at its own level, three at most. In one list the only open higher
  job across town would stand behind the 24 nearest.
- A workplace is an option when it has a free job of that level, tested before its commute is
  routed, so the ring stop and the 24 best stay exact; order and the 16 places inside a list are
  unchanged.
- A level with no open job in the city makes no key. The three counts are read from the live
  members once a batch, O(members) like the snapshot's door check before it: counts kept with the
  board would have to be saved with it.
- Choices rank by `(carries, level, serves households, empty for a jobless adult, score)`
  (`ECON-76`). An adult without a job so takes
  the highest level that carries its household, then the highest that does not.
- An employed adult takes a job of a higher level without the score threshold when its lock ends, 5 to
  9 days after hiring, also out of a workplace that serves households, and never gives up a
  carrying wage for it. Its own workplace is an option at the higher levels: a promotion. Nobody
  looks below its level, so moves do not cycle.

A key for a level with few open jobs never fills its 24, so it looks at every member in reach
once, one comparison each and no route for those without such a job: O(members), today's bound in a
town with fewer than 24 open workplaces.

**What the town plans with** (round AE-T1b). Three numbers stand wherever demand counted jobs or
adults, lowest level first, and one rule matches them (`fill_jobs`): the highest schooling first,
each adult takes the highest job left at or below it.

- *Open jobs and adults without a job* by level, the pending arrivals among the adults
  ([admission](demand.md#household-admission)). A person working below its schooling is employed and
  not counted. A household keeps its schooled adults without a job
  (`Household::unemployed_schooled`), changed where `employed_adults` is and counted from the
  residents at a load.
- *Admission* claims a job for each adult and sums their wages: a town with only higher jobs open
  admits families with a higher-schooled adult and refuses the others.
- *Housing need* walks the arrivals until they fill what is open. Its bound follows the levels:
  1,392 open jobs at 70 / 25 / 5 give at most 14,060 offers, where the jobs alone gave 5,568. The
  walk runs in the residential planning slot; its counts with the shipped shares are below.
- *The workforce calendar* claims a [crew by level](demand.md#workforce-calendar): a private
  workplace waits until adults who may hold 80 % of its jobs are there or have homes on the way.

The save holds the family's schooling with the queued admission and the carrier, and the held
planning setup's counts by level; the rest is recounted at a load. The rolling snapshot keeps totals
only, since no plan reads its jobs.

**Measured with the shipped shares** (round AE-M2, 2026-12-25; in brackets the same code without
shares; towns settled by the arrivals' 70 / 25 / 5 %, two plants of each utility, no school unless
named):

- *Fewer adults than jobs, with or without shares.* The bar "utilities, shops, clinic, food,
  furniture, machinery and home goods at least 80 % staffed from day 20, no building below it for
  over three days in a row" is missed, and it is missed without shares too: at day 40 the 10k city
  has 7,083 adults (7,113) for 9,568 funded jobs (9,562).

  | Staffed, % / longest row of days below 80 % | Starter town, days 20–731 | 10k city, days 20–43 |
  | --- | --- | --- |
  | power plant | 98 / 0 (99 / 0) | 100 / 0 (100 / 0) |
  | water, wastewater plant | 99 / 2 (99 / 2) | 100 / 0 (100 / 0) |
  | food processor | 65 / 205 (58 / 614) | 85 / 24 (73 / 24) |
  | machinery factory | 86 / 28 (94 / 37) | 87 / 24 (77 / 24) |
  | furniture factory | – | 86 / 24 (77 / 24) |
  | pharmacy | 84 / 69 (99 / 1) | 99 / 1 (100 / 1) |
  | grocery, barber | 100 / 2 (100 / 2) | 100 / 1 (100 / 1) |
  | clinic, home goods, restaurant, service station | – | 99–101 / 1 (99–101 / 1) |
  | office | – | 36 / 24 (71 / 24) |
  | paper mill / electronics plant, staffed | – | 51 (70) / 52 (76) |
  | components factory / steel mill, staffed | – / 54 (79) | 59 (75) / 64 (82) |

  Without utility plants the starter town keeps every judged kind at 87 % or more on average, with
  rows of up to 16 days (141).
- *What want of schooling adds.* Fractions fall to the level below, so a 0 / 20 / 80 crew keeps 80 %
  without any schooled worker, with nobody to spare: one more job open and it is below. Of the
  days a building stood below 80 %, its open secondary and higher jobs alone would have lifted it
  above on 380 of 383 at the starter town's pharmacy, 384 of 861 at its food processors, 764 of 876
  at its machinery factories, and in the 10k city on 170 of 462 (food), 101 of 296 (furniture) and
  143 of 262 (machinery). The arrivals' mix does not last without a school: residents age, and their
  children have no schooling.
- *Openings under the 80 % rule* are few: with the utility plants one in the starter town (13 of 16;
  the whole crew after 522 days) and none in the 10k city, without them three in the starter town
  (the whole crew within three days), and among the first buildings three in the school town and
  eleven at 30k, whose crews were not followed.
- *With a school and a university* (a town of about 1,600, days 60–93) the schooled jobs are filled:
  office 99 (70), electronics 96 (67), paper 86 (64), the school 100. What stands open asks for no
  schooling, 374 jobs a day against 2.8 secondary and 0.3 higher ones, and falls on the factories:
  food 41 (46), furniture 48 (73), machinery 64 (64), steel 64 (53), components 77 (78).
- *Homes, business and the city's money.* Household-days with an empty stock: starter town 412
  (419), 10k 102 (131), school town 709 (817). Bankruptcies only in the school town, 27 (27). The
  treasury gains 85,600 a day at 10k (111,700) and 2,200 in the school town (900), and loses 340 in
  the starter town (320).
- *Pay* (round AE-M1, 10k at day 17): 99.6 on average (122.9); by schooling 89.5 / 116.7 / 178.7.
  39.4 % of the homes pass the income test of level 2 (51.8) and 1.0 % that of level 3 (6.7).
- *The housing need's walk* looks at 12,905 offers in its worst slot at 30k (3,531) and at 8,901 an
  hour (2,159), as in round AE-M1. No walk ended at its bound.

**Measured before the shares shipped**, on the starter town with a test catalog of mixed workplaces
(`mixed_jobs_source`), a hundred days
(now in `a_town_lives_a_hundred_days_and_its_books_stay_whole`): the counts equal a recount on every
day, and a reload goes on identically for 30 days. At a day's end 16.5 secondary jobs stand open (33
before this round), 0.4 higher ones and 1.5 without schooling. The rest is no longer admission's:
all 184 homes are taken, housing need asked for more on each of 14 sampled days, and none of the
nine free residential lots takes a home. The housing need looks at 4.1 offers an hour and never ended at its
bound in the hundred days; on a synthetic stream it staffs 1,392 jobs of a 70 / 25 / 5 mix after
1,030 offers, six higher ones after 28. Job search: 0.53 keys an hour for jobs without schooling,
0.28 for secondary and 0.01 for higher ones; a key looks at 7 to 8 of the board's members and asks
for 2.6, 6.0 and 1.1 commutes. Nobody stood below an open job of a level it may hold for more than 8
days in a row.

**No product moved** (2026-12-25, against the round's base): 20 days of the starter and of the
producer town give the same record and the same work counters. The 10k city after 14 days is the
same save in 78 of 81 tables; in the residents' table only `education` differs, drawn from the offer
instead of the resident's seed, the queued admissions gained their column, and the held setup its
counts by level, all zero.

### Building throughput depends on staffing

```text
throughput = base_rate × staffing_factor × input_factor × output_headroom_factor
```

- `staffing_factor = (filled − ill) / worker_capacity`. Farms and mines use their area-scaled capacity.
  `filled` counts the workers who hold a job at the building (`Building::worker_count`),
  wherever they are. A worker who is late, on the road or at home still staffs the building and
  is still paid; traffic reaches a business only through its freight and its shoppers. `ill` counts
  those of them who are [ill](#illness-and-hospitals-civ-04) (`Building::ill_workers`): they are paid and make
  nothing. A power plant's capacity and the electricity a workplace uses follow the same workers
  (`workers_present`).
- `input_factor` is the limiting input coverage against the current hourly need, not the full
  daily recipe.
- There is no utility factor. Missing utilities cost money through the
  [`OWA`](#utility-service-layer) fallback; they do not throttle production.
- **Census activity bounds staffing and output.** A store or service store without census
  activity produces nothing and holds no paid staff. Groceries staff their
  [refill crew](#funding-census-econ-17), refill their shelf at full staffed rate up to
  `stock_target_days` of funded sales, then produce at their census share, so the crew's whole
  workers create no surplus. Farms and mines staff to the exports and local buyers they can
  finance.
- **Opening stock (`ECON-43`):** a grocery and a kiosk are placed with a full shelf
  (`starting_inventory_days` = `stock_target_days`: 3 days, 600 kg; 4 days, 100 kg), once per
  placed building; a level change keeps the shelf it finds. Without it a new city's households find
  stores sold out for weeks. Every other profile opens empty; a service store must
  ([goods](#goods-of-a-service-store-econ-81)).

Hourly production is O(buildings) with Rayon; area production follows the indexed site list.
Input stock targets hold at least two minimum batches; reorder thresholds keep at least one.

### Field staffing density (`ECON-06`)

Field and extractor output and storage scale per 10,000 m². Staffing uses
`worker_capacity_area_m2`:

- Grain farms have `min(6, max(2, ceil(ha / 10)))` jobs.
- Mines have 5 jobs per hectare, with ordinary rounding.

Uncommitted areas have zero jobs. Construction (20,000/ha farm, 25,000/ha mine) and area utilities
scale with the full area, even after the staffing cap.

### Field placement and editing (`ECON-07`)

New and resized fields must:
- stay inside the world;
- be at least the profile minimum (4 ha for grain) and within 10 m of the farm;
- avoid roads, sidewalks, explicit building sites (their footprints and lots), mines' extraction
  areas and other fields (shared edges are allowed).

Since `ZONE-11` zoned land no longer refuses a field: a new or resized field takes the painted
cells, cell lots and authored parcels under it, demolishing their buildings, and the erased paint
is final (fields have no undo, `ZONE-12`). An extraction area follows the same rules and also
refuses roads and building footprints, its own mine's included
([`zoning.md`](archive/zoning_cells_2026-12-17.md#roads-road-edits-and-placements-over-zoned-land-zone-09-zone-10-zone-11)).

Clearance uses exact polygon intersection over the existing 512 m chunk layout. Each vertex
release in the inspector's **Edit Field** mode validates and commits atomically; a rejected move
restores the last accepted polygon. Resizing grants no equity. Agriculture owns the saved
polygons; loading rebuilds the reservations.

### Machinery upkeep (`ECON-09`)

Machinery is a recurring input, with no individual machines or wear timers:
- farms use 0.1 kg/ha, mines 4 kg/ha, peat fields and forest areas 0.05 kg/ha;
- food processors and steel mills use 6 kg, a power plant 4 kg, and water and sewage plants
  0.5 kg each;
- the factory keeps 8 kg of its own output.

Consumption follows actual production. An idle producer consumes nothing. A depleted mine loses
its productive area, jobs and machinery demand, but keeps its pit and stock. Water and sewage
operation and power generation need machinery stock as well as staff.

Deposits: new full-richness coal deposits hold 480 kg/m², or 500 full-production days; older
saves keep 6 kg/m². Editing a mine keeps its cumulative extraction and never replenishes it.
A deposit has a kind, coal or peat, each in its own grid (`ECON-51` round PT-1); the reserve under
an area reads the grid of its own kind, one O(1) read a cell.

**Peat fields** (`ECON-51` round PT-2). A peat works is an extractor as a mine is, on peat ground.
New full-richness ground holds 400 kg/m² (`PEAT_UNITS_PER_FULL_RICHNESS_M2`): at 400 kg a hectare a
day a field lasts 10,000 game days, thinner ground proportionally fewer. The deposit kind of the
building's resource picks the grid and a new site's density, O(1) a site. A field of 60 ha has 6
workers and gives 24,000 kg a day from 240,000,000 kg; on paper at the top wage it sells 960, pays
600 in wages and 60 for machinery and keeps 300, before tax and freight. Its power is small (0.33
operating kWh a hectare, 20 a day at 60 ha: about 5 a day bought outside). Ditching costs 2,000 a
hectare.
No asset binds the profile yet. A peat plant buys the field's peat; the rest is exported.

An area with no deposit of its building's resource under it is refused, for coal and for peat, when
drawn and when an existing area is moved ("there is no peat deposit under this area"); an area
partly on a deposit is taken. A saved area with no reserve still loads.

### Forestry (`ECON-82`)

A **log landing** is a field producer whose area is standing forest: `stand = "forest"` in its
profile (`forestry_basic`). Only a field producer may carry the word, and no field may grow a
resource that another profile takes from a stand, so an area's resource tells which of the two it
is and nothing more is saved. Landed 2026-12-26; no asset of a
pack binds the profile yet.

**The area** is drawn and edited as a field is ([above](#field-placement-and-editing-econ-07)) and
takes the zoned land under it as a field does. Beyond the field's checks:
- **It yields from its forest.** The productive area is the drawn area times the share of its 16 m
  cells whose centre is in a stand and on dry land. It decides output, jobs, buffer, power and
  machinery; opening is paid for the whole drawn area (200 a hectare). An area without a gap counts
  exactly its own area. No forest under it is refused, and so is less than 25 ha of forest: four
  days of 25 ha are exactly the one 40,000 kg load that logs travel in, so less would never leave.
- **A road is near its forest.** The centre of each of its 64 m compartments with forest is within 400 m
  (`FORWARDING_REACH_M`) of the centre line of a road cars may drive; the refusal states the
  hectares of those that are too far. A compartment is one with forest (`ForestGround::holds_forest`) when at
  least one of its 16 m cells inside the area counts as forest above. Any other gives no logs: it is
  neither refused nor asked for a road, however far it lies.
- **Roads may cross it**; lots, zoning, fields, mines and other forest areas may not lie on it. Its
  polygon is in a third index beside the fields' and the mines' (`forest_clearance`): the road
  checks and the test that clears plants read only the first two, so its trees stand.

Forest and roads are read when the area is drawn or edited, never afterwards. A road removed later,
trees felled or planted by brush and water added change nothing until the next edit. So trees planted
later on far ground that had none give nothing and need no road; an edit then counts them, and is refused
while they are out of reach. Cost: O(area /
256 m²) stand and water reads and O(compartments × log edges) road queries at a preview or a commit,
over the Rayon pool; nothing per tick, per hour or at a load. A site saves its productive area and
the day it was opened (save format 150); an edit keeps the day.

**Roads for a far area** (round F5, 2026-12-26). An area whose only fault is the reach is shown with the
gravel roads that would reach it, and the click that closes the area builds them with it. Nothing is laid
without that click, and the roads end without a turning circle.
- **Which roads** (`ForestGround::spurs`, pure). While a compartment with forest is out of reach, and at most
  eight times: the one farthest from any road (ties by the lowest z, then x), and from the nearest point of a
  road on the ground, earlier offered ones included, a straight road towards its centre in whole metres, 50 m at
  least, that stops once every compartment it is the nearest road of is in reach. Forest still out of reach
  after eight: no offer, and the refusal as before.
- **Each is judged as a drawn road** (`SimCore::judge_road_batch`): the road tool's own planning, terrain, water
  and junction rules on the live roads, each with those before it laid, then put back. An offered road takes
  no building, no zoned or built parcel. One refused road refuses the offer: the label gives the road tool's reason,
  there is no price, and the click builds nothing.
- **The click** works the offer out again and refuses it if it is no longer what was shown, or if the
  treasury does not hold the roads and the area. Then the roads commit as one road batch, which is one undo
  step, and the area after them. Undo takes the roads back and leaves the area.

The offer is asked for when a corner is set, never at a mouse move, and worked out on the simulation thread
while the tool draws on; an offer of eight roads for 325 ha took 34 ms there (one reading beside other work,
2026-12-26). Cost: O(roads × compartments of the area) plus the local work of eight strokes at most.

Measured 2026-12-26 on the shipped Kuopio map, 30 fixed places by its roads, 100 ha each: 4 hold too little
forest; of the other 26, whose old fault was the reach alone, 20 are offered roads that can be built, 2 need
none and 4 are refused (3 over water, 1 over a placed building's lot). While treeless ground still counted for
the reach, 17 of the 26 got no offer.

Known limits: a road to forest straight behind the landing crosses the landing's own lot and is refused, and
editing an existing area offers no roads.

**The numbers.** 400 kg a hectare a day, one worker per 10 ha and at most 12, by day. 100 ha of full
forest give 40,000 kg a day, one truck and trailer and a sawmill's need, with 10 workers; on paper at
the top wage they sell 4,000, pay 1,000 in wages and 100 for machinery and keep 2,900, before tax,
power and freight. The profile owns the 0.10 a kg that was the import reference price, so a mill in
a city without forestry pays the same 0.125 outside as before. Logs no mill of the city takes are
exported by full loads.

The area's preview and the landing's inspector show the forest in the drawn area and its yield
("forest 31.0 of 100.0 ha, 12400 kg a day"), or why the area is refused. The inspector also states the
logs in stock, in tonnes ("Log pile: 87.5 t"); where the last load went is not kept, so it is not said.

**The pile** (round F2a, 2026-12-26). The landing's stock stands on its asset's
[pile bed](asset_editor.md#the-log-pile) as stacks, one a truck load: the stock over 40,000 kg, rounded
up, the last one the low model while it holds under 20,000 kg, no more than the bed's cells (nine at
most, 360 t). The stock is read to the whole kilogram, so a sum's rounding begins no stack. At 100 ha the
landing's buffer is four stacks. A building whose profile harvests forest needs a pile bed and no
other may have one (`landing_rule`: the export, the asset check, placement); it is no home, has no
dock, and its trucks load on its asset's
[pull-over](entrance_and_exit.md#the-pull-over-of-a-landing-econ-82) beside the pile, off the driving
lane (round F2d, 2026-12-26), or at the kerb of a lot without one.

What stands is derived and never saved. What a site makes, a truck loads and a failed trip brings
back goes through `BuildingAllocator::change_stock` (`allocator/log_piles.rs`), which notes a landing only
when its stock crosses a half load; the next snapshot takes the notes and rewrites that building's
rows alone. O(1) a stock change, one asset lookup at a half load crossed, O(1) a snapshot with none
noted and for each noted; no building is walked. A load, a placement and an asset reload plan the bed
and note the landing.

**The cut patches** (round F3a, 2026-12-26; `agriculture/felling.rs`). A forest area is cut in 64 m
compartments, each once in 80 days and then bare for 15. Which ones are bare is a pure function of
the seed, the day, the polygon and the opening day, so nothing is saved:
- The compartments count from the world's corner, as the 512 m render patches do: a patch holds 64
  whole ones. Only those with their centre in the area are cut.
- A patch is cut, and grows back, on every fifth day only, its own by `(px + 2 pz) mod 5`; patches side by
  side never share a day. Each block of 4 x 4 compartments draws the rotation's 16 five-day periods
  once each, in an order hashed from the seed, so three compartments of a whole block are always bare.
- A cut counts only if it fell on or after the opening day: a new area starts whole, but for the few
  compartments due on that day itself, and has its full patchwork after 15 days. An edit keeps the day.
- The patches follow the calendar and not the landing: the yield is flat, and a landing without
  workers still shows the cuts.

A bare compartment refuses the generator's plants of both layers, rocks included
(`VegetationWorld::felled`, in `evaluate_cell` beside the test for worked land); a plant of the brush
stands. The brush plants nothing where a cut tree will grow back, as beside any standing one.

The ground of a bare compartment is slash and soil with strip roads, stumps and brash, darker with the days,
and grass comes through from the tenth day (round F3b, [the look](terrain.md#cliffs-coal-pits-retaining-walls)).
It shows where the forest stood: a cell of 16 m whose centre is in a stand, on dry land, and not on
painted land or a placed building's lot, whose plants are their own. A meadow in a bare compartment stays a meadow.

At the day's close (`SimCore::close_forest_day`) each patch with a cut or a regrowth takes one new vegetation
revision, and an area drawn, edited, removed or restored advances the patches whose bare compartments
it changed; no other patch moves. A worked area still restales all it covers.

| Square area, over the 80 days once it is 80 days old, 24 places and seeds | 25 ha | 100 ha | 400 ha |
| --- | ---: | ---: | ---: |
| Bare on a day | 10.9 to 26.8 % | 14.7 to 22.5 % | 17.6 to 19.9 % |
| Patches rebuilt a day, mean | 0.50 | 1.36 | 4.22 |
| Of the area's patches, mean and worst day | 16.7 %, 100 % | 18.2 %, 33 % | 18.9 %, 25 % |
| Land covers stale a day, mean | 1.7 | 6.4 | 21.0 |

A long 400 ha (4 x 1 km) rebuilds as many and was 16.9 to 20.0 % bare.

The first design gave every compartment its own hashed day. A patch then changed on four days in five
and the bare share of 400 ha ran from 14 to 23 %; that rule was dropped before it was built. The limits, held on the square 400 ha:
17 to 21 % bare on every day, and no more than a quarter of the patches rebuilt a day in the mean.

Cost: a candidate asks nothing where the patch's snapshot holds no forest area, one chunk lookup beside
one, then a hash, and the polygon only inside a compartment's bare days; no lock and no allocation. The
day's close is O(areas + compartments / 5) with one key list. A stale land cover also follows from the
eight patches around it; its bake runs on the background pool, only its texture upload on the main thread.

**The machines** (round F4b, 2026-12-26). A harvester and, 15 m behind it, a forwarder stand in the
area's newest bare compartment: the fewest days since its cut, then the lowest row and column. They
are where the day's cuts say, so they move at the day's close and a load finds them again; a road laid over
them moves them at once. Each stands on dry ground that was forest, inside the area, which holds no lot, and
off every road. A compartment is tried at six pairs of places, along x and z through its centre and 16 m to
either side; with none free the next newest is, eight at most, 48 pairs an area. None stand while the area is
whole. Nothing drives or works them, and the yield does not ask for them
([how they are drawn](vehicles.md#forest-machines-econ-82)).

**Landing record** (2026-12-26). Level L, unprofiled release builds, the same boot, the frozen Kuopio
city of 30,000 residents, which has no landing; the control is the landing of turning circles
(`ROAD-149`). Every measure is level with it: 32x mean 3.919 ms (control 3.918), p99.9 10.88 ms
(10.63), worst unpreempted frame 11.47 and 12.17 ms (12.10 and 12.45; limit 8, still missed,
`PERF-48`); 1x mean 0.964 ms (0.981), worst unpreempted frame 6.97 and 7.17 ms (6.62; limit 8, met).
K22 click to acknowledgement 8.46 ms (9.40), one sample; economy contract passed. All 56 recorded
`SIM-02` days are the same. The rendered camera moves on the shipped Kuopio world (31 phases, C B B C):
21 level, 7 better, 3 worse by their same-binary spread, the largest a jump back whose median frame
is 5.0 ms (4.5); no move has a frame over 33.3 ms more than the control's. The full gate passed with only the
stale tree impostor test left out (`VEG-43`). Not timed: a city with landings and cut forest.

### Business services (`ECON-41`)

A business may buy a service from offices, as households buy theirs from service stores
(round L5b, 2026-12-22; data with `ECON-35` round L6).

**Shipped data.** `office_small` (service store, 20 workers, half of its jobs higher and half
secondary ones on wages of 80-100 ([job levels](#job-levels-econ-35)), `daytime_work`, 20 kg of
[paper](#goods-of-a-service-store-econ-81) a day, electricity 10 idle and 20 operating kWh a day) sells 125
`business_services` a day at 40. No asset binds it yet, so no city builds one and every buyer
pays the outside price, 50 (the price times the `OWA` import multiplier). Processors, stores and
service stores buy 0.25 a worker a day at full authored staffing, 12.5 a worker a day at the
outside price. Farms, mines, utilities, demand sinks and the office itself buy none.

| Buyer | Need a day | Cost a day at the outside price |
| --- | ---: | ---: |
| `food_processor_basic` | 6 | 300 |
| `grocery_basic` | 3.75 | 187.5 |
| `grocery_kiosk` | 0.5 | 25 |
| `fuel_station_small` | 0.75 | 37.5 |
| `personal_service_small` | 1 | 50 |
| `health_essentials_small` | 1.5 | 75 |
| `machinery_factory_basic` | 4 | 200 |
| `steel_mill_basic` | 4.5 | 225 |
| `electronics_plant_basic` | 5 | 250 |
| `sawmill_basic` | 6 | 300 |
| `pulp_mill_basic` | 9 | 450 |
| `paper_mill_small` | 4 | 200 |
| `furniture_factory_basic` | 3.5 | 175 |
| `components_factory_basic` | 4 | 200 |
| `print_shop_small` | 3 | 150 |
| `element_factory_basic` | 4 | 200 |
| `machine_shop_small` | 1.5 | 75 |
| `joinery_small` | 1.5 | 75 |
| `bakery_small` | 2 | 100 |

- **The input**: an ordinary `inputs` port whose resource has `quantity_unit = "service"`, on a
  processor, store or service store, with `units_per_day` the need at full authored staffing.
  The catalog moves it out of `inputs` into `EconomyProfileRuntime::service_inputs`, so `inputs`
  stays physical (inventory slots, freight, suppliers and the business book never see it); a
  demand sink keeps its ports. Each need carries the catalog price (the first seller's in file
  order, or the import price) and the outside price, that times the `OWA` import multiplier.
  `RuntimeEconomyCatalog::business_service(resource)` says whether some business needs it.
- **Load failures**, each naming profile and service: a service input on any other kind; on a
  profile with no worker capacity; on a profile that outputs the same service; a service with
  no price; a service that a demand sink also consumes (households or businesses, never both,
  or the pool's capacity and the planner's unmet need would count it twice).
- **The need**: `service_need_units_per_day` = need x staffed share of physical jobs (capped at
  1) x the output area scale, 0 unless the building is live. The census, the demand snapshot
  and the hourly pool read this one value.
- **The pool** (`households/business_services.rs`; three vectors per resource added to
  `ServiceSales`, the [service pool](#services)): at its hourly phase, after production and before
  service stores settle, a buyer adds its hourly need to this hour's total and pays it at the
  last finished hour's local share `f = min(office capacity / business need, 1)`: `need x f x
  price` into the resource's pool, `need x (1 - f) x outside price` to the `OWA`
  (`MoneyFlow::OutsideUtilities`). A buyer short of cash pays the local part in proportion and
  goes into deficit for the rest, as for electricity: a service is a cost, never a production
  limit. At the hour's end the payments join the pool's undrawn money and the hour's need
  becomes the next hour's; offices draw the pool by recorded capacity with the existing draw.
  O(service inputs) per building-hour, O(resources) at the hour's end, no allocation once the
  vectors are sized. `ServiceSales::money()` counts the payments, so the conservation checks
  count the pool unchanged.
- **The census share**: the market loop adds each live building's staffed need to the
  resource's business total; an office's provisional share and its joint proof read
  `min(need / office capacity, 1)` of the city, the same for every office (capacity share),
  in place of a routed account. One office of 120 a day with buyers needing 60 is funded at
  0.5 (10 of 20 workers); two such offices at 0.25 each.
- **The planner**: an office proposal claims `min(output - household claims, unmet need)` from
  the pass's output market (the snapshot adds the staffed need as business demand), at its
  unit price; no reachability, no freight. Acceptance reserves its full output, so a second
  proposal finds no unmet need. The proposal's storage retry quotes against the same market.
- **The cost line**: `OperatingCosts::overhead` adds need x `min(workers, worker capacity) /
  worker capacity` x outside price a day, whatever the local offices cover: local supply is
  profit, never a condition of funding. Every solvency reader (census, closure, planner) sees
  it with no further edit.
- **Books**: none of the customer, business or input books changes, so no `journal_*` hook.
- **Save format 141**: `service_sales_resources` gains `business_need`, `hour_business_need`
  and `hour_business_collected` (one row per resource); older saves are refused.

### Utility service layer

Power, water and sewage are networked services resolved independently per service. They are not
freight.

- **Power** is dispatched hourly against metered kWh demand. Connected plants generate the least
  of demand, staffed capacity (50 kW per worker) and its fuel in stock (0.45 kg coal or 1 kg
  peat a kWh). Unmet demand is imported. Each phase meters with the last finished hour's coverage
  and each plant generates that hour's dispatch of its current capacity (`SIM-02-I`), so a change
  in demand or capacity reaches both one hour later. A home's standby load splits equally among its
  household places.
- **Fuel** (`ECON-51` round PT-3): a resource with `power_fuel = true` (coal, peat) is a power
  plant's fuel, and a `power` profile must have exactly one such input with a positive amount, or
  the load fails with the profile's name. It is compiled onto the profile (`power_fuel`), and a
  plant's phase reads it there: O(1) a plant an hour, no allocation. Coal and peat plants share one
  dispatch fraction in proportion to their capacity; the cheaper fuel is not burned first. A plant
  without its fuel has no capacity, and the others carry the load. Fuel a kWh: coal 0.045 mined and
  0.056 bought, peat 0.040 from a field and 0.050 bought. On paper a full peat plant at the top
  wage sells 4,800 a day, burns 960 of peat, pays 80 for machinery and 2,600 in wages, and keeps
  1,160, before freight and its own power. The report's "Fuel Stock" and "Fuel Burned" are kg over
  all plants, whatever they burn; their saved columns still say coal (`ECON-61`).
- **Water and sewage** are local when a staffed connected provider settled operational in the
  last closed calendar day; otherwise they fall back to the `OWA`. Providers share that day's
  local receipts (`SIM-02-G`).
- **Bills:** `local share × local price + missing share × local price × 1.25`. Local prices are
  0.20/kWh, 2.0/m³ water and 1.5/m³ sewage.
- **Rates:** electricity per profile (`electricity = {idle, operating, per_resident}`):
  households use 1 kWh per home plus 5 kWh per resident each day. Workplaces add 1 m³ water and
  1 m³ sewage per day, plus authored per-hectare upkeep for farms and mines.
- Households pay 2 currency per resident per day for water and sewage. Their electricity is
  metered separately; unpaid bills carry forward as arrears and reduce housing reserves.
- Private businesses pay daily even into a negative budget. Unpaid amounts are recorded as owed,
  never as collected revenue.
- City-owned providers deposit fees into the treasury, and `OWA` fallback spend leaves the city.
- **Water and wastewater plants are staffed by load (`ECON-44`).** A plant opens
  `ceil(worker_capacity × residents served / full_crew_residents)` positions, at least one shift's
  crew and at most its full crew. `full_crew_residents` is an optional profile key for a water or
  sewage utility only, above zero; the water plant ships with 1,200 and the wastewater plant with
  1,400, so one plant of each opens 3 and 4 positions up to about 300 residents, 5 and 6 at 600,
  9 and 11 at 1,200 and 9 and 12 from 1,400. A profile without the key opens every position. The
  housed residents are shared equally by the operating plants of the service; a plant that does not
  operate yet counts itself, so it hires for the part it will take over. The hourly funding census
  counts both once from its input copy, in one parallel pass over buildings and households, and
  saves nothing new. A worker over the funded positions goes unpaid and leaves after two days, as at
  any workplace. One worker still keeps the service.
- **Electricity funding policy:** the citywide setting sets power-plant staffing; per-plant
  overrides survive citywide changes. Non-finite inputs are rejected.

### Smoke

`CIV-02`. A workplace gives off smoke (dust and smell included) by its profile and by what it
really made. No rule, price or resident reads the grid yet; the smoke view draws it.

- **View:** drawn from 1. "Light" from 1 and "Heavy" from 60, one smooth change of colour with full
  red reached at 60 and darker after it, as smoke bothers evenly more up to 60 and no more past it.
  It is renewed and held as the [noise view](#noise) is, and levels are rounded down the same way.

- **Source:** a profile states `smoke` (0 to 100: the smoke at the workplace at full output) and
  `smoke_reach_m` (40 to 1,200 m: where it has fallen evenly to nothing). Load failures, each
  naming the profile: one without the other, a value outside its range, or either on a `store`,
  `service_store` or `demand_sink`: a shop is no source. A profile that states neither gives off
  none.
- **Output:** each hour a workplace adds its share of full output to its day
  (`Building::daily_activity_hours`, beside its electricity); at its daily phase the sum over 24
  becomes `recent_activity`, yesterday's output from 0 to 1. A power plant adds the power it
  delivered over its capacity, not its readiness. The size of a mine or peat field does not scale
  it. An idle, deserted or unstaffed workplace gives off nothing.
- **Cell:** each 40 m cell, by the distance `d` of its centre from the building's:

  ```text
  target = min(100, sum of smoke x output x max(0, 1 - d / reach))
  smoke += (target - smoke) / 5        once a day, up and down
  ```

  About half of a change shows after 3 days, nine tenths after 10. A building that is removed or
  replaced leaves its smoke on the land, which clears by the same fifth a day.
- **Work:** the day's sweep ([snapshots](simulation.md#snapshots)) visits the cells within each
  working source's reach once (79 at 200 m, 314 at 400 m, 2,827 at 1,200 m) and every cell of the
  map once; no allocation. One addition an hour a workplace.

| Profile | `smoke` | `smoke_reach_m` |
|---|---:|---:|
| `pulp_mill_basic` | 90 | 1,200 |
| `power_plant_basic` | 85 | 1,000 |
| `steel_mill_basic` | 80 | 800 |
| `peat_power_plant_basic` | 75 | 1,000 |
| `coal_mine_basic` | 50 | 400 |
| `wastewater_treatment_basic` | 45 | 400 |
| `paper_mill_small` | 40 | 500 |
| `machinery_factory_basic` | 30 | 300 |
| `peat_field_basic` | 20 | 300 |
| `sawmill_basic` | 20 | 250 |
| `food_processor_basic`, `element_factory_basic` | 15 | 200 |
| `components_factory_basic`, `furniture_factory_basic`, `machine_shop_small`, `print_shop_small` | 10 | 150 |
| `joinery_small`, `bakery_small` | 5 | 100 |

### Chimney smoke

`CIV-07`. Looks only: the smoke over the models' [chimneys](buildings.md#chimneys) moves no number
of the simulation, not the smoke grid above either, and has no effect on happiness. Rust decides
which chimneys smoke (`render/chimney_smoke.rs`), `chimney_smoke.gd` and its shader draw it.

| Chimney | On | Smokes |
|---|---|---|
| `factory` | a workplace whose profile states `smoke` | round the clock, as strong as `recent_activity`, in the profile's `smoke_tone` (0 white steam to 1 black, pale grey, 0.12, when not stated): a long plume that leans with the wind, and from an opening of 2 m a tall stack's, over twice as long |
| `house` | a building with residents | thinly, one day in three by the chimney's seed, 6 to 9 and 17 to 23 |
| `factory` or `house` | any other workplace, and a `house` one at a works | thinly, round the clock, when it worked yesterday |
| `vent` | anything | never |

A building under construction or deserted gives none. The seed comes from what the building keeps
through a save and a change of level, so a loaded city smokes as the saved one; nothing is saved.
White (`smoke_tone = 0.0`) are both power plants, the pulp and paper mills, wastewater treatment and
food processing.

- **Buffers:** one a 512 m building chunk, 16 floats a chimney, the works' plumes first
  (`take_chimney_smoke`). The shader decides the homes' hours by the rule in `home_smokes`; the smoke
  comes up and dies down over six minutes. A rendered test compares the two rules.
- **Drawing:** at most two draws a chunk in range: the works', a strip of 20 puffs a chimney, and the
  thin smoke, 5 puffs. Thin smoke fades out from 300 to 400 m, the works' from 3.5 to 4 km. The shader
  places each puff from the wind's clock, so smoke holds still in pause and drifts at normal pace at
  32x. No particle systems, screen or depth reads: the Compatibility renderer draws it too.
- **Light:** the sun's light on a cloud (`scene_cloud_sunlight`, from the lighting's own cloud colours,
  gone at sunset with the key light), the clouds' shadow, and the horizon's sky. By night the shader
  dims the sky's share by a tint of its own: every published light is too bright for a dark shape.
- **Work:** nothing in a frame without a change. A changed building builds its chunk again; a load
  or a road edit all of them, in parallel. New residents and yesterday's work show from the day's
  turn, when one chunk a frame is looked at and built again only if one of its chimneys changed.

### Noise

`CIV-02`. A street is as loud as the traffic that really drove on it, and a workplace as its work.
The loudest source is heard, not the sum, and a source that stops is gone the day after. No rule,
price or resident reads the grid yet; the noise view draws it.

- **View:** drawn from 20 ("Heard"), with a sharp line at 50 ("Bothers people"), where it begins to
  bother. Levels are rounded down, so that no cell shows a limit it has not reached. While the view
  is open it is renewed on the first frame of the next day; with no view open no image is made or
  held. One texel a 40 m cell, O(cells). Nothing about smoke or noise is shown when a building is
  placed or zoned.

- **Count:** a vehicle that drives onto a road adds its weight to that road's day
  (`RegionGraph::count_traffic`): a car 1, a van or a hearse 3, a box truck or a garbage truck 6, a
  truck and trailer 10; the city's street sweeper as a van, 3. Each road
  between two junctions is entered anew; a lane change, a junction's own lanes and a vehicle that
  a road edit puts back are no entry. Walkers, cyclists and the player's own vehicle add nothing.
- **Level at the road:** by the day's units and the speed limit, to the nearest whole. Every
  doubling of the traffic is 10 more:

  ```text
  U     = units x (limit / 50)^2
  level = clamp(10 x log2(U / 20), 0, 100)
  ```

- **Cell:** each 40 m cell has the loudest of what is heard at its centre: a road's level less 10
  for every 40 m to the road's nearest place, and `noise x output x (1 - d / reach)` of a workplace,
  with yesterday's output as for [smoke](#smoke). Residents are bothered from 50. A tunnel is not
  heard; its open ends are.
- **Workplace:** a profile states `noise` and `noise_reach_m` under the same rules and refusals as
  `smoke`. A shop makes none: its deliveries are heard on its street.
- **Day:** the sweep takes each road's count at that road's own slot of the day's first half, so
  what is heard is always 24 hours of traffic. The count belongs to the edge's id and is saved: a
  new road and the second half of a split start at nothing, a joined road keeps the count of the
  one whose id it keeps, and an undo that takes a road away takes its count too.
- **Work:** one relaxed atomic addition a road entered; no allocation. A quiet road costs the
  sweep nothing; one of level `L` some `(L / 5 + 1) x (L / 5 + 2)` cells every 40 m of its length
  (462 at level 100), a workplace the cells of its reach.

| `U` a day | 20 | 40 | 160 | 640 | 1,280 | 2,560 | 5,120 | 20,480 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Level | 0 | 10 | 30 | 50 | 60 | 70 | 80 | 100 |

At 40 km/h a street reaches 50 with 1,000 units a day, at 50 km/h with 640, at 80 km/h with 250.

| Profile | `noise` | `noise_reach_m` |
|---|---:|---:|
| `steel_mill_basic` | 95 | 400 |
| `coal_mine_basic` | 90 | 400 |
| `sawmill_basic` | 90 | 300 |
| `pulp_mill_basic` | 80 | 300 |
| `machinery_factory_basic` | 80 | 250 |
| `power_plant_basic`, `peat_power_plant_basic`, `paper_mill_small` | 75 | 250 |
| `element_factory_basic`, `furniture_factory_basic`, `machine_shop_small` | 70 | 150 |
| `food_processor_basic` | 65 | 150 |
| `joinery_small` | 65 | 120 |
| `forestry_basic`, `peat_field_basic` | 60 | 200 |
| `components_factory_basic`, `print_shop_small` | 60 | 120 |
| `bakery_small` | 40 | 80 |

**Measured 2026-12-29** (`print_noise_of_the_baseline_cities`, the cities on the frozen Kuopio
stock, day 12, every street at 50 km/h): units a day and the level at the road.

| | 10,000 residents | 30,000 residents |
|---|---:|---:|
| Loudest road, out of the city | 2,088, level 67 | 3,410, level 74 |
| Tenth loudest road | 611, level 49 | 973, level 56 |
| Middle home street | 121, level 26 | 136, level 28 |
| Middle shopping street | 121, level 26 | 121, level 26 |
| Busiest shopping street | 367, level 42 | 1,100, level 58 |
| Shopping streets at 50 or more | 0 of 90 | 3 of 300 |
| Households over 0, 50 and 70 | 100, 35 and 4 % | 100, 31 and 2 % |
| Households over 50 by streets alone | 0.1 % | 0.1 % |

The largest slot of the sweep visits some 3,700 cells for the loudest road, 529 m long.
## Logistics model

`logistics.rs` and `logistics/`:

- **Shipments:** building-level batched shipments with a stable ID, resource, kg (at most one
  payload), source and destination (building or border node), carrier, quote and status:
  `Queued`, `InTransit`, `Returning`, `Fulfilled`, `Failed` or `Expired`.
- **Reorders:** inputs reorder below `reorder_threshold_days` toward `stock_target_days`, at most
  one open normal request per resource and buyer. Suppliers cap outbound reservations, and hourly
  review is not hourly trucks.
- **Money for an order (`ECON-57`):** an order is paid at once and takes at most the budget less
  one day's wages of the workers the business has (`input_purchase_budget`: O(1), no state). A new
  factory reorders after its first export left and before the border pays it; without the rule that
  order took the wages of those hours. A smaller order is rounded down to batches; under one batch
  nothing is ordered, and the business asks again at its next hourly phase. Its exports go on
  meanwhile (`ECON-58`): they are what fills the till. City services order on the treasury.
- **Reservations:**
  - creating a shipment reserves source stock and buyer demand;
  - the planning slot loads the stock into the shipment at its end; the carrier leaves near a
    target slot in the hour ahead, levelled per minute (`SIM-02-J`), and the seller is paid only
    on delivery;
  - failure, expiry, cancellation, building removal or the loss of a border's last road
    (`SAVE-06`) releases both sides deterministically, refunding buyers (or the treasury for
    city services);
  - a delivered shipment stays settled when an endpoint is removed.
- **Carriers:** one truck agent per shipment. It goes source → destination, then returns empty
  to its origin; the return leg holds no reservation. Delivery and return are settled when the
  truck arrives. Travelling legs time out after
  `max(6, 4 × eta_hours + 2)` operational hours.
- **Supplier search:** `SupplierCandidateIndex` lists a supplier under a resource only while its
  unreserved stock fills one batch. Searches scan chunk rings outward from the buyer and stop at
  the nearest qualifying supplier, so an empty search ends at once (`ECON-15`). The index is a
  rolling snapshot (`SIM-02-I`): freight requests read the listing the previous hour's
  sweep built, each supplier as it stood at its slot of that hour, and the choice still checks
  the supplier's live stock.
- **Routing:** freight routes use the exact car-access abstraction of the entrance cache, with
  direct same-lane frontage travel when the exact points are in forward order. Quotes and the
  route cache keep it in every city. A carrier's own plan to or from a building with a published
  dock ends or starts at the building's freight gate instead (`PARK-20`): the truck stands in a
  free dock until its `FreightCheck` delivers, or with every dock held goes on from the gate to
  the door at once, and a dispatch from a building with a free dock starts in it. A delivery's
  timing moves by the yard route's seconds; prices, reservations, refunds and leg timeouts do not
  change, and a city without docks is bit-identical
  ([freight yards](traffic.md#stage-a2-trucks-use-docks-park-20-as-built)).
- **Border quote preparation:** retain the existing per-border network tables for dispatch,
  and derive their exact per-node minimum once per routing revision or border-set change.
  This additional preparation costs O(nodes × borders), with O(nodes + borders) storage;
  subsequent building quote refreshes cost O(buildings), evaluating live frontage delay once
  per arrival end. The minimum uses the original table's f32 values and the original order of
  frontage/local additions, so fees remain bit-identical. It does not select a dispatch border.
- **Retries:** an input order that fails asks again at the building's next hourly phase and does not
  hold back its exports; any other failure enters a cooldown that ends at that phase. Failures
  escalate to a visible terminal state after 3 attempts. Terminal states never block recovery after
  cooldown, budget, supplier or road changes. A route topology change (a building, entrance or CCH
  revision) clears the failures; a metric change keeps them. A save keeps the failures and whether
  the freight route cache was current (`scheduler_state.freight_route_validity`, save format 120,
  `SAVE-08`), so the loaded game keeps them until a real routing change, as the running game does.

## Private construction

Demand-selected private buildings enter the world as construction sites. The record exists at
once, so the parcel is claimed and the site renders, but it supplies no homes, jobs, production,
shopping, utilities or parking until completion (its lot's bays and its door's parking list are
published then, [`traffic.md`](traffic.md#construction-sites-perf-25)).

- **Durations** (`runtime_tuning.construction`): 6/12/18 hours for residential, 8/16/24 for
  commercial, 12/24/36 for industrial, by level. A site completes its duration and half a game
  minute after it starts, at its own slot (`SIM-02-D`), not on the hour. The half minute
  (`CONSTRUCTION_COMPLETE_DELAY_SLOTS`, `PERF-25`) keeps a completion out of the slot of that
  hour's first construction start, so their parking publications never share a frame; it never
  moves a completion into another hour or across the census window's start.
- **Committed capacity:** demand counts constructing and queued projects as committed, so no
  duplicate is started.
- **Instant changes:** upgrades and downgrades are instant replacements; only fresh spawns build.
- **Visuals** follow the same continuous construction clock in every private zone.
  A slab and starter bars precede the walls. From 12% to 72% the model is cut in place.
  Netting starts coming down at 75%, scaffold lifts at 80% and yard sand clears in patches
  over the last tenth. [Rendering details](terrain.md#private-construction-rendering).

## Building Bankruptcy

This applies to private commercial, industrial, field, extractor and privately operated utility
businesses; city-owned facilities are excluded. At the building's daily phase, in settlement
order (`SIM-02-G`):

1. **Check:** if its last window ended in `budget_distress` and this one is insolvent too, mark
   `is_deserted`. A building always gets one full distress window first. A window is insolvent
   when the budget is negative or a wage went unpaid for lack of cash after selling output.
2. **Utilities:** charged even into a negative budget.
3. **Distress:** if the budget is negative, liquidate all output on hand at distress price
   (`catalog × owa_distress_liquidation_multiplier` = 0.25) and set `budget_distress`; a window
   that left a wage unpaid for lack of cash sets it too; otherwise clear it. Cargo a shipment has
   loaded has already left the stock.

**Wages** are paid at each worker's own daily phase from the budget. When cash is short, the
employer first sells enough output at distress price to cover the wage. Otherwise the worker
goes unpaid, and wages never push the budget negative.

Desertion is permanent. A deserted building leaves supplier search, hiring, production and demand
capacity; its workers are ejected at the start of the next workplace pass. Clearing empty deserted
sites belongs to demand ([`demand.md`](demand.md#failed-site-clearance)). That clearance reads zoned
land only, so a deserted farm, mine or placed processor stands until the player removes it.

## Level-change viability

Demand proposes level changes, zoning defines the legal family, and this section defines economic
viability (`demand/viability.rs`, `runtime_tuning.viability`). Poverty never triggers a building
level change.

- **Residential upgrade:**
  - occupancy is at least the target level's minimum (0 / 0.65 / 0.85);
  - every occupant household meets the target level's move-in reserve;
  - their mean happiness is at least 40 for level 2 and 50 for level 3 (`CIV-09`,
    [demand](demand.md#level-changes)).
- **Residential downgrade:**
  - occupancy is at most the current level's maximum (1.0 / 0.20 / 0.15);
  - the lost homes fit within the ready housing left after workplace claims, the 10% vacancy
    reserve and homes for unhoused households.
- **Business upgrade:**
  - staffing ratio is at least 0.85, and stores also need stock;
  - industry also needs input coverage of at least 0.75 and output headroom of at least 0.25;
  - selection then requires the target's recurring income to cover its costs (retained staff and
    target-level tax), and cash, usable stock and same-recipe paid cargo to cover its working
    capital;
  - extra workers must come from unemployed adults or ready homes, and its customers are reserved
    alongside other projects.
- **Business downgrade:** allowed only to repair an operation that fails its income or capital
  check, using a replacement that passes both.

## Runtime constraints

New economy work reuses the household and building stores, resource catalog, supplier index,
customer indices and routing and chunk indices:

- **Aggregation bound:** O(H × C + B × P + S) per pass for H households, C consumption
  categories, B buildings, P profile ports and S shipments. Routing and candidate selection are
  bounded separately.
- **No full scans:** no household-to-every-shop or building-to-every-supplier scans, no per-agent
  inventory, and no hot-loop allocations.
- **Parallelism:** bulk passes use Rayon with deterministic reduction order.

## Validation

### `ECON-11` balance tests

`rust/economy/src/simulation/economy/balance_tests.rs` checks the shipped file on paper:

- **Solvency:** every business is solvent at full staffing and maximum wages, with local inputs
  where a producer exists and imports otherwise (`shipped_businesses_are_solvent_at_full_staffing`).
- **Self-check:** a test confirms the solvency check reports a loss.
- **Jobs baseline:** the closed-chain jobs-per-1,000-residents figure matches its recorded value.
- **Exports:** basic industries profit from exporting all output.

These are necessary, not sufficient, because they omit overhead, weak sales and timing. Worksheets
(`starter_ledger`, `producer_balance_sheet`) are ignored tests run on demand. Run:
`cargo test -p metrum_rise_economy economy::balance_tests`.

### `ECON-12` growth scenario

`GrowthScenario::starter_town` (`nodes/sim/core/scenario.rs`) builds a flat 2 km town through the
player paths:
- a border road and main street with commercial zoning;
- residential and industrial cross streets, painted six cell rows deep so the deep lots fit, the
  centre street's north half at medium density;
- the [frozen test pack](agent_tools.md#frozen-test-pack-tools-57) `kuopio-test` but its kiosk,
  with the bundled parking lots and vehicles, embedded with their parts' LOD0 bounds (`TOOLS-57`
  TP2; before, the Kenney test pack). The kiosk is left out because its `grocery_kiosk` store
  takes the town's food demand before a grocery opens. On day 30 the town stands 69 buildings:
  51 houses, 3 rowhouses, a grocery, a pharmacy, a barber, 5 food and 7 machinery factories,
  with 62 households, 110 residents, 89 employed and 7 vacant places (since `DEM-03`; before,
  50 houses, 4 rowhouses, 60 households and 14 vacant places).

It then runs frame by frame at 32×. `rust/checks/tests/growth_scenario.rs`:

- `concurrent_and_unobserved_runs_record_identical_years`: determinism across concurrent runs, and
  observers do not change outcomes: a third run has one for sixty days of its middle only.
- `starter_town_funds_industry_services_households_and_city_for_four_years`: the four-year
  healthy-growth acceptance (two years until `CIV-04`), with firms reconciled individually. Since 2026-12-30 (`CIV-03`) on
  `GrowthScenario::starter_town_with_services`: the same streets and zoning with the works 1.1 km
  from the homes, out of reach of a steel mill's smoke, and a school, a churchyard and a waste
  station on the main street between them, a quarter less industrial land and an income tax of
  15 % ([why](happiness.md#the-town-tests)); since `CIV-04` with a hospital and a fee of 140.
- `producer_town_grows_and_funds_its_firms_households_and_city_for_two_years`: `DEM-02-A`, using
  `GrowthScenario::producer_town_with_school` (the same streets plus a placed farm, coal mine and
  power plant, and a school of 150 places from the founding, since the shipped workplaces ask for
  schooled workers, `ECON-35`; since `CIV-04` also a hospital, for a fee of 140). The full town's population moves in waves of births and deaths of a
  few percent, and a year is shorter than such a wave can average out. Over two years a real decline
  still fails the 2 % bar. Measured 2026-12-25, second half against first, residents and employed:
  -4.9 % and -6.0 % over one year, -0.2 % and -1.0 % over two; the means of three years are 392, 394
  and 393 residents and 235, 235 and 233 employed. The checks on the last 90 days (every kind of
  firm earns cash, no empty household, no unpaid transfer, a positive city balance) hold at the end
  of each year. The mine's 1 ha deposit is worked out on day 518, so its cash is not checked in the
  second year.

Both two-year and producer-town tests also assert the `DEM-02-C` vacancy bound.

The library suite adds scarce-labor expansion, recovery and two reload-continuation cases.
Recovery and expansion warm the starter town up for 30 days, as it stops changing after its 10th
day but for cash; recovery's report changed with `CODE-21` `T2` (2026-11-08). Expansion kept 365
days until `ECON-28`: at 30 and 45 days one entrant ended below its 95% staffing bound (90.3%,
75.4%), the workforce calendar's accounting gaps, fixed in `ECON-28` round `E2`, after which
every warm-up from 10 to 200 days ends with all entrants at 99.7% or more. Two of them (115 and
140 days) stopped instead on a parking assertion at the expansion's road commit (`PARK-11`);
with that fixed and the [refill crew](#funding-census-econ-17) (`ECON-24`, round `E3`), 10-200
days by 5 and 21-40 days by 1 all pass (worst entrant 99.74%). Round `E4` shortened it to 30
days; the committed test with its warm-up swept over 21-40 days by 1 passes all 20 (worst
entrant 99.74%).
The 100 ha start places a mechanized farm or a labour-intensive coal mine (500 jobs) west of the
town in a 4 km world and runs 90 days: the farm must trade at a profit, the mine must lose money
on its owner's capital without fresh equity or advertising full staffing it cannot fund. The
farm keeps the starter town; the mine's town has residential paint on the west cross street
only (44 homes). With both streets the mine broke even near 128 working adults and the town's
84 homes brought 113-132 by their applicants' draw, so the expected loss was a coin toss on the
seed (3 of 24 shifted seeds profited, the case's own seed too once `ECON-28` admitted the
calendar's families). Over 25 applicant seeds the one-street town brings 57-72 adults and the
mine loses 237,064-305,201 over the 90 days on `ECON-28`'s branch (`dev`: 375,533-492,962, three
seeds bankrupt by day 90), so the case tests a labour-starved mine, not a draw (round `E4`).
`METRUM_GROWTH_{REPORT,LONG_REPORT,EXPANSION_REPORT,RECOVERY_REPORT}` and `METRUM_PRODUCER_TOWN_REPORT` write reports, and the
saved-town replay (`diagnose_saved_city_growth`, ignored) uses `METRUM_DIAG_{SAVE,MODS,REPORT,DAYS}`
with a copied save and read-only mods. Economic changes that must not alter behavior compare
these five reports byte for byte.

### Performance contract (`PERF-01`–`PERF-05`)

**Scope clarified 2026-10-14:** the deliverable is a fast diagnostic benchmark suite.
`PERF-01`, `PERF-02` and `PERF-06` infrastructure is complete; fixing the simulation scaling
issues in `PERF-03`–`PERF-05` is parked. Existing budgets and counters remain visible and
unchanged. A reported budget failure describes measured simulation performance; it does not
mean the diagnostic suite is unfinished. Earlier implementation notes below retain their
historical acceptance status.

Routine commands:

```bash
./run.sh --perf-contract                 # Full overview; latest cached run: 64.20 s
./run.sh --perf-contract --phase census  # One phase at both tiers
./run.sh --perf-contract --agents        # Short agent-tick checks only
./run.sh --perf-contract --diff HEAD     # Select affected phases; keep full-day coverage
```

The runner writes timings, work counts and failures to `report.json` under its artifact
directory. The counts are deterministic except the CCH searches (`PERF-41`, below). Current full runs return exit code 1 for the known budget/scaling failures
while retaining the complete report. Compilation and initial snapshot generation are reported
separately from cached runtime; `--binary "$TEST_BINARY"` skips compilation. Use `--plan` to
inspect selection without running, and `--prepare --keep-baseline` to prepare snapshots and
retain the first baseline executable (it deliberately refuses to overwrite an existing one).

In a round's timing session the contract runs as rows of `./run.sh --timing`
([timing levels](simulation.md#timing-levels-and-the-session-runner-perf-19)): prepared before
the locks; at every landing the branch runs `--diff` and the full days, and the control's rows
come from the session cache (a merge times both).

Every economy change keeps these checks. They replace `ECON-13` (closed 2026-10-12), whose
100k runs took hours. The contract uses saved cities, deterministic work counts and one run per
tier, so a full check takes minutes. No 100k tier is measured (removed by the user on
2026-11-09, [`simulation.md`](simulation.md#decisions-2026-11-09)); the 1M tier is deferred. The
100k figures below are history.

**Fixtures.** Two separate `PopulatedCity` workloads at 10k and 30k residents use the ordinary
save format. The day-12 baseline retains the original census, staffing and search workload.
The day-16 fiscal-stress workload starts from that baseline, sets commercial and industrial
property tax to 500 through the ordinary policy API, then advances normally. It must place
or remove buildings in every subsequent hourly interval. Initial job locks are unchanged.
Both workloads independently retain all time and work-scaling limits below; their results
are never pooled. Churn coverage belongs to the fiscal workload, while the original baseline
churn is still reported. Bankruptcy reduces employment, so fiscal results cannot substitute
for baseline performance acceptance.

Each snapshot records its save-format and fixture revisions, tier and boundary; the runner
regenerates it when these change. The file name carries the first 16 hex digits of the revision
(`populated_city_<residents>_<revision>.sqlite`, `fiscal_stress_<residents>_<revision>.sqlite`,
since `PERF-19`) and the prepare reports print the whole key, so builds with different keys share
one cache directory without overwriting each other's cities. Generation must show that loading preserves every subsequent
hourly `GrowthDayRecord`, placement/removal counts and the checked agent movement/schedule state
through the next daily boundary. Fiscal generation also enforces 24/24 active intervals before
publishing its cache. Snapshots are local build products and are not committed.

**Parking supply (`PARK-02`).** The fixture's cross streets carry a parking lane on both kerbs,
the rows and border trunks none, and a small lot stands on every other row block in a
checkerboard, placed before the rows are zoned. A row has no depth to give: its back-to-back lots
fill its band between streets. Each household's car starts parked near its home, like the household
placed at home: without that, a city admitted at once queues every car at the border, days of a
road's capacity (14,576 cars at 30k). A car with no free bay near home stays stored and arrives as
in the game. `parking_supply.rs` holds the fixture to this; `commit_locality.rs` inherits it.

Fixture revisions hash the fixture source and algorithm marker, bootstrap JSON/TOML
manifests, `economy/profiles.toml`, and `demand/growth_profiles.toml`. Relative paths and
contents participate, so changed tuning or renamed assets cannot silently reuse a city
generated from different inputs. Meshes and textures are excluded because fixture setup
does not read them. Since `PERF-41` the revision also hashes the recorded `SIM-02` days (the
runs of `tools/sim02_fingerprints.json` as the binary was built, not the file's build identity
or recording time): a simulation change that alters the cities moves its day fingerprints, and
recording them (`tools/game.py record sim02`) gives it its own cities, with no hand bump of the
algorithm marker, which moves only when the inputs or their hashing change. Until a branch
records, it reads the control's cities: the timing runner prepares a shared key on the control
first and never lets the branch publish under it
([`simulation.md`](simulation.md#timing-levels-and-the-session-runner-perf-19)). Each snapshot's
`perf_fixture_meta` names the SHA-256 of the binary that generated it (`generator`), and the
prepare records print it, so a city another build left under a key is visible.

**The CCH counts' spread (`PERF-41`).** `cch_point_searches` (and so `cch_searches`) differ
between identical runs on one snapshot: the parking answers pass hands its candidates to workers
off one counter, and the workers share one leg cache, so which legs a worker finds priced, and
whether two price one leg at once, depends on scheduling; answers do not. Two contract runs on
fresh 30k snapshots (2026-12-03, release test binary `fdac45899ce52ce1`, eight workers, P-cores,
both locks; branch `perf-41`): 74,406 and 74,443 point searches at 10k (0.050 %), 214,505 and
214,553 at 30k (0.022 %); every other count of the 18 day and phase rows was equal, and the
fiscal days' CCH counts too. The `PERF-41` analysis saw 17 of 53.6k and 45 of 190.1k on the
earlier city. Deterministic counts would need the pass to assign candidates statically and
publish its legs after the pass, as the workplace search does since 2026-10-14 (below): that
gives up its load balancing and its within-pass sharing, a per-tick change to time at level F,
not part of a tools round. So the contract tolerates it explicitly: the verdict keeps its exact
limit, and a `cch_searches` result within about 0.2 % of its limit (0.1 % on each tier's
count, twice the measured spread) is printed as a `NOTE` and kept under `spread_notes` in the
report, because a rerun may flip it. Neither run came near: baseline 2.88 against 3.50; the fiscal day's
3.54 against 3.50 fails with equal counts in both runs (`PERF-42`).

#### Landing of `int-econ2` (`ECON-22`, `ECON-41`)

Level L, 2026-12-22, `dev` `2422104d3` (test binary `5050e10f67019497`) against `6525f3854`
(`70d22227f94da22c`), eight workers on the P-cores, `./run.sh --timing --level L`, unprofiled release
builds, C B B C at 32x and C B B at 1x. The misses are accepted by the user; `PERF-43` keeps them.

| 30k city | `dev` | `int-econ2` | Change (tolerance) |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.503 ms | 3.592 ms | +2.5 % (1.4 %), missed |
| 32x hourly slot, mean a frame | 1.053 ms | 1.350 ms | +28.3 % (2.5 %), missed |
| 32x worst unpreempted frame | 10.73 ms | 11.41 ms | +6.4 % (6.0 %), missed |
| 32x p99, p99.9 | 7.84, 9.52 ms | 8.06, 9.68 ms | level |
| 1x mean frame | 1.189 ms | 0.965 ms | -18.8 %, better |
| 1x worst unpreempted frame | 8.80 ms | 7.38 ms | -16.2 %, better |
| 1x hourly slot, mean a frame | 0.0440 ms | 0.0532 ms | +20.9 % (6.1 %), missed |
| K22 road commit | 7.95 ms | 7.91 ms | level |

One of the two 1x branch rows was noisy, so the 1x tolerances are the doubled ones. The first
session of the branch missed by more (32x mean +12.2 %, slot +58 %). An attribution put 70-80 % of the
slot's rise in the route estimates of the quickest-store ranking and 15-20 % in a second closure
pass of every census over a rounding step. Two fixes with equal results (all 56 `SIM-02` days) followed:
the one share expression (closure passes of the 30k day's 25 censuses 50 to 25, supplier searches 63,474 to
31,901) and the kept route sweeps ([routing](entrance_and_exit.md), sweeps of a day's store scans 221,898 to
105,579). The economy contract: `buyer_sites_built` per rebuild grows 1.00 to 3.67 from 10k to 30k
against a 3.605x limit (new on the branch); the fiscal day's `cch_searches` fails on both sides (`PERF-42`).

#### Landing of `int-econ3` (`ECON-36`, `ECON-37`, `ECON-40`)

Level L, 2026-12-22, `dev` `6525f3854` (test binary `70d22227f94da22c`) against `220d7fb5b`
(`5089cd2ee0dee6a8`), eight workers on the P-cores, `./run.sh --timing --level L`, unprofiled release
builds, C B B C at 32x and C B B at 1x, each side on its own prepared cities. The three misses are
accepted by the user; `PERF-44` keeps them.

| 30k city | `dev` | `int-econ3` | Change (tolerance) |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.547 ms | 3.629 ms | +2.3 % (1.4 %), missed |
| 32x hourly slot, mean a frame | 1.348 ms | 1.419 ms | +5.3 % (2.5 %), missed |
| 32x p99 | 7.91 ms | 7.27 ms | -8.0 %, better |
| 32x p99.9, worst unpreempted frame | 9.61, 11.44 ms | 9.77, 11.02 ms | level |
| 32x frames over 8 ms | 25 | 16.5 | reported |
| 1x mean frame, worst unpreempted frame | 0.985, 7.44 ms | 0.989, 7.63 ms | level |
| 1x p99.9 | 4.13 ms | 3.32 ms | -19.5 %, better |
| K22 road commit | 8.07 ms | 8.25 ms | +2.2 %, one row a side |

The 32x acceptance (worst frame 8 ms) fails on both sides, as before (`PERF-38`). The economy contract:
the baseline day's `cch_searches` grow 3.77 times from 10k to 30k against a 3.605x limit (new on the branch;
`dev` 3.57), `buyer_sites_built` per rebuild no longer fails, and the fiscal day's `cch_searches` fails on
both sides (4.43 times on `dev`, 3.97 on the branch; `PERF-42`). The 30k baseline day has 9,448 shopper
dispatches for `dev`'s 8,369 (+13 %) and 412,840 point searches for 373,519 (+11 %); its hour mean is 2.70
for 2.93 ms. More shopping is the likely cause of the misses, not profiled. In the 30k fiscal-stress day the
hour mean rises from 11.44 to 24.67 ms, which no limit covers: planning takes 517 for 193 ms of the day,
2,266 residents are employed for 634 and 2,546 shoppers leave for 348. That the busier city explains the
whole rise is not shown.

#### Landing of `int-4` (`ECON-43`, `ECON-49`, `ECON-50`, `BUILD-09`)

Level L, 2026-12-23, `dev` `220d7fb5b` (test binary `5089cd2ee0dee6a8`) against `cf4047d88`
(`b135928799177b3b`), eight workers on the P-cores, `./run.sh --timing --level L`, unprofiled release
builds, C B B C at 32x and C B B at 1x, each side on its own prepared cities; the control's 1x, K22 and
contract rows are the last landing's, the same binary on the same boot. The parked-car change that landed
with it (`RENDER-99`) touches only the picture and was timed there.

| 30k city | `dev` | `int-4` | Change |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.592 ms | 3.049 ms | -15.1 %, better |
| 32x hourly slot, mean a frame | 1.402 ms | 1.011 ms | -27.8 %, better |
| 32x p99 | 7.13 ms | 6.60 ms | -7.4 %, better |
| 32x p99.9, worst unpreempted frame | 9.44, 10.97 ms | 9.18, 9.85 ms | level, better |
| 32x frames over 8 ms | 13.5 | 11.5 | reported |
| 1x mean frame, worst unpreempted frame | 0.990, 7.89 ms | 0.883, 7.32 ms | better, level |
| 1x p99.9 | 3.40 ms | 2.88 ms | -15.3 %, better |
| K22 road commit | 8.25 ms | 8.04 ms | -2.5 %, one row a side |

The 32x acceptance (worst frame 8 ms) still fails on both sides (`PERF-38`). In the economy contract only
the fiscal day's `cch_searches` fails (64,514 to 260,455, 4.04 times against a 3.605x limit; 3.97 on
`dev`, `PERF-42`); the baseline day passes again. The 30k baseline day has 242,974 point searches for
412,840 and 8,430 shopper dispatches for 9,448: stores open with stock, so fewer shoppers look for a
second store. The day takes 10.3 s for 11.8, but its hour mean rises from 2.75 to 3.95 ms, repeated in
three quiet pairs and not explained; the limit is 120 ms.

#### Landing of `int-5` (`ECON-46`, `PARK-47`, `TRAFFIC-50`, `TOOLS-72`)

Level L, 2026-12-23, `dev` `82183d83b` (test binary `a8f21c4b9b8c60f7`) against `5442efb27`
(`e8b6f5480bfd222d`), eight workers on the P-cores, `./run.sh --timing --level L`, unprofiled release
builds, C B B C at 32x and C B B at 1x, each side on its own prepared cities. The first session shared the
machine with a test suite and is void; every row below but the branch's contract row is its rerun.

| 30k city | `dev` | `int-5` | Change |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.119 ms | 3.109 ms | -0.3 %, level |
| 32x hourly slot, mean a frame | 1.025 ms | 0.993 ms | -3.1 %, level |
| 32x p99 | 6.76 ms | 6.88 ms | +1.8 %, level |
| 32x p99.9, worst unpreempted frame | 10.11, 10.20 ms | 9.59, 9.62 ms | level |
| 32x frames over 8 ms | 14 | 12 | reported |
| 1x mean frame, worst unpreempted frame | 0.924, 7.23 ms | 0.943, 7.72 ms | level |
| 1x p99.9 | 3.75 ms | 3.06 ms | level |
| K22 road commit | 8.67 ms | 8.46 ms | one row a side |

The 32x acceptance (worst frame 8 ms) still fails on both sides (`PERF-38`). In the economy contract only
the fiscal day's `cch_searches` fails (3.66 times from 10k to 30k against a 3.605x limit; 4.04 on `dev`,
`PERF-42`). The 30k baseline day makes 227,322 point searches for 242,975 and the fiscal day 207,340 for
258,157; the cause was not traced. The branch's contract row is from the void session, so its counts stand and its times do not compare (30k hour mean 4.60 ms against a quiet
3.94 on `dev`; the limit is 120 ms).

#### Landing of `int-6` (`ECON-38`, `RENDER-101`, `PARK-49`, `PARCEL-83`, `PARCEL-86`)

Level L, 2026-12-23, `dev` `5442efb27` (test binary `e8b6f5480bfd222d`) against `88ff151b9`
(`0cd51e4bcdebb32e`), eight workers on the P-cores, `./run.sh --timing --level L`, unprofiled release
builds, C B B C at 32x and two passes of C B B at 1x, each side on its own prepared cities. The control
rows of K22 and the contract were timed with the second pass.

| 30k city | `dev` | `int-6` | Change |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.059 ms | 3.118 ms | +1.9 %, over the 1.4 % tolerance |
| 32x hourly slot, mean a frame | 0.971 ms | 0.995 ms | +2.4 %, level |
| 32x p99 | 6.60 ms | 6.61 ms | +0.2 %, level |
| 32x p99.9, worst unpreempted frame | 9.63, 9.99 ms | 9.41, 10.33 ms | level |
| 32x frames over 8 ms | 12 | 12 | reported |
| 1x mean frame, two passes | 0.889, 0.889 ms | 0.904, 0.901 ms | +1.7, +1.3 % |
| 1x p99.9, two passes | 2.67, 2.90 ms | 2.75, 2.72 ms | level |
| 1x worst unpreempted frame, each run | 7.15, 7.53 ms | 7.76, 8.14, 7.78, 7.81 ms | one run over 8 ms |
| K22 road commit | 8.56 ms | 8.25 ms | one row a side |

Two misses of the 8 ms frame are `PERF-38`'s. At 32x the worst frame fails on both sides, as before. At
1x one of four runs of `int-6` reads 8.14 ms where both runs of `dev` pass. In all four runs it is the
same frame, minute 1331 of the day with 4.7 to 5.0 ms of minute work, which is not among the slowest
frames of `dev`; what that minute does was not traced. In the economy contract only the fiscal day's
`cch_searches` fails (55,527 to 200,757, 3.62 times against a 3.605x limit; 57,320 to 209,834, 3.66
times, on `dev`; `PERF-42`). `RENDER-101`'s frame bar passes: 1,000 drawn trains add 0.054 ms to the
frame job, limit 0.3 ms.

#### Landing of `int-7` (`ECON-44`, `ECON-41`, `ECON-57`, `PARK-51`, `TOOLS-57`)

Level L, 2026-12-24, `dev` `8719d7d60` (test binary `6a27e103ab31b711`) against `ffa347274`
(`514bda09ece2441f`), eight workers on the P-cores, `./run.sh --timing --level L`, unprofiled release
builds, C B B C at 32x and C B B at 1x, each side on its own prepared cities.

**The two cities are not alike, so the relative rows are no like-for-like comparison.** With crews
that match the buildings the 30,000 city keeps only the factories its homes can staff: 25,299 employed
instead of 18,912 (+34 %), 32,493 residents instead of 30,000, 8,825 buildings instead of 10,106.

| 30k city | `dev` | `int-7` | Change |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.101 ms | 3.696 ms | +19.2 %, over the 1.4 % tolerance |
| 32x hourly slot, mean a frame | 0.993 ms | 1.004 ms | +1.2 %, level |
| 32x agents, mean a frame; per employed resident | 1.420 ms; 75 ns | 1.827 ms; 72 ns | +28.7 %; -3.8 % |
| 32x snapshot, mean a frame; per employed resident | 0.637 ms; 34 ns | 0.809 ms; 32 ns | +27.0 %; -5.1 % |
| 32x p99 | 6.63 ms | 8.22 ms | +24.0 %, over the tolerance |
| 32x p99.9, worst unpreempted frame | 9.31, 9.95 ms | 10.46, 10.79 ms | +12.4, +8.5 %, over the tolerances |
| 32x frames over 8 ms | 14 | 36 | reported |
| 1x mean frame | 0.910 ms | 1.223 ms | +34.4 % |
| 1x p99.9 | 2.74 ms | 3.97 ms | +44.9 % |
| 1x worst unpreempted frame, each run | 8.03 ms | 7.45, 7.30 ms | inside the 8 ms limit, `dev` is not |
| K22 road commit | 8.14 ms | 8.33 ms | one row a side |

The hourly work is level and the rest follows the number of people who travel to work: the cost of one
of them did not rise. The user accepted the higher mean frame 2026-12-24. The 32x worst frame fails on both sides, as before (`PERF-38`). In the economy
contract only `cch_searches` fails: 94,956 to 359,263 from 10k to 30k on the baseline day (3.78 times,
limit 3.466) and 103,015 to 398,274 on the fiscal day (3.87); `dev` fails the fiscal day alone (55,541
to 200,861, 3.62 against 3.605; `PERF-42`). The 30k hour mean is 8.2 ms against `dev`'s 3.9; the limit
is 120 ms. `RENDER-101`'s 1,000 drawn trains add 0.055 ms to the frame job, limit 0.3 ms.

A first session on the same cities, before `PERF-45`, read worst frames of 168 ms at 32x and 124 ms at
1x: the prepared city has 1,221 free industrial lots and nobody left to hire, and each was priced and
refused every hour. `dev`'s city has no free lot. [`demand.md`](demand.md#commercial-and-industrial)
has the rule that removed it; the city's days are the same with and without it.

#### Landing of `int-8` (`ECON-52`, `ECON-66`, `ECON-67`, `ECON-51`, `ECON-47`, `PARCEL-92`, `PARCEL-93`, `PARCEL-87`)

Level L, 2026-12-24, `ffa347274` (`int-7`'s code, test binary `514bda09ece2441f`) against `869e6c456`
(`067260d2ef4712e3`), the same method. The recorded cities play the same days on both sides, so
these rows are a like-for-like comparison; `int-7`'s 1x, K22 and contract rows are those of its own
landing session, the same day and boot.

| 30k city | `int-7` | `int-8` | Change |
| --- | ---: | ---: | --- |
| 32x mean frame | 3.628 ms | 3.676 ms | +1.3 %, level (tolerance 1.4 %) |
| 32x hourly slot, mean a frame | 1.003 ms | 1.016 ms | +1.3 %, level |
| 32x p99, p99.9 | 8.37, 10.95 ms | 8.43, 10.49 ms | level |
| 32x worst unpreempted frame, each run | 11.08, 11.06 ms | 11.01, 11.45 ms | over the 8 ms limit on both sides (`PERF-38`) |
| 1x mean frame | 1.233 ms | 1.215 ms | level |
| 1x p99.9 | 3.83 ms | 3.41 ms | -11.1 % |
| 1x worst unpreempted frame, each run | 7.45 ms | 6.95, 7.33 ms | inside the 8 ms limit |
| K22 road commit | 8.33 ms | 8.70 ms | one row a side |

In the economy contract only `cch_searches` fails, as on `int-7`: 94,925 to 358,580 from 10k to 30k
on the baseline day (3.78 times, limit 3.466) and 102,820 to 397,019 on the fiscal day (3.86;
`PERF-42`). The day hashes all moved because the hash covers each building's stock list, which grew
with the new resources; a build that hashes the old length gives `int-7`'s 56 days exactly.

**Missed bars of `ECON-52` round U2**, day 14 of a city of about 3,000 residents with ample free land,
where all 695 waiting families moved: 1,428 empty level 1 homes (bar 1,200; 339 without the round),
842 of them flats of row houses that stood on day 0; 2.4 and 1.4 % of level 2 homes empty at two
midnights (bar 1 %; at most 0.3 % after); 10 level 2 homes more than families that moved up (bar 6),
taken by families without a home. The test opens 103 factories in its first hour, and their workers'
homes are most of what was built. In the 10,000 band scene, where land is short, 63.8 % of the waiting
families had moved (bar 90 %). The prepared 10,000 city has no free land and plays the same days with
and without the round. The user accepted the missed bars 2026-12-24.

#### Landing of `int-9` (`ECON-51`, `ECON-67`, `ECON-70`, `PERF-46`, `PARK-54`, `PARCEL-94`, `PARCEL-96`, `TOOLS-74`)

Two sessions, 2026-12-24, one boot. The code against `dev` `869e6c456` (test binary
`067260d2ef4712e3`) on the same cities, level F, `78ffdc40f` (`d5b5acf6669ab050`); then the final tree
`a46f3d216` (`2732a048f19ce8de`), whose only game change since is the undo of a displaced building's
entrance, with its own new cities (`TOOLS-74`), level L.

| 30k city | `dev`, old city | `int-9`, old city | Change | `dev`, old city, second session | `int-9`, new city |
| --- | ---: | ---: | --- | ---: | ---: |
| 32x mean frame | 3.651 ms | 3.616 ms | -0.9 %, level | 3.717 ms | 3.737 ms |
| 32x hourly slot, mean a frame | 1.009 ms | 0.976 ms | -3.2 % | 1.014 ms | 1.152 ms |
| 32x p99, p99.9 | 8.24, 10.58 ms | 7.22, 9.12 ms | -12.3, -13.8 % | 8.38, 10.82 ms | 7.80, 17.62 ms |
| 32x worst unpreempted frame, each run | 10.84, 11.09 ms | 10.04, 10.53 ms | -6.2 % | 11.50, 11.37 ms | **19.75, 19.29 ms** |
| 1x mean frame | 1.218 ms | 1.208 ms | level | | 1.162 ms |
| 1x worst unpreempted frame, each run | 7.38 ms | 7.05 ms | level | | **14.19, 14.07 ms** (limit 8 ms) |
| K22 road commit | 8.97 ms | 8.32 ms | one row a side | 8.12 ms | 9.50 ms |

**The economy contract passes on the new cities**, `cch_searches` too (`PERF-42`); `dev` fails it on
the old ones in the same session (94,925 to 358,612 and 102,811 to 396,964, limit 3.466 times). The
hour's mean at 30k is 3.7 ms (`dev` 8.5) and its planning 3.7 ms over four passes (`dev` 8.1): growth
keeps its block scans (`PERF-46`), and the 6 ms step at each hour's second minute is gone.

**Missed bar: the worst frames in the new city.** About ten times a day a slot takes 10 to 13 ms.
A profile puts them in one step: the hour's first job search prepares a route search backward from
every workplace with a free job at once (`SharedNetworkQuotes::prepare_targets`, `CchBuckets::build`).
The old city had 39 free jobs, the new one 1,392, so `dev`'s cities never showed it; the code of this
step is `dev`'s. `PERF-47` spreads it. The landing was accepted with this miss (2026-12-24), the fix
to follow it directly.

**Populated-map locality** (the five tests of [roads.md](roads.md) "Commit locality", one process each,
same pinning): all pass, so the neighbourhood's products are equal at 0, 1,000, 10,000 and 30,000
background houses (parking to 10,000). At 30,000 the eight-road batch takes 84.7 ms and the lot edges'
`demolish_ms` 9.0 (89.3 and 10.3 in the record of 2026-12-17), one lot's parking rows 0.26 ms at any size.
The code is level with `dev` on the old city; the new city's rows differ because other buildings stand
along the same strokes (the second stroke takes three instead of two):

| At 30,000 background houses (ms) | `dev`, old city | `int-9`, old city | `int-9`, new city |
| --- | ---: | ---: | ---: |
| Stroke `commit_ms`, three strokes | 51.0, 48.1, 66.8 | 51.2, 49.3, 65.6 | 52.3, 71.5, 68.0 |
| Widening, pocket, ring `edit_ms` | 74.8, 9.9, 24.6 | 75.1, 10.0, 25.1 | 67.8, 15.2, 31.9 |
| Service, farm, mine `placement_ms` | 16.6, 16.9, 18.3 | 16.2, 16.9, 18.0 | 13.0, 13.3, 17.5 |

The flat 30k city of the graded tiles (`city_30k_tiles_lie_in_one_patch_and_keep_their_products`) is
recorded again on the new city: 6,784 m, 150 patches, 7,549 tiles; the old record was stale on `dev` too.

**The recorded `SIM-02` days** are the new cities': 18,230 households and about 24,970 employed at 30k,
6,542 and 9,069 at 10k, no failed trip on 56 days. On the old cities every day's households and
employed equal `dev`'s; the day hashes moved, as they cover each building's stock list and the visits'
hours.

**Commit breakdown cities (`ROAD-68-K22`).** The same snapshot code saves the cities of the road
commit breakdown ([`roads.md`](roads.md#method)): the city as `PopulatedCity::build` leaves it, at
the build's own clock with no warm-up to a boundary, as `commit_city_<residents>_<key>.sqlite`
in the same cache. Its key is the fixture revision above plus the SHA-256 of the test binary,
because the road, zoning and building code that builds the city changes on every branch the
breakdown times: two binaries share a city only when they are the same build, and each binary's
cities sit beside the others'. Generation runs the same exact-continuation check through the
next day; the 30k building-mutation assertion stays with the economy fixtures. At 100k the check
found that saves dropped the pending arrivals, fixed in save format 108
([`simulation.md`](simulation.md#save-bytes-road-68-k16)). The
`snapshot.rs` change and the format bump re-key the economy snapshots once. Since `ROAD-68-K24`
the breakdown, like its prepare test, switches the test-only checks off through the same
`contract::timing_mode` as the economy runners ([`roads.md`](roads.md#road-68-open-questions)
question 50); its `populated_city.rs` change re-keys the economy snapshots once more.

**Published snapshots (`PERF-13`, fixed 2026-11-04).** From `TRAFFIC-19` (`173578b3`) until
the fix the 10k preparation failed its exact-continuation check, and so did the 100k one when it
was next run (`9f2808bc`); nothing was published and `./run.sh --perf-contract` stopped at its first prepare. The cause was the loader,
not the snapshot code: it took a walker that waits at the end of its lane with no plan, its route
cursor one past its path, off the sidewalk as a stale route, and the walkers queued behind it then
walked on ([`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74), *End of
path*). Neither the fixture revision nor the save format changed with the fix, so the snapshots
keep their keys. Freshly prepared on `perf13-save-continuation` (release test binary SHA-256
`0db52a5f6ed1a89e`, `RAYON_NUM_THREADS=8`): `perf_contract_prepare` passes and publishes at 10k,
30k and 100k (generation and continuation 26, 101 and 627 s) and `perf_contract_fiscal_prepare`
at 10k and 30k (15 and 40 s). The runner reads and writes them in `$ARTIFACTS/snapshots`, where
`$ARTIFACTS` is its `--artifacts` directory (by default `perf-contract` in the checkout's cargo
target directory), as `populated_city_<residents>.sqlite` and `fiscal_stress_<residents>.sqlite`;
the ignored tests take the same directory as `METRUM_PERF_CACHE`. A checkout without them
prepares them in the runner's first step. One `./run.sh --perf-contract --binary "$TEST_BINARY"`
then ran on them (both locks, `RAYON_NUM_THREADS=8`, P-cores; load average 9.9 at its start, just
after another agent's tests, so its timings establish nothing): every prepare reused its snapshot
(`generation_s` null), and the full and fiscal days (24 of 24 active intervals at both tiers),
the isolated phases, the locality gates and the agent contract ran in 69.1 s. It exits 1 on seven
work-count scaling limits, the parked `PERF-03`–`PERF-05` kind: `buyer_sites_built`,
`staffing_trials`, `supplier_searches`, `supplier_routes` and `job_search_keys` in the baseline,
`buyer_sites_built` and `cch_searches` in the fiscal workload. That is the set the `ROAD-68`
runs of 2026-10-24 record ([`roads.md`](roads.md#attribution-of-the-perf-contract-rise-road-68-g)).
Against the 2026-10-14 full runs below (ten failed limits) no time limit fails any more,
`census_buildings` and `owner_slots_prepared` no longer fail, and `buyer_sites_built` fails in
both workloads. Republished 2026-11-04 with the `TRAFFIC-24` fix (round T24, branch `traffic24-walker-home`,
release test binary SHA-256 `71e4f46c439d9cb7`, `RAYON_NUM_THREADS=8`), since walkers whose job
ends on the way now walk home and the prepared cities differ: `perf_contract_prepare` passes its
continuation check and publishes at 10k, 30k and 100k (31, 144 and 599 s) and
`perf_contract_fiscal_prepare` at 10k and 30k (20 and 53 s). Fixture revision and save format
are unchanged. Republished 2026-11-05 for save format 115 with the `ROAD-95` turn pockets landing
(branch `r5-land` `a00e8909`, release test binary SHA-256 `2c48a328a25c9f67`,
`RAYON_NUM_THREADS=8`): `perf_contract_prepare` passes its continuation check and publishes at
10k, 30k and 100k (25, 99 and 479 s) and `perf_contract_fiscal_prepare` at 10k and 30k (13 and
40 s). Fixture revision unchanged. Republished 2026-11-06 for save format 117 with the `ROAD-107`
one-sided sidewalks and `ROAD-62` roundabouts landing (branch `r7-land` `b66fe0b5`, release test
binary SHA-256 `f2844c4154fbf7b2`, `RAYON_NUM_THREADS=8`): `perf_contract_prepare` passes its
continuation check and publishes at 10k, 30k and 100k (25, 93 and 459 s) and
`perf_contract_fiscal_prepare` at 10k and 30k (12 and 39 s). The fixture revision moved, because
it hashes `populated_city.rs`, which gained the test-only `METRUM_PERF_ROUNDABOUTS` knob.
Prepared 2026-11-09 for fixture revision v8 with `ECON-28` (round `E4`, branch `econ-28` on `dev`
`e7787837`, release test binary SHA-256 `989b2db93fc6a2a5`, `RAYON_NUM_THREADS=8`), whose
admission, store-labour charge and refill crew (`ECON-24`) change every generated city:
`perf_contract_prepare` passes its continuation check at 10k, 30k and 100k (generation 43, 154
and 564 s) and `perf_contract_fiscal_prepare` at 10k and 30k (16 and 42 s). They replace the
published snapshots when the branch lands.
The contract on them ran in one session against an `e7787837` control (2026-11-09, P-cores,
`RAYON_NUM_THREADS=8`, control and branch alternating, two runs each; the control on the
published snapshots): every prepare reused its snapshot. Day hourly 0.87-0.89 ms at 10k and
3.28-3.30 at 30k (control 0.90 and 3.29-3.36), fiscal 6.44-6.50 and 13.24-13.38 (control
7.03-7.08 and 15.85-15.93); the isolated phases match the control within 0.2 ms except execution
at 30k (0.89 against 0.72-0.75). The control exits 1 on four parked work-scaling limits
(`buyer_sites_built`, `supplier_searches`, `supplier_routes`, `job_search_keys`), the branch on
the same four plus `staffing_trials`: 43,774 at 10k and 178,647 at 30k (4.08×, limit 3.28×)
against the control's 62,293 and 191,429 (3.07×). The branch's 10k day places no building, so
the denominator drops while the 30k count falls too. The user accepted this on 2026-11-09 as a measurement effect of
the smaller 10k denominator, not a work regression; the 3.28× limit itself is unchanged.

Fresh revision-guard validation (2026-10-14), release binary SHA-256
`ad0c54a2a25b9b8bdf6af14609ec83675b499542c0b2a184e09c2ea9b0dca8a6`:
the isolated configuration/asset mutation test and lane-geometry regression pass, as do
all 14 runner regressions. New 10k/30k snapshots pass exact continuation; generation and
validation take **25.00/72.30 seconds**, reported separately. With eight Rayon workers and
affinity `0,2,4,6,8,10,12,14`, the complete cached runner then finishes in **56.05 seconds**;
both preparation reports have `generation_s: null`, proving cache reuse. Next-day records
and every work count match the earlier hourly-churn reference. Hour/day samples are
23.15/7.03 ms and 69.26/34.77 ms. All isolated phases, locality checks and agent checks pass;
the same nine full-day gates fail (two fixture-coverage gates, 30k daily time and six work
counts). The old snapshots are retained separately and the revised snapshots populate the
default local cache. This verifies cache invalidation, not overall `PERF-01` acceptance.

The one-day report includes `building_churn`: 24 chronological `[placed, removed]`
pairs, one per simulated hour interval. These count successful allocator insertions and
removals, including cleanup, rather than reference revisions or execution-census events.
The runner rejects missing coverage and any interval with neither event. A nonzero daily
total alone does not prove the required hourly churn. Instrumentation is test-only, O(1)
per insertion/removal, and allocates nothing in simulation loops.

Fresh coverage check (2026-10-14), release binary SHA-256
`f0da0caa727a0b604e9f44cbd596c96610405b58ea1372534bc5babc56f6e0d5`:
the current day-12 snapshots have churn in only **8/24** intervals at 10k and **20/24**
at 30k. Both fail fixture acceptance; an execution census is not evidence of a placement.
With `RAYON_NUM_THREADS=8`, affinity `0,2,4,6,8,10,12,14`, and
`METRUM_PERF_RESIDENTS` set separately to each tier, run
`METRUM_PERF_CACHE="$ARTIFACTS/snapshots" taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" nodes::sim::core::populated_city::contract::perf_contract_day --exact --ignored --nocapture --test-threads=1`.
The two runs took **2.98/9.11 seconds**, including loading, with unchanged next-day records
and all prior work counts. Hour/day samples were 22.90/7.01 ms and 68.77/34.41 ms;
the previous seven time/work failures remain, plus the two newly enforced coverage failures.
Fourteen runner regressions and 38 allocator regressions pass (five allocator checks ignored).
These are targeted checks, not a fresh complete-contract or five-growth-report run.

A bounded follow-up uses the ignored `perf_contract_churn_scan` test at the same module path
and with the same environment. It follows each existing snapshot for seven days without
changing job locks, economic inputs or cached saves. Binary SHA-256
`d5b23a838a1183d81e1babc750db5e6dafdd00365e338dd0572332581bacd344` completed the
10k/30k scans serially in **10.28/34.26 seconds**, including loading. Active hourly intervals
on days 12–18 were **8, 6, 4, 2, 2, 0, 2** at 10k and **20, 15, 14, 13, 15, 14, 14**
at 30k. No boundary in that window meets fixture coverage. Removal pacing accumulates
`eligible_candidates × authored_daily_fraction / 24` credits per operational pass
(`demand/building_actions.rs`, `demand/credits.rs`); merely waiting longer is not evidence
of sustained churn. Keep the current snapshots as diagnostic references while developing
a representative fixture with sustained demand-driven rebuilding. This scan is diagnostic
only and is not added to the routine one-day contract.

The complementary `perf_contract_early_churn_scan` builds the ordinary city, advances to
the first post-warm-up midnight and checks days 4–12. Binary SHA-256
`7bfd8a4a9a1758e54a1356e85e32f785f020c62f7ff8b11778de3b5feaa45840`, with the same
workers and affinity, found **0, 0, 0, 0, 0, 0, 6, 8, 8** active intervals at 10k and
**0, 0, 0, 0, 0, 0, 3, 15, 20** at 30k. Generation to the first boundary took
**9.86/26.77 seconds** separately; total diagnostic runtimes were **20.74/61.34 seconds**.
Together, the scans rule out every midnight boundary from day 4 through day 18 in the
current setup. The historical every-hour observation from day 7 applied to **100k**, not
these smaller tiers. The hourly coverage requirement remains unchanged.

A setup-only industrial oversupply trial (2026-10-14) repainted one residential row per
16-row cycle as industrial before filling any lots, retaining streets, admission and initial
job-lock behavior. At 10k, days 4–12 had **0, 0, 0, 0, 0, 0, 3, 6, 6** active intervals,
with no placements. Initial preparation took **10.13 seconds** and the complete diagnostic
**20.99 seconds**, using eight workers and the affinity above. It also exhausted the spare
housing, reaching 5,236 households with zero vacant homes. This variant was rejected before
running 30k; the original snapshots and all acceptance gates remain unchanged. Diagnostic
binary SHA-256: `cd11954eed5b2f0b8c4ea7f9d56c71180dea4574db34b2b8c66f580907ddccec`.
The trial source and log are retained with its local artifacts; it is not a routine test.

A separate fiscal-stress diagnostic finds a real hourly-removal window at both tiers.
`perf_contract_fiscal_churn_scan` loads the unchanged day-12 snapshot, sets commercial and
industrial property tax to 500 through the ordinary policy API, then advances normally for
14 days. With eight workers and the same affinity, both tiers have **24/24 active intervals
on every day 16–25**. Total diagnostic runtimes are **23.78/68.63 seconds**, including
1.42/4.04 seconds for loading and policy setup. Binary SHA-256:
`f96299357ce6a76417b6ec352cb750a27c759098d6fdd2e38d3903c4ce05c462`.
The day-16 intervals remove 3–6 buildings at 10k and 11–19 at 30k, with no placements.
This is a bankruptcy stress case: employment falls sharply, so it cannot replace the
original workload's census, staffing or search gates. The original snapshots remain intact.
Saving and validating the day-16 boundary and integrating both workloads into the runner
remain pending; these diagnostic results do not close fixture acceptance.
The first day-16 save/load check fails at 10k after **8.53 seconds**: in the first subsequent
hour, the loaded city has 268 vacant homes and one unhoused household versus 267 and zero
straight-through. Population, employment, jobs, buildings, treasury and six removals match.
Binary SHA-256: `b42e6206683e823db828b6022f4dc83ef8f52735e46642315817c26fc9730af0`.
The 30k continuation check was not started after this failure. The housing difference must
be resolved before this stress fixture can be accepted.
The focused follow-up identifies household 157: the straight run assigns it home 162,
while the loaded run leaves it unhoused. Loading rebuilt vacancy/admission indices while
the allocator's asset registry was empty, then restored the registry without rebuilding
those indices. The load bridge now rebuilds them immediately after restoring the registry;
the existing registry-restoration regression checks that a vacant home is available before
the first tick. This costs O(buildings + vacancies log vacancies) once during loading and
adds no tick-path work. Fresh release validation passes the registry-restoration regression,
16 save regressions (three ignored), and three queued-execution reload regressions.
Both fiscal continuations now match every hourly record and placement/removal count, with
24/24 active intervals. Serial elapsed times including preparation are **11.26/31.82 seconds**
at 10k/30k; detailed agent-state comparison and revision-checked runner integration remain
pending. Binary SHA-256:
`6345fbad1bfff2bdd099ba877ac539f3408949d3abe4362a0adc5076fe646888`.
The original cached workload retains identical records, every work count and hourly churn
against the retained local-capital build. Fresh single-run hour/day samples are
**22.77/6.62 ms** and **69.29/34.06 ms**, with total day checks taking **3.05/9.33 seconds**.
These are routine checks with eight workers and the affinity above, not speedup evidence;
the original scaling failures and 30k daily-budget failure remain open.

The two-workload runner and v5 snapshot integration now compile, and 19 Python runner
regressions pass, including independent workload limits and partial-failure reporting.
Release binary `ec499f9b0a39a9137371b98afc0d81bf25af9f2abc55860e722538a1f1b218fa`
passes both snapshot unit regressions (one manual test ignored). Fresh baseline generation
passes the strengthened hourly record/churn/agent-state comparison in **25.23/72.22 seconds**.
The 10k fiscal snapshot also passes in **11.39 seconds**. At 30k, fiscal preparation fails
after **24.50 seconds** at continuation hour 1: agent 627 has identical position, route,
home and active target, but the loaded planned target is absent instead of home 14930.
The SQLite snapshot contains that target correctly. No 30k fiscal cache was published and
the expanded full timed contract was not started. This new plan-state mismatch must be
resolved before fixture acceptance; matching aggregate records alone is insufficient.
The load-only probe reproduces it in **4.07 seconds**, before a tick. The orphan-repair
guard preserved delayed retries but missed an immediate replan after demolition: an empty
path with valid node, edge and destination and zero retry counters. The loader now preserves
that live state as well; agents with no usable destination retain the existing repair path.
The focused retry regression covers both cases. Release binary
`cb0d58b84562146fb8e77513bb70f853d675863ac87853b25508e77b37ac8240` passes all
33 save regressions (three manual checks ignored) and the load-only plan probe in 4.05 seconds.
Both gameplay queued-growth and busy-city save-continuation regressions pass in 23.05 seconds.
The 30k fiscal snapshot now passes exact hourly continuation, including agent state, in
**31.72 seconds** and is published. Both baseline snapshots and 10k fiscal stress are reused.

The complete two-workload contract takes **67.16 seconds**, including all workload/phase
loads, locality checks and the short agent contract; the 31.72-second initial fiscal
generation is reported separately. All 14 isolated phase checks, both locality gates and
all six agent samples pass. The retained baseline binary's hash is verified. Reproduction:
`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 python3 tools/perf_contract.py --binary "$TEST_BINARY" --artifacts "$ARTIFACTS"`.

| Workload | 10k hour/day (ms) | 30k hour/day (ms) | Active intervals, 10k/30k |
|---|---:|---:|---:|
| Baseline day 12 | 23.09 / 6.83 | 69.92 / 34.24 | 8/24, 20/24 |
| Fiscal stress day 16 | 58.06 / 47.13 | 128.73 / 150.26 | 24/24, 24/24 |

**Thirteen limits fail.** Baseline retains the same seven time/work failures: 30k daily
settlement, census rows, owner slots, staffing trials, supplier searches/routes and job keys.
Its records, every work count and churn sequence match the retained local-capital build.
Fiscal stress fails all four timing budgets plus supplier searches (**2,818 → 12,533**) and
combined CCH searches (**1,914 → 15,752**) against the same **3.4176×** work bound. Its census
rows (**182,930 → 501,935**) and staffing trials (**241,255 → 683,638**) pass scaling.
Fiscal lot regeneration accounts for **965.90/1,788.22 ms** inclusive over the full day and
is the next timing investigation; removals total **112/357**. These single release samples
establish current failures, not speedup claims. Fixture coverage is now validated; performance
acceptance remains open, and no original baseline time/work gate was removed.

A subsequent **diagnostic-only** 10k fiscal trace with the same binary and worker/affinity
settings finishes in **3.23 seconds**. `cell_lot_detail` reports **93 local regions**,
**958.36 ms** in cell generation and **31.74 ms** in lot derivation, with **zero candidates,
created, retired or reattached lots**. Command:
`METRUM_DEBUG=1 METRUM_DEBUG_FILTER=economy_phases METRUM_PERF_RESIDENTS=10000 METRUM_PERF_CACHE="$ARTIFACTS/snapshots" RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" nodes::sim::core::populated_city::contract::perf_contract_fiscal_day --exact --ignored --nocapture --test-threads=1`.
Inspection traces this to ordinary occupancy release queuing the existing 512 m dirty regions;
it does not establish a whole-city scan. Cell regeneration after release is the next target,
while retaining the occupied-lot road-removal/frontage revalidation contract in `zoning.md`.
Trace timings are for diagnosis only and do not replace the unprofiled contract above.

**Demand cell-cache integration (2026-10-14).** Demand preparation now consumes the existing
cell-generation completeness cache used by selection, generating cold chunks or local dirty
envelopes and marking them complete. Every dirty region still derives lots; occupancy and
frontage invalidation are unchanged. The work bound is requested chunks plus generation in
dirty envelopes, with no additional spatial index. Targeted cell and zoning regressions pass
**107 tests, seven ignored**. Release binary SHA-256
`97af8fc6b7dbbfe082b9936f2e16a998aa16c1f8dd2e84f75b0a4ac00839e5ba`, eight Rayon workers,
affinity `0,2,4,6,8,10,12,14`: four short next-day checks preserve records, work counts and
hourly churn exactly against the retained immediate-replan build. The integrated cached run
(`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 python3 tools/perf_contract.py --binary "$TEST_BINARY" --artifacts "$ARTIFACTS"`)
finishes in **64.91 seconds**, with no fixture regeneration. All isolated phases, locality
and agent checks pass. Baseline hour/day samples are **16.95/7.08 ms** and **51.63/34.86 ms**;
fiscal samples are **30.17/37.50 ms** and **85.62/129.19 ms**. Fiscal hourly budgets now pass;
the original seven failures plus fiscal daily budgets and supplier/CCH scaling leave **eleven
failed limits**. Fiscal lot-phase totals are **320.49/771.40 ms**. These are routine single
samples, not a statistical speedup claim. Recovery and scarce-labor expansion pass with
byte-identical reports. After correcting an initial stale executable selection, all four growth
integration tests pass on the Cargo-emitted executable (SHA-256
`aa36e1369d9f22f02777b8c7d9ab7a2ec2eb24ffbd6727b14ff5850e8053c4da`). All five reports
are byte-identical to the retained import-replay reports. This integration build used the default
x86-64 target and is correctness evidence only, not a matched timing comparison.

A diagnostic-only 30k fiscal day on this binary finishes in **7.66 seconds** using the
trace command above with `METRUM_PERF_RESIDENTS=30000`. Midnight workplace assignment reports
**58.05 ms preparation**, **58.84 ms total**, and `skipped_reason=no_open_jobs`; household
daily settlement totals **62.18 ms**, inside **129.34 ms** for the full daily phase.
Preparation includes commercial activity refresh, the live funding census and inactive-worker
ejection. This identifies a narrower next investigation, not proof that any of those steps
can be skipped. Traced samples are not acceptance timings.

A fixed-cost profitability bound was tested and removed: even maximum output revenue below
property tax plus one wage cannot fund an operation, but this condition prunes no additional
work in either saved workload. Candidate SHA-256
`feeb99f97cd0693b506ddafd924a79b8f836ec4a9f451101daaf27a5ca707f24` passes the new tax-change
oracle and 14 market regressions (six ignored); all four next-day records, churn sequences
and work counts match the retained cell-cache build. These checks used the executable emitted
by Cargo. An initial script copied a stale executable; those results were discarded. The
candidate was built from the repository root without the Rust directory's x86-64-v2 settings,
so its timings are not a matched performance comparison. No production bound or associated
test remains. The existing detailed trace assigns **53.56 ms** to the combined household-claim
and serial funding phase at midnight; this phase needs finer attribution before another fix.
For standalone checks, build from `rust/` and use Cargo's emitted executable path; do not reuse
a hard-coded dependency hash. The contract runner already follows both rules.

**Deferred household eligibility (2026-10-14).** Test-only timing separates the first household
funding pass into reservation, staffing and acceptance/rejection. Diagnostic binary
`f9e583a205f786060ddb5d7b928f5852d2106316ef376dc6f374f247853535cb` attributes the 30k fiscal
midnight pass to **38.97/0.70/14.44 ms**, respectively. Timer calls run only with diagnostic
logging enabled and are absent from gameplay builds. This motivates deferring availability
tree updates for pending reductions while retaining immediate publication of released receipts.

Candidate SHA-256 `ac57451a679d09e3a3f71eb8c91c49a50d4944c507bb9ae79f1e554682ec00d0`, built
from `rust/` with x86-64-v2 settings, passes **179 targeted tests, 15 ignored** covering
employment, customer transactions and demand journals. Four one-day checks preserve all records,
churn and bounded work counts exactly. With eight workers and affinity `0,2,4,6,8,10,12,14`,
the full cached runner command above completes in **65.36 seconds**. All phase, locality and
agent gates pass; the same **eleven limits** remain open. Baseline hour/day samples are
**17.03/6.88 ms** and **55.38/42.86 ms**; fiscal samples are **28.41/28.01 ms** and
**77.27/91.48 ms**. The preceding targeted baseline 30k day sampled **33.92 ms**, so these
single runs do not establish a stable baseline timing change or a statistical speedup.
All four growth integration tests plus recovery and scarce-labor expansion pass. All five
reports are byte-identical to the retained import-replay reports. The growth executable was
selected from Cargo's JSON output, SHA-256
`e0f567b7633f16d7b029928df86bce657c36040facbe5ca543192eb088473e5f`.
A follow-up 30k fiscal diagnostic takes **7.46 seconds**, with midnight reservation/staffing/
finish at **24.93/0.69/1.73 ms**. Midnight demand remains **53.27 ms**: cell preparation
**12.97 ms**, planning **29.39 ms**, execution **10.91 ms**. These traced samples confirm the
intended reduction in provisional-index work and locate remaining cost; they are not acceptance
timings. The supplier/job-search and repeated census/staffing scaling failures remain unchanged.

**Empty supplier markets (`PERF-05`, 2026-10-14).** Recurring quotes now reuse the existing
resource-availability proof before starting a nearest-supplier search. An empty live/projected
resource skips buyer-component resolution and spatial traversal, then takes the ordinary import
fallback. No counter definition changed. The guard uses existing resource lookups, adds no
allocation or index, and preserves normal searches when supply is available. The regression
checks both empty-market avoidance and recovery after funded production returns.

Binary SHA-256 `0a0a25ad501f802d249cb7aab1d80c825f6c405f62b6617866e7933be7c4b113` passes
**238 targeted tests, 19 ignored**. Four short days preserve records, hourly churn and every
counter except supplier searches: baseline **38,018/196,356 → 20,978/105,798**, fiscal
**2,818/12,533 → 0/0**. Baseline search growth is still **5.0433×**, above **3.4176×**;
route-quote and job-search scaling are unchanged. With the same eight-worker affinity and
full-runner command, the cached contract finishes in **64.50 seconds**. All phase, locality
and agent checks pass. **Ten limits remain:** the original seven baseline limits, both fiscal
daily budgets and fiscal CCH scaling. Hour/day samples are baseline **16.92/6.70 ms** and
**51.58/34.34 ms**, fiscal **27.63/26.58 ms** and **77.77/89.64 ms**. These are routine
samples, not a speedup claim. All four growth integration tests plus recovery and scarce-labor
expansion pass; all five reports are byte-identical to the retained import-replay reports.

**Staffing attribution (`PERF-03`/`PERF-04`, 2026-10-14).** Test-only
`METRUM_TRACE_STAFFING=1`, together with the `economy_phases` debug channel, emits per-operation
profile, import/local mode, physical capacity, closure ceiling and rejection counts. It is
absent from gameplay builds and disabled in acceptance runs. Binary SHA-256
`90e1b170c819d434e5097d576919bfeb84c485d3a6858e46a62fa108a1548e46` passes **54 targeted
funding/employment tests, 9 ignored**. Two serial traced baseline days take **3.08/9.45 seconds**
including loading and retain every record, churn entry and work count. These are diagnostic
durations, not acceptance timings; no full contract or growth reports were rerun for this
test-only instrumentation.

Run the cached-day command below with `METRUM_DEBUG=1 METRUM_DEBUG_FILTER=economy_phases
METRUM_TRACE_STAFFING=1`. Exclude the initial load census (through its first
`household_import_funding_detail` line) when aggregating operation rows: the remaining trial
totals exactly match the contract's **60,333/291,769**. Successful trials alone are
**46,721/208,765**; capital rejects are **3,494/77,526**, profit rejects **10,118/5,478**.
Food processors account for **33,049/192,302** trials, combining import and local paths.
At the current 10k count, the 30k limit is **206,196**: even eliminating every 30k rejected
trial cannot pass it while all successful evaluations remain. Exact worker-range exclusion
may reduce cost, but cannot independently close this gate. Reusing successful evaluations or
reducing repeated funding passes/censuses is therefore necessary; changing counter definitions
is not an optimization. Neither tier rejects any measured trial with the existing free-input
profit bound, which also rules out that weaker bound as a useful next change for this workload.

An exact derived-share import memo guard was tested and removed next. Rather than requiring
identical raw household quotas, it accepted identical capped `provisional_local_share` bits,
using the same arithmetic as revenue, inventory valuation and exports. Existing per-refresh,
activity and ceiling guards remained. Binary SHA-256
`dac14541aa4a7c3a0d1d897b88721b1004d030836c2633e01b032439d0188ff7` passes **128 targeted
funding, employment and logistics tests, 13 ignored**. Four serial cached days preserve records,
churn and **every work count**: this broader guard avoids no additional evaluations. Baseline
10k/30k runs take **2.93/8.94 seconds**, fiscal runs **2.48/7.45 seconds**, including loading.
Hour/day samples are baseline **17.13/6.81 ms**, **51.83/34.31 ms**, fiscal **27.94/27.00 ms**,
**79.15/92.20 ms**; they establish no speedup. The candidate was removed rather than retaining
an extra O(output ports) comparison with no measured benefit. No full contract or growth-report
acceptance is claimed for this trial. The next investigation is repeated funding-pass/census
invalidation, rather than further relaxation of this raw-quota guard.

A fresh 30k baseline input-difference trace on the retained staffing-attribution binary
preserves records, churn and counters. All 15 execution censuses follow hourly censuses with
identical staffing trial/success totals, but only four have unchanged captured building,
household, freight and dependency inputs. Every paired household-budget vector is unchanged;
the other pairs include worker changes or building removal/remapping. Equal aggregate results
therefore do not authorize wholesale census reuse. The next implementation needs explicit
changed-owner/dependency handling, preserving remaps and ordered market reductions.

**Worker-change journal foundation (`PERF-03`, 2026-10-14).** The allocator now owns a
separate workforce revision and reuses `IndexChangeLog` for changed worker-count owners.
Employment, capacity enforcement and agent removal use the allocator setter. Each mutation
is allocation-free O(1); preparation reserves bounded history before staffing. Overflow or
unprepared storage marks history incomplete rather than allocating or silently losing changes.
Building-index changes invalidate the history. The existing parallel recount detects repairs
within its current traversal and invalidates conservatively, without another city scan.
Unchanged counts do not advance the revision.

This is an incremental-census prerequisite, **not a census optimization yet**: funding does
not consume the journal, and its read API is currently unused outside tests (reported by
`cargo check` as dead code). No acceptance limit is closed. Release binary SHA-256
`b41398d0b71a6b75925f5d18336a071f07960a1618227ce1f8d378cf66fa7179` passes **362 targeted
change-log, allocator, household and agent tests, 39 ignored**, including allocation-capacity,
overflow, no-op, index invalidation, unpaid-worker departure and recount regressions.
Four serial cached days preserve every record, churn entry and work count. Baseline durations
are **2.89/9.00 seconds**, fiscal **2.47/7.47 seconds**, including loading; hour/day samples
are baseline **16.85/6.74 ms**, **52.16/35.22 ms**, fiscal **27.85/26.96 ms**,
**79.14/94.13 ms**. These are routine samples, not speedup evidence. Full contracts and the
five growth reports have not been rerun for this intermediate integration stage.

The journal now covers **production inputs**, not only worker counts: allocator-owned
work-area updates, abandonment and construction completion record affected owners.
Agriculture and extraction use the allocator setter, retaining sanitized scales, startup
capital and missing-owner behavior. Road/entrance and catalog revisions remain separate
required cache guards. The module is `allocator/production_changes.rs`; the mutation path
remains allocation-free O(1).

The opt-in funding-input diagnostic now asserts that every changed captured production row
appears in a complete journal when the other dependency revisions match. Release binary
SHA-256 `6e5fff16123a43cc8b9bb53c9fe3eb4ad1c468f3af7f137e903e64561c92457d` passes
**375 targeted tests, 40 ignored**. Four serial cached days again preserve all records, churn
and work counts, taking baseline **2.91/8.93 seconds**, fiscal **2.48/7.45 seconds**.
Hour/day samples are baseline **17.00/7.38 ms**, **51.77/34.87 ms**, fiscal **27.93/26.34 ms**,
**79.17/91.11 ms**. A separate **9.72-second** 30k diagnostic checks all 15 execution pairs:
nine have complete history (four empty, five with one or two changed owners); six correctly
require full rebuilding after layout changes. The assertion passes and outcomes/counters remain
unchanged. These checks establish journal coverage for this workload, not incremental funding
acceptance. Full funding integration, full contracts and growth-report validation remain pending.

**Production-market chunk reuse (`PERF-03`, 2026-10-14).** Funding now consumes the production
journal to rebuild only affected 256-building market chunks. Catalog identity, building layout,
registry, entrance and topology guards force conservative rebuilding. Existing chunk arithmetic
and ordered final reduction are unchanged; closure-withdrawn buyer flags are restored before
changed chunks overwrite membership. With K logged changes, D dirty chunks and R resources,
preparation costs O(K log K + 256D + BR/256), plus original buyer-list restoration; other census
passes still scan all buildings. Census counter definitions are unchanged.

Release binary SHA-256 `e9d7bf1bb57dfe205062694d1712ae038cabf55dc34e8ab65e5e657c0287131c`
passes **379 targeted tests, 40 ignored**, including exact full-census comparisons after worker,
area, catalog and history changes. Four serial cached days with eight Rayon workers and affinity
`0,2,4,6,8,10,12,14` preserve every record, churn entry and work count. Baseline runs take
**2.88/8.87 seconds**, fiscal runs **2.44/7.43 seconds**, including loading. Hour/day samples
are baseline **16.90/6.85 ms**, **51.92/35.49 ms**, fiscal **28.17/27.75 ms**,
**79.06/95.36 ms**. These establish no speedup and close no gate. A subsequent full cached
contract on the same binary finishes in **63.95 seconds**, with all 14 isolated phases,
both locality checks and all six agent samples passing. The same **ten limits fail**:
baseline 30k daily time and six work-scaling limits, both fiscal daily budgets and fiscal
CCH scaling. Baseline hour/day samples are **16.97/7.02 ms**, **51.67/34.22 ms**; fiscal
samples are **28.00/27.41 ms**, **78.84/95.48 ms**. No snapshots regenerate. All four growth
integration tests plus recovery and scarce-labor expansion subsequently pass, with all five
reports byte-identical to the retained import-replay reference. The integration executable is
SHA-256 `ce7d74b7a6e016b2328f1ac2499e5b6511d9bc253c2e42b24a7675d50df78bf8`; recovery and
expansion use the retained chunk-cache library binary above. These serial correctness runs
take **96.62, 43.16 and 55.77 seconds**, respectively, with the same eight-worker affinity;
they are not performance acceptance measurements. Full funding still needs exact
dependency-aware reuse.

A buyer-specific supplier-incumbent trial was tested and removed next (`PERF-05`). It kept
one previous placed supplier per buyer, repriced it as an upper bound, and retained the exact
candidate and tie checks. Binary SHA-256
`88bc05095e09f5ac41e30473a9ad6d57845dd905c6de4aba7af8ba740f2cabba` passes **129 targeted
tests, 13 ignored**. Four serial cached days use the same build settings, eight workers and
affinity as the chunk trial, preserving all records and churn. Baseline supplier routes fall
**433,189/2,023,720 → 407,313/1,903,633**, but the **4.6736×** ratio still exceeds **3.4176×**.
Point CCH searches fall **85,568/288,059 → 85,286/286,731**; fiscal counts are unchanged.
Baseline runs take **2.86/8.82 seconds**, fiscal runs **2.46/7.37 seconds**, including loading.
Hour/day samples are baseline **17.25/6.80 ms**, **51.92/33.86 ms**, fiscal **28.15/27.67 ms**,
**78.67/93.80 ms**. These show no clear timing gain. The trial was removed rather than adding
O(buildings) storage and pass-rollback integration for essentially unchanged scaling. No full
contract or growth-report acceptance is claimed for this exploratory build.

Inspection also rules out simply skipping employed workers' dominated job searches: those
searches publish historical complete commute quotes retained across traffic-price revisions.
Suppressing publication can change later job choices even when the current choice cannot improve.
Any reuse must preserve that publication behavior as well as current choices and lock timing.

**Import-plan eligibility diagnostic (2026-10-14).** Test-only
`METRUM_TRACE_IMPORT_PLANS=1` with the `economy_phases` channel records exact import-plan
cost/sales inputs, capital, desired/accepted workers and required capital. It does not authorize
production reuse. Binary SHA-256
`d6a52d243c056591b0748a83cb7d6dd85e17171500b8bac17255a8f47d08a7c9` passes **59 targeted
tests, nine ignored**. Serial traced baseline days take **3.10/9.52 seconds**, retaining
records, churn and every counter. These are diagnostic durations, not acceptance timings.

For unchanged cost/sales inputs, a previously successful maximal plan remains viable when
current capital still covers its exact stored requirement; capital surplus must be recomputed.
Offline comparisons confirm exact accepted workers and capital requirements for every observed
match. An optimistic shared history keyed by parcel finds **7,340/50,940** eligible reuses,
including **3,494/10,648** with changed capital. It ignores layout invalidation and separate
live/execution ownership, so it is not a production hit-rate claim. Clearing history when the
building count changes reduces this to **6,218/27,704**; additionally separating hourly live
and non-boundary execution censuses reduces it to **2,641/7,140**. Even the optimistic case
leaves staffing-trial scaling at **4.5445×**, above **3.4176×**. A broader capital guard alone
cannot close the gate; further work needs exact sharing/incremental handling across census
instances and their owner remaps, rather than another isolated per-instance memo.

**Exact import-plan handoff (`PERF-04`, 2026-10-14).** Construction censuses now borrow
successful maximal import-only plans from the live employment census. Reuse requires the same
catalog identity, profile, physical capacity, area, all prices, export mode, demand-limited
activity, desired workers and exact output-share bits. Current cash, inventory and paid cargo
are valued again; they must cover the stored exact f64 working-capital requirement. Profit
headroom is unchanged and capital headroom is recomputed. Customer and supplier reservations
remain owned and rebuilt by each census. Partial owner remaps retain sparse share offsets;
replacement catalogs invalidate proofs. No submaximal or failed operation is reused.

Storage is O(B + output ports), retained across refreshes. Preparation adds O(B + sum of
per-profile output-port counts squared), using existing share lookup arithmetic; proof lookup
is O(output ports), without allocations inside quotation. Remapping costs O(mapping + new
slots). Independent import quotation remains parallel. This avoids actual staffing evaluations,
without changing work-counter definitions or weakening acceptance limits.

Release binary SHA-256 `72a1ae82551b32b59bc3e506c256b41abd22919e741846014ec346e0f0545aa6`
passes **131 targeted tests, 12 ignored**, including comparison with cold funding after capital,
customer income, price, area and catalog changes, plus remap and capital-threshold tests.
Four serial cached days with eight workers and affinity `0,2,4,6,8,10,12,14` preserve records,
churn and every count except reduced baseline staffing trials: **60,333/291,769 →
56,488/251,537**. The **4.4529×** ratio still exceeds **3.4176×**. Durations including loading
are baseline **2.87/8.88 seconds**, fiscal **2.47/7.35 seconds**. Hour/day samples are baseline
**17.16/6.73 ms**, **52.05/35.54 ms**, fiscal **27.95/27.04 ms**, **78.12/92.98 ms**.
These are routine samples, not evidence of a timing speedup. The full cached contract on the
same binary takes **64.15 seconds**, without snapshot generation: all 14 isolated phases,
both locality checks and all six agent samples pass. The same **ten limits remain open**:
baseline 30k daily time and census/owner/staffing/supplier-search/supplier-route/job-key scaling,
both fiscal daily budgets, and fiscal CCH scaling. Full-run hour/day samples are baseline
**17.11/6.90 ms**, **52.32/34.53 ms**, fiscal **27.81/27.22 ms**, **78.36/93.33 ms**.
All four growth integration tests, recovery and scarce-labor expansion now pass; all five
reports are byte-identical to the retained import-replay reference. Integration executable
SHA-256 `367f5aa55b4f2c7d4d1005cfd62d1c560db17ea0a7b32494776eea5f2e18417c` takes
**96.58 seconds**; recovery and expansion use the handoff library binary and take
**43.64/56.58 seconds**, serially with the same worker/affinity settings. These are correctness
checks, not speedup measurements. Reproduce the contract with the retained `$TEST_BINARY`:
`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 python3 tools/perf_contract.py --binary "$TEST_BINARY" --artifacts "$ARTIFACTS"`.


The preceding exact staffing trace separates import/local trials into **37,430/22,903** at
10k and **139,446/152,323** at 30k. Subtracting the freshly measured handoff savings implies
current import counts **33,585/99,214** (2.9541×) and unchanged local counts
**22,903/152,323** (6.6508×). This is attribution inferred from historical component counts,
not a freshly instrumented split. Local trials must still reserve inputs and revalue inventory
at their actual supplier prices; reusing only sales arithmetic does not remove that work.

A fresh opt-in 30k fiscal diagnostic on the handoff binary takes **7.98 seconds**, preserving
the record, churn and every work count. At the daily boundary, household import reservations
take **25.94 ms**, staffing **4.84 ms**, and claim completion **1.82 ms**. These diagnostic
times locate work and are not acceptance timings. None of the **101,067** logged import
plans (including load) has import-valued capital below property tax alone, so that simple
necessary affordability bound would skip no observed plan. A broader inventory-aware bound
is not established. Remaining fiscal diagnosis should focus on costly customer reservations
for rejected plans while preserving exact customer ordering and routing behavior.

**Rejected household-query attribution (2026-10-14).** Test-only
`METRUM_TRACE_CONSUMER_QUOTES=1` plus the `economy_phases` channel records exact request,
price, routing chunk, mode components, walking groups and endpoint-node keys. It counts
visited candidates and route fallbacks. Account refresh, release, acceptance, reset and
transaction changes emit conservative invalidation markers. Ordinary rejection restores
accounts; only a single traced query with no pre-existing staged claims or released owner
is eligible for comparison. Queries requiring any route fallback are excluded.

Release binary SHA-256 `0c698a22b09314befb23007900c631abd94d52dbb60428a6855a8bc875d2ae30`
passes **78 targeted tests, nine ignored**. Two serial fiscal diagnostic days with eight Rayon
workers and affinity `0,2,4,6,8,10,12,14` take **2.54/7.66 seconds**, including loading,
and preserve both records, churn and every work count. After excluding load, 10k/30k query
counts are **7,312/20,554**, visiting **2,440,131/8,452,018** candidates. Rejected exact-key
matches between invalidations account for **2,551/6,609** queries and
**956,010/3,183,275** candidates. Every match returns identical f64 quantity bits and uses
no route fallback. These are measured reuse opportunities, not an implemented cache or speedup.

At the daily boundary specifically, matches account for **233,327 of 282,811** candidates
at 10k (**82.50%**) and **836,082 of 993,896** at 30k (**84.12%**). The next implementation
can extend the existing lazy household quotation: reuse a rejected single-output scalar
quote only under this exact key and unchanged account revision, then perform the ordinary
reservation if staffing subsequently accepts. It must invalidate on all surviving account
changes and preserve the existing owner-prefix replay, rollback and customer order. Quotation
storage must be prepared outside the claim loop. These diagnostic changes add no gameplay
cache and close no acceptance gate.

**Exact rejected household-quote reuse (2026-10-14).** The census now retains rejected
single-output quantities under the exact geometry/request key and customer-book revision.
Only queries using direct walking proofs qualify. Surviving account mutations invalidate
the result; ordinary rejection restores accounts exactly. A later acceptance repeats ordinary
quotation to materialize receipts before committing. The table is cleared/preallocated outside
quotation, with O(consumer firms) retained storage and expected O(1) lookup; hash collisions
still compare the complete key. Existing ordered-prefix replay is preserved.

Release library SHA-256 `e3fdfadb75f18f0631a199ad91d34ef5aafb8af5e43f4397850bb697e11dbbe3`
passes **147 targeted tests, 12 ignored**, including cached-versus-ordinary funding and
receipt equivalence when a later solvent owner accepts a previously rejected query. Four
short cached days preserve records, churn and every existing work count. With eight Rayon
workers pinned to `0,2,4,6,8,10,12,14`, the full cached contract takes **64.20 seconds**,
without snapshot generation. All 14 isolated phases, two locality checks and six agent samples
pass. Baseline hour/day samples are **17.17/6.99 ms**, **52.05/34.90 ms**; fiscal samples
are **27.33/22.21 ms**, **76.16/72.67 ms**. The same ten timing/scaling limits remain open.
These are single-run regression signals, not matched speedup evidence. Reproduce with the
contract command above and this retained `$TEST_BINARY`. Fresh growth validation passes all
four integration tests, recovery and scarce-labor expansion; all five reports are byte-identical
to the retained import-replay reference. Integration executable SHA-256
`8638a5e8aea664bd82df76db4966c124bbf4733ba494780a7bd1d649911727a8` takes **102.09 seconds**;
recovery and expansion take **46.17/59.42 seconds** on the library executable, serially with
the same worker/affinity settings. These runs establish correctness, not a timing improvement.

**Contract run (`PERF-01`).** `./run.sh --perf-contract` loads both tiers of both workloads,
simulates one day each (23 operational hours and one daily settlement) and reports per-phase
work counts (`debug::work`) and timings. One release run per tier and workload, no repeats;
at most **5 minutes** in total, including loading. Baseline and fiscal generation are reported
separately outside that runtime budget. Isolated `--phase` diagnosis prepares only baseline
snapshots. The full contract is required before merging an economy change.

**Limits.**
1. **10k time:** at most **40 ms** per mean operational hour and **10 ms** per mean daily
   settlement.
2. **30k time:** at most **120 ms** per mean hour and **30 ms** per mean day: 3× the 10k
   *budget*, never 3× the measured 10k time, so a faster 10k city cannot tighten it.
3. **Work scaling:** from 10k to 30k each bounded count grows at most **1.2× the final
   household ratio**. Bounded: census building rows, owner slots
   prepared, proposed site rows generated, spawn parcels scanned, staffing trials, supplier
   searches, supplier route quotes, household job-search keys, and CCH searches (point searches
   plus bucket sources, which replace them). Job-search keys are compared per search batch, a
   job-queue slot whose searches ran against an open job (the calls of the `workplace_queries`
   phase), since `PERF-32` ([below](#job-search-keys-per-search-batch-perf-32)). Since
   `PERF-34` ([below](#work-per-driving-event-perf-34)) the other event counts are read per
   driving event too: proposed site rows per buyer-site rebuild at the same household margin;
   staffing trials, supplier searches and supplier route quotes over the limit fail only when
   their work per staffing operation, staffing trial or supplier search also grew more than
   1.2×. A per-event count whose 10k city had no driving event is not compared in that
   workload (the report's `not_compared`), and the run fails if neither workload compares it.
   Pass, census and rebuild event counts are reported but not bounded.
4. **Locality checks:** a profitability-failing supply cycle resolves in at most **3** funding
   censuses at lengths 4/16/64 (`benchmark_combined_financing_cascades`), and a warm queued
   check after a frontage-price change costs at most **1.2×** as much at 131,072 background
   buildings as at 16,384 (`benchmark_queued_project_validation`).

The five growth reports stay the correctness check: byte-identical for performance-only
changes, reviewed and re-baselined for intentional behaviour changes. A single timing sample
is informative, not a significance claim. A failed limit is investigated from the phase counts
first. Matched alternating timings ([recipe](#econ-13-economy-tick-baseline)) are reserved for
milestones and for changes that claim a speedup.

**Per-phase checks (`PERF-02`).** Isolated checks run one phase on a loaded snapshot with frozen
inputs: the funding census (staffing, household claims), hourly planning and site preparation,
the execution epoch, the logistics hour, lot regeneration, daily settlement and route queries.
A path map selects the checks a diff can affect. Shared code (customer and business books,
allocator, save/load, the contract itself) runs every check. An isolated check cannot see a
change elsewhere that feeds its phase more work; the one-day run covers that.

**Known scaling work.** The 2026-10-12 100k counts found three superlinear groups, to be
re-measured at 30k: the execution epoch's own hourly census (`PERF-03`), the staffing search
(`PERF-04`) and supplier and job-search fan-out (`PERF-05`).

**Implementation in progress (2026-10-13).** `./run.sh --perf-contract` now dispatches an
engine-independent release-library-test runner. Snapshot continuation and end-to-end acceptance
are still being validated; no current-build performance acceptance is claimed. The last historical
10k measurement (ECON-13 recipe, 2026-10-12) was 8.17 ms per hour and 8.31 ms per day.

Snapshot validation exposed incomplete bulk fixture setup: its connector heights had not been
fitted to the compiled road surface, so ordinary loading changed connector lengths and arrival
times. Setup now compiles the final border edits and synchronizes lane heights before agents
run, using the existing road geometry path. This is one-time O(lane geometry vertices) setup,
outside the contract timing. The 10k continuation passes. The 30k probe now isolates the first
divergence to workplace reassignment at 04:00: complete commute quotes retained by the live city
are absent after loading (one retained quote is 220 seconds versus 40 seconds when recomputed).
Their documented daily expiry preserves a historical frontage price, so these quotes must survive
save/load; repricing them more often would change simulation behavior. Save version 86 now
retains valid complete quotes in a sorted compact blob (20 bytes per quote). Saving costs
O(Q log Q + B), loading O(Q + B), including the B-building entrance dependency guard,
outside agent and economy tick loops. The previously failing 30k
day-7 continuation now passes, with generation and diagnostics taking 73.07 seconds; the
134,932 retained quotes occupy 2,698,652 bytes. Fresh 10k and 30k counts show no execution
census on day 7. Days 12–13 exercise the missing work. That boundary also exposed a loader
repair that discarded a legitimate empty-route agent's retry timer and retargeted it home.
Loading now preserves pending network retries; legacy orphans without retry state retain their
repair path. Both tiers pass next-day continuation at the day-12 boundary (generation and
validation: 29.17 seconds at 10k, 80.63 seconds at 30k). This window exercises four execution
censuses at 10k and fifteen at 30k; it does not establish the originally assumed every-hour
building churn. Fixture coverage and full performance acceptance remain open.

Fresh cached diagnosis (2026-10-14), release binary SHA-256
`f95ee313f5df20b80d68968576e6598b07ae103b3836d4f045ef40416ccc0c52`, eight Rayon workers,
inherited affinity, no concurrent build or measurement:
`python3 tools/perf_contract.py --binary "$TEST_BINARY"` (the runner defaults to eight workers).
Both next-day runs and all fourteen isolated phases completed; the run stopped at the queued
locality gate after 55.86 seconds including loading. The 10k hour/day measured 26.63/7.07 ms;
30k measured 76.36/37.26 ms, failing the 30 ms daily limit. Snapshot loads took 1.47/4.07 seconds.
Against a 3.4176× work limit (15,180/5,330 final households), counts were:

| Bounded work | 10k | 30k | Result |
|---|---:|---:|---|
| Census building rows | 214,476 | 814,404 | fail |
| Owner slots prepared | 621,256 | 2,382,279 | fail |
| Staffing trials | 72,192 | 396,486 | fail |
| Supplier searches | 38,018 | 196,356 | fail |
| Supplier route quotes | 433,189 | 2,023,720 | fail |
| Job-search keys | 659 | 7,759 | fail |

Copied reservation rows remain zero; proposed-site rows, spawn scans and combined CCH searches
meet their scaling limits. Queued locality measured 0.957/2.363 ms per 1,024-check batch, failing
1.2×; the short batch's timing stability needs investigation. Financing locality and the agent
contract were not reached in this run. These are failure diagnostics, not acceptance or a
speedup claim. The runner now retains completed day-limit failures if a later check aborts,
and continues independent locality and agent gates after a gate failure while time remains.

The subsequent complete unprofiled run uses the documented physical-core affinity:
`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 python3 tools/perf_contract.py --binary "$TEST_BINARY"`,
binary SHA-256 `06e8aa0a4a2899a89cff7ad78bcfea5a6c2eb32ee2bdabbd3f2c33449347074c`.
All checks execute in **55.00 seconds**, including loading. Hour/day times are 22.81/6.70 ms
at 10k and 69.04/33.66 ms at 30k: the 30k daily limit still fails. The six failed work counts
above are unchanged. Queued locality uses one warmed 131,072-check batch per tier and passes
at 124.53/125.15 ms (1.005×); financing cycles use two censuses at all three lengths. The
agent contract also passes. An earlier short profile found substantial Rayon scheduling
overhead under mixed performance/efficiency-core affinity; its timings are not acceptance.

Isolated lot and settlement checks now prepare load-invalidated derived lots outside their
phase timer and report `setup_s` separately; that setup remains inside the overall deadline.
Local lot regeneration measures 15.32/14.45 ms, instead of accidentally timing whole-map
reconstruction. All fourteen isolated phase checks and thirteen runner regressions pass,
completing `PERF-02`. Save, queued post-load execution and bulk lane geometry regressions
pass together (35 tests, three ignored). Full growth-report comparison remains pending.
Standard `cargo clippy --all-targets` still fails on the pre-existing `mut_from_ref` error in
`agents/tick/slices.rs`; allowing only that lint completes the check with existing warnings.

`PERF-01` is still incomplete because of the failed limits and fixture coverage. Earlier runs
also exposed nondeterministic CCH work. All non-CCH economy counts matched; point searches differed by
18 at 10k and 1,015 at 30k, and bucket-source searches by 1 and 4. Parallel shared-leg cache
misses can compute the same quote twice, and two-slot eviction order depends on scheduling.
The counters correctly exposed actual searches. The ownership change below addresses this;
changing counter attribution would have concealed the problem.

**Deterministic routing work (2026-10-14).** Workplace searches now assign sorted key slices to
retained query buffers rather than Rayon threads. Each parallel phase reads a frozen shared
network-leg cache; ordered publication visits only changed local slots after the phase.
Agent movement also assigns query scratch to interleaved agent shards, one scratch each, with
separate storage for serial movement. Scoped TLS swaps preserve existing planner entry points and
restore the caller's scratch on return or unwind. Household reset discards workplace scratch
and shared quotes. Scratch ownership and deferred publication add no per-query allocations;
preparation and retained storage are bounded
by worker count, graph size, target count and current/high-water job-key counts. Warm ordered
publication is O(changed quote slots), without a whole-network scan.

Release binary SHA-256 `c7ca3b0bf9514d00a0e89d5c7f02a16b47fc0489da9536418073c08de8a2d66a`
passes 125 targeted movement, employment and save regressions (20 manual checks ignored).
With eight workers pinned to `0,2,4,6,8,10,12,14`, all economy work counts match across three
fresh processes per tier, including the complete contract. Point/bucket counts are
85,568/220 at 10k and 288,059/2,951 at 30k; combined routing work stays within the scaling
bound. Both next-day records match the retained pre-change binary
`51bfd66e9e59a7c537a431255106158d6704d76e8182681dfce1696543a7459d`.
The full pinned command above completes in **55.20 seconds**, with hour/day times
22.96/6.76 ms and 69.25/34.43 ms. Locality and agent gates pass; the same seven economy
limits still fail. These samples establish reproducible work, not a timing speedup.
Fresh-process peak RSS is 493,232/1,051,036 KiB versus 483,620/1,022,664 KiB before the
change (`os.wait4`, ordinary one-day contract, same workers/affinity). These are whole-process
peaks including load, not exact cache sizes. An earlier measurement inherited the executable
hashing parent's high-water RSS and is excluded. All five growth reports are byte-identical
to the retained pre-change executable. The four growth integration tests and four selected
balance-case tests pass, including busy-city and queued-construction save continuation.
The all-targets Clippy check completes with the previously documented `mut_from_ref` lint
disabled; existing warnings remain. Targeted regression command:
`RAYON_NUM_THREADS=8 "$TEST_BINARY" simulation::economy::agents::tick:: simulation::economy::households::employment::tests:: simulation::economy::households::tests::employment:: simulation::save:: --test-threads=1`.

**Short staffing diagnosis (2026-10-14).** The ignored phase runner now initializes the
existing debug channels, so `METRUM_DEBUG=1 METRUM_DEBUG_FILTER=economy_phases` exposes
funding-search detail without a long city-generation benchmark. A 30k census trace takes
4.0 seconds including loading and reports 8,666 import trials, 1,518 capital rejections and
1,700 profit rejections, plus 4,468 local trials. Trace timing is diagnostic only.
An exact import-payroll affordability cap was tested and removed: the complete pinned
contract finished in 54.85 seconds, but daily staffing trials only changed from
72,192/396,486 to 72,192/396,482 at 10k/30k. Both next-day records matched, five targeted
hiring regressions passed, and the same seven contract limits failed. This does not justify
the extra search logic or establish a speedup. The rejected executable has SHA-256
`b35181e143bc54eac21d203ef95f4b56008cb25cae82de6877a8f0c7017861e8`; its report is retained
separately from the restored implementation. The run used the same eight-worker pinned
command above. The pre-trial executable (`51bfd66e9e59a7c537a431255106158d6704d76e8182681dfce1696543a7459d`)
also passed all four growth integration tests and both recovery/expansion tests, producing
fresh reference copies of all five reports for subsequent production changes. Repeated
execution censuses remain the next scaling target; the existing structural revision keys
do not cover changes to staffing, budgets, stock or household funding inputs, so reusing
their funding books solely on those keys would be incorrect.

Inspection of the owned-routing build's cached 30k day trace narrows that reuse target:
all 15 execution censuses occur in distinct hours, one minute after the live census.
Splitting queue-replay invalidation alone therefore removes none of this workload's censuses.
An opt-in test-only input trace (deleted in `SIM-02-I` part 3, with the execution censuses)
compared selected building/household scalar bits, exact
ordered consumer budgets, freight capital and structural/routing revisions between the live
census and execution. It allocates diagnostic rows and is excluded from gameplay; matching
rows locate reuse candidates but are not a complete production validity proof.
With `METRUM_TRACE_FUNDING_INPUTS=1 METRUM_DEBUG=1 METRUM_DEBUG_FILTER=economy_phases`,
the cached `perf_contract_day` test completes in 3.15/10.06 seconds at 10k/30k including loading
(eight workers, the pinned affinity above). Binary SHA-256:
`d4bfa8e9cd2fd96048c2bdc0fbf8f399f384faf6c34f4a2b3aef323f3fa83c3c`.
Both next-day records and all work counts match the owned-routing baseline; 92 targeted
hiring, freight-timing, employment and save tests pass (12 manual tests ignored).
These instrumented durations are diagnostic turnaround, not performance acceptance.

The trace finds unchanged selected inputs at minutes 121, 541, 901 and 1141 at 30k, but
also at minute 541 at 10k. Treasury balances change while actual consumer budgets remain
bit-identical. The other execution boundaries change staffing or buildings. Reusing only
these candidates would leave 207,081/732,964 census rows, a **3.5395×** ratio against the
**3.4176×** limit: it cannot close `PERF-03`. With one census removed at 10k, at least six
would need eliminating at 30k. Further work must cover changed inputs incrementally or
avoid more full censuses, while retaining exact books. Any live-book loan must also restore
the books before household shopping/service visits consume them. No runtime behavior or
acceptance limits changed; the new trace prevents treating the four-case shortcut as sufficient.

An exact per-buyer nearest-supplier memo was also tested and removed. It reused a positive
winner only while resource eligibility had not grown, using sparse authored input slots and
route/registry guards. The full pinned contract took 55.85 seconds and retained all seven
failures. Supplier searches changed from 38,018/196,356 to 38,010/195,196, and route quotes
from 433,189/2,023,720 to 433,030/2,011,929. This sub-1% reduction does not justify retaining
another cache. Both next-day records matched and 117 targeted logistics/hiring/employment
tests passed (12 manual checks ignored). The rejected binary was
`66a0b62e2aa7f14be3cf4d1fc8d655af3b6f464752e2eb35ee20a9ea85f6b22c`; its patch and report
are retained separately. This is diagnostic rejection evidence, not a speedup or current-source
acceptance result. The existing per-operation offer replay remains unchanged.

A one-worker, freight-free import capital bound was tested and removed as well. After the
first capital rejection it could prove that no positive staffing plan was affordable, counting
the extra bound evaluation as a staffing trial. At 10k trials fell from 72,192 to 71,046;
at 30k they rose from 396,486 to 396,844, so the shortcut worsened scaling. Both next-day
records matched and all other work counts were unchanged. The 118 targeted hiring, logistics
and employment tests passed (12 manual checks ignored). Two serial cached day tests took
2.98/9.13 seconds including loading, with eight Rayon workers pinned to
`0,2,4,6,8,10,12,14`; hour/day samples were 22.97/7.33 ms and 69.43/34.91 ms. These are
diagnostic samples, not full-contract acceptance or a speedup claim. Command:
`METRUM_PERF_RESIDENTS=<10000|30000> METRUM_PERF_CACHE="$ARTIFACTS/snapshots" RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" nodes::sim::core::populated_city::contract::perf_contract_day --exact --ignored --nocapture --test-threads=1`.
Trial binary SHA-256: `89c77c33a7e9849d5fc25de1fe438c9626df1e678aafc997402746fca2bdc839`.
Its patch and results are retained separately; no runtime shortcut remains.

Import-only funding now reuses exact results across closure retries within one census.
Building assets, prices and aggregate market inputs are immutable during that census;
reuse additionally requires bit-identical activity and household quotas, a nonincreasing
worker ceiling and a cached result that still fits it. Capacity, activity and financial
headroom return together. Household claim reserve/finish and all local-input reservations
still execute normally. Storage is O(buildings + output ports), prepared outside quotation;
checks are O(1) for nonconsumer firms and O(output ports) for household sellers. Every new
census clears validity, so changing income, prices or capital cannot reuse an old result.

Fresh serial cached day tests, using the command and eight-worker affinity above, took
2.99/9.13 seconds including loading. Staffing trials fell from 72,192/396,486 to
60,333/291,769; staffing operations fell from 65,026/298,794 to 54,809/214,075. All other work
counts and both next-day records matched. The **4.8360×** staffing ratio still exceeds
**3.4176×**, so `PERF-04` remains open. Hour/day samples were 23.11/7.04 ms and
69.55/34.90 ms; these single samples establish no timing gain. Binary SHA-256:
`cf251d64ca4e3f8f2b281f81e0b6dcea324750a0960d5f7aacc396061a9ad5fa`.
All 118 targeted hiring, logistics and employment tests pass (12 manual checks ignored),
including cached/uncached funding comparisons after income, import-price and capital changes.
All five growth reports are byte-identical to the retained owned-routing baseline. Four
growth integration tests pass in 96.75 seconds; recovery, expansion, queued save/load and
busy-city save/load checks pass in 116.76 seconds. Those are serial correctness runs, not
performance comparisons. The integration binary SHA-256 is
`b38076aa02ed9cca0d76f707556c593044bc9333478eab4981899ef912145457`.
The complete pinned contract (`RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 python3 tools/perf_contract.py --binary "$TEST_BINARY"`)
finishes in 56.6 seconds. Locality and short agent checks pass; seven limits remain failed:
30k daily settlement (35.85 ms), census rows, owner slots, staffing trials, supplier searches,
supplier routes and job-search keys. Counts match the short day diagnostics above. This
change is partial progress on `PERF-04`, not full performance acceptance.

Local-input funding now skips an unused import-priced inventory valuation; its existing
supplier-priced valuation still runs after each quote. This removes one O(I + O×I)
recipe-port traversal per local operation, with no reservation or decision changes.
Release binary SHA-256 `14a18ab71409a69605fe8ecedad7e917c733446b441032babb2bb3c1a7b72638`
passes 122 hiring, logistics, employment and operation tests (12 ignored). Using the serial
cached-day command above, 10k/30k checks took 3.02/9.27 seconds including loading and preserved
both next-day records, hourly churn and every work count against the revision-guard build.
Hour/day samples are 22.84/6.81 ms and 69.09/34.57 ms. These samples establish no speedup;
the 30k daily budget and all previous work/coverage failures remain. The five growth reports
and full contract have not been rerun for this change.

An additional supplier network-bound check was tested and removed (`PERF-05`, 2026-10-14).
It used the existing metric-scoped entrance-endpoint lower bound before exact route quotes,
with strict rejection to retain ties. Binary SHA-256
`7f61b0ba5ab5091b592c16a304f4e001af79941e6dfcbeec806683b924f6a838`
passes 120 targeted hiring, logistics, employment and CCH-bound tests (12 ignored).
Serial cached 10k/30k day checks took 3.03/9.31 seconds with the command above, preserving
both records, churn and every work count: the bound rejected no additional route quotes.
Hour/day samples were 23.10/6.84 ms and 70.20/35.28 ms. The check added work without pruning
this workload, so it is not retained; `cargo check --tests` passes after restoration.
This also agrees with the earlier rejected L1 supplier-bound experiment below.

A complete entrance-ETA bound was also tested and removed (2026-10-14). It reused
`FreightEntranceAccess::eta_to`, substituting coordinate potentials for network queries while
retaining driveway/frontage arithmetic and strict incumbent rejection. Release binary SHA-256
`8b6eed2d27714dc5f1e735c3675e319af819f3be093cdb06d6a4d4cdc490edc8` passes **127 targeted
logistics, employment and CCH-bound tests, 13 ignored**. The same pinned, serial cached-day
command above takes **3.20/10.33 seconds**, including loading, and preserves both records and
hourly churn. Supplier quotes fall **433,189/2,023,720 → 64,673/374,717**, but their scaling
worsens to **5.7940×**, still above **3.4176×**. CCH point searches fall only
**85,568/288,059 → 85,143/285,609**; all other work counts remain unchanged. Hour/day samples
are **28.14/13.02 ms** and **87.58/76.03 ms**. These single samples are not matched speedup
evidence; the extra per-candidate entrance calculations do not justify retaining the trial.
Review also found that missing network proofs must disable pruning rather than assume zero
for arbitrary negative metrics. No candidate code is retained and no full-contract or growth
report acceptance is claimed for it. Further work should reduce repeated searches/staffing
evaluations or candidate traversal, rather than price the same candidate set twice.

An exact whole-result home-job cache was tested and removed (`PERF-05`, 2026-10-14).
It required unchanged ordered open-job supply and geometry/route revisions, and expired
with the existing complete commute cache. Full 96-quote publication batches were ineligible:
skipping the next search could otherwise suppress historical prices published on that search.
All 55 targeted employment tests passed (nine manual checks ignored). One serial release
day per tier, with the same eight workers and physical-core affinity, took **3.03/9.22 seconds**
including loading, with unchanged records and all work counts: job-search keys remained
**659/7,759**. Binary SHA-256:
`321fbf5afab7d6d734a03acc0a15dd1c2e55a56d9bf91d3592d0698be0d1fab7`.
A deliberately optimistic diagnostic also ignored metric/frontage revisions when no
over-budget estimate occurred and complete quotes were retained. It still saved **zero**
searches (2.99/9.21 seconds). That second trial was not correctness-eligible: ring pruning
also depends on the home's live departure price. Both trials were removed; a fresh
`cargo check --lib` passes after restoration. Retaining this O(open jobs) comparison and
O(searched homes) result storage would add cost without reducing the measured work.

A cross-census extension was subsequently tested and removed. It compared exact recipe
fields, all operation prices, physical capacity, area, valued capital and per-output local
sales shares, clearing on recipe/layout changes. With 119 targeted tests passing and both
next-day records unchanged, it reduced 10k trials from 60,333 to 56,932 but left 30k at
291,769. All other bounded counts were unchanged. The extra guards and wider memo therefore
did not address the failing tier; only the within-census replay above remains. The two serial
cached runs took 2.97/9.19 seconds including loading, using the same command, eight workers
and affinity. Hour/day samples were 23.01/6.98 ms and 69.39/35.71 ms. Trial binary SHA-256:
`3b2a77e650323657bb405a3d790bca69d2560b640fdfc874d224f40562d288b1`.
This is rejection evidence, not acceptance or a speedup claim; its patch and results are
retained separately. Cross-census input changes require more than retaining the last quote.

The fresh 30k diagnosis used eight Rayon workers and inherited CPU affinity, with release binary
SHA-256 `2b6afd9c980530c8a4ae50611798e523a8736419ab8200298c5b0c3f1d6df6a9`:
`RAYON_NUM_THREADS=8 METRUM_CCH_BENCH_RESIDENTS=30000 METRUM_ECON_WORK_DAYS=15 METRUM_SKIP_PASS_VERIFY=1 "$TEST_BINARY" nodes::sim::core::populated_city::routing_benchmark::benchmark_populated_work_counts --exact --ignored --nocapture --test-threads=1`.
It completed in 95.86 seconds including generation. The day ending at day 13 visited 814,404
census rows, ran 15 execution censuses and 396,486 staffing trials, issued 196,356 supplier
searches and 2,023,718 supplier route quotes, and searched 7,759 household job keys. This is
diagnostic evidence for the active workload, not acceptance of the cached contract or a speedup.

Runner commands (from the repository root):

```bash
./run.sh --perf-contract --plan                 # inspect selection without building
./run.sh --perf-contract --prepare              # generate and validate snapshots separately
./run.sh --perf-contract --keep-baseline        # keep this release test binary and identity
./run.sh --perf-contract --diff HEAD            # affected isolated phases plus full next day
./run.sh --perf-contract --phase census         # diagnosis only, not merge acceptance
./run.sh --perf-contract --agents               # short traffic contract only
```

`--artifacts "$ARTIFACTS"` selects local logs, JSON reports, snapshots and retained executables;
`--binary "$TEST_BINARY"` reuses an already built release test executable. Compilation and first
fixture generation are reported separately. Cached verification has a 300-second deadline,
including loading, both one-day runs, selected isolated phases and locality checks. Eight Rayon
workers are the default; `RAYON_NUM_THREADS` and inherited CPU affinity are recorded with the
binary hash and source revision. Test-only full-book fingerprints are disabled in timing runs;
ordinary correctness tests retain them. Counters and inclusive phase attribution compile out of
gameplay builds. Nested phase totals overlap and must not be summed.

Snapshots are published only after next-day continuation matches the straight-through fixture.
Save-version changes, fixture source changes and bootstrap manifest changes invalidate them.
Simulation changes outside those fixture inputs that intentionally alter fixture generation must
bump its explicit algorithm revision. Unknown or shared changed paths select every phase;
documentation-only diffs skip runtime checks. Isolated phase runs always load their own snapshot,
so selecting a different preceding phase cannot alter their inputs.

**Matched road control (`ROAD-68` pre-D, 2026-10-24).** The integrated pre-D road changes
(edit-order independence, the D4 taper and footpath junctions) ran the full contract against a
control build of `8712b69f` on one pinned set of snapshots, A B B A on the P-cores with eight
workers: identical work counts, the same seven work-count failures, and hour means within
run-to-run spread (the control's baseline 30k moved 4.09–4.57 ms across two sessions that day).
The cities hold no footpath and their walking proof holds. Commands and results are in
[`roads.md`](roads.md#footpath-junctions-and-the-bend-crossing-fallback-pre-d).

### Landing of int-10 (`PERF-47`, `PARK-56`, `TOOLS-75`)

Level L on 2026-12-24, same boot, control `int-9` as landed; each side on its own prepared cities, whose
contents differ by `PARK-56` (where cars stand, who walks).

| 30k city | before | `int-10` | |
| --- | --- | --- | --- |
| 1x worst unpreempted frame, each run | 13.74 ms (one run) | 5.79, 5.68 ms | limit 8 ms: passes |
| 1x p99.9 | 3.72 ms | 3.30, 3.23 ms | better |
| 1x mean frame | 1.158 ms | 1.194 ms | 3.2 % slower, tolerance 1.7 % |
| 32x worst unpreempted frame, each run | 19.42, 19.43 ms | 12.70, 12.18 ms | limit 8 ms: missed, `PERF-38` |
| 32x p99.9 | 17.10, 17.14 ms | 10.29, 9.72 ms | better, over the limit |
| 32x mean frame | 3.739 ms | 3.730 ms | level |
| K22 road commit | 9.50 ms (`int-9`'s landing) | 9.00 ms | one row, no control in this session |

The economy contract passes: the hour's mean at 30k is 3.8 ms. The 1x mean is slower by 0.04 ms, in the
agents' tick and the snapshot alike (3 % each) and not in the slots; the 32x mean is level. It rests on one
control run and on cities that differ, and no cause was searched. The frames over 8 ms that are left at 32x
are midnight and 00:30 to 00:34 (`PERF-48`).

### Landing of the ageing city (`ECON-69`, `ECON-73`, `ECON-75`, `ECON-76`)

With the job levels of `ECON-35`, which no shipped workplace uses yet; save format 145. Level L on
2026-12-25, control `int-10` as landed; each side on its own prepared cities, whose contents differ, as
people have ages and families in one of them only.

| 30k city | `int-10` | ageing city | |
| --- | --- | --- | --- |
| 1x worst unpreempted frame, each run | 5.79 ms (one run) | 7.97, 8.00 ms | limit 8 ms: met once, missed once by 0.003 ms, `PERF-49` |
| 1x p99.9 | 3.30 ms | 4.65, 4.54 ms | 39 % slower |
| 1x mean frame | 1.194 ms | 1.156, 1.152 ms | 3.3 % faster |
| 32x worst unpreempted frame, each run | 12.43, 11.67 ms | 22.72, 22.29 ms | limit 8 ms: missed, `PERF-38`, `PERF-49` |
| 32x p99.9 | 10.51, 10.98 ms | 17.94, 19.65 ms | missed |
| 32x mean frame | 3.721 ms | 4.180 ms | 12.4 % slower |
| K22 road commit | 9.00 ms | 8.83 ms | level |

The economy contract passes: the hour's mean at 30k is 4.8 ms. The loss is slot work (43 % more at 32x);
agents and snapshots are level. It sits in single slots at the same minutes of every run, not in the
whole day (`PERF-49`).

### Landing of the cemeteries (`ECON-74`, `PERF-49`)

Save format 146. Every recorded `SIM-02` day is unchanged: a city without a cemetery runs as before.
Level L on 2026-12-25, same boot, control the ageing city as landed.

| 30k city | ageing city | with `ECON-74` and `PERF-49` | |
| --- | --- | --- | --- |
| 1x worst unpreempted frame, each run | 7.97 ms (one run) | 6.98, 7.50 ms | limit 8 ms: passes |
| 1x p99.9 | 4.65 ms | 3.89, 3.95 ms | level within its noise |
| 1x mean frame | 1.156 ms | 1.120, 1.120 ms | level |
| 32x worst unpreempted frame, each run | 22.77, 22.32 ms | 15.38, 15.45 ms | limit 8 ms: missed, `PERF-38` |
| 32x p99.9 | 18.75, 18.10 ms | 15.10, 14.89 ms | 19 % better |
| 32x mean frame | 4.180 ms | 3.982 ms | 4.7 % better |
| 32x frames over 8 ms a day | 93 | 43 | `int-10` had 15.5 |
| K22 road commit | 8.83 ms | 9.14 ms | one row each |

The economy contract passes: the hour's mean at 30k is 4.9 ms. What is left at 32x is the funding census
of 00:30 to 00:33 and midnight (`PERF-48`). The test city has no cemetery, so the hearses and the
burials are not in these numbers.

### Landing of the schools (`ECON-78`, `ECON-35`, `PARCEL-99`)

Save format 147. The recorded `SIM-02` days all move with the schooled jobs and were recorded anew. Level L
on 2026-12-25, same boot, control the city with cemeteries as landed; each build made its own 30k city, so
the two cities differ in who works where.

| 30k city | with cemeteries | with schools and schooled jobs | |
| --- | --- | --- | --- |
| 1x worst unpreempted frame, each run | 6.98 ms (one run) | 7.13, 7.30 ms | limit 8 ms: passes |
| 1x p99.9 | 3.89 ms | 3.35, 3.40 ms | 13 % better |
| 1x mean frame | 1.120 ms | 0.954, 0.965 ms | 14 % better |
| 32x worst unpreempted frame, each run | 15.17, 15.46 ms | 16.69, 16.64 ms | limit 8 ms: missed, `PERF-38` |
| 32x p99.9 | 14.99, 14.50 ms | 12.75, 12.67 ms | 14 % better |
| 32x mean frame | 4.000 ms | 3.797 ms | 5 % better |
| 32x frames over 8 ms a day | 39.5 | 27 | |
| K22 road commit | 9.14 ms | 8.56 ms | one row each |

The worst 32x frame is the funding census at 00:31 (`PERF-48`), 14.6 ms of slot work against 13.3; the
housing need counted by schooling is not among the worst slots at either speed. The economy contract passes
(the hour's mean at 30k is 5.0 ms).
The timed city has no school. With a school place for every child added to it (39 schools and 5 universities,
5,703 pupils and 6 students among 37,691 residents) and all of them walking, one run each: at 32x a mean frame
of 3.81 ms against 3.65 with the pupils kept at home, worst unpreempted 11.7 and 11.6 ms; at 1x a mean of
1.07 ms, p99.9 3.30 ms, and one frame a day over 8 ms, 8.9 ms at 11:16, when nobody walks to or from school: 7.4 ms
of it is that minute's slot work (`PERF-38`). `load_s` is level.
The preparation of this session found `PARCEL-99`: the 30k fiscal city lost two food factories at its load.

#### Job-search keys per search batch (`PERF-32`)

`job_search_keys` counts the distinct home keys (home, and the car a searcher may use) that a
job-queue slot's searches build options for. An agent free to look for work queues its search at
its hourly phase; each slot takes up to `JOB_REQUEST_QUOTA` searches. A slot whose hour has no
open job on the board ends before the search, so it counts nothing; a slot that meets an open
job enters the `workplace_queries` phase once and counts one key per distinct home. Per key the
search scans the home's reachable job buckets, bounded by `JOB_ROUTE_SCAN_CANDIDATES`.

The old rule compared the day's absolute keys with 1.2× the final household ratio. In the
fiscal-stress cities almost every working adult is unemployed and searches every hour (about
7,600 searches an hour at 10k, 20,500 at 30k), but a funded job is open in only one or two hours
of the day: 948 search batches (one hour of slots) or 1,890 (two hours). Since the border trunks
of `TRAFFIC-38` (fixture v12) the 10k city meets an open job in one hour instead of two, while
the 30k city kept two hours until the `ECON-31` and `PARK-36` landing of 2026-11-23 moved it
to one too. The day's keys follow that
count of hours, an outcome of the fiscal economy, not of the search:

| Fiscal stress | Households | Batches | Keys | Keys per household | Keys per batch |
| --- | ---: | ---: | ---: | ---: | ---: |
| v11 cities, 10k / 30k (2026-11-22 control) | 5,705 / 15,587 | 1,890 / 1,894 | 15,353 / 41,295 | 2.69 / 2.65 | 8.12 / 21.80 |
| v12 cities before that landing, 10k / 30k (2026-11-23 control) | 5,708 / 15,582 | 948 / 1,892 | 7,718 / 41,314 | 1.35 / 2.65 | 8.14 / 21.84 |
| `dev` after it, 10k / 30k (`d8eb8178`) | 5,707 / 15,590 | 948 / 948 | 7,719 / 20,642 | 1.35 / 1.32 | 8.14 / 21.77 |

The 2026-11-23 control failed the old rule (5.35× against 3.2758×) and `dev` passes it (2.67×
against 3.2781×) with no change to the search. Per unit of what drives it the work is flat or
falls: in the hour with an open job every search built one key (7,719 keys for 7,722 searches at
10k, 20,642 for 20,650 at 30k on `dev`), keys per batch grow 2.67-2.69× for 2.73× the
households, and the search costs less per key in the larger city (`workplace_queries` 1.36 µs a
key at 10k and 0.99 µs at 30k in the 2026-11-23 level L session). No scaling fault.

The rule since `PERF-32`: keys **per search batch** grow at most 1.2× the final household
ratio. The number of batches is bounded by the day's slots whatever the city's size, so dividing
by it removes only the hours an open job happened to exist. Keys per batch that grow faster than
the households (more searches per slot, or fewer of them sharing a home, in the larger city)
still fail at the old margin. A
30k city with keys and no batch reads as new work; a 10k city with no batch is not compared in
that workload since `PERF-34` ([below](#work-per-driving-event-perf-34)).
On the rows above the new rule reads 2.68× (v11), 2.68× (v12 control) and 2.67× (`dev`) against
3.28×, 3.28× and 3.28×: all pass; the old rule read pass, fail and pass. The runner reads the
batches from the `workplace_queries` phase calls the report already holds, so control binaries
built before the change are checked by the same rule.

**Other ratios of absolute event counts.** `buyer_sites_built`, `staffing_trials`,
`supplier_searches` and `supplier_routes` in the baseline city, and the baseline
`job_search_keys` when the 10k city happens to have no searcher, count events whose number per
day is an outcome of the city's history (business proposals, hires, restocks, lock expiries), not
of the city's size alone; the structural counts (census rows, owner slots, spawn parcels) grow
2.62× for 2.73× the households in every run. The baseline control's five failures before v12
were these: `buyer_sites_built` 10 → 48, `staffing_trials` 4.31×, `supplier_searches` 5.08×,
`supplier_routes` 5.39× and `job_search_keys` 0 → 988 (2026-11-22, limit 3.2786×). The v12
cities clear all five on the 2026-11-23 control and on `dev`, but the branch of the same
2026-11-23 session failed `supplier_searches` 4.91× and `supplier_routes` 4.17× again: moved
below the limit by the cities' history, not resolved. They keep their absolute rule; a
per-unit form for them needs its own count of what drives each (proposal passes, hiring
operations, restock requests) and is not part of `PERF-32`. `PERF-34` gives them one.

#### Work per driving event (`PERF-34`)

After the `PERF-32` rule, `dev` (`b93b3f2df`) still failed two baseline checks, both a zero
in the 10k city: `buyer_sites_built` 0 → 4 and job-search keys per search batch 0.00 → 1.00.
That day the 10k city had no buyer-site rebuild and no search batch; the 30k city had two
rebuilds and 26 batches, each batch one searcher. The other event counts passed or failed by
the city's history: the 2026-11-23 branch failed `supplier_searches` and `supplier_routes`,
the 2026-11-22 control `staffing_trials` too. The same counts per driving event:

| Count | Driver (report field) | Driver's day count is set by | Rule |
| --- | --- | --- | --- |
| `job_search_keys` | search batch (`workplace_queries` calls) | the day's job-queue slots | per event ≤ 1.2× household ratio (`PERF-32`) |
| `buyer_sites_built` | buyer-site rebuild (`buyer_site_rebuilds`) | planning passes and epochs | per event ≤ 1.2× household ratio |
| `staffing_trials` | staffing operation (`staffing_operations`) | the city: one per census business with a crew | total ≤ 1.2× household ratio, or per event ≤ 1.2× |
| `supplier_searches` | staffing trial (`staffing_trials`) | the city | same |
| `supplier_routes` | supplier search (`supplier_searches`) | the city | same |

A rebuild happens at most once per planning pass or construction epoch, whatever the city's
size, so rows per rebuild may grow with the households, as keys per batch do. A staffing
operation, a trial and a supplier search each grow with the city; the work each does is bounded
by the building (a trial per crew size tried, a supplier search a bounded nearest scan), so a
total over the limit is new scaling only when the work per event grew too. A search that turned
into a scan of the whole city fails both: its total grows with the square of the city, its work
per search with the city. More events at the same cost each, the city's history, pass.

Work per driving event, 10k → 30k, baseline (B) and fiscal stress (F), from the contract
reports of the level L sessions (identical counts in the reruns of each binary):

| Run | B trials/op | B searches/trial | B routes/search | B rows/rebuild | F keys/batch | F rows/rebuild | F trials/op | Old rule | New rule |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-22 control (v11) | 1.06 → 1.29 | 0.32 → 0.37 | 16.8 → 17.8 | 3.33 → 3.43 | 8.12 → 21.80 | 31.8 → 95.2 | 7.01 → 8.01 | 5 fail | `staffing_trials` fails |
| 2026-11-22 branch (v12) | 1.01 → 1.01 | 0.50 → 0.38 | 16.7 → 18.0 | no rebuild | 8.15 → 21.82 | 31.7 → 89.5 | 7.08 → 8.27 | 1 fail | pass |
| 2026-11-23 control | 1.03 → 1.00 | 0.36 → 0.33 | 27.9 → 18.0 | no rebuild | 8.14 → 21.84 | 31.7 → 89.2 | 7.30 → 8.30 | 1 fail | pass |
| 2026-11-23 branch | 1.01 → 1.00 | 0.31 → 0.50 | 14.7 → 12.5 | 3.33 → 0 | 8.13 → 21.78 | 31.7 → 89.2 | 7.08 → 8.34 | 3 fail | `supplier_searches` fails |
| 2026-11-24 control | 1.00 → 1.00 | 0.34 → 0.33 | 11.6 → 12.5 | no rebuild | 8.14 → 21.77 | 31.7 → 89.2 | 7.04 → 8.22 | pass | pass |
| 2026-11-24 branch | 1.01 → 1.01 | 0.54 → 0.47 | 24.7 → 15.5 | no rebuild | 8.13 → 21.81 | 31.7 → 89.2 | 6.93 → 8.07 | 2 fail | pass |

No scaling fault on `dev`: rows per rebuild grow 2.82× for 2.73× the households (under 3.28×),
trials per operation 1.00× in the baseline and 1.16-1.17× in fiscal stress (where the total
is within its limit anyway), supplier searches per trial and routes per search flat or falling.
Two readings stay failures under the new rule, and they now mean something: the 2026-11-22
control's 30k city ran 1.22× the trials per staffing operation (more businesses stepping down
their crews; v11 cities, no longer built), and the 2026-11-23 branch's 30k city ran 1.61× the
supplier searches per trial (a buyer searches again when its cached offers run out of supply;
that branch was superseded and neither the control nor `dev` repeats it). Each is work per
event growing in the larger city, the thing to investigate if it recurs on a landing, not a
ratio of a handful of events.

**No event at 10k.** A count whose driver is zero in the 10k city has no work per event to
grow from. It is not compared in that workload; the report lists it under `not_compared` and
the runner prints it. The run fails if neither workload's 10k city compares it, so a count
cannot drop out of the contract unseen. On `dev` the baseline 10k city has no buyer-site
rebuild and no search batch and the fiscal cities no supplier search; the fiscal cities compare
the first two (24 rebuilds and 1,889 batches at 10k), the baseline the third. A 30k city with work
and no driving event still reads as new work.

The staffing operations themselves are not bounded: how many businesses the census evaluates
is the economy's outcome, and the census's own visits are bounded as census building rows.
`reservation_rows_copied` read zero in every run: planning lends the live books, and only test
forks copy them. The counter and its rule were removed on 2026-11-24.
Runner change only; the table re-reads each session's saved report with the new rule. A fresh
contract run of `dev` `b93b3f2df` with the new runner (release test binary, shared snapshot
cache, eight workers, 50.5 s) reproduces the 2026-11-24 branch row count for count: the old rule
fails the two zero-at-10k checks, the new rule passes and lists the three uncompared counts.

#### Parking contract acceptance (`PARK-02`)

The landing's session, 2026-11-07 19:22-20:03, one boot, `port-park-merge` tree `c9dda717`, exclusive
locks, P-cores, 8 workers, two runs. `dev` was not run (the user: no commits since this work began):
its column is round M7c's runs from the same boot, same binary, SHA-256 `139c9563`, not a same-session
control.

```bash
METRUM_PERF_RESIDENTS=30000 METRUM_PERF_CACHE="$ARTIFACTS" RAYON_NUM_THREADS=8 \
  taskset -c 0,2,4,6,8,10,12,14 "$BENCH_BINARY" \
  nodes::sim::core::populated_city::contract::perf_contract_day --exact --ignored --nocapture --test-threads=1
```

| `perf_contract_day` | `dev` | Final | Budget |
| --- | --- | --- | --- |
| 10k hourly / daily, ms | 0.95, 0.91 / 0.00 | 0.98, 1.02 / 0.00 | 40 / 10 |
| 30k hourly / daily, ms | 4.49, 4.58 / 0.00 | 3.45, 3.52 / 0.00 | 120 / 30 |
| Load, 10k / 30k, s | 1.6 / 4.4 | 2.8 / 7.2 | |

The agent tick, locality and employment reach are in
[parking acceptance](traffic.md#parking-acceptance-park-01-park-02-park-05).

**The shift.** `tools/sim02_gate.py envelope determinism --bursts departures,settlements`, rerun on
the final tree, passes against the envelope recorded before parking: 0 violations, 23 notes against
`dev`'s 13, determinism null. Every day and lane record of the 14 days, in all five workloads, is
byte-identical to round M7c's tree, so `PARK-10` and `TRAFFIC-30` move nothing here. `dev`'s column
is M7c's: its binary has not changed. 14 days, baseline workload, a read-only shift probe in the
binary. Column M5a is the first tree with the fixture's supply; M6c adds the door catchments,
prepared answers and the wrapped departure; final adds `PARK-08`, `TRAFFIC-29` and the 10k grid.

| 10k | `dev` | M5a | M6c | Final |
| --- | --- | --- | --- | --- |
| Residents / employed, day 14 | 10,664 / 7,166 | 10,089 / 6,737 | 10,089 / 6,731 | 11,398 / 7,723 |
| Deliveries a day | 1,274 | 1,204 | 1,206 | 1,389 |
| Commutes / shopping by car | 90.0 / 96.5% | 41.6 / 62.2% | 41.4 / 61.9% | 41.4 / 70.2% |
| Adult home minutes, median | 807 | 570 | 570 | 577 |
| Out of stock, 14-day mean / day 14 | 595.5 / 179 | 318.7 / 89 | 321.3 / 89 | 764.4 / 132 |
| Bankruptcies | 6 | 0 | 1 | 7 |

| 30k | `dev` | M5a | M6c | Final |
| --- | --- | --- | --- | --- |
| Residents / employed, day 14 | 30,111 / 16,018 | 31,179 / 20,396 | 31,184 / 20,374 | 31,184 / 20,381 |
| Deliveries a day | 2,501 | 3,702 | 3,697 | 3,701 |
| Commutes / shopping by car | 89.8 / 94.3% | 40.8 / 61.5% | 40.4 / 61.3% | 40.8 / 63.5% |
| Adult home minutes, median | 669 | 542 | 539 | 539 |
| Out of stock, 14-day mean / day 14 | 3,878 / 5,088 | 1,700 / 1,044 | 1,710 / 1,069 | 1,611 / 745 |
| Bankruptcies | 500 | 62 | 68 | 50 |

60 days at 10k, last 14 days, `dev` against final (round M8's run on tree `c9dda717`): out of stock
128.8 against **181.4** (M7c's tree 180.6, M5a's smaller city 129.2), 2.4 against 3.2% of households; commutes by car 90.2 against
40.6%, shopping 96.3 against 67.8%; employment rate 0.677 against 0.681; deliveries 1,427 against
1,554 a day; adult home minutes 806 against 563; bankruptcies over the 60 days 300 against 345.
Saturation, detours, trip failures, lanes over capacity and stacked cars read 0 on both; see
[parking acceptance](traffic.md#parking-acceptance-park-01-park-02-park-05).

**Who moved what since M5a.** 10k: the grid one block wider (fixture revision 7), so a
bigger city with room. Out of stock is a start-up wave that decays in every column: day 5 reads 2,727
against 1,034 in M6c and 1,984 on `dev`, and follows the households admitted in the first days, 685,
0 and 305. By day 14 it reads 132. 30k has the same grid: M6c moves nothing past noise, and the rest
is `TRAFFIC-29`, by the column between: shopping by car +2.2 points, bankruptcies 68 to 50, out of stock
at day 14 1,069 to 745, by reading because a shopper's return keeps what its leg planned and a driver whose
trip is taken goes home. Rounds M6a and M6b are byte-equal on these products by their own proofs. The 10k
share of shopping by car, +8 points, is the wider city's and was not separated.

**100k stays at 50,000 households, and that is the fixture** (history: no 100k tier is measured
since 2026-11-09). The first batch admits exactly
`residents / 2` and houses 100,325, so the fixture stops there; everything after is demand, and
demand admits only for net open jobs. Every tier settles at 2.6 job slots a household whatever it
starts from: 2.59, 2.59, 2.60 at 10k, 30k, 100k, and on `dev` 2.62, 2.64, 2.61. Round M5a's lots took 7.7%
of the 100k grid, 70,208 buildings against 76,109 and 129,954 jobs against 141,723, so the 50,000
start already sits at 2.60: net open jobs read 0 from the first record, against 231 falling to 0 over
three days on `dev`, and 16 of 16 applicants fail the income check with no job to take. Homes never
limit it: 4.3% stand empty. It is a merge effect, through the
fixture's smaller grid, not a behaviour: employment is 67,685 of 100,325, a rate of 0.675.

### `ECON-13` economy tick baseline

Closed 2026-10-12 and replaced by the [performance contract](#performance-contract-perf-01perf-05).
The records below are history.


Performance acceptance uses matched, unprofiled release runs at 10k residents. The 1M tier is
deferred.

- **Fixture:** `PopulatedCity::build(residents)` (`nodes/sim/core/populated_city.rs`):
  - a square grid of east-west row streets and cross streets every 400 m, its width floored to
    whole blocks; a tier that grid cannot house (`ROAD-68-K24`: 1,300 and 13,000 residents, 30,000
    since `PARK-02`), or houses with under 2% of its homes to spare, so that the city cannot grow
    (`PARK-02`: 10,000 residents), is built one block wider;
  - since `TOOLS-57` TP3 (2026-12-02) the frozen Kuopio stock (`godot/tests/city_stock.txt`) on
    bands as deep as their lots ([`simulation.md`](simulation.md#frozen-stock-cities-tools-57-tp3)):
    eleven-band repeats of three medium and one low residential band (70 m), five industrial
    (110 m) and two commercial (130 m); before, the Kenney pack's 2 x 2 lots on streets every 50 m
    in eight-row repeats of six residential, one commercial and one industrial row;
  - every lot built through the demand spawn executor, without economic proofs except the store
    size rule: a smaller store only for the demand of the requested residents that the larger
    stores leave ([store sizes](demand.md#store-sizes-econ-32), `ECON-32`);
  - households admitted through demand admission, with carriers placed at home;
  - one `OWA` trunk (a 1 + 1 row street continued to the world edge) per 5,000 residents since
    `TRAFFIC-38` (per 10,000 before), and an effectively unlimited treasury;
  - two warm-up days. It then runs frame by frame, so trips complete.
- **Benchmark:** `rust/checks/benches/economy_tick_benchmark.rs`. Each `operational_hour` sample is one
  of 23 demand hours, timed through the hour's fixed slots to its actions slot; each
  `daily_settlement` sample is one of ten days, timed through the calendar close. Since 2026-10-15 only
  the 10k tier runs by default; `ECONOMY_TICK_TIERS=10k,1m` requests the 1M one (the 100k tier
  was removed on 2026-11-09).
- **Recipe:** run `cargo bench -p metrum_rise_checks --bench economy_tick_benchmark -- /10k` with
  `RAYON_NUM_THREADS=8` and `taskset -c 0,2,4,6,8,10,12,14`. Alternate builds over four runs each,
  check that `GrowthDayRecord`s are identical, and compare run means with an exact permutation
  test. Record build identity, worker settings, results and artifact paths with the change.
- **Current baseline** (2026-10-10, `24705c42` plus shared workplace legs): 34.45 ms hourly and
  8.73 ms daily. Day 15 has 5,341 households and 7,134 employed.
- **`DEM-02-C` housing need** (2026-10-11, `01888e88`, four alternating runs against
  `47c5a053`): 34.48 → 34.32 ms hourly (p = 0.37) and 8.70 → 8.71 ms daily (p = 0.91), with
  identical day-15 records. See [`DEM-02-B`](demand.md#status-2026-10-11-one-working-tree-build-on-47c5a053).
- **`ECON-13` hourly frontage prices and profit proof** (2026-10-11, working tree on
  `01888e88`, four alternating runs): 34.95 → 34.93 ms hourly (p = 0.94) and 8.90 → 8.98 ms
  daily (p = 0.26), with identical day-15 records. See the
  [exit-criteria status](#status-2026-10-11-one-working-tree-build-on-01888e88).
- **`NET-02` exact CCH layout/turn-cache optimization** (2026-10-11, working tree against
  `03c1cf45`, four alternating runs): **35.50 → 25.13 ms hourly** and **9.22 → 9.01 ms daily**
  (two-sided exact permutation p = 0.0286 each). All eight day-15 records and the five growth
  reports are byte-identical. The 10k budget passes. Matched isolated queries improve 35–38%
  at 10k/100k; the full 100k economy run was not repeated, so this does not close `ECON-13-B`.
  Commands, build identity and query results are in the
  [routing acceptance record](entrance_and_exit.md#cch-routing-performance-track-net-02net-05).

A populated timing fixture does not demonstrate organic growth or solvency. Earlier fixtures and
timings are in the [archive](archive/economy_history_2026-10-10.md#econ-13-economy-tick-baseline).

For diagnosis, `METRUM_DEBUG=1 METRUM_DEBUG_FILTER=economy_phases` emits aggregate hourly,
settlement, funding, workplace, logistics and demand phase timings without per-family logs.
The ignored `benchmark_populated_midnight_boundaries` driver enables logging only for selected
boundary frames; `METRUM_ECON_BENCH_REPEATS=12` covers days 4–15. Such traces include the
preceding operational hour and are separate from unprofiled acceptance measurements.

#### `ECON-13` exit criteria

Closed 2026-10-12: A, C and D passed; B retired with the 100k tier. The contract above carries
the checks forward. `ECON-13` was done when all four checks passed on one build. The 1M tier stays deferred and is not
part of this acceptance.

1. **10k budget (`ECON-13-A`).** The recipe above measures at most **40 ms** per mean hour and
   **10 ms** per mean day, with identical `GrowthDayRecord`s across runs. **PASS** on the
   [2026-10-12 build](#econ-13-work-counts-and-live-book-planning-2026-10-12): 8.17 / 8.31 ms.
2. **100k scaling (`ECON-13-B`).** Both parts must pass on the same build as A.
   - **B1, work scaling.** `benchmark_populated_work_counts` runs one 10k and one 100k city for
     11 days ([work counts](#econ-13-work-counts-and-live-book-planning-2026-10-12)). Each bounded
     total may grow at most 1.2× the final household ratio (10.2× for the current fixture, so
     12.2×). The bounded totals are census building rows, owner slots
     prepared, proposed site rows generated, spawn parcels scanned, staffing trials, supplier
     searches, supplier route quotes, household job-search keys, and CCH searches (point
     searches plus bucket sources, which replace point searches). Counts are deterministic and
     need one run per tier; cache effects cannot pass or fail them. Pass, census and rebuild
     event counts are reported but not bounded.
   - **B2, 100k time budget.** The recipe's `/100k` run must take at most 10× A's fixed budget:
     **400 ms** per mean hour and **100 ms** per mean day, with identical records across two
     runs. Faster 10k runs never tighten it.

   The earlier bound compared 100k with the same build's measured 10k time. Any speedup of
   linear work lowered 10k proportionally more, so that ratio rose even when both cities got
   faster (2026-10-12: 10k −6%, 100k −3.5%, ratio up). It could not show progress and was replaced.

   **Status on the 2026-10-12 build: FAIL.** B2: hour 111 ms passes, day 175 ms fails. B1 fails in
   three groups. Execution-epoch censuses: census rows 13.3×, owner slots 13.4× (rows copied are now 0).
   Staffing search: trials 20×. Supplier and job search fan-out: searches 15.9×, routes 19.7×,
   job-search keys 36×. Within the bound: CCH searches 10.5×, spawn scans 10.3×, proposed site
   rows 11.2×.
3. **Bounded census cascades (`ECON-13-C`).** A profitability-failing dependency chain resolves
   in a number of funding censuses that does not grow with chain length. The existing
   `benchmark_combined_financing_cascades` cycle case must need at most **3 censuses** at chain
   lengths 4, 16 and 64 (was 4/16/64, one per link). Results must match full replay bit for
   bit, as the existing cascade regressions require. **PASS** (see status below): 2/2/2.
4. **Price-change locality (`ECON-13-D`).** The frontage congestion delay is recomputed every
   simulated second. After any frontage-delay revision, a warm queued-construction check costs
   at most 1.2× as much at 131,072 background buildings as at 16,384. Before the fix, every
   revision invalidated the queued execution epoch and paid a full census (12.5–13 ms at
   131,072). One-time census cost is reported separately from the repeated check. **PASS**
   (latest frozen routing build): 1.07×; the earlier build below measured 1.02×.

##### Routing follow-up 2026-10-11

The frozen `NET-04` production revision measures **10.789 ms/hour and 14.333 ms/day at 10k**
(four alternating pairs against `NET-03`), and **219.810 ms/hour and 1,206.616 ms/day at 100k**
(one complete pair). Its 100k daily mean is 6.2% lower than `NET-03`; every sampled day 6–15 is
lower. The hourly difference, 214.444 → 219.810 ms, has no significance claim from one pair.
Both tiers' final records match `NET-03` exactly, as do all five growth reports. `ECON-13-A/B`
remain unaccepted. C/D were freshly rerun on that same frozen revision: two censuses at every
required chain length, and 1.07× warm queued checks. Commands, identities, raw results and the
approved hierarchy's earlier record changes are in the
[routing measurements](entrance_and_exit.md#cch-routing-performance-track-net-02net-05).

Dedicated phase diagnostics locate the 10k day-15 regression: a building is removed at day 14,
minute 1,380, and the next midnight's `prepare_cell_lots_internal` spends **55.97 ms** regenerating
dirty cell lots. Building-index and road-surface preparation are negligible in that sample.
The complete demand phase is 62.03 ms, against 5.33 ms for household settlement; its planner
costs 5.97 ms and execution 0.05 ms. This cold work must not be excluded from the daily budget.
At 100k, two fresh post-build diagnostic hours spend **61.96 / 145.02 ms** preparing workplace
funding, but only **1.15 / 0.55 ms** building job options. Local funding takes 20.06 / 73.22 ms,
household claims 13.06 / 42.80 ms and border quotes about 17.2 ms in those two hours. These are
diagnostic timings, not acceptance samples or attribution of every later-day spike. Logs are
under `$ARTIFACTS/net05/` and `$ARTIFACTS/net05-block/`. Funding and job-lock behavior have not
been changed by the routing pass. On 2026-10-11 the user authorized continued exact funding
and lot/site performance fixes through ECON-13 acceptance, preserving economic decisions and
job-lock timing. The 1M tier remains deferred.

A subsequent full 100k diagnostic confirms that late daily spikes are predominantly cell-lot
preparation: **2,096.972 / 3,454.189 / 3,014.826 ms** on days 13–15. Household settlement takes
226.975 / 207.032 / 257.689 ms in those samples. This run is profiled and has verbose economic
logging enabled; these are attribution measurements, not acceptance timings.

The first exact economy candidate separates explicit-site cell invalidation from terrain
publication, uses the existing road-surface triangle grid for conservative clearance lookup,
and prepares the minimum of the existing per-border freight cost tables. Two matched 10k pairs
measure **14.290 → 13.342 ms/day** and **10.814 → 10.926 ms/hour**, with identical final records;
this candidate still fails A. Its isolated 100k freight check covers 76,109 buildings and ten
borders: roughly **17 → 1.8 ms** per complete quote refresh, including a frontage-price revision,
with every fee's bits identical. Individual dispatch tables and their f32 accumulation remain
unchanged. Targeted correctness and populated local-road planning checks pass. Artifacts are
under `$ARTIFACTS/econ13-exact/lots/`; further cell-generation work remains under validation.
Candidate source fingerprint (Rust diff plus named untracked Rust sources):
`f0982c81e3d465527d578c19089d3bc24d28172bf8978341ccbabdd536bc481b`.
The comparison uses the frozen NET-04 baseline, root-invoked release builds with default CPU
settings, Rust 1.98.1, eight Rayon workers and CPU affinity `0,2,4,6,8,10,12,14`. Commands:

```bash
RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$BENCH_BINARY" --bench --noplot /10k
RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" --ignored --nocapture populated_cell_road_plan_scaling
METRUM_CCH_BENCH_RESIDENTS=100000 RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" --ignored --nocapture benchmark_populated_border_quotes
```

The freight microbenchmark alternates original/candidate order for 11 samples of four refreshes.
100k arithmetic means are **17.279 → 1.839 ms** before and **16.794 → 1.841 ms** after a frontage
revision; cold preparation costs 5.614 ms separately. At 10k's single border, means are
0.193 → 0.192 and 0.180 → 0.184 ms: no improvement is claimed there. Surface, agriculture,
cell zoning/save, logistics, allocator, field and terrain-publication targeted suites pass.

Adding an exact maintained authored-parcel count skips the existing exclusion lookup when
every parcel is cell-derived. Its frozen source fingerprint is
`01eda2377602df090fb28865271f5a9317b052efec4c961343d21dd2dbd43bbd`.
Two fresh 10k runs average **10.937 ms/hour and 12.081 ms/day**, with identical final records;
zoning and cell-zoning save tests pass. One complete 100k run now measures **198.695 ms/hour
and 362.638 ms/day**, with the final record identical to NET-04: 54,388 households, 108,669
residents, 69,963 employed, 138,091 jobs, 76,039 buildings and treasury
1,000,000,017,473,930.5; vacancy 3,239, reserve 5,439, unhoused 2, open jobs/departures zero.
Against the earlier complete NET-04 run, the daily mean is 69.9% lower; this single 100k
comparison is descriptive, not a significance claim or the required repeat acceptance.
Same-build scaling remains **18.17× hourly / 30.02× daily**. A/B are still open. Artifacts,
including the pending focused cell-generation/funding attribution, are under
`$ARTIFACTS/econ13-exact/`. The 100k command adds `--bench --noplot /100k` to the same pinned
benchmark invocation above. Its setup takes 108.1 s; the complete process takes 766.7 s.

| Day | NET-04 daily ms | Exact lot/border candidate daily ms |
| --- | ---: | ---: |
| 6 | 275.66 | 275.50 |
| 7 | 167.77 | 171.54 |
| 8 | 210.23 | 213.75 |
| 9 | 318.68 | 321.18 |
| 10 | 439.26 | 427.53 |
| 11 | 646.82 | 631.40 |
| 12 | 474.97 | 365.94 |
| 13 | 2,440.64 | 412.10 |
| 14 | 3,727.63 | 379.71 |
| 15 | 3,364.50 | 427.73 |

The next cell candidate adds the exact explicit-site summary, conservative local-width corridor
queries, and early quad-bound rejection. Its fingerprint is
`16740738f7adbcdfbf539cbfe6dbe155396304c3323a0cfb2d1568e686f1fe9b`.
Matched, unprofiled repeated neighborhood preparation falls **41.007 → 26.166 ms** (44 samples
per build, city setup excluded), with unchanged lots and saved paint. Two complete 10k runs
average **11.167 ms/hour and 11.133 ms/day**, preserving the same final record. The surface,
agriculture, zoning/save, allocator and terrain suites pass, including a full-query oracle for
the narrowed corridor search; populated local-road planning still produces identical local
products. This remains an intermediate candidate: A is not yet accepted and its 100k tier has
not been run. Artifacts are under `$ARTIFACTS/econ13-exact/local/`; the focused command is:

```bash
RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" --ignored --nocapture benchmark_populated_cell_preparation
```

The subsequent funding candidate (`9ae28f42ee2133033c60af56169b3a47de6a52da65fd3f155ef3f3127097d1e4`)
fills the existing freight entrance cache before parallel border quotations and retains unchanged
household claims across frontage-price revisions when every attempted trip used an exact walking
proof. Any ordinary trip fallback conservatively keeps price sensitivity through prefix resets,
including rejected quotes. Budget, seller-request, acceptance and layout checks still apply.
Targeted logistics, hiring, household and demand tests pass, including repeated full-replay
comparisons after frontage revisions. A matched unprofiled fixed-state 100k refresh (44 samples,
fixture excluded) improves **38.735 → 22.665 ms**. This is a microbenchmark: two complete 10k
runs average **10.564 ms/hour and 10.884 ms/day**, with unchanged final records; A/B remain open.
Artifacts are under `$ARTIFACTS/econ13-exact/funding/`.

```bash
METRUM_CCH_BENCH_RESIDENTS=100000 RAYON_NUM_THREADS=8 taskset -c 0,2,4,6,8,10,12,14 "$TEST_BINARY" --ignored --nocapture benchmark_populated_funding_preparation
```

The shopping candidate (`f1f5f55e1eeeb7040f66db539b71fddcb253677f6aebb7ba02cf2e3f1e0e6b8b`)
rejects destinations below a full shortlist with one comparison, then uses binary search for
insertion under the original distance/building-ID order. Service visits reuse grocery shopping's
exact walking proof, with the ordinary route fallback. Household, zoning and trip-planning tests
pass. Two unprofiled 10k runs average **10.338 ms/hour and 10.498 ms/day**, with unchanged final
records. One complete 100k run averages **185.227 ms/hour and 336.480 ms/day** and preserves the
same final record as NET-04. A/B still fail at **17.92× / 32.05×**; this is one 100k run, not
repeat acceptance or a significance claim. Artifacts are under `$ARTIFACTS/econ13-exact/shopping/`.

Focused 100k boundary-frame profiles exclude city setup and intervening frames. The hour sample
still spends substantial CPU in CCH sweeps and shopping candidate insertion. Its freight counters
cover all intervening frames: 9,434,370 requests, 9,293,562 retained hits and 136,618 misses after
the old cache filled. This differs from the fixed-state refresh's all-hit workload. The three
midnight samples include the immediately preceding operational hour in sampled CPU attribution;
their reported settlement times exclude it. These profiles are diagnosis, not acceptance timing.

The cache candidate (`6f70cc889f139471204b087960a85457e963d03aa27f8d25c75cda2617d1bc50`)
retains walking connectivity by CCH/lane revision while refreshing each caller's building
entrances. A maintained lane revision also invalidates proofs after terrain-driven lane rebuilds
that preserve lane count. Freight node costs use two exact entries per fixed hash bucket:
worst-case O(1) lookup/replacement, O(roads) retained storage, and no query allocation. Collisions
always run the original query. Complete freight quotes still honor changing frontage prices.
Fresh verification passes 2,312 library tests and four growth tests; all five growth reports are
byte-identical. Two unprofiled 10k runs average **10.294 ms/hour and 10.440 ms/day**; A still fails.
The fixed 100k hour diagnostic preserves its final record and reduces replacement-related misses
from 136,618 to 11,589 among 9,434,370 requests. These counters cover intervening frames too.
One complete unprofiled 100k run preserves the NET-04 final record and measures **165.039 ms/hour
and 342.112 ms/day**, or **16.03× / 32.77×** the same build's 10k means. A/B remain open;
one run does not establish a daily improvement or repeat acceptance. A tested polygon-separation
precheck failed its matched cell benchmark (25.634 → 25.948 ms) and is removed from the following candidate; only stack
storage for short temporary contours is retained. Artifacts: `$ARTIFACTS/econ13-exact/cache/`.

The commute-retention candidate (`e2b2465ba78207fa7864f8b98fcf4645bae58889795054dfd25426471ba22225`)
passes 2,311 library tests, all four growth tests, and all five report comparisons. Two unprofiled
10k runs average **10.175 ms/hour and 10.399 ms/day**, with identical final records. The 100k
boundary diagnostic stopped before collecting samples: its newly enabled debug initializer calls
`debug::crash::init`, whose compiled entry reserves `0x270060` bytes (about 2.44 MiB) on the stack
even when crash diagnostics are disabled. The following candidate moves the fixed 4,096-event recorder to one
heap allocation at initialization, keeping event recording allocation-free. This is an
instrumentation failure, not a completed 100k measurement; the next candidate must rerun it.
Artifacts: `$ARTIFACTS/econ13-exact/commute/`.

The geometry candidate (`f440db1a4f58bf8bdb4df3626b6d5ea9f010b41971e478a5ffc4c71b20549952`)
skips conflict tests between distinct addresses on one canonical lattice and converts triangle/
quad vertices to canonical integers once per overlap comparison. The matched 44-sample local
cell benchmark improves **25.772 → 23.482 ms**, with unchanged products. Fresh verification passes
2,314 library tests, all four growth tests, and all five byte-identical reports. Two unprofiled
10k runs average **10.307 ms/hour and 10.222 ms/day**; one complete 100k run averages
**160.971 ms/hour and 328.184 ms/day**, with unchanged final records. A/B still fail at
**15.62× / 32.11×**. These are candidate measurements, not completed repeat acceptance.
The diagnostic initializer now reserves 272 bytes in its compiled stack frame; the 100k hour
and three-midnight diagnostics complete and preserve their previous final records.

The boundary-only hourly trace attributes about 69.5 ms to funding preparation (8.0 ms consumer
preparation, 26.7 ms household claims, 30.6 ms local financing), 37.4 ms to household operations
and 30.7 ms to logistics; workplace option construction is 0.9 ms. Logged phase times are not
acceptance timing. The three-midnight CPU sample still spends 19.1% checking selected pedestrian
paths; it includes the preceding operational hour, with setup/intervening frames excluded.
Artifacts: `$ARTIFACTS/econ13-exact/geometry/`.

The footprint/frontier candidate
(`e213b2497c8331b6c248ff9a72a9d9ad5b7f4a91e46a3b4a9341f541684b42d5`)
checks each distinct cell square once per generation batch and retains exact pedestrian path
arrival lanes within an existing workplace bucket query. Wider arrival frontiers keep the
ordinary path check. The matched local cell benchmark improves **23.449 → 19.931 ms**;
2,314 library tests, four growth tests and all five byte-identical reports pass. Two full 10k
runs average **10.273 ms/hour and 10.319 ms/day**; one full 100k run measures
**162.376 ms/hour and 326.976 ms/day**, preserving both final records. These full-run results do
not establish an improvement over the preceding candidate, and A/B remain open. The three-day
100k diagnostic records 11,667,864 complete freight quote requests: 2,696,513 valid hits,
3,554,132 absent keys that the full cache cannot retain, and 5,417,219 stale retained keys.
Those counters include intervening frames. Bounded replacement for complete quotes and faster
traversal of fully available customer-tree ranges are under validation; neither changes budget
or job-lock timing. Artifacts: `$ARTIFACTS/econ13-exact/frontier/`.

The bounded complete-quote/customer-tree candidate
(`2e01ff26add864f8aa090f2d535daa428a1497c070f720d317cd69df999ac8f4`)
passes 2,315 library tests, four growth tests and all five report comparisons. Two unprofiled
10k runs average **10.415 ms/hour and 10.347 ms/day**; one 100k run measures
**161.424 ms/hour and 328.339 ms/day**, with unchanged final records. There is no demonstrated
full-run improvement over the preceding candidate; A/B remain open. Three-day diagnostic node
requests fall **23,462,812 → 21,856,491**, while complete-quote hits are
**2,696,513 → 2,615,296**: replacement changes which pairs survive and is not itself acceptance.
The next candidate checks actual seller entrances, customer membership and freight frontage
price bits before discarding retained work. Artifacts: `$ARTIFACTS/econ13-exact/retention/`.

The dependency/geometry candidate
(`93a224471e1c923413ea22e712180d50c7cc701fd0637238931a9610b7674752`)
compares actual household membership and seller entrances before rebuilding customer indices,
checks the four relevant freight frontage-price bits, and prepares only pedestrian geometry
for positive walking proofs. Ordinary fallback still prepares both travel modes. Fresh checks
pass 2,315 library tests, four growth tests and all five byte-identical reports. Two unprofiled
10k runs average **10.250 ms/hour and 10.251 ms/day**; one 100k run measures
**158.926 ms/hour and 331.151 ms/day**, with unchanged final records. A/B remain open at
**15.51× / 32.30×**; these measurements do not establish a full-run improvement. The hourly
boundary diagnostic has 25 customer refreshes, all with changed budgets and none retaining
claims; 24 also change home access. Those counters include intervening frames. Further reuse
must respect those actual changes. Artifacts: `$ARTIFACTS/econ13-exact/membership/`.

A separate 12-midnight CPU profile of the preceding retention build excludes setup and
intervening frames, but includes each midnight's preceding operational hour. At 100k,
connector-target collection accounts for 13.0% of sampled CPU, CCH upward sweeps 8.9%, entrance
projection 6.5%, and polyline sampling 3.5%. Call chains are incomplete; these are leaf samples,
not reliable phase attribution or acceptance timings. Both diagnostic final records match
NET-04. The resulting connector candidate is measured below.
Artifacts: `$ARTIFACTS/econ13-exact/late-profile/`.

The connector candidate
(`e297c511dba25de797de950c378c5812c906f008ec28485e3cd089423581ec2a`)
prepares compact, ordered connector targets per worker and lane revision. An exhaustive positive
proof permits cost-only CCH queries when every physical incoming foot lane reaches every
outgoing foot lane at its junction, and every live road edge has both pedestrian directions.
Any missing connection withdraws the shortcut; duplicate connections do not count twice.
Stored routes retain their witness and connector validation. Preparation/storage are
O(roads + lanes + connections); warm forecasts allocate nothing. Fresh verification passes
2,315 library tests, four growth tests and all five byte-identical reports, including the
independent allocating-route oracle across changed metrics, broken connectors and lane rebuilds.
Two unprofiled 10k runs average **9.557 ms/hour and 10.337 ms/day**. One 100k run measures
**146.819 ms/hour and 312.696 ms/day** with unchanged final records. A/B remain open at
**15.36× / 30.25×**; these are candidate timings, not completed repeat acceptance or a
significance claim. Equivalent CCH query keys and shared entrance projection are being tested
next. Artifacts: `$ARTIFACTS/econ13-exact/connectors/`.

The equivalent-query/entrance candidate
(`bf622a6e75c4980e1b2a74f378addc5a223642d3ff2134759f762c2f774581f6`)
normalizes only network-query inputs proved irrelevant by CCH semantics and the complete-turn
proof. Restricted vehicle origins and unproved pedestrian lane constraints remain distinct.
Entrance projection is shared across walking departure/arrival and repeated candidate ranks;
frontage arithmetic and candidate comparison order stay unchanged. Fresh checks pass 2,316
library tests, four growth tests and all five byte-identical reports. Two unprofiled 10k runs
average **9.216 ms/hour and 10.447 ms/day**; one 100k run measures
**134.949 ms/hour and 287.727 ms/day**, preserving both final records. A/B remain open at
**14.64× / 27.54×**. The two 10k daily means are 10.146 and 10.748 ms; do not infer a daily
improvement at that tier. A separate phase-only 12-midnight trace locates 72–219 ms in local
funding on days 8–15, and 79–109 ms in demand execution on days 10–15. Day 11 spends
341 ms in settlement (318 ms workplace work, including 269 ms funding preparation),
19 ms in cell preparation, 50 ms in demand planning and 109 ms in demand execution.
These logged timings diagnose this build; they are not acceptance measurements.
Artifacts: `$ARTIFACTS/econ13-exact/query-context/`.

The entrance-input/allocation candidate
(`d91639b02db3be9892b8b0a063ffb9e942f66bf0ae5e74032ec61d53b6ebd7ea`)
compares exact home entrance keys before repeating unchanged geometry, and clears the complete
daily commute quote map at the same instant while retaining its allocation. Fresh checks pass
2,316 library tests, four growth tests and all five identical reports. Two unprofiled 10k runs
average **10.026 ms/hour and 10.528 ms/day**; one 100k run measures
**143.993 ms/hour and 305.381 ms/day**. Every setup and final record matches NET-04.
This candidate demonstrates no overall improvement; A/B still fail at **14.36× / 29.01×**.
The next candidate separates car availability from walking geometry, parallelizes ordered
entrance rebuilding and replaces single-ID agent-remap hashing with parallel comparisons.
Artifacts: `$ARTIFACTS/econ13-exact/access-inputs/`.

The agent-remap/entrance candidate
(`e0f7b3926905a4beb7d6c2df87be1e2f7b6d05d5a59c97a03751469130708799`)
replaces eight hash lookups per agent with parallel comparisons for a single building remap,
preserving simultaneous-map semantics for larger remaps. Ordered entrance rebuilding uses
Rayon and retains its output allocation; car-only changes reuse walking geometry. Fresh checks
pass 2,317 library tests, four growth tests and all five identical reports. The isolated single-ID
remap averages **5.115 → 0.222 ms at 100k agents** across 44 alternating matched samples,
with setup excluded and every reference compared. Two unprofiled 10k city runs average
**9.591 ms/hour and 10.101 ms/day**; one 100k run measures **140.869 ms/hour and
264.652 ms/day**, with all setup/final records unchanged. A/B remain open at
**14.69× / 26.20×**; the 10k daily means are 10.130 and 10.072 ms. These candidate runs
do not constitute repeat acceptance. A separate profiled 12-midnight trace locates
35–151 ms in staffing preparation and 36–70 ms in business funding validation on late days;
input-claim repair stays below 0.6 ms. Demand execution is 21–32 ms on days 10–15.
Logged/profiled phase timings are diagnostic only. Next under validation: household remap
comparisons, physical car-access membership retained across ownership changes, and rigorous
metric-derived freight lower bounds for rejecting unaffordable quotes before route searches.
Artifacts: `$ARTIFACTS/econ13-exact/remap/`; commands and worker settings follow the recipe above.

The physical-car-membership/freight-potential candidate
(`8ca2d65ea362bd84adf81757b60eb7a0c2d6f0d92631184edd6215f145662411`)
keeps physical customer component membership while car ownership changes only reservation
eligibility. Single-ID household remaps use parallel comparisons with unchanged ledger and
funding timing. Ring-distance bounds evaluate four exact minimizers in O(1), checked bitwise
against the original perimeter scan. Freight affordability uses integer coordinate potentials:
each road cost dominates its integer displacement times a power-of-two unit, with sums capped
at 2^24 units so monotone f32 additions preserve the bound under any CCH addition tree.
Preparation/storage are O(nodes + edges)/O(nodes) per metric; each entrance query is O(1),
allocation-free. Same-edge direct frontage receives zero network cost. Invalid or stale proofs
fall back to the original zero-carrier precheck. Only offers unable to claim any quantity at
the proven lower price skip routing; actual quotations and claim order are unchanged.
Fresh verification passes **2,322 library tests**, four growth tests and all five byte-identical
reports, including randomized CCH bounds and financial monotonicity checks. Two unprofiled
10k runs average **9.384 ms/hour and 10.345 ms/day**; one 100k run measures
**143.022 ms/hour and 252.148 ms/day**, preserving every setup/final record. A/B remain open
at **15.24× / 24.38×**. This is a candidate measurement, not repeat acceptance or a significance
claim; the 10k daily result is not improved. Next under validation: freight door-dependency
retention across unrelated building changes. Artifacts: `$ARTIFACTS/econ13-exact/potentials/`.

The freight-door dependency candidate
(`72a7a3de00b5f62db5613003703217cac4846a4e692c3e805683e1b9b3e713b2`)
retains projected access and complete freight quotations across unrelated building edits only
when both exact entrance keys, lane geometry revisions, attached-edge speed bits and all
frontage-price bits still agree. Invalidation remains O(1); lazy validation touches only the
two endpoints. Fresh verification passes 2,323 library tests, four growth tests and all five
reports. Two 10k runs average **9.690 ms/hour / 9.985 ms/day** (individual daily means
10.076 and 9.895 ms); one 100k run measures **141.835 / 266.759 ms**. Records are unchanged;
14.64× / 26.72× scaling still fails B, and A has no repeat acceptance. A separate daily-only
profile counts 2,130,532 business-port prechecks, of which 2,128,322 reject; freight potentials
prove 50,118 rejections beyond the free-freight check. Profiling is diagnostic, not acceptance.
Artifacts: `$ARTIFACTS/econ13-exact/door-retention/`.

The proposed-door and household-visit candidate
(`a1b52ffac2075348eb3c5d31d169b850459b1401a51d7f8e2823084d4c26394f`)
reuses two exact proposed-door projections until the lane geometry revision changes. Shopping
and service scans share the existing employment worker-local epoch labels, preserving both
mode order and candidate limits while replacing O(candidates²) duplicate checks with
O(candidates) warm work and no query allocation. A targeted oracle covers moved doors and
lane rebuilds; fresh verification passes 2,324 library tests, four growth tests and all five
identical reports. The 44-pair isolated duplicate-check benchmark averages **19.842 → 0.458 µs**
for 384 distinct plus 384 repeated candidates, excluding setup (`$TEST_BINARY --ignored --nocapture
benchmark_bounded_candidate_visits`). Two unprofiled 10k runs average **9.459 ms/hour /
10.018 ms/day**; one 100k run measures **136.344 / 256.697 ms**, with unchanged setup/final
records. A/B remain open at **14.41× / 25.62×**; these runs do not establish significance or
repeat acceptance. A separate 10k phase trace locates the day-15 spike in site generation
(16.122 ms) and demand planning (5.827 ms), versus 5.149 ms settlement. Next under validation:
exact-price affordability masks in the existing business customer trees, with joint-financing
queries unfiltered and rollback restoring eligibility. Artifacts:
`$ARTIFACTS/econ13-exact/site-access/`; commands and worker settings follow the recipe above.

The exact-price eligibility trial
(`0e847284b4decd359e092c26b688aaab8a836ef82de97108be1b0e13663fc1e0`)
OR-reduces up to 64 exact authored price classes through existing customer reservation trees.
Unknown prices and joint-financing queries retain the ordinary scan. A conservative free-freight
quantity bound avoids pruning tiny valid f64 requests when a larger financing-limited request
would round to zero in f32. Initial preparation is O(accounts × classes + indexed ports);
warm updates touch changed buyers' tranches and O(log bucket size) ancestor paths, with no
query allocation. Rollback marks changed buyers for refresh from restored budgets. Fresh
checks pass **2,327 library tests**, four growth tests and all five identical reports, including
filtered/unfiltered transaction comparisons and quantity-boundary cases. Two 10k runs average
**9.358 ms/hour / 10.051 ms/day**; one 100k run measures **138.147 / 255.012 ms** and preserves
all records. A/B remain open at **14.76× / 25.37×**. This does not establish an overall gain;
the trial remains under performance review. A separate 12-midnight 100k trace reduces
business-port prechecks **2,130,532 → 52,328** (97.5%), with the same 2,210 route quotes.
The remaining 50,118 rejections require the carrier bound. Business funding still costs
33–62 ms on late days; leaf filtering alone does not eliminate empty chunk-ring traversal.
Artifacts:
`$ARTIFACTS/econ13-exact/finance-masks/`; the same release recipe and worker settings apply.

The borrowed-footprint/shopping candidate removes canonical cell-corner copies and skips
route checks only when a candidate cannot enter the already-full distance/ID shortlist.
The shortlist oracle compares every prefix, including ties and nonfinite coordinates, while
preserving scan limits and visited membership. Fresh checks pass **2,329 library tests**,
four growth tests and all five reports. Four alternating isolated cell-preparation pairs
(44 samples each) average **18.933 → 19.160 ms**: no speedup is established. Two 10k runs
average **9.480 ms/hour / 10.097 ms/day**, with identical records; A remains open. The separate
day-15 trace measures 16.322 ms cell generation, 5.901 ms demand planning and 4.835 ms
settlement. These are candidate measurements, not final acceptance. The test/growth source
is `4ded65443f4639609138ce5a8450d67e7702f9f8454867e4a56d91347dbb79c0`;
the benchmark source `42b24fffc48e0e0e6f7947174dca5b83a8517ee55572855b5f558566bf94f94a`
additionally contains diagnostic-only business phase timing. The next candidate must unify
those builds. Component-wide eligibility counts are queued to avoid empty class searches
before walking any chunk rings. Artifacts: `$ARTIFACTS/econ13-exact/borrowed-footprints/`.

The component-price guard
(`114c9a0b3bdb689e526bbd7a25c7e67d94a1a76dce8fd6c874f6fcc754eeb5df`)
counts each eligibility bit in existing resource components. Empty-class queries now stop
after component lookup, before chunk-ring traversal; updates touch at most 64 class counts
and the existing bucket ancestors. Quantity depletion may leave stale-positive masks, never
false exclusions. Fresh verification passes **2,330 library tests**, four growth tests and
all five reports. Eleven alternating isolated pairs at 16²/64²/128² occupied chunks measure
**9.368 / 299.205 / 1,379.138 µs → 4.619 / 4.767 / 5.284 ns** per empty query
(`$TEST_BINARY --ignored --nocapture benchmark_empty_price_class_queries`); these synthetic
results establish empty-query locality, not a whole-city gain. Two 10k means are
**9.283 ms/hour / 10.030 ms/day**. One complete 100k run measures
**135.219 ms/hour / 215.708 ms/day**, preserving all records. The daily mean is 15.4% lower
than the preceding finance-mask candidate's one-run result; this is descriptive, not a
significance claim or repeat acceptance. A/B remain open at **14.57× / 21.51×**.
A separate 12-midnight trace preserves the exact prior candidate/route counts and final
record; all 50,118 remaining business-account rejections require the carrier bound. Day-15
business funding falls **44.957 → 5.232 ms**, with 1.6–2.0 ms account preparation and
0.3–0.6 ms matching per pass. The remaining day-11 staffing spike is **145.729 ms** across
three censuses; day-15 staffing costs 34.775 ms. Day-15 site preparation, demand planning
and execution cost 27.164 / 49.887 / 20.364 ms. These diagnostic phase comparisons explain
the affected work; they are separate from acceptance timings. Artifacts:
`$ARTIFACTS/econ13-exact/component-masks/`.

The local-candidate build
(`6393cfe5483d6fb87cdb9878477711f6b3f45fa5bdec0149ef544024617cd2a7`)
changes cell conflict queries to exclude the same canonical frame before
deriving footprints and reuse the spatial query's exact corners. Shopping/service shortlists
retain their squared distances in bounded stack storage, preserving distance/ID ordering,
scan limits and ring termination. Existing chunk-ring scans also clip coordinates to the
requested components' existing envelope, preserving every item and ring-completion event.
Fresh verification passes **2,334 library tests**, four growth tests and all five reports,
including targeted prefix/order oracles. Eleven alternating shortlist pairs average
**3.808 → 1.957 µs** for 8 retained/128 scanned candidates and **17.200 → 8.716 µs** for
24/384 (`$TEST_BINARY --ignored --nocapture benchmark_cached_shopping_distances`). Four
alternating cell-preparation pairs, 44 samples each, average **19.460 → 15.224 ms**, with
identical products. Local generation stays at **121.600 / 122.452 / 121.425 µs** as distant
roads/cells increase from 0/0 to 1,000/16,384 and 10,000/131,072; setup is excluded
(`$TEST_BINARY --ignored --nocapture benchmark_cell_zoning_locality`). Two 10k runs average
**9.235 ms/hour / 9.673 ms/day**; both daily means (9.743 and 9.603 ms) meet A's budget and
all records are identical. One complete 100k run measures **129.426 ms/hour / 205.531 ms/day**,
with identical records; B still fails at **14.01× / 21.25×**. A has no final one-build repeat
acceptance yet. A separate 10k phase trace puts day-15 cell preparation at 13.177 ms, demand
planning at 5.761 ms and settlement at 5.136 ms (25.233 ms total). The separate 23-hour 100k
profile records 350,552 nearest-supplier searches, 4,818,263 candidates and 4,174,801 route
quotes, identifying remaining routing work; profiled timings are not acceptance measurements.
Artifacts: `$ARTIFACTS/econ13-exact/local-candidates/`.

The workplace-cache build
(`59be0c07e68ee248aad8bb165e917f1fe7e2b8d8f822139919c896c8a141b935`)
uses the existing fixed fast hasher. This cache has no iteration-based consumers; its
complete-route price expiry is unchanged. Fresh checks pass **2,334 library tests**, four
growth tests and all five reports. Eleven alternating microbenchmark pairs at 160,000 entries
reduce insertion **17.356 → 8.519 ns** and lookup **18.044 → 5.015 ns** per key; all values,
including cached unreachable routes, match (`$TEST_BINARY --ignored --nocapture
benchmark_workplace_route_cache_hashing`). Two 10k runs average **9.298 ms/hour / 9.664 ms/day**;
one 100k run measures **128.997 / 203.781 ms**. All records match. This establishes the cache's
isolated gain, not a significant whole-city improvement; B still fails at **13.87× / 21.09×**.
A separate 12-midnight trace also preserves the final record and previous business/freight
request counts. It records 5,339,313 nearest-supplier searches and 64,692,162 route quotes
across all intervening frames. Day-11 staffing remains 135.095 ms across three censuses;
day-15 staffing is 33.700 ms, with cell preparation / planning / execution at
22.366 / 53.507 / 19.607 ms. These are diagnostic attributions, not acceptance timings.
Artifacts: `$ARTIFACTS/econ13-exact/route-hash/`.

The endpoint-sweep candidate
(`4d83a31a4fa252b00ca7d1c160c7f608d384ac7c3cd84dac98e43bd1acf65897`)
retains each CCH endpoint sweep in its existing scratch until its complete input key changes,
keeping exact label/witness order with O(1) additional storage. It also extends the integer
network bound to the L1 displacement and applies the bound before recurring-supplier route
quotes. Preparation remains O(nodes + edges), storage O(nodes), and each candidate bound O(1);
strict rejection preserves route/price/index ties. Fresh checks pass **2,337 library tests**,
four growth tests and all five reports. Exact oracles cover cached/fresh CCH costs and witnesses,
metric/clone/epoch invalidation, subnormal bounds, and supplier receipts through retries and
depletion. Eleven alternating sweep pairs average **1,409 → 1,072 ns/query** for two queries
per source and **1,179 → 749 ns** for 16; ungrouped queries average **1,409 → 1,413 ns**
(`$TEST_BINARY --ignored --nocapture benchmark_cch_endpoint_sweeps`). Two alternating populated
10k random-query pairs preserve every report byte, with cost-only **0.667 → 0.675 µs** and
path-producing **0.847 → 0.851 µs**; this establishes no random-query gain. Two whole-city 10k
runs average **9.509 ms/hour / 9.794 ms/day**; one 100k run measures **129.291 / 208.337 ms**,
preserving records (13.60× / 21.27×). This establishes no overall gain. The L1 extension and
recurring-supplier bound were removed before the next build; endpoint sweep reuse remains.
A separate daily-only profile and phase trace attribute day-15 planning to **33.668 ms site
preparation**, **10.751 ms reservation copying**, **2.603 ms snapshots**, **1.936 ms funding
fork**, **0.897 ms queue replay**, and **4.984 ms actual planning**. Day-12 site preparation
is 32.397 ms. These diagnostic timings identify repeated proposed-door preparation; they are
not acceptance measurements. Artifacts: `$ARTIFACTS/econ13-exact/endpoint-sweeps/`.

The striped-cache build
(`614e43ae9be26e6761d64a30c29e4212d6074c9881331f603bf40686ac7322d4`)
partitions shared commute-cache synchronization into 32 stripes, preserving the original global
bucket hash, capacity, replacement policy and revision guards. It adds O(1) lock storage; each
query accesses one bounded bucket without allocation. Fresh checks pass **2,336 library tests**,
four growth tests and all five reports. Eleven alternating contention pairs at eight workers
reduce cold access **162.834 → 17.325 ns/query** and warm access **124.880 → 15.172 ns**.
Single-worker cold/warm access changes **21.813 → 23.465 / 19.850 → 21.526 ns**
(`$TEST_BINARY --ignored --nocapture benchmark_striped_network_quotes`). Two 10k runs average
**9.259 ms/hour / 9.619 ms/day**; one 100k run measures **122.964 / 201.521 ms**, preserving
all records. B remains open at **13.28× / 20.95×**; final matched acceptance repeats remain
pending. Artifacts: `$ARTIFACTS/econ13-exact/striped-quotes/`.

The retained-site build
(`5cedbdf04a627c19ae491d37ad4b4b0fd09537e4a41661243edabd421ea9413a`)
keeps proposed entrances across live-market forks. Existing prepared owner/asset records carry
exact door bits, frontage edge/side, CCH generation and lane revision; a factory reuses geometry
only when those inputs match. Financial books and candidate indices refresh normally. Cold
preparation stays O(variants log variants + ports log ports), with no per-quote allocation or
new spatial index. Fresh checks pass **2,337 library tests**, four growth tests and all five
reports, including changed poses/assets, lane/network rebuilds and retained-book replacement.
Two 10k runs average **9.238 ms/hour / 9.909 ms/day** (individual daily means 9.633 and 10.185 ms).
One 100k run measures **121.719 / 200.622 ms**, preserving records at **13.18× / 20.25×**.
These results establish no clear whole-city gain; A/B acceptance remains pending. A separate
12-midnight trace preserves every final record and prior business/freight request count. Site
preparation remains **28.716–33.421 ms** on days 10–15; day-15 reservation copying is 9.236 ms
and actual planning 5.451 ms. Reusing entrance geometry has not removed the preparation cliff.
Artifacts: `$ARTIFACTS/econ13-exact/retained-sites/`.

Next validation counts sites sharing the exact maximum radius, so removing or shrinking one
of several maxima does not reduce the whole city. It also reuses the household census's walking
proofs after checking household/home identity, exact entrance bits and network revisions.
Shopping stores retain compact directed groups/node IDs instead of full trip ends; unproven
trips keep the original route fallback. No new spatial or household index is introduced.
Asset level lookup reuses its already-borrowed manifest instead of hashing the same ID twice.
The test-only phase trace now counts staffing trials and rejection causes; free-input cost
probes are diagnostic only and do not reject operations. This candidate is commit `5a268e64`
(2,339 library tests; the debug `cargo test` and Godot bridge stages pass after a corrected
price-mask test). It is the baseline below and was not measured separately.

#### `ECON-13` work counts and live-book planning (2026-10-12)

**Work counts.** Test builds count work with `debug::work` (compiled out elsewhere). The ignored
driver `benchmark_populated_work_counts` runs one demand-hour day plus ten settlement days
(`METRUM_ECON_WORK_DAYS`, default 11) after the fixture build and prints per-day and total counts
(`METRUM_CCH_BENCH_RESIDENTS` selects the tier). On `5a268e64` the 100k city is 10.2–10.3× the
10k city, but its daily work grows faster:

| Work over 11 days | 10k | 100k | Ratio |
|---|---:|---:|---:|
| Planning passes / live censuses | 255 / 266 | 256 / 267 | 1.0× |
| Execution-epoch censuses | 15 | 96 | 6.4× |
| Census building rows | 2.08M | 27.6M | 13.3× |
| Reservation rows copied | 33.2M | 425.7M | 12.8× |
| Site-table rebuilds | 30 | 197 | 6.6× |
| Proposed rows generated (buyer / supplier) | 36k / 36k | 2.42M / 2.41M | 67× |
| Supplier searches / route quotes | 0.43M / 4.28M | 6.89M / 84.2M | 16× / 20× |
| Household job-search keys | 8.5k | 308k | 36× |
| Staffing trials | 0.71M | 14.1M | 20× |
| CCH point searches | 1.39M | 14.3M | 10.3× |

The gap is therefore algorithmic, not only cache effects. From day 7 the 100k city places or
removes a building every hour, so each hour also pays an execution-epoch census, a market
copy and two full site-table rebuilds. A diagnostic phase trace (`economy_phases`, profiled
timings) attributes the largest superlinear time to the live census: staffing 23.6× and
household claims 57.8×; site preparation grows 50–71×.

**Changes, all exact.**
- *Changed-owner site rows.* Proposed supplier and buyer rows are regenerated only for the
  buildings named by the allocator's building log and the parcels named by zoning's occupancy
  log (see [`building_allocator.md`](building_allocator.md#allocator-owned-indices-and-caches)
  and [`zoning.md`](archive/zoning_cells_2026-12-17.md#6-allocator-interaction)). Other rows move unchanged; parcel owners
  shift with the building count; owner/key order is preserved. Registry, overlay, parcel-layout,
  lane and CCH changes still rebuild all rows. Rows cache their door chunk and components.
- *Separate proposed-site index.* Business site ports keep their own bucket index after the
  live ports. A two-index ring scan reproduces the merged event order exactly, so preparing
  sites no longer re-indexes every live buyer port.
- *Live-book planning.* With a current employment census, the hourly pass plans on the live
  customer, business and input books inside one first-touch pass journal per book and restores
  them when it closes (see [`demand.md`](demand.md#construction-queue-and-execution)). Finance
  masks are a conservative pruning cache: rollback may leave them wider, never narrower, and
  claims still test availability and exact affordability.

**Verification.** 2,344 library tests pass. Test builds compare full fingerprints of all three
live books after every live planning pass, including the 10k populated city's 255 passes.
All five growth reports are byte-identical to `5a268e64`. The 10k and 100k work drivers end
with the same final records as before (day 14: 5,330 / 54,388 households). Counts after the
change:

| Work over 11 days | 10k | 100k |
|---|---:|---:|
| Reservation rows copied | 1.53M | 100.0M (execution epochs) |
| Proposed rows generated (buyer / supplier) | 1,349 / 1,347 | 15,153 / 15,143 |

Census rows, staffing trials, supplier searches and planning passes are unchanged. Cache-hit
counters moved slightly (CCH point searches +0.2%), because planning and execution no longer
share one forked walking cache and search hint.

Site-row updates walk rows rather than every owner, and preparing sites resets only the
proposed-site ports: no account maps to them between proposals. Two clean 100k phase traces
(`economy_phases`, so absolute values include logging) over days 7–10, when a building changes
every hour:

| Per simulated day | `5a268e64` | This build |
|---|---:|---:|
| Site preparation in planning passes | 275.5 ms | 106.2 ms (−61%) |
| All site preparation, including execution epochs | 556.6 ms | 222.6 ms (−60%) |
| Reservation reset (market copy) | 124.4 ms | 22.3 ms (−82%) |

The rest of site preparation, about 0.6 ms of row updates and 1.1–1.5 ms of layout per rebuild,
rebuilds the proposed-site and projected-source indices whenever live ports are renumbered.
Removing it needs an incremental bucket index with stable reservation positions.

**Execution epochs** now borrow their census's customer and business books inside the same pass
journals instead of copying them, and return them restored before the next census. Their
rollback never reads the allocator, so it stays exact across placements within the epoch.
Test builds compare both books at lend and return. Reservation rows copied fall to **0** at 10k
and 100k (from 1.53M and 100.0M); reports and populated records are unchanged. This last change
was not re-timed.

**Matched timings** (`5a268e64` vs the working tree; `RAYON_NUM_THREADS=8`,
`taskset -c 0,2,4,6,8,10,12,14`; `$BENCH_BINARY --bench --noplot /10k` and `/100k`; binary
SHA-256 `16f927d2c4be7294cdad76732f62ccd0c83b06ada03b76b274a5e188ce186a45` and
`a4376e23f42b634eb64e6db80f1f8638b49084ec045f3c5c2740d33b1a214d6c`):

| Tier | HEAD hour / day | Working tree hour / day |
|---|---:|---:|
| 10k, four alternating runs each | 8.719 / 8.792 ms | **8.171 / 8.311 ms** |
| 100k, two alternating runs each | 115.46 / 181.52 ms | **111.38 / 174.93 ms** |

At 10k every working-tree run is faster than every HEAD run on both measures (two-sided exact
permutation p = 0.0286); the hour falls 6.3% and the day 5.5%. All runs of both tiers end with
identical day-15 records. At 100k both working-tree runs are faster than both HEAD runs (hour −3.5%, day −3.6%);
two runs per side establish no significance. `ECON-13-A` passes on this build; C/D were not rerun. `ECON-13-B` still
fails under its replacement work-count and time-budget form (see the exit criteria).
Execution-epoch censuses and copies, the live census's staffing search, and supplier/job searches
remain superlinear.
Logs: `$ARTIFACTS/econ13-live-books/`.

##### Status 2026-10-11 (one working-tree build on `01888e88`)

This section records the earlier build. The later approved `NET-03` hierarchy changes route
ties and f32 sums, and therefore the populated city's evolution. Its 10k hour improves to
11.14 ms but the day costs 14.15 ms: `ECON-13-A` is no longer accepted. `NET-04` preserves that
new city's exact records; its completed measurements and remaining blockers are above. See the
[routing measurements](entrance_and_exit.md#cch-routing-performance-track-net-02net-05).
The C/D results below are historical; the routing follow-up records their fresh reruns.

All runs use one release build of the working tree, `RAYON_NUM_THREADS=8` and
`taskset -c 0,2,4,6,8,10,12,14`, on an otherwise idle machine. Logs are under
`$ARTIFACTS/econ13/final`.

- **`ECON-13-A` PASS.** The recipe above, four alternating runs each of `01888e88` and the working
  tree (`$BENCH_BINARY --bench --noplot /10k`): hour 34.95 → **34.93 ms** (p = 0.94), day 8.90 →
  **8.98 ms** (p = 0.26). All eight runs end with the same day-15 record: 5,341 households,
  10,668 residents, 7,134 employed. The five growth reports (`METRUM_GROWTH_REPORT`, `_LONG_`,
  `_EXPANSION_`, `_RECOVERY_` and `METRUM_PRODUCER_TOWN_REPORT`) are byte-identical to HEAD's,
  so neither change alters a growth trajectory.
- **`ECON-13-B` BLOCKED.** Same build, two runs each, records identical between runs (day 15:
  10k 5,341 households / 7,134 employed; 100k 54,393 / 70,351):

  | Tier | Hour, run 1 / 2 | Day, run 1 / 2 |
  |---|---:|---:|
  | 10k | 36.52 / 34.37 ms | 8.82 / 8.82 ms |
  | 100k | 910.5 / 908.8 ms | 3.635 / 3.628 s |
  | Ratio | **25–26×** | **411–412×** |

  `01888e88` measures the same 100k city (hour 934.6 ms, day 3.626 s, identical day-15 record),
  so the failure predates this work. A third 100k run with economy timing logs and per-phase
  daily timers (`diag-100k.log`; logging inflates absolute times) located the cost:

  - **Job search.** The 100k city has 26–153 open job entries against 141k jobs. Each hour
    700–2,900 homes search, at 1.5–3.8 s. A search ranks 24 options with exact commutes and can
    stop early only once it holds them, so with fewer open workplaces than that it routes every
    reachable one (about 19 routes per searching home). Job locks set during the build's
    admission expire together, so from day 6 on, re-searches of about 8,000 homes at once recur
    (1.7–6.0 s each). The daily household settlement takes 70–100 ms on days 2–5 and
    0.6–10 s on days 6 and 8–15. At 10k, job search averages 0.2 ms per hour.
  - **Funding-census spikes.** In some hours the census's local funding step takes 2.2–8.3 s,
    against its usual 20–37 ms (about 2 ms at 10k). The midnight demand pass, which runs a
    census, grows from 22 ms to 0.3–1.8 s on days 11–15. The trigger is not yet identified.
  - **Steady growth.** In ordinary hours, household trips are 18×, logistics 20× (input
    shipments 132×, with late-run spikes to 300+ ms) and the census 40×. Border carrier quotes
    take 16.7 ms against 0.2 ms, because the fixture adds one `OWA` border per 10,000
    residents and each building takes the minimum over all borders. CCH searches grow
    linearly (about 0.3M per day at 10k, 2.5M at 100k), at a similar 90–156 heap pops per search,
    so part of the steady excess is the larger working set.

  Decisions needed before this can pass: (1) whether job search may stop or cache below
  exact 24-option ranking when open jobs are scarce, and whether the fixture should spread
  initial job locks rather than expire them together; (2) whether the bound uses a fixed `OWA`
  border count, or work counts instead of wall-clock time, given the cache effects above. The
  census spikes need their own investigation first.
- **`ECON-13-D` PASS.** Measured first at 10k on the pre-change build: the live delay revised 60
  times per simulated hour (once per simulated second, which is one authored minute), and in
  the producer town 10 of 22 queued checks over 30 days rebuilt the census only for that
  revision. The fixed 10k fixture has no queued checks, so it paid none. Economy prices now read
  `Lane::frontage_delay_penalty_s`, which `TransitNetwork::publish_frontage_prices` copies from
  the live delay at the start of each operational hour. Agent trips keep the live delay
  ([entrance and exit](entrance_and_exit.md#exact-frontage-congestion-penalty-cache)). The
  revision now advances once per hour, and the producer town's frontage-only rebuilds drop to
  zero (22 → 12 rebuilds). 10k day-4 and producer-town day-31 records are unchanged. Save
  format 85 keeps both delays. The per-lane pass of the live update now runs in parallel; the
  per-agent speed sum stays serial, so its f32 summation order does not depend on the worker
  count. `$TEST_BINARY --ignored --nocapture benchmark_queued_project_validation` changes every
  vehicle lane's live delay before each of 1,024 warm checks:

  | Background buildings | Census + first check | 1,024 warm checks | Check after an hourly publish |
  |---:|---:|---:|---:|
  | 16,384 | 1.363 ms | 0.917 ms | 1.464 ms |
  | 131,072 | 12.927 ms | 0.934 ms | 13.291 ms |

  Warm checks: 131,072 / 16,384 = **1.02×**. Each hourly publish still pays one census, which the
  hourly census at that boundary pays anyway. `live_frontage_delay_reaches_queued_checks_only_when_published`
  pins that a live revision anywhere, including the project's own frontage, leaves the revision
  and the warm check unchanged until the publish, after which the check reprices.
- **`ECON-13-C` PASS.** `$TEST_BINARY --ignored --nocapture benchmark_combined_financing_cascades`
  cycle case, censuses per refresh:

  | Length | Before (cold / warm) | Now, background 0 (cold / warm) | Now, background 16,384 (cold / warm) |
  |---:|---:|---:|---:|
  | 4 | 4 / 4 | 2 / 2 | 2 / 2 |
  | 16 | 16 / 16 | 2 / 2 | 2 / 2 |
  | 64 | 64 / 64 | 2 / 2 | 2 / 2 |

  The 64-link cold census at 16,384 background buildings takes 1.8 ms (was 26–27 ms). Two
  changes in the [funding census](#funding-census-econ-17): the up-front profit proof pins the
  loss-making link, and propagation prepares the business layout when the pass that failed
  never reached validation. A zero-ceiling operation also starts with zero offered output. The
  rival cases stay at 2. `unprofitable_supplier_cycles_match_replay_within_their_depth` now runs
  lengths 2, 8 and 64 against full replay (proof and propagation disabled), with identical
  results and at most 2 censuses. All other cascade replay regressions pass unchanged.

### Healthy-growth acceptance

Population alone is insufficient. Scenarios must expose:

- **Households:** disposable income, essential stockouts, employment, funded vacancies and
  migration with limiting reasons.
- **Businesses:** sales and utilization, input costs, payroll, operating cash, closures and
  replacements, with startup equity separated from recurring receipts.
- **City:** recurring income and expense by source, separated from one-time costs and the
  starting treasury.
- **Trade and limits:** imports and exports, committed construction, and which of land,
  transport, labor or customers limits growth.

Run beyond startup windows, include recovery after a supply interruption, and test more than one
zoning/service mix. Passing by raising the starting treasury, or by repeatedly replacing insolvent
businesses, is not acceptance. Mature stability is valid when capacity is satisfied.

## Retired mechanisms

| Mechanism | Current contract |
| --- | --- |
| Hourly utility-budget freeze (`ECON-01`) | Utilities settle daily; failure uses the bankruptcy lifecycle. |
| Inactive capacity blocking replacement (`ECON-02`) | Deserted and inactive buildings leave demand capacity. |
| Daily startup-float refill (`ECON-03`) | Equity is granted once. |
| Zoned land generating arbitrary businesses (`ECON-04`) | Entry follows funded customers, workers and inputs. |
| Pioneer demand floor (`ECON-05`) | Removed; transfers are explicit fiscal flows. |
| Economy editor (`ECON-10`) | Removed; authored TOML, balance tests and scenarios. |
| Citywide R/C/I pressure, spawn thresholds and hysteresis | Removed by save format 83; demand uses concrete project checks. |
| Citywide store and service activity ratios | Removed 2026-10-10; each store follows its own census activity. |
| Border job limits and `OWA` quotas | Removed 2026-10-06/09; roads limit trade. |
