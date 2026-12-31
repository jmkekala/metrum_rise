# Happiness

How happy a household is: its score, the causes with their points, what unhappy families do, and
how to add a cause (`CIV-03`). Smoke and noise themselves are in [`economy.md`](economy.md#smoke)
([noise](economy.md#noise)), garbage in [`vehicles.md`](vehicles.md), the street
sweepers in [`traffic.md`](traffic.md#service-vehicles), food aid and the cemeteries
in [`economy.md`](economy.md).

## The score

Each household has one score, a whole number of 0 to 100. A new household starts at 50. Once a
day, at the household's own daily phase, straight after its bills are settled:

```text
target = clamp(50 + sum of the causes' points, 0, 100)
score  = score, at most 3 points nearer the target
```

One bad day costs at most 3 points, so a low score is itself the proof of many bad days, and no
day counter is kept. A household whose members are still on their way keeps its score.

The start, the step, every point and every limit stand in `[runtime_tuning.happiness]` of
`economy/profiles.toml`. A load refuses a lack with points above 0, a good with points below 0 and
limits that do not rise. The code is `economy/households/happiness.rs`; what it reads of the whole
city (the two grids, the bins, the sweepers' record) is handed in by `nodes/sim/core/happiness.rs`.

Cost: O(members) a household a day: 17 comparisons, two grid cells, the home's bins, the lanes of
its road and a few walks of the members. No search, no allocation. Which services a household is served is noted in the
walk of receipts the hourly census publication makes anyway, one table lookup a receipt.

## The causes

| Cause | What it reads | Points | Words |
|---|---|---:|---|
| Food | the pantry is empty | -15 | No food at home |
| Food aid | it is on the city's food aid | -6 | Lives on food aid |
| Savings | days of its essentials its savings pay: under what its home's level asks to stay | -10 | Savings nearly gone |
| | at least 12 days | +4 | Money saved |
| Power bill | at least 0.01 owed; a bill paid in full may leave less than that by rounding | -6 | Unpaid power bill |
| Work | no adult has a job | -16 | No work |
| | some adults have none | -8 | One adult without work |
| Support | the share the city did not pay, at its latest daily phase, of what the family would get at the starting rates: pension 35, child support 30, unemployment benefit 35 for 30 days | to -8 | Little support from the city |
| Trip to work | the longest of its workers: to 60 minutes | +4 | Short trip to work |
| | over 180 minutes | -6 | Long trip to work |
| | over 300 minutes | -12 | Very long trip to work |
| Grocery | its store, in a straight line: to 400 m | +5 | Grocery store near |
| | over 1,500 m | -5 | Grocery store far |
| | none serves it | -8 | No grocery store |
| School | a child of 7 to 17 has no place | -8 | No school place |
| Services | each service its home's level buys and it is served | +2 | Services near (4 of 6) |
| Smoke | the level at the home, all points from 60, in proportion below | to -25 | Smoke |
| Noise | the level at the home, from 50 (none) to 90 (all) | to -15 | Noise |
| No home | it has no home that can be lived in | -30 | No home |
| Garbage | sacks lie beside a bin that has been full for 2 days | -5 | Garbage not collected |
| Streets | the home's own street was last swept, or built, 3 days ago or more, or never | -1 | Dirty streets |
| The dead | the share of yesterday's dead of the city buried outside it, rounded up; the same for every household | to -5 | Dead not buried in the city |
| Illness | a member has been [ill](economy.md#illness-and-hospitals-civ-04) for more than a day | -8 | Ill without care |

- A homeless household has "No home" and the causes that need no home: food, food aid, savings
  (only the good side: no home asks for any), work, the dead and illness. The others are the home's.
- Support counts whatever the reason: an empty treasury, a lower rate or fewer days. The rates it is
  measured against are `[runtime_tuning]`'s, never the player's policy, so a rate of 0 is no way
  out. All kinds make one sum: more than the starting rate on one makes up for less on another, and
  beyond the sum gives no bonus. A family with nothing due, or paid in full, has no points. An adult
  is without support for at most the usual 30 days: a homeless family is due no unemployment
  benefit. Nothing of it is saved, so after a load the home's card shows it from the family's next
  daily phase on; the score reads that phase's own figures (`CIV-08`).
- Who works at home, as a farm's family does, has a trip of 0 minutes. A worker whose first trip
  is not estimated yet gives no points.
- A student at a university counts as a child, never as an adult without work.
- Garbage follows the bins as the trucks count them, not as the bins drawn at the house share
  their load, so a camera changes nothing. A bin that was knocked over is no cause.
- Dirty streets (`CIV-10`) are what a street depot is for: without one every home by a paved street has
  the -1, and a depot takes it away within 700 m, where its sweepers go. The home reads the minute its
  street, one direction of the road, was last served, which the [sweepers](traffic.md#service-vehicles)
  keep anyway, forget after seven days and save. A swept street gives nothing. A gravel road has no such
  cause, as no street dirt is drawn on it, and neither has a home without a car lane at its own kerb, by a walkway or
  on the left of a one-way street, as no sweeper is ever sent there. The dirt that is drawn is not read.
  A new street counts as swept when it is built, so its homes have three days before the cause comes; so
  do the halves of a split one, and any whose middle an edit moves. A street rebuilt where it was keeps
  its time, and one that undo brings back may count as new.
- The dead are counted once, as the day closes, also in a city without a cemetery. A body given up
  later in the day counts with the next day's.
- The [hospital fee](economy.md#the-hospital-fee) has no cause of its own: a family it leaves short has those of its
  savings, its power bill and its food.
- An illness (`CIV-04`) is felt from its second day on, once however many are ill: a household's daily
  phase always falls between a member's falling ill and its next phase, so the first day cannot count
  against a family whose member is healed within it, as in a [hospital](economy.md#the-hospital) with a
  free bed and half its staff. Without one an illness lasts five days. Clean air, food and health care at
  home make illness rarer.
- A need met in the ordinary way gives 0, so more causes do not sink a well-run city.

## What unhappy families do

Four rules of the city read the score. Their limits stand beside the causes' points in
`[runtime_tuning.happiness]`.

**A better home.** At its daily housing review a family that can afford its home and has a score
under 40 looks for a happier one:

1. Its home's smoke and noise cost 10 points or more: the nearest free home that costs at least 10
   points less by them.
2. Else its longest trip to work costs 6 points or more: the free home nearest that workplace, if it
   is less than half as far from it as its own, in a straight line, and costs no more by smoke and
   noise.

It takes the highest home level it qualifies for that has such a home, as every move does. Both
searches stop at 4 rings of 512 m chunks, 2 km and more. Nobody moves for a store, a school, services,
garbage or dirty streets: the player mends those. A family on a farm moves like any other, and its home takes a new
one. A smoke move takes 10 points off each time, so a family makes at most a few.

**Leaving the city.** A family with a home and a score under 20 may leave. From 50 that takes at
least 11 days of causes that lead under 20, so one comparison means "very unhappy for many days". It
shares the credit, the limit of 48 households a day and the queue of every departure
([demand](demand.md#household-removal)), and stays when it is at 20 again by its turn. A family without
a home leaves by its own rules, whatever its score.

**Newcomers.** The city's mean score paces its newcomers ([demand](demand.md#household-admission)).
Every third hour of the day (`hour % 3 == 2`) a city with a mean under 40 lets nobody in and one with
65 or more lets twice as many in, so for the same open jobs a day lets in exactly two thirds or four
thirds of the usual number, also where that is one household an hour. A city of fewer than 50
households always has the usual pace. Jobs that nobody took stay open and let in more families later,
so over weeks the arrivals differ by less: a town left to rot let in 563 households in 31 days, and
616 when it always had the usual pace, as that town ran out of open jobs in one hour of five.

**The home's level.** A home building rises to level 2 only while the mean score of its families is at
least 40, to level 3 at least 50, beside the tests of money and occupancy (`CIV-09`,
[demand](demand.md#level-changes)). So a city grows wealthy only where people live well. It is no
spiral: a higher level asks more services and more money of a family, which may make it less happy, but
the limit is read only at the moment of rising, and no home falls for it. Nor does it keep a family that
can afford better from moving there.

**The city remembers who left**, so that driving out the unhappy lifts nothing. Every household the
departures queue removes, unhappy or homeless, counts in the mean with score 0 for ten calendar days,
the day it left the first:

```text
mean = sum of scores / (households + left in the last 10 days)
```

Those who died out do not count, nor homes undone with their placement. The memory reaches only the
newcomers' pace, never a family's score.

Code: `HouseholdSystem::happier_home` (`households/relocation.rs`), `HouseholdExitPolicy::is_eligible`
(`households/removal.rs`), `CityHappiness` (`households/happiness.rs`), `DemandSystem::city_happiness`.
Cost: a review of a family of 40 or more is one comparison; under 40 it is O(members) and at most the
free homes of 81 chunks, two grid reads each, without allocation. The sum of scores is one addition a
household in the hourly demand snapshot; the memory is ten counts.

### The town tests

Three town tests failed when these rules came, because their towns lacked what the causes ask for.
What their families felt before (2026-12-30, test build):

| Town | Mean, day 14 | Under 40 | What weighed |
|---|---:|---:|---|
| Starter, two years | 30 (31 on day 731) | 99 % | smoke of the works 200 to 400 m away -23, garbage -5, the dead -5, school -2 |
| Commercial, 14 days | 47 | 20 % | long trips -5, garbage -5, the dead -5, school -1 |
| Repair, 60 days | 41, then 28 | 40 %, then 90 % | no food -15, garbage -5, the dead -5, long trips -7 |

With a school, a churchyard and a waste station (`scenario/town_services.rs`), and the starter town's
works 1.1 km from its homes, the commercial town's mean is 53 on day 11 with 2 % under 40, and the
starter town's 59 on day 30 with nobody under 40.

- Repair town: 1,000 families on one main street, where from day 11 to 33 some 900 vehicles stood
  and trucks brought no food. Two more streets joining the ends of the cross streets mend it; the
  test passes with every assertion as it was.
- Forestry town: its homes stood in the works' smoke without these services and it sent 22 full loads
  in 30 days where its test wants 24, by the slower pace of an unhappy town. On the served town's
  streets, with the sawmill 600 m from the homes, it sends 73 in 80 days, about one a day.
- Starter town: 173 families. Its works street stood still from day 31 behind the waste station's two trucks, and twice more later
  (`TRAFFIC-59`, mended). Then the city's last year ended below zero, for so small a town pays a school, a church and a waste
  station; and one of three food factories could close for want of workers, 209 for 252 jobs. A player would raise a tax and zone less
  industry, so the town does both: 15 % income tax and industrial land on three of the works street's four stretches. Over two years
  about 200 of 232 jobs are filled, no firm closes and the treasury grows from 150,000 on day 101 to 461,000 on day 729. The game's own
  tax and benefits did not change: finding the balance is the player's.

Homes by level at the end of the test towns, without and with the limits on a home's rise (`CIV-09`,
2026-12-31, test build). The towns' tests pass both ways:

| Town | Level 1, 2, 3 without | With | Mean happiness, without / with |
|---|---:|---:|---:|
| Starter, day 731 | 20, 53, 0 | 20, 53, 0 | 58.5 / 58.5 |
| Commercial, day 14 | 56, 26, 0 | 56, 26, 0 | 55.1 / 55.1 |
| Garden, day 2 | 68, 0, 0 | 68, 0, 0 | 50.0 / 50.0 |
| Repair, day 67 | 124, 134, 0 | 128, 130, 0 | 53.2 / 52.9 |
| Producer, day 731 | 22, 52, 0 | 35, 39, 0 | 29.7 / 29.7 |

The first three never hold a home back. The repair town first does on day 8, the producer town, which has
no churchyard and no waste station, on day 11.

The same towns without and with "Dirty streets" (`CIV-10`, 2026-12-31, test build). None of them has a
street depot, so from day 4 on every home by a street has the -1:

| Town | Mean happiness | Families under 40 | Level 1, 2 | Treasury |
|---|---:|---:|---:|---:|
| Starter, day 731 | 58.6 / 57.6 | 0 / 0 of 173 | 20, 53 / 20, 53 | 466,289 both |
| Commercial, day 14 | 54.8 / 53.8 | 2 / 3 of 380 | 57, 25 / 57, 25 | 1,000.08 million both |
| Garden, day 2 | 50.0 / 50.0 | 0 / 0 of 1 | 68, 0 / 68, 0 | the same |
| Repair, day 37 | 53.9 / 52.6 | 11 / 9 of 1,110 and 1,107 | 140, 118 / 142, 116 | 1,000.85 million both |
| Producer, day 731 | 29.7 / 30.0 | 176 / 173 of 185 | 35, 39 / 29, 45 | 355,209 / 392,800 |

The producer town is the one whose families are unhappy already, as it lacks a churchyard and a waste
station too. Over two years its mean is 29.2 where it was 30.0, 23 families leave unhappy or without a home
where 29 did, and no firm goes bankrupt. Its two food factories have 16.3 workers of 24 on days 30 to 217 where they had 15.9, the
machinery works 14.8 of 16 both times and the steel mill 15.7 of 18 where it had 15.4.

The town of the better homes' four services has a depot, as a sensibly built town does: without one two
families moved from a level 2 home down to a level 1 home, which its test forbids. With it no home has the cause.

The served town, eight days old when its depot is placed, has the cause at every home until then. Its sweepers
take it from all of them in the first night, and no home has it later, to day 26.

## What the player sees

The card of a home says "Happiness 43", whether it is rising or falling, and at most six causes
that are not 0, the largest first, in words and points. A building of several families shows their
mean and the mean of each cause. Rust gives the keys and points, the words stand in
`building_inspector.gd`. While that mean is what a home lacks to [rise a level](#what-unhappy-families-do)
the card ends with "Needs happiness 40 to improve" (50 for level 3), and says nothing where no model of
the next level exists (`CIV-09`, `happiness_to_rise`).

The economy window's Population page says how the whole city feels, in three figures under the
head band, each with a tooltip:

| Figure | What it is |
|---|---|
| Happiness | the mean that paces the newcomers, so a family that left in the last ten days counts as 0 |
| Unhappy families | the share of the families living here with a score under 40, in percent |
| Left in 10 days | the families that left unhappy or without a home, the city's memory above |

The first two are the last finished hour's, from the demand snapshot, and the third is of now; a
city without families shows "–" for all three. Whether the city's mean rises or falls is not said:
yesterday's mean is not kept. Code: `CityHappiness::shown`, `get_population_overview`,
`population_page.gd`; O(1) beside the page's own count of the residents.

`metrum-game query SAVE happiness` counts the causes and scores of a whole city over days, with the
same table, and what the score would be with other trip limits or with the city's lacks mended
([`agent_tools.md`](agent_tools.md)).

## Saves

`households.happiness`, `households.services_served`, `graveyard_totals.buried_at_close`, the leavers
of the last ten days (`electricity_day_state.left_by_day`) and, in the demand snapshot's buffers, the
sum of scores and the count of families under 40, since save format 155, and the sum of scores of each home
building, since 157. The causes are worked out again whenever they are asked for.

## Adding a cause

1. One row in `CAUSES`: a name and a pure function of `CauseInputs` that gives a key and points, 0
   when the need is met in the ordinary way.
2. Its points and limits in `[runtime_tuning.happiness]`, with their sign checked at the load.
3. A field in `CauseInputs`, or in `HomeInputs` when the cause needs a home, read in O(1) or
   O(members) from what the owning system keeps. Never a search a household.
4. Its words by its key in `building_inspector.gd`, at most about 24 characters.
5. A case in the table's test and a row above.

Nothing is saved for a cause; the system it reads saves its own state.

The design of every new feature answers, before it is built:

- Does it move the score? "No effect" is an answer that is written down.
- By how many points, and in which words?
- Can the player see it and mend it?
- Is there a cheap way out, such as tearing down the homes of the unhappy?
