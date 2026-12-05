# Parcel System

This document owns the design and contract of the parcel system: how painted land between roads
is split into parcels, which parcels are valid, how built parcels stay fixed, and how a building
takes the room it needs. Update it when any of that changes.

**Status (2026-12-05): planned; accepted by the user as the contract for the rounds
`PARCEL-02` onward. Nothing here is called by the running game.** The foundation of `PARCEL-02`
(the shared types, the exact tests, the two checks, the test blocks) is built in
`rust/src/simulation/parcels/`; no split method exists yet. The system is to
replace the whole of today's zoning ([`zoning.md`](zoning.md)): both the parcel workflow of its
sections 1 to 10 and the road-generated cells of its section 11, and the paint tool with them.
Until the last phase lands, `zoning.md` stays the live contract of the shipped game. Work is
tracked as `PARCEL-01` to `PARCEL-15` in [`roadmap.md`](roadmap.md); the phases are in
[section 16](#16-phases).

The geometry in sections 6 to 11 was developed and measured in a research prototype outside the
repository (nine rounds, 2026-12-03 to 2026-12-05). The prototype is not part of the game and is
not cited by path; what it established is recorded in [section 14](#14-evidence-from-the-research-prototype),
and the rules are written out here in full so that this document can be read without it.

**The split rules are frozen (the user, 2026-12-05).** Sections 6 to 12 are to be implemented as
written. Open questions and later tracks change values a profile carries (for example the size
of the building rectangle) and what is built round the split, not the split itself; a change to
the rules needs the user's word.

---

## 1. Authority

- Rust owns everything in this document: the paint raster, blocks, the split, validity, built
  parcels, joined plots, save and load. Godot submits tool input and draws what Rust returns.
- A **built parcel** (one that carries a building) is saved state and never moves. A **free
  parcel** is derived: it is a function of the roads, the paint, the land use's profile and the
  built parcels, and is recomputed, never saved.
- The split is deterministic. The same roads, paint and built parcels give the same parcels, bit
  for bit, on every platform the game is built for ([section 12](#12-determinism)).
- All parcel geometry is in whole millimetres, relative to an origin per block.

The owning Rust module is `rust/src/simulation/parcels/` (router `simulation/parcels.rs`). Built
so far (`PARCEL-02`), all of it called by nothing in the game:

| File | Holds |
| --- | --- |
| `types.rs` | The split's input (`BlockInput`, normalised by `Block::new`), `Profile`, the output `Parcel` ([section 3](#3-from-roads-to-blocks)). |
| `geom.rs` | The exact tests of [section 11](#11-exact-geometry). |
| `check.rs` | The kernel's own checker ([section 13](#13-tests), 1). |
| `hash.rs` | `mix`, the point key and the geometry hash ([section 13.1](#131-as-built-parcel-02)). |
| `slab_check.rs`, `fixtures.rs`, `generate.rs`, `tests.rs` | Test support and tests only: the separate check, the test blocks with the prototype's recorded results, the seeded block generator, the audit. |

### Words

| Word | Meaning here |
| --- | --- |
| Block | One connected piece of land bounded by roads and by land edges that have no road. The unit the split works on. |
| Street edge, curb | An edge of a block's outline along a road side. Parcels front on street edges only. |
| Curb return | The short curved outline edges round a junction, between two streets. |
| Street side | One unbroken run of street edges belonging to one road along one side of the block. |
| Land use | What the player paints: residential, commercial or industrial at low, medium or high density, nine values as today ([section 5](#5-profiles-and-what-a-building-needs)). Each land use has one profile. Two more paint values, "keep empty" and "park", are no land uses: they zone nothing. |
| Profile | The values the split reads for a land use ([section 5](#5-profiles-and-what-a-building-needs)). |
| Building rectangle | The smallest rectangle of land a building of the profile needs: the building with its gaps. |
| Parcel | A polygon of land with street frontage in which the building rectangle fits. Free or built. |
| Joined plot | Two or more neighbouring free parcels taken together by one larger building. |
| Strips | The split method for house land: rows of parcels along streets ([section 7](#7-strips)). |
| Box split | The split method for large-lot land: halving by oriented rectangles ([section 8](#8-box-split)). |

`zoning.md` and today's code use "parcel" (`ZoningParcel`) for a rectangle of zoning cells drawn
by the player or generated along a road. That type goes away with the old system. In this
document "parcel" always has the meaning in the table.

---

## 2. What the player does

Painting replaces both of today's zoning tools.

- **Paint lives on the ground.** A world-fixed raster holds one paint value per 2 m texel, in
  sparse 512 m chunks. It is not attached to roads, so a road edit never moves or copies paint.
  Paint under a road stays where it is and is inert: no road edit writes paint, no road undo has
  to restore it, and when the road is removed the paint under it counts again (decision of
  2026-12-05).
- **The player chooses a land use and nothing else.** Plot size is not chosen: a building takes
  the room it needs ([section 10](#10-joined-plots)).
- **Three gestures write the same raster:**

  | Gesture | What it does |
  | --- | --- |
  | Brush | A disc under the cursor whose radius the player sets (today's cell brush: 5 to 100 m, 20 m by default). Dragging paints what the disc covers. |
  | Block fill | One click inside a block paints the whole block. A fill that meets no road within a set number of texels paints nothing. |
  | Stroke along a road side | Dragging along a curb paints a band beside it, deep enough to cover the building rectangles there. |

- **Roads hold the brush.** The disc never paints through a road: only texels on the cursor's
  side of the road take paint. When the cursor crosses a road, nothing is painted for a short
  dead band past the far curb (4 to 6 m, to be tuned), then painting resumes on that side. Block
  fill never crosses a road; the stroke along a road side paints one side by definition.
- **A parcel is zoned when the centre of its building rectangle is painted** with a land use,
  and it takes the land use painted there. Paint says where buildings should stand. It does not
  shape a parcel: a parcel's depth and side lines come from the roads and the profile, and its
  yard may reach beyond the paint.
- Erasing is painting with "none". A built parcel keeps its building when its paint is erased;
  what happens to the building is growth's matter ([`demand.md`](demand.md)).
- The tool previews the parcels the paint would zone, from the same split the simulation uses.

### A block with more than one land use

A block is cut once, whatever is painted in it (decision of 2026-12-05).

- **The block's profile** is that of the land use with the most painted texels inside the block;
  a tie goes to the lower land-use id. Unpainted texels, "keep empty" and "park" are not counted.
- **Each parcel's land use** is the paint at the centre of its building rectangle, as above. It
  need not be the land use that set the cut.
- A building of another land use than the block's is tested like any other: its need must fit the
  parcel ([section 6](#6-the-building-rectangle)), or it takes a joined plot
  ([section 10](#10-joined-plots)). Every parcel of a joined plot must be zoned with the
  building's land use.
- When the majority changes, the free parcels of the block are cut again with the other profile.
  Built parcels stay ([section 9](#9-built-parcels)). Land uses that share a profile do not
  disturb each other.
- A player who wants a clean division between two land uses draws a street between them. A
  division of one block along its rows is not planned; it is taken up only if play shows the
  need.

This adds no rule to the split. It needs one test the research did not run: built parcels cut by
one method standing in a block now cut by the other ([section 13](#13-tests), 7). The count of
painted texels is taken per block when its paint or outline changes, so its cost follows the
edited block.

### Paint that zones nothing

Two paint values are written by the same gestures and zone nothing (decision of 2026-12-05). A
parcel whose building-rectangle centre lies on either is not zoned. Block fill does not
overwrite them.

| Value | Meaning |
| --- | --- |
| Keep empty | Land the player reserves. Nothing grows; it is drawn like any land without a parcel. Replaces today's "Free" parcels. |
| Park | Green land. A **park region** is one connected area of park paint, less roads and built parcels. It is defined by the paint alone: no parcel is made for it, no block is needed, and it may lie in land that no road encloses. |

A park needs neither street frontage nor room for a building, which is what the split's rules
guarantee, so a park is never a parcel. A park is cosmetic for now: the game has no system that
would read a park's effect, and a park has no state beyond the paint. Its first planting is
ground cover and scattered trees from the existing vegetation (`PARCEL-11`). Paths and
furniture, and an effect on the simulation (with an entry where the region touches a road side
that has a sidewalk), are a later track (`PARCEL-14`).

**Land of a painted block that lies in no parcel** (where no building rectangle fits, or deep
land no street reaches) is drawn green by default, with ground cover and scattered trees. It is
derived, carries no state and needs no paint. It is never a park.

---

## 3. From roads to blocks

The split works on one block at a time and is given, per block:

| Input | Form |
| --- | --- |
| Land outline | A simple polygon without holes, vertices on the whole-millimetre lattice, at most 2 km across. The split turns it counter-clockwise and starts it at its smallest vertex (x, then y), so the same block gives the same numbers however it is written. Edge `i` runs from vertex `i` to vertex `i + 1`. |
| Kind of each edge | 0 no street, 1 street edge (the curb), 2 curb return. |
| Street side of each street edge | A label; edges with one label are one unbroken run. A side that is the whole outline is *closed*. |
| A stable 64-bit key for each end of each street side | Made from the junction or road end the side starts or ends at, and the road. It must not change when other vertices of the block move. The key of a side's start also stands for the side. |
| Dead ends | Which runs of the outline go round the end of a dead-end road. Such a run is given as street edges with a street side of its own, and that side carries a dead-end flag. |
| A stable 64-bit key for the block | Must not depend on the outline's coordinates. |
| The profile | [Section 5](#5-profiles-and-what-a-building-needs). |
| Built parcels | Their saved polygons. |

Blocks, street sides, keys and dead ends are made from the road graph and the roadbed's curb
lines ([`roads.md`](roads.md)). The curb is used as sampled; curves must be sampled at a fixed
step, because the result inside a bend depends on the sampling. This step is not designed in
detail (`PARCEL-06`): the prototype took blocks from survey data and guessed dead ends from the
outline's shape ([section 7.2](#72-preparation)).

**As built (`PARCEL-02`).** A block maker fills a `BlockInput`: the block key, the outline, a kind
and a side number per edge, one record per street side (start key, end key, dead-end flag) and the
built parcels' polygons. The profile is passed beside the block, not in it, so a block can be cut
again with another profile. `Block::new` checks the input and puts it into the one form every
step reads:

1. Refused, and the block gets no parcels: fewer than three vertices; edge lists not as long as
   the outline; more than 2 km across; a street edge without a side; a side without a street
   edge; a side whose edges are not one unbroken run. The outline is not tested for being simple
   here: the block maker owes that.
2. A clockwise outline is reversed (edge `j` of the reversed outline is edge `n - 2 - j` of the
   input), and each side's start and end keys change places. An outline of no area is left as
   written.
3. The outline is turned to start at its smallest vertex.
4. A side that is every edge of the outline is *closed* and starts at vertex 0. The sides are
   numbered in the order of their start vertices (x, then y). An edge that is no street edge has
   no side, whatever label it was given.
5. A clockwise built parcel is reversed; nothing else about a built parcel changes.

The test blocks have no roads and so no stable keys: for them a side's start and end keys are
`mix(mix(x) ^ y)` of its start and end vertex, as the prototype made them
([section 13.1](#131-as-built-parcel-02)).

A road edit whose road land would cover any part of a built parcel removes that parcel's
building and releases the parcel, as a road edit removes the buildings it covers today; the
preview shows the count. Explicit sites, fields and extraction areas refuse the edit, as today
(decision of 2026-12-05; `PARCEL-10`). So the split is never given a built parcel that lies
outside the land (the inside test of [section 11](#11-exact-geometry)).

---

## 4. The two methods

| Land use | Method | Why |
| --- | --- | --- |
| Houses and row houses (residential, low and medium) | Strips | Houses stand in rows of like depth along streets. |
| Apartment blocks (residential, high), shops and city centre (commercial), industry | Box split | Large plots of mixed size that fill the block; no rows. |

The method is a field of the profile. Both methods share the building-rectangle rule
([section 6](#6-the-building-rectangle)), the exact geometry ([section 11](#11-exact-geometry)),
the treatment of built parcels ([section 9](#9-built-parcels)) and joined plots
([section 10](#10-joined-plots)).

---

## 5. Profiles and what a building needs

A profile holds:

| Field | Meaning | Strips | Box split |
| --- | --- | --- | --- |
| Method | strips or box split | | |
| Building rectangle `W x D` | least width by least depth | yes | yes |
| Middle width, spread, greatest width | widths of parcels along a street | yes | |
| Depth | how far a strip reaches from its street | yes | |
| Greatest area `Amax` (the grain) | a piece larger than this is cut again | re-cut limit only | yes |
| Drive width | least frontage of a parcel at a dead end (5 m) | yes | |

**The land uses are today's nine** (decision of 2026-12-05): residential, commercial and
industrial, each at low, medium or high density. They stay the paint values, the palette, and
what an asset declares (`zone_type`, `density`); the systems that read density (household cars,
demand per use) are untouched. Building kinds are not land uses of their own: each of the nine
maps to a method and a profile.

| Land use | Method | Profile | Standing |
| --- | --- | --- | --- |
| Residential, low | Strips | Houses | Real values from the shipped houses (`PARCEL-07`). |
| Residential, medium | Strips | Houses: the same profile, so the same cut. Row houses take joined plots ([section 10.2](#102-strips)). | The two shipped medium-density assets are row houses. To be confirmed in `PARCEL-07`. |
| Residential, high | Box split | Apartment blocks | Placeholder: no model exists. |
| Commercial, low | Box split | Shops | Real values from the shipped shops (`PARCEL-07`). |
| Commercial, medium and high | Box split | City centre | Placeholder: no model exists. |
| Industrial, low, medium and high | Box split | Industry | Low from the shipped factories; medium and high are placeholders. |

The shipped pack holds 27 zoned building assets at low density, two at medium and none at high
(2026-12-05), so only the low and medium rows need real values now.

**Plot needs come from the building assets.** Each building asset states the plot it needs, as a
rectangle in metres. This replaces `lot_width_cells` and `lot_depth_cells`: the lots of whole
10 m cells (1 x 1, 2 x 2, 3 x 2 and so on) go (the user, 2026-12-05).

- **First (`PARCEL-07`): the asset keeps its authored site** (building, drive, parking, paving,
  yard), and its need is that site's rectangle in metres, trimmed tight to what the site uses
  instead of rounded up to cells. Every shipped asset is re-trimmed.
- **Later (`PARCEL-13`): the surroundings are generated per parcel**
  ([section 18](#18-the-plot-inside-a-parcel)), and the need shrinks to the building with its
  gaps.

A profile's building rectangle is the smallest need among its assets. The building for a parcel
is chosen among the assets whose need fits that parcel ([section 6](#6-the-building-rectangle),
the same test). A building whose need fits no single free parcel may take a joined plot.

Values in force:

| Profile | Building rectangle | Other values | Standing |
| --- | --- | --- | --- |
| Houses | 14 x 18 m | middle width 23 m, spread 5 m, greatest width 40 m, depth 40 m | Decided 2026-12-05 as the floor for a house placed with generated surroundings (`PARCEL-13`). With authored sites the rectangle is the smallest house site after trimming (`PARCEL-07`; today's cell lots are 20 x 20 and 20 x 30 m); the price of each is in [section 18](#18-the-plot-inside-a-parcel). Gaps: 4 m on every side; 2 m at the sides where 4 m does not fit. One small house model is wanted later for the plots that still take none. |
| City centre, apartment blocks | 24.71 x 15 m | grain about 1,300 m2 | Placeholder: no apartment or office model exists yet. |
| Industry | 21.1 x 27.5 m | grain about 2,000 m2 | Placeholder. With today's factory lots (50 x 40 m and 60 x 40 m) the smallest need is 50 x 40 m. |
| Shops | 23.35 x 32.5 m | grain about 2,200 m2 | Placeholder. |

Each profile has an id that is mixed into the strips' hashed widths
([section 7.2](#72-preparation)); the box split does not read it, nor any value but `W`, `D` and
`Amax`. As recorded with the prototype's results ([section 13.1](#131-as-built-parcel-02)), in
whole millimetres and square metres: houses id 1, 14,000 x 18,000; city centre and apartment
blocks id 12, 24,710 x 15,000, grain 1,300; industry id 13, 21,100 x 27,500, grain 2,000; shops
id 16, 23,350 x 32,500, grain 2,200. The drive width is 5,000 in every profile.

The placeholders come from plot statistics of four Finnish cities. They are replaced when the
assets of each land use state their needs (`PARCEL-07`). The grain of a land use is the need of
its smallest building; larger plots come from joining.

**No parcel is cut again for a small building** (decision of 2026-12-05). A building much
smaller than its land use's grain (a kiosk on shop land) takes a whole parcel, and the land its
site does not use is its yard. This replaces today's trimming of a larger lot to the declared
plot (`ZONE-21`).

---

## 6. The building rectangle

**A parcel is valid when a rectangle of the profile's `W x D` fits inside it with one side along
its street frontage.** At a dead end the rectangle may stand anywhere in the parcel. This one
test replaces separate limits on depth, width behind the street, sharp corners and area: a pie
slice inside a street bend, a parcel that goes round a rounded block corner and a fan plot at a
dead end are valid when the building has room; a thin L or a long flag is not. The rectangle
found is also where a building is put.

The test is exact and uses integers only.

- **Frontage by geometry.** An edge of the polygon is frontage when both its ends lie within the
  extent of one street edge of the block (`0 <= dot <= |edge|^2`), on that edge's line or left of
  it by at most the lattice rounding (`cross >= 0`, `cross^2 <= 2 |edge|^2`), and it runs the
  same way.
- **Frame.** For an integer direction `u` and anchor `a`, a point `x` has `t = dot(u, x - a)` and
  `h = cross(u, x - a)`. In those units the rectangle is `Wn = ceil(sqrt(W^2 |u|^2))` by
  `Dn = ceil(sqrt(D^2 |u|^2))`. The tested rectangle is therefore under 1 mm larger than stated.
- **One search**, at a height `h0` over an interval `tlo..thi`: every polygon edge with a point
  strictly inside the band `h0..h0 + Dn` forbids the open interval `(a - Wn, b)`, where `a..b` is
  the `t` extent of its part in the closed band (`a` rounded down, `b` up). The intervals are
  sorted and walked from `tlo`; at each free position the rectangle's centre is tested for strict
  inclusion (winding number, doubled coordinates). The first position that passes is the answer,
  up to `thi - Wn`.
- **At the street.** The polygon's area must be at least `W x D`. For each run of consecutive
  frontage edges: along the run's chord, one search for each distinct `h` of the run's vertices,
  lowest first, over the run's own `t` extent; and along each run edge not parallel to the chord,
  at `h0 = 0`, and for edges of 5 m or more also at each `h >= 0` of the run's vertices.
- **At a dead end.** Along each polygon edge of 1 m or more, at `h0 = 0`, over the polygon's
  extent.
- A pass is exact. A fit with less than one frame unit of play can be missed.
- **Cost.** One search is `O(n log n)` for a polygon of `n` vertices. A run of `f` frontage edges
  takes at most `2f + 1` searches, plus `f` more per edge of 5 m or more. Products stay under
  `2^92`; `i128` holds everything.

**Width of a wide parcel** (strips; a group of several pieces): on the line `D` in from the
frontage chord (crossings rounded down, chord length rounded), if the parcel's extent there is at
least `W` it must be at most the greatest width; otherwise the curb length must be. Width is
measured at the building line because a parcel round a bend needs more curb than it has width.

---

## 7. Strips

The strips give every street the land nearest to it, up to the profile depth, and slice that land
into parcels by side lines square to the street. The land a street takes and its rear line come
from a straight skeleton of the block in which only street edges move
(after "Procedural Generation of Parcels in Urban Modeling", 2012, with these changes: edges
without a street stand still; one street owns each outward corner; side lines are fixed to the
street's stable ends, not sampled from a random stream; built parcels are kept; every result is
accepted only through exact tests).

"Left" of a directed line is the side on which the land lies when the outline runs
counter-clockwise.

### 7.1 Values

| Value | Is |
| --- | --- |
| growth limit | the profile depth |
| open-end angle | 135 degrees |
| shallow-block limit | 2 x `D` |
| facing | two edges whose directions differ by more than 150 degrees (shallow blocks); more than 120 degrees (a side that faces itself) |
| corner cut | the foot of the diagonal's far end, at most the profile depth along the losing side |
| longest side line | 1.5 x the profile depth; fallback to a wall point within 45 degrees |
| point snap | 1.5 mm |
| flat rear | 3 m |
| bend | a left turn of 45 degrees or more within 1.5 x `W` of curb |
| dead end | a run of curb returns turning right by 150 degrees or more; or a street stub of at most 1.5 x `W` between two inward corners |
| re-cut limit | greatest width x depth |

### 7.2 Preparation

Integers only.

- **Length along a side:** the sum of its edges' lengths, each rounded to the nearest millimetre.
  Position `s` on a side is the point of the edge that holds `s`, at the fraction
  `(s - start of edge) / (rounded edge length)`, moved to the nearest of the four corners of its
  lattice cell that is on the edge's line or left of it (exact; ties to the smaller point). This
  rounding is called *inward rounding* below.
- **`mix`** is the splitmix64 finaliser: add `0x9E3779B97F4A7C15`; xor with itself shifted right
  30, multiply by `0xBF58476D1CE4E5B9`; xor shifted right 27, multiply by `0x94D049BB133111EB`;
  xor shifted right 31.
- **A hashed width**, number `k` (from 0) of a run with key `K` and direction mark `d`:
  `h = mix(K ^ mix(profile id ^ mix(k ^ d)))`; width `= middle - spread + h mod (2 x spread + 1)`,
  kept within `W` and the greatest width. Marks: 0 from a side's start, `2^63` from its end,
  `2^62` forward from a built parcel's corner, `3 x 2^62` backward from one. Keys: the side's
  start key, its end key, or `mix(mix(x) ^ y)` of a built parcel's curb corner.
- **Rank.** Side A *outranks* side B when the tuple (A is shorter than 2 x depth, A's start key,
  A's start vertex) is smaller than B's. So a side long enough to hold a row of its own between
  two corner parcels outranks one that is not; then a stable id decides. Road class plays no
  part.
- **Boundaries of a side** of length `L`: from the start add hashed widths (start key) and keep
  each sum below `L / 2`; from the end subtract hashed widths (end key) and keep each value above
  `L / 2`; if the gap between the two runs is at least `2 x (middle - spread)`, add its middle. A
  closed side has one run from its start, and its start is a boundary too.
- **Dead ends.** For each unbroken run of curb returns between two street edges, follow the
  directions of the street edge before, the run's edges and the street edge after. The total turn
  is right by 150 degrees or more when the direction passes clockwise through the opposite of the
  first direction (counted exactly, each step under 180 degrees), or when it does not and the
  last direction lies right of the first with `dot < 0` and `4 dot^2 >= 3 |a|^2 |b|^2`. Such a
  run becomes street frontage of a side of its own, flagged *dead*. A **street stub** is treated
  the same way: an unbroken run of street edges with one side label, not the whole outline, at
  most 1.5 x `W` long, where the outline turns right by at least 45 degrees at both its first and
  last vertex. In the game a dead end is a road end and is passed in, not guessed
  ([section 3](#3-from-roads-to-blocks)).
- **Legs.** `reach = floor(3W / 2)`, `look` = the profile depth. For each side (a closed side as
  a ring) and each edge `i`: walk whole edges after `i`, at least the next and further ones while
  the walked length stays at most `look`; if the vector from `i`'s end to the end of the last
  walked edge is within 45 degrees of `i`'s direction (`dot > 0` and `|cross| < dot`), `i` starts
  no bend. Otherwise, for each later edge `j` with at most `reach` of edges strictly between, `j`
  closes a bend when it is turned left of `i` by 45 degrees or more (`cross > 0` and (`dot <= 0`
  or `cross >= dot`)) and the vector over one `look` of whole edges up to `j`'s start is not
  within 45 degrees of `j`'s direction. Every edge strictly between `i` and `j` is a *bend edge*.
  The side's other edges are numbered into *legs*, apart on either side of each run of bend
  edges. No edge changes kind or side. A bend at one vertex parts nothing.

### 7.3 Order of work

1. **Sides and corners.** Group the street edges into sides, order them by start vertex. Two
   sides *meet at a corner* when one ends, zero or more curb returns follow, and the next edge is
   the other's first edge. The corner is *outward* when the cross product of the first side's last
   edge and the second side's first edge is positive (a left turn), else *inward*.
2. **The skeleton.** Every live street edge and every run of curb returns that has a live street
   edge beside it moves into the land at speed 1; every other edge stands still. The wavefront is
   simulated up to the profile depth ([section 7.4](#74-the-skeleton-as-computed)). The land an
   edge sweeps is its *face*.
   - *Standing walls.* Where a moving edge and a standing edge meet (at an outline vertex, or
     later at an event) at an interior angle of 135 degrees or more, straight or reflex included,
     a standing wall is put between them, square to the moving edge, and the moving edge's end
     slides along the wall. Below 135 degrees the end slides along the standing edge itself. So a
     strip's end follows the land's edge where that edge leans less than 45 degrees away from
     square, and is square otherwise.
   - A wall has no width: after the growth every point on either side of a wall is a point of
     both sides.
   - Land not swept when the growth stops (beyond the profile depth, or reached by no street) is
     unbuilt.
3. **Shallow blocks.** A live street edge gives up when its whole face is shallower than half the
   shallow-block limit and its face touches the face of an edge of another, outranking side whose
   direction differs from its own by more than 150 degrees (exact: dot product negative and
   `4 dot^2 > 3 |a|^2 |b|^2`). If any edge gave up, those edges stand still and the skeleton is
   grown once more; nothing gives up after that. The outranking street's strip then runs across
   to the given-up curb: one row from street to street.
4. **Strips.** Each curb return's face goes to the outranking one of the live sides beside it.
   The faces of one side, with the curb returns it took, become one face: the wall between two of
   them is removed, unless the two edges' directions differ by more than 120 degrees (the rear
   line between two rows of a side that faces itself), or both are street edges on different legs
   and neither is a bend edge (the wall between two legs of a bend). On a dead-end side every
   such wall is removed.
5. **Outward corners.** At an outward corner whose two end edges are both live the outranking
   side *owns*. The wall between the two strips is followed from the corner to its far end; the
   foot of that point on the losing side's curb, as a length along it rounded to a whole
   millimetre once, is the cut point, but never further than the profile depth from the corner
   nor past frontage that gave up. If what is left of a losing side between its cuts is under
   `W`, the owners take all of it (two owners: half each). At the cut point the losing side's own
   side line is drawn (step 8), and the land on the corner's side of it joins the owner's strip;
   the wall to a face of an owner's street edge more than 120 degrees from the owner's edge at
   the corner stays. At an inward corner nobody owns and nobody is cut; each row ends on the
   skeleton's bisector, and the curb returns' fan there has gone to the outranking side in
   step 4.
6. **Free frontage and pieces.** A side's frontage runs from its start or cut point to its end or
   cut point. Given-up edges and built parcels' curb intervals are cut out of it. Each free
   interval is cut at the side's boundaries inside it; if the interval ends at a built parcel
   whose corner is off the side's own boundaries, the half next to that end takes hashed widths
   from the built parcel's corner instead, with the middle split between the two halves. Each
   part is a *piece*; its width is its length along its side. Then:
   - every boundary strictly inside a run of bend edges with at most the greatest width of curb
     is dropped, so one piece takes the bend;
   - on each stretch with more than one piece, while a piece is under `W` it joins its narrower
     neighbour (the earlier on a tie), and a joined piece of `2 x (middle - spread)` or more is
     halved;
   - a dead-end side has one boundary at half its length when it is 10 m or more.
7. **Built parcels' points.** Each vertex of a built parcel that lies within 1.5 mm of a wall
   becomes a point of that wall, at its own exact position.
8. **Side lines.** At every boundary between two pieces a side line is drawn from the curb point
   square to the curb (at an outline vertex: square to the chord between the vertex's two
   neighbours) to the first wall of its strip that faces it. The end becomes a point of that wall
   for both sides of the wall; an existing wall point within 1.5 mm is taken instead. A curb is a
   rear when the hit point is not within 2 mm of any piece's frontage on that curb's side. If the
   first wall is further than 1.5 x the profile depth, the line goes to the wall point of the
   strip nearest in direction, within 45 degrees and within reach, if no wall stands between;
   else there is no side line there. Beside a built parcel the line starts at the built parcel's
   curb corner and runs along the built parcel's own edge. A closed side has a side line at its
   start vertex.
9. **Groups.** Pieces whose curbs lie on one face are a *group* (one piece, or several where a
   side line is missing). A group's polygon is its face.
10. **The test of a group**, in this order:
    1. its curb is at least `W` long (the drive width on a dead-end side);
    2. a group of several pieces has at most twice the greatest width of curb;
    3. the polygon begins with its whole curb, point for point, is simple and has positive area;
    4. the building rectangle fits ([section 6](#6-the-building-rectangle); anywhere in the
       polygon on a dead-end side);
    5. the width rule of [section 6](#6-the-building-rectangle);
    6. it is inside the land;
    7. it overlaps no built parcel.

    A result "not a polygon" or "outside" is judged once more without every vertex behind the
    curb that lies within 1 mm in both coordinates of the vertex kept before it or of the first
    vertex.
11. **Clean-up by joining.** In street order, up to four rounds: a failing group joins a
    neighbouring group on its street across a side line (a failing neighbour before a passing
    one, then the narrower) if the joined group passes; the side line is removed. If no join
    passes the group stays as it is and is unbuilt.
12. **Flat rears.** For a passing group with a side line at both ends: if every wall point of its
    rear between the two side lines' ends lies beyond the straight line between those ends, by at
    least 50 mm somewhere and by at most 3 m, the parcel is cut along that straight line and the
    land beyond is unbuilt, provided the cut parcel still passes.
13. **Last resort.** For a group that still fails as a polygon, for the land's edge or against a
    built parcel: (a) at a strip end that has no side line, a side line square to the street is
    drawn there and the group is tested again; (b) if it has a straight side line at both ends,
    it is cut straight across between them at the greatest depth, in whole millimetres between
    `D + 3 mm` and the shorter side line, at which the polygon passes, found by bisection. After
    this step every passing group is read again and tested once more.
14. **Re-cut of large parcels.** A passing parcel not at a dead end with area over the re-cut
    limit is handed to the box split ([section 8](#8-box-split)) as a block of its own: its
    frontage edges are the street; its key is `mix(block key ^ mix(mix(x) ^ y ^ 0xFA9))` from its
    smallest vertex; the greatest area is the re-cut limit; the rectangle and the box split's
    other tests are the same. The cut line is square to the chord of the piece's longest frontage
    run, at the middle of that run's extent, then at 3/8 and 5/8 after any refusal, then on the
    turned axis. If two or more pieces come back and each has `W` of frontage and the building
    rectangle against the block's own street edges, they replace the parcel; otherwise it stays.
15. **Output.** Passing parcels in side and frontage order. A parcel that overlaps an earlier
    parcel of the output (exact test) is dropped; this happens only where rounding moved a point
    across a wall.

### 7.4 The skeleton, as computed

The skeleton is computed in 64-bit floating point ([section 12](#12-determinism) says which
operations are allowed). It only proposes walls: every mesh point becomes one lattice point that
all neighbours share, and whether a parcel is output is decided afterwards by the integer tests.
A different skeleton would give other parcels, never an unchecked one.

- Edge `e` has a unit direction, a left normal `n`, a speed `w` (1 or 0) and the line
  `n . x = c + w t`.
- A *node* joins two consecutive wavefront edges `a`, `b` and moves in a straight line: both
  moving, `(na + nb) / (1 + na . nb)`; one standing, along the standing edge's direction `d` at
  `d / (n_moving . d)`; both standing, not at all. If the denominator is under `1e-12` (two
  moving) or `1e-9` (one standing) the node is a *fold* and does not move.
- **Events**, in time order; an edge event before a split event when the split is not earlier by
  more than `1e-9`; ties by node number.
  - *Edge event:* the wavefront segment between two neighbouring nodes shrinks to nothing. The
    two nodes end at one point (a node that never moved keeps its own point, so outline vertices
    stay exact); one new node joins the outer two edges.
  - *Split event:* a node reaches the line of an edge it does not belong to from the front (it
    was more than `1e-6 mm` in front of the line when it was made) and lies within one of that
    edge's segments at that time (`1e-6 mm` slack at the ends). The node ends there; two new
    nodes continue, one on each side. Per node the reachable lines are listed once in time order.
  - *After an event:* a loop of two nodes, or a loop whose area is at most
    `0.001 mm x perimeter + 0.01 mm2`, has collapsed onto a line: every face on it is closed along
    the line through every loop point between its two ends (points nearer than `1e-6 mm` are one
    point). A fold in a loop that still has area: the shorter of the fold's two segments lies on
    the longer and vanishes; the two faces get a common wall along it.
  - *At the growth limit* each remaining loop closes its faces along the wavefront; the inside is
    unbuilt land.
- A point on a standing outline edge is *held* to that edge by inward rounding, so it cannot
  leave the land. Any other point is rounded to the nearest lattice point. A point is rounded
  once, when first read, and every face uses that lattice point.
- The faces are kept as a half-edge mesh from the start, linked at the events; no polygon is
  assembled from coordinates.
- The run fails, and the block gets no parcels, on an edge without length, a fold at an outline
  vertex, a broken loop, more than `60 n + 600` events or more than 64 folds in one settle.

### 7.5 Known remainders

On the prototype's house blocks nine side lines find no rear (five meet their own strip's
frontage first, four have no wall within reach) and five slices fail as polygons where a wall
reaches the curb inside the frontage; those stay unbuilt. The inside of a V-shaped block comes
out as two large parcels. These are listed so that a port does not take them for its own faults.

---

## 8. Box split

The box split fits the smallest oriented rectangle round a piece of land, cuts across its long
side, and repeats until pieces are at most the greatest area (the recursive oriented-box method
of the same 2012 paper, with these changes: a street test on every cut; a stable key in place of
a random stream; cut ends on the lattice, shared by both sides; built parcels kept; the building
rectangle and a thin test in place of a width limit). It uses integers only. Street side labels
are not read.

### 8.1 Values

| Value | Is |
| --- | --- |
| greatest area `Amax` | the profile's grain |
| least area | `W x D` |
| least street frontage `F` | `W` |
| irregularity | 1.0: the hashed cut lies between 1/4 and 3/4 of the long side |
| cut places per axis | the hashed one; after a refusal for a sharp corner, length or thinness, the middle, then 3/8 and 5/8 of the extent |
| greatest length of a parcel-size piece | 4 x the width of its rectangle |
| thin | [section 8.5](#85-tests-of-a-piece) |
| snap reach | 1 m |
| sharp corner at a cut's end | refused under 45 degrees |
| blocked frontage reach | the smaller of `W` and `D` |
| deepest split tree | 48 levels (a guard) |

### 8.2 Definitions

- **Piece.** A counter-clockwise outer ring (and, only between the region step and the hole step,
  clockwise holes), with a *tag* on every edge, a 64-bit key and the list of built parcels inside
  it. Tags: *outline edge e*, *cut*, *built*, *blocked*.
- **Street frontage of a piece:** the sum of the rounded lengths of the edges of its outer ring
  whose tag is an outline edge of kind 1.
- **The rectangle of a piece** (its smallest-area oriented rectangle):
  1. The strict convex hull of the outer ring's vertices (monotone chain; collinear points left
     out). Fewer than three hull points: no rectangle.
  2. For every hull edge `e = h[i+1] - h[i]`: `dt = max dot(e, h) - min dot(e, h)`,
     `ds = max cross(e, h - h[i])` over the hull points. The rectangle's area is
     `dt x ds / |e|^2`.
  3. The hull edge with the least area wins; `dt_i x ds_i x |e_j|^2` is compared with
     `dt_j x ds_j x |e_i|^2` exactly (256-bit products). **Tie rule:** each edge direction is
     turned by quarter turns into the half-open first quadrant (`x > 0, y >= 0`); among equal
     areas the direction with the smallest angle from the x axis wins; equal directions are the
     same rectangle. The result does not depend on where the outline starts, on its direction or
     on any label.
  4. With `u` the winning turned direction: axis 0 measures `dot(u, x)`, axis 1 measures
     `cross(u, x)`. The *long axis* is axis 0 when its extent is at least axis 1's, else axis 1.
- **Keys.** Root key `mix(block key ^ 0xB0C5)`. Child number `k` of a piece with key `K`:
  `mix(K ^ mix(0x51D + k))`, fixed before any child is cut, so a change in one branch does not
  reseed another. A region with smallest vertex `(x, y)` made from a piece with key `K`:
  `mix(K ^ mix(mix(x) ^ y ^ 0x2E6))`. Child `k` of a hole cut: `mix(K ^ mix(0xD0 + k))`.
- **The hashed cut place** on an axis with extent `lo..hi`, for attempt `a` (0 across the long
  side, 1 turned): `hv = (mix(K ^ mix(0x7B0C + a)) >> 16) & 0xFFFF`;
  `tc = lo + floor((hi - lo) x (65,536,000 + irregularity in thousandths x (hv - 32,768)) / 131,072,000)`.

### 8.3 Order of work

1. **Root.** The outline is the first piece (every edge tagged with its own number), with its key
   and all built parcels. A root is tested ([section 8.5](#85-tests-of-a-piece)); a root that
   fails is left unbuilt.
2. **A piece** (recursive):
   1. If it holds exactly one built parcel and its outer ring is that parcel's polygon, nothing
      is free: stop.
   2. If it has no hole and its area is at most `Amax` (or it is 48 levels deep) it is a *leaf*,
      unless it is longer than 4 x its width: such a piece is cut again if a cut passes.
   3. Fit its rectangle. For attempt 0 (the cut line across the long axis) and then attempt 1
      (the cut turned by 90 degrees):
      - compute the hashed place `tc`;
      - **snap:** among the vertices of the piece whose axis value lies strictly inside the
        extent and within the snap reach of the line, the nearest (ties: the smaller value) gives
        a first candidate line through that vertex; the hashed line is the second candidate;
      - **further places:** the lines at 4/8, 3/8 and 5/8 of the extent, in that order, are three
        more candidates, tried only as long as every refusal so far on this axis was for a sharp
        corner, length, thinness or because the cut could not be made; after any other refusal
        the axis is given up;
      - for each candidate in turn: make the cut ([section 8.4](#84-the-cut-of-a-piece-along-a-line)).
        If it cannot be made, the candidate is refused. Else every piece of the cut is tested
        ([section 8.5](#85-tests-of-a-piece)), and the first failure refuses the candidate. Then
        every built parcel of the parent must share area with exactly one of the pieces; if one
        shares area with two pieces the cut runs through it, and the candidate is refused.
      - The first candidate that passes is taken: the pieces get their keys and are cut in the
        same way, one level deeper.
   4. If no candidate of either attempt passes, the piece stays whole: it is a leaf.
3. **A leaf** that holds built parcels goes to the region step
   ([section 9.2](#92-box-split-the-tree-and-the-regions)); each region is a new root. A leaf
   with a hole goes to the hole step. Any other leaf is a parcel candidate.
4. **Output.** Every candidate is turned to start at its smallest vertex; the candidates are
   sorted by their vertex lists; each in turn is accepted when it is a simple polygon of positive
   area, inside the land, with `W` of frontage by geometry and the building rectangle
   ([section 6](#6-the-building-rectangle)), and overlapping no built parcel and no parcel
   accepted before it. A candidate that fails is dropped and counted.

So no parcel is made without street frontage: a cut that would make one is refused, and a root
without it is unbuilt. Land that cannot be given a street stays in its parent piece and is built
with it.

### 8.4 The cut of a piece along a line

The line is `axis value = tc` for the rectangle's direction `u`; the other axis measures position
along the line.

1. **Sides.** `s(v) = axis value of v - tc` for every vertex. A vertex with `s = 0` counts as on
   the positive side.
2. **Crossings.** A vertex with `s = 0` is a crossing once for each of its two ring neighbours
   with `s < 0`; twice (the line only touches the ring there) the cut cannot be made. An edge
   whose ends have `s` of opposite strict signs gets one new point: the meeting point of the line
   with *the outline's own edge* when the piece's edge is tagged with an outline edge, else with
   the piece's edge, as an exact fraction rounded once by inward rounding. The new point is put
   into the ring after the edge's start and carries the edge's tag. Because the reference is the
   outline's own edge, a point on a street edge is never more than one rounding inside the street
   line, however often that stretch is cut again.
3. **Pairs.** The crossings are sorted by their lattice points' value on the other axis. Two with
   the same value, fewer than two, or an odd number: the cut cannot be made. The 1st and 2nd, the
   3rd and 4th, and so on are the ends of the cut segments. Each end point exists once and is
   used by the pieces on both sides, so siblings cannot overlap after rounding.
4. **Loops.** Walk every ring edge once: follow the ring; on arriving at a crossing, go along its
   cut segment to the partner (that edge is tagged *cut*) and follow the ring from there.
5. **Clean-up of a loop.** A repeated point is taken out. A spike (an edge that folds back
   exactly onto the one before it) is taken out. A loop with fewer than three points or no area
   is dropped.
6. **Pieces.** A loop of positive area must be a simple polygon, else the cut cannot be made. A
   loop of negative area must hold no cut segment; it is an untouched hole and goes to the
   smallest positive loop that holds all its points. Fewer than two positive loops: the cut
   cannot be made. **Order of the pieces:** negative side first, then by the least other-axis
   value of the piece's cut end points.

### 8.5 Tests of a piece

In this order; the first failure refuses the cut that made the piece:

1. street frontage at least `F`;
2. area at least `W x D`;
3. the building rectangle fits at the piece's tagged street frontage
   ([section 6](#6-the-building-rectangle));
4. for pieces of area at most `Amax`: the rectangle of the piece is not longer than 4 x its width
   (`long^2 x 10^6 <= 4000^2 x short^2`);
5. for pieces of area at most `Amax`: not *thin*. In the frame of the piece's rectangle, on 32
   evenly spaced lines across each axis, a chord shorter than the smaller of `W` and `D` is thin;
   the piece is thin when on either axis thin chords hold more than a fifth of the summed chord
   length;
6. no outward corner sharper than 45 degrees at an end point of the cut: at the vertex `v`, with
   `a` and `c` the nearest polygon vertices before and after it at least 1 m away, an outward
   corner (`cross(v - a, c - v) > 0`) with `dot(a - v, c - v) > 0` and
   `2 dot^2 > |a - v|^2 |c - v|^2` fails.

---

## 9. Built parcels

Rules that hold for both methods:

- A built parcel is passed in as its saved polygon and comes out unchanged, byte for byte.
- No free parcel overlaps a built parcel (exact test).
- **Building on a parcel leaves every other parcel as it was.** When a free parcel becomes built
  and nothing else changes, the other free parcels of the block are the same polygons afterwards.
- After a road edit beside built parcels the free parcels of the block may change (measured:
  about half of them in the strips). This is accepted (decision of 2026-12-05): free parcels are
  previews until built.

### 9.1 Strips

1. Cut the block with no built parcel.
2. Every parcel that shares no area with a built parcel is kept byte for byte.
3. A kept parcel is given up too when a lost neighbour would leave more than 2 mm and less than
   `W` of free frontage beside a built parcel's curb interval.
4. If nothing was lost, stop.
5. Otherwise the free land is the block less the built and kept parcels (the region step of
   [section 9.2](#92-box-split-the-tree-and-the-regions)). Each region that shares area with a
   lost parcel is cut as a block of its own, with dead-end flags passed on.
6. The new parcels, sorted, must be inside the block, overlap no built, kept or earlier new
   parcel, and hold the building rectangle against the block's own street edges.

### 9.2 Box split: the tree and the regions

**(a) The split tree is kept where it can be.** A cut is accepted only if every built parcel
shares area with one piece only, and a piece that is a built parcel ends its branch. So when some
of the split's own parcels are built and nothing else changes, every cut is the cut it was, the
built leaves drop out and the free leaves are byte-identical.

**(b) The region step** takes a leaf that still holds built parcels (they did not fit the tree:
for example after an edit) and makes its free land: the leaf's outer ring minus the built
parcels.

1. **Points made common.** A built parcel's vertex that is not a vertex of the ring, lies
   strictly within the extent of a ring edge, on its line or left of it, and within the lattice
   rounding of it (measured against the outline's own edge when the ring edge is tagged with one)
   is put into that ring edge. In the same way a built parcel's vertex within the rounding of
   another built parcel's edge, on that parcel's outer side, is put into that edge. This never
   changes a built parcel.
2. **Blocked frontage.** For every ring edge that is a street edge and every built parcel: the
   parcel's vertices within the edge's extent, on its inner side and within the blocked frontage
   reach of its line, are taken; if they span more than a point along the edge, the feet of the
   two outermost on the outline's own edge (exact fraction, rounded once) are put into the edge
   and the stretch between them is tagged *blocked*: it is no street frontage for anyone else.
   This keeps a free parcel from counting frontage along a sliver left in front of a built
   parcel.
3. **Edges.** The ring's edges and the built parcels' edges reversed (tag *built*) are directed
   edges with free land on their left. Every edge is cut at every vertex of any ring that lies
   exactly on it. An edge and its exact reverse cancel.
4. **Faces.** From every unused edge walk: at the head of an edge take the unused edge that
   leaves it first clockwise from the way back. Whenever the walk returns to a point already on
   its path, the stretch since that point is closed off as a loop of its own. Positive loops are
   regions (they must be simple, else they are left unbuilt); negative loops are holes and go to
   the smallest region that holds them.
5. Each region starts at its smallest vertex, gets its key and is a new root.

**The hole step.** A region with a hole (built parcels that touch nothing else) is cut along a
line through the hole: for each hole in turn, on the long axis and then the short axis of the
region's rectangle, at the middle of the hole's extent on that axis; the first cut that can be
made is taken and each piece is a new root. If none can be made the region is left unbuilt.

---

## 10. Joined plots

A larger building may take several neighbouring free parcels (decision of 2026-12-04). A joined
plot becomes one built parcel like any other.

### 10.1 Box split

- Every piece of a cut is a node of the split tree, with its parent, key, polygon, a leaf mark
  and a free mark (no built parcel and no hole in it). A leaf has height 0; a piece's height is
  one more than the greatest height of its children.
- **A joined plot is a node above leaf height that is free, with no taken node under it or over
  it**, and in which the wanted building rectangle fits. It is saved as that node's polygon. On
  the next split the tree meets a piece that is exactly that built parcel and stops there, so no
  further rule is needed and every other parcel is unchanged.
- Each cut about halves a piece, so plot sizes go up in steps of about two. With one fine grain
  per land use, plots of the sizes buildings ask for come from joining; the player does not pick
  a plot size.
- **Which node a building takes** is decided by a stable hash, not by chance. The prototype's
  rule, as a starting point: among the free nodes with at least 0.8 of the wanted area in which
  the wanted rectangle fits, the one of smallest area; ties by a hash of the node's key and the
  request, then node order. The final rule belongs to growth and the allocator (`PARCEL-08`).

### 10.2 Strips

Two or three neighbouring parcels along one street may be joined, for buildings such as row
houses. A group must pass all of:

1. none of its parcels is at a dead end;
2. same street side: each parcel begins exactly where the one before ends;
3. same leg: every frontage edge of each parcel on that side lies on one leg (a parcel at a bend
   is out; a corner parcel may join along its own side);
4. it is least: the wanted rectangle fits in no smaller part of the group;
5. summed frontage at most the wanted width plus the profile's greatest width;
6. the union is one simple polygon: edges are cut at every vertex lying exactly on them, an edge
   and its exact reverse cancel, and the rest is one closed walk that visits no point twice;
7. the wanted rectangle fits in the union with only the union's edges on that side and leg as
   frontage.

Parcels are not joined across two rows (street to street).

Row houses appear inside house land by this rule (decision of 2026-12-05); they have no split of
their own. Residential land of medium density, where today's row houses are legal, reads the
houses' profile ([section 5](#5-profiles-and-what-a-building-needs)).

---

## 11. Exact geometry

Every acceptance test is decided in integers and has no tolerance.

| Test | Decided by |
| --- | --- |
| Point in polygon | Winding count along a horizontal line with the half-open rule (an edge counts when it starts at or below the point's height and ends above it and the point is left of it, or the reverse), after first answering "on the outline" when the point lies on an edge. Midpoints are tested in doubled coordinates. |
| Segments cross properly | Each segment's ends are strictly on opposite sides of the other. |
| Segments touch | They cross properly, or an end of one lies on the other. |
| Simple polygon | At least three vertices; no two edges that are not neighbours touch; no two neighbouring edges fold back onto each other (collinear with a negative dot product); no edge of zero length. Either direction. |
| Inside the land | Every vertex is inside or on the outline; no edge crosses an outline edge properly; and for every edge, cut at every outline vertex lying strictly inside it, the middle of each part is inside or on the outline. Without the cut an edge can leave the land between two such vertices unseen. |
| Two polygons overlap (both counter-clockwise) | Two edges cross properly; or two edges run along each other in the same direction over a positive length; or a vertex of one is strictly inside the other; or, for every edge of one, cut at every vertex of the other lying strictly inside it, the middle of a part is strictly inside the other. Without the cut two polygons that meet only at such vertices (a pinwheel) can share area unseen. |
| Inward rounding | Of the four corners of a point's lattice cell, the nearest one that is on the reference edge's line or left of it; ties to the smaller point. If all four are right of the line (the point was more than a cell right of it), the cell's lower left corner. |
| Integer square root | A first guess, then corrected in integers until `r^2 <= v < (r + 1)^2`. |

Number sizes: a block is at most 2 km across and its coordinates are counted from an origin of
its own; cross and dot products of differences stay under `2^44` and their products under `2^88`,
so `i128` holds every comparison except the area comparison of two oriented rectangles
([section 8.2](#82-definitions)), which builds 256-bit products. Where a checked product
overflows, the test answers on the safe side (too near, not valid).

Two of these tests were found faulty during the research and fixed (the cut at vertices in
"inside the land" and in "overlap"); both faults needed generated cases aimed at exact
coincidences to show. The cases are part of the tests to carry
([section 13](#13-tests)).

**As built (`PARCEL-02`, `geom.rs`).** Every row of the table is one function; the 256-bit
comparison is there too (`cmp_products`), ahead of the box split that needs it.

- A middle is tested without a fraction: the sum of the two ends against the polygon in doubled
  coordinates.
- "Overlap" answers "no" at once when the two bounding boxes share no area; this changes no
  answer.
- The cut at vertices is a step of its own in both tests, and takes its cut points in order along
  the edge without a buffer. Cost for polygons of `n` and `m` vertices: `O(n m)`, plus `O(m k)`
  for an edge on which `k` vertices of the other polygon lie. "Simple polygon" is `O(n^2)`, point
  in polygon `O(n)`. No test allocates.
- The tests form plain 128-bit products, which cannot overflow within the block extent. Test
  builds trap integer overflow, and one test runs every function on shapes that span the full
  2 km, 1,000 km from the origin. The sentence above about a checked product
  concerns distance tests of the prototype's earlier rounds; no test of this section forms one.
- The audit and its counts are in [section 13.1](#131-as-built-parcel-02).

---

## 12. Determinism

- **Integers decide.** A parcel is output only after the integer tests of sections 6 and 11.
- **The box split uses integers only.** Its one floating-point operation is the first guess of an
  integer square root, which is corrected in integers.
- **The strips' skeleton uses 64-bit floating point, restricted** (decision of 2026-12-05): only
  addition, subtraction, multiplication, division and square root, in a fixed order, with no
  fused multiply-add. No power function, no trigonometric function (the open-end angle is a
  written constant), no other floating-point library call anywhere in the module. These five
  operations are defined bit for bit by IEEE 754, so the result is the same on every platform.
  The result hashes of [section 13](#13-tests) are checked on every platform the game is built
  for. If a difference ever shows, the fallback is a skeleton in exact fractions (edge directions
  rounded once to a fixed fraction, events in wide integers).
- **No random stream.** Widths and cut places are hashes of stable keys and positions.
- **Order independence.** The result does not depend on where an outline starts, its direction,
  the side labels, the thread count or the order in which blocks are cut.

---

## 13. Tests

A port carries these, in this order of importance:

1. **Two independent checks of every result:** the kernel's own checker with the exact tests of
   section 11 (no overlap between parcels or with built parcels, nothing outside the land, simple
   polygons, frontage, the building rectangle), and a separate check that shares no code with the
   kernel (the prototype's used a general geometry library in floating point with a 1 mm2
   tolerance; the game's measures areas by slabs, [section 13.1](#131-as-built-parcel-02)).
   During the research the kernel's own overlap test was wrong for three rounds and
   no count was affected, because the separate check never shared it.
2. **Real blocks.** A fixed set of block outlines with their street edges, with the count of
   parcels and a geometry hash per block and per list. The prototype's full set was 15,362 blocks
   of four Finnish cities; the repository carries a chosen subset (`PARCEL-02`).
3. **Generated blocks,** from a seeded generator: convex, star-shaped, wedge and rectangular
   blocks up to 800 m, with inserted collinear and near-collinear vertices and edges of 1 to
   50 mm, ring sectors and wavy streets sampled every 0.5 to 4 m; every case with a third of its
   parcels built and then an edit (a vertex moved by up to 2 m, or a street edge turned into no
   street, or, one time in three, nothing). The generator makes no dead ends.
4. **A deliberately broken build** (the built-parcel and final tests removed) must be caught by
   both checks.
5. **The audit of the exact tests** against an independent answer on small lattice polygons where
   coincidences are common, including the pinwheel pair that must overlap and the block on which
   an edge left the land between two outline vertices.
6. **Determinism:** each block cut twice, on several threads, in reverse order, and with the
   outline rotated, reversed and relabelled: the same hash.
7. **Built parcels:** a third of a block's parcels built and every edit of the locality test
   applied: built parcels byte-identical; with no edit, every other parcel unchanged. Also, not
   run in the research: a block cut by one method, a third of its parcels built, then cut by the
   other method ([section 2](#a-block-with-more-than-one-land-use)).
8. **Platforms:** the result hashes equal on every build platform.
9. **For the eye:** picture sheets of a fixed random sample of blocks and of the worst blocks by
   empty land near a street, real plots beside the split's parcels, with thin, long and very
   large parcels marked. Numbers did not find the faults a person found on these sheets.

Geometry hash, for reference: per block, FNV-1a (64 bit) over one text line per parcel in output
order; per list, FNV-1a over the blocks' hashes in list order. The line is written out in
[section 13.1](#131-as-built-parcel-02).

### 13.1 As built (`PARCEL-02`)

All of this is in `rust/src/simulation/parcels/` and `rust/tests/data/parcels/`. Records are of
2026-12-05, branch `parcel-02`.

**The geometry hash.** One line per parcel:
`[ax, ay]|s0|s1|pieces|built|kk|x,y;x,y;...;` and a line feed. `[ax, ay]` is the parcel's anchor
(with a space after the comma), `s0` and `s1` its frontage interval, `built` the word `true` or
`false`, `kk` the kind's letter twice, then every polygon vertex. All numbers are decimal.

| Parcel | Letter | Anchor | `s0`, `s1` | Pieces |
| --- | --- | --- | --- | --- |
| Strips | `R` | the start vertex of its street side | where its frontage starts and ends, as lengths along the side | pieces of frontage it was joined from |
| Strips, at a dead end | `Y` | as above | as above | as above |
| Box split, and a piece of a re-cut strips parcel | `Q` | the polygon's first vertex | 0, and its street frontage by geometry | 1 |
| Built | `P` | `[-9223372036854775808, -9223372036854775808]` | 0, 0 | 0 |

Built parcels, when a result lists them, follow the free ones. A list's hash is FNV-1a over the
blocks' hashes, each written as 16 lower-case hexadecimal digits with nothing between them. The
hash of a block without parcels is that of an empty text, `cbf29ce484222325`.

**The test blocks** (`blocks.txt`, 299 blocks, 17,179 vertices, 0.3 MB). Outlines, edge kinds and
street side labels only; no surveyed plots. The choice, fixed:

- every named block of the research: its two lists of named regression blocks (10 and 13 blocks,
  one in both), the 43 blocks on which the street-stub rule acts, and the two blocks named for
  the industry and city profiles, 67 in all. Two of them are made up, not surveyed: a block
  inside a bend of 60 m radius, and the block on which an edge left the land between two outline
  vertices;
- a sample by block kind and city: from each of the prototype's five lists (house, industry,
  shop, city and inner-city blocks) and each of the four cities, the first blocks in the order
  of `mix(FNV-1a(file name))` that are not chosen yet: 30 house blocks per city, 8 industry, 8
  shop and 8 city blocks per city, and 16 inner-city blocks (all of Helsinki).

By city: Tampere 79, Helsinki 77, Espoo 72, Kuopio 69, made up 2. A block's key is the
prototype's: `mix(mix(district) ^ mix(block ^ mix(FNV-1a(city code))))`. Side keys are made from
coordinates ([section 3](#3-from-roads-to-blocks)), and no dead end is marked: the prototype
guessed dead ends from the outline's shape ([section 7.2](#72-preparation)), and that guess
comes with the strips (`PARCEL-04`). All 299 blocks pass `Block::new` and have simple outlines.

**The prototype's results** (`expected.txt`): per block and per list the parcel count and the
geometry hash, for the four profiles of [section 5](#5-profiles-and-what-a-building-needs).
These are the bars of `PARCEL-03` (the three box-split columns) and `PARCEL-04` (the strips):
the same counts and hashes, block by block. `$PROTOTYPE` is the research prototype's driver,
kept outside the repository; `$BLOCKS` a list of the 299 blocks' prototype fixtures in the order
of `blocks.txt`. Profile values are `id,middle,spread,W,greatest,depth,D` in millimetres and the
greatest area in square metres.

```bash
$PROTOTYPE hash --list $BLOCKS --v2 --least-depth 18000 --v9-strips
$PROTOTYPE hash --list $BLOCKS --profile-values 12,31000,6290,24710,53107,39000,15000 --v2 --v8-box --v7-area 1300
$PROTOTYPE hash --list $BLOCKS --profile-values 13,32100,7950,21100,50100,55000,27500 --v2 --v8-box --v7-area 2000
$PROTOTYPE hash --list $BLOCKS --profile-values 16,46700,17300,23350,90800,65000,32500 --v2 --v8-box --v7-area 2200
```

| Profile | Method | Blocks | Parcels | List hash |
| --- | --- | --- | --- | --- |
| Houses | strips | 299 | 3,348 | `440f3f8be3bdb5a2` |
| City centre, apartment blocks | box split | 299 | 1,672 | `22bfc6e063e55eb7` |
| Industry | box split | 299 | 1,468 | `5939bb87f5105848` |
| Shops | box split | 299 | 1,216 | `8a8a307f6249be5f` |

The prototype's own checker counted no fault in any of the 1,196 results. The first command with
the house profile is the prototype's default profile (id 1, middle 23 m, spread 5 m, `W` 14 m,
greatest 40 m, depth 40 m) with `D` set to 18 m.

**The prototype's parcels** (`outputs.txt`): for 40 of the blocks (the 12 of the group `named4`
and the first four of every other group, in file order) the strips result and one box-split
result (`$PROTOTYPE run ... --out $ARTIFACTS`): 80 results, 669 parcels (444 strips, 3 at a dead
end, 222 box split). A test recomputes each hash from the stored parcels (80 of 80 equal to the
prototype's, and the four list hashes from the 1,196 block hashes), and puts each result through
both checks, as stored and again with a hashed third of its parcels marked built: no fault. The
hash line of a built parcel was compared with the prototype's on 12 results with 35 built
parcels (surveyed plots, so not stored): equal.

**The kernel's checker** (`check_parcels`). Per parcel: at least three vertices, simple,
counter-clockwise; inside the land. Per free parcel: street frontage of at least `W`, or the
drive width at a dead end. As in the prototype a strips parcel's frontage is read as the kernel
states it (`s1 - s0`) and a box-split parcel's is measured by geometry
([section 6](#6-the-building-rectangle)). Per pair: no shared area, counted apart for two free
parcels, a free and a built one, and two built ones (a fault of the input, not of the split).
The building rectangle joins it with `PARCEL-03`.

**The separate check** (`slab_check.rs`, test support). The plane is cut by a horizontal line at
every vertex height and at every height where two edges cross. Inside one slab no edge starts,
ends or crosses, so the land between two neighbouring edges is a trapezoid lying wholly inside
or outside each polygon; the sums give the area two polygons share, the area of one outside the
other, and the area a polygon covers beyond its signed area (it crosses itself or runs
clockwise). 64-bit floating point with addition, subtraction, multiplication and division only;
tolerance 1 mm2. It shares no code with the exact tests and must not call them. It was chosen
over a geometry library to add no dependency. It cannot see a fault without area (a polygon that
touches itself, a spike).

**Faulty results made by hand**, one per class, each caught by the checker, and those with area
also by the separate check: two parcels that share a metre of land along their side; the pinwheel pair; a parcel reaching
past the land's edge; the parcel whose edge leaves the land between two outline vertices (a few
square millimetres); a bow tie, a clockwise polygon, a spike and a two-point polygon; a free
parcel on a built one; frontage one millimetre short (strips, dead end, box split) and a parcel
with no street. A deliberately broken split (item 4) needs a split: it is carried by `PARCEL-03`
and `PARCEL-04`.

**The two historical faults are pinned.** With the cut at vertices taken out of "inside the land"
in a scratch build, three tests fail: the block on which an edge left the land (the exact test
alone, and through the checker) and the audit. With it taken out of "overlap", three fail: the
pinwheel pair (alone, and through the checker) and the audit.

**The audit** (`tests.rs`; seeds 41 and 42). Two families, each answer of the exact tests set
against the measured area:

- *Lattice pairs:* two polygons of 3 to 7 vertices with coordinates of 0 to 8 units, by four
  makers (two free polygons; the second built on the first's vertices, edge points and edge
  lines, in drawn order or ordered round its centre; a pinwheel under a random shear, turn and
  scale). A unit is a metre, so any area such a pair really shares is far over the tolerance and
  the comparison is strict.
- *Polygons on generated blocks:* a generated block of at most 80 vertices as land, and a
  polygon of 3 to 6 points taken from the land's vertices, points of its edges rounded inward,
  the same moved by up to 2 mm, middles of two vertices and free points. Coordinates are those
  of real blocks.

An answer "apart" or "inside" must be measured under 0.01 mm2. An answer "shares area" or "not
inside" must be measured over 1 mm2; on the second family, where real slivers under 1 mm2
exist, such an answer with a smaller measured area is *in the band* and is not judged by the
separate check.

| Family | Cases | Polygons, simple | Pairs of simple polygons | Share area | Inside (either way) | The old tests wrong: overlap, inside | In the band | Disagree |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Lattice pairs | 120,000 | 221,851, 180,918 | 79,067 | 72,837 | 12,732 | 10,065, 17 | 0 | **0** |
| Polygons on generated blocks | 30,000 | 48,452, 48,238 | 24,012 | 23,918 | 7,034 | 0, 2 | 1,284 | **0** |

Each pair gives three answers (overlap, and inside each way), 309,237 in all. The band was then
closed by other means: the slab method run again in exact fractions (a scratch tool, not in the
repository) on all 24,012 pairs of the second family agrees with all 72,036 exact answers, the
1,284 in the band included (their true areas run down to 2.5e-8 mm2). "Simple polygon" is
audited one way only: a polygon it calls simple has no area defect. A sweep of 6,000 and 1,500
cases runs in the default suite; the full one is an ignored test with its counts recorded in the
code:

```bash
cd rust && cargo test --lib simulation::parcels::tests::audit_sweep_full -- --ignored
```

**The generator** (`generate.rs`, test support). A port of the prototype's: the same stream
(splitmix64, per case `mix(seed) ^ mix(case x 0x2545F4914F6CDD1D)`) gives the same blocks, built
parcels and edits. Compared with the prototype's own dump of seed 71, cases 0 to 2,999: the 28
skipped cases, all 2,972 blocks, all 2,779 edited blocks and all 17,811 built parcels carried
over an edit are equal. Sine and cosine are computed in the generator by the four basic
operations, not taken from the platform's library, so a seed gives the same blocks on every
platform; a fingerprint of 400 cases is pinned in a test. The prototype drew values for rules it
later dropped; the port makes those draws and throws them away, to stay in step.

**Run record** (2026-12-05). `cargo test --lib simulation::parcels`, test profile: 46 tests
pass and the full sweep is ignored, 0.24 s. The full sweep alone, test profile (integer overflow
trapped): 4.9 s. `cargo test --release --lib simulation::parcels -- --include-ignored`: 47 pass,
the full sweep with the same counts, 5.3 s.

---

## 14. Evidence from the research prototype

Measured on survey blocks of Kuopio, Tampere, Espoo and Helsinki (contains data from the National
Land Survey of Finland Cadastral Index Map, 12/2026, and Topographic Database, 11/2026). None of
it was measured on the game's roads. These are design evidence, not acceptance of game code.

| Property | Strips, 2,147 house blocks | Box split, seven lists of city, industry and shop blocks |
| --- | --- | --- |
| Overlapping parcels, parcels outside the land, invalid polygons (two checks; also on all 15,362 blocks and with built plots) | 0 | 0 |
| Parcels in which the building rectangle does not fit | 0 of 19,669 | 0 |
| Parcels against real plots | 19,669 against 20,481, of which about 18,600 have a street | 0.87 to 1.14 of the real count |
| Land in parcels | 0.86 | 1.00 |
| Land empty though a street is within 40 m | 3.6 % | 0 |
| Thin or long parcels; very large parcels | 1.0 %; 0.8 % | 2 to 12 %; 4 to 13 % |
| Built parcels under edits | byte-identical | byte-identical |
| Other parcels when one is built | all unchanged | all unchanged |
| Parcels changed by a 1 m move of one outline vertex | 27 % | 26 to 40 % |
| Free parcels changed by a street edge turning into no street, a third built | 48 % | 1 to 8 % |
| Time per block, one thread, median / worst | 128 us / about 11 ms | 47 to 89 us / under 5 ms |
| Generated cases through both checks, with built parcels and an edit | 1.0 million, none failing | 0.3 million, none failing |

What the research settled, in short:

- Rules that give each parcel one depth and keep it away from other streets by distance tests
  (five rounds) were safe but left a seventh of the land unbuilt; the skeleton strips with the
  same safety rules fill it.
- The 2012 paper's skeleton method as written leaves 27 % of parcels without a street on these
  blocks, because it takes every block edge for a street; its box split is the worst of the
  methods on house blocks and the best on industry and shop blocks.
- Road class does not predict which street a real corner plot faces and gains no plots.
- Separate limits (least depth, sharp corner, curb length) refused good plots and passed bad
  ones; the building rectangle replaces them.
- With plots arriving in mixed order, one fine grain with joining gives a land use a mix of plot
  sizes nearer the real one than one plot size per block does. Largest-first arrival is the worst
  order.
- With the house floor at 14 x 18 m, none of the four present house models fits with 4 m gaps on
  11.8 % of parcels, and with 2 m side gaps on 3.5 %. Raising the floor until every house fits
  costs a tenth to a fifth of all parcels.
- Today's two factory lots fit a fine-grain piece about once in six and a piece one cut up about
  five times in six.
- Joining two or three house parcels gives a site for a row house (40 x 24 m) on 69 % of house
  frontage.

---

## 15. Open questions

The user decided rows 1, 2, 6 and 8 to 14 on 2026-12-05. A decided row stays here with its
answer, because other sections and the roadmap cite rows by number.

| # | Question | Standing |
| --- | --- | --- |
| 1 | **A block painted with two land uses.** The split takes one profile per block. Paint edges are ragged at 2 m. | **Decided:** one cut per block by the land use with the most paint; each parcel takes the land use painted at its building rectangle's centre ([section 2](#a-block-with-more-than-one-land-use)). Open inside it: the test of built parcels across the two methods (`PARCEL-09`). A division along rows is not planned. |
| 2 | **A road edit that would cut into a built parcel.** The split can only refuse. | **Decided:** as today when a road edit meets a building: the building goes, the parcel is released and the preview shows the count; explicit sites refuse the edit ([section 3](#3-from-roads-to-blocks); `PARCEL-10`). |
| 3 | **Deep land no street reaches** stays unbuilt until the player adds a street. Dead-end plots soften this. | In force. Rear plots reached by a drive strip are not planned. |
| 4 | **Blocks 40 to 55 m across** come out as two shallow rows where some real blocks have one row of through plots. | Left as it is; the stroke along one road side lets the player choose one row. |
| 5 | **Curb sampling step** on curves, and the cost it sets (finely sampled curbs cost several times more per parcel). | Open. To be fixed with `PARCEL-06`. |
| 6 | **The order in which buildings ask for plots**, which decides how well joining mixes sizes. | **Decided:** today's growth order is kept. It is measured in `PARCEL-08` and changed only if joining then mixes plot sizes badly. |
| 7 | **The plot recipe:** how a building, its drive, parking and yard are laid out inside a parcel that is not a rectangle. | Direction decided: lots in metres first, generated plots later ([section 18](#18-the-plot-inside-a-parcel)). Untested (`PARCEL-11`, `PARCEL-13`). |
| 8 | **Which land uses exist.** Today there are nine profiles: residential, commercial and industrial, each at low, medium and high density, and density is read outside zoning (household cars, demand per use). | **Decided:** the nine stay as the paint values and as what other systems read; each maps to a method and a profile ([section 5](#5-profiles-and-what-a-building-needs)). Open inside it: the values of each profile, and the confirmation that residential medium shares the houses' cut (`PARCEL-07`). |
| 9 | **Buildings much smaller than a land use's grain** (a kiosk on shop land). Today a building keeps exactly its declared plot and a larger lot is trimmed (`ZONE-21`). Joining only goes up the split tree. | **Decided:** no parcel is cut again. The grain of a land use is its smallest building's need; a smaller building takes a whole parcel and the rest is its yard ([section 5](#5-profiles-and-what-a-building-needs)). |
| 10 | **Land kept empty.** Today a "Free" parcel reserves roadside land and grows nothing. | **Decided:** a paint value "keep empty" that zones nothing and is not overwritten by block fill ([section 2](#paint-that-zones-nothing); `PARCEL-09`). |
| 11 | **Paint under a road.** Today a road takes the paint it covers and road undo gives it back. | **Decided:** paint stays where it is and is inert under a road; no road edit writes paint and no undo restores it ([section 2](#2-what-the-player-does); `PARCEL-10`). |
| 12 | **Corner buildings.** Today corner assets (`corner_side`) grow only on a corner lot of exactly their size, and a corner building records its side street. | **Deferred.** No shipped asset declares `corner_side` (2026-12-05); three shop models are corner-shaped and are placed like any other asset. Any building may take a corner parcel. The test of a corner asset's need is designed when the first asset asks for it; a parcel already knows its second street, so nothing in the split has to change for it. |
| 13 | **Road-tool help for block depth.** Today "Snap to zoning grid" spaces parallel roads by whole cells. | **Decided:** the snap goes with the grid (`PARCEL-12`) and nothing replaces it inside the parcel project. A guide at two plot depths of a chosen land use, on the road tool's existing guide lines, is `PARCEL-15`, to be decided after play on real parcels. |
| 14 | **Parks, and land in no parcel.** A parcel is a building plot. | **Decided:** land of a painted block in no parcel is green by default and carries no state; a park is a paint value and a region defined by the paint, never a parcel, cosmetic for now ([section 2](#paint-that-zones-nothing)). Paths, furniture and an effect on the simulation: `PARCEL-14`. |

---

## 16. Phases

No split is implemented yet; `PARCEL-02` built the foundation. The order below keeps every phase
before the last invisible to the player: cells and today's tools stay live until `PARCEL-12`.

| Phase | Roadmap | Content |
| --- | --- | --- |
| 1 | `PARCEL-01` | This document and the inventory of what today's zoning does ([section 17](#17-what-the-old-system-does-and-where-it-goes)). Done 2026-12-05. |
| 2 | `PARCEL-02` | Exact geometry, both checks, the test blocks and the generated blocks. Built 2026-12-05 ([section 13.1](#131-as-built-parcel-02)). |
| 3 | `PARCEL-03` | The building rectangle and the box split, with built parcels and the split tree. |
| 4 | `PARCEL-04` | The strips, with the restricted floating point and the platform check. |
| 5 | `PARCEL-05` | Joined plots in both methods. |
| 6 | `PARCEL-06` | Blocks, street sides, keys and dead ends from the road graph; which road sides count as street (sidewalk rule, no-build flag, bridges, tunnels); curb sampling; block cache, invalidation and deferred work; the performance contract. |
| 7 | `PARCEL-07` | Profiles; lots in metres: each asset states its need as its authored site's rectangle, the cell lots go, every shipped asset is re-trimmed; the asset editor's side of it. |
| 8 | `PARCEL-08` | Allocator and growth on parcels: identity and order of parcels as growth's keys and seeds; how a building finds a parcel or a joined plot; explicit sites, fields and extraction areas as built land; grace, removal and release; the save of built parcels. |
| 9 | `PARCEL-09` | The paint raster with the nine land uses, "keep empty" and "park"; the three gestures; the preview; a block with two land uses. |
| 10 | `PARCEL-10` | Road edits over built and painted land: a covered built parcel loses its building, paint is inert under a road. |
| 11 | `PARCEL-11` | An asset's authored site placed whole in a parcel (stage 1 of [section 18](#18-the-plot-inside-a-parcel)); ground under a plot; rendering of parcels and paint; green land in no parcel and the first planting of parks. |
| later | `PARCEL-13` | Generated plots: drive, parking, outbuildings and yard laid out per parcel by recipe (stages 2 to 4 of [section 18](#18-the-plot-inside-a-parcel)). Outside the parcel implementation; may follow `PARCEL-12`. |
| later | `PARCEL-14` | Parks beyond planting: paths and furniture by recipe, and an effect on the simulation when a system exists to read it. |
| later | `PARCEL-15` | A road-tool guide at two plot depths of a chosen land use, in place of "Snap to zoning grid". Decided after play on real parcels. |
| 12 | `PARCEL-12` | Removal of the old zoning: the parcel workflow, the road-generated cells, their tools, saves, tests and documents; new scenario, benchmark and frozen-stock cities and their recorded baselines. |

---

## 17. What the old system does and where it goes

Today's zoning has two workflows, both live and both reachable by the player. In **Parcels** the
player places rigid rectangles on a road side, singly, as a dragged run or on both sides of a
road at once (`ZONE-01`, `ZONE-03`). In **Cells**, the default, every eligible road side
generates six rows of 10 m squares, the player paints them, and painted cells are cut into lots
from the installed assets' lot sizes (`ZONE-04` and later). A cell lot is stored as a
`ZoningParcel` in the same store as a placed parcel, and every building, demand action, yard and
hiring input names its lot by `ParcelId`; id 0 means "placed by the player". About 21,000 lines
of Rust in `simulation/zoning/` (a third of them tests), 1,300 lines of GDScript and shader, and
some 5,000 lines of `zoning.md` describe it.

The table is the checklist for the replacement. "Kept" means the behaviour must hold in the new
system, by the same or new means; "goes" means it is dropped on purpose.

| What today's zoning does | Standing in the parcel system | Phase |
| --- | --- | --- |
| **Profiles:** nine built-in profiles (three zone types by three densities), `ZoneType`, `ZoneDensity`, palette colours, greyed "unstocked" profiles | Kept: the nine stay as land uses, palette values and what other systems read; each maps to a method and a profile ([section 5](#5-profiles-and-what-a-building-needs)). Stocked-profile greying is kept. | `PARCEL-07` |
| **Legality:** an asset is legal on a lot when the profile accepts its zone type, density and tags | Kept, plus "its need fits the parcel". | `PARCEL-07`, `PARCEL-08` |
| **Parcel tool:** single, run and both-sides placement of rectangles, gap and size settings, rezone drag | Goes. The stroke along a road side takes its place for zoning a street. | `PARCEL-09`, `PARCEL-12` |
| **"Free" parcels** that reserve land and grow nothing | Replaced by the paint value "keep empty" ([section 2](#paint-that-zones-nothing)). | `PARCEL-09` |
| **Cell generation:** six rows of 10 m squares, shared lattices, curb frames saved per road, curve groups, ownership and support rules, seams | Goes entirely. Blocks and the split replace it. | `PARCEL-06`, `PARCEL-12` |
| **Paint pins geometry:** painted and claimed cells keep lattice frames alive; a cache must equal what a load would generate (`ZONE-27` to `ZONE-29`) | Goes: paint is not an input of geometry. The contract that stays is "a save continues exactly as the running game": free parcels are a pure function of saved state. | `PARCEL-06` |
| **Cell tool:** Cell, Marquee, Fill and Brush selectors; paint or erase; preview equals commit; cancel rules; gesture undo | Replaced by brush, block fill and the stroke along a road side on the ground raster. Preview equals commit, the cancel rules and gesture undo are kept. | `PARCEL-09` |
| **Lots from painted cells:** frontage runs, the exact cut, "lots never move", lot ids rising along a run | Replaced by the split. "Built parcels never move" is kept; an order of free parcels that growth can rely on is kept ([sections 7.3](#73-order-of-work) and [8.3](#83-order-of-work), output order). | `PARCEL-03` to `PARCEL-05`, `PARCEL-08` |
| **Lot sizes come from the installed assets;** the size list is saved; a pack change retires unsupported empty lots; occupied footprints never move | Kept in a new shape: plot needs come from the assets. Free parcels are derived, so a pack change re-derives them and nothing is saved for it. Built parcels never move. | `PARCEL-07` |
| **A building keeps exactly its declared plot;** a larger lot is trimmed (`ZONE-21`) | Goes: a building takes a whole parcel or joined plot, and the land its site does not use is its yard ([section 5](#5-profiles-and-what-a-building-needs)). | `PARCEL-08`, `PARCEL-11` |
| **Released lots:** a lot whose building leaves returns to free paint and is cut again; a road edit's demolitions keep the lot for the edit to take | Kept: a built parcel whose building leaves stops being saved and its land is free land again. | `PARCEL-08`, `PARCEL-10` |
| **Parcel id as identity and seed:** asset and colour choice with `build_generation`, the home seed, workforce order, hiring owners, queued project keys, sort tie-breaks; storage order is saved; id 0 means placed by the player | Kept. Built parcels need an id with the same roles, `build_generation`, and a saved order; id 0 keeps its meaning. Free parcels need a stable key and order for growth's candidates. New ids and a new order change every city's growth and every recorded fingerprint. | `PARCEL-08` |
| **Corner lots and corner assets;** the side street of a corner building; walls that meet a road refuse an asset; hedges at a corner | Corner assets are deferred: none is shipped ([section 15](#15-open-questions), 12). Kept as behaviour: any building may take a corner parcel, walls that meet a road refuse an asset, hedges at a corner. | `PARCEL-08`, `PARCEL-11` |
| **Freight gates:** an asset is refused where its kerb cut reaches into a junction (`ZONE-19`, `ZONE-23`) | Kept; it is a test of the asset on the parcel, not of the split. | `PARCEL-08` |
| **Reservations between the two workflows** | Goes with the two workflows. | `PARCEL-12` |
| **Explicit sites, fields and extraction areas** block zoning, take zoned land when placed, and refuse roads; placed buildings need a sidewalk | Kept. In the split they are built land inside a block ([section 9](#9-built-parcels)), with id 0. | `PARCEL-08`, `PARCEL-10` |
| **Roads take zoned land:** every road edit removes the lots, buildings and paint it newly covers; plotted land refuses the edit; previews show the count | Kept for buildings and built parcels, and explicit sites still refuse the edit ([section 3](#3-from-roads-to-blocks)). Paint is not removed: it stays and is inert under the road ([section 2](#2-what-the-player-does)). | `PARCEL-10` |
| **Re-lay with inherited paint;** per-edit release scopes; road undo returns paint | Goes: paint stays on the ground and is never written by a road edit. | `PARCEL-10` |
| **Split, merge and reversal of a road keep lots and repair their road reference** (`ZONE-18` open) | Kept in a new shape: a built parcel is a polygon and needs no road reference to exist; its frontage is found from the block. Street-side keys must survive splits and merges. | `PARCEL-06`, `PARCEL-10` |
| **Which road sides zone:** the sidewalk rule, the no-build flag and the road type's zoning flag, bridges and tunnels and their approaches, "land over a bore is free", `sidewalk_under_door` | Kept unchanged. They decide which outline edges are street edges. These rules are documented only in `zoning.md` today and must move with them. | `PARCEL-06` |
| **Terrain:** zoning never changes terrain; the parcel tool refuses lots the site solver fails; cells read no terrain and a lot no design can build on stays empty without a message (`ZONE-25`) | Kept: the split reads no terrain and changes none; the site solver decides at growth. The refusal reason should be shown. | `PARCEL-08`, `PARCEL-11` |
| **Allocator and demand:** candidate discovery and its order, `resolve_slot` checks, claim and release, the occupancy log and revisions demand reads, three days of grace after an incompatible repaint, immediate removal causes, redevelopment reroll, level changes on the same lot, queued spawns that revalidate, memoised refusals | Kept as behaviour on new records. | `PARCEL-08` |
| **Save:** parcel records, cell frames, reserved cells, curve guides, road alignments, lot coverage, the pending lot queue, the lot size catalog; load validation and quarantine | Replaced: the paint raster and the built parcels with their ids, order and generations. Load validates built parcels against the roads and each other. Saves load only at the current version ([`simulation.md`](simulation.md), `SAVE-14`), so no migration is written. | `PARCEL-08`, `PARCEL-09`, `PARCEL-12` |
| **Ground mask:** cells, lots and the paint preview tint the ground, per 512 m chunk, as a 2 m index mask and exact rectangles; refresh rules; the 2 km ring; shown with several tools | Kept as a look, redrawn: the paint raster has the mask's own resolution; parcels are polygons, not rectangles. | `PARCEL-11` |
| **Demolition outlines** on hover | Kept, as polygons. | `PARCEL-10`, `PARCEL-11` |
| **Road tool:** "Snap to zoning grid"; the tool's own copy of the cell store; land per 512 m chunk for hovers | The snap and the copy go; a depth guide is a later row (`PARCEL-15`; [section 15](#15-open-questions), 13). Land for hovers is kept. | `PARCEL-10`, `PARCEL-12` |
| **Deferred lot plans:** a road commit's lot plan runs as a job and is adopted next frame or before any edit, save or growth; the pending queue is saved in service order | Kept as a requirement: growth must read the same parcels in a loaded game as in the running one. | `PARCEL-06` |
| **Performance contracts** of the cell system: pinned ceilings, heap budgets, overlay budgets, "idle is free", products bitwise equal at 0, 10k and 30k background | Replaced by a contract of the same kind for blocks: cost follows the edited blocks, not the city; idle is free. The numbers are set in `PARCEL-06`. | `PARCEL-06` |
| **Gesture rules that live in GDScript** (`CODE-34`) | Go; the new tool's decisions are made in Rust from the start. | `PARCEL-09` |
| **Agent tools:** lot counts and verdicts; street scenes that place a zoned asset on a lot of exactly its size at a road station | Kept: tools need a way to put one building on an exact plot at a station. | `PARCEL-08` |
| **Fixtures built on cell paint:** the growth scenarios, the populated and frozen-stock cities, the locality fixtures, parking digests, engine fingerprints and renderer goldens | Rebuilt on the new system; every recorded baseline changes once. | `PARCEL-12` |
| **Open zoning rows** (`ZONE-12`, `ZONE-17`, `ZONE-18`, `ZONE-19`, `ZONE-24`, `ZONE-25`, `ZONE-30`) and rows that exist because of cells (`PERF-16`, `PERF-21`, `CODE-34`, `ROAD-110` and others) | Each is closed, superseded or carried over when its subject is replaced; none is worked on for the cell system unless the shipped game needs it. | `PARCEL-12` |

---

## 18. The plot inside a parcel

**Direction (the user, 2026-12-03 and 2026-12-05): what stands on a parcel is placed
procedurally.** Today an asset is authored on a lot of whole zoning cells with its drive, parking,
paving and yard fixed in the manifest, and variants exist only because lots differ (left and
right versions, setback versions). A parcel is a polygon of free width and depth, so a fixed
authored site no longer fills it. The cell lots go; the site is laid out per parcel.

Nothing in this section is implemented or prototyped. It records the design from the research.

**Scope (the user, 2026-12-05): generated plots are outside the parcel implementation; the cell
lots go within it.** The order is:

1. **Lots in metres** (`PARCEL-07`). An asset keeps its whole authored site and states its need
   as that site's rectangle in metres, trimmed tight. Its site is placed in a parcel as one rigid
   piece (`PARCEL-11`). The parcel system ships with this.
2. **Generated plots** (`PARCEL-13`, a later track of its own): the stages below.

The split is the same in both; only the size of the rectangle an asset asks for differs. What
that size costs, measured on the research prototype's house blocks:

| A house needs | Parcels, share of real plots | Land in parcels | Blocks with no parcel (of 2,147) |
| --- | --- | --- | --- |
| 20 x 30 m (today's ordinary house lot of 2 x 3 cells) | 0.61 | 0.72 | 191 |
| 20 x 20 m (today's smallest house lot, the corner versions) | 0.74 | 0.76 | 32 |
| 18 x 21 m | 0.85 | 0.83 | 21 |
| 16 x 19 m | 0.91 | 0.85 | 9 |
| 14 x 18 m (the building alone with its gaps; needs generated plots) | 0.96 | 0.86 | 8 |

So trimming the authored sites off the 10 m grid is worth most of the difference: a house site
of about 16 to 18 m by 19 to 21 m gives 0.85 to 0.91 of the real plot count where a 2 x 3 cell
lot gives 0.61. How tight each asset's site can be cut is not known until the assets are
re-trimmed; these rows are rectangle sizes that were run, not sizes of trimmed assets.

**A recipe, not a search.** A layout found by search has no cost bound and no guarantee. The plot
is built by a short fixed list of steps, each placing one thing in a rectangle worked out from
the parcel, with no retry. Whether a recipe fits a parcel is known before the building is chosen:
it is the building-rectangle test of [section 6](#6-the-building-rectangle) with the recipe's
rectangle, and the rectangle found is where the recipe starts.

**What is authored and what is generated:**

| Part | Source |
| --- | --- |
| The building: its model, door, walls, the walk from the door | Authored per asset, rigid. Capacity stays on the building, never on the plot's size. |
| Where the building stands in the parcel | Generated: on the building line, sideways within the slack and mirrored, by hash. |
| The drive from the curb | Generated: a straight strip in a band reserved first along one side; at a corner the side away from the junction. |
| Parking places | Generated at the end of the drive, in a fixed order so saved indices stay stable. |
| Garage or carport | Generated: a shell over a parking place. The simulation still sees a parking place. |
| Outbuildings, hedges and fences, planting | Generated in the land left over; skipped where they do not fit. |
| Ground | A pad under the building; drive and yard follow the graded slope. |

For a house the steps are: take the rectangle; reserve the drive band; reserve the front strip;
place the building on the building line with its side gaps (4 m, or 2 m on a tight plot); place
the parking; fill the rear; hedge and plant. For shops the same scheme places the building on or
behind the street, parking rows in whole modules and a delivery stop. For industry the truck
yard (hall, docks, apron, routes) is the rigid authored part and the recipe places it with its
gate.

**Rules it must keep:**

- Every choice is a hash of the parcel's id, its build generation and the step's name; nothing is
  random and nothing is saved beyond what is saved today.
- The simulation receives what a site gives it today: one door, a driveway on the front line,
  parking places with their approach, surfaces, the support footprint, hedge edges and planting
  polygons ([`buildings.md`](buildings.md), [`entrance_and_exit.md`](entrance_and_exit.md),
  [`traffic.md`](traffic.md)). Only their source changes.
- The cost per plot is the number of steps, fixed per recipe.
- Changing a recipe's numbers changes existing plots of that recipe, as an asset's lot change
  does today (`BUILD-08`).
- Every building kind is tested on slopes.

**Stages**, each usable alone: (1) today's whole authored site placed in a parcel as one rigid
piece, so parcels can ship before recipes (`PARCEL-11`); then, in `PARCEL-13`: (2) the building splits from its drive and parking and
the recipe generates those, houses first; (3) shops with generated parking rows; (4) industry
round an authored yard.

