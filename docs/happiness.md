# Happiness

How happy a household is: its score, the causes with their points, and how to add a cause
(`CIV-03`). Smoke and noise themselves are in [`economy.md`](economy.md#smoke)
([noise](economy.md#noise)), garbage in [`vehicles.md`](vehicles.md), food aid and the cemeteries
in [`economy.md`](economy.md).

No rule of the game reads the score yet: families neither move, leave nor arrive by it.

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
city (the two grids, the bins) is handed in by `nodes/sim/core/happiness.rs`.

Cost: O(members) a household a day: 14 comparisons, two grid cells, the home's bins and one walk
of the members. No search, no allocation. Which services a household is served is noted in the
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
| The dead | the share of yesterday's dead of the city buried outside it, rounded up; the same for every household | to -5 | Dead not buried in the city |

- A homeless household has "No home" and the causes that need no home: food, food aid, savings
  (only the good side: no home asks for any), work and the dead. The others are the home's.
- Who works at home, as a farm's family does, has a trip of 0 minutes. A worker whose first trip
  is not estimated yet gives no points.
- A student at a university counts as a child, never as an adult without work.
- Garbage follows the bins as the trucks count them, not as the bins drawn at the house share
  their load, so a camera changes nothing. A bin that was knocked over is no cause.
- The dead are counted once, as the day closes, also in a city without a cemetery. A body given up
  later in the day counts with the next day's.
- A need met in the ordinary way gives 0, so more causes do not sink a well-run city.

## What the player sees

The card of a home says "Happiness 43", whether it is rising or falling, and at most six causes
that are not 0, the largest first, in words and points. A building of several families shows their
mean and the mean of each cause. Rust gives the keys and points, the words stand in
`building_inspector.gd`.

`metrum-game query SAVE happiness` counts the causes and scores of a whole city over days, with the
same table, and what the score would be with other trip limits or with the city's lacks mended
([`agent_tools.md`](agent_tools.md)).

## Saves

`households.happiness`, `households.services_served` and `graveyard_totals.buried_at_close`, since
save format 155. The causes are worked out again whenever they are asked for.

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
