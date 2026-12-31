# Demand

This is the current specification of city growth: which households arrive and leave, which private
projects start, when buildings change level, and when failed sites are cleared. Earlier pressure
formulas, the `DEM-02` implementation log and its measurements up to 2026-10-10 are preserved in
[`archive/demand_history_2026-10-10.md`](archive/demand_history_2026-10-10.md).

## Ownership

| Concern | Owner |
| --- | --- |
| Household admission and removal decisions; private construction, upgrades, downgrades and failed-site clearance; growth diagnostics | This document (`simulation/economy/demand/`) |
| Household records, money, housing affordability, relocation and eviction; the funding census; level-change viability | [`economy.md`](economy.md) |
| Legal zones, densities and level families | [`zoning.md`](zoning.md) |
| Build-site discovery, frontage attachment, placement and removal execution | [`building_allocator.md`](building_allocator.md) |
| Arrival trips and household carriers | [`entrance_and_exit.md`](entrance_and_exit.md) |

Rules:

- Demand decides; economy creates and updates the household or building record; transport only
  visualizes movement.
- No other subsystem decides ongoing growth. Scenario setup and allocator integrity cleanup are
  the only exceptions.
- City-owned facilities are placed by the player and are not demand-owned growth.

## Growth redesign (`DEM-02`)

Status, 2026-10-10. Growth uses concrete decisions about actual households and projects. The
former citywide R/C/I pressure signals, per-density growth thresholds, hypothetical-family
admission runway, marginal shop-job forecast, regional household cutoff, distress penalties,
spawn credits and saved hysteresis are all removed (save formats 74–83).

| Component | State |
| --- | --- |
| Independent business entry with shared customer, input and workforce reservations | Live |
| Completion-time workforce calendar pairing workplaces with homes | Live |
| Household admission from actual applicants' recurring income | Live |
| Individual household exit policy | Live |
| Level changes through economic viability and shared claims | Live |
| Paced failed-site clearance | Live |
| Growth HUD explanations from recorded decisions | Live |
| Acceptance: second-mix year, 10k time budget, no housing overbuild | Done: all three pass on one build (`01888e88`) ([status](#status-2026-10-11-one-working-tree-build-on-47c5a053)) ([status](#status-2026-10-11-one-working-tree-build-on-47c5a053)) |
| 100k-scale growth costs (late-day household hour, one residual census) | Open (`ECON-13`) |

### Exit criteria

`DEM-02` is done when all three checks pass on one build. Populated-city scaling is not part of
this acceptance and is tracked under `ECON-13`: execution under changing frontage prices,
local-market scaling, the census per link of a profitability-failing supply chain, and the 100k
costs.

1. **Second-mix year (`DEM-02-A`).** A second `GrowthScenario` constructor builds a
   producer-led town modelled on a pre-zoned player city: residential, commercial and industrial
   paint plus a placed farm, coal mine and coal power plant, with no households at the start. A
   test in `rust/checks/tests/growth_scenario.rs` runs it for 365 days and asserts, as the starter-town
   test does:
   - two concurrent runs record identical days and accounting;
   - city, business and household cash residuals stay below 0.1;
   - residents and employment rise above day 1, and from one working life after the town is full,
     the second half's means of both are at most 2 % below the first half's
     ([why](economy.md#ages-econ-69); day 365 against day 275 before people aged);
   - no business that opens goes bankrupt or needs replacement capital, and every opened profile
     has positive operating cash over the last 90 days;
   - over the last 90 days: no empty-household days, no unpaid household transfers and a
     positive recurring city balance.

   The mine is sized within what the `producer_balance_matrix` found to stay supplied for a year.
   Mine depletion and contraction are outside `DEM-02`.
2. **10k time budget (`DEM-02-B`).** The [`ECON-13` recipe](economy.md#econ-13-economy-tick-baseline)
   (`cargo bench -p metrum_rise_checks --bench economy_tick_benchmark -- /10k`, `RAYON_NUM_THREADS=8`, pinned CPUs,
   unprofiled release) measures at most **40 ms** per mean hour and **10 ms** per mean day. The
   2026-10-10 baseline is 34.45 ms and 8.73 ms; the budget leaves about 15% for noise.
3. **No housing overbuild (`DEM-02-C`).** One home per net open job overbuilt housing, because
   admission charges every adult of an arriving family against those jobs. A player's 7-day
   pre-zoned save showed it: 379 households with about 1.47 employed adults each, no open jobs,
   no departures, and 79 vacant homes against a 38-home reserve, left vacant because industrial
   land ran out while residential land remained.
   - **Change (implemented 2026-10-11):** [incoming need](#residential) walks admission's
     applicant stream and counts accepted households until their adults cover the net open jobs.
     The [workforce calendar](#workforce-calendar) credits each future place with its
     applicant's adults instead of one worker. Both cost O(offers or places walked), with no
     measured city ratio.
   - **Check:** `GrowthDayRecord` records end-of-day vacant homes, the vacancy reserve,
     unhoused households, net open jobs and cumulative departures. Both growth scenarios assert
     that on every day with no net open jobs, no unhoused households and no departures so far,
     vacant homes ≤ vacancy reserve + the largest household capacity among the installed
     residential assets. Planner tests cover two-adult applicants (40 open jobs need 20 homes,
     single-adult ones 40, income-refused ones none) and calendar places offered to a couple or
     an elder.

   Vacancy above the reserve remains legitimate after departures or job losses, because healthy
   vacant buildings are never cleared. A per-pass "need plus one building" bound is not enough:
   every pass in the save above stayed within it.

#### Status (2026-10-11, one working-tree build on `47c5a053`)

Fresh results; release build.

- **`DEM-02-A`: passes.** `GrowthScenario::producer_town` places a 4 ha farm, a 1 ha mine and a
  coal power plant funded for two workers, paid from the treasury. Over 365 days both concurrent
  runs match; all residuals stay below 0.1; the town reaches 83 households, 153 residents and
  126/134 employed by day 4. Farm, mine, food processor, machinery factory, grocery, barber and
  pharmacy all stay open with no bankruptcy or replacement capital and positive operating cash
  over the last 90 days. The last 90 days have no empty-household day, no unpaid transfer and a
  positive recurring balance. Residential land fills by day 4, so the year tests stability
  rather than continued growth. Since 2026-12-25 (`ECON-35`) the test runs two years of the town
  with a school ([scenario](economy.md#econ-12-growth-scenario)).
- **`DEM-02-B`: passes.** The `ECON-13` recipe, run as four alternating unprofiled runs of each
  build (`RAYON_NUM_THREADS=8`, `taskset -c 0,2,4,6,8,10,12,14`, `$BENCH_BINARY --bench /10k`),
  measures **34.32 ms per mean hour and 8.71 ms per mean day** on the final build (per-run hours
  34.27, 33.99, 34.67 and 34.36), against 34.48 / 8.70 ms for `47c5a053` (34.49, 34.43, 34.55
  and 34.45). Exact permutation tests give p = 0.37 (hour) and p = 0.91 (day): no significant
  change. Build-time and day-15 `GrowthDayRecord`s match on every shared field in all runs; the
  fixture builds every zoned lot up front, so the new need has no site to act on.
- **`DEM-02-C`: passes.** Vacancy stays within the bound in the producer town and over the
  starter town's two years; the planner tests pass. On the frozen-pack starter town (`TOOLS-57`
  TP2, 2026-12-02) the two-year bound first failed: 14 vacant places from day 4 to day 731
  against a reserve of 6 and one rowhouse of 6 (`DEM-03`). The cause was the applicant stream,
  not the bound: the pass that proposed day 1's homes counted their families by parcel id, the
  queue drew them again by spawn id (hour 1's 64 places: 81 workers proposed, 73 queued), and
  hour 2 built 4 houses and a rowhouse more for the shortfall. Since the fix a demand home keeps
  its parcel id as its seed from proposal to placement, and the town (fresh, release) ends at 62
  households, 110 residents and 89 employed, with 7 vacant places (5 level-1 houses and 2 places
  in one rowhouse) against a reserve of 7 and one rowhouse of 6. A place credited to a lone
  pensioner counts no worker, and admission then gives it to the next applicant with workers;
  that gap is accepted (6 of the 74 places before the fix, 8 of the Kenney town's 83), as the
  residential-rich probe's one home over its bound was. Copies of the player's saves, replayed for
  14 days on the final build:
  - the 7-day save keeps its 79 vacant homes (reserve 38) and places no further building (306
    before and after). The change stops further overbuild but cannot remove homes that already
    stand, because healthy vacant buildings are never cleared;
  - the empty pre-zoned save fills its residential land by day 3 and ends at 218 households with
    2 vacant homes against a reserve of 22.

  An ignored probe with ample residential land and one short industrial frontage
  (`balance_cases::residential_rich_town_housing_balance`) shows the effect of each part:

  | Build | Vacant homes / reserve, day 61 |
  | --- | --- |
  | Need walk only, one worker per calendar place | 17 / 5 |
  | Need walk and applicant adults in the calendar | 6 / 6 |
  | Final: adults net of store labor, store crews capped to supply | 8 / 6 (bound 7) |

  The final build is one home over the probe's bound, accepted on review (2026-10-11). Its stores are fully staffed (grocery 7,
  barber 1, pharmacy 1), and rounding store labor once over all hours changes nothing. The excess
  comes from the calendar's applicants, which are not income-filtered: they bring fewer adults
  than the families admission accepts (1.44 per household here). Filtering them needs the wage
  of jobs that do not exist yet. The probe is not one of the criterion's two scenarios.

  **Why the calendar needed two more rules.** Applicant adults alone:
  - left the starter town without a grocery. On day 1 industry claimed every worker the land
    could house. The grocery's crew is sized to its whole market and grew from 2 to 11 workers
    as residents arrived, while spare supply ended at 9, so all 79 households had empty
    pantries for two years;
  - left a new food processor in `many_new_industrial_lots_…` at 80% of its reserved staffing.
    The 20 workers arriving for 20 new jobs were partly taken by the incumbent grocery, whose
    crew grew with the new residents.

  Both arise because arrivals bring shoppers as well as workers. The calendar now credits
  arrivals with their adults net of the store workers their members' consumption needs, and a
  store short only of workers opens with the crew the calendar can supply (see
  [Workforce calendar](#workforce-calendar) and
  [Commercial and industrial](#commercial-and-industrial)). Each rule alone leaves one of the
  two cases failing; together all library and growth tests pass, and the starter town reaches
  83 households with a profitable grocery. Tried and reverted: keeping later industrial
  proposals off a waiting store's crew held industry at 110 jobs and still left the grocery
  2 workers short.

**The two towns with `ECON-44`'s crews (2026-12-23, test build, `rust/checks/tests/growth_scenario.rs`).** The
figures above are of their dates; with four food factories of 24 and eight machinery factories of 16
the same land now holds about three times the people:

| | Starter town, day 731 | Producer town, day 365 |
| --- | ---: | ---: |
| Households / residents | 175 / 323 | 182 / 336 |
| Employed / jobs | 254 / 264 | 264 / 271 |
| Food / machinery factories, all open since the first days | 4 / 8 | 4 / 8 |
| Groceries | 2 | 2 |
| Bankruptcies | 0 | 0 |

The starter town stands so from day 365 on, so its second year shows stability, not growth.

## Growth loop

Each hourly demand pass does the following:

1. Reads the settled operational-hour economy: households, homes, vacancies, the funding census
   and border connectivity.
2. Reserves every committed project's claims first: live firms, construction sites and the
   construction queue.
3. Plans new homes, businesses and level changes against what remains, paced by authored
   fractions.
4. Decides household admission, proves the level changes and queues new construction one start
   per minute; request queues then create the admitted households, apply the level changes and
   remove the cleared buildings (`SIM-02-J`).

```text
settled economy ─► snapshot ─► reserve committed ─► plan R/C/I ─► admit ─► execute / queue
                    (census)    (live, building,     (claims are     (finite income
                                 queued projects)     shared)         per family)
```

A proposal that fails any check leaves every shared claim and its pacing credit untouched, so a
later viable proposal is not hidden.

## Cadence and handoff

This section describes the current cadence. Its replacement is planned in
[`simulation.md`](simulation.md#sim-02-scheduler-refactor) (`SIM-02`).

- **Hourly demand planning:** four slots of every hour, 00:00 included, a game minute apart, each
  in two halves of its minute (`SIM-02-I` part 4, `SIM-02-K` part 5): a setup at the minute's
  first slot counts the live workforce and, beside the count, scans the zone's free lots and
  existing buildings (a workforce reset passes over the buildings once, and the site feasibility
  cache is split by parcel), and the plan eight slots later decides on it. Minutes 0, 1 and 2
  (plans at slots 8, 24 and 40) plan
  residential, commercial and industrial projects into a saved hour plan, each on the
  published census books; minute 3 (the actions slot, plan at slot 56) plans downgrades,
  decides the hour's admissions,
  queues the hour's spawns in the single pass's order (homes, claimed optional homes, shops,
  industry), proves the queue's permits and the level changes, and queues the level changes,
  admissions and clearances for their request queues (`SIM-02-J`). Its proposals are provisional: the live
  economic books it plans on are restored before it returns. A save between a setup and its plan
  keeps the setup. It plans on the cell lots served
  so far: dirty lot regions are regenerated by a per-slot queue, one region per slot outside the
  hour's queue-free slots (two in the slot after one), not by the
  pass (`SIM-02-H`, [`simulation.md`](simulation.md#request-queues)).
- **Household exits:** each household checks its own exit eligibility at its daily phase, after
  its settlement, and claims its share of the day's exit budget
  ([Household removal](#household-removal)). The `departures` queue removes the claimed
  households, one a slot, in slots 65–479 of the hour (slot 65 also serving slot 64's share;
  `SIM-02-J`). There is no daily pass
  (`SIM-02-G`).
- **Construction queue:** new construction is queued and started one project per authored minute,
  each start a timed event (`SIM-02-C`); the hour's queued spawns start one a minute from minute 4
  (from minute 1 before `SIM-02-K` part 5), each at its minute's first slot, or its second when the
  first is one of the hour's queue-free slots, as minute 4's is (slot 65;
  [`simulation.md`](simulation.md#request-queues)). A site completes at its own slot, its duration
  after the
  start (`SIM-02-D`). The workforce calendar counts every site, placed, queued or proposed, as
  ready at the first hour boundary at or after its completion.
- **Frozen inputs:** a pass's inputs are fixed. Its changes affect the next operational hour and
  each entity's next hourly phase. The pass runs before the phases of its slot, so it sees every
  building and household exactly one hour on (`SIM-02-F`).
- **Snapshot:** the pass plans on the demand snapshot the previous hour's rolling sweep built,
  plus the buildings and households created since that sweep began, folded at the hour's first
  slot before that slot's job requests hire them (`SIM-02-I`, `SIM-02-J`,
  [`simulation.md`](simulation.md#snapshots)):
  each entity as it stood at its chunk of that hour, read with the funded jobs and activity the
  published census copied onto each building. The workforce (housed unemployed adults,
  displaced households' labour, and the open funded jobs, their wages and the worker
  capacities) is counted on the live city at the pass, with the hires the per-slot job queue
  has made so far.
  The pass lends the published census books, and the construction epoch at the same slot proves
  the queue's permits on them (`SIM-02-I` part 3).
  A household admitted by an hourly pass cannot claim an exit: exits need at least two unhoused
  days.

## Authored tuning

`demand/growth_profiles.toml` holds only pacing and household-exit eligibility. Economic costs,
composition and viability thresholds belong to `economy/profiles.toml`.

| Key | Value | Meaning |
| --- | ---: | --- |
| `action_budget.max_household_removals_per_day` | 48 | Daily departure cap |
| `household_action.persistent_exit_daily_fraction` | 0.25 | Share of eligible households that may leave per day |
| `household_action.persistent_exit_destitute_stock_days` | 0.25 | Pantry coverage for early destitute exit |
| `household_action.persistent_exit_destitute_unhoused_days` | 2 | Days unhoused before a destitute exit |
| `household_action.persistent_exit_max_unhoused_days` | 7 | Days unhoused before any exit |
| `household_action.move_in_benefit_treasury_coverage_days` | 7 | Treasury days that make transfers count as reliable income |
| `upgrade_batch_fraction_by_use` | 0.25 R/C/I | Share of viable upgrades per day |
| `downgrade_batch_fraction_by_use` | 0.25 R/C/I | Share of viable downgrades per day |
| `despawn_batch_fraction_by_use` | 0.50 R/C/I | Share of clearable failed sites per day |

The loader validates the file once and rejects unknown fields:
- fractions must be finite and in `0..1`;
- durations must be at least one day;
- the pantry threshold must be in `0..365`;
- the removal cap must be a non-negative integer.

Fractions pace accepted opportunities; they never create demand. An hourly pass adds `1/24` of
each daily budget to a credit, and acts on the whole number of actions accumulated.

## Household admission

`demand/admission.rs`, executed by `BuildingAllocator::execute_demand_household_admission_with_income`.

**Execution capacity.** With at least one connected border:

```text
households_to_admit = min(vacant first-level homes, max(1, ceil(move_in_jobs / 24)))
move_in_jobs = funded jobs not yet filled − workers held over funding elsewhere
               − existing unemployed adults (including pending arrivals)
```

In every third hour of the day the second term is 0 in a city whose mean happiness is under 40 and
doubled at 65 or more ([happiness](happiness.md#what-unhappy-families-do), `CIV-03`).

Both subtractions go by [job level](economy.md#job-levels-econ-35) (`ECON-35`): an adult takes the
highest open job its schooling allows, a worker held over funding one up to the level of the job
it holds. A job nobody in town may hold so stays open for arrivals beside any number of adults
without schooling. The rate reads the sum of the levels.

**Workers held over funding (`ECON-44`).** A census can cut a store's funded jobs below its staff,
for example when a second store opens beside it. The store keeps the workers until its own daily
wages release them, a day or two later, and they then need the open jobs of other workplaces. So the
town's open jobs are its funded jobs not yet filled, less those workers; admission, housing need and
the workforce calendar all read this one count. Counted per workplace without it, a producer town
admitted 270 adults for 265 funded jobs. The count is one subtraction per workplace in the existing
scan and one in the snapshot (`JobTotals::over_funded_workers`), saved with the sweep.

This is execution capacity, not approval. Without a border, nobody is admitted.

**Admission budget.** The pass reserves existing residents' and pending arrivals' transfer claims
first, then keeps one finite budget for the batch:
- the jobs left for arrivals and their mean net wage, by [job level](economy.md#job-levels-econ-35);
- per-member essential cost, including VAT and imported utilities;
- one home electricity allowance per household;
- the treasury coverage of transfers.

**Offers.** The batch tries at most `max(16, 4 × capacity)` deterministic offers, walking the
vacancies from an applicant seed that advances with simulation hours. Only first-level homes are
offered (`ECON-52`, `BuildingAllocator::arrival_vacancy`): a better home asks reserves no arriving
family has, and is for the [residents who wait for one](#level-changes). The walk passes over the
others in O(log V) without spending an offer on them. A vacancy is offered first
the family the [workforce calendar](#workforce-calendar) credited its first free place with: the
applicant of the place's ordinal in its home (`households::applicant_offer`). Only if that family is
refused is the same vacancy's next offer the hour's applicant, at the seed plus the offer's
position, so one refused family never blocks the stream; each is one of the batch's offers. The
families that arrive therefore bring the adults and members projects claimed from their places
(`ECON-28`: offering only the hour's applicant left the town of
`many_new_industrial_lots_respect_scarce_labor_and_earn_their_owner_capital` one adult short in 7
of 35 warm-ups). Housing need samples the hour's applicants of the same vacancies for its count
of homes (`DEM-02-C`). For each physically launchable offer:

- Each adult, the highest schooling first, claims the highest job left at or below its schooling
  (`ECON-35`).
- Recurring income is the sum of those jobs' net wages, plus pension and child support scaled by
  transfer reliability. Unemployment benefit and savings never count as recurring income.
- The family is accepted only if recurring income covers its members' essentials, the home
  electricity allowance and property tax at the home's level.
- Acceptance takes those jobs from the budget and adds its transfer claims.
  A refusal changes nothing.

The offer prices a family on the average open wage of each level. Job choice then keeps the promise:
it holds each wage to the same essentials, so a family takes a job that carries it while one is open
([`ECON-23`](economy.md#agents-supply-labor)).

**Worker homes.** Ready homes claimed by workplace planning stay available only to families with
an adult. Families without workers use only unreserved ready homes, so they cannot take housing
promised to a new employer's staff.

**Arrival.** An accepted family claims its home at once and waits in the `admissions` queue
(`SIM-02-J`). The actions slot (slot 56) decides the whole batch; the queue creates the households
over the following hour, paced by a credit that starts at one whole admission, the first at slot 57
(the actions slot
itself is queue-free), and launches each
family's arrival carrier from the border to its home. The carrier waits at the border for a
departure slot paced from its creation (`SIM-02-E`). A family whose home left before its turn is
dropped; one whose border has lost its car road releases its home. The border arrival sweeps are kept
while the routing hierarchy, its metric and the graph's node roles are unchanged (`SIM-02-K`
part 5). Families still in the queue count
as pending arrivals. Its approved adult, elder and child composition travels with the carrier,
survives arrival reordering and save/load, and materializes when its car stops: its own car parked
in the home's catchment or the nearest free place beyond it, or the drop-off car that drives a
family without a car or without a place to the home ([Drop-off arrival](traffic.md#drop-off-arrival-park-34),
`PARK-34`), every member stepping out at the car's doors and walking in
([Family arrival](traffic.md#family-arrival-park-35), `PARK-35`). No family arrives on foot from
the border any more; a save holding one still walking forms its household when the carrier
reaches its home, the other members created inside. Either way the household forms once,
outside the hourly pass, touching no journaled book.
Pending adults count as labor supply in the next forecast; each hour recounts them from the carriers
still on their way. A materialized family leaves the count at once, so its
adults and transfer claims never count twice, as pending and as housed (`ECON-28`; before, a pass
between the arrival and the recount funded a four-worker entrant on five counted adults for three).

**A family whose home goes on its way in (`ECON-29`, the owner's rule of 2026-11-13).** When a
road, the player, redevelopment or an expired compatibility removes the home a carrier is still
travelling to (or waiting at its border for), the removal makes the family a household at once,
unhoused: the household an arrival creates at its home (`admit_immigrant_household`, its approved
composition, an immigrant's budget and stock) with no home and a new unhoused household's counters
(`HouseholdSystem::unhouse_arrival_carrier`, from `evacuate_referencing` or, for a removal that
does not evacuate, `evict_building_unhousing_arrivals`). It leaves the pending arrival count in
the same change, as a materialized family does; no journaled book of the hourly pass is touched
(removals run outside the pass). The carrier becomes its first member where it stands and the
family's other members are residents in no building at its position, as members displaced indoors
wait. From then on it is an ordinary unhoused household: no home is claimed for it at the
demolition; its hourly phase queues its rehousing and the `housing requests` queue gives it the
best home its reserves afford ([`economy.md`](economy.md#household-housing-affordability-relocation-and-eviction)),
or after `persistent_exit_*_unhoused_days` the exit rules take it ([Household removal](#household-removal)).
Its car is the one decided at its border, adopted by the household at its next parking
publication. Between the demolition and the rehousing its members do what unhoused residents do:
a walker on the road walks to its lane end and waits there off the lane buckets
([`traffic.md`](traffic.md#walkers-follow-their-routes-sidewalks-road-74), `TRAFFIC-37`), a driver
settles where its drive's recovery leaves it with its car off the map (`TRAFFIC-29`), a carrier
still at its border settles there, and a carrier already inside the removed home leaves it as an
unhoused occupant does; a family whose car has parked is already housed, so a removal during its
walk to the door evicts it as any household and its members wait where their walks stop; once rehoused the walker walks to the new home and the others enter it.
O(household size) per family, no scan; families of one demolition batch are made in ascending
agent order, so the household ids are deterministic. A save from before the fix holding such a
family (a carrier with a pending household and no home) loads it into the same state
(`unhouse_homeless_arrival_carriers`, its trip dropped); before, the loader dropped its size and
left a walker with no household.

The **empty-town bootstrap** offers the first home when the city has a border and no households.

## Household removal

`demand/system.rs::claim_household_exit` and `households/removal.rs`. Departure eligibility belongs to
each household (`HouseholdExitPolicy`). A household with a home may leave only while its
[happiness](happiness.md#what-unhappy-families-do) is under 20 (`CIV-03`). One without a home may leave
only if one of these holds:

- it has been unhoused for at least `persistent_exit_max_unhoused_days` (7); or
- it has been unhoused for at least `persistent_exit_destitute_unhoused_days` (2), its pantry is
  at most 0.25 days and its reserve is under 1 day.

Citywide crisis pressure plays no part. At its daily phase
an eligible household adds 0.25 (`persistent_exit_daily_fraction`) to the exit credit; each whole
unit of credit releases the household that completed it, at most 48 per calendar day. The
credit lapses at a calendar close when no household was eligible that day. Each claim is O(1)
(`SIM-02-G`). The `departures` queue (`SIM-02-J`) removes the released households in release
order, one a slot in slots 65–479 of each hour (slot 65 also serving slot 64's share), through the
existing lifecycle, after rechecking
the same policy against live state. The window is the one in which a swap-remove neither
restarts the census nor invalidates the published books
([`simulation.md`](simulation.md#request-queues)).

The next operational hour removes the released households in release order through the
existing lifecycle, after rechecking the same policy against live state, so a household that
recovered stays. Departures therefore follow the households' phases, not lowest reserve first.
Unused releases are never passed to other households. The city's mean happiness remembers those who
left for ten days.

## Private construction

`demand/building_actions.rs`, `spawn_need.rs`, `workforce.rs` and `supply.rs`.

### Residential

Homes are built to cover a concrete household need:

```text
missing_slots = unhoused households + incoming need + vacancy reserve
              − (vacant + in building + about to be freed homes of the first level)
incoming need  = arriving households whose adults staff the net open jobs (below),
                 at least 1 for an empty connected town
vacancy reserve = ceil(10% of households)
```

**Incoming need (`DEM-02-C`).** Admission charges every adult of an arriving family against the
open jobs, so one home per job overbuilt housing. The planner instead walks the applicant stream
admission examines this hour: offer `k` goes to the next first-level vacancy admission's cursor
reaches from position `seed` on, around the list, with household seed `seed + k`, where `seed = day × 24 + hour`. It runs each offer through a copy of
admission's income budget, skips the refused ones, and stops once the accepted families' adults
cover the net open jobs. The accepted offers are the incoming need. Homes do not limit the walk;
it is bounded by `max(16, 4 × arrivals)` offers, admission's own rule for the arrivals the jobs ask
for: the sum over the job levels of net open jobs over the share of arriving adults who may hold
one (`ECON-35`; with jobs without schooling only, the net open jobs). A level no arrival may hold
asks for none. Before any such home is
vacant, this pass's legal first-level home sites, in attachment order, stand in for the homes the offers would
reach (keyed by parcel ID). With no site either, a city whose residential land is full, the first-level
homes the zoning profiles hold stand in, in their selection order, offer `k` keyed by `seed + k`
(`UI-21`): the need stays while the player has yet to zone, and nothing is built for it, as there
is no site. Without a home asset the need is 0. The walk skips admission's border-route check. Cost:
O(offers walked × log V) per pass, with no allocation (`spawn_need.rs::incoming_household_need`,
`HouseholdAdmissionBudget::households_to_staff`).

**Homes for waiting families first (`ECON-52`).** The families that
[wait for a better home](#level-changes) are growth's demand for homes of levels 2 and 3. Per level,
level 3 first:

```text
need[L] = waiting[L] − free[L] − building[L], not below 0
```

While `need[L]` is above 0 the residential slot's scan reads the free lots once more with the
homes of level `L` their zoning profiles hold, by the same selection key, legality and site cache
(`collect_home_candidates_by_profile`). The slot takes such a site, in attachment order, when the
building's homes are at most `need[L]`, which falls by them (`select_waiting_home_spawns`): a new
building stands only for families that fill it, and a remainder smaller than the smallest building
on offer waits for more families. The zoning of the free land decides between houses, row houses
and blocks. The lots not taken go on to `missing_slots`, the first level's need, which is lowered by
the first-level homes the moving families are about to free
(`HomeLevelCounts::first_level_homes_freed`):

```text
freed = min(ordered this hour[2] + building[2] + free[2], waiting[2])
```

A family that moves from level 2 to level 3 frees no first-level home, and a home above the first
level counts in `missing_slots` only through `freed`. The
[workforce calendar](#workforce-calendar) counts the same homes. There is no pace of its own
beyond the queue's one start a minute. With no free lot nothing is built and the families wait.
Cost: the scan of the free lots once more for each level with a need, and O(U log U) for the `U`
sites found; nothing when no family lacks a home.

Legal home sites of the first level are selected in attachment order until their actual household capacity covers
the need. The remaining legal sites become optional homes. An optional home is built only if
workforce planning pairs it with a workplace that needs its future residents.

### Commercial and industrial

Every legal site is assessed as a proposed business. Stores stand on commercial land and factories on
industrial land; a car repair is a service store on industrial land
([the rule](economy.md#a-service-store-on-industrial-land-econ-85), `ECON-85`). Commercial categories are ranked by
unreserved recurring sales value, in currency rather than units. A proposal must pass every check
before any claim is committed:

1. **Customers.** The proposal needs unreserved recurring customers for its output. These are
   households' funded spending from the shared customer book, staffed business buyers' financed
   inputs, or executable exports at the outside bid. Output selected earlier in the pass is
   already reserved.
2. **Operating income.** Recurring sales must cover operating costs at the proposed door
   (`economy/operation.rs`): payroll, inputs at quoted local or import prices, utilities,
   property tax, and freight priced from that door's actual route. Working capital is checked
   separately from owner equity.
3. **Inputs.** The proposal's inputs are reserved from residual local supply in recipe order,
   with local-first sourcing.
4. **Workforce.** The calendar must find adults for 80 % of the supported workers by
   construction completion ([the opening rule](#workforce-calendar)).
   A store (`Store` or `ServiceStore`) that passes every other check but cannot get that much of
   its crew is assessed again with the crew the calendar can supply. It claims only that crew's
   share of its output from the customer book, so the remaining customers stay available to
   another store. Queued revalidation applies the same rule, so no extra queue state is saved
   (`DEM-02-C`). The retry costs one more probe of the same site.

   **A factory opens with one shift's crew (`ECON-44`).** The same retry holds for a factory, with
   a least crew: one shift's, `ceil(crew / shifts)` (`least_opening_crew`; machinery and steel 6,
   food processing 8). With fewer workers than that it does not open; with more, but under 80 % of
   its whole crew, it opens with the largest crew the calendar can house whole, makes their share of
   its output and receives its ordinary opening equity. Such a factory claims every worker left at
   its completion, and while it is queued or under construction every later pass reserves its whole
   crew before any new project: another opens only once standing, constructing or planned homes hold
   the first one's whole crew. In a growing town that can be the next hour, so its first factories
   open one an hour on part crews and all fill as the homes do. The hour's check of the queue lets
   one factory through with a part crew.

   **Workers before inputs, for a factory (`PERF-45`).** When the calendar holds fewer workers than
   that least crew, a factory whose customers ask for a crew the calendar cannot find 80 % of is
   refused as short of workers as soon as its crew is known, before a supplier is searched; with
   nobody left at all it is refused at once. It would be refused in any case, so the plan is the
   same; only the diagnostics change, which count such a lot as short of workers where its customers
   or its income failed before. A store is always priced: the reason of its refusal chooses the lots
   of the contest rounds.

If the preferred asset fails, other legal assets on the same lot are tried, for example a smaller
factory or another service category. Cheat mode bypasses these economic checks but keeps site and
asset legality.

### Store sizes (`ECON-32`)

A pack may have stores of more than one size for one good: the grocery and the kiosk both sell
household supplies. The store sizes are the `store` profiles with a legal level-one asset in the
pass, grouped by the good they sell; a good with one size (every pack without a kiosk) changes
nothing here (its fill counts only beside another store that is not sold out and in the
[contest rounds](#contest-rounds-econ-36), `ECON-70`, `ECON-75`, `ECON-49`).
With several sizes, one comparison runs before a store's proof:

- A size is **filled** when the unmet demand for its good is at least `STORE_FILL_SHARE` (0.5) of
  its daily volume: 100 kg for the grocery, 12.5 kg for the kiosk. The unmet demand for this test
  leaves out the capacity of smaller stores: kiosks do not count as supply when the city judges a
  grocery, so kiosks cannot keep a grocery from ever opening.
- A store is refused, as a store without customers is, when a larger size of its good is filled:
  the demand waits for a grocery's lot, and a free small lot alone never builds a kiosk then.
- Any size opens only when it is filled itself: below half a kiosk's volume (12.5 kg) neither
  opens.
- On a lot both fit, the larger store is preferred: one rank in the asset key, after the good's
  priority and before the seeded hash. Every asset that is not a smaller store has rank 0, so a
  pack without a second store size selects exactly as before.

So a small town gets kiosks first, while its unmet supplies stay under 100 kg; once the demand
without the kiosks reaches 100 kg a grocery opens, and kiosks open again only while the grocery
case is below 100 kg and some demand is left beyond the kiosks: at most four kiosks (4 × 25 kg)
before a grocery is filled, however large the city grows. Kiosks beside a grocery keep the
customers they claim first in the census (stores claim in building order); one that loses them
closes through the ordinary failure and removal rules. No other rule, state or saved data was
added.

The gas station (`fuel_station_small`, `ECON-48`) is a third size for household supplies, 45 kg a
day, filled at 22.5 kg. Its profile exists; the shipped pack's asset line, which puts the station
where the kiosk stands, follows at the pack step. The kiosk and `grocery_kiosk` stay for the
tests.

**Measured (2026-11-22, release test binary of branch `kiosk`).** The packs shipped no kiosk, so
the measurements added a synthetic one-cell kiosk to the test building pack (`METRUM_TEST_KIOSK=1`,
`nodes/sim/core/populated_city/kiosk_mix.rs`); without it the `SIM-02` envelope and determinism
records equal `dev`'s. Since `TOOLS-57` TP3 the benchmark cities' frozen stock holds Kuopio's
`kiosk_1`, and the synthetic kiosk and its switch are retired.

- The starter town grown by demand over 150 days (`starter_town_store_mix`): without the kiosk
  one grocery opens on day 3 and serves the town (159 residents); with it three kiosks open
  first on day 3 (about 110 residents), the grocery is proposed the same day, once the demand
  counted without the kiosks fills half of it, and opens on day 4; the kiosks' share of supply sales falls from 92 % on
  day 4 to 17 % on day 10 and 0 by day 60: they close one by one through the ordinary failure
  rules (the last on day 76), and none opens again. The town ends as without kiosks (one
  grocery, 168 residents).
- The 10,000 populated city (`kiosk_mix`, four days after its build): the fixture fills every
  lot with its preferred asset without economic proofs, so the one-cell lots that the kiosk's
  footprint adds to the painted rows (leftover single cells) all get kiosks: 363 kiosks beside
  301 groceries (290 without the kiosk), selling 14-17 % of household supplies; no store of
  either kind is built in those days. This measures the fixture's fill, not the rule.
- The 30,000 populated city, the same way: 945 kiosks beside 877 groceries (877 without),
  selling 13.5-16 % of household supplies. Their 2,072 extra jobs leave the fixed housing no
  spare homes (793 jobs unfilled), so the groceries run short-staffed (2,065 workers against
  2,329) and household supply sales fall from 777,000 to 638,000 a day: a fixture effect of
  building every leftover cell without proofs, which the planner would not do.

**The prepared test cities apply the rule** (follow-up, 2026-11-24). The populated cities
(10,000, 30,000 and fiscal stress, `PopulatedCity::build`) fill every lot with its preferred
asset before any household lives there, so at placement the setup has no census and no unmet
demand; what it has is the population it will admit, `residents`. Its stand-in for the demand is
that population times the households' consumption rates (the planner's own
`demand_sink_rates_by_resource`; household supplies 1 kg a resident a day; since `ECON-67`
only of what every home buys, as the setup knows no home levels), with no business input need. Each fill round keeps the stores of the largest size of their good and counts them
first, as the fixture always placed them (no proof, so a pack with one store per good fills as
before); then each smaller size in turn, a store kept only where `StoreSizes::defers`, the
live rule, lets it open against that demand less the stores counted so far
(`StoreSizes::retain_filled_spawns`, `retain_setup_store_spawns`). A refused lot stays empty,
as the planner would leave a lot only a refused kiosk fits. The street-grid cities without
admission (`zoned_city`) pass 0 residents and place no smaller store. With one store size per
good the rule returns before touching the round, so without a kiosk asset the cities are the
ones `dev` built: the `SIM-02` envelope and determinism records equal `dev` `59c8b0494`'s.
Measured with the synthetic kiosk (release `$TEST_BINARY`, `kiosk_mix`, four days after the
build; against the same binary without the kiosk asset):

- 10,000: 301 groceries (290 without the kiosk; the kiosk's footprint cuts the rows into other
  lots) and no kiosk (363 before the rule), the one-cell lots only a kiosk fits left empty
  (8,169 buildings with or without the kiosk asset); grocery workers
  855 (858), every funded job filled (`net_open_jobs` 0 both), household supply sales on the
  fourth day 284,000 (292,000) and 283,000 (281,000) on the third.
- 30,000: 877 groceries (877) and no kiosk (945 before), grocery workers 2,349 (2,330), every
  funded job filled (before the rule: 792 open, groceries short-staffed at 2,056), sales on the
  fourth day 788,000 (773,000; 636,000 before the rule).
- The one-cell row filled for 90 residents (`one_cell_lots_take_kiosks`): 4 kiosks, as the rule
  allows below a grocery's fill.

The fill costs one asset scan and one count of the city's stores per round when a good has
several sizes (setup only); a pack with one size per good pays the asset scan.

Cost: the city's stores by profile are counted in one parallel pass over the buildings per
commercial, industrial and actions planning slot, and only when a good has more than one store
size (`StoreSizes::count_stores`, O(B/p) plus the active queue); each store proof adds O(sizes).
There is no scan per need. The actions slot has no spawn assets and repeats no size choice.

### Contest rounds (`ECON-36`)

Today's proof offers a new store only budget no store holds. Since `ECON-22` the census's last
claim pass has no cap, so a district far from every store had stores of its own only when the
city's whole capacity fell below its whole demand. A store lot today's proof refuses is therefore
proven again in the census's own rounds: in round `a` (ring caps 0, 1, 2, 4, ... as in `ECON-22`
part R) the store's quote is the free budget of the round's rings, then the budget the census
first handed out in a **later** round than `a` ([economy](economy.md), contest rounds). That is
what a store on the lot would have taken before its present claimer in the next census. The store
must also pay its plan at the census's own claim gate at the dearest receiving hour plus one
worker's daily wage ([economy](economy.md), the gate rule), so a census that quotes it a little less
than the proof still funds it by day and by night. "Served from far" is not a distance: from a lot, a household is served from
far when a store there would reach it in an earlier round than its claimer did. A household with no
such lot keeps its far store and still shops.

- **Commercial slot.** Phase 1 is today's loop, with the fill bar beside another store
  (`ECON-70`, below). A lot it refuses for customers or
  operating income (a size deferral included) is kept. Phase 2: for each round `a` below the
  census's pass count, for each kept lot in candidate order (rounds outside, lots inside, so the
  lot that funds from the smallest ring opens): skip when no component of the door of any of the
  lot's store assets holds a class above `a` for its good (the class masks, O(log components));
  else the lot's store assets in the selection order, the goods with unmet demand ranked by the snapshot's
  whole consumer demand in currency (supplies before pharmacy before barber), the largest size of each
  good only. The quote must fill `STORE_FILL_SHARE` (0.5) of the store's full-crew daily volume,
  read from its output port, whatever its kind and however many sizes its good has (`ECON-49`,
  below); a lower quote is refused before the operating proof; then today's proof, the crew retry
  included, with the gate rule, and today's commit. An office (`ECON-41`) is never a contest store:
  it holds no household budget. A lot that opens, or is refused for workforce, leaves the rounds.
  The slot's selection is phase 1's, then phase 2's by (round, candidate order). Cheat mode skips
  phase 2 as it skips the proofs.
- **Planned, queued and constructing stores** are proven again in the contest rounds first: the
  hour's planned store spawns in each later slot's replay, and every pass's queued and constructing
  stores in queue order: rounds 0, 1, ... until one funds it, then, when none does or its workers
  are short, today's proof (no fill share: the store was judged when it was selected). No queue
  state is saved: the queue order is the commit order, so a project meets the book it was proven
  on, after a reload as before it. A queued or constructing service store on industrial land is one of
  them (`ECON-85`); on a free lot it is proven by today's proof alone, so it takes no held customer.
- **Not changed:** the order of today's proof (the first free store lot in attachment order takes
  new unreserved demand), replacements, business buyers and every other kind; without commercial
  land near a far district nothing is proposed there.

**Why the rounds come before today's proof (2026-12-23).** The next census claims a store's
households in those rounds, so the first round that funds the store gives the book what that census
will, in units and in crew. Until then today's proof came first, and it passes on any small free
budget. In the starter town, with supplies at 27, the second grocery opened in hour 38 in round 0
on 137.6 units; while it was built the growing town's free budget alone funded it, on 17.8 units
and 2 workers (56.0 and 5 at the end), and the book offered the rest, 124.4 units, to the lot beside
it, which opened a third grocery in hour 40. The census of hour 47 gave the second grocery 150.8
units and 12 workers, and the third had no customer from hour 49 on, never a worker, and was
bankrupt on day 709. With the rounds first the book holds 149.0 units and 12 workers for the second
in its last hours of construction, and no third opens
(`a_store_under_construction_holds_what_the_next_census_gives_it`).

**Why every contest store fills half its volume (`ECON-49`).** A service store has no freight and
earns its wages from few customers, and a good with one store size had no fill bar here: a lot
opened a pharmacy on any contested quote that paid one worker and one wage more, about 12 of its
120 units a day, the health need of some 75 residents. Every 512 m chunk with a free shop lot would
so get its own one-worker pharmacy and barber. With the bar a contest pharmacy needs 60 units a day
(375 residents in the round's rings) and a barber 40 (400 residents); a smaller far district opens
its grocery (100 kg, 100 residents) and is served by the farther pharmacy and barber, which costs
it nothing: a service sale makes no trip. The scenes (`contest_cases.rs`): a far district of 80
homes opens its grocery alone; one of 564 residents (47 row houses) opens two groceries, one
pharmacy on 66 units with a crew of 4 and one barber on 41 with a crew of 3, all four standing as
such seven days later. Without the bar the same district opened two groceries, no pharmacy and two
barbers, one of them without a funded job after two days.

**Why today's proof has the bar beside another store (`ECON-70`, 2026-12-24).** A store in the
pipeline holds only what the first round that funds it quotes, and the next census may give it all
the rest: while better homes filled in a day, a restaurant under construction held 8.1 of the 13.2
units a day needed, today's proof opened a second one on what was left, and that one never had a
customer. A new store of a good that already has one (standing and not deserted, under
construction, queued or planned this pass) must therefore fill `STORE_FILL_SHARE` of its full-crew
volume in today's proof too; else its lot goes on to the contest rounds. A good's first store, a
planned, queued or constructing store proven again and an office are not judged. Smaller stores of the
good do not count as one that stands: they hold a grocery's customers and, by the
[size rule](#store-sizes-econ-32), open no more once its case is filled. If they counted, neither
would open: a town of 128 residents stayed with three kiosks, no grocery and 25 households out of
stock. The test reads the pass's capacity of the good and the stores counted by size: O(sizes) a
proof, no scan and no state.

**A sold-out good has no fill bar and waits for no workers (`ECON-75`, 2026-12-25).** Two groceries at
full crew sold 400 units a day while the producer town ate up to 433; the unmet 33 never filled
half of a third, and once the shelves were empty households with money had no food. A good is **sold
out** when every store of it that counts as beside (its size or larger) has its whole crew hired
and funded by the census and holds less than one day of that crew's sales on its shelf, and none
is under construction, queued or planned. Then neither today's proof nor a contest round asks for
`STORE_FILL_SHARE`; the store must still have customers and pay by its own quote (in a contest
round by the gate rule too), and the lot and the [size rule](#store-sizes-econ-32)
hold: beside kiosks, a demand too small for a grocery still opens a kiosk by today's proof. The
first new store in the pipeline brings the bar back, and so does one shelf that fills again, so one
store opens at a time. A service keeps no goods, so it has no shelf to empty and keeps its bar.

Such a store also claims no crew from the [workforce calendar](#workforce-calendar). There the open
posts of standing workplaces come first, and in a town that ages they exceed the jobless adults for
good, so a store with customers that paid its costs was refused for workers at every hour while
households with money had no food. The claim held it back for posts it would win anyway: jobless
adults take a job that serves households first, and employed adults of firms move to one
([job choice](economy.md#agents-supply-labor)). The claim is left out where the store is selected,
where a later slot proves it again, and at its permit. The permit judges the good on the standing stores
alone, before the queue is counted: the store's own queue entry would end the state it was selected
in. Any other store claims its crew as before, a good's first one included.

Built on a branch, not landed. Measured without its part on the workers, over a year of the ageing
producer town: household-days without food fall from 252 to 0; a third grocery opens on day 53, but
the census fills the two standing stores to 200 units first and leaves the new one the overflow, 14
units a day on average and none on 130 of its 314 days. With the kiosk in the town's stock, four
kiosks and one grocery were sold out from day 18: the second grocery opens on day 59 instead of day
192, sells 92 units a day, and household-days without food fall from 6,534 to 1,751; before that its
lot was refused on most days for want of free workers. The starter town's two years did not change
then.

With the job rule `ECON-76` beside it that build fed the producer town but not a town whose better
homes fill in a week: 1,223 homes stood without food at the close of days 10 to 66 and 1,612 on days
67 to 126, because its second fuel station was refused for 2 workers on day 7 and every grocery
after it. Without the claim the same town has 1 and 0; the producer town's year keeps 0
household-days without food, its third grocery opens on day 33, and the starter town's two years
pass. In the two towns that report crews by day, the five stores opened so had a worker 5 and 10
days later. The overflow stays: the producer town's third grocery sells 18 units a day and stood
without a worker on 85 of its 334 days, and the fifth store of the other town has no customer once
the town shrinks (days 65 to 126).

The state is the whole city's: one grocery anywhere with a day's sales on its shelf, or short of its
crew, ends it, so the rule is mostly a town's. The 10,000 city has no free commercial lot and 90
groceries, of which 16 have no funded job; it opens no store and keeps every day record and claim
count. With every second grocery bulldozed at the start it opened 23 groceries one after another on
days 7 to 20, none of which the calendar could staff; each had 14 or 15 of its 15 workers 5 days later. On day
27, 53 of its 6,542 homes stood without food instead of 2,091 with the claim, no firm lost its last
worker to them and none went bankrupt; 141 of their 416 hires left a firm.

The test reads each store once in the pass over the buildings that every planning slot already
makes for the free homes (`WorkforceReservations::scan_free_places`), live and not from the
rolling snapshot, whose buffers are saved: O(1) more a store, two volumes a good, O(goods) a
proof, no scan and no saved state.

The prepared populated cities are not changed: they have no free commercial lot. Their generator
places a store on every lot without a proof (272 pharmacies at 10,000 residents), and the census's
first claim pass gives each chunk's households to its first store in building order, so one
pharmacy is funded in each chunk that holds one: 40 at 10,000 and 120 at 30,000, for a need of 13
and 40 full ones. That count is an effect of the fixture and stays.

Cost per commercial slot: O(passes × kept lots × store assets) mask checks, the fill bar one
comparison a proof; a round that scans
walks only the rings inside its cap (the caps double, so a lot's rounds together walk at most
about three times the uncapped walk today's proof makes) and visits contested households only
until the output is covered, each O(1) plus a claim's reach test; no allocation in the visits.
A store in the pipeline costs up to one contest proof a census pass before today's proof, in every
pass until it stands, O(passes) proofs a store.
The 10,000 and 30,000 populated cities have no free commercial lot, so no lot reaches a round.

### Workforce calendar

`WorkforceReservations` is rebuilt each pass, without per-project allocation. It offers
**unemployed adults now**, plus the **adults of homes that will be ready by a given completion
hour**:

- ready vacancies;
- homes under construction or queued;
- newly selected and optional homes;
- homes of displaced residents who meet the relocation reserve thresholds.

Claims are made in this order:
1. Incumbent workplaces claim first, including their unmet hiring after completion.
2. Constructing and queued projects claim next.
3. New proposals claim last. A store of a sold-out good claims nobody, as a proposal and in the
   queue ([contest rounds](#contest-rounds-econ-36), `ECON-75`); once built it is an incumbent.

A claim is a crew, its jobs by [level](economy.md#job-levels-econ-35) (`ECON-35`). **A new private
workplace opens when adults who may hold them are found for at least 80 % of its jobs**, rounded up
and counted over the whole crew (`OPENING_CREW_PERCENT`, round AE-M2, 2026-12-25; the whole crew
before): 4 of 5, 12 of 15, 20 of 24; a crew under five needs everybody. The claim takes the adults
it finds, up to the whole crew, and never one twice. The jobs it finds nobody for are open jobs. The
project is planned, financed and built for its whole crew, and from the next pass on it reserves all
of its jobs before any new proposal: from the adults there by its completion, then from later homes,
optional ones among them, which are built for it. So no second workplace is planned on the same
people. Once it stands they are open jobs like any other: the housing need and admission count them,
and families come for them. Nothing about it is saved. One rule holds for every shop, factory and
office. Three claims stay whole: a part crew (it is by its definition the largest that can be
filled), the jobs an upgrade or another level change adds to a running workplace, and the crews of the
test cities' setup. Public buildings are the player's and claim nothing before they are placed.

Within a claim, higher jobs draw on higher-schooled adults; secondary jobs from secondary ones,
then spare higher ones; jobs without schooling from anyone. The homes' adults stand in a sum tree
over the hours, by schooling; the latest hour before the deadline is drawn on first and in it the
lowest schooling first. At most eight takes a claim, each O(log hours) per hour drawn on. A part
crew is the largest whose jobs, split by level, all fit (O(log crew)). Store labor counts as jobs
without schooling: which stores will sell to a shopper is not known.

A future place supplies the adults of its applicant (`households::applicant_offer`), keyed by
the home's stable applicant seed and by place ordinal: a demand home's parcel ID, which its
proposal is counted with, its queue entry keeps and it keeps once placed (`DEM-03`), or a city
counter's value for a building placed outside the queue; an elder applicant supplies none
(`DEM-02-C`). Admission offers each vacancy that family first
([offers](#household-admission), `ECON-28`). Arrivals also shop: each
hour's arrival adults are reduced by `ceil(members × store labor per resident)`. Store labor per
resident is the authored consumption rate of each resource households buy from stores, times the
workers per daily unit of the largest store selling it (`ECON-32`;
`workforce::resident_store_labor`).
A home above the first level is offered to no arrival, so ready, in building or queued it supplies
no arriving worker (`ECON-52`); unhoused residents still claim it by its level's test.
The first-level homes about to be [freed](#residential) supply one worker each, at an hour of their
own after every deadline, since the better home must be finished and its family reviewed first.
They meet jobs that stay open that long, so no home is ordered for those; a new workplace, with its
deadline 8 or 12 hours away, is promised none of them and still has its own homes built.
Individual future homes take whole store workers from a running total in matching order. Ready places are also counted
by those adults.

**Unfunded shoppers (`ECON-28`).** Admission takes a family off the free places, and its adults
count as available at once, but its shopping reaches the stores' funded jobs only once a census
counts its adults' wages. Until then the calendar keeps charging its store labor: the store jobs
`ceil(unfunded shoppers × store labor per resident)` join the incumbents' open jobs at hour 0 and
claim workers first. The unfunded shoppers (`snapshot::unfunded_shoppers`) are:

- the members of pending arrivals (queued and on their way);
- the members of the households after the published census's copy, the families that arrived
  since; and
- the residents the published census records as unfunded among its copy's housed families with
  an adult whose wage it does not count: one without a job, or all of them while the family has
  counted no wage since a hire (its members and employed adults change at once, its wages at
  its hourly phase). Each counts `members - min(members, budget / basket)` from the census's
  own consumer budget walk (`customers::ConsumerBudgets`, `hiring::UnfundedShoppers`). The budget
  counts the unemployment benefit the walk pays (`ECON-25`) and savings that fill it up for a
  week (`ECON-73`), so a jobless adult's family is charged only for the part of its basket
  neither reaches.

The census, not a household flag, decides when a family is funded, so no state is saved: the
record is derived with every census, including the one a load recomputes. Without per-family
state a census cannot tell an admitted family it copied before its adults found work from an
established family whose adult lost a job, so both are charged; either's shopping needs store
workers once a project employs that adult. A fully employed family whose wages fall short of its
basket is not charged: no hire would fund it. The cost is O(1) per household in the census's
existing budget walk and O(households after the copy) per snapshot, one or two hours of
arrivals: no household leaves between a census's publication and the hour's planning slots. A
departure in the hour's removal window can move such a family below the copy's count, leaving it
uncharged for the construction epochs after it until the next publication. The charge is rounded
up to whole workers in each pass on its own, apart from the arrivals' running total and blind to
the incumbent stores' rounding slack, so a few unfunded shoppers cost a whole worker: in the
producer town the founding burst's 16 pending members (1.41 store workers) were charged 2 on
day 2, a 4-worker entrant waited, and the town settles at 73 households where it reaches 82
without the charge, every funded job staffed either way (round `E3`; a planning conservatism,
open for the user).

The snapshot reads a store's funded jobs with the activity floor its census implies, as the
store's next hourly phase will cache it (`commercial_activity_floor` of the copied
`funded_activity`), not the cached floor: hiring reads the funded jobs at once, so a pass between
a census and the store's phase no longer misses the job the census just funded (`ECON-28`).
A store's [refill crew](economy.md#funding-census-econ-17) (`ECON-24`) is one of those funded
jobs: it follows the store's sales, so the snapshot reads it in the store's active crew
(`sales_store_crew`) and a new store's plan counts it, and the calendar charges it like any other
job. It never opens with the shelf, so no job appears that the calendar did not see.
"Unreserved ready homes", which non-worker arrivals may use, are the places left after claimed
workers fill single-adult places first. That keeps as many homes reserved as the claims could
need. A residential downgrade removes places above the first level alone, none of them the
calendar's. Counting adults costs O(free places) in a parallel
pass over the buildings, which a planning slot runs beside its site preparation (`SIM-02-K`), and
O(1) per claim.

Projects cannot share workers or count homes that finish too late. Immediate level changes may
claim only unemployed adults and already-ready homes.

### Construction queue and execution

Accepted new construction is appended to a minute queue (one start per minute). Queued projects
keep their claims and their prepared door.

Prepared supplier/buyer variants are rows owned by a live building or an available parcel.
Between passes only the owners named by the allocator's building log and zoning's occupancy log
are regenerated; other rows move unchanged, and parcel rows are renumbered when the building
count changes. Registry, zoning-overlay, parcel-layout, lane and CCH changes regenerate every row.
Regenerated rows still reuse entrance geometry only when exact door coordinates, frontage
edge/side, lane revision and CCH generation match. Rows keep the full rebuild's owner/key order,
so candidate order, financing and job-lock expiry are unchanged. Each census's book is merged
and laid out again in four parts in minute 59 of the hour before the one it serves (the pass rows
and the supplier rows' factory at slot 936, the supplier layout at 944, the buyer rows at 953, and
at 957 the business book's finance masks, which the census's financing publication marks for
every buyer, so the residential slot's first business claim refreshes only buyers changed since;
a second half that runs later refreshes them itself), once the
census is done and while the zone index is current, so the residential slot finds its rows
current unless a building or occupancy changed in that last minute. A lending of the same book keeps the live operation and
site rows of the previous one and derives again only the rows of buildings changed or appended
since and those the previous pass overwrote (`SIM-02-K` part 5).

Each planning slot plans directly on the live customer, business and input books of the census
published at the hour's first slot. A later slot first offers the residential slot's homes to
its workforce calendar again and re-proves the earlier slots' business spawns and upgrades in
the single pass's order; one whose re-proof fails is dropped from the hour plan. A slot whose
published books no longer fit the live city plans nothing for its zone and is counted; a
skipped actions slot queues the hour's spawns with voided permits and drops the business level
changes. It opens one first-touch transaction per book, nests each proposal's
ordinary proof inside it, and restores every changed row, link, port mapping and bucket entry when
it closes. Temporary project owners and appended rows are truncated. Buildings appended since the
census's copy join the lent business book as buyers: their input ports are laid out after the
census's live ports and the live port index is rebuilt with them for the pass; the census's own
index returns with the rollback. There is no planner census: under the slot clock the published
census is current (test builds assert it, and `planner_censuses` counts any pass that would not
be). Test builds compare full book fingerprints after every slot: every field a book's `Debug`
prints, in order, hashed from its contents with floats by their bits (`ExactHash`, `CODE-21`).

After the actions slot queues the hour's spawns, it opens one construction epoch on the same
published books, under the same journal: the planner's snapshot (rolling front, live workforce,
queue capacity) and a replay of every constructing building and queued project in queue order,
counting queued homes' applicants as the planner does. A building the census did not see operating
still counts as under construction. Each queued commercial or industrial spawn gets a permit when
its proof funds and staffs it: a digest of its door, with its profile and level. Permits are saved
with the queue. The hour's business level changes are proved in the same epoch and queued with a
permit (their building's asset, level, profile and door); the `level changes` queue applies them
from slot 65, whose share includes slot 64's, a game minute after the actions slot's setup, while
the
building still matches, and the hour's
clearances wait for the `building removals` queue (`SIM-02-J`).

At its start minute a business spawn places and spends its owner equity only with a permit for
its current door, profile and level; otherwise it is rejected and its queue entry retires.
Nothing is proved at the start, and a missing permit always rejects. A home the actions slot
counted that fails to place voids the queue's granted business permits; those spawns wait, in
queue order, until the next hour's actions slot proves them again. Queued homes' applicants are seeded
by their parcel id, the seed their proposal was counted with, which each keeps once placed
(`Building::applicant_seed`, `DEM-03`); buildings placed outside the queue take a city counter's
next value, so the proposing pass, planning and the permits count what a home draws once
placed. Residential spawns need no permit. Construction itself is owned by
[`economy.md`](economy.md#private-construction).

## Level changes

`demand/viability.rs` and `demand/execution/level_change.rs`. Upgrades and downgrades are instant
replacements by the asset one level up or down. Planned at the hour's slots, they are applied by
the `level changes` queue (quota 8, slots 65–959 but the census book's preparation slots 936, 944
and 953, each skipped share
served in the next slot) under a permit (`SIM-02-J`); a change whose
building no longer has the asset, level, profile or (for a business) door it was proved for is
rejected. A change whose lot is in use, a vehicle standing in, booked into or holding a car place
or a dock of the building (`ParkingSystem::lot_in_use`, O(its places and docks); `BUILD-09`), is
dropped and counted (`lot_in_use` in the hour's `level_change_requests_hour` line), and a later
hour's plan asks again, so an upgrade tows no car of its own lot. It gives its pacing credit back,
so the homes behind it in the order are not held up. Level is a wealth tier; a target may hold more
households or workers but need not. The target comes from the asset registry
(`BuildingAllocator::{upgrade,downgrade}_target`):

- **Upgrade family set** (`asset_set`): the family member at the next level, and nothing else.
- **No family:** one zoned-private asset without a family with the same zone type, density and
  lot footprint at the next level. A stable hash of parcel, generation and zoning profile picks
  among several, so planning, supply projection and execution agree, and the choice survives
  level changes and save/load.

A target must also:
- fit the same lot;
- hold the current occupants and workers;
- bind a valid economy profile.

Neither path checks a zoning profile's `required_asset_tags`; no shipped profile requires tags.
When the current or target asset authors a yard hedge or planting, the replacement clears the old
yard and lays the target's (same parcel and generation key).
The replacement appears immediately at its support height. Households and workers stay in place.

Candidates must pass the economic viability gates in
[`economy.md`](economy.md#level-change-viability). Selection then works as follows:

- **Business replacements** prove the target operation inside one transaction. This covers its
  own income and working capital, released and re-reserved customers and inputs, extra workers,
  and the knock-on financing of affected buyers and suppliers. A rejected proof restores
  everything.
- **Residential downgrades** run after all growth claims. They may retire only ready homes left
  after workplace claims, the 10% vacancy reserve and homes for unhoused households. A home
  building does not fall while a family waits for a home of its level (`ECON-52`): a new one stands
  empty until the waiting families' reviews, up to a day.
- **Conflicts:** when one building offers both directions, a selected upgrade wins the pass.
- **Cheat mode** disables downgrades.

**Happy enough to rise (`CIV-09`).** Beside the tests of money and occupancy, a home building rises to
level 2 only while the mean [happiness](happiness.md) of its families is at least 40, to level 3 at
least 50 (`home_rises_from` in `[runtime_tuning.happiness]`). The test compares the sum of their scores
with the limit times the families, in whole numbers; a family without a day of its own yet has its
starting 50, and the limit does not concern an empty building. It lowers no level and concerns no business. It holds no
family back either: the moves and the `waiting` count below do not read it, so a family in a building held
back still moves to a better home. The sum is folded with the reserve days of the same families in the
demand snapshot: O(1) more a family and a test, no pass and no allocation of its own.

**Families waiting for a better home (`ECON-52`).** A shared home building rises only when every
family in it passes the next level's test, so a family that passes waits in it, for a new building
of that level that [growth builds for it](#residential). It moves at its daily housing review, to
the nearest vacant home of the highest level it passes; the poorer families stay, and the freed
homes are the next arrivals'. The family of a one-home building does not move up: its house
[rises in place](#level-changes), so the new homes go to the families they were built for, and
where the house has no model of the next level (a farm) the family stays at its level. The review
and the `waiting` count below ask one condition (`BuildingAllocator::families_move_up_from`). A
family that has lost its home or failed its stay test takes a home as before. Nobody leaves a home without a better
one, and no building is emptied or replaced by the rule. The
hourly snapshot counts, for levels 2 and 3 (`HomeLevelCounts`):

- `waiting`: housed households whose building is one level lower, has more than one home, and which
  may take a home of the level by the housing review's own test (`HomeLevelTerms::qualifies`,
  reserves and [income](economy.md#income-test-for-a-home-level-econ-40)). A family counts once, for
  the level just above its home's;
- `free`: vacant homes of ready buildings of the level;
- `building`: homes of the level under construction or queued, an entry counted once until the
  queue consumes it.

They are folded in the rolling snapshot's household and building chunks and in the construction
epoch's whole-city fold: O(1) more per household and per building, no pass of their own and no
allocation. The sweep reuses the reserve days it folds for the home; the whole-city fold reads
them only for a family that passes the income half. Growth
and the residential downgrades read them. The
`building action diagnostics` line of the residential slot ends with them:
`homes_l2l3 waiting=[2, 3] free=[2, 3] building=[2, 3]`, level 2 first.
The city panel's residential entry shows the player the same `waiting` counts by level, with the
advice to zone residential land, and nothing while no family waits (`demand/display.rs`).

## Failed-site clearance

A private site becomes clearable only when its business is deserted (see
[Building Bankruptcy](economy.md#building-bankruptcy)) and it has no occupants and no workers.
Healthy empty buildings are never cleared for being empty.

Clearance is paced at half of the eligible sites per day, in deterministic attachment order, and
is independent of any market signal. Recovery demolition evacuates remaining occupants through the
street handoff before removing the building. A cleared site can host a new business; the bankrupt
company and its cash do not return. Planned clearances are removed by the `building removals`
queue in slots 64–479 of the hour, after checking the site may still be cleared (`SIM-02-J`); the
zone index and entrance cache are repaired once after a slot of clearances.

Deserted buildings render through a parallel gray MultiMesh (`nodes/sim/render/buildings.rs`,
`buildings.gd`). They block their parcel, are excluded from all economic flows and demand
capacity, and are ineligible for level changes.

## Growth diagnostics

`demand/diagnostics.rs` and `demand/display.rs`. Each hourly pass records, per use:
- spawn candidates and free lots, lots missing an eligible asset, and unusable lots;
- selected, queued and constructing projects;
- homes needed, and the homes, shops or jobs the city lacks for the bars;
- rejections for customers, operating income and workforce;
- level-change and clearance candidates, credits and selections.

Admission records vacancies, live funded jobs, income rejections and worker-housing deferrals.
The growth HUD presents these recorded decisions in O(1); it never reruns economic checks.
Each use has a bar from 0 to 1 (`display.rs`, `UI-21`): what the city lacks, less what is queued or
being built, over a tenth of what it has, capped at 1. The bars stand when no land is free, and nothing
is planned by them. The figure beside the projects is the lack, rounded up.

| Bar | Lack | Tenth of | At least |
| --- | --- | --- | --- |
| Residential (`housing_needed`) | unhoused + incoming − (vacant + in building + about to be freed) first-level homes: the planner's need without its vacancy reserve | ready homes | 10 homes |
| Commercial (`shops_needed`) | for each good households buy, the daily demand growth plans new stores by, which no standing, constructing or queued store serves, over the volume of the store that would open for it, summed | open shops, offices left out | 1 shop |
| Industrial (`jobs_needed`) | adults without a job that no open funded job and no crew of a private workplace queued or being built can take | funded jobs | 10 jobs |

- Shops: the store is the largest size the lack fills to `STORE_FILL_SHARE`, chosen as the planner
  chooses a size (`StoreSizes::shops_lacking`, O(goods × sizes)). A lack that fills no store counts
  nothing beside another store of the good. While none sells it, standing, in building or queued
  (`ECON-70`), it counts as its share of the smallest store, so a small town's missing first pharmacy
  shows. The demand is what residents can pay for a day, without the refill of their pantries, read
  before the hour's own selections.
- Jobs: each adult takes the highest job it may hold, as in the snapshot's matching, so an open higher
  job serves no adult without schooling (`WorkforceReservations::jobs_lacking`, O(hours)). Adults of
  unhoused families count for the homes bar only.
- The shop missed most (`wanted_shop`, `UI-25`): of the goods whose lack fills a store to
  `STORE_FILL_SHARE`, the one that fills the most stores. The phone alone reads it, while no free lot can
  take a shop; nothing is planned by it.
- The open shops are counted in the slot's one pass over the buildings.

**Landing record of the bars (`UI-21`, 2026-12-25/26).** Unprofiled release builds, the same boot,
the frozen Kuopio city of 30,000 residents; the control is the schools' landing (`ECON-78`).

| Row | Control | Bars |
| --- | --- | --- |
| 30k 1x, worst unpreempted frame (limit 8 ms) | 7.27 ms | 7.44 and 7.21 ms |
| 30k 1x, mean | 0.959 ms | 0.953 ms |
| 30k 32x, worst unpreempted frame (limit 8 ms) | 12.23 and 16.90 ms | 16.51 and 16.49 ms, missed (`PERF-48`) |
| 30k 32x, mean | 3.821 ms | 3.811 ms |
| K22 30k, click to acknowledgement | not timed | 8.85 ms |
| Economy contract | not timed | passed |

The runner calls the 32x worst frames 13 % worse against a tolerance of 12 %; the control's own two
passes lie 4.7 ms apart and hold the slowest of the four. The recorded growth days are the same on
all 56 days, and the full gate passed with only the stale tree impostor test left out (`VEG-43`).

Debug filters `economy` and `spawn` log the per-pass details.

## Saved state

The save stores:
- `households_to_admit_today` and `households_to_remove_today` (departures released today);
- the household exit credit and whether any household was eligible to leave today;
- the households that left unhappy or homeless on each of the last ten days, and the sum of scores and
  count of unhappy families in both snapshot buffers (`CIV-03`), and there the sum of scores of each home
  building (save format 157, `CIV-09`);
- the households released to leave (the `departures` queue) and queued for a housing review, in
  order, by handle (`household_requests`);
- the level changes (with their permits), building removals and admissions waiting for their
  queues, and the admission credit and rate (save format 104, `SIM-02-J`);
- the upgrade, downgrade and clearance credits per use;
- the cheat flag;
- the pending construction queue;
- the hour plan between its slots (`demand_hour_plan`: upgrades, despawns, optional homes and
  spawns by parcel and building key); a key whose road edge the save drops is skipped;
- the last admission and removal diagnostics (`demand_diagnostics`, save format 104), because a
  load cannot recount what the actions slot saw;
- the snapshot sweep's front and, within an hour, its back and next chunk (`demand_snapshot_*`,
  `SIM-02-I`), with the counts of families waiting for a better home per level (save format 144,
  `ECON-52`) and the residents by home class (`ECON-67`);
- the setup a planning slot holds between its two halves (`demand_planning_setup`, save format
  106): the workforce, with its open jobs, wages and adults without a job by schooling (`ECON-35`),
  the spawn sites and the building candidates, so a load between a setup and
  its plan plans as the unloaded game does.

Reservation books, the workforce calendar, execution proofs and the other diagnostics are derived.
They are rebuilt after load, never saved. So are the free lots' proposed doors and freight access, which
planning keeps between hours under the site-row revisions (`PERF-38` round 3), and the site
feasibility cache: loading derives both, so the first setup and plan after a load find them warm.

## Determinism and complexity

- **Ordering:** candidates use deterministic attachment order with stable parcel and building ID
  tie-breaks. Parallel reductions merge in input order, and the applicant stream depends only on
  simulation time.
- **Painted land** (`PARCEL-08` round G2, [`parcels.md` 19.21](parcels.md#1921-as-built-round-g2)):
  a zone slot's setup also scans the free parcels of the painted blocks; their candidates sort
  with the lots' by their attachment's edge, side and place along the edge (0 for every lot), so
  the lots' own order is unchanged. A queued spawn on painted land reads its land again at its
  minute. Free parcels take supply owners after the lots' (a slot per free parcel key, with a
  change log), and their proposed doors are kept until the book's free parcels change. With
  nothing painted the scan costs one count a slot.
- **Kept block scans** (`PERF-46`): what the scan finds in a painted block is kept between hours,
  per scan (its zone and its assets), and the block is scanned again only when what its scan
  reads moves. Kept and fresh blocks merge by the candidates' own sort keys, a total order, so
  the scans, plans and saves are those of a scan of every block. Kept scans are derived and never
  saved.
  - *Every block again:* a road edit or its undo (the road surface's generation), a road's
    no-build flag set, a terrain edit, an asset pack loaded or changed, a farm field written or
    its farm's row removed or moved, the undo of a building's removal. Of what the simulation does by itself only a removal that takes
    or moves a farm's row does this.
  - *One zone's shops again:* the order of the shops' priorities by unmet demand moved. A demand
    that moves without changing the order drops nothing.
  - *One block again:* its entry in the parcel book was made again (its zoning or land changed, a
    building landed or was released in it, land was taken in it), a free parcel's key came to be
    held twice or no longer is, or its release count moved
    (`ParcelBook::painted_blocks_stamped`).
  - *The blocks near a changed building:* the change log names building rows, so the pads and
    heights are kept by row, and the old and the new pad are compared. A pad that touches the
    block drops it; one within 64 m only when its height could narrow a neighbour band
    (`TERRAIN-83`) of a solve of that block. On level ground a landing or an upgrade across the
    street drops nothing.
  - *Bound:* O(A + B log B + C) an hour with nothing moved, for A assets, B painted blocks and C
    candidates, allocating the merged list and its ids only; plus the scan of the blocks that
    moved.
  - *Memory:* about 220 bytes a block, 8 a free parcel and 130 a candidate, once for each scan that
    reads the block (homes: one a level asked for); 32 bytes and 8 a pad corner for each building.
    1,000 painted blocks of 20 free parcels with a candidate each hold 3 MB a scan, and at most
    8 scans are kept.
  - *Proof:* in test builds every kept block is compared with its scan made at that moment, on
    every scan of every fixture (`city_checks`).
  - A load runs the three zones' scans, so the first hour finds the homes' and factories' blocks
    kept; the shops' stand if their priorities rank as with no unmet demand.
- **Costs:**
  - snapshots and candidate collection are O(B) parallel passes (the actions slot collects every
    zone's downgrade candidates in one O(B/p) pass, `SIM-02-K` part 5);
  - residential selection is O(candidates);
  - each project check is bounded by its recipe ports, home-calendar size and indexed customer
    and supplier work.
- **No city scans:** there is no per-project city scan or per-agent search. Reservation scratch
  is reused across passes. It is prepared at load and, for the census storage, on a copy of the
  live books made at load, so no planning slot builds it from cold. Row storage that follows the
  city keeps spare capacity, so an appended building does not reallocate it in a planning slot
  (`SIM-02-K` part 5). A pass's appended owner rows are filled on the pool when they number
  16,384 or more. Its
  warm-start estimates count new projects on free lots only; a shortfall replays the proposal
  after growing storage exactly, so estimates never change a result.
