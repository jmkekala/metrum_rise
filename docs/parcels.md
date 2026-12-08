# Parcel System

This document owns the design and contract of the parcel system: how painted land between roads
is split into parcels, which parcels are valid, how built parcels stay fixed, and how a building
takes the room it needs. Update it when any of that changes.

**Status (2026-12-05): planned; accepted by the user as the contract for the rounds
`PARCEL-02` onward. Nothing here is called by the running game.** The foundation of `PARCEL-02`
(the shared types, the exact tests, the two checks, the test blocks) is built in
`rust/src/simulation/parcels/`, with `PARCEL-03` the building rectangle and the box split, and
with `PARCEL-04` the strips (their check on the release platforms is open). The system is to
replace the whole of today's zoning ([`zoning.md`](zoning.md)): both the parcel workflow of its
sections 1 to 10 and the road-generated cells of its section 11, and the paint tool with them.
Until the last phase lands, `zoning.md` stays the live contract of the shipped game. Work is
tracked as `PARCEL-01` to `PARCEL-20` in [`roadmap.md`](roadmap.md); the phases are in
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
so far (`PARCEL-02`, `PARCEL-03`), all of it called by nothing in the game:

| File | Holds |
| --- | --- |
| `types.rs` | The split's input (`BlockInput`, normalised by `Block::new`), `Profile`, the output `Parcel` ([section 3](#3-from-roads-to-blocks)). |
| `geom.rs` | The exact tests of [section 11](#11-exact-geometry). |
| `check.rs` | The kernel's own checker ([section 13](#13-tests), 1). |
| `hash.rs` | `mix`, the point key and the geometry hash ([section 13.1](#131-as-built-parcel-02)). |
| `rect.rs` | The building rectangle ([section 6](#6-the-building-rectangle)): the test at the street, the test at a dead end, the rectangle found. |
| `box_split.rs` | The box split ([section 8](#8-box-split)): the order of work, the tests of a piece, the split tree ([section 10.1](#101-box-split)). |
| `box_split/cut.rs` | The cut of a piece along a line ([section 8.4](#84-the-cut-of-a-piece-along-a-line)), a function of its own. |
| `box_split/shape.rs` | The rectangle of a piece, the thin test, the sharp-corner test ([sections 8.2](#82-definitions) and [8.5](#85-tests-of-a-piece)). |
| `box_split/regions.rs` | The region step ([section 9.2](#92-box-split-the-tree-and-the-regions)). |
| `land_use.rs` | `LandUse`, the one land-use type: the nine land uses with their stable ids 1 to 9 (what the paint stores), their mapping to the assets' zone type and density and to today's `ZoneType` and `ZoneDensity`, the profile each is cut with; and the profiles computed from the assets' plot needs (`PARCEL-07`, [section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)). The need itself is the asset's, `assets/asset/plot_need.rs`. |
| `slab_check.rs`, `fixtures.rs`, `generate.rs`, `tests.rs`, `rect_audit.rs`, `box_split/tests.rs`, `price_list.rs` | Test support and tests only: the separate check, the test blocks with the prototype's recorded results, the seeded block generator, the audits, the box split's tests. |
| `paint.rs`, `paint/` | The paint (`PARCEL-09` part 1): the raster, the three gestures, the session and what paint zones ([section 2](#as-built-parcel-09-part-1)). |

### Words

| Word | Meaning here |
| --- | --- |
| Block | One connected piece of land bounded by roads and by land edges that have no road. The unit the split works on. |
| Street edge, curb | An edge of a block's outline along a road side. Parcels front on street edges only. |
| Curb return | The short curved outline edges round a junction, between two streets. |
| Street side | One unbroken run of street edges belonging to one road along one side of the block. |
| Closed block, large land | A closed block is land that roads enclose within 512 m. All other land beside roads is large land, made into blocks by reach ([section 3.4](#34-closed-blocks-and-large-land)). |
| Reach | 60 m: how far from a street edge large land counts as block land ([section 3.5](#35-large-land)). |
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

> **Superseded in part by [section 20](#20-zoning-by-frontage) (round F5, 2026-12-08).** The
> paint's gestures (brush, block fill, the stroke along a road side), the park, the paint values
> and the saved raster are gone: the player zones by street frontage (20.6) and a block is cut
> once per stretch's profile (20.3), not by its majority. What still holds: zoning lives on the
> ground and no road edit writes it; land under a road zones nothing; keep empty; the land-use
> and profile rules; built parcels never move. The text below is kept as the record of the
> paint.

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
ground cover and scattered trees from the existing vegetation (`PARCEL-11`; built in round T3,
[18.4](#184-the-yard-and-land-in-no-parcel)). Paths and
furniture, and an effect on the simulation (with an entry where the region touches a road side
that has a sidewalk), are a later track (`PARCEL-14`).

**Land of a painted block that lies in no parcel** (where no building rectangle fits, or deep
land no street reaches) is drawn green by default, with ground cover and scattered trees. It is
derived, carries no state and needs no paint. It is never a park.

### As built (`PARCEL-09` part 1)

Round P9a (2026-12-06) built the paint in Rust in `rust/src/simulation/parcels/paint.rs` and
`paint/`, with tests only: nothing in the game calls it, nothing draws it and the raster is not
saved (the wiring round, `PARCEL-09` part 2, adds the bridge, the tool, the drawing and the
save with its `SAVE_VERSION` step).

| File | Holds |
| --- | --- |
| `value.rs` | The twelve paint values and their codes. The nine land uses are the one `LandUse` type of `parcels/land_use.rs` (ids 1 to 9: residential, commercial, industrial, each low, medium, high), with their mapping to today's `ZoneType` and `ZoneDensity` and each one's profile ([section 5](#5-profiles-and-what-a-building-needs)). |
| `raster.rs` | The raster: exact set and get, a row and a rectangle scan, the chunks in one order, a hash. |
| `scan.rs` | The row scan of an outline over the texel centres, and the same rule for one point. |
| `roads.rs` | Road land's edge as the brush reads it, from the roadbed or from a plain list, and the exact test of whether a point is road land. |
| `brush.rs`, `fill.rs`, `stroke.rs` | The three gestures, each a function of the raster and its inputs to a list of texel changes. |
| `change.rs` | The change record, and a sparse set of texels a gesture has decided. |
| `session.rs` | One gesture at a time: begin, move, preview, commit, cancel; undo and redo of whole gestures. |
| `zone.rs` | A block's count of paint, the majority, each parcel's land use, the cut of a painted block, and which blocks to count again. |

**The raster.** Texel `(i, j)` is the half-open 2 m square from the world's smallest corner
(`WorldFrame::origin`) plus `2000 (i, j)` mm; its centre is a whole millimetre, 1 m in from its
corner. A chunk is 256 by 256 texels and lies on a world cell. Values are kept in four bits:
0 none, 1 to 9 the land uses, 10 keep empty, 11 park. A chunk costs 32,768 bytes of values, a
four-byte count of its texels that are not none and its entry in an ordered map; it is made at
its first painted texel and given up when its count falls to zero. A 20 km world painted whole
holds 40 by 40 chunks, 52 MB. Texels outside the world read as none and are never written.
Chunks are kept and hashed in ascending order of their cell; the hash is FNV-1a over each held
chunk's two key numbers and its bytes, so it does not depend on the order texels were written
in. A texel centre lies 1 m off every world cell line, so large land cut at a cell line never
shares a centre between two blocks.

**Inside a block** is one rule everywhere (fill, count, the stroke's clip, the click): the
half-open rule of [section 11](#11-exact-geometry) along a row of centres. An edge crosses the
row at height `y` when one end is at or below `y` and the other above it; a centre is inside
when an odd number of crossings lie at or left of it. A centre on a left or lower edge of an
outline is inside, one on a right or upper edge is not, so two outlines sharing an edge never
both hold a centre. Land under a road is in no block, so paint there counts nowhere and fill
and stroke never reach it.

**Rules made exact where the design above was silent** (each decided for review, with the
reason):

1. **The brush's path.** The cursor's samples are joined by straight segments. The stamps of a
   segment are the texels whose closed squares it touches, in the order it meets them (by the
   columns it crosses along its longer axis, then by rows); a stamp equal to the one before it
   is passed over. The drag is the union of the discs centred on its stamps' texel centres,
   with the radius held to 5 to 100 m. A centre is in a disc when its squared distance is at
   most the radius squared. Reason: splitting a segment at a point on it changes no stamp, so
   a fast drag leaves no gap and a straight drag gives the same texels at any sampling rate;
   the disc sits up to 1.4 m off the cursor, a fraction of the smallest radius.
2. **Road land and the cursor's side.** Road land's edge is the roadbed's outer chains (a
   span's first two, every chain of a node piece) and wall runs of the grounded pieces, put on
   the millimetre lattice as the block maker puts them ([section 3.2](#32-loops)); the
   roadbed's own index finds them by place. A stamp paints the texels of its disc that are
   joined to its centre by steps between neighbouring texel centres (four neighbours) that
   touch no edge segment: the land on the cursor's side of every road, round a corner where
   the disc reaches. Reason: the land is not convex at junctions, and a line of sight from
   the cursor would leave a shadow behind a dead end's cap; the steps cost a test per edge and
   texel step near the edge, not per texel and edge.
3. **Whether a point is road land** is read from the nearest point `q` of road land's edge
   (squared distances compared as exact fractions, among the edges within 64 m). The segment
   from the point to `q` meets no other edge, so the point lies where road land lies just off
   `q` towards it: left of the edge when `q` is inside one, in the corner's wedge when `q` is a
   vertex (left of both edges at a left turn, of either at a right turn). A point on the edge,
   or nearest to a vertex where not exactly one edge ends and one begins, is road. Reason:
   exact and local; no loop of the roads need be known.
4. **Texels under a road.** A stamp whose centre is road land, or on its edge, paints nothing;
   no step enters road land. So the brush never writes a texel under a road, neither a land use
   nor none: paint already there stays and is inert, and comes back when the road is removed.
5. **The dead band.** The last stamp that painted is the last painter. A stamp whose centre is
   joined to the last painter's by a segment that touches road land's edge has crossed a road,
   and paints nothing while it is closer than the dead band to road land; the first stamp past
   the band paints and is the new last painter. A drag that touches a road and comes back on
   its own side is not held. Reason: one stored texel, no record of which road was crossed.
6. **Block fill** finds the block whose outline holds the click (the blocks near the click, by
   the rule above) and writes every texel the outline holds whose value is none or a land use.
   Keep empty and park stay, also under a fill of none, keep empty or park. Reason: the
   smallest rule that keeps a reserve through a careless fill; a reserve is removed by the brush
   or the stroke.
7. **The stroke along a road side.** The press picks the block that holds it and, in it, the
   street edge nearest to it (the first edge of the outline on a tie); that edge's street side
   is the stroke's. The press and the cursor are each put on that side's curb at their nearest
   point; the stretch is the curb between the two, whichever way the drag went. A texel is in
   the band when the block holds its centre and the centre lies on the land side of a stretch
   edge, no farther from the edge's line than the depth, between the perpendiculars at the
   edge's ends (at the stretch's ends, through the press's and the cursor's places); or within
   the depth of an inner vertex of the stretch, past the one edge's end and before the next
   one's start (the gap a curb leaves where it bends away from the land). **The depth is the
   building rectangle's depth `D` of the land use painted** (18 m houses, 15 m city centre and
   apartment blocks, 27.5 m industry, 32.5 m shops): a rectangle at the curb is covered whole,
   and its centre, which zones the parcel, stays painted while the rectangle stands back by up
   to `D / 2` less a texel's half diagonal. None, keep empty and park take the deepest of the
   nine. The stroke, like the brush, writes over every value. Reason: dragging back shortens
   the band as a road tool's stroke does, and the band is a function of the press and the
   cursor alone, so it does not depend on the frame rate.
8. **The majority** counts land uses apart, also two that share a profile: residential low 5,
   medium 4 and commercial low 6 texels give commercial low. Reason: the design's words; a
   change between two land uses of one profile changes no parcel anyway. Summing by profile
   is the other choice.
9. **Each parcel's land use** is read at the centre of the building rectangle of the profile
   the block was cut with, found as the kernel's checker finds it: at the parcel's frontage by
   geometry (`rect_fit`), or anywhere in it for a dead-end parcel (`rect_any`). The texel that
   holds the exact centre (a floor of a fraction) gives the value; a parcel with no rectangle,
   or whose centre lies on none, keep empty or park, is not zoned. Built parcels are read the
   same way; what their paint means is growth's ([`demand.md`](demand.md)).
10. **Which blocks to count again** after a gesture: among the blocks whose bounding boxes
    touch a chunk the changes touch, those whose outline holds the centre of a changed texel,
    tested inside the block's box and one texel at a time until one is held; and every block a
    road edit made new, gave another outline or removed. With nothing changed nothing is looked
    at.

**The session**, as the bridge round will call it (`paint::PaintSession`, no Godot type):

| Call | Does |
| --- | --- |
| `begin(raster, roads, blocks, tool, value, at)` | Cancels a gesture in progress and begins one: `PaintTool::Brush { radius }` stamps the press, `PaintTool::Fill` computes the fill, `PaintTool::Stroke` picks its block and side. `roads` is a `RoadLand` (`RoadbedLand::new(&roadbed)` in the game); `blocks` the blocks near the press. |
| `move_to(raster, roads, at)` | The brush stamps the way to `at`; the stroke's stretch ends at `at`; a fill stays as clicked. |
| `preview()` | The changes the commit applies, as `TexelChange { texel, old, new }`, each texel once, none that would not change. |
| `commit(raster)` | Applies the preview as one undo step (journalling the values it overwrote) and ends the gesture; a gesture that changes nothing makes no step; a step clears redo. |
| `cancel()` | Ends the gesture without an edit. |
| `undo(raster)`, `redo(raster)` | Take back or apply again one whole gesture, byte for byte. |

The raster must not change between a gesture's begin and its commit. Which events cancel
(escape, right-click, a change of tool or setting, a release over the interface) stays the
bridge's matter, as today ([`zoning.md`](zoning.md#tool-undo-and-visible-chunk-checkpoint)).

**Constants left to be tuned in play:** the dead band, `DEAD_BAND_MM` = 5 m (the middle of the
4 to 6 m allowed); the brush's radii, 5 to 100 m and 20 m to start (today's); the stroke's
depth rule (the land use's `D`). `ROAD_REACH_MM` (64 m) is no feel value: no point of road land
is farther than it from road land's edge.

**Bounds.** Brush, per stamp: `O(E + L + D)` for the `E` road edges near it, the texel steps
inside those edges' boxes and the `D` texels of the disc, flooded once per gesture for each
stamp (a disc of 100 m is 7,845 texels). Fill: `O(rows x n + texels)` for a block of `n`
vertices. Stroke, per move: `O(rows x n + T x s)` for the texels `T` of the block within the
stretch's box grown by the depth and the stretch's `s` edges. Count: `O(rows x n + texels)`.
Counting again: `O(c log c)` for `c` changes, plus per touched chunk its blocks' boxes and the
changed texels inside a box, each `O(n)`. Commit, undo, redo: `O(changes x log chunks)`. After
the first gesture nothing is allocated per texel: the stamps, the edges, the steps, the flood's
marks and stack are buffers kept by the brush, and the texel sets keep their 8 KiB chunks for
the next gesture (a test repeats a brush gesture and finds every buffer at the same address and
size, and no chunk made anew).

**Tests** (`paint/tests/` and each file's own; 30 tests, `cargo test --lib parcels::paint`
runs them in 0.5 s):

- The raster by hand: values at chunk borders and at the world's edge, nothing written outside
  it, a chunk given up when its last texel is erased, the same hash for the same values written
  in another order.
- The gestures by coordinates: the disc at 5, 20 and 100 m (21, 317 and 7,845 texels, the
  lattice points of the disc); the stamps of a segment, in order; three straight drags at every
  step, every seventh and only their ends, at two radii, give the same texels, which are the
  union of the discs; a road 10 m wide holds a 20 m brush to the cursor's side, the cursor on
  the road paints nothing, erasing beside it leaves the paint under it; after crossing it the
  brush paints nothing until a stamp is 5 m past its far edge, and a drag that touches it and
  comes back keeps painting by the curb; through the roadbed of a real street the same; block
  fill on an octagon, a block with a notch and the large land beside a street: every texel the
  block holds but reserves, nothing outside it, nothing in the notch or on the road, no texel
  in two blocks; the stroke's band (25 by 9 texels on a straight curb), dragged back, clipped to
  a block 12 m deep, and the wedge at a curb that bends away from the land.
- The session: twenty mixed gestures on a grid town of four blocks through its roadbed
  (brushes of 5 to 100 m, fills, strokes, erasing, keep empty and park): each preview equals
  the gesture's pure function fed all its samples at once, the commit's journal equals the
  preview, and after each the raster's hash is restored by undo and again by redo; the
  seventeen steps are taken back to the empty raster and applied again through the same
  hashes; cancel, and a new step clearing redo.
- The two-land-use rule: majority, tie, the values not counted, land uses counted apart; on
  the closed block of the four streets, paint split at a texel line: a majority of residential
  low and one of residential medium give the same parcels, each parcel's land use is the side
  of the line its rectangle's exact centre is on, and a parcel whose centre is kept empty is
  not zoned. **Section 13, item 7, run for the first time:** 60 test blocks (every fifth) and
  30 generated blocks, each painted with one land use and cut, a third of its parcels built,
  painted with a land use of the other method and cut again (houses to shops, shops to row
  houses, row houses to industry, apartment blocks to houses): both checks clean on every
  block, built parcels byte for byte; 780 parcels in the first cuts, 264 built, 464 free
  parcels round them in the second.
- Real blocks: every block of the town with bends (38 closed blocks, 4 of large land) and of
  three layouts (the four streets, a grid town of four blocks, the four streets with a road
  standing in the block), filled with each of the nine land uses by the fill gesture and cut:
  both checks clean on every block, every free parcel zoned with the land use filled. Zoned
  parcels (closed blocks; large land) per profile:

  | Layout | Houses (residential low, medium) | City centre (residential high, commercial medium, high) | Shops (commercial low) | Industry (industrial) |
  | --- | --- | --- | --- | --- |
  | Town with bends | 364; 97 | 215; 45 | 118; 45 | 158; 53 |
  | Town with bends, since round W2 (the reach rule's roots, 3.10) | 364; 97 | 217; 45 | 121; 45 | 161; 53 |
  | Four streets | 8; 31 | 6; 22 | 3; 14 | 3; 17 |
  | Grid town | 30; 34 | 21; 13 | 13; 16 | 15; 17 |
  | Road in the block | 8; 31 | 7; 22 | 4; 14 | 4; 17 |

  The closed blocks' counts are pinned in the tests; large land's are not, since its cut was
  being changed beside this round.
- Cost follows the edit: one brush stroke inside one block of a row town of 8 and of 16 blocks
  counts that block again and no other, with the same changes, stamps, floods, blocks looked at
  and texels tested in both; nothing changed, nothing looked at; a block the roads changed is
  counted whatever the paint did.

The record of the round (2026-12-06, branch `parcel-09`, the `test` profile): `cargo test --lib`
3,889 passed, none failed, 306 ignored; the paint's 30 in 0.52 s (0.7 s with cargo);
`cargo clippy --all-targets` adds no warning to the branch point's set; `cargo doc --no-deps`
gives no `missing_docs` warning. No timing was taken: nothing here is on a frame path yet.
Integers decide every texel and land use: the only floating point in `paint` is the rounding of
the roadbed's chain points to the lattice and the margin of the roadbed's index query, which
picks pieces and decides nothing; there is no hash map and no thread.

**Part 2, the tool (round T1, 2026-12-06, for review):** the gesture runs in the game on the
book's raster under the core lock, through the bridge's five calls and a tool script started from
the debug console; a commit is one step of the game's undo stack, and every commit, undo and redo
tells the book its texels ([19.15](#1915-as-built-round-t1)). The session's own undo history is
not used in the game. Not drawn (round T2), not saved (round S1), not in the palette (round X0).

**The parcels the paint would zone (round X1, 2026-12-07, for review;
[19.27](#1927-as-built-round-x1)):** the paint is shown live at every move; once the pointer has
rested for 0.3 s during a gesture (a brush drag, a block fill or a stroke, whose preview is the
whole change), the blocks the gesture touches are cut as its commit will cut them (the same count,
majority, reach rule and land use at each rectangle's centre, from a copy of the raster with the
gesture written) and their parcels are drawn as free parcels' outlines in place of those blocks'
standing outlines, until the pointer moves on, the gesture commits or it is cancelled. The core is
held only to copy what the cut reads; the cut and the outlines' heights are worked off it. Resting
with no gesture on a zoned free parcel that no building of its land use takes, the tool's controls
say why in one line, the reason `metrum-game query lots` gives that parcel.

**Zoning by frontage (round Z0, 2026-12-07, for the user's review):** the paint's three gestures
for land uses are to give way to a drag along a road side that zones only the stretch marked, each
stretch cut with its own land use's profile ([section 20](#20-zoning-by-frontage)). This section
stays the description of the game on the branch until a round builds it.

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

In code this is `parcels::BlockInput`: the outline, a kind and a side index per edge, and per
side a start key, an end key and the dead-end mark; the profile is passed beside it. The block
maker (`parcels::blocks::blocks_from_roads`) gives each block out as a `RoadBlock`: the input
already in the split's normal form (counter-clockwise from its smallest vertex, sides in the
order of their start vertices), the world lattice point its coordinates are counted from, and
whether it is a closed block or a part of large land.

Blocks, street sides, keys and dead ends are made from the road graph and the roadbed's outer
chains ([`roads.md`](roads.md)) by the rules of sections 3.1 to 3.13. They were designed in
`PARCEL-06` round B1 (2026-12-05) by reading the game's code. Round B2 (2026-12-05) built the
pure function of sections 3.2 to 3.9 in `rust/src/simulation/parcels/blocks/` and tested it on
hand-made layouts and one benchmark city ([section 3.15](#315-build-plan)). Round B3
(2026-12-06) added holes and islands in closed blocks
([3.6](#36-land-that-is-no-simple-polygon)) and ran the box split on every block. Round B4
(2026-12-06) ran the strips on every block, the first time they read dead ends and edge kinds
from the road graph, and built the block store of
[3.11](#311-which-blocks-an-edit-touches), which only its tests call
([3.15](#315-build-plan)). Round B4b (2026-12-06) made large land a function of the chains
near each world cell, in the pure function and the store alike, so that an edit on a town's
edge no longer walks the loop round the town. Round C2 (2026-12-06) built the reach rule of
[3.10](#310-deep-blocks-under-the-box-split): what the box split is given of a deep closed
block. All wiring is **not built**, and nothing in the running game calls it. The choices made without the user are listed in
[section 3.14](#314-decided-for-review-and-open). The prototype took blocks from survey data and
guessed dead ends from the outline's shape ([section 7.2](#72-preparation)); the game passes
them in, and the split runs neither guess on a game block.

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

### 3.1 What the roads give

Every rule below stands on these facts of today's code. Paths are under `rust/src/simulation/`.

| Fact | Read from |
| --- | --- |
| The roadbed publishes one immutable piece per edge (its span) and one per node that is no joint (junction, bend, road end). | `network/roadbed/system.rs` `RoadbedSystem::span_piece`, `node_piece`; [`roads.md`](roads.md#junction-layout) |
| A piece's mesh carries **outer chains**: the edge of the road's land (the back of the sidewalk or shoulder) as `f64` polylines with the road on the left in the `(x, z)` plane, each from one mouth corner to the next. Chains of neighbouring pieces meet at bit-identical corners. | `network/roadbed/mesh.rs` `OuterChain`, `PieceMesh::outer_chains`; [`roads.md`](roads.md#pieces-and-meshes) |
| A span has two chains: along its rows' first slot from the start mouth forward, and along their last slot from the end mouth back. | `network/roadbed/mesh.rs` `build_span_mesh` |
| A node piece has one chain per sector between two arms that follow each other counter-clockwise: the first arm's left side run from its mouth back to the sector, the sector's samples, the second arm's right side run out to its mouth. A footpath attached in the sector cuts the chain in two. | `network/roadbed/layout.rs` `JunctionLayout::outer_path`; `network/roadbed/node.rs` `outer_chains` |
| A sector is concave (under a half turn: a curb-return corner), straight (within 1 degree of a half turn: a mitre or a taper) or convex (over a half turn: a round join). A road end's cap is one convex sector of a full turn. | `network/roadbed/layout.rs` `SectorKind`, `STRAIGHT_SECTOR_EPS_RAD`, `NodeKind::Terminal` |
| Sector curves are sampled in segments of at most 0.5 m and 10 degrees. The curb return has a radius of 3.5 m at the carriageway edge, so the back of a sidewalk rounds with at most 2 m. | `network/roadbed/layout.rs` `MAX_SAMPLE_SEGMENT_M`, `MAX_SAMPLE_ANGLE_RAD`, `CURB_RETURN_RADIUS_M`, `SIDEWALK_CORNER_RADIUS_M` |
| Span rows stand at the edge's knots, at mouths and protected stations, and between them every 8 m. | [`roads.md`](roads.md#pieces-and-meshes); `network/roadbed/span/model.rs` `STANDARD_SECTION_STEP_M` |
| Every line and curve the road tool draws is flattened by one rule: steps of at most 4 m and a sag of at most 5 cm. | `network/guide/flatten.rs` `flatten_count` |
| A node of two arms in one line (within about 11.5 degrees) and of one profile is a **joint**: it has no piece and its two spans share one mouth row. | `network/roadbed/arms.rs` `edges_pass_through`, `directions_pass_through`; `network/roadbed/span/model.rs` `PASS_THROUGH_DOT_THRESHOLD` |
| A node is a junction (three or more arms), a bend, a road end or a joint. | `network/roadbed/arms.rs` `NodeRole`, `node_role` |
| A piece is **grounded** when it is a standard span or a node piece where a standard edge meets. Bridge decks and tunnels are not. Where a grounded piece meets a structure's mouth it carries a wall run across the mouth, which closes the grounded outline. | `network/roadbed/system.rs` `PublishedPiece::grounded`; `network/roadbed/mesh.rs` `PieceMesh::wall_runs` |
| Pieces are found by place through 32 m query cells and the 512 m chunk grid. | `network/roadbed/index.rs`; `network/roadbed/query.rs` `grounded_pieces_in_bounds`; `network/roadbed/system.rs` `chunk_key_at`, `chunk_bounds` |
| A compile records the owners it rebuilt and the bounds of every chain segment that changed. A copy of the roadbed is `O(1)`. | `network/roadbed/system.rs` `RebuiltOwners`, `take_rebuilt_owners`, `snapshot`; `network/roadbed/terrain.rs` `TerrainChanges::chains` |
| Preview, commit, undo and load build the same pieces, bit for bit, from the same graph. | [`roads.md`](roads.md#invariants), invariant 3 |
| Node and edge ids are saved state and are not reused. A merged node is an alias of the node it joined; a tool's own node left without a road is retired. | [`simulation.md`](simulation.md#ids-are-saved-state-save-11); `network/topology.rs` `get_valid_node`, `unite_nodes`; `network/graph/data.rs` `RegionGraph::retire_node` |
| A split leaves the edge's id on the half at its start node and gives the other half another id. A dissolved joint leaves the other arm's id and becomes an alias of the junction. No function turns an edge round in place (none found in `network/`). | `network/topology.rs` `split_edge_graph`, `dissolve_joint_graph` |
| A roundabout's ring edges are closed to buildings. The game has no slip lanes; a turn pocket is an edge of its own behind a hidden node of two arms. | `network/roundabouts.rs` `ring_edge`, `validate_ring_edge`; `network/types.rs` `NodeType::LaneTransition` |
| The world has a 512 m chunk grid from the terrain origin; world sides are whole multiples of 128 m. | `core/config.rs` `WorldConfig::TERRAIN_CHUNK_M`, `terrain_world_origin_m`, `WORLD_SIDE_MULTIPLE_M` |
| The crate already has an integer polygon overlay. | `rust/Cargo.toml` `i_overlay`; used in `parking/geometry.rs` and `buildings/walk_plan/geometry.rs` |
| **Found in round B2: a span's chain can run backwards.** Near a junction the height profile adds knots to the edge about every 2 m, and each knot gets a row. Where such a knot falls a few centimetres beside a knot of the line on a bend, the two rows have different lateral axes and cross on the inside of the bend: the inner chain steps back by up to `w tan(turn / 2)` (`w` the chain's offset, 5 m on a two-lane road; 0.24 m on a bend of 100 m radius drawn in 5 m steps) and crosses itself. | `network/roadbed/span/model.rs` `section_sample_distances` (knots outside the protected stations' clearance are kept); `parcels/blocks/tests/closed.rs` `a_step_back_of_the_roadbeds_chain_is_taken_out` |
| **Found in round B4b: a bridge or tunnel whose two mouths meet has no span, and both node pieces wall the one row.** A junction's arm may take half of its edge. Where both ends of a structure take their half (a bridge of 18 m between two streets; a bridge that leaves both of its junctions 15 degrees beside a street, so that each mouth is pushed out to its middle), the two mouths are one row and the edge has no span. Each of the two grounded node pieces still closes its outline across that row with a wall run, and the two runs are the row walked both ways: at each of its two corners two chains begin and two end. | `network/roadbed/arms.rs` `arm_max_station_m` (half the edge); `network/roadbed/span/model.rs` `SpanModel::new` (no span where the mouths leave no length); `network/roadbed/node.rs` `build_node_piece` (a wall run for every structure arm of a grounded node); `parcels/blocks/tests/store.rs` `a_bridge_whose_two_mouths_meet_gives_two_wall_runs_on_one_row` |

Constants of this section:

| Value | Is | Why |
| --- | --- | --- |
| closed-block limit | 512 m: a ring whose bounding box is at most this on both axes is a closed block | The world's chunk span. It bounds every trace, and a larger ring is country between roads, not a city block. |
| world cell | 512 m, the roadbed's chunk grid | An existing world-fixed grid; no edit moves its lines. |
| reach | 60 m from a street edge (aprons are half a metre deeper, [3.5](#35-large-land)) | Today's zoning depth, six rows of 10 m cells ([`zoning.md`](zoning.md#goal-and-confirmed-requirements)); deeper than the strips' 40 m; half of the 106 to 120 m the research measured across industry and shop blocks. |
| curb sag | 50 mm | The road's own flattening sag (`flatten.rs` `FLATTEN_MAX_SAG_M`). |
| rear sag | 250 mm | Rear edges are no street; thinning them only gives land up. |

### 3.2 Loops

**Rule.** Take the outer chains and wall runs of every grounded piece. Each is a directed
polyline with the road on its left, and each ends at a corner where exactly one other begins.
Following them from corner to corner gives closed **loops**; every loop is traced in the
direction its chains are written.

- Chains are linked by the bits of their corner points, which is the roadbed's own guarantee
  (3.1). A chain end with no successor or with two is a defect
  ([3.6](#36-land-that-is-no-simple-polygon)).
- The order of chains round a node is the roadbed's layout, which sorts the arms
  counter-clockwise (`layout.rs`, construction step 1). So a loop follows the road graph's order
  of arms and the roadbed's geometry at once: the block maker sorts no arm and intersects no
  curb.
- In the block's frame (`x` is world x, `y` is world z) a loop with its land inside has negative
  area; it is a **ring**. A loop with positive area runs round one connected piece of road land
  with its land outside; it is an **island loop**.
- A node chain is read in its three parts (first arm's run, sector samples, second arm's run):
  the samples are the layout's own points (`JunctionLayout::samples`), found in the chain by
  their bits.

**As built.** Corners are compared by the bits of `x` and `z`. A walk that does not come back to
its first chain (a chain end with no successor, or a corner where two chains begin or two end)
is one defect of all its chains. A loop of fewer than three lattice points or of no area is a
defect. The hand-made layouts and the benchmark city link without one. A node chain's parts are
found by the bits of the layout's samples; where a footpath is attached, the layout says which
point of the outer path each of its edges meets and whether that point lies on a sample or on
an arm's run (`JunctionLayout::attachments`, whose types the roadbed now exports). Blocks from
nothing follow every loop to its end and link the chains by one sort of their corners
(`O(C log C)` for `C` chains); of a loop wider than the closed-block limit they keep only
which chains are on it, and large land reads those chains by place
([3.5](#35-large-land)). The store traces from seed chains and stops a walk as the bound
below says (round B4b): where the corners of the chains it has passed span more than the
closed-block limit on one axis. A chain's corners are points of its loop that no mending
moves ([3.3](#33-the-lattice-and-the-curb-as-sampled)), so a loop that wide is no closed block
and no island loop a closed block could hold: its chains are large land's curb, and nothing
else about the loop is needed.

**Reason.** The roadbed already constructs the exact edge of the road's land, the same in
preview, commit, undo and load. Anything the block maker computed again (offsets, corners) could
differ from it by a rounding and put a parcel corner on a sidewalk.

**Bound.** `O(V)` time and memory for a loop of `V` chain vertices. A trace stops as soon as the
corners of its chains span more than the closed-block limit
([3.4](#34-closed-blocks-and-large-land)), so no trace reads more than the chains inside a
512 m window and the one chain that leaves it.

### 3.3 The lattice and the curb as sampled

**Lattice.** A chain vertex `(x, z)` in metres becomes the world lattice point
`(round(1000 x), round(1000 z))` in whole millimetres (`f64::round`). All blocks share this one
lattice. A block's origin is the corner of the world cell that holds its outline's smallest
vertex, so an unchanged block keeps its numbers. Consecutive equal points are one vertex.

**A step back is taken out (round B2, decided for review).** The roadbed's chain can run
backwards for a few decimetres on the inside of a bend ([3.1](#31-what-the-roads-give), last
row): it runs to the end of one row's edge (`a -> b`), back to the start of the next row's
(`b -> c`), and on (`c -> d`). Before thinning, a chain edge `b -> c` that runs against both
its neighbours, all three on one stretch of one piece, is mended to where the road's land
ends:

- where `a -> b` and `c -> d` cross, the step is replaced by their crossing: of the four
  corners of the crossing's lattice cell, the nearest that is on or on the land's side of both
  edges, the smaller on a tie;
- where they stop short of crossing and `b` is on or on the land's side of the line of
  `c -> d`, `c` is dropped (it lies inside the road);
- where it is `c` that is on or on the land's side of the line of `a -> b`, `b` is dropped.

In each case the new edges run on the land's side of the two rows' edges, so the outline does
not enter the road, and it gives up millimetres. A step of any other shape is left, and an
outline that then fails the exact test is a defect
([3.6](#36-land-that-is-no-simple-polygon)). `O(n)` for a loop of `n` vertices and again for
each step. Without the second and third case a step that does not cross was kept, and the
thinning of its neighbours then made the outline cross itself. A step lies within one stretch
of one piece, so within one chain, and a chain's first and last point are never moved: large
land takes the steps out chain by chain (`loops::mend_chain`), in the order a loop's are
found.

**The curb is the roadbed's chain, thinned.** No curb is sampled again. Within one run of edges
of one kind (and, for street edges, one side), walking forward from the last kept vertex `a`,
the run is extended to the next vertex `c` while every vertex `b` strictly between them

- projects strictly inside the chord (`0 < dot(b - a, c - a) < |c - a|^2`), and
- lies on the chord or on its road side by at most the curb sag
  (`cross^2 <= 50^2 |c - a|^2`), or on its land side within the lattice rounding
  (`cross^2 <= 2 |c - a|^2`).

At the first `c` that fails, the vertex before it is kept and the walk goes on from there. The
first and last vertex of a run are kept. A run of land edges or of curb-return edges is one run
through every piece it passes, as a street side is. A loop that is one run from end to end (a
closed side) is walked from its smallest vertex, which is so kept. Integers only; `O(k^2)` for a
run of `k` vertices at worst, `O(k)` on a curve.

**A run of large land's curb is cut at the world's cell lines (round B4b, decided for
review).** A closed block's ring is thinned whole, as above. Large land's curb has no loop
that can be held whole, and a run of it can be as long as a town: the outer curb of a grid
town is one run all round. So where a chain edge of large land crosses a cell line it gets a
vertex there (the rule of [3.5](#35-large-land), step 1, applied to the roadbed's chain edge
before thinning), that vertex is kept, and the run is thinned on each side of the line alone.
A loop of large land that lies inside one cell is thinned as before, a closed side from its
smallest vertex. On a street that runs along a world axis nothing changes: the vertex on the
line is the one the thinned edge was given before. On any other street the vertex on the line
can lie a millimetre from where the thinned chord crossed it, and the chords beside the line
start there ([3.15](#315-build-plan), round B4b, measures it: at most 1 mm).

So the outline never enters road land by more than the rounding, and gives up at most 5 cm of
land. What is left:

| Curb | Vertices kept |
| --- | --- |
| Straight, through any number of rows, joints and straight-through junction sides | 2 |
| Curb return of a right-angle corner (2 m radius at the back of a 1.5 m sidewalk; 0.3 m samples) | about 5: chords of up to 0.9 m |
| Inside of a street bend (the land's own corner) | The road's flattening: one per 4 m, or per `sqrt(0.4 R)` m below 40 m radius; fewer where 5 cm allows |
| Outside of a street bend, a round join, a dead-end cap | Every sample: thinning there would cut into the road. A cap of 5 m radius keeps its 32 edges of 0.5 m (tested). Only samples so fine that a chord of two enters the road by no more than the lattice rounding are joined (1.2 mm for 0.475 m steps on a 95 m arc) |

A four-sided block of straight streets has 20 vertices (its four curb returns of four chords
each, tested); a curved block adds one per 4 m of curved curb, fewer where the sag allows (a
bend of 400 m radius keeps chords of up to 12.6 m). The rounded inside of a bend between two
streets starts 2 cm off the straight curb; that first sample is kept and the straight curb's
last vertex before it is thinned into the chord.

**Reason.** The split's result inside a bend depends on the sampling
([section 15](#15-open-questions), 5). The roadbed's sampling is a function of the road alone
(the flattening rule and the layout's sample rule, 3.1), so the same roads give the same curb on
every run. An edit that leaves a road's line alone moves only rows on straight stretches, which
the thinning removes. A second sampling at a step of its own would leave the rendered curb and
the parcel corners a few centimetres apart.

**Cost in the split.** The research measured 128 us a block (strips, median) and 47 to 89 us
(box split) on survey outlines ([section 14](#14-evidence-from-the-research-prototype)), and
several times more per parcel on curbs sampled at 0.5 to 1 m. The game's outlines are sparse on
straight streets and at the 4 m step on curves, so they are expected at or under those times;
the dense parts are caps and round joins. That was an expectation from the constants. Round B3
measured the box split ([3.15](#315-build-plan)): 70 to 86 us a block on the benchmark city's
straight streets (20 vertices a block at the median), inside the research's range, and 265 to
271 us a block on a town with bends (75 vertices at the median, 181 at most). Round B4
measured the strips on the same blocks: 90 us a block on the city and 567 us a block on the
town, where they cost about twice the box split per outline vertex (7.0 against 3.3 us).

Every outline is tested as a simple polygon by the split's exact test
([section 11](#11-exact-geometry)) before it is given out.

### 3.4 Closed blocks and large land

**Rule.**

- A ring whose bounding box is at most the closed-block limit on both axes is a **closed
  block**. Its land is the ring's inside less the island loops inside it
  ([3.6](#36-land-that-is-no-simple-polygon)). Its outline is the ring itself: every vertex is a
  chain vertex.
- All other land is **large land**: the outside of every island loop that lies in no closed
  block, and the inside of every larger ring. It is made into blocks by reach, per world cell
  ([3.5](#35-large-land)).
- A block that has no street edge is not made.

**As built (round B3).** An island loop belongs to the innermost closed block that holds it:
of the rings whose bounding box holds the loop's and whose polygon holds one of its vertices,
the one of the least area. So a road inside a ring road inside a block is a hole of the land
inside the ring road, not of the block. A closed block with islands is one piece of land with
holes; [3.6](#36-land-that-is-no-simple-polygon) cuts it into blocks. On an island loop inside
a closed block a road end's cap is a dead-end side, as on the ring
([3.8](#38-edge-kinds)).

**Reason.** The split wants a simple polygon of at most 2 km, and it was measured on whole city
blocks. A closed block is given as the research gave it. Land without an end has to be bounded
by something no edit moves and nothing far away decides, or one edit would re-cut the whole
countryside.

**Bound.** One comparison per traced vertex decides it; a trace costs `O(V)` for the chain
vertices inside a 512 m window.

### 3.5 Large land

**Rule**, for each world cell `Q` (clipped to the world's rectangle):

1. **Curb.** The chains of large land that touch `Q`, each mended
   ([3.3](#33-the-lattice-and-the-curb-as-sampled)) and cut at the lines of `Q`. A chain edge
   that crosses a line gets a vertex there: the crossing by the exact fraction, rounded once
   by inward rounding against that edge. Both cells beside the line compute it from the same
   edge, so they share it. An edge that runs along a line belongs to the cell that begins at
   the line. The cut edges that belong to `Q` are joined, from chain to chain by the bits of
   their corners, into **stretches**: from where a loop comes into the cell over one of its
   lines to where it goes out again, or all round when the loop lies in the cell. Each
   stretch is thinned run by run; a run that goes on past a line is cut there. This is the
   cell's **curb** (`blocks/curb.rs` `cell_curb`), a function of the chains that touch the
   cell and of nothing else. The cell's sources are its own curb and the curb of the eight
   cells round it.
2. **Aprons.** With the land on the left of a street edge `a -> b`: the quadrilateral
   `a, b, b + r, a + r`, where `r` is the reach plus 0.5 m along the edge's left normal, each
   component rounded to the nearest millimetre, a half away from zero (the edge's length taken
   to `2^-16` mm by integer square root). An apron is made of a whole curb edge, so every
   cell sees the same one; a curb edge ends at a cell line at the latest (step 1), where the
   next cell's edge goes on, and the triangle below fills the turn there as at any other
   vertex. A curb return has an apron as a street edge has, so the land in a street corner
   is covered. Where two edges with aprons meet in a turn away from the land, the triangle
   `v, v + r1, v + r2` fills the gap between their aprons. Land edges have no apron. The half
   metre closes land that is exactly twice the reach across (120 m between curbs, a spacing
   today's road snap produces: whole cells between facing curbs,
   [`zoning.md`](zoning.md#geometry-and-identity)) without a seam.

   **The end of a frontage (round C1; the user's decision of 2026-12-06, with the detail
   decided for review).** A street side's frontage stops where the curb goes on in a land
   edge that is no road end's cap: directly (a structure's mouth, a footpath, the road
   stops being a street) or after a curb return (the return leads on to a bridge's mouth, a
   footpath, a side that is no street). There the side lays a **quarter circle** round the
   last street vertex `v`: with `r` the apron's reach of the street edge there and `f` the
   same length along the street, away from the side (`r` turned a right angle), the points
   `v + r cos t + f sin t` for `t` = 0, 10, ..., 90 degrees, each rounded to the nearest
   millimetre, with `v` as the fan's centre: nine chords, as the roadbed samples a turn at
   10 degrees, every vertex on the circle, so the fan lies inside the reach. The sines and
   cosines are integer constants (`2^30` scale), so no platform's trigonometry enters, and
   the first and last points are `v + r` and `v + f` exactly. At a side's start the fan runs
   from `v - f` to `v + r` the same way. It is a function of the street edge and of the kinds
   of the curb edges past it, so every cell sees the same one.

   - *A street corner lays none.* Where a side ends at a curb return that leads on to
     another street side, the return's apron covers the corner as before.
   - *A road end lays none:* a cap in large land is land, where the road is drawn on, and
     nothing lies round a road end (decision 4 of [3.14](#314-decided-for-review-and-open)).
     The same for a border connection's cap and a cap with a footpath attached.
   - *A dead-end side* (in a closed block, [3.9](#39-street-sides-dead-ends-and-keys)) is
     street edges, and the road's two sides run into it without a land edge between: no
     side's frontage stops there, and the cap's aprons and the triangles of its turns go
     round the road end. The reach rule of [3.10](#310-deep-blocks-under-the-box-split) lays
     them so (round C2); a closed block does not say which of its land edges is a cap, so
     there every land edge stops a frontage.
   - *A side that a cell line cuts* does not end there: its run goes on in the next cell.

   **A curb return's apron is cut to its two streets' aprons (round C1; the user's
   decision of 2026-12-06).** Between two street sides nothing is cut: each of the return's
   aprons and triangles lies in the strip of one of the two street edges beside it,
   produced through the corner, and so in land those streets reach. Beside a land edge the
   return's aprons and triangles are cut, by one overlay, to the strip of its one street
   edge produced through the corner by the apron's depth (that edge's apron with its end at
   the return moved `r` turned a right angle further, past the corner): the return does not
   stand out past that street's far end. A return with no street beside it lays nothing.

   **What the aprons do not reach.** The region (step 3) takes road land and closed blocks
   out, so no block holds either. A quarter circle is not cut at road land: one at a side
   that stops at a bridge's mouth reaches across the bridge's own road land, and what it
   reaches beyond is land within the reach of that side's end, which the region keeps.
3. **Region.** As built through round B5, the union of every apron that touches `Q`, cut to
   `Q`, less the road land, less the closed blocks; land across a cell line from the street
   it is within the reach of was then in no block, or a part of the cell it lies in. **Round
   C1 (the user's decision of 2026-12-06): a cell's land reaches across its lines.** Each
   street edge and curb return of large land's curb is of one cell: the cell of its curb
   (step 1; on a line, the cell that begins there). `A(C)` is the union of the shapes of
   step 2 of the curb edges of cell `C`. A point of large land within the reach of any
   street belongs to

   - the cell it lies in, when that cell's own aprons `A(C)` cover it;
   - else the least cell (by `x` index, then `z` index) whose aprons cover it.

   So the land of `Q` is `A(Q)` within `Q`, and within each of the eight cells `N` round `Q`
   the part of `A(Q)` that neither `A(N)` nor the aprons of a cell less than `Q` cover; less
   road land and closed blocks, read in each cell from that cell's own curb as below. It
   lies within the apron's depth of `Q`'s lines. A street's land so reaches its full depth
   across a line, unless the cell across has a street of its own that reaches the same land:
   then that cell keeps what lies in it. Nothing depends on an order of work.

   **The seam.** The land in `N` that goes to `Q` is cut along the outline of `A(N)`, which
   is no axis line, in another overlay than the one that makes `N`'s own land: the two
   round the crossings of the same edges differently by up to 0.71 mm, and the two blocks
   could share a sliver. So the shapes of `A(N)` and of the lesser cells are taken out
   widened by 2 mm (each shape's vertices moved by `(+-2, +-2)` mm and their convex hull
   taken: every shape of step 2 is convex): along such a seam a strip at most 2.7 mm wide is
   in no block. A shape whose every edge runs along a world axis (the apron of a street on an
   axis) is taken out as it is: a crossing with such an edge is exact across it.

   **Road land and closed blocks, in a cell `C`** (`Q` itself and each `N` the land of `Q`
   reaches into), as built in round B4b: two calls of the integer overlay on the millimetre lattice, in coordinates
   counted from `Q`'s corner: the land of `Q`'s aprons with `C`'s rectangle in common, then that
   less large land's loops, read by the non-zero winding rule (in `N`, less the widened
   shapes as well). The loops alone say both
   things to take away: an island loop runs counter-clockwise round road land and all it
   encloses (winding 1), a large ring runs clockwise round its land (back to 0), and a closed
   block's ring is left out, so its inside keeps the winding of the island round it. A cell
   has no loop whole, only the stretches of its own curb (round B4b). Each open stretch is
   closed outside the cell: from its last point out over the cell's line there, round the
   cell counter-clockwise 1 m outside it, and back in to its first point. The closings lie
   outside the cell, so the closed stretches give every point of the cell the loops' winding
   but for one number that is the same all over the cell. That number is set right at one
   point where the winding is known. Beside an edge of the cell's own curb, on the edge's
   land side, it is 0; the point is the edge's middle moved by a vanishing step, and its
   winding about the closed stretches is counted exactly, in integers. A cell with no curb
   edge inside it has one winding all over: 1 when a closed block's ring, or road land inside
   a closed block, runs through it, or a closed block holds its middle (the cell is a town's
   inside), else 0. As many frames round the cell as the difference asks for are added to
   the contours, counter-clockwise for one more and clockwise for one less. The pieces of
   `Q`'s land in `Q` and in the cells round it are joined by one more overlay.
4. **Blocks.** Every connected part of the region that has a street edge is a block; a part
   with a hole is cut first ([3.6](#36-land-that-is-no-simple-polygon)).
5. **Labels.** An outline edge that lies on a chain edge (both ends within the lattice rounding
   of it, inside its extent, the outline running against the chain since it has the land on
   its left) takes that edge's kind and side. An exact fit goes before one within the rounding;
   between equals the chain edge with the smaller coordinates is taken, so no id decides.
   Neighbouring outline edges on one piece of a chain edge are that one edge again. Every other
   edge is a land edge: the **rear** (an apron's far side), an **end edge** (an apron's short
   side, square to the street where a side ends), a cell line or the world's border.
6. **Rear thinning.** Each run of rear and end edges is thinned by the rule of 3.3 with the rear
   sag, with two differences that round B2 needed: a vertex between need not project inside the
   chord, and the run is extended to the farthest of the next eight vertices that passes. The
   reason is in example 3: a thinned curb is not exactly straight, so the far corners of two
   aprons pass each other by millimetres and leave a step of 3 mm into the land and out again,
   which the plain rule keeps. Edges on one of the cell's lines are joined to their ends. A
   ring that is all rear (a hole round land out of reach) is thinned from its smallest vertex,
   and a chord back to that vertex, of no length, holds nothing (round C2: before, the
   look-ahead reached the ring's own start from its first vertex and a hole of at most eight
   vertices fell to one point).

**Both methods.** The strips reach 40 m and never meet the rear; the box split fills the land
up to it. A road in open country so has land on both sides, and a road that ends has it up to its
end. Nothing lies beyond a road end: the cap of a road end in large land is a land edge
([3.8](#38-edge-kinds)), because that is where the road goes on.

**Reason.** The union is a set: it has no order, so the same roads give the same blocks whatever
the order of edits. It reads only what lies within twice the reach of the cell (its land
reaches the apron's depth past its lines, and the aprons that take land from it as far again),
so an edit changes the cells within 122 m of the changed chains and no other. World lines do not move when a road is
split, joined or turned round, which no station along a road can promise. Two streets that face
each other across less than twice the reach share one block, and the split deals with them as it
does in a closed block.

**Bound.** `O(v log c)` for the curb of a cell that `c` chains of `v` vertices touch, besides
the thinning; then `O((A + P) log (A + P))` per cell for `A` aprons and `P` edges of its curb
(the overlay's sweep), and `O(n c)` to label `n` outline edges against the `c` curb edges in
their 8 m hash cell. Since round C1 a cell whose aprons reach into the cells round it pays the
two overlays again in each of them, with that cell's curb and the aprons taken out there, and
one overlay that joins the pieces: at most nine and one more, and as many as before where its
streets come no nearer a line than the reach. A cell with no curb edge inside it reads the
rings of the closed blocks that touch it once. Met as built since round B4b: no cell walks a loop. Round B2's cell walked
every vertex of each large-land loop whose bounding box met its window, once per cell the
loop ran through.

**Sides and keys of a part.** A street side is a longest run of outline edges on street edges
of one run of one loop. Its end is a node's ([3.9](#39-street-sides-dead-ends-and-keys)) when
the outline reaches the end of the loop's run there; otherwise it lies on one of the cell's
lines and takes the cell-line key (the cell's clipped edge at the world's border counts as the
line it replaces). A run that a cell line only cuts is still one run: a side that follows the
curb along a line into the next cell's edge and back is one side. An end that is neither is a defect; none has been seen (round B4 reported
one that round B4b could not make again, [3.14](#314-decided-for-review-and-open)). A part's passes
through a node, for the visit numbers, are the passes of the chain edges that lie on its
outline, in whole or in part; a curb edge ends at the cell's lines, so a pass beyond a line
is the next cell's. A cell is worked when it has curb of its own: since round C1 only its own
aprons give it land. A part's outline can run along a street edge of the curb of a cell round
it: a street along the cell's line, whose curb edge belongs to the cell that begins there,
facing land that the part's own streets reach as well, which the cell it lies in keeps. That
side's ends are found as any other's: at a node, or on one of this cell's lines, with this
cell's number along the line in the key.

**Worked examples.** Metres; `x` east, `y` is world z; a two-lane road with 1.5 m sidewalks,
whose chains run 5 m from its centre line (`rust/src/config.rs` `LANE_WIDTH`,
`SIDEWALK_WIDTH`); cell lines at multiples of 512. All seven are tests with these coordinates
(`parcels/blocks/tests/large.rs`; examples 1, 2 and 7 exactly as written, 3 and 4 moved into
the first cell, 5 and 6 on a corner of four cells).

1. *A lone road* from (100, 200) to (400, 200). Its chains are `y = 205` and `y = 195`; rows,
   the road ends' 1 m arm runs and the span are in one line and thin to two vertices each. Two
   blocks, written counter-clockwise:
   north `(100, 205) (400, 205) (400, 265.5) (100, 265.5)`, south
   `(400, 195) (100, 195) (100, 134.5) (400, 134.5)`. In each the first edge is the street side;
   the other three are an end edge, the rear and an end edge, all land edges. The caps (half
   circles of 5 m round both ends) are land edges of no block.
2. *The same road across a cell line*, from (300, 200) to (800, 200). The line `x = 512` cuts
   both sides: north `(300, 205) (512, 205) (512, 265.5) (300, 265.5)` in cell (0, 0) and
   `(512, 205) (800, 205) (800, 265.5) (512, 265.5)` in cell (1, 0), and the same to the south. The
   edges on `x = 512` are land edges with the same two end points in both cells. When the road
   is later drawn on to (1100, 200), the blocks of cell (0, 0) are the same bytes; those of
   cell (1, 0) now end at `x = 1024`.
3. *Three sides of a square:* road A from (100, 100) to (400, 100), road C from (100, 180) to
   (400, 180), and a link from (100, 100) to (100, 180). The land between A and C is 70 m
   across, less than twice the reach, so the aprons of `y = 105`, `x = 105` and `y = 175` cover
   all of it: one block, bounded by one street side that runs round both inside bends and
   closed at `x = 400` by a land edge from (400, 105) to (400, 175), the two end edges in one
   line. (As built the block has 10 vertices. The inside of each bend is rounded and its first
   sample lies 2 cm off the straight curb, so the thinned curb is a chord that leans 2 cm in
   293 m and its apron's far corner lands 4 mm past the line `x = 400`; the rear thinning of
   step 6 takes the step out.) Outside, the aprons of `y = 95`, `x = 95` and `y = 185` and the triangles at the two
   outside bends make one block that wraps the three roads, with end edges at `x = 400`.
   Drawing the fourth side at `x = 400` later turns the inside into a closed block with the same
   three curbs.
4. *A road beside a road that takes no buildings:* a street along `y = 0` and a road without
   sidewalks along `y = 40`, whose chains run 4.25 m from its centre line. The street's north
   apron (from its chain at `y = 5`) reaches `y = 65.5` and crosses the other road. Less the road land it falls in two parts: the land
   between the roads, a block with the
   street's curb as its side and the other road's chain as a land edge, and a strip north of the
   other road with no street edge, which is no block.
5. *The band at a bridge's abutment (round C1).* The four streets of 3.9, example 1, corners
   (0, 0), (120, 0), (0, 80) and (120, 80), each running 60 m on past its corners to a road
   end, with the north street a bridge. The west street's east curb `x = 5` ends at
   (5, 73), 2 m short of the deck's edge `y = 75`, where a curb return of 2 m rounds the
   corner to (7, 75) and leads on to the bridge's own land edges; north of the bridge its
   curb begins again at (5, 87). Before round C1 an apron ended square to its street, and the
   14 m band from `y = 73` to `y = 87`, under and beside the deck, was in no block. Now the
   frontage stops at both places, so the side lays a quarter circle of 60.5 m round (5, 73)
   from `(65.5, 73)` to `(5, 133.5)`, and round (5, 87) from `(5, 26.5)` to `(65.5, 87)`;
   the east street the same, mirrored. The band is land, and the land south of the bridge
   and north of it is one block of five street sides (8 blocks in the layout, 9 before).
6. *A curb return beside a short street (round C1).* In example 5 the streets north of the
   bridge end after 55 m, at road ends at `y = 140`, whose caps lay nothing. The first chord
   of each curb return beside the bridge is 0.57 m long and leans a few degrees from the
   bridge's line; its apron reached 60.5 m and stood 5 m out past that street's end edge, a
   strip half a metre wide up to `y = 144.96`. The return lies between the bridge's land edge
   and one street, so its aprons are cut to that street's strip produced 60.5 m back through
   the corner: the block now ends at `y = 140`.
7. *A street beside a cell line (round C1).* A road from (541.5, 100) to (541.5, 400): its
   west curb `x = 536.5` lies 24.5 m east of the line `x = 512`, as along the benchmark city's
   west edge. Its west block is `(476, 100) (536.5, 100) (536.5, 400) (476, 400)`, the full
   60.5 m, a block of cell (1, 0) whose origin is cell (0, 0)'s corner, with one street side
   from road end [0] to road end [1]. With the road at `x = 520` (curb 3 m from the line) the
   block reaches `x = 454.5`. A second road from (440, 100) to (440, 400) in cell (0, 0) faces
   the same land with its east curb `x = 445`, whose aprons reach `x = 505.5`: the land from
   445 to 505.5 lies in cell (0, 0) within reach of its own street and is cell (0, 0)'s block;
   the land from there to the first road's curb is cell (1, 0)'s. The two meet on `x = 505.5`
   exactly: a seam along a world axis needs no widening (step 3).

### 3.6 Land that is no simple polygon

| Case | Rule | Reason |
| --- | --- | --- |
| A dead-end road standing in a block | No rule. The loop runs up one side of the road, round its cap and back, and a road has width, so the outline is simple. The cap is a dead-end side ([3.9](#39-street-sides-dead-ends-and-keys)). | The roadbed's cap is already the outline. |
| A road loop or a lone road standing in a block, or a part of large land that goes round road land or round land out of reach: a **hole** | The land is cut along one straight line through the hole: the line of constant x through the middle of the hole's bounding box when the box is at least as wide as it is tall, else the line of constant y through its middle (the middle rounded down to a millimetre). The line runs through the whole piece of land, which so falls into two or more pieces. The cut is the cut of [section 8.4](#84-the-cut-of-a-piece-along-a-line) with the direction `(1, 0)`, axis 0 or 1; a cut end on a curb is made on the curb's edge as the land was given it, however often that stretch is cut. If the cut cannot be made, the line of the other axis through the box's middle is tried; if neither can, that piece is a defect and the other pieces stand. Holes are cut one after another: while a piece has a hole, the hole with the smallest vertex is cut. Cut edges are land edges. A piece without a street edge is not made. | The split takes no hole. A slit to the hole would make an outline that touches itself. One line through the hole always parts it, and each piece keeps its corners whole. |
| An outline that touches itself | Not expected from pieces: road land has width, a road alongside another is refused and roads that touch are joined ([`roads.md`](roads.md#roads-alongside-are-refused-round-js5d), [JS4a](roads.md#roads-that-touch-join-round-js4a)). Every outline is given the exact test, and one that fails it is a defect. **Round B2 found one way it does come from pieces:** the roadbed's inner chain steps back on a bend near a junction ([3.1](#31-what-the-roads-give), last row), and the outline then crosses itself in a loop a few millimetres wide. That one shape is mended before thinning ([3.3](#33-the-lattice-and-the-curb-as-sampled)); any other outline that fails the test is a defect. | No other repair: a bent outline would put parcels on a road. The cut of a step back moves the outline only to where the road's land ends. |
| Very large land | Large land ([3.5](#35-large-land)). No closed block is wider than the closed-block limit; since round C1 a part of large land reaches at most the apron's depth past its cell's lines, so it is at most 633 m across. | Far under the split's 2 km. |

A **defect** makes no block. It is counted and named by its pieces' owners, in tests and on the
debug channel, as the roadbed reports a node it cannot lay out. As built (round B2) a defect
carries its cause, the smallest vertex of the land at fault and the owners
(`parcels::blocks::Defect`). As built (round B3, `blocks/holes.rs`) the hole cut serves closed
blocks and large land alike. The causes `RoadInsideClosedBlock` and `LargeLandWithHole` remain
for a piece that no line through the middle of its hole could cut on either axis, and for a
closed block one of whose island loops gave no loop; no layout and no block of the benchmark
city has produced either. A cut costs `O(n log n)` for `n` vertices and the exact test of its
pieces `O(n^2)`; each cut takes its hole out, or leaves it whole in a piece that the same line
cannot cut again, so land with `h` holes is cut at most `3 h` times.

**Built parcels (round F1b, `holes::cut_holes_keeping`).** A root of the reach rule
([3.10](#310-deep-blocks-under-the-box-split)) may hold built parcels, and no cut may run
through one. On each axis the line is the middle of the hole's box as above unless a built
parcel the piece holds (by the exact overlap test) blocks it; a parcel blocks every value from
its least to one below its greatest on the axis, so the line `v` runs only beside parcels lying
wholly at or past `v + 1` or at or before `v` (the cut's crossings are rounded inward onto
`v` or `v + 1`, section 8.4). Then the line is the value nearest the middle, strictly inside the
hole's box, that no parcel blocks, the smaller on a tie; if there is none, the other axis; if
neither has one, the piece is a defect (the root cannot be made). A piece of the cut that then
holds a parcel's vertex outside it (the cut's crossing on the curb rounded inward, so the
piece's curb edge runs a fraction of a millimetre inside the parcel's vertex beyond) has the
vertex put on its nearest edge, both halves keeping that edge's kind and side. Land without
built parcels is cut as before, byte for byte. `O(b n)` more per cut for `b` built parcels.

**A divided built parcel joined to one piece (round F1c, `holes::join_built`).** Where no value
on either axis is clear of the built parcels (a third of the parcels built along every curb
covers both axes of the hole's box), the line is not given up. On the axis across first, then the
other, the values tried are the middle of the hole's box and then each value just clear of one
built parcel's box (one below its least, its greatest) strictly inside the hole's box, nearest the
middle first, the smaller on a tie (`holes::joining_values`). At a value the cut is made as above
and each built parcel the line divides is joined whole to one of the two pieces: the piece on the
side the parcel reaches farther past the line by its box takes it, the negative side on a tie.
The cut segment through the parcel, which the two pieces share, is replaced in both by the
parcel's own boundary on the giver's side, between the exact crossings of the segment with the
parcel's edges, each rounded to the nearest lattice point not strictly inside the parcel. Where
an end of the segment lies at the parcel (inside it, or within 8 mm2 squared distance of its
edge: the parcel stands on the curb, or on the hole's edge, where the line leaves the land), the
giver's ring leaves the land's ring at the parcel's corner instead, and the stretch of the land's
ring within the parcel's frontage goes to the taker with its tags. The new edges are cut edges,
and the side ends the cut made are keyed as any cut's (by their place along the line). The value
is taken when every divided parcel is joined this way and both new rings are simple; a parcel
the line divides in more than one segment, or whose segment has both ends at it, refuses the
value. If no value on either axis is taken, the piece is a defect as before. `O(b)` cuts at worst
on such a piece, each with `O(v + m^2)` per joined parcel for its `v` vertices and the rings' `m`
(the simple-polygon test); nothing changes where a clear value exists.

### 3.7 Edges that are not roads

| Edge | Rule | Reason |
| --- | --- | --- |
| The map's border | Every cell is clipped to the world's rectangle; the clip edges are land edges. A closed block needs no clip: its roads lie in the world. | Land outside the world is no land. |
| Water | No part. | Today's zoning reads no water (nothing under `zoning/` names it), and growth's site solver refuses what cannot be built ([section 17](#17-what-the-old-system-does-and-where-it-goes), terrain row). |
| Terrain | No part. | The split reads no terrain (the same row). |
| Bridges and tunnels | No part: they are not grounded, so the land under a deck and over a bore is one land with its surroundings. A grounded piece closes its outline across a structure's mouth with a wall run, a land edge; in large land the ground beside a mouth is covered only as far as the aprons of the streets there reach ([3.14](#314-decided-for-review-and-open), open). | Today's rule: decks and bores take no land ([`zoning.md`](zoning.md#roads-road-edits-and-placements-over-zoned-land-zone-09-zone-10-zone-11), rule 3; "land over a bore is free"). |
| Footpaths | A footpath is a grounded piece: its chains bound blocks as land edges. | Nothing is built on a path; it gives no street edge ([3.8](#38-edge-kinds)). |
| Built parcels, explicit sites, fields | No part of the outline: they are built land inside a block ([section 9](#9-built-parcels)). | As the split expects. |

**Bound.** The world clip is part of the cell's one overlay; nothing else here is read, so
nothing else costs.

### 3.8 Edge kinds

**A road side is a street** when all of these hold for edge `e` and side `s`. They are today's
rules, unchanged:

| Rule | Today's code |
| --- | --- |
| The side is walked: it has a sidewalk (`ROAD-109`). | `network/graph/data.rs` `Edge::walked_on_side`, `Edge::zones_side` |
| The road is not closed to buildings. A road type's zoning flag is this same flag; a roundabout's ring is always closed. | `Edge::no_building_spawn`, `Edge::zones_side`; [`zoning.md`](zoning.md#8-road-no-build-flag); `network/roundabouts.rs` `ring_edge` |
| It is a car road, not a walkway. | `zoning/cells/generation.rs` `edge_candidates` (`primary_type != TransitType::Road` makes no cells) |
| It fronts the ground: a live standard edge that is no tunnel's approach. A bridge, a tunnel and the whole approach span of a tunnel give no frontage. | `network/graph/data.rs` `RegionGraph::fronts_ground`; `network/roadbed/arms.rs` `is_tunnel_approach` |

`sidewalk_under_door` is a rule of road edits (a sidewalk with a door on it cannot be removed),
not of edges; it stays with them (`PARCEL-10`).

**Kind of each part of a chain:**

| Part | Kind |
| --- | --- |
| A span's chain; an arm's side run in a node piece | Street edge when that road side is a street, else land edge. |
| Sector samples at a node of two road arms (a bend, a change of road type, a turn pocket's hidden node) | Street edge when both arms' sides are streets (the side runs on), else land edge. |
| Sector samples at a junction, concave sector | Curb return when at least one of the two sides is a street, else land edge. |
| Sector samples at a junction, straight or convex sector (the far side of a T) | Street edge when both sides are streets (the side runs on), else land edge. |
| A road end's cap | Street edges of a dead-end side when the cap lies on a closed block, both sides of its road are streets, the node is no border connection (`NodeType::Border`) and no footpath is attached in the cap (it would part the cap in two); else land edges. |
| A footpath's runs where it is attached; a wall run across a structure's mouth | Land edge. |
| Rear, end edge, cell line, world border, hole cut | Land edge. |

Road arms are counted without attached footpaths, as the roadbed's crossing rule counts them.
A span's first chain (forward along the rows' first slot, the side of negative offsets) is
building side 1 and its second chain building side -1. In a node piece an arm runs away from
the node and its left is the side of positive offsets: that is building side -1 where the arm
is its edge's start, and building side 1 where it is the edge's end. Both are pinned by the
layouts with a sidewalk on one side only.

**Bound.** `O(1)` per chain part, `O(degree)` once per edge end for the approach test.

### 3.9 Street sides, dead ends and keys

**A street side** is a longest run of street edges that no break parts. A break is: a curb
return; a land edge; the start or end of a road end's cap. A side so runs along one road through
joints, bends, changes of road type and the straight-through sides of junctions, and ends at a
street corner, at a road end, where the road stops being a street, or at a cut (a cell line, a
hole cut). A side that is the whole outline is closed.

**Reason.** A joint or a bend is how a road was drawn, not a place. If a side ended at the far
side of every T, a side street added across the road would re-cut the houses on this side.

**A dead end** is a road end: a node with one live arm (`NodeRole::RoadEnd`, the layout's
`NodeKind::Terminal`). Its run is the cap's samples, a side of its own with the dead-end mark
([3.8](#38-edge-kinds) says when). The 1 m arm runs before and after the cap belong to the
road's two ordinary sides. Nothing is guessed from the outline's shape.

**Keys.** `anchor(tag, a, b) = mix(mix(tag ^ mix(a)) ^ b)`, with `mix` of
[section 7.2](#72-preparation). Roles and directions are those of the counter-clockwise outline.

| Key | Is |
| --- | --- |
| A side end at a node | `anchor(0x4E0D, node id, role x 2^32 + visit)`. Roles: 0 a side starts here, 1 a side ends here, 2 and 3 the start and end of a cap, 4 a closed side (both its keys; the node is the smallest node id on the outline). The node id is the canonical one (`get_valid_node`). |
| `visit` | 0 when the outline passes the node once. When it passes it more than once (a dead-end road leaves a junction into the block), the passes are numbered counter-clockwise about the node, beginning with the pass through the sector that ends at the arm with the smallest edge id (the roadbed's sector `i` runs from arm `i` to arm `i + 1`; an arm that is both ends of one edge counts its start first). A footpath attached in a sector parts it into chains, numbered along the sector. A joint has no piece: the two sides of the road through it are its two sectors, numbered the same way. A pass with no side end still counts. |
| A side end at a cell line | `anchor(0x11E0 + axis, line x 2^32 + cell, role x 2^32 + rank)`: the line's number and the cell's number along it (each as 32 bits, two's complement), and the rank of this end among the block's ends of that role on that cell edge, by position. |
| A side end at a hole cut | `anchor(0x0C07, the key of the land before the cut, role x 2^32 + rank)`. Roles 0 (a side starts here) and 1 (a side ends here), for a cap's stretch too. `rank` counts this end among the ends of that role which the cut made, in all its pieces, by position along the cut's line (ascending y on a line of constant x, ascending x on a line of constant y). At each end point of a cut segment a side ends in one piece and starts in the other, and the two have one rank. An end that a cut does not make keeps its key: a node's, a cell line's, or an earlier cut's. |
| A closed block | `mix(0xB10C ^ fold)`, `fold` over the node keys of its sides' ends in ascending order: `f = mix(f ^ key)` from 0. |
| A block of large land | `mix(anchor(0xCE11, cell x x 2^32 + cell z, fold) ^ tie)`, `fold` over its sides' node and cell-line keys; `tie` is 0, or, for parts of one cell with equal folds, their rank by smallest vertex. The cell is the one whose curb the part's land is of ([3.5](#35-large-land), step 3, round C1): the part can reach into the cells round it. |
| Piece `k` of a hole cut | `mix(K ^ mix(0xD0 + k))` for land with the key `K`, in the cut's order of pieces (the side of smaller coordinates first, then along the line), as the split numbers its own hole cuts. `K` is the key the land has as one block with its holes: a closed block's (folded over the sides of its ring and of its islands) or a part of large land's. A piece that still has a hole is the land before the next cut, with its own key as `K`. A piece that is not made (no street edge) keeps its number. |
| Land with holes, before the cut | `visit` numbers count the passes of all its rings (the outer ring and every hole), so they do not depend on where a cut falls. A side that is a whole ring (the outer curb of a ring road) is closed: both its keys name the smallest node id on that ring. A part of large land with a hole takes its `tie` rank among the cell's parts before it is cut. |

**Where a side end lies.** At the node whose piece holds the break; where two spans meet at a
joint (the road stops being a street there, or a structure's mouth closes the outline with a
wall run), at the joint.

**Why they hold.**

| Event | Keys |
| --- | --- |
| Other vertices of the block move | Unchanged: no coordinate is in a key. |
| A road elsewhere is edited | Unchanged: ids are not reused. |
| A road of the block is split by a junction on its other side, or by a joint | Unchanged: the side runs through the new node, and no edge id is in a key. |
| A joint dissolves; a road is bulldozed and drawn again between the same nodes | Unchanged: the nodes keep their ids (3.1). |
| A road is drawn the other way | Unchanged: roles come from the outline, not from the edge's direction. |
| Save and load | Unchanged: node ids are saved state. |

**Where a key must change.** A side's end moves to another node (a new street corner on the
side: only that end's key is new); a node is replaced by another (a roundabout takes a junction's
place; two nodes merge and the alias leads to the other id); the corners of a block change (a new
street into it: the block key is new); the order of two roads' crossings on one cell edge
changes; in a block that passes one node twice, the arm with the smallest edge id changes (the
two passes change numbers; the block's key folds the same keys and stays). In land with a
hole: the corners of the land or of the road inside it change (the land's key is new, and with
it every piece's key and every cut end's); the cut's line comes to cross other sides, or the
same sides in another order (an edit that moves the middle of the hole's box, or turns its
longer side); a side's own end comes to lie on the other side of the line. A hole's box is
made of coordinates, so an edit that lengthens the road inside a block moves the cut and the
two pieces' outlines; their keys stay as long as the line crosses the same sides in the same
order.

**Land across a cell line (round C1).** A part of large land now takes the land across its
cell's lines that its own streets reach ([3.5](#35-large-land), step 3). That moves land,
not curb: a side still ends where its curb ends, at a node or where a cell line cuts its run,
and the keys of 3.9 are made as before, of node ids and world lines. No side that ended on a
cell line ends elsewhere since round C1, so no key rule was needed for one. A part keeps the
key of the cell whose curb gives its land, wherever its land lies. Two events move land
across a line without changing a key: a street drawn in the cell across that comes to reach
the same land (the land goes to that cell's part, both keys stay), and a street that runs
along a line, drawn or bulldozed (its sides' keys are those of its own nodes and of the lines
that cut it).

Block keys of two closed blocks are equal only when both have exactly the same corner nodes (two
blocks between three roads that join the same two junctions). The split needs no uniqueness;
whoever needs it (growth's parcel ids, `PARCEL-08`) adds a world position.

**Worked examples.** Node ids in brackets.

1. *A block of four streets* with corners at nodes [10] (0, 0), [11] (120, 0), [14] (120, 80)
   and [13] (0, 80). Its south side runs from [10] to [11]: start key
   `anchor(0x4E0D, 10, 0)`, end key `anchor(0x4E0D, 11, 2^32)`. Block key: `mix(0xB10C ^ fold)`
   over the eight node keys.
2. *An edit that changes no key.* A side street is drawn south from (60, 0): node [27] is made
   there and the south street's edge is split (`split_edge_graph`: one half keeps the id, the
   other gets a new one). On this block's side, [27]'s sector is straight, so its samples are
   street edges and the side still runs from [10] to [11] with the same two keys; the new
   vertices lie in the line and are thinned away. Side keys, block key and outline are the
   same; the free parcels are the same.
3. *A new street through the block* from [30] (60, 0) to [31] (60, 80). Two blocks. In the west
   one the south side runs from [10] to [30]: start key `anchor(0x4E0D, 10, 0)` as before, end
   key `anchor(0x4E0D, 30, 2^32)`, new. Widths hashed from [10] keep their places; those from
   the new corner are new. Both block keys are new: the corners changed.
4. *A dead-end road into the block* from [40] (60, 0) to its end [41] (60, 40). The outline
   passes [40] twice. Sides: [10] to [40] (end key: [40], role 1, visit 0), up the road's west
   side from [40] to [41] (keys [40] role 0 visit 0, [41] role 1), the cap (keys [41], roles 2
   and 3, dead end), down its east side from [41] to [40] (keys [41] role 0, [40] role 1
   visit 1), and [40] to [11] (start key: [40], role 0, visit 1). [40]'s arm with the smallest
   edge id is the west one (the half that kept the street's id), and the sector that ends at it
   is the one between the dead-end road and the west arm: the west pass is the first. Tested
   with these node ids; with the east half given the smaller id the two numbers change over.
5. *A side cut by a cell line.* In example 2 of 3.5 the north side in cell (0, 0) starts at the
   road end and ends on the line `x = 512`, world line 1 of the x axis: end key
   `anchor(0x11E0, 2^32 + 0, 2^32 + 0)`.

**Bound.** `O(sides)` per block; a visit number costs `O(degree)`.

### 3.10 Deep blocks under the box split

The box split fills its block, and land it cannot give a street stays with a parcel
([section 8.3](#83-order-of-work)). On a block much deeper than its plots this gives parcels as
deep as half the block: by the rules of section 8, a block of 400 x 400 m ends in parcels of
about 25 x 180 m. Real blocks are seldom that deep; a player's loop of main roads usually is,
and a building on such a parcel would stand in the way of every street drawn later.

*Round F1* rounds a root's crossings on the outline inward and puts back an outline vertex the
overlay dropped, so every root lies inside its block; and joins a built parcel the roots hold only
in part ([20.14](#2014-as-built-round-f1)).

**Rule (the user's decision of 2026-12-06; built in round C2).** When a closed block is cut by
the box split, the split is given the block's land within the reach of its street edges: the
union of the shapes of [3.5](#35-large-land), step 2, on every street edge and curb return of
the block, its dead-end sides included, cut to the block. Where that is the whole block (every
block up to 121 m across) the block is passed unchanged, with its own vertices. Otherwise each
connected part with a street edge is one **root**, holes cut as in
[3.6](#36-land-that-is-no-simple-polygon); root `k` has the key `mix(K ^ mix(0x7E1 + k))`, the
roots ordered by their smallest side key, then smallest vertex. The strips are always given the
whole block: they stop at their own depth. Large land is given as it is: its parts are made by
reach already.

So box-split land reaches 60 m from a street in every block, closed or not. Closing a loop of
roads leaves the depth of the land's parcels where it was; it does not leave the parcels
themselves: the land's key changes (a part of large land's becomes a closed block's root key)
and so does its shape where the new street reaches ([3.15](#315-build-plan), round C2). The
block stays the unit for paint, keys and the cache. The split is not changed: this chooses its
input. Blocks up to 121 m across, the sizes the research measured for this land, are cut
exactly as before.

**As built (round C2, `blocks/reach.rs`).**

- **The entry.** `parcels::blocks::split_input(block, method)` gives the blocks the split is
  given for one `RoadBlock`: the block itself (borrowed) for the strips, for large land, for a
  block the early exit passes and for one the reach covers whole; else its roots. The roots are
  `RoadBlock`s in the block's own frame (the block's `origin`), each with its outline, kinds,
  sides, key and the built parcels it holds. `parcels::blocks::split_road_block(block, profile)`
  cuts what `split_input` gives and returns the free parcels in the block's frame, the roots'
  in their order; the caller keeps the built parcels as `split_block` has it. It is what the
  tests, the price list's city record and the book's free parcels call. Since round W2 the
  paint's cut (`paint/zone.rs`, `cut_painted`) takes the `RoadBlock` and cuts what
  `parcels::blocks::split_blocks(block, method)` gives, the blocks of `split_input` in the
  split's normal form, which `split_road_block` cuts too; under the box split it keeps each
  root's tree beside its parcels ([19.14](#1914-as-built-round-w2)).
- **The shapes of a ring.** The shapes of section 3.5, step 2, are made by large land's own
  routines (`large::street_shapes`, `large::cut_return_to_streets`). Outline edge `i` runs
  with the land on its left; as the chain runs it is the edge from vertex `i + 1` to vertex
  `i`, and the chain's next edge is the outline's edge before it. The walks past curb returns
  wrap round the ring. **A closed block does not say which of its land edges is a road end's
  cap** (a cap is land in a closed block only with a footpath in it, at a border node, or where
  one side of its road is no street), so in a closed block every land edge stops a frontage and
  lays its quarter circle (decided for review, [3.14](#314-decided-for-review-and-open)).
- **The early exit.** No overlay for a block whose bounding box is at most 100 m on one of its
  axes, that has a street edge, whose every edge is a street edge or a curb return, and none of
  whose vertices turns away from its land by more than 36 degrees: at a vertex where the
  counter-clockwise outline turns right, with `c` and `d` the cross and dot products of the
  edges in and out, `d > 0` and `c^2 x 10^6 <= 527,864 d^2` (`tan^2 36 deg = 5 - 2 sqrt 5 =
  0.5278640...`, rounded down). Every point of such a block lies within 50 m of its outline
  (along the narrow axis the nearer side of the box is at most 50 m away, and the way there
  leaves the block). Where the nearest point of the outline is inside an edge, that edge's
  apron covers the point (60.5 m deep); where it is a vertex, that vertex turns away from the
  land (no point of the land has a vertex that turns towards it as its nearest), and the
  triangle of the turn covers the land within `60.5 m x cos 18 deg = 57.5 m` of it. No curb
  return lies beside a land edge, so none is cut, and no frontage stops. The design's numbers
  hold; it left out "has a street edge" (a ring of curb returns alone lays nothing).
- **The cut.** One overlay: the block's outline and the union of the shapes, read by the
  non-zero rule, intersected, on coordinates counted from the block's first vertex. Each part
  is read as large land's parts are ([3.5](#35-large-land), steps 5 and 6, by the same code):
  an edge that lies on an outline edge (within the lattice rounding, running the same way)
  takes that edge's kind and side, and neighbouring edges on one outline edge are that edge
  again; every other edge is a land edge, the **rear** where the reach ends, thinned by the
  rear sag. No parcel fronts on a rear: the box split counts frontage on street edges only.
  The result is the whole block when it is one part without a hole whose every edge lies on
  the outline: the overlay's rounding of crossings on the outline's edges (at most 0.71 mm)
  is taken up by the labels, and the block is passed with its own vertices.
- **Roots.** Each part with a street edge. A street edge lies wholly in its own apron, so each
  side of the block is one run of one root, with the block's keys. The roots are ordered by
  their smallest side start key, then their smallest vertex, and take the keys above. A root
  that goes round land out of reach is cut by [`holes::cut_holes`](#36-land-that-is-no-simple-polygon)
  with its own key as `K`: its pieces have the keys of 3.9's hole cut, and a side that the cut
  parts ends at the cut with the cut's keys (a closed side at both of its new ends). A root
  whose outline fails the exact test or whose hole no line cuts would give the block whole
  (counted; never seen without built parcels; with a third of the parcels built, 7 of the 299
  test blocks and 1 of the town with bends', round F1b; 2 test blocks after round F1c, 20.14).
- **Built parcels** ([section 9](#9-built-parcels)). A root's land is the reach or the built
  parcels' land. A built parcel one of whose vertices, or the middle of one of whose edges,
  lies strictly inside the block and outside the reach (built under the strips and the block
  then cut by the box split, or built before a street was removed) joins the union, widened by
  the seam of 3.5 (the parcel and the seam's hull of each of its edges: every point within
  2 mm of it on each axis), and the overlay is made again; the root's edges along the widened
  parcel are labelled to its hull's edges and so joined, not thinned. The overlay's rounding
  cannot then cut into the parcel. A built parcel within the reach changes nothing: the roots
  are the same as without it. Each built parcel is given to every root it shares area with;
  one whose land touches no street's reach is in no root (its part has no street edge) and is
  kept as saved by the caller. *Round F1b:* every root holds each built parcel it is given
  whole. Where a part's outer ring holds a built parcel only in part (at the curb, where the
  parcel's vertices sit within the lattice rounding of the curb and the ring's edge runs from a
  crossing rounded inward or snapped by the overlay), every vertex of the ring strictly inside
  the parcel is dropped and every vertex of the parcel strictly outside the ring is put between
  the two ends of the ring's nearest edge (exact; the first on a tie); a new edge lies on outline
  edge `i` when both its ends do (within 1.41 mm of its line and inside its extent), else it is a
  rear (`reach::built_put_back`). A root's hole cut keeps its line off built parcels
  ([3.6](#36-land-that-is-no-simple-polygon)). *Round F1c:* where a chord left by dropping a
  run of the ring's vertices inside a built parcel would cross into a polygon the land was kept
  off (20.3, step 2.3) or out of the block, nothing is dropped: each such run is replaced by the
  parcel's own boundary, counter-clockwise, between the exact crossings of the run's entering and
  leaving edges with the parcel's edges, each rounded to the nearest lattice point not strictly
  inside the parcel (`reach::around_built`, through `reach::drop_or_around`); elsewhere the
  vertices are dropped as above (the surgery everywhere split street sides on the benchmark city,
  its new edges along a parcel's frontage being rears: 45 more city cuts gave no parcels). Then
  the parcel's vertices outside the ring are put on it as above. In
  land holding built parcels, an edge of a root's outer ring that lies on an outline edge (both
  ends within 1.41 mm of its line, inside its extent, running its way) takes that edge's label,
  and neighbouring edges on one outline edge are made one (`reach::onto_outline`, after the
  crossings are rounded inward): where a built parcel joined beyond the reach stands on the curb,
  the 2 mm hull of its side edge ends within a millimetre or two of the curb, and the overlay kept
  a few millimetres of it, or a short rear from it, as the land's edge there; read as land, that
  edge broke the street side in two and the root could not be made (test blocks
  `d47a7f4ac9cdd1b5`, `da36be104d98c504` and `f85d9f9168f9059f`, which F1's rule failed too). A divided
  built parcel in a root's hole cut is joined to one piece ([3.6](#36-land-that-is-no-simple-polygon)),
  and a piece of the hole cut holding a built parcel in part has the same surgery as a root's
  ring before the parcel's outside vertices are put on it. A joined built parcel's edge with an
  end on the outline (within the lattice rounding, 2 mm2) lays no seam either: its hull reached
  the curb beside the parcel and left a 2 mm strip of land along it, which the box split gave to
  a free parcel fronting on curb its cut does not zone; the parcel's own edge is labelled
  instead, and the put-back holds the parcel whole there.
  Blocks without built parcels do not move. The hole
  cut of a closed block with a road in it (round B3) is given no built parcels: the block maker
  cuts before any is known.

**Bound.** `O(n)` for the early exit, for `n` outline vertices. Otherwise one overlay for the
union, `O((A + n) log (A + n))` for its `A` shapes; one more for each curb return edge beside a
land edge (its cut, as in large land), and one more where a built parcel lies beyond the reach;
`O(m)` to label the `m` edges of the result through the 8 m lookup cells, the rear thinning,
`O(r^2)` for the exact test of each root of `r` vertices, and the hole cut's cost
([3.6](#36-land-that-is-no-simple-polygon)) for a root with a hole; `O(b (m + v))` for `b`
built parcels of `v` vertices. Stated on `reach::roots_of`.

### 3.11 Which blocks an edit touches

Built in round B4 as `parcels::blocks::BlockStore` (`blocks/store.rs`); large land by place
in round B4b; wired into the running game in round W1 ([19.13](#1913-as-built-round-w1)),
where the parcel book holds one store and keeps it in step with the roads.

**Unit.** The store holds closed blocks (one entry each) and world cells of large land (one
entry per cell, with all its blocks). Beside them: for every chain (piece and chain number) the
loop it is on, or that it is large land's curb; per 512 m world cell the rings, the small
island loops and the chains of large land's curb that touch it; and per world cell that curb,
thinned ([3.5](#35-large-land), step 1). Each entry keeps its blocks: outline, split input,
keys. Free parcels are not in the store yet (`PARCEL-08`, `PARCEL-09`).

**As built: what the store holds.**

| Thing | Is | Named by |
| --- | --- | --- |
| Piece | The chains of one grounded piece on the lattice, with their sections. | The roadbed's piece id. |
| Chain | One chain or wall run. | Its piece and its number in the piece: the order in which the pure function gathers chains. |
| Loop | Only a loop no wider than the closed-block limit: the chains that follow each other from corner to corner; its vertices before and after thinning; its class (ring of a closed block, island loop in large land, island loop in a closed block). | Its smallest chain, which is the chain the pure function starts the loop at. So a loop's vertices, runs and passes have the same numbers in both. |
| Large land's curb | The chains of every wider loop, and of every small island loop that stands in no closed block. A wider loop is held nowhere: each of its chains only says that it is on one. | The chains. |
| Curb of a cell | The stretches of large land's curb inside one world cell, cut at the cell's lines and thinned: the pure function's `cell_curb` of the chains that touch the cell. | The cell. |
| Closed entry | A ring of at most 512 m with the island loops inside it, and the blocks its hole cuts give. | Its ring. |
| Cell entry | The blocks of large land in one world cell. | The cell. |
| Chain index | Each chain's loop, or that it is large land's curb. Corners: per corner the chains that begin there and how many end there. | |
| Chunk index | Per world cell: the rings and the small island loops whose bounding box touches it (at most four cells each), and the chains of large land's curb whose bounding box touches it. | |

**A closed block with road land standing in it** is one entry that gives several blocks: the
pieces of its hole cuts ([3.6](#36-land-that-is-no-simple-polygon)), which share the land's key
as the root of their own. The chains of an island loop belong to the island loop, and the
island loop to the entry of the closed block that holds it, so an edit of a road that stands in
a block makes that block again. An island loop finds the ring round it among the rings of the
world cell of its first vertex: the innermost whose polygon holds that vertex
([3.4](#34-closed-blocks-and-large-land)). A hole's line is placed by the hole's bounding box,
so an edit that lengthens the road inside a block moves the cut and changes both pieces'
outlines, whatever their keys do ([3.9](#39-street-sides-dead-ends-and-keys)).

**What invalidates.** The store is told, and computes nothing until it is asked to bring
itself up to date (`BlockStore::update`).

| Change | The store is told | Marks |
| --- | --- | --- |
| The roadbed rebuilt, swapped or dropped a piece (every road commit, bulldoze, undo, in-place edit) | `note_rebuilt` with the roadbed's own record of rebuilt owners (`RoadbedSystem::take_rebuilt_owners`, 3.1). The store needs its own tap on that record at wiring; today the road tool takes it. | Each rebuilt node's piece; each rebuilt edge's span **and the node pieces at its two ends**. |
| A road side starts or stops being a street without a new piece (the no-build flag) | `note_edge` | That edge's span and the node pieces at its two ends. |
| The whole roadbed was rebuilt (first compile, load, terrain sync) | `note_rebuilt` with `all` | Everything: the next update makes every block from nothing. |
| A built parcel is added or released; paint changes | Not in the store yet. | That block's free parcels only; no outline. |

Why the node pieces at a rebuilt edge's ends (decided for review): whether a sector of a node
piece is a street edge, a curb return or land is read from the node's arms
([3.8](#38-edge-kinds)), and an arm can change that while the node keeps its piece. A tunnel
drawn from an edge's far end makes the whole edge an approach; the roadbed rebuilds the edge's
span, but not the node at its near end. A node whose own arms change is rebuilt by the roadbed
and needs no such rule.

**What an update does**, for the marked pieces, in this order. Parallel steps run in the
extension's shared pool and their results are installed in ascending order of piece, loop or
cell, so the thread count and the size of a batch of edits change nothing.

1. Each marked piece's chains are read again (in parallel). A piece that is gone or stands on
   no ground has none. Whether a piece is grounded is asked of the roadbed's own index, where
   the pure function's list of pieces comes from.
2. **A piece whose chains and sections are what the store holds is left alone** (compared
   point for point, corner for corner, section for section). The roadbed rebuilds every span
   round an edited node whether or not its mouth moved, and the rule above reads nodes that
   seldom change; those cost the read alone. Of every other marked piece the old chains leave
   the links and the new ones enter them.
3. Every stored loop that had a chain taken out is dropped. Its chains that still stand, and
   every new chain, are seeds. A dropped ring's islands look for another closed block; a
   dropped island's ring is made again. A chain of large land's curb that is taken out drops
   no loop: it leaves the curb of the cells it touched, which are marked for step 9.
4. Each seed is followed from corner to corner until it comes back, or until the corners it
   has passed span more than the closed-block limit ([3.2](#32-loops)): then the walk stops,
   and the chains it passed are large land's curb. A walk that reaches chains another walk
   of the same update found to be large land's stops there too. A loop that came back is
   written from its smallest chain (in parallel: the points, the steps back of
   [3.3](#33-the-lattice-and-the-curb-as-sampled)); one that is wider than the limit after
   all (its curb bulges past its corners) is large land's curb like the others.
5. A new loop gets the class of its shape. A new ring puts every small island loop inside its
   bounding box in question, and so does each new small island loop itself.
6. Each island loop in question finds its ring, or none. One that changes hands marks both
   rings. The chains of an island loop in no closed block enter large land's curb; those of
   a ring, or of an island loop inside a closed block, leave it if they were in it. Every
   chain that enters or leaves marks the cells it touches.
7. New loops, and loops whose class changed, are thinned (in parallel).
8. The closed blocks whose ring is new or whose islands changed are made (in parallel), by the
   pure function's own `closed_block`.
9. The curb of each marked cell is made again from the chains the chunk index names for it
   (in parallel), by the pure function's own `cell_curb`, and compared with the curb the
   store held, edge by edge: ends, kind, sections, passes, where its run starts and ends,
   and what its stretch runs on into. The cells within the reach and a metre and a half of an
   edge that differs are marked (since round C1 within twice the apron's depth and a metre,
   122 m: a cell's land reaches across its lines).
10. The marked cells are made (in parallel), by the pure function's own `cell_blocks`, from
    the curb of the cell and of the eight cells round it and the rings the chunk index names
    for those nine cells. A cell with no curb of its own, or whose aprons reach no land, has no
    entry.

**Chains that do not link.** Where a chain end has no successor or two, or a loop is
degenerate, the pure function reports defects whose list depends on the order of all chains
([3.2](#32-loops)). The store does not follow such land by its parts (decided for review): it
drops everything, holds the pure function's result whole, and makes everything again at each
edit until the chains link. `BlockStore::irregular` says what was found. The layouts and the
benchmark city never get there; a bridge whose two mouths meet does (the roadbed's finding of
[3.14](#314-decided-for-review-and-open), open; one test keeps the store there).

**Where it runs** (the design; built in round W1, [19.13](#1913-as-built-round-w1): the job owns
the store, as decision 1 of 19.11 says). Like today's lot plan after a road commit
([`zoning.md`](zoning.md#automatic-lot-derivation-and-demand-integration-checkpoint),
[`simulation.md`](simulation.md#pure-jobs)): the commit starts a pure job on copies of the graph
and the roadbed; its result is adopted on the next frame, or before the next edit, save, growth
hour or paint preview that reads blocks, whichever comes first. The result is the same bytes as
making it inside the commit. As built the update changes the store in place; a job needs the
store's changed entries as a value, or a copy of the store, which round B6 decides. Round B5
measured both ([3.12](#312-performance-contract)): an edit makes four entries of a few
kilobytes, which the store lists (`BlockStore::last_made`); a copy of the whole store
(`Clone`) takes 1 ms for the benchmark city and grows with the city.

**A load equals the running game.** Blocks are a pure function of the saved graph (ids
included) and the roadbed, which a load builds bit for bit as the commit did. The store keeps no
history: no key, order or outline depends on what the block was before. Its tests compare the
store with blocks made from nothing after every edit, block for block, and its chains with the
roadbed's; test builds of the game will do the same once it is wired, as today's cells are
checked against a load's (`ZONE-29`).

**The bound.** For an edit that marks `p` pieces of which `c` have other chains than before:

| Step | Cost | Follows the edit? |
| --- | --- | --- |
| Read the marked pieces, compare, take chains out and in | `O(v + p log P)` for their `v` chain vertices among `P` pieces | Yes. |
| Walk from the chains of the `c` pieces and of the loops they were on; thin the loops that come back | `O(V)` for the chain vertices of the walks, each within a 512 m window | Yes. |
| Find the ring of an island loop in question | `O(rings of one world cell x their vertices)` each | Yes. |
| Make the closed blocks whose ring is new or whose islands changed | `closed_block`'s cost each | Yes. Shown by counters: the same street through the same block costs the same pieces, loops, vertices and closed blocks in a town of 4, 8 or 16 blocks' length, with the far half of a town removed and with the town doubled, and makes no cell ([3.15](#315-build-plan)). |
| Make the curb of the cells a changed chain of large land touches | `cell_curb`'s cost each: the chains that touch the cell | Yes (round B4b). |
| Make the cells of large land within reach of a curb edge that came out otherwise | `cell_blocks`' cost each: the curb of the cell and of the cells round it | Yes (round B4b). Shown by counters: a street through a block on a town's edge, a street out of the town into open land and that street lengthened each cost the same pieces, walks, vertices, curbs and cells in a town of 8, 16 or 32 blocks' length; a street out of the benchmark city's edge costs the same with the city's far half removed, as it is, and doubled ([3.15](#315-build-plan)). |
| While the chains do not link | Everything from nothing at each edit | **No**, in that state only. |

What "within a 512 m window" does not bound: a cell's cost is the chains that touch the
cell, so a road drawn as one edge of many kilometres has one chain that every cell along it
reads whole (`O(v)` each for its `v` vertices; the roadbed's piece is as long). A run of curb
is cut at the cell's lines, so no thinning reads past a cell.

**Large land by place, as built (round B4b).** Round B4 left a design for it here. What was
built, and where that design was wrong or silent:

- **The cell's read is a function of the chains near the cell** ([3.5](#35-large-land),
  steps 1 and 3), in the pure function and the store alike: the store calls `cell_curb` and
  `cell_blocks` on what the pure function would give them, so it is still equal to blocks
  from nothing bit for bit, which its tests compare after every edit.
- **The design: "each stretch is closed outside the window, round it, on its road side".**
  Built so, round the cell and 1 m outside it. Which way round does not matter: any closing
  outside the cell changes the winding inside by one number, and that number is set right
  afterwards.
- **The design: the winding at one point "read on a scan line through the window from the
  nearest chain of any loop".** Not built: a scan line can run along a road's length inside
  its land and meet no chain, and a crossroads on two world axes defeats two scan lines at
  once. Instead the point is taken beside an edge of the cell's own curb, where the land side
  is large land by what the curb is; and a cell without a curb edge inside it has one winding
  all over, which the rings that touch it decide ([3.5](#35-large-land), step 3).
- **The design: "the unit of large land's curb is the run, found by walking the chains both
  ways from a seed until the kind changes, a trace that stops at the 512 m window".** The
  two halves contradict each other for a run that has no end within a window, and such runs
  are common: the outer curb of a grid town is one run all round, since a side runs on
  through bends and the far sides of T junctions
  ([3.9](#39-street-sides-dead-ends-and-keys)). Thinning walks a run from its start, so a
  run that is read only in part has no thinning. Built instead: **a run is cut at the
  world's cell lines** ([3.3](#33-the-lattice-and-the-curb-as-sampled)), and the unit is the
  stretch of curb inside one cell. This moves outline vertices at cell lines by at most a
  millimetre on streets that do not run along a world axis
  ([3.15](#315-build-plan)).
- **The design: "a run's number is replaced by its first chain".** Not needed: nothing reads
  a run's number but to ask whether two curb edges are of one run. Two edges of one stretch
  are when the stretch numbers them alike; two edges of two stretches are when the one
  stretch runs on into the other across a cell line without a change of kind.
- **Silent in the design: what a walk does with a loop it cannot finish.** A loop wider than
  the limit is held nowhere. Its chains are large land's curb whatever it bounds, a town
  from outside or country from inside: the winding of step 3 needs no loop's class.
- **Silent in the design: which cells are made again.** Not the cells along a loop's
  bounding box, but the cells within reach of a curb edge that differs from the one held.
  A new junction on the far side of a street leaves that street's curb as it was, point for
  point; the edge still differs, in the nodes its sections name, and its cells are made
  again with the same outlines.

**A cell reads a margin past its lines (round C1).** The land across a cell line was the
open question of [3.14](#314-decided-for-review-and-open); the user decided on 2026-12-06
that a part takes it ([3.5](#35-large-land), step 3). In the store the unit of large land
stayed one function's business, as this section foresaw: `BlockStore::cell` makes a cell from
the curb of the cell and of the eight cells round it, and now from the rings of all nine
(each cell's road land is read from its own curb and rings). The margin is the apron's depth:
a cell's land reaches 60.5 m past its lines, and the aprons that take land from it reach as
far again, so the one distance by which cells are marked (`large::LARGE_REACH_MM`) is twice
the apron's depth, the seam and the metre for the labels: 122 m. It stays within the eight
cells round a cell (under 450 m), and the entries stay one per cell. The rule (the land a
cell's own aprons reach, the seam, the clip of each cell's piece) is the pure function's
`cell_blocks`, which the store only calls.

### 3.12 Performance contract

It replaces the cell system's ([`zoning.md`](zoning.md#9-performance-contract)) and has the same
form. The ceilings are first values from this design; round B5 measured them (the last column
and the record under the table), and a miss is reported, not relaxed.

| Clause | Bar | Proved by | Measured (round B5, 2026-12-06) |
| --- | --- | --- | --- |
| Idle is free | With no road edit, paint or building change, no block is traced, no cell made and no block split: zero calls, zero allocations. | Call counters in a test that steps a populated city for a day. | **Met for the store; the day is open until wiring.** An update with nothing noted reads no piece, walks no chain and makes no cell (counters, in the default suite) and allocates nothing: 0 calls in 1,000 idle updates. Stepping a populated city for a day needs something that calls the store. **Round W1: met for the day** ([19.13](#1913-as-built-round-w1)): the benchmark city stepped for a simulated day (2,700 frames) with no road edit calls nothing of the book (zero notes, updates, jobs and adoptions) and the store's counters do not move. |
| Cost follows the edit | A street drawn through one block of the populated city: the block work (trace, cells, labels, keys) takes at most 1 ms at the median on one thread, with the same count of traced loops and cells at 0, 10,000 and 30,000 background buildings, and a time ratio of at most 1.1 from the smallest to the largest. | The populated-map locality check: the edited neighbourhood fixed, the background grown; matched unprofiled release runs. | **Met**, with roads as the background (below: the block work reads no building). On one worker the median is 0.281, 0.283 and 0.286 ms for a street through a block and 0.652, 0.655 and 0.657 ms for a street out of the city's edge (large land), on the half, the whole and the doubled city: ratios 1.017 and 1.008. The same counters at every background and in every sample. |
| Products are local | The blocks of the edited neighbourhood are the same bytes at every background size, and the store hashes the same as blocks made from nothing. | The same runs; the from-nothing check in test builds. | **Met.** On each background the store is blocks from nothing, whole, before and after each edit. The blocks the edit made are the same bytes in the half and the whole city. In the doubled city their outlines, kinds and sides are the same bytes and their keys differ, because the fixture gives the street's new nodes other ids there; with the copy added after the edit, so that the ids are the same, they are the same bytes. |
| The frame pays only the adoption | Adopting a finished job swaps the changed entries: `O(changed entries)`, at most 0.1 ms. | A timed adoption in the same benchmark. | **Round W1: met** ([19.13](#1913-as-built-round-w1)): the job owns the store and the adoption moves it back, `O(1)`: 0.1 us at the median and at most 0.3 us in 40 adoptions on the benchmark city, after a street through a block and a street out of its edge; the job itself 1.5 and 2.0 ms at the median on eight workers beside the lot plan. Round B5: **Open until wiring**: the update changes the store in place and there is no adoption step to time. Measured instead, what an adoption would have to put in place: 4 entries an edit (4 blocks, 2.7 kB; at the city's edge 8 blocks, 4.3 kB). A copy of them takes 0.2 to 0.3 us at the median (worst of 2,000: 4.6 us); a move is three words an entry. |
| A whole city from nothing | Reported, not a gate (a load): blocks and free parcels of the frozen benchmark city on eight workers. | One recorded run. | **Recorded.** Blocks 37.1 ms on one worker and 9.5 ms on eight; every block cut by one profile 43 to 52 ms on one worker and 5.6 to 6.9 ms on eight. |
| Memory | The store's bytes per block and per outline vertex are recorded at the same three sizes; setup allocations apart from steady state. | A record-only heap capture. | **Recorded.** 17.1, 20.6 and 20.5 kB a block and 1,108, 1,084 and 1,084 bytes an outline vertex (half, whole, double), which is 67 to 69 bytes a chain vertex. Making the whole city's store takes 67,700 allocation calls; one update after an edit takes 516 (a street through a block) or 992 (a street out of the edge); an idle update none. |

Setup (the one copy of the graph and roadbed a job takes) is timed apart from the block work.

Round C1 changed what large land is ([3.5](#35-large-land)) and ran the record again
([3.15](#315-build-plan)): 0.283 to 0.288 ms for a street through a block and 0.796 to
0.799 ms for a street out of the city's edge on one worker, ratios 1.018 and 1.004; both bars
still met.
Round G1c removed the frontage labels round W2 had added to blocks (which made a split remake
the blocks along the split road) and ran it again ([19.20](#1920-as-built-round-g1c)): 0.284
to 0.290 ms and 0.799 to 0.802 ms, ratios 1.021 and 1.005, every product hash round C1's.

**The record of round B5** (2026-12-06; nothing in the game calls the store, so every time is a
record of the block work alone and no frame budget).

*How it was measured.* `rust/benches/parcel_blocks_benchmark.rs` drives the store through
`parcels::blocks::bench`, a fixture the store's tests share: the edits the benchmark times are
the edits the tests compare with blocks from nothing. The populated city is built once and its
road graph written to a file (`CityRoads`: every node and edge record with the turn rules and
crossing overrides, each number by its bits; read back, the records are equal, and the blocks
of the graph read are round B4b's 630 hashes and list hash). Every timed or profiled run reads
the file, so no run holds the city's build.

```bash
cd rust && cargo bench --bench parcel_blocks_benchmark --no-run
export PARCEL_BLOCKS_CITY=$ARTIFACTS/city30k.roads
$BENCH_BINARY --prepare 30000         # once, under the run lock: builds the city, writes its roads
PIN="taskset -c 0,2,4,6,8,10,12,14"
$PIN $BENCH_BINARY --record 1500      # times, counters, products, adoption floor, from nothing
$BENCH_BINARY --city-record $ARTIFACTS/city.txt laid     # the 630 blocks as the tests record them
heaptrack --record-only -o $ARTIFACTS/roads-whole $BENCH_BINARY --heap roads whole
heaptrack --record-only -o $ARTIFACTS/store-whole $BENCH_BINARY --heap store whole
heaptrack --record-only -o $ARTIFACTS/draw-10 $BENCH_BINARY --passes draw through whole 10
heaptrack --record-only -o $ARTIFACTS/draw-20 $BENCH_BINARY --passes draw through whole 20
# the same for the modes hold, cycle and roads, for the street `out`, and `idle` at 10 and 1010
heaptrack_print -f $ARTIFACTS/draw-20.zst -d $ARTIFACTS/hold-20.zst \
  -F $ARTIFACTS/stacks.txt --flamegraph-cost-type allocations      # the sites of one update
perf record --call-graph lbr $BENCH_BINARY --passes cycle out whole 4000
```

*The workload.* The road graph of `PopulatedCity::build(30_000)`: 643 nodes, 1,218 roads, 630
blocks. Each background is laid out by the fixture and its roadbed compiled from nothing, as
in the store's tests.

| Background | Roads | Blocks | Entries: closed, cells | Outline vertices | Chain vertices |
| --- | --- | --- | --- | --- | --- |
| Half: every road of the city's far half removed | 585 | 379 | 240, 44 | 5,845 | 94,322 |
| Whole: the city as it is | 1,218 | 630 | 576, 49 | 11,957 | 194,382 |
| Double: a copy of the whole city beside it | 2,436 | 1,266 | 1,152, 103 | 23,938 | 388,468 |

**What "background" is here, and why.** The contract's bar names 0, 10,000 and 30,000
background buildings. The block work reads the road graph and the roadbed and nothing else: no
building, parcel or agent is an input of `BlockStore::update`. A background of buildings can
cost it nothing, so the background that was grown is roads, with the edited neighbourhood at
the same coordinates and under the same node and edge ids. The fixture's 10,000 city was not
used: it is another grid about the origin, so the same neighbourhood is not in it.

*The two edits*, each at the first road of its list at which the edit is what it should be on
all three backgrounds (the roads of rounds B4 and B4b: 925 and 0), with the counters of those
rounds, equal on the three backgrounds:

| | A street through a block inside the city | A street of 80 m out of the city's west edge |
| --- | --- | --- |
| Pieces read; of them with other chains than before | 29; 7 | 13; 6 |
| Walks from a seed; their chain vertices; loops thinned | 4; 1,194; 4 | 5; 1,002; 2 |
| Closed blocks made; cells whose curb was read again; cells made | 4; 0; 0 | 2; 2; 2 |

*One sample* is one cycle on one background: the street is drawn (the roadbed compiles and
installs the pieces of the changed records, the store is told the rebuilt owners), the store
is brought up to date (the block work: only this is timed), the street is undone and the store
brought up to date again (timed apart). The backgrounds take turns sample by sample. Every
sample's counters must be the first sample's or the run stops, so no time is of work that did
not run.

**Cost follows the edit: the times.** Block work of `BlockStore::update` after the edit, in
milliseconds; 1,500 samples a background after 40 unrecorded ones.

| One worker | Half | Whole | Double | Ratio of the medians, smallest to largest |
| --- | --- | --- | --- | --- |
| A street through a block: median | 0.281 | 0.283 | 0.286 | 1.017 |
| least; 95th percentile; worst | 0.273; 0.297; 0.477 | 0.275; 0.301; 0.485 | 0.278; 0.304; 0.533 | |
| A street out of the edge: median | 0.652 | 0.655 | 0.657 | 1.008 |
| least; 95th percentile; worst | 0.635; 0.665; 1.044 | 0.642; 0.667; 1.007 | 0.642; 0.673; 1.027 | |
| The undo's block work, median: through; out | 0.237; 0.510 | 0.238; 0.511 | 0.241; 0.513 | 1.016; 1.006 |

| Eight workers (for the record) | Half | Whole | Double | Ratio |
| --- | --- | --- | --- | --- |
| A street through a block: median; 95th; worst | 0.188; 0.254; 0.367 | 0.194; 0.273; 0.400 | 0.203; 0.266; 0.397 | 1.079 |
| A street out of the edge: median; 95th; worst | 0.530; 0.639; 0.782 | 0.532; 0.644; 0.978 | 0.536; 0.639; 1.464 | 1.012 |

Both bars are met on one worker: 0.29 and 0.66 ms against 1 ms, 1.017 and 1.008 against 1.1.
The worst of 1,500 samples of the street out of the edge is just over 1 ms on each
background; the 95th percentile is 0.67 ms. On eight workers the street through a block read
1.08 to 1.11 between half and double over the session's four runs (the control build's two
included): the edit is four loops and 29 pieces, too little to share out, and which worker
takes a piece moves the median. Why the doubled city reads slower there was not looked into;
the bar's time is the one-worker time.

*Setup, apart from the block work* (one worker; once per background unless said):

| | Half | Whole | Double |
| --- | --- | --- | --- |
| The fixture lays the whole graph out | 6.9 ms | 14.5 ms | 28.7 ms |
| The roadbed compiled from nothing | 44 ms | 120 ms | 247 ms |
| The store made from nothing | 30 ms | 45 ms | 91 ms |
| The street drawn in a copy of the records and laid out | 7.6 ms | 15.2 ms | 29.9 ms |
| Per sample: the roadbed's half of the edit, median (through; out) | 1.46; 0.61 ms | 1.49; 0.63 ms | 1.70; 0.80 ms |
| A copy of the graph (the copy alone; with its drop), median of 50 | 0.19; 0.32 ms | 0.22; 0.36 ms | 0.34; 0.55 ms |
| A copy of the whole store (`Clone`; alone; with its drop) | 0.41; 0.66 ms | 1.03; 1.57 ms | 2.97; 4.4 ms |

The roadbed's half of an edit grows with the background here because the fixture finds the
changed records by comparing every edge, as the tests do; a commit knows them. A copy of the
roadbed read 0.7 to 9.7 ms in this fixture, most likely because nothing here ever takes the
roadbed's lists of changed chunks, bounds and chains, so every copy carries them (that
routine shows in the profile of the roadbed's install); it is no measure of the game's copy.
**A copy of the whole store does not follow the edit** (1 ms for this city, 3 ms doubled):
round B6 should hand a job the changed entries, or let the job own the store, not copy it.

**Products are local.** In the same run, on each background: the store equals
`blocks_from_roads` whole (blocks and defects) before the edit and after it. The blocks of the
entries the edit made, in the pure function's order, hashed as the tests' products record
hashes a block list:

| | Half | Whole | Double | Double, the copy added after the edit |
| --- | --- | --- | --- | --- |
| A street through a block: 4 blocks | `93d87dd9ac083562` | the same | `1ab586980634e05e` | every block of the whole city's four found, byte for byte |
| the same without keys | `f559135f58dd1242` | the same | the same | |
| A street out of the edge: 8 blocks | `72ec4063c9177422` | the same | `89024bbaf61452d6` | every block of the whole city's eight found, byte for byte |
| the same without keys | `3bfe003fe59fedde` | the same | the same | |

The keys differ in the doubled city because keys are made of node ids
([3.9](#39-street-sides-dead-ends-and-keys)) and the fixture's copy takes its ids before the
street's two new nodes get theirs. The last column makes the doubled city from nothing with
the copy added after the edit, so the street's nodes have the whole city's ids: then the
blocks are the same bytes, keys included.

**The frame pays only the adoption: what was measured instead.** The store now lists the
entries its last update made (`BlockStore::last_made`). A street through a block makes 4
entries (4 closed blocks: the block's two halves and the two blocks across the split streets,
which come out as they were), 4 blocks, 2,704 bytes with their lists. A street out of the
edge makes 4 entries (2 closed blocks, 2 cells), 8 blocks, 4,316 bytes. A copy of those
blocks takes 0.18 to 0.30 us at the median and at most 4.6 us in 2,000 tries, on every
background. That is a floor, not the clause: an adoption also has to tell paint and built
parcels which blocks changed ([3.13](#313-what-paint-reads)), and free parcels are not in the
store yet. The clause stays open until a job and its adoption exist. Round W1 closed it
([19.13](#1913-as-built-round-w1)): the job owns the store and the frame moves it back.

**A whole city from nothing** (the whole city; the least of nine runs, the median within
0.5 ms of it):

| | One worker | Eight workers |
| --- | --- | --- |
| Blocks (`blocks_from_roads`): 630, no defect | 37.1 ms | 9.5 ms |
| The store's first update | 40.6 ms | 10.3 ms |
| Every block cut, houses (strips): 20,731 parcels | 51.5 ms | 6.7 ms |
| Every block cut, city: 12,030 parcels | 52.4 ms | 6.9 ms |
| Every block cut, industry: 10,640 parcels | 48.9 ms | 6.3 ms |
| Every block cut, shops: 9,194 parcels | 43.0 ms | 5.6 ms |

A cut is `Block::new` and `split_block` per block, the blocks in parallel; no check runs in
it. Blocks and the free parcels of one profile are 80 to 90 ms on one worker and 15 to 17 ms
on eight. The roadbed a load compiles first is not this module's (120 ms on one worker
above). The parcel counts are those of rounds B3 and B4.

**Memory.** The store's live bytes are the difference of two record-only heap captures, one
that builds the roads and their roadbed and one that builds the store as well and leaves it
standing, counted over the allocations made in `parcels/blocks`.

| | Half | Whole | Double |
| --- | --- | --- | --- |
| The store's bytes | 6.48 MB | 12.96 MB | 25.94 MB |
| Per block | 17.1 kB | 20.6 kB | 20.5 kB |
| Per outline vertex | 1,108 | 1,084 | 1,084 |
| Per chain vertex | 68.7 | 66.7 | 66.8 |
| Setup: allocation calls to make it from nothing | 41,631 | 67,700 | 135,995 |
| Setup: the heap's peak above what stays | 0.57 MB | 0.76 MB | 1.42 MB |
| Before this round's changes: bytes; calls | 7.56 MB; 49,276 | 15.47 MB; 84,511 | 30.96 MB; 169,626 |

A block of this city has 19 outline vertices and its ring about 300 chain vertices: the store's
size follows the roadbed's chains, which it keeps twice (per piece, and per loop before
thinning). Of the whole city's 12.96 MB: the loops before thinning 3.7 MB, the pieces' chains
4.3 MB, the tables (the maps, the corners, the slots of the sections) 3.2 MB, the thinned
loops 0.85 MB, the closed blocks 0.68 MB, large land's curbs and cells 0.2 MB.

*Steady state*: allocation calls of one update, from pairs of captures that differ by ten
passes (the counts repeat exactly), on one worker:

| | A street through a block | A street out of the edge |
| --- | --- | --- |
| One update after the edit: before this round; now | 702; 516 | 1,083; 992 |
| The update after the undo: before; now | 545; 393 | 862; 783 |
| An update with nothing noted | 0 | 0 |

*What was taken out* (the kernel's kinds of change, [13.5](#135-as-built-the-kernels-cost);
every product unchanged, [3.15](#315-build-plan)): a chain's corner bits and a sector's
samples are read into buffers kept from piece to piece; the lists of a piece's chains and
sections and of a loop's points and sections are made once at their length (they grew by
doubling, which is also where 2.5 MB of the whole city's store went); the walks of an update
share one buffer; a loop's chains are no longer copied to mark them; the marks that compare a
cell's curb are made once.

*What is left*, by routine (calls in one update after the edit: through; out):

| Site | Calls | In a loop over | Why it stays |
| --- | --- | --- | --- |
| A piece's chains read again (`chains::piece_chains`) | 230; 98 | Marked pieces, their chains | It is what the read gives out: per chain its points and its sections, per piece two lists. 22 of the 29 pieces read (7 of 13) come out as the store holds them and are dropped after the comparison; no buffer exists that a piece could be read into, and making one changes the form a piece's chains are read in. The largest site left. |
| A cell of large land (`large::cell_blocks`, `Part::read`) | 0; 315 | Cells made, their curb edges | About 160 a cell: the aprons' polygons edge by edge and the parts' lists. It runs inside a parallel map and has no scratch; not gone through. |
| The overlay (`blocks::overlay`, and the crate's own lists) | 0; 141 | Cells made | 108 are the crate's, per call; 33 put the polygons in and take them out. |
| A cell's curb (`curb::cell_curb`) | 0; 121 | Cells whose curb is read again, their stretches | About 60 a cell: each stretch's lists (kept), the mending and the thinning's buffers. |
| The update's own tables and lists (`BlockStore::adopt`) | 101; 94 | Marked pieces, seeds, loops | Tree nodes of the store's maps, the lists of one update, per changed piece its slots and per corner its chains (kept), per loop its chains, points, sections and owners (kept, each made once). |
| A closed block (`closed::closed_block`, `finish`) | 76; 80 | Blocks made | The block's input (outline, kinds, sides, keys) and the lists it is made from. |
| The split's check of a block (`Block::new`) | 40; 80 | Blocks made | 10 a block. The kernel's routine: called, not edited. |
| Thinning a loop (`loops::thin_loop`, `thin_run`) | 69; 56 | Loops thinned | The kept lists, whose length is not known before the thinning, and three buffers a call; inside a parallel map with no scratch. No allocation per vertex. |
| Comparing a cell's curb (`store::changed_bounds`) | 0; 7 | Cells whose curb is read again | Two lists of marks a cell. |

None of these is on a frame: the update is meant for a pure job
([3.11](#311-which-blocks-an-edit-touches)).

**Where the time goes** (a guide, not a timing: `perf` with last-branch call graphs on 4,000
cycles in the whole city, the build before the allocation changes; shares of the two updates
of a cycle):

| | A street through a block | A street out of the edge |
| --- | --- | --- |
| Thinning (`thin_loop`, and in `cell_curb`): the test of every vertex under a chord | 55 %, of it the test itself 50 % | 32 % |
| A cell of large land (`cell_blocks`) | none | 45 %, of it the overlay crate 32 % |
| Reading the marked pieces' chains | 12 % | 3 % |
| The update's own code (`BlockStore::adopt`, without what it calls) | 8 % | 3 % |
| Closed blocks (sides, keys, the split's check) | 4 % | 2 % |
| The rest: making the loops from their chains, comparing pieces, the pool's own work, the allocator | about 20 % | about 15 % |

The thinning's chord test is quadratic on a run of vertices in one line
([3.3](#33-the-lattice-and-the-curb-as-sampled) states it), and this city is straight
streets: its worst case, and half of a closed block's update. An exact thinning that is
linear on a straight run would take most of that; it was not attempted, since the bars are
met and it is no small change. The allocator is about 2 % of a cycle, the roadbed's half
included.

*Build identity and session.* Branch `parcel-06` at `00de12e0a` (the allocation changes are
`edbc3ad55`; the control is `dd0517cd3`, the commit before them), the benchmark profile
(release, one codegen unit). One session of 1 min 43 s on 2026-12-06 under the exclusive
timing lock, pinned to eight performance cores: control, branch, branch (the 1,500 samples of
the tables), control, 400 samples otherwise. The control's one-worker medians are 0.286,
0.289 and 0.291 ms and 0.658, 0.660 and 0.662 ms in both of its runs: the allocation changes
are 1.6 to 2.0 % and 0.7 to 0.8 % faster. Heap captures: `heaptrack` 1.5 record-only, read
with `heaptrack_print`, on the same two executables, one worker. The profile is of the
control build. The commits after `00de12e0a` change the fixture's file writer, a name in the
benchmark and documents; the store and the block maker are as timed.

### 3.13 What paint reads

The paint round (`PARCEL-09`) needs these from the block store and nothing else of this section:

| Need of [section 2](#2-what-the-player-does) | What blocks give | Bound |
| --- | --- | --- |
| Block fill: the block under a click | The entries of the click's 512 m chunk, then the exact point-in-polygon test on each outline. A click in no block paints nothing, which is the rule "a fill that meets no road paints nothing": every block lies within the reach of a road or inside a closed ring. | `O(entries in the chunk x n)` |
| The count of painted texels per block; filling a block | A row scan of the outline over the 2 m paint lattice: for each texel row, the spans of texels whose centres are inside. Texel centres are whole millimetres, so the test is exact. | `O(rows x n)` plus the texels |
| The stroke along a road side | The side under the cursor (the road's edge and side lead to the chain, the chain to its entry and side), its curb polyline in order, and the block outline to clip the band to. | `O(side vertices)` |
| When to count again | The store reports every block whose outline changed and every block that is new or gone. | `O(changed entries)` |
| Roads hold the brush | Not from blocks: the brush tests texels against the roadbed's own coverage, since paint may lie where no block is. | |

With the reach rule of [3.10](#310-deep-blocks-under-the-box-split) the paint count and the fill
still take the whole block; paint in a deep block's core zones nothing until a street reaches it.
As built (round W2) the paint's cut (`paint/zone.rs`, `cut_painted(raster, road_block,
counts)`) takes the `RoadBlock` and cuts the blocks of `split_input` (`split_blocks`, the same
blocks `split_road_block` cuts): the roots' parcels are in the block's frame, so the rest of the
cut reads them as before, and each parcel's frontage is found against the whole block's street
edges ([19.14](#1914-as-built-round-w2)).

**As built in the paint (`PARCEL-09` part 1, [section 2](#as-built-parcel-09-part-1)).** The
paint takes blocks as plain `RoadBlock`s (outline, origin, kinds, sides, key) and changes no
file of the block maker. The store must offer, at wiring:

| Query | Form the paint calls | Used by |
| --- | --- | --- |
| The blocks of a chunk | `paint::PaintBlocks::blocks_in_chunk(chunk, out)`: the keys of the blocks whose outlines' bounding boxes touch world cell `chunk`, ascending. The store's chunk index holds rings and curb chains per cell, not blocks; it needs this list per cell of closed entries (a ring's blocks in each cell its box touches) and cell entries. | Fill and stroke (the blocks near the press, `O(entries in the chunk)`); which blocks to count again. |
| A block by key | `PaintBlocks::block(key)`: its `RoadBlock`. Keys must be unique among the blocks held. | The same. |
| What an update changed | The keys of the blocks that are new, gone or have another outline since the last update. `BlockStore::last_made` lists the entries made; the keys of their blocks before and after are what the paint needs. | Which blocks to count again, `O(changed entries)`. |
| Road land's edge near a point | Not from the store: `paint::RoadbedLand` reads the roadbed's grounded pieces by place, their outer chains and wall runs. | The brush. |

**As built in the store (round W1).** `BlockStore` implements `PaintBlocks`. Beside its entries
it keeps two ordered sets: every block by its key, and by every world cell its outline's bounding
box touches, each naming the block by its entry and its number there; they change with the
entries an update makes or drops (`O(blocks x log B)` an entry). `blocks_in_chunk(cell, out)` is
`O(k log B)` for the `k` blocks of the cell. A key that two blocks hold (two closed blocks with
the same corner nodes, 3.9) is left out of both queries, so the paint counts neither
([19.13](#1913-as-built-round-w1), decided for review). `changed_keys()` lists, ascending, the
keys whose blocks the last update with something to do made, dropped or changed in anything the
split reads (outline, origin, kinds, sides, side keys): the blocks of the entries it took out
are compared, key by key, with those of the entries it made, so a block made again the same is
not listed; after a full rebuild every key that differs from before, after the first update
every key. While the chains do not link, a key whose block came out the same may be listed
(the entries made before the update gave up are compared too); never one left out.

### 3.14 Decided for review and open

Chosen without the user, most important first. Each can be changed without touching the split.

1. **Box-split land reaches 60 m from a street in every block**
   ([3.10](#310-deep-blocks-under-the-box-split)). Other option: closed blocks are always given
   whole, as the research cut them; then a deep block ends in very deep parcels and closing a
   loop of roads re-cuts its land from 60 m plots to full depth. **Decided by the user on
   2026-12-06: built as designed (round C2), with the detail below (44 to 50).**
2. **The reach is 60 m**, one value for all land uses. Other options: another depth; a depth per
   profile (the block would then depend on its paint).
3. **A closed block is at most 512 m across; larger rings and open land are cut at the world's
   512 m lines.** A row of plots is cut where a world line crosses its street. Other options: a
   limit of 1,024 m or the split's 2 km; cuts at junctions or at stations along a road (neither
   survives a split of the road). Round C1 (the user's decision of 2026-12-06): a part of large land
   takes the land across a line that its own streets reach (decisions 39 and 41).
4. **A road end in large land gives no plots round its end**; in a closed block it is a dead-end
   side. Reason: an open road end is where the road is drawn on, and plots there would lose
   their buildings to it. Other option: dead-end plots at every road end.
5. **Sides run through joints, bends and the far side of a T, and keys are made of node ids
   alone** ([3.9](#39-street-sides-dead-ends-and-keys)). Other option: a side per graph edge,
   with edge ids in the keys; a split of the road would then re-cut the side.
6. **A walkway gives no street edge**, as cells do today. Today's parcel tool and explicit sites
   do accept a walkway (`RegionGraph::takes_buildings` does not test the road's kind).
7. **A curb return next to one street only is still a curb return; a cap is a dead-end side only
   when both sides of its road are streets** ([3.8](#38-edge-kinds)).
8. **The curb is the roadbed's chain, thinned by 5 cm on the road side only**
   ([3.3](#33-the-lattice-and-the-curb-as-sampled)). Other option: a second sampling at a fixed
   step.
9. **Water plays no part**, as today. A parcel can be cut over a lake and growth refuses it.
10. **Large land uses the integer polygon overlay the crate already has**; no new crate.
11. **(Round B2.) A cap with a footpath attached in it is land**, not a dead-end side: the path
    parts the cap in two, and two dead-end sides at one road end would share their keys.
12. **(Round B2.) Visit numbers begin with the sector that ends at the arm with the smallest
    edge id**, which is what the worked example of 3.9 states; the rule's first wording ("from
    the arm") read the other way.
13. **(Round B2.) A step back of the roadbed's chain is cut at its crossing**
    ([3.3](#33-the-lattice-and-the-curb-as-sampled)), against the first design's "no repair".
    Without it a block beside a hand-drawn bend near a junction is a defect about as often as
    not. Other options: leave such blocks defects; or mend the roadbed so that no two rows
    cross (below). The rule is one function called from one line (`loops.rs`
    `take_out_steps_back`), and can be taken out alone.
14. **(Round B2.) Rear edges are thinned with a look-ahead of eight vertices and without the
    inside-the-chord test** ([3.5](#35-large-land), step 6). Other option: the plain rule,
    which leaves steps of a few millimetres in end edges.

15. **(Round B3.) The ends a hole cut makes are ranked over all pieces of the cut**
    ([3.9](#39-street-sides-dead-ends-and-keys)), so the two stretches of one parted side
    have different keys in the two pieces. Other option: ranked within each block, as the
    ends on a cell line are; then the two halves of a ring road's curb carry the same two keys
    in both pieces.
16. **(Round B3.) In land with holes the visit numbers and the closed sides are those of the
    land before the cut** (all its rings), not of each piece. Other option: counted on each
    piece's outline; a pass's number would then depend on where the cut falls.
17. **(Round B3.) A piece that no line can cut is a defect alone; the other pieces of the same
    land are blocks.** Other option: the whole land is a defect.
18. **(Round B3.) On a square hole the cut is the line of constant x**, which is how round B3
    read "x on a tie".
19. **(Round B3.) A part of large land with a hole is ranked among its cell's parts before it
    is cut** (the `tie` of its key), whether or not the cut succeeds.

20. **(Round B4.) A rebuilt edge marks the node pieces at its two ends in the store**
    ([3.11](#311-which-blocks-an-edit-touches)), because a node's sectors are read from its
    arms. Other option: the roadbed's record names every node whose arm changed kind; that
    is roadbed work.
21. **(Round B4.) A piece read again whose chains and sections are bit for bit what the store
    holds invalidates nothing.** Other option: every rebuilt piece drops its loops; then every
    block that touches a piece read again is made again, and in a small town a street inside
    it reaches the loop round the town (seen before the rule was added; not counted).
22. **(Round B4.) While the chains do not link, the store is the pure function's result,
    whole, and every edit makes everything again.** Other option: follow defects by their
    parts; the pure function's list of defects depends on the order of all chains, so that
    would need a rule of its own.
23. **(Round B4.) The store calls the pure function's own `closed_block` and `cell_blocks`
    and makes a cell again whenever a loop it reads changed**, which keeps it equal to blocks
    from nothing bit for bit and leaves large land's cost not following the edit
    ([3.11](#311-which-blocks-an-edit-touches), "The bound"). Other option: a read by place
    in both, the design written there. **Round B4b took the other option:** the read is by
    place in both, and the store still only calls the pure function's routines.

24. **(Round B4b.) A run of large land's curb is cut at the world's cell lines before it is
    thinned** ([3.3](#33-the-lattice-and-the-curb-as-sampled)). Other options: thin a run
    whole, as round B4's design said (an edit then costs the run, and the run round a grid
    town is the whole loop); or start the thinning again at every chain's corner (local, but
    every block of large land gets two more vertices at each junction and joint). Its price:
    on streets off the world's axes a vertex on a cell line moves by up to a millimetre
    ([3.15](#315-build-plan)).
25. **(Round B4b.) The one winding a cell cannot read from its own stretches is taken beside
    an edge of its own curb**, not on a scan line as round B4's design said
    ([3.11](#311-which-blocks-an-edit-touches) says why a scan line fails).
26. **(Round B4b.) A curb edge that runs along a cell line belongs to the cell that begins
    there**, as a point on a line does. Both cells beside the line read it for aprons and
    labels; one thins it.
27. **(Round B4b.) A loop wider than the closed-block limit is never thinned whole**, so it
    is no longer reported when it thins to fewer than three vertices (`DegenerateLoop`); a
    smaller loop still is. No layout and no city has shown one.
28. **(Round B4b.) A pass of the curb beyond a cell line does not count for the visit numbers
    of a part of large land** ([3.5](#35-large-land)). Before, a thinned edge that crossed a
    line carried the passes of both cells. No key changed in any layout or in the benchmark
    city.
29. **(Round B4b.) After an edit the store makes again the cells within the reach and a metre
    and a half of a curb edge that differs from the one it held**, where an edge differs
    also when only the nodes or passes its sections name do
    ([3.11](#311-which-blocks-an-edit-touches)). Other option: mark by the changed chains'
    boxes alone; thinning carries a change along the run inside a cell, so that would miss
    cells.

30. **(Round B5.) The background of the locality check is roads**: the benchmark city with
    its far half removed, as it is, and doubled, with the edited neighbourhood at the same
    coordinates and ids ([3.12](#312-performance-contract)). The contract's bar names 0,
    10,000 and 30,000 background buildings; no building is an input of the block work. Other
    options: populated cities of those sizes (their street grids differ, so the neighbourhood
    is not held fixed); the same roads with buildings on them (the same numbers, by what the
    update reads).
31. **(Round B5.) "The same bytes at every background" is read with the same node ids.** In
    the doubled city the fixture's copy takes its ids before the street's new nodes, so the
    keys of the blocks beside the street differ there and their outlines, kinds and sides do
    not; with the copy added after the edit they are the same bytes. Other option: read the
    clause as missed at the doubled background, since keys are part of a block.
32. **(Round B5.) The ratio's bar of 1.1 is read on the one-worker medians**, where the bar's
    time is taken (1.017 and 1.008). On eight workers the street through a block read 1.08 to
    1.11 over four runs. Other option: hold the ratio on eight workers too, which this small
    edit does not meet with certainty.
33. **(Round B5.) The store lists the entries its last update made (`last_made`) and can be
    copied (`Clone`)**, both added for the measurement and free to go at wiring. The
    benchmark's fixture (`parcels::blocks::bench`) is public code of the game's library that
    only the benchmark and the tests call, as the road tool's benchmark fixture is, with a
    text file of its own for the city's roads. Other option: a benchmark inside the library's
    test executable, as the routing benchmarks are, which can read the saved city snapshots.
34. **(Round B5.) Allocations were taken out only where a kept buffer or a list made once at
    its length serves.** The largest site left, a marked piece's chains read into fresh lists
    of which most are dropped after the comparison, needs another form of a piece's read and
    was listed, not changed. The update runs in a job, not on a frame.
35. **(Round B5.) The thinning's test of every vertex under a chord stays quadratic on a
    straight run**, half of a closed block's update in a city of straight streets. The bars
    are met with it. Other option: an exact thinning that is linear there, a round of its
    own with the products compared.
36. **(Round B5.) The record on the Kuopio reference save is an ignored test**, like the
    other records. It runs in a third of a second and finds no defect and no fault; it could
    stand in the default suite and assert that.


**Decided by the user on 2026-12-06** (two rows of the open table below, each as
recommended), **with the detail round C1 chose for review:**

37. **Land round a street side's end is covered: a quarter circle at a side's end, as at a
    turn** ([3.5](#35-large-land), step 2). The detail: it is laid where a side's frontage
    stops, at a land edge, directly or after a curb return; not at a street corner (a curb
    return between two street sides), not at a road end's cap (decision 4 stands: nothing
    round a road end in large land), not where a cell line only cuts the side. It is centred
    on the last street vertex and turned by the street's own last edge, nine chords of 10
    degrees from integer sines. Turned so, the quarter circle at a side that ends 2 m short of
    a bridge reaches across the bridge's own road land under the deck: that is what puts the
    band at the abutment in a block. Other options: at the curb return's far end, turned by
    its last chord (covers the land beside the return only and leaves the band under the deck
    out); a half circle round the end (reaches the road's other side); one chord, as a turn's
    triangle is (leaves a third of the quarter out).
38. **A curb return's apron is cut to its two streets' aprons** (the same step). The detail:
    between two street sides nothing is cut, since the return's aprons lie in the strips of
    the two street edges beside it produced through the corner; beside a land edge they are
    cut to the strip of the one street edge, produced back through the corner by the apron's
    depth; with no street beside it a return lays nothing. Other options: cut to the union of
    the streets' own aprons (loses the land of the corner within 2 m of the return, which no
    street apron reaches, since a street's apron starts where the return ends); cut in every
    case (one overlay per curb return in every cell, for no change between two streets).
39. **A part of large land takes the land across a world cell line that its own streets
    reach** ([3.5](#35-large-land), step 3). The detail: land within reach belongs to the
    cell it lies in when that cell's own aprons reach it, else to the least cell (by `x`,
    then `z`) whose aprons reach it. Other options: the nearest street (its borders are
    curves, not lattice lines); the land joined to the part across the line it touches
    (then a street of the other cell whose land touches it takes all of it, even what only
    the first street reaches); moving the lines.
40. **Two cells' parts meet at a seam of 2 mm** (the same step). The shapes of another cell
    are taken out of a cell's land widened by 2 mm, so a strip at most 2.7 mm wide along such
    a seam is in no block. Other options: no seam (two blocks made by two overlays could
    share a sliver up to 0.7 mm wide, which the overlap test finds); one overlay for every
    owner's land in a cell (the crate gives two sets per call, not one arrangement for
    several).
41. **A road that crosses a cell line askew parts large land on its aprons' end edge at the
    crossing**, square to the street, no longer on the line: each cell takes the wedge
    between the line and that edge that its own apron reaches. A road square to the line
    parts it on the line, as before; a part still lies within the apron's depth of its cell.
42. **A part of large land is named by the cell of its curb**, wherever its land lies
    (`BlockLand::Large { cell }`, the block key's cell), and a cell with no curb of its own
    has no entry. Other option: the cell of its smallest vertex (the land's place, which an
    edit across the line could change).
43. **The store marks the cells within twice the apron's depth of a changed curb edge**
    (122 m; 61.5 m before), the distance at which a cell's land and the aprons that take
    land from it reach ([3.11](#311-which-blocks-an-edit-touches)).

**The reach rule as built (round C2), with the detail chosen for review**
([3.10](#310-deep-blocks-under-the-box-split)):

44. **In a closed block every land edge stops a frontage**, a road end's cap that is land
    included: the block does not say which land edges are caps. Such a cap occurs in a closed
    block only with a footpath in it, at a border node, or where one side of its road is no
    street; its side then lays a quarter circle round its end, land within the reach of the
    street's last point. Other options: a mark of cap edges on `RoadBlock` (a field more:
    every block's bytes and the store's entries change); no quarter circle in closed blocks.
45. **A built parcel beyond the reach joins its root's land**, widened by the 2 mm seam so
    that the overlay's rounding cannot cut into it, and the root's edges along it are not
    thinned; each built parcel goes to every root it shares area with; one in land that no
    street reaches is in no root and the caller keeps it. Other options: give the block whole
    while a built parcel lies beyond the reach (its free land then has deep parcels again);
    give the root the parcel without its land (a built parcel outside its land, against the
    split's input).
46. **A built parcel lies beyond the reach when one of its vertices, or the middle of one of
    its edges, lies strictly inside the block and outside the reach**, not by an exact
    containment test: points on or past the block's outline say nothing, since a parcel made by
    the split may stand a rounding past a street edge. Other option: an overlay per built
    parcel.
47. **Roots are written in their block's frame** (its `origin`), so their parcels need no
    moving. Other option: each root from the corner of its own smallest vertex's cell, as
    every block is.
48. **A root that cannot be made gives the block whole** (counted; never seen on the layouts,
    the town, the city or the Kuopio save). Other options: the roots that can be made, and the
    rest a defect.
49. **A root's rear is read and thinned as large land's** (labels to the outline's edges, the
    rear sag, the look-ahead of eight), by the same code. Other option: the overlay's output
    unthinned, with its millimetre steps.
50. **The price list's city record cuts each block as the split is given it** (its counts change
    when it is run again; its count of blocks stays the count of blocks). Other option: the
    price list on whole blocks, as before.

**Answered in round B2: the overlay's order test.** The question was whether the integer
overlay gives the same output for the same integer input whatever the order of its inputs, with
every vertex on the lattice, and whether it parts land that touches itself at one point. It
does, with the settings the block maker pins (`parcels/blocks/overlay.rs`):

- 40 generated cases of 12 apron-sized and 8 road-sized quadrilaterals turned any way, each run
  again 6 times with its contours in another order and started at another vertex, and once from
  another origin: the results are equal, vertex for vertex, after each contour is turned to its
  smallest vertex and the contours are sorted.
- Every result vertex is an input vertex or the crossing of two input edges rounded to the
  lattice: at most 1 mm on either axis from the exact crossing. The overlay computes in 32-bit
  integers, so it is given coordinates counted from the cell's corner.
- Two aprons that meet in one corner stay two contours. Land that touches itself at one point
  (two triangles tip to tip) comes out as two simple contours. Land that goes round a hole
  touching its outer edge at one point comes out as an outer contour and a hole, both simple,
  **only with the crate's OGC extraction** (`ogc: true`); its default extraction gives one
  contour that touches itself. The block maker uses the OGC extraction.
- Pinned beside it: collinear vertices are kept on the way in and out (a vertex where a street
  edge ends in one line with a land edge must survive), the non-zero winding rule, one solver
  strategy for every input size (the crate's automatic choice changes method with the edge
  count) and no thread of its own.

The fallback (the apron union on the split's own exact cut and face walk) is not needed.

Open:

| Question | What decides it |
| --- | --- |
| **The roadbed's rows cross on the inside of bends near junctions** ([3.1](#31-what-the-roads-give), last row): its own mesh overlaps itself there by millimetres, and the block maker mends the chain's step back (decided for review, 13). An estimate from the spacings, not a measurement: on a 100 m bend drawn in 5 m steps a profile knot (every 2 m) falls within the 0.13 m that folds the chain beside about one line knot in eight; the test layout folds four times on one street. | Whether the roadbed is mended (no row at a knot that close to another row; this changes the roadbed's products and is `ROAD` work, not this module's). The block maker's rule is harmless once it is. |
| **Closed in round C1: an apron that ended square to its street, and a cell line along a street within its reach.** Round B2's bridge layout had a band of 14 m under and beside a deck in no block and a curb return's strip standing 5 m out past a short street's end; round B3's benchmark city had parts 24.5 m and 3 m deep against a cell line and the land beyond the line in no block. The user decided both on 2026-12-06 (decisions 37 to 39 above); round C1 built them ([3.15](#315-build-plan)). | Closed. |
| **A root's hole cut can part a built parcel** (round C2). The cut of [3.6](#36-land-that-is-no-simple-polygon) runs along one line through the whole land and does not look at built parcels: a built parcel across the line of a root's cut (the line through the middle of a deep block's core) goes to both pieces, and lies partly outside each. The same holds since round B3 for the hole cut of a closed block with a road standing in it. Built parcels are passed to nothing yet. | A rule for the cut where built parcels are known (another line of the same axis that misses them, or the cut moved to the region step's own hole step of [section 9.2](#92-box-split-the-tree-and-the-regions)), before free parcels are kept in the store (`PARCEL-08`). |
| **A bridge or tunnel whose two mouths meet gives chains that do not link** (found in round B4 on a bridge 15 degrees beside a street; read to its cause in round B4b). The roadbed's products contradict each other there ([3.1](#31-what-the-roads-give), last row): the structure has no span, yet the node piece at each of its ends carries a wall run across the one mouth row, the one the other's reversed. At both corners of that row two chains begin and two end; the walks through them are defects (`CornerSharedByChains`, seven in the town with bends and seven in the smallest layout) and no block is made of that land. The block maker reads the chains as they are given and was not changed for it; the store falls back to the pure function there (decision 22). **Smallest layout:** two streets 18 m apart joined by a bridge square to both. At 24 m the bridge has a span and the chains link; at 14 m the two junctions do not lay out. **The road tool** (read from its code; the game was not run): it refuses round B4's bridge, whose arm stands under 20 degrees beside another (`network/validate.rs` `ILLEGAL_ARM_ANGLE_DEGREES`, refused in `network/validate/placement.rs`). No rule was found that refuses the short one: a stroke needs 2 m (`network/road_edit/validation.rs` `PREVIEW_MIN_ENDPOINT_SEGMENT_M`), and a junction refuses an arm only where its layout fails (`junction_arm_too_short`), which at 18 m it does not. | A roadbed round (`ROAD` work, not this module's): no wall run where the structure arm's edge has no span (`network/roadbed/node.rs` `build_node_piece`), so that the two node pieces share the row as two grounded pieces do; or the road tool refuses a structure whose mouths meet. `blocks/tests/store.rs` holds both sides: `a_bridge_whose_two_mouths_meet_gives_two_wall_runs_on_one_row` pins the finding, and `a_bridge_whose_two_mouths_meet_links` (ignored) is what must pass afterwards. |
| **Closed in round B4b: a side end of large land that is neither at a node nor on a cell line** (`SideEndUnanchored`). Round B4 saw it once, after the bridge of the row above was deleted from the graph's records and the graph laid out again by the test fixture. It cannot be made again. The bridge deleted by the fixture's edit, and by the graph calls of the game's bulldoze in their order (`nodes/sim/editing.rs` `bulldoze_road_edge`: the record flagged, the adjacency rebuilt, the clips of the two ends and their neighbours, the profiles of the two ends), gives the town's own graph, record for record (line, profile, clips), and the town's 42 blocks without a defect. So did, tried once and not kept as tests: five partial deletions (the flag alone; without the clips; without the profiles), the roadbed brought up by the edit's delta instead of compiled from nothing, and the store with an edit before or after the deletion. The game's bulldoze was read, not run. Nothing in large land was changed for it. | Closed. `blocks/tests/store.rs` `a_bridge_deleted_from_the_records_leaves_the_towns_graph_and_blocks` holds the fixture's way and the game's calls. If the defect is seen again, the graph that shows it is what is needed. |
| Are block outlines the same bits on every platform? The layout samples its curves with `f64::atan2` and `sin_cos` (`layout.rs`), which the platform's library computes. | The platform hash check of `PARCEL-04` run on the benchmark city's outlines too. |
| The split's time on game blocks, and whether caps and round joins (0.5 m samples) cost too much. **Measured in round B3 for the box split** ([3.15](#315-build-plan)): a block with caps and round joins takes up to 0.87 ms (178 vertices), against 0.2 ms for the slowest block of straight streets; per outline vertex the cost is about the same (3.3 and 4.5 us). The arcs were not replaced by chords. | Whether 0.9 ms for a block of 180 vertices is too much is a bar of the performance contract (round B5) or the user's. **Measured in round B4 for the strips:** the same block of 178 vertices takes them 2.1 ms (19 parcels), the slowest block of the city 0.41 ms (39 vertices, 30 parcels). If it is too much: those arcs are replaced by chords on their land side, which only gives land up. |
| The numbers of the performance contract. | **Measured in round B5** ([3.12](#312-performance-contract)): the two bars that can be measured without wiring are met on one worker (0.29 and 0.66 ms against 1 ms; ratios 1.017 and 1.008 against 1.1). Open until round B6: the adoption's 0.1 ms (no adoption step exists) and idle over a day of a populated city. |

### 3.15 Build plan

Rounds of about three hours for one agent, in `rust/src/simulation/parcels/blocks.rs` and
`parcels/blocks/`. Nothing is called by the running game before round B6.

| Round | Content | Tests and bars |
| --- | --- | --- |
| B2 | **The pure function:** a graph and its roadbed in, blocks out (outline, origin, kinds, sides, keys, dead ends, defects). Loops, the lattice and thinning, closed blocks without islands, edge kinds, sides and keys, large land with the overlay. Reads the roadbed through its public accessors; a read-only accessor may be added there, with the roadbed's product hashes unchanged. Gives out `parcels::BlockInput` with a world origin, and uses the exact tests the split already has (`parcels::geom`: `is_simple`, `polygons_overlap`, `point_in_polygon`, `round_inward`, `isqrt`). No cache, no commit, no frame. | Hand-made layouts: a grid, a T, a dead end, a curve, a roundabout, a bridge, a side without a sidewalk, a lone road in open land, a road across a cell line; for each the count of blocks, their kinds, sides, dead-end marks and keys, and the worked examples of 3.5 and 3.9 by coordinates. Every outline simple, the blocks disjoint and within size by the split's checker. The same graph built in two orders of edits gives the same outlines. The overlay's order test (3.14). One frozen benchmark city: zero outlines that fail the checker; defects and holed land counted and listed; vertices per block (median, 95th, greatest) and time recorded. |
| B3 | **Holes and the split on game blocks:** the hole cut (the cut of section 8.4 from `PARCEL-03`), islands in closed blocks. Every block of the benchmark city, of the layouts and of a town with bends cut by the box split. Built 2026-12-06 (below). The reach rule of 3.10 waits for the user and is not built; the strips were not on the branch and ran in round B4 (below). | Layouts: a ring road alone, a lone road inside a block, a grid town without dead ends inside one cell, a 400 m block. Zero defects on the benchmark city. Both checks of [section 13](#13-tests) clean on every block. Time per block and per parcel recorded: the answer in numbers to [section 15](#15-open-questions), 5. |
| B4 | **The strips on game blocks, then the store:** entries, the chain and chunk indices, invalidation from rebuilt pieces and no-build edits, seeds and traces, parallel recomputation. Driven by tests through the roadbed's own edits; still called by nothing. Built 2026-12-06 (below); large land's cost followed the edit only from round B4b. | The strips clean on every block. After each of a list of edits (draw, split, bulldoze, undo, no-build, bridge, roundabout, a longer dead end, a ring closed, a road across a cell line) on three layouts the store is blocks from nothing. Idle counters. Locality by counters. |
| B4b | **The two findings of round B4 read, then large land by place** ([3.11](#311-which-blocks-an-edit-touches)): the cell's read made a function of the chains near it in the pure function and the store, stretches of curb per cell in place of whole loops, walks that stop at the window. Built 2026-12-06 (below). | Every layout's and the benchmark city's blocks compared before and after; a street on a town's edge costs the same counts in a town twice and four times as long. |
| B5 | **The contract measured:** the populated-map locality benchmark and the heap record of 3.12, reusing the existing fixtures. Built 2026-12-06 (below). | Every bar of 3.12 met or reported with its number. |
| C1 | **Two land rules the user decided on 2026-12-06:** the apron at a side's end and at a curb return, and land across a world cell line (3.5, 3.9, 3.11). Built 2026-12-06 (below). | The worked examples of round B2 (the band at a bridge's abutment, the curb return beside a short street) and the city's cell-line cases by coordinates; no overlap and every check on every layout, the town, the city and the Kuopio save; both split methods clean; the store equal to blocks from nothing after every edit, with edits along a cell line; locality by counters; the store benchmark's record beside round B5's. |
| C2 | **The reach rule the user decided on 2026-12-06** (3.10): the roots of a deep closed block under the box split, the one entry the split's callers use, built parcels and roots. Built 2026-12-06 (below). | A block of 400 m reaches 60.5 m from every street and no parcel lies deeper; a block of 100 m is passed unchanged without an overlay; a dead-end road and a side that is no street; every block of the layouts, the town, the city and the Kuopio save through the entry with both checks clean, blocks passed whole with the same parcels; roots disjoint, valid and with stable keys under the order of work; the strips' cut and the store unchanged. |
| B6 | **Wiring** (when the phases allow game code to call the module): the tap on the roadbed's changes, the pure job at a road commit and its adoption points, blocks at load; the queries of 3.13 with `PARCEL-09`. Planned as rounds W1 and W2 of the wiring plan ([section 19](#19-wiring-plan)). Round W1 built 2026-12-06 ([19.13](#1913-as-built-round-w1)): the store in the running game, its job, adoption, load and the queries of 3.13; W2 adds free parcels. | A game saved after road edits continues with the same free parcels as the running one; the engine's gate. W1: the store equals blocks from nothing after every kind of road edit and after a load; the two open clauses of 3.12 measured. |

**Round B2 as built (2026-12-05, branch `parcel-06`; called by nothing).** The pure function
is `parcels::blocks::blocks_from_roads(graph, roadbed, world)`. Files, all under
`rust/src/simulation/parcels/`: `blocks.rs` (the entry and the types it gives out),
`blocks/chains.rs` (chains on the lattice, edge kinds), `blocks/loops.rs` (links, loops, the
thinning), `blocks/closed.rs` and `blocks/keys.rs` (closed blocks, sides, keys),
`blocks/large.rs` and `blocks/overlay.rs` (large land). The roadbed is read through its public
accessors (`grounded_pieces_in_bounds`, `piece_mesh`, `node_piece`, `JunctionLayout`); the one
change there is that the types of `JunctionLayout::attachments` are exported. Pieces, loops,
closed blocks and cells are worked in parallel inside the extension's shared pool
(`thread_pools::install`), each list kept in a fixed order.

Tests (`cargo test --lib parcels::blocks`; 30 run in 0.1 s in a debug build, one record is
ignored):

| Layout | What is pinned |
| --- | --- |
| The overlay ([3.14](#314-decided-for-review-and-open)) | Order and start vertex of the contours, the origin, the rounding, land that touches itself. |
| A block of four streets; a side street across the road; a street through the block; a dead-end road into it | The worked examples 1 to 4 of 3.9 by node ids: outline, kinds, sides, dead-end mark, every key; the visit numbers again with the edge ids changed over. |
| A grid of four blocks | Sides that run round the grid's outer bends; 19 vertices a block; four keys. |
| A curved street | Every kept vertex is the chain's own; no chain vertex more than 5 cm on the road's side of the thinned curb or more than the rounding on the land's; outside the bend every vertex kept. |
| A bend of 100 m radius beside a junction | The roadbed's inner chain steps back there four times (two steps cross, two stop short); each is mended, the block is made, and the curb stays within the sag of the chain. The mending alone on three measured steps. |
| Sides without a sidewalk | Which chain is which building side; a corner between two roads without sidewalks is land. |
| A bridge as one of four streets | No closed block; every chain finds its next across the wall runs; in large land the blocks end at the aprons' end edges. |
| A roundabout | The island is no block; four blocks of large land with the ring's curb as land edges. |
| The roadbed's eleven footpath fixtures (a path in a T's corner, beside an arm, at a road end, across a road, at a bend, paths alone) | No defect; the count of blocks and sides of each. A path shorter than the reach parts no land, a path beside an arm cuts that arm's side in two, paths alone make no block. |
| A lone road; the same across a cell line and drawn on; three sides of a square and the fourth; a road beside a road without sidewalks | The worked examples 1 to 4 of 3.5 by coordinates, and example 5 of 3.9 (the cell-line key). |
| Two orders of edits (closed blocks and large land); the chains shuffled eight times | The same blocks, keys included. |
| The thinning alone | A straight run, the two tolerances to the millimetre, an arc inside and outside. |

Every result of these layouts is also put through one check: the split's `Block::new` accepts
each block and finds it in normal form already, each outline passes `is_simple`, runs
counter-clockwise and is within size, and no two blocks overlap (`polygons_overlap`).

**The benchmark city (a record, not a gate).** The 30,000-resident populated city the timing
rounds use, as `PopulatedCity::build(30_000)` builds it; only its road graph (1,218 live edges)
and roadbed are read. The lighter street-grid builder is private to the fixture's module, so the
record builds the whole city first (65 s) and that time is not part of it.

| | |
| --- | --- |
| Blocks | 630: 576 closed blocks and 54 parts of large land |
| Outlines that fail the split's checks (`Block::new`, `is_simple`, counter-clockwise) | 0 |
| Pairs of blocks that overlap (`polygons_overlap`) | 0 |
| Defects, holed land included | 0 |
| Vertices per block | median 20, 95th percentile 20, greatest 45 |
| Blocks from nothing, one thread | 44.7 ms (71 us a block) |
| Blocks from nothing, eight threads | 17.9 ms; the same blocks, compared whole |

```bash
cd rust && cargo test --release --lib --no-run
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 $TEST_BINARY \
  simulation::parcels::blocks::tests::city --ignored --nocapture --test-threads=1
```

The test prints one `PARCEL06_CITY` line with these values and one `PARCEL06_CITY_DEFECT` line
per defect. Each time is the best of five runs in a pool of that many workers. Build identity:
branch `parcel-06` at the large-land commit (`d0e60d4b4`), the release test profile; run on
2026-12-05 pinned to eight performance cores, under the run lock but beside two other builds,
so the times are upper bounds. The round's last commit (the pool entry, the mending of steps
back) changes nothing for this city of straight streets; its counts were checked again in a
debug build.

This city is a grid of straight streets: it says nothing about curves, caps in closed blocks or
footpaths, which only the hand-made layouts cover. Round B3 recorded both on a town with bends
(below).

**Round B3 as built (2026-12-06, branch `parcel-06`; called by nothing).** The hole cut is
`blocks/holes.rs` (`cut_holes`): land with holes in, pieces without holes out, each with its
sides and keys. A closed block is given its island loops by `blocks/loops.rs` (the innermost
ring that holds each, [3.4](#34-closed-blocks-and-large-land)) and a part of large land its
holes by the overlay; both go through the same cut
([3.6](#36-land-that-is-no-simple-polygon)) and the same last step. Blocks that share their
smallest vertex (two pieces of one cut) are ordered by their outlines. The kernel's cut
(`box_split::cut::cut_along_line`) served as it is; nothing outside `blocks.rs` and `blocks/`
changed.

Tests added (`cargo test --lib parcels::blocks`; 49 run in 0.2 s in the test profile, three
records are ignored):

| Layout | What is pinned |
| --- | --- |
| The hole cut alone, on hand-made rings | A rectangle with a hole: the line, both pieces vertex by vertex, every side's keys and the ranks of the cut's ends; two holes cut one after the other, the second cut's keys made of the piece's key; a line that cannot be cut and the other axis; land that neither axis can cut; a piece without a street edge. |
| A lone road inside the block of four streets | Two blocks on the line `x = 60` through the road's middle: outlines by coordinates, kinds, the two caps as dead-end sides, every side's keys, both block keys. |
| A ring road alone | The closed block inside it (one closed side), and the land round it in two blocks on the line through the ring's middle, with the keys of the parted closed side. |
| A grid town without dead ends inside one world cell | Four closed blocks; the land round the town in two blocks, cut on the line of the town's middle street through the far side of two T junctions. |
| A block of 400 m | Given whole: 20 vertices, four sides, by coordinates. |
| A ring road in the block of 400 m and a road inside the ring | Four blocks; the road is a hole of the land inside the ring, not of the block; keys of all four. |
| Two roads inside one block | Three blocks; the second cut's land is the first cut's east piece. |
| A tunnel's approach | The approach span gives no street edge; the street's sides end at the joint, by coordinates and keys. |
| A cap at a border node; a cap with a footpath attached | Both caps are land edges; the footpath parts the cap's sector into two passes, numbered along the sector (the keys of the road's two sides at its end). |
| A roundabout beside a closed block | One street side round three bends from one arm's junction on the ring to the other's; the ring's curb a land edge between two curb returns. |
| Order of work with holes | For the lone road in a block, the ring road alone, the grid town, the ring road with a road in a block and the two roads in a block: the roads drawn the other way and in the opposite order, the chains shuffled eight times, and one worker against eight give the same blocks, keys included. |
| The box split | Every block of twelve layouts cut with the three box profiles: no fault in the kernel's checker or the separate check; the counts of blocks and parcels of each are pinned. |
| A town with bends | 42 blocks (38 closed, 4 of large land), seven caps in closed blocks, the kinds of a block beside a kinked street, the vertex counts. |

**The town with bends** is a layout of this round's own (`blocks/tests/split.rs`
`bends_town`), built as the other layouts are, by adding nodes and edges to a road graph and
compiling its roadbed: four ring streets of 110 to 350 m radius drawn as arcs in steps of at
most 4 m, and twelve radial streets. In the outer band every second radial street has a kink
of 33 degrees at a node of its own (a bend with a round join on its outside); in the middle
band every second one swings 8 m to one side and back; four dead-end roads run into the blocks
of the inner band and one into the middle, where a curved road also stands alone (a hole). Its
centre lies off the world's cell lines, which cut the land round it into four parts.

**The records (2026-12-06; records, not gates).** Both lands were made from nothing and every
block was cut with the three box profiles; each result went through the kernel's checker and
the separate check. **The strips are not on this branch**, so no block was cut by them and the
second method's time on game blocks is still to be recorded.

| | The benchmark city | The town with bends |
| --- | --- | --- |
| Blocks | 630: 576 closed, 54 of large land | 42: 38 closed, 4 of large land |
| Defects | 0 | 0 |
| Outlines that fail the split's checks; pairs of blocks that overlap | 0; 0 | 0; 0 |
| Vertices per block: median, 95th percentile, greatest | 20, 20, 45 | 75, 161, 181 |
| Vertices in all | 11,957 | 3,422 |
| Blocks from nothing, one thread | 41.4 ms (66 us a block) | 3.10 ms (74 us a block) |
| Blocks from nothing, eight threads; the same blocks, compared whole | 15.6 ms | 1.21 ms |

| Profile | Land | Parcels | Blocks without a parcel | Blocks with a fault | Split, all blocks | Per block: mean; median, 95th, greatest | Per parcel | Slowest block |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| city | benchmark city | 12,030 | 2, both of large land | 0 | 53.9 ms | 86 us; 88, 101, 173 us | 4.5 us | 173 us (43 vertices, 18 parcels) |
| city | town with bends | 261 | 0 | 0 | 11.4 ms | 271 us; 227, 676, 785 us | 43.5 us | 785 us (178 vertices, 6 parcels) |
| industry | benchmark city | 10,640 | 8, all of large land | 0 | 50.4 ms | 80 us; 85, 107, 189 us | 4.7 us | 189 us (45 vertices, 18 parcels) |
| industry | town with bends | 215 | 0 | 0 | 11.3 ms | 269 us; 208, 709, 835 us | 52.6 us | 835 us (181 vertices, 16 parcels) |
| shops | benchmark city | 9,194 | 13, all of large land | 0 | 44.4 ms | 70 us; 75, 96, 195 us | 4.8 us | 195 us (43 vertices, 13 parcels) |
| shops | town with bends | 166 | 0 | 0 | 11.1 ms | 265 us; 216, 694, 870 us | 67.0 us | 870 us (178 vertices, 5 parcels) |

How the values were taken. A fault is a block for which the kernel's checker counts anything
(overlap, a parcel outside the land, a bad polygon, frontage, the building rectangle) or the
separate check finds an overlap, land outside or an invalid polygon; the bar was every block,
and no block has one. Block times are the best of five runs in a pool of that many workers.
A split time is that of `box_split` alone on one thread, each block's best of three passes;
"all blocks" is their sum. `Block::new` and the two checks are not in it.

What the numbers say, and what they do not. Per block the town costs about three times the
city (271 against 86 us with the city profile), with about four times the vertices per block
(81 against 19 on average). Per outline vertex the two are close: with the city profile 3.3 us
in the town and 4.5 us in the city. Per parcel the town costs about ten times more, because its blocks have four
times the vertices and a third of the parcels (6 a block against 19). Which step of the split
grows with the vertices was not profiled. The blocks that took longest are the town's middle
piece (178 vertices: the lone road's cap, a dead-end road's cap, the ring's inner curb) and a
part of the large land round it (181 vertices): under 0.9 ms each.

**Round B4, step 1: the strips on game blocks (2026-12-06; records, not gates).** The strips
had only run on survey blocks, with dead ends guessed from the outline's shape. Here they
read what the block maker gives: a road end's cap in a closed block as a dead-end side, the
edge kinds and the keys of [3.9](#39-street-sides-dead-ends-and-keys). Every block was cut
with `Profile::HOUSES` through `parcels::split_block`, and each result went through the
kernel's checker and the separate check. A panic of the split is caught per block and counted
as that block's fault. **No block has a fault and none panicked:** the 630 blocks of the
benchmark city, the 42 of the town with bends and the blocks of the twelve layouts. Nothing in
the block maker or the kernel was changed for it.

| The strips (houses) | The benchmark city | The town with bends |
| --- | --- | --- |
| Blocks; with a fault; panics | 630; 0; 0 | 42; 0; 0 |
| Parcels | 20,731 | 462 |
| Blocks without a parcel | 2, both of large land | 0 |
| Blocks with a dead-end side; parcels at a dead end | 0; 0 | 6 (seven caps); 5 |
| Split, all blocks | 56.9 ms | 23.8 ms |
| Per block: mean; median, 95th, greatest | 90 us; 91, 102, 406 us | 567 us; 462, 1,163, 2,118 us |
| Per parcel; per outline vertex | 2.7 us; 4.8 us | 51.6 us; 7.0 us |
| Slowest block | 406 us (39 vertices, 30 parcels) | 2,118 us (178 vertices, 19 parcels) |
| Skeletons that failed; blocks grown twice | 0; 0 | 0; 4 |
| Failing groups that joined a neighbour; groups left unbuilt | 4; 25 | 4; 20 |
| Parcels cut back to a flat rear; side lines without a rear | 2; 1 | 157; 0 |
| Passing parcels dropped at the output; large parcels cut again | 0; 0 | 0; 0 |

The box split's figures were taken again in the same runs and are round B3's (the city: 53.9,
50.3 and 44.4 ms for all blocks with the three profiles; the town: 11.3, 11.3 and 11.1 ms).

What the numbers say. On the city's straight streets the strips cost what the box split
costs per block (90 against 70 to 86 us) and give more parcels (33 a block against 15 to 19),
so 2.7 us a parcel. On the town they cost about twice the box split per block (567 against
265 to 271 us) and per outline vertex (7.0 against 3.3 us): the skeleton moves every street
edge, and a curved curb has many. The slowest block is the town's middle piece with two caps
(178 vertices): 2.1 ms, against 0.8 ms for the box split. Which step of the strips grows with
the vertices was not profiled. The town's seven caps give five parcels at a dead end; which
caps give none was not looked at (in the layouts the lone road in a block, with two caps, gives
none either). The
two blocks of the city without a parcel are the strip of 512 m by 3 m between a curb and a
cell line and a scrap of 24.5 m by 3 m beside it, as for the box split.

The twelve layouts are pinned in a test of the default suite
(`the_strips_are_clean_on_every_block_of_the_layouts`): blocks, parcels, blocks without a
parcel and parcels at a dead end of each. One block of "two roads in a block" gives no
parcel with the houses' profile; the ring road with a road inside it gives four parcels at
dead ends.

The commands are the first two of the three below; each now prints the houses' profile
beside the three box profiles, with `dead_end_parcels`, `panics` and the strips' own counts,
and a `PARCEL06_SPLIT_FAULT` line names a block by its key, its smallest vertex and its
count of vertices. Build identity: branch `parcel-06` at `c43ab5e98`, the release test
profile; run on 2026-12-06 pinned to eight performance cores under the run lock and the
exclusive timing lock. Times are each block's best of three passes of `split_block` alone on
one thread.

**Round B4, step 2: the store as built (2026-12-06, branch `parcel-06`; called by
nothing).** `parcels::blocks::BlockStore` in `blocks/store.rs`
([3.11](#311-which-blocks-an-edit-touches) states what it holds and does). It reads the
roadbed through the accessors the pure function uses and `take_rebuilt_owners`; nothing under
`network/roadbed/` changed. To share code with it, the pure function's steps were cut along
the store's units, with every existing test unchanged: one piece's chains
(`chains::piece_chains`), one loop from its chains (`loops::raw_loop`, `base_class`,
`thin_loop`), a closed block from its ring and its islands as arguments
(`closed::closed_block`), one loop's aprons by cell (`large::loop_sources`), and the last
ordering of blocks and defects (`blocks::in_order`).

Tests added (`cargo test --lib parcels::blocks`: 55 run in 1.0 s in the test profile; five
records and shows are ignored). A `Town` in `blocks/tests/store.rs` holds a graph, its
roadbed and a store. An edit changes the graph's records and lays the graph out; the roadbed
compiles the pieces of the changed records and installs them as a commit does
(`compile_delta`, `install`); an undo swaps them back (`restore`); the store is told the
roadbed's rebuilt owners. After each edit the store is compared with `blocks_from_roads` on
the edited graph, block for block and defect for defect, its chains with the roadbed's piece
by piece, and the blocks again with a roadbed compiled from nothing.

| Test | What is shown |
| --- | --- |
| The store after every edit | On the block of four streets, the grid town and the town with bends, this list, each edit checked: a street split (a joint); a street drawn through a block; that undone and drawn again; the no-build flag set and cleared; a street bulldozed; a dead-end road into a block, then lengthened; a ring closed that turns large land into a closed block; a bridge between two road ends; a road drawn on across a cell line; a roundabout in place of a junction. 13 or 14 edits a layout. Then an update with nothing noted: every counter stays. |
| Batches and workers | The same lists adopted edit by edit or in one batch, on one worker or eight: the same blocks and the same tables (pieces, loops, classes, islands, indices, entries). |
| Chains that do not link | The bridge beside a street ([3.14](#314-decided-for-review-and-open), open): the store is the pure function's result with its defects, through one more edit; both undone, it follows edits by their parts again. |
| A street through a block, by counters (twice) | Below. |

**Locality by counters.** One street drawn through one block inside a grid of blocks of 100 m
by 80 m, both of its ends on streets inside the grid:

| | |
| --- | --- |
| Pieces read; of them with other chains than before | 29; 7 (the street's span, its two junctions, the four halves of the two split streets) |
| Loops traced; their chain vertices | 4; 684 (the two halves of the block, and the two blocks across the split streets, which have a new junction on their curb and come out the same) |
| Closed blocks made; cells of large land made | 4; 0 |

The counts are the same in a grid 4, 8 and 16 blocks long, and, in a grid of 8 by 5 blocks,
with its far half removed and with the grid doubled. In round B4 the same street through a
block on the grid's edge was not local: it made cells again, more of them in the longer grid,
and walked more vertices there. Round B4b closed that (below), and the assertion went with
it.

**The benchmark city (2026-12-06; a record, not a gate).** One street drawn from the middle
of a road square across a closed block to the next road, both roads split, in the city's road
graph as it is (630 blocks), with every road of its far half removed (379 blocks) and with a
copy of the whole city standing beside it (1,266 blocks). The road is the one nearest the
middle of the kept half whose street lies inside the city in all three (edge 925, the first
candidate). The counts are equal in all three:

| | Half, whole, double |
| --- | --- |
| Pieces read; of them with other chains than before | 29; 7 |
| Loops traced; their chain vertices; loops thinned | 4; 1,194; 4 |
| Island loops in question | 0 |
| Closed blocks made; cells of large land made | 4; 0 |
| Everything made from nothing | no |

After the edit the store is `blocks_from_roads` on the edited graph in all three, block for
block. Times were not taken: they are round B5's.

```bash
cd rust && cargo test --release --lib --no-run
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 $TEST_BINARY \
  simulation::parcels::blocks::tests::store::a_street_through_a_block_of_the_benchmark_city_is_local \
  --ignored --nocapture --test-threads=1
```

It prints one `PARCEL06_STORE_LOCAL` line per size with the store's counters, and a
`PARCEL06_STORE_LOCAL_SKIP` line for a candidate road whose street is not inside the city.
Build identity: branch `parcel-06` at `a35e63e79`, the release test profile; run on 2026-12-06
under the run lock (51 s, most of it the city's build). The roads of the three graphs are laid
out again by the test fixture's `finalize` and compiled from nothing before the edit, so the
record says nothing about the city's own build of its roadbed.

**Blocks without a parcel: a cell line beside a street.** The record lists them
(`PARCEL06_SPLIT_EMPTY`: land, smallest vertex, vertices, area, box, length of street edges).
The 23 results are 13 parts of large land, and by their boxes and street lengths every one is
land between a street's curb and a world cell line that runs along that street, 3, 24.5 or
31 m from the curb (no outline was drawn). Along the city's west edge the line lies 24.5 m from
the curb through nine cells: the parts there are 24.5 m deep and up to 512 m long with their
whole long side a street edge. The industry and shop rectangles (27.5 and 32.5 m deep) do not
fit them; the city profile cuts them. One part is 512 m by 3 m, where a line lies 3 m from a
curb, and no profile fits it. By the rule that a part without a street edge is no block
([3.4](#34-closed-blocks-and-large-land)), the land beyond such a line, up to the aprons'
rear, is then in no block; that follows from the rule and was not measured. This is not the
apron question of [3.14](#314-decided-for-review-and-open): it comes from cutting large land at
the cell lines, and is listed there as open.

```bash
cd rust && cargo test --release --lib --no-run
PIN="taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8"
T=simulation::parcels::blocks::tests
$PIN $TEST_BINARY $T::split::the_town_with_bends_split_and_timed \
  --ignored --nocapture --test-threads=1
$PIN $TEST_BINARY $T::split::the_benchmark_citys_blocks_split_and_timed \
  --ignored --nocapture --test-threads=1
$PIN $TEST_BINARY $T::city::the_benchmark_citys_blocks_from_nothing \
  --ignored --nocapture --test-threads=1
```

Each of the first two prints one `PARCEL06_SPLIT` line with these values, one
`PARCEL06_SPLIT_FAULT` line per block with a fault (its key, its smallest vertex and the
cause), one `PARCEL06_SPLIT_EMPTY` line per block without a parcel and one
`PARCEL06_SPLIT_DEFECT` line per defect. Build identity: branch `parcel-06` at
the round's last code commit (`54603b542`), the release test profile; run on 2026-12-06
pinned to eight performance cores under the exclusive timing lock, which holds the round
agents' builds off; what else the machine did was not watched. The third command is round B2's
record taken again on that commit, as that round's was taken one commit early: 630 blocks, no
defect, 41.3 ms on one thread and 15.7 ms on eight (round B2: 44.7 and 17.9 ms beside two
builds).

**Round B4b as built (2026-12-06, branch `parcel-06`; called by nothing).** First the two
findings round B4 left were read to their cause
([3.14](#314-decided-for-review-and-open), open table): the chains that do not link at a
bridge are the roadbed's, two wall runs on one row where a structure's two mouths meet and it
has no span (smallest layout: two streets 18 m apart joined by a bridge), left for a roadbed
round; the side end that was neither a node's nor a cell line's cannot be made again, and is
closed. Then large land was made a function of the chains near each cell
([3.11](#311-which-blocks-an-edit-touches), "Large land by place, as built"). Files, under
`rust/src/simulation/parcels/blocks/`: `curb.rs` is new (a cell's curb: `cell_curb`, the
stretch); `large.rs` reads a cell from the curb of its neighbourhood (`cell_blocks`: the
closing of the stretches, the winding at one known point); `loops.rs` mends one chain
(`mend_chain`), names the chains of large land's curb and no longer thins a loop wider than
the limit; `store.rs` walks from seeds to the 512 m window, keeps a curb per cell and marks
cells by the curb edges that differ. Nothing outside `parcels/blocks.rs` and `parcels/blocks/`
changed.

**Products before and after (bar: equal).** Every result of blocks from nothing in the
module's tests was recorded before the first change and after the last, one line a block
with its land, key, outline on the world lattice, kinds and sides
(`blocks/tests.rs` `record_products`, switched on by `PARCEL06_RECORD` and
`PARCEL06_RECORD_FULL`; the before side from this round's first commit, built apart). The
layouts appear in every state their tests put them in, the towns of the store's tests after
each of their edits.

| Land | Blocks compared | Equal | Differ |
| --- | --- | --- | --- |
| The benchmark city | 630, one hash a block and one for the list | 630 | 0 |
| The module's tests: every layout in every state | 8,598 | 8,389 | 209, which are 8 distinct blocks, all of them parts of large land of the town with bends |

The 8 blocks are parts of large land that a world cell line cuts, and their differences are
of two kinds, both from thinning large land's curb from the cell lines
([3.3](#33-the-lattice-and-the-curb-as-sampled); decision 24):

| Kind of difference | Results | Greatest distance between the outlines | Cause |
| --- | --- | --- | --- |
| The same vertices, up to three of them 1 mm from where they were: the curb's vertex on a cell line, and the far corner of the apron of the curb edge that ends there | 92 (5 distinct blocks, in cells (3, 3), (4, 3), (4, 4) and (5, 4)) | 1.00 mm | The vertex on the line is now the crossing of the roadbed's chain edge with the line, rounded once. Before it was the crossing of the thinned chord, which runs up to 5 cm from the chain. |
| One vertex fewer: a vertex 15 cm beside a cell line, 0.69 mm off the chord, is no longer kept | 117 (3 distinct blocks, all the part in cell (4, 4)) | 0.69 mm | The run's thinning now starts at the line. Before it came from the far side of the line, and its chord ended at that vertex. |

No block key, side key, kind or count of blocks changed anywhere, and no defect came or
went. The box split and the strips were run again on every block: no fault in either check on
any block of the layouts (the default suite), of the town with bends and of the benchmark
city (round B3's two records, run again; their counts of blocks and parcels are as they
were).

Tests (`cargo test --lib parcels::blocks`: 60 run in 1.1 s in the test profile; six
records and shows are ignored). Every test of rounds B2 to B4 stands unchanged in what it
asserts, but for two: the town's vertices in all (3,421, one fewer), and round B4's assertion
that an edit on a town's edge is not local, which the test below replaces.

| Test | What is shown |
| --- | --- |
| A bridge whose two mouths meet | The roadbed's finding pinned at its smallest and on round B4's bridge: no span, one wall run in each of the two node pieces, the one the other's reversed; six metres longer the chains link. The wanted outcome is an ignored test. |
| A bridge deleted from the records | The fixture's deletion and the game's graph calls give the town's graph, record for record, and its blocks. |
| An edit on a town's edge costs the same in a longer town | Below. |
| The store beside a cell line | A grid town 800 m long across the line `x = 512`: a street through a block of its edge 12 m from the line, a street out of the town that crosses the line askew, that street lengthened, the first street bulldozed. After each the store is blocks from nothing. |
| A road off the world's axes, drawn on | A road from (300, 200) to (800, 317) crosses the cell line `x = 512` askew. Drawn on in its line to (1100, 387.2), it leaves the two blocks of the cell it starts in the same bytes. Before this round the vertex on the line came from a chord thinned from one end of the road to the other. |
| The store after every edit; batches and workers; idle | Round B4's tests, unchanged: the store is blocks from nothing after each of the 13 or 14 edits of three layouts, one by one or in a batch, on one worker or eight, with the same tables; an update with nothing noted does nothing. |

**Locality by counters, on a town's edge.** A grid town of blocks of 100 m by 80 m, three
rows deep and 8, 16 or 32 blocks long (800, 1,600 and 3,200 m), so that the loop round it is
large land's curb. Three edits on its south edge, each with the same counts in all three
towns:

| | A street through a block of the edge | A street of 60 m out of the town into open land | That street lengthened by 50 m |
| --- | --- | --- | --- |
| Pieces read; of them with other chains than before | 25; 8 | 19; 5 | 5; 4 |
| Walks from a seed; their chain vertices | 5; 909 | 3; 625 | 1; 308 |
| Loops thinned; closed blocks made | 4; 4 | 2; 2 | 0; 0 |
| Cells whose curb was read again; cells of large land made | 1; 2 | 1; 2 | 1; 1 |
| Everything made from nothing | no | no | no |

The walk along the town's edge stops where the corners it has passed span 512 m. The street
through the block leaves the edge's curb as it was, point for point; the cell and the cell
east of it are made again because the curb edge there names another node
([3.11](#311-which-blocks-an-edit-touches)).

**The benchmark city's edge (2026-12-06; a record, not a gate).** One street of 80 m drawn
out of the city's west edge into open land, from the middle of the westmost road that runs
north and south (edge 0, the first candidate), in the city's road graph as it is, with every
road of its far half removed and with a copy of the whole city standing beside it. The counts
are equal in all three:

| | Half, whole, double |
| --- | --- |
| Pieces read; of them with other chains than before | 13; 6 |
| Walks from a seed; their chain vertices; loops thinned | 5; 1,002; 2 |
| Closed blocks made | 2 |
| Cells whose curb was read again; cells of large land made | 2; 2 |
| Everything made from nothing | no |

After the edit the store is `blocks_from_roads` on the edited graph in all three, block for
block. Round B4's record of a street through a block inside the city was taken again and is
unchanged (29 pieces read, 7 changed, 4 loops, 1,194 vertices, 4 closed blocks, no curb and
no cell). Times were not taken: they are round B5's.

```bash
cd rust && cargo test --release --lib --no-run
PIN="taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8"
T=simulation::parcels::blocks::tests
$PIN $TEST_BINARY $T::store::a_street_out_of_the_benchmark_citys_edge_is_local \
  --ignored --nocapture --test-threads=1
$PIN $TEST_BINARY $T::store::a_street_through_a_block_of_the_benchmark_city_is_local \
  --ignored --nocapture --test-threads=1
# the products record, before and after a change that must move nothing
PARCEL06_RECORD=$ARTIFACTS/after.txt PARCEL06_RECORD_FULL=1 $TEST_BINARY $T
PARCEL06_RECORD=$ARTIFACTS/city.txt $PIN $TEST_BINARY \
  $T::city::the_benchmark_citys_blocks_from_nothing --ignored --test-threads=1
```

The first prints one `PARCEL06_STORE_EDGE` line per size with the store's counters. The
record's files are compared sorted: equal files are equal products. Build identity: branch
`parcel-06` at `b3fca5c67`, the round's code commit (the two commits after it add tests
only), the release test profile; the two store records were run on 2026-12-06 pinned to
eight performance cores under the run lock (43 s each, most of it the city's build). The
roads of the three graphs are laid out again by the test fixture's `finalize` and compiled
from nothing before the edit, as in round B4's record. The products record's two sides were
taken in the test profile, the before side from the round's first commit (`25358324e`,
which holds the record and nothing else of this change); the city's 630 blocks were recorded
once more with the release binary and are the same hashes as before the change. The split
records of the town and the city (no fault, no panic; 261, 215, 166 and 462 parcels on the
town and 12,030, 10,640, 9,194 and 20,731 on the city, as in rounds B3 and B4) were run in
the test profile for their checks; their times were not taken.

**Round B5 as built (2026-12-06, branch `parcel-06`; called by nothing).** The performance
contract was measured clause by clause; the numbers, the commands and the build identity
stand in [3.12](#312-performance-contract). What was built for it:

- **A benchmark**, `rust/benches/parcel_blocks_benchmark.rs` (Criterion for the block work of
  both edits on the three backgrounds; a `--record` mode that prints the record of 3.12; modes
  for heap captures and profiles), and **its fixture**, `parcels/blocks/bench.rs`, public so
  the benchmark can reach it, as the road tool's benchmark fixture is. The fixture holds what
  was in the store's tests and is now shared with them, unchanged in what it does: the
  backgrounds (`city_variant`, `wide_world`), the two edits and the roads they are tried at
  (`CityStreet`), and the roadbed's half of an edit (`commit_roads`). New in it: the city's
  roads as a file (`CityRoads`), and `lay_out`, which is the roadbed's test fixture
  `finalize` (only tests reach that one).
- **In the store**, for the measurement: `BlockStore::last_made` (the blocks of the entries
  the last update made) and `Clone`.
- **Allocations taken out** of the block work (`chains.rs`, `loops.rs`, `store.rs`), listed
  in 3.12 with what is left.
- **An ignored record** on a road network drawn on real ground (below).

Nothing outside `parcels/blocks.rs`, `parcels/blocks/`, the benchmark and its entry in
`rust/Cargo.toml` changed, and nothing in the running game calls the store, the fixture or
the benchmark.

**Products before and after the allocation changes (bar: equal).** The module's products
record (`PARCEL06_RECORD` with `PARCEL06_RECORD_FULL`, every result of blocks from nothing in
the module's tests, one line a list, a block and a block written whole) was taken on the
round's branch point, after the fixture was shared and after the allocation changes: 22,185
lines each time, and the three files, sorted, are equal. The benchmark city's 630 blocks and
their list, written by the benchmark as the tests' record writes them, are round B4b's
hashes before the changes and after, both for the city's graph as built and laid out again by
the fixture. The store's tests (equal to blocks from nothing after each of 13 or 14 edits on
three layouts, batches and workers, the cell line, the edge records) pass unchanged.

**A road network on real ground (a record, not a gate).** The benchmark city is straight
streets on flat ground. The repository holds one save with roads drawn on real terrain that a
test loads without the player's profile: the Kuopio reference save of the terrain tests
(`benchmarks/fixtures/kuopio-terrain`: 70 roads of 8.3 km in all, curved, up to 50 control
points a road, on ground between 89 and 207 m; no bridge, no tunnel, no roundabout, no
building). Its blocks were made from nothing and every block cut with the four profiles
through `split_block`, each result through the kernel's checker and the separate check:

| The Kuopio reference save | |
| --- | --- |
| Blocks | 78: 2 closed, 76 parts of large land |
| Defects; outlines that fail the split's checks; pairs that overlap | 0; 0; 0 |
| Vertices per block: median, 95th percentile, greatest; in all | 10, 33, 55; 954 |
| Blocks with a fault, any profile, either check; panics | 0; 0 |
| Parcels; blocks without a parcel: houses | 530; 4 |
| city | 297; 4 |
| industry | 283; 10 |
| shops | 241; 10 |
| Blocks from nothing: one thread; eight | 6.2 ms (80 us a block); 1.6 ms |
| Split, all blocks: houses; city; industry; shops | 2.76; 2.57; 2.50; 2.15 ms |
| Per block, mean (median, 95th, greatest): houses | 35 us (27, 100, 143) |
| city | 33 us (25, 99, 160) |
| industry | 32 us (29, 85, 153) |
| shops | 28 us (24, 67, 110) |
| Per parcel: houses; city; industry; shops | 5.2; 8.7; 8.8; 8.9 us |
| Per outline vertex: houses; city; industry; shops | 2.9; 2.7; 2.6; 2.3 us |

Times as in the other split records: blocks from nothing the best of five runs in a pool of
that many workers, a split `split_block` alone on one thread, each block's best of three
passes. No block of this network costs more than 0.16 ms to cut. Per outline vertex the cost
is below the benchmark city's (3.6 to 4.4 us in this round's cut of every block, 3.12,
which counts `Block::new` too), on blocks of 12 vertices on average.

The blocks without a parcel are all parts of large land of 3 to 9 vertices and 16 to
1,500 m2, each with its smallest vertex on a world cell line or within 40 m of one (no
outline was drawn): by their places, what a cell line cuts off beside a road, the cell-line
question of [3.14](#314-decided-for-review-and-open) on a network that follows no axis. The save has no
closed block with a cap and no structure, so it says nothing about dead ends, bridges or
roundabouts; those are still only in the hand-made layouts. The strips' own counts on it: 28
failing groups joined a neighbour, 9 were left unbuilt, 25 parcels were cut back to a flat
rear.

```bash
cd rust && cargo test --release --lib --no-run
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 $TEST_BINARY \
  simulation::parcels::blocks::tests::split::the_kuopio_reference_saves_blocks_split_and_timed \
  --ignored --nocapture --test-threads=1
```

It prints one `PARCEL06_SPLIT` line as the other split records do, and `PARCEL06_SPLIT_EMPTY`
lines for the blocks without a parcel. Build identity: branch `parcel-06` at `00de12e0a`, the
release test profile; run twice on 2026-12-06 pinned to eight performance cores under the
exclusive timing lock (0.2 s a run), with the same counts and times within 1 %. With the same
executable the store's two ignored city records were run again under the run lock, since
they now take their roads and edits from the fixture: the counts of rounds B4 and B4b on the
half, the whole and the doubled city (road 925: 29 pieces read, 7 changed, 4 loops, 1,194
chain vertices, 4 closed blocks; road 0: 13, 6, 5 walks, 1,002, 2 closed blocks, 2 curbs, 2
cells).

Tests (`cargo test --lib parcels::blocks`: 60 run in 1.1 s in the test profile, as before;
seven records and shows are ignored, one more than before). No test of rounds B2 to B4b
changed in what it asserts; the two ignored city records of the store now take the city's
roads, the backgrounds and the edits from the fixture.

**Round C1 as built (2026-12-06, branch `parcel-06`; called by nothing).** The two rules the
user decided on 2026-12-06 ([3.14](#314-decided-for-review-and-open), 37 to 39), with the
detail written into [3.5](#35-large-land) (steps 2 and 3, worked examples 5 to 7),
[3.9](#39-street-sides-dead-ends-and-keys) and [3.11](#311-which-blocks-an-edit-touches).
Files, under `rust/src/simulation/parcels/blocks/`: `large.rs` (the quarter circle; the walk
past a curb return to what the curb does next, across the stretches of the cells round a
cell; the cut of a curb return beside a land edge; a cell's land in itself and in the cells
round it; the seam); `curb.rs` (the kind of the curb edge past a stretch's end); `store.rs`
(the rings of the nine cells, the marking distance). Nothing outside `parcels/blocks.rs`,
`parcels/blocks/` and `docs/` changed. The store still only calls the pure function's own
routines (`cell_curb`, `cell_blocks`): it is blocks from nothing after every edit of its tests.

**The one routine for the reach rule of [3.10](#310-deep-blocks-under-the-box-split).**
`large::street_shapes(a, b, next, starts, ends, out)` gives the shapes one curb edge lays:
its apron, the triangle of the turn to the next edge, and a quarter circle at each end where
its street's frontage stops; `Near::shapes` calls it for every edge of a stretch and decides
`starts` and `ends` by walking past curb returns, and `Near::cut_return` cuts a curb return
beside a land edge. The union of those shapes (the overlay, non-zero rule) is "the union of
the aprons of a block's street edges". A closed block's ring is no stretch: the next round
needs the same walk over the ring's thinned edges (one loop, so `next` and `previous` wrap),
which `Near` gives for a closed stretch already.

Tests (`cargo test --lib parcels::blocks`: 61 run in about 1.2 s in the test profile, one more
than before; seven records and shows are ignored, as before):

| Test | What is shown |
| --- | --- |
| The land under a bridge | Worked examples 5 and 6 of [3.5](#35-large-land) by coordinates: the band under and beside the deck lies in the block (nine points from `y = 74` to `86`), the land south and north of the bridge is one block of five sides (8 blocks, 9 before), and its highest point is `y = 140`, where the short streets' aprons end (144.96 before). |
| A street's land across a cell line | Worked example 7: a street 24.5 m and one 3 m from the line `x = 512` have their west land to the full 60.5 m, one block of cell (1, 0) each, by coordinates, kinds, side keys and block key; a second street in cell (0, 0) facing the same land takes what lies in its cell, and the two blocks meet on `x = 505.5` exactly. |
| A tunnel's approach | The side ends at the joint where the approach begins and lays a quarter circle there: the outline by coordinates, nine chords of 10 degrees. |
| The store beside a cell line | Round B4b's edits, then a street along the line `x = 512` 13 m from it with its west curb, across the line `z = 512` too: drawn, drawn on, a second street 22 m west of the line within reach of the same land, the first bulldozed. After each the store is blocks from nothing; the land across the line is in a block. |
| The benchmark city (ignored, release) | Its west edge street's land reaches `x = -2,468` (the full depth across the line `x = -2,432`) at eight places through its nine cells; the land south of the road along `z = 1,160` reaches `z = 1,094.5` across the line `z = 1,152`, where the part of 512 m by 3 m stood. |

Tests changed in what they assert, each by the rules of this round: the roundabout's four blocks
have 22 land edges each (10 before: the quarter circles of the arms whose frontage stops at the
ring); paths on both sides of a road end give 2 blocks (4 before: each side's quarter circle
reaches round its path's end); the box split's parcels on two layouts (the tunnel's approach 4
with every profile, 6 before; the roundabout beside a block 26, 25 and 20, 26, 23 and 20
before) and on the town with bends (216 and 170 with industry and shops, 215 and 166 before);
the town's vertices (3,425 in all, 3,421 before; the greatest 183, 181 before); a block of
large land may be 633 m across where the check said 512 m.

**Products before and after (2026-12-06).** Every result of blocks from nothing in the
module's tests (before: the round's branch point; after: the round's last code commit), the
town with bends, the benchmark city and the Kuopio reference save, recorded whole and compared
block by block:

| Land | Blocks before: closed, large | After | Closed blocks changed | Parts of large land changed |
| --- | --- | --- | --- | --- |
| The module's tests, every layout in every state (the tests that stood before; the new cell-line tests left out) | 7,729 results of 373 distinct closed blocks; 2,795 results of 186 distinct parts | 7,729 of 373; 2,771 of 186 | none | 76 of 186 distinct parts, in 18 tests |
| The town with bends | 38, 4 | 38, 4 | none | 4 of 4 (all four reach across the lines through its middle) |
| The benchmark city | 576, 54 | 576, 54 | none | 17 of 54 |
| The Kuopio reference save | 2, 76 | 2, 76 | none | 44 of 76 |

No defect came or went, and no count of closed blocks changed: the rules touch large land
only. Both split methods ran on every block of all four with no fault in either check and no
panic, the strips with the houses' profile and the box split with the other three.

**Parts of large land that give no parcel**, by profile:

| Profile | The city, before (of 54) | After | The Kuopio save, before (of 76) | After |
| --- | --- | --- | --- | --- |
| houses | 2 | 1 | 4 | 1 |
| city | 2 | 1 | 4 | 2 |
| industry | 8 | 1 | 10 | 5 |
| shops | 13 | 3 | 10 | 7 |

The parts left, with their cause (measured from their outlines; no picture was drawn): in the
city three, each a piece at a junction of the west edge street with a road that leaves the city
westwards, where a cell line crosses one of the two streets within 31 m of the corner and the
other line lies 24.5 m from the corner: cell (1, 8), 24.5 m by 3 m (the line `z = 1,152` crosses
the west edge street 3 m south of the junction's curb); cell (1, 4), 24.5 m by 31 m (the line
`z = -384` 31 m north of it); cell (1, 1), 24.5 m wide for 60.5 m and 60.5 m wide for 14.5 m
(shops only). In each the land west of the line `x = -2,432` lies within reach of both streets
and goes to the westward road's cell, where it lies. On the Kuopio save seven distinct parts,
4 to 12 vertices and 20 to 2,056 m2, each with an edge on a cell line, where the land
across the line lies within reach of a street of that cell and goes to it. **By the bar's
reading (a part that is shallow because of a cell line is a miss) these ten are misses**: the
lines no longer cut a street's land where nothing contests it, but where two streets of two
cells reach the same land the line still decides, and a corner piece between two lines can be
small. Within one cell the same two streets would make one block.

**Locality by counters.** Unchanged in the default suite: a street through a block in a town
of 4, 8 and 16 blocks' length (29 pieces read, 7 changed, 4 loops, 684 chain vertices, 4 closed
blocks, no cell) and the three edits on a town's edge in towns of 8, 16 and 32 blocks (the
counts of round B4b, cells made 2, 2 and 1); idle counts nothing; one by one or in a batch, one
worker or eight, the same store. In the benchmark city (ignored records, release, under the
run lock) a street through a block costs what it did on the half, the whole and the doubled
city (29, 7, 4 loops, 1,194 chain vertices, 4 closed blocks, no cell), and a street out of the
city's west edge costs 13 pieces read, 6 changed, 5 walks, 1,002 chain vertices, 2 closed
blocks, 2 curbs and **3 cells made (2 before)**, the same on the three backgrounds: a third
cell lies within the new marking distance (122 m) of a changed curb edge.

**The store benchmark's record, taken again (2026-12-06; a record, not a gate).** The method of
[3.12](#312-performance-contract): `$BENCH_BINARY --record 1500` on the city's roads file,
one run of 51 s under the exclusive timing lock, pinned to eight performance cores, on the
round's code (the commits after it change names, a loop's form and documents). Block work of
`BlockStore::update` after the edit, median on one worker, in milliseconds, beside round B5's:

| One worker | Half | Whole | Double | Ratio | Round B5: half, whole, double; ratio |
| --- | --- | --- | --- | --- | --- |
| A street through a block | 0.283 | 0.286 | 0.288 | 1.018 | 0.281, 0.283, 0.286; 1.017 |
| A street out of the city's edge | 0.796 | 0.797 | 0.799 | 1.004 | 0.652, 0.655, 0.657; 1.008 |
| The undo's block work: through; out | 0.237; 0.602 | 0.238; 0.603 | 0.240; 0.604 | | 0.237, 0.238, 0.241; 0.510, 0.511, 0.513 |

Both medians stay under 1 ms and both ratios under 1.1. The street out of the edge costs 22 %
more: it makes 3 cells of large land where it made 2 (the marking distance is 122 m), and a
cell whose aprons reach into the cells round it pays two overlays in each of them. Its 95th
percentile is 0.83 ms and its worst of 1,500 samples 1.29 to 1.45 ms (1.0 ms in round B5). On
eight workers the medians are 0.180, 0.187 and 0.191 ms (ratio 1.063) and 0.768, 0.766 and
0.768 ms (ratio 1.004). The counters are the same in every sample and on every background
(through: 29 pieces read, 7 changed, 4 loops, 1,194 chain vertices, 4 closed blocks, no cell;
out: 13, 6, 5 walks, 1,002, 2 closed blocks, 2 curbs, 3 cells). The store is blocks from nothing
before and after each edit on each background; the street out of the edge makes 5 entries and
10 blocks, 4,828 bytes (4 entries, 8 blocks, 4,316 bytes before). Blocks from nothing: 37.6 ms
on one worker and 9.6 ms on eight at the median (37.2 and 9.6 in round B5); the city's parcels
with the four profiles 20,753, 12,043, 10,764 and 9,316 (20,731, 12,030, 10,640 and 9,194).

```bash
cd rust && cargo test --release --lib --no-run
T=simulation::parcels::blocks::tests
PARCEL06_RECORD=$ARTIFACTS/after.txt PARCEL06_RECORD_FULL=1 $TEST_BINARY $T
for t in split::the_town_with_bends_split_and_timed \
    split::the_kuopio_reference_saves_blocks_split_and_timed \
    split::the_benchmark_citys_blocks_split_and_timed city::the_benchmark_citys_blocks_from_nothing \
    store::a_street_out_of_the_benchmark_citys_edge_is_local \
    store::a_street_through_a_block_of_the_benchmark_city_is_local; do
  PARCEL06_RECORD=$ARTIFACTS/$t.txt PARCEL06_RECORD_FULL=1 RAYON_NUM_THREADS=8 \
    $TEST_BINARY $T::$t --exact --ignored --nocapture --test-threads=1
done
```

Build identity: the before side from the round's branch point (`7a1d76a53`), the after side
from the round's last code commit, both in the release test profile (the module's record in the
test profile); run on 2026-12-06 under the run lock and the shared timing lock, not timed.

**Round C2 as built (2026-12-06, branch `parcel-06`; called by nothing).** The reach rule the
user decided on 2026-12-06, as [3.10](#310-deep-blocks-under-the-box-split) states it, with
the detail written there, in [3.5](#35-large-land) (step 2, step 6), [3.13](#313-what-paint-reads),
[3.14](#314-decided-for-review-and-open) (1, and 44 to 50, one open row) and
[section 9](#9-built-parcels). Files, under `rust/src/simulation/parcels/`: `blocks/reach.rs`
(new: the early exit, the shapes of a ring, the roots, built parcels; `split_input` and
`split_road_block`, exported from `blocks.rs`); `blocks/keys.rs` (the root key);
`blocks/large.rs` and `blocks/closed.rs` (large land's curb return cut, seam hull, labels and a
block's last step opened to it, no behaviour change); `blocks/loops.rs` (the fix below); the
price list's city record (`price_list.rs`) through `split_input`. The blocks themselves, the
store and its tests did not change.

**Found and fixed: a ring of rear edges alone fell to one vertex.** The rear thinning's
look-ahead of eight reached a ring's own start from its first vertex: a chord of no length,
which every vertex passed. A hole of land out of reach with at most eight vertices (the core of
a deep square block) so became one point and its cut parted nothing. A chord of no length now
holds nothing. No block of the layouts, the town, the city or the Kuopio save changed with it
(below): their holes of land out of reach have more vertices or none.

Tests (`cargo test --lib parcels::blocks`: 69 run in about 1.3 s in the test profile, eight
more than before; eight records and shows are ignored, one more):

| Test | What is shown |
| --- | --- |
| A block of 100 m | 90 m between its curbs: the early exit, no overlay (the counter), the block itself given, its parcels with each box profile the same hash as `split_block`'s. |
| A block of 400 m | One overlay, one part round a core out of reach, cut through the core's middle on `x = 200` into two roots of three sides each; `(150, 65.4)` in a root and `(150, 65.6)` not, the core out; every root vertex within 60.501 m of a street edge or curb return. Parcels of the block (city, industry, shops): 34, 41 and 31 before, the deepest 171 m from a street; 32, 38 and 33 after, the deepest 60.5 m. |
| A dead-end road into a block of 400 m | The reach goes round the road and its cap (a dead-end side, in a root): `(201, 210)` in, `(201, 225)` out; no parcel deeper than the reach. |
| A side that is no street (the north road takes no buildings) | No reach from that side: `(200, 380)` and `(200, 330)` out, `(30, 380)` in; the two corners are curb returns beside a land edge, each chord cut by an overlay of its own (9 overlays). |
| Every block of the twelve layouts | The roots' checks (normal form, simple, inside their block, disjoint, distinct keys, every side end of the block on one root), both checks on every root with the three box profiles, a block given whole with its parcels hash for hash, the strips given every block as it is with the same parcels. Counts below. |
| The order of work | The roots of a block of 400 m and of one with a road standing in it: chains shuffled eight times, roads drawn the other way and in the other order, one worker and eight: the same roots. |
| Built parcels | One within the reach changes no root (outline and key); one 100 m deep from the south curb is in one root whole (`inside_land`) and the free parcels keep off it; one in the core is in no root; every check clean. |
| Stability | A side street across the road (3.9, example 2) leaves the deep block, its roots and its parcels the same, hash for hash. Three streets of a square, then the fourth: 86 parcels before (the part of large land) and 103 after, none the same: the key changes and the land's shape changes where the new street reaches; no parcel deeper than the reach in either. |

Every block of the layouts, by layout: blocks the early exit gave whole, the overlay found whole,
trimmed, and roots; parcels with city, industry and shops before and after (large land
included):

| Layout | Early exit, whole, trimmed, roots | Parcels before | After |
| --- | --- | --- | --- |
| four streets | 1, 0, 0, 0 | 26, 20, 18 | 26, 20, 18 |
| a lone road in a block | 0, 2, 0, 0 | 27, 21, 19 | the same |
| a ring road alone | 0, 0, 1, 2 | 28, 29, 26 | 28, 31, 25 |
| a grid town | 4, 0, 0, 0 | 34, 32, 29 | the same |
| a block of 400 m | 0, 0, 1, 2 | 78, 90, 73 | 76, 87, 75 |
| a ring road and a road in a block | 0, 4, 0, 0 | 114, 125, 104 | the same |
| two roads in a block | 0, 3, 0, 0 | 27, 20, 18 | the same |
| a tunnel's approach (large land only) | 0, 0, 0, 0 | 4, 4, 4 | the same |
| a cap at a border node; a cap with a footpath; a roundabout beside a block | 0, 1, 0, 0 each | 26, 20, 17; 26, 20, 18; 26, 25, 20 | the same |
| a town with bends | 20, 17, 1, 1 | 261, 216, 170 | 263, 219, 173 |

**Records (release, 2026-12-06; the town, the city and the Kuopio save as ignored tests under
the run lock and the shared timing lock, not timed; the 400 m block once under the exclusive
lock, pinned).**

| Land | Closed blocks | Early exit | Whole by the overlay | Trimmed (roots) | Parcels before, after (city, industry, shops) | Roots of every closed block, one thread |
| --- | --- | --- | --- | --- | --- | --- |
| The benchmark city | 576 | 480 | 96 | 0 | 12,043, 10,764, 9,316; the same | 4.17 ms |
| The Kuopio reference save | 2 | 0 | 2 | 0 | 292, 287, 246; the same | 0.30 ms |
| The town with bends | 38 | 20 | 17 | 1 (1) | 261, 216, 170; 263, 219, 173 | 9.61 ms, of which 1.14 ms the trimmed block of 140 vertices |
| A block of 400 m (20 vertices) | 1 | 0 | 0 | 1 (2) | 78, 90, 73; 76, 87, 75 | 68 us |

The city's closed blocks are small: no block of it is trimmed, and every one of its 630 blocks
gives with every box profile the parcels it gave before. The 96 whole by the overlay are the
blocks of 100 to 121 m, or with a land edge, that the early exit does not pass; they cost the
city's whole 4.2 ms (an overlay each, about 43 us). Both checks are clean on every block the
split is given in all four; the deepest parcel of a closed block is 60.5005 m from a street
edge or curb return after the rule (the town's trimmed block; the apron's rounding), 171 m
before on the 400 m block.

**Products before and after.** Every result of blocks from nothing in the module's tests, the
town, the city and the Kuopio save, recorded whole and compared as distinct blocks: the module's
589 before are all among the 606 after (the 17 more are the new tests' layouts), the town's 42,
the Kuopio save's 78 and the city's 630 are the same bytes, and the 13 distinct defects of the
module's tests are the same. The store's tests and their expected counts did not change, and
they pass. Round C1's parts of large land that give no parcel (ten misses) are as they were:
3 in the city with the shops' profile, 2, 5 and 7 on the Kuopio save; the rule does not touch
large land.

```bash
cd rust && cargo test --release --lib --no-run
T=simulation::parcels::blocks::tests
PARCEL06_RECORD=$ARTIFACTS/after-module.txt PARCEL06_RECORD_FULL=1 $TEST_BINARY $T
for t in split::the_town_with_bends_split_and_timed \
    split::the_kuopio_reference_saves_blocks_split_and_timed \
    split::the_benchmark_citys_blocks_split_and_timed; do
  PARCEL06_RECORD=$ARTIFACTS/$t.txt PARCEL06_RECORD_FULL=1 RAYON_NUM_THREADS=8 \
    $TEST_BINARY $T::$t --exact --ignored --nocapture --test-threads=1
done
taskset -c 0,2,4,6,8,10,12,14 $TEST_BINARY $T::reach::the_reach_rule_on_the_deep_blocks_timed \
  --exact --ignored --nocapture --test-threads=1
```

Build identity: the before side is round C1's release test build (its last code before a style
commit and the merge of the land uses, which change no block); the after side the release test
build of this round's code commit `a4d780a29`. The 400 m block's record ran from that build,
before its test was made to time each closed block of a layout (the block with a road in it is
two); the corrected test was run once in the test profile only.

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
| Residential, medium | Strips | Houses: the same profile, so the same cut. Row houses take joined plots ([section 10.2](#102-strips)). | Confirmed (the user, 2026-12-06). The two shipped medium-density assets are row houses, wide on purpose. Smaller medium-density buildings are to come later; they will take single parcels of the same cut. |
| Residential, high | Box split | Apartment blocks | Placeholder: no model exists. |
| Commercial, low | Box split | Shops | Real values from the shipped shops (`PARCEL-07`). |
| Commercial, medium and high | Box split | City centre | Placeholder: no model exists. |
| Industrial, low, medium and high | Box split | Industry | Low from the shipped factories; medium and high are placeholders. |

The shipped pack holds 27 zoned building assets at low density, two at medium and none at high
(2026-12-05), so only the low and medium rows need real values now.

**Plot needs come from the building assets.** Each building asset has a plot need, a rectangle
in whole millimetres. In the end this replaces `lot_width_cells` and `lot_depth_cells`: the lots
of whole 10 m cells (1 x 1, 2 x 2, 3 x 2 and so on) go (the user, 2026-12-05).

- **First (`PARCEL-07` part 1): the need is the asset's cell lot as it is today**, in millimetres,
  with the asset's authored site (building, drive, parking, paving, yard) standing in it as
  authored ([section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)).
  The shipped assets are used as they are (the user, 2026-12-06).
- **Then (`PARCEL-12`): tight needs.** The need becomes the site's rectangle trimmed tight to what
  it uses, and the shipped assets are re-trimmed, when the old system is removed. Moved there from
  `PARCEL-07` by the user's decision of 2026-12-06.
- **Later (`PARCEL-13`): the surroundings are generated per parcel**
  ([section 18](#18-the-plot-inside-a-parcel)), and the need shrinks to the building with its
  gaps.

A profile's building rectangle is the smallest need among its assets. The building for a parcel
is chosen among the assets whose need fits that parcel ([section 6](#6-the-building-rectangle),
the same test). A building whose need fits no single free parcel may take a joined plot.

Values in force:

| Profile | Building rectangle | Other values | Standing |
| --- | --- | --- | --- |
| Houses | 14 x 18 m | middle width 23 m, spread 5 m, greatest width 40 m, depth 40 m | Decided 2026-12-05 as the floor for a house placed with generated surroundings (`PARCEL-13`). With authored sites the rectangle is the smallest house need: today's cell lots are 20 x 20 and 20 x 30 m (`PARCEL-07` part 1, [section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)), trimmed sites come with `PARCEL-12`; the price of each is in [section 18](#18-the-plot-inside-a-parcel). Gaps: 4 m on every side; 2 m at the sides where 4 m does not fit. One small house model is wanted later for the plots that still take none. |
| City centre, apartment blocks | 24.71 x 15 m | grain about 1,300 m2 | Placeholder: no apartment or office model exists yet. |
| Industry | 21.1 x 27.5 m | grain about 2,000 m2 | Placeholder. With today's factory lots (50 x 40 m and 60 x 40 m) the smallest need is 50 x 40 m. |
| Shops | 23.35 x 32.5 m | grain about 2,200 m2 | Placeholder. |

Each profile has an id that is mixed into the strips' hashed widths
([section 7.2](#72-preparation)); the box split does not read it, nor any value but `W`, `D` and
`Amax`. As recorded with the prototype's results ([section 13.1](#131-as-built-parcel-02)), in
whole millimetres and square metres: houses id 1, 14,000 x 18,000; city centre and apartment
blocks id 12, 24,710 x 15,000, grain 1,300; industry id 13, 21,100 x 27,500, grain 2,000; shops
id 16, 23,350 x 32,500, grain 2,200. The drive width is 5,000 in every profile.

The placeholders come from plot statistics of four Finnish cities. `PARCEL-07` part 1 computes
values from the assets of each land use
([section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)) and puts none
in force. **They stay out of force (the user, 2026-12-06):** the shipped pack is a handful of
test assets, and buildings of various sizes are to come, smaller industrial ones among them. So
the values in force above stay, the cut is not fitted to today's few assets, and a building
larger than a parcel of its land use takes a joined plot ([section 10](#10-joined-plots)): today's
factories (50 x 40 m and 60 x 40 m) on the industry cut, the grocery on the shops' cut, as the
row houses on the houses' cut. The values are looked at again when a land use has assets enough
to stand for it. The grain of a land use is the need of its smallest building; larger plots come
from joining.

**No parcel is cut again for a small building** (decision of 2026-12-05). A building much
smaller than its land use's grain (a kiosk on shop land) takes a whole parcel, and the land its
site does not use is its yard. This replaces today's trimming of a larger lot to the declared
plot (`ZONE-21`).

### 5.1 As read: the authored site and the cell lot (`PARCEL-07` part 1)

Read from the code on 2026-12-06 (branch `parcel-07`), before anything was added.

**Where the site lives.** A building asset's manifest (`asset.toml`, `assets/asset/model.rs` and
`building.rs`) holds its site in asset-local metres, `[x, z]` on the ground:

| Part of the site | Manifest | What the game derives from it |
| --- | --- | --- |
| Building | `[[mesh_parts]]`: position, yaw, scale and LOD0 model; `footprint` rings (`BUILD-06`) | The model's bounds are read at pack load (`imported_bounds`, never from the manifest); the registry derives the walls once (`AssetEntry::walls`). |
| Entrance | `[[anchors]]` of type `entrance`, name `main`: position and forward | The walk from the door to the street (`AssetEntry::door_way`, `PARK-40`). |
| Drive | `[[anchors]]` of type `driveway`: on the street edge, pointing in, `width_m` | Its rectangle, 1.4 widths long (`site_anchor_footprint`). |
| Parking and docks | `[[anchors]]` of type `parking` and `loading_bay`: width, length, routes | Each place's walk to the door (`AssetEntry::stop_ways`). |
| Paving | `[[site_surfaces]]`: asphalt or concrete polygons; `setback` marks a drive or walk across a lawn (`BUILD-05`) | The level pad and the kerbs. |
| Yard | `[building]` `yard_planting` polygons; `yard_hedge` (a kind and the lot edges it lines) | The hedge follows the lot's edges, so it has no size of its own. |
| Street edge | `[building]` `frontage_forward`: the direction from the lot to its street (`+Z` in the Kuopio pack) | `AssetManifest::street_edge`, the lot edge the frontage faces; a corner asset's side street by `corner_side` (none shipped). |

**What the cell lot means.** `lot_width_cells` x `lot_depth_cells` cells of 10 m make a rectangle
centred on the asset's origin, `lot_width_cells` along asset X and `lot_depth_cells` along asset
Z (the validator's lot bounds and `street_edge`). Its street edge is the lot edge the frontage
faces: for `+Z`, the line `z = +depth / 2`. Every Driveway lies on it (5 cm) and points in.
The manifest's own validation keeps every anchor, every anchor rectangle, every paving polygon and
every planting polygon inside the lot within 1 mm; it does not test the building's model, whose
bounds are known only after import. The asset editor's Validate & export does: a part whose model
plan leaves the lot by more than 1 cm blocks the export (`first_part_off_lot`). So an asset the
editor exported has its whole site inside its cell lot. At placement the lot is centred on the
building and turned so that the frontage faces the street; the level pad is the hull of the
parts, the entrance landing and the paving, kept 2 m inside the lot's edges
(`allocator/site/derive.rs`). Every shipped zoned asset (the Kuopio pack, 29 assets, 2026-12-06)
faces `+Z`.

**Who reads the cell lot** (outside tests). The game:

| File | Routine | Reads the lot for |
| --- | --- | --- |
| `assets/asset/validation.rs` | `AssetManifest::validate` and its helpers | Lot above zero; anchors, anchor rectangles, paving and planting inside it; Driveways on the street edge; setback paving reaching the front line. |
| `assets/asset/building.rs` | `street_edge`, `lot_edge_street`; `effective_min_zone_width_cells`, `effective_min_zone_depth_cells` | The street edges. The two `min_zone_*` fields are read by validation and the editor's export only: nothing in the simulation reads them. |
| `assets/registry.rs` | `register`, `level_target` (`UnfamiliedTier`), `lot_size` | Level changes of an asset outside a family keep the lot. |
| `simulation/buildings/allocator/placement.rs` | `asset_placement_params`, `cell_lot_sizes`, `explicit_service_placement_params`, `explicit_industry_placement_params` | The lot a zoned asset asks for; the lot sizes the painted cells are cut into (saved); explicit sites. |
| `simulation/buildings/allocator/placement/feasibility.rs` | `prune_site_feasibility` | The site cache's keys. |
| `simulation/buildings/allocator/entrance.rs` | `demand_site_entrance_reusing` | The plot a free lot's building stands on (`ZONE-21`, through `ZoningSystem::building_plot`). |
| `simulation/buildings/allocator/mod.rs` | `placed_building_asset`, read at load (`save/world.rs`) and by the day's cleanup (`lifecycle.rs`, `compatibility_expired`) | A saved building whose asset changed its lot is cleared (`BUILD-08`). |
| `simulation/buildings/allocator/lifecycle.rs`, `simulation/economy/demand/viability.rs` | `level_change_target`, `level_change_is_compatible` | A level change keeps the lot. |
| `simulation/buildings/walk_plan/manifest.rs` | `manifest_inputs` | The walk plan's lot. |
| `nodes/simulation_node/zoning_api.rs` | `explicit_building_build_cost`, `get_service_building_assets`, `get_industry_building_assets` | Build cost and the build menu. |

A placed building keeps its lot as `Building::width_cells` and `depth_cells` (saved); its site,
pad, hedge and ground read those, not the asset. The editor and the tools read the lot too:
`assets/authoring.rs` (`describe`, `yard_hedge_rows`), `authoring/corner.rs` (`set_street`),
`authoring/site_move.rs` (`move_site`), `authoring/export_issues.rs` (`first_part_off_lot`),
`authoring/model_draft/` (`part_position`, `stale_report`, `check_fit`),
`parking/validation/editor.rs` (`document_lot`), `nodes/asset_document/commands.rs`
(`edit_surface`, `bay_at_door`), `nodes/sim/asset_export.rs` (writes and checks the fields),
`walk_plan/document.rs` (`streets`), `vegetation_api/yard_preview.rs` (`plan`), `metrum-asset`
(`check`, `plan`, `set-lot`) and the street scenes of the tests and `metrum-game`
(`street_scene.rs` `kind_frame` and `kind_lot`, `game_cli/scene.rs` `lot_size`), which put an
asset on a lot of exactly its size.

### 5.2 As built: the need and the profiles from assets (`PARCEL-07` part 1)

Built 2026-12-06 on branch `parcel-07`, for review. Nothing the running game calls reads any of
it; no manifest field, save format or `SAVE_VERSION` changed, and `lot_width_cells` and
`lot_depth_cells` keep their meaning and every reader of section 5.1.

**The need** (`assets/asset/plot_need.rs`; `AssetEntry::plot_need`). A building asset's plot need
is its cell lot as it is today (the user, 2026-12-06), as a rectangle in whole millimetres seen
from its street:

- `width` along the street and `depth` back from the street line: `lot_width_cells` and
  `lot_depth_cells` times 10,000 mm for a frontage along asset Z (every shipped asset); for a
  frontage along asset X the lot's Z side runs along the street, as the game turns the lot when
  it places one (`building_local_xz_basis`).
- `origin`: where the asset's origin stands, `[along, back]` from the rectangle's left street
  corner seen from the street. The lot is centred on the origin, so it is the rectangle's centre
  (a whole cell is an even number of millimetres).
- `front`: the asset-local frontage axis, one of the four unit axes. `PlotNeed::place` puts any
  asset point in the rectangle's frame (along the street's right-hand axis `[f.z, -f.x]`, back
  from the street line), so a later round can stand the authored site in a parcel's building
  rectangle (`PARCEL-11`).
- The frontage is read as a cardinal axis by the rule of the game's street edge
  (`AssetManifest::street_edge`, the anchor tolerance): the one place a float is read. Everything
  after it is integer. An asset that is not a building, or whose frontage is not cardinal, has
  no need (`None`; the game has no lot edge facing such a street).
- The need is read from the manifest on each call, `O(1)`, never cached or saved, so it is the
  same on every load and in any order of registration (tested).

What the site actually uses is not measured in part 1: a tight need is `PARCEL-12`'s (above).

**Profiles from assets** (`simulation/parcels/land_use.rs`, `profiles_from_assets`). `LandUse`,
in the same file, is the one land-use type of the parcel system, the paint's included: the nine
land uses in this order, residential, commercial, industrial, each low, medium, high, with the
stable ids 1 to 9 the paint stores (the order section 2's tie-break by land-use id reads). Each
maps to a profile by the table above: houses (residential low and medium, strips), apartment
blocks (residential high), shops (commercial low), city centre (commercial medium and high) and
industry (all three industrial densities), the last four by box split. Apartment blocks and the city centre share their
placeholder values in force. A profile's assets are the zoned building assets of its land uses.
Its building rectangle is the smallest of their needs: smallest by area, then width, then depth,
then qualified id (this document did not say what "smallest" means for a rectangle; by area, a
parcel the rectangle fits holds at least that asset). A box split's grain is that need's area, as
"the grain of a land use is the need of its smallest building" says; the strips keep their widths,
depth and re-cut limit. A profile with no asset keeps its values in force. The function is pure,
in integers and `O(assets)`. It replaces nothing: `Profile::HOUSES` and the others keep their
values, and the kernel's recorded hashes still hold on them.

**The report on the shipped pack** (`metrum-asset plot-needs`, read only,
[agent tools](agent_tools.md)), run on 2026-12-06 on a copy of the manifests of the Kuopio pack
0.3.1 (33 `.toml` files, byte-identical to the player's; the copy was made by reading only, and
the profile's newest modification time was the same before and after). Every one of the 29 zoned
building assets faces `+Z`, so its need is its cell lot with the origin at the centre:

| Assets | Land use | Cell lot | Need, width x depth | Profile |
| --- | --- | --- | --- | --- |
| `house_1`, `house_2`, `house_3`, `house_4` and their `_level_2` (8) | residential low | 2 x 3 | 20 x 30 m | houses |
| `house_1`, `house_3`, `house_4`, each `_left` and `_right`, and their `_level_2` (12) | residential low | 2 x 2 | 20 x 20 m | houses |
| `rowhouse_1`, `rowhouse_2` | residential medium | 4 x 3 | 40 x 30 m | houses |
| `kiosk_1` | commercial low | 1 x 1 | 10 x 10 m | shops |
| `barber_1`, `hair_salon_1` | commercial low | 2 x 2 | 20 x 20 m | shops |
| `pharmacy_1` | commercial low | 3 x 4 | 30 x 40 m | shops |
| `grocery_store_1` | commercial low | 4 x 5 | 40 x 50 m | shops |
| `machinery_factory_1` | industrial low | 5 x 4 | 50 x 40 m | industry |
| `food_processing_factory_1` | industrial low | 6 x 4 | 60 x 40 m | industry |

(Asset ids without their `building.<zone>.` prefix.) No asset of residential high, commercial
medium or high, or industrial medium or high.

| Profile | From the assets: building rectangle, grain | Set by | In force |
| --- | --- | --- | --- |
| Houses (22 assets) | 20 x 20 m (strips: no grain of their own) | `house_1_left` | 14 x 18 m |
| Shops (5 assets) | 10 x 10 m, grain 100 m2 | `kiosk_1` | 23.35 x 32.5 m, grain 2,200 m2 |
| Industry (2 assets) | 50 x 40 m, grain 2,000 m2 | `machinery_factory_1` | 21.1 x 27.5 m, grain 2,000 m2 |
| Apartment blocks, city centre | placeholder | none | 24.71 x 15 m, grain 1,300 m2 |

The kiosk sets the shops' rectangle and grain: by the rule as written the shops' grain would be
100 m2, while "no parcel is cut again for a small building" above names the kiosk as a building
much smaller than its land use's grain. The two sentences disagree for the shipped shops; the
computed value is reported, not put in force, and the question is the user's.

**What the numbers say: the price list** (`simulation/parcels/price_list.rs`,
`the_shipped_assets_price_list`, an ignored record). Each block is cut by `split_block`, with the
profile's values in force and, for comparison, with the values computed from the assets; a free
parcel takes an asset when the asset's need fits it by the kernel checker's own test (`rect_fit`
at the frontage found by geometry, `rect_any` at a dead end). The row houses' 40 x 30 m lots are
also tried as joined plots of the houses' cut (`strip_sites`, [section 10.2](#102-strips)): every
valid group of two or three parcels, and the greatest set of groups that share no parcel and can
all be built. The 299 test blocks are cut as their recorded results were (the strips with the
guessed dead ends); the benchmark city's 630 blocks are made from nothing from its roads (round
B5's file of the 30,000-resident city), with no defect. Run fresh on 2026-12-06 in release
(`PARCEL07_PACK=$ARTIFACTS/packs/kuopio PARCEL_BLOCKS_CITY=$ARTIFACTS/city30k.roads $TEST_BINARY
--ignored --nocapture the_shipped_assets_price_list`, branch `parcel-07` at the commit that adds
it), 0.22 s. The counts in force equal the kernel's recorded ones (3,348, 1,216 and 1,468 on the
test blocks; 20,731, 9,194 and 10,640 in the city).

| Profile, values | Test blocks: free parcels | take an asset | City: free parcels | take an asset |
| --- | --- | --- | --- | --- |
| Houses in force, 14 x 18 m | 3,348 | residential low 2,308 (69 %); residential medium alone 9 | 20,731 | residential low 16,803 (81 %); residential medium alone 0 |
| Houses from the assets, 20 x 20 m | 2,591 | all; residential medium alone 16 | 20,009 | all; residential medium alone 5 |
| Shops in force, 23.35 x 32.5 m | 1,216 | all | 9,194 | all |
| Shops from the assets, 10 x 10 m, grain 100 m2 | 4,314 | all | 30,147 | all |
| Industry in force, 21.1 x 27.5 m | 1,468 | 170 (12 %) | 10,640 | 1,217 (11 %) |
| Industry from the assets, 50 x 40 m, grain 2,000 m2 | 471 | all | 3,813 | all |

| The row houses' 40 x 30 m lot on the houses' cut in force | Test blocks | City |
| --- | --- | --- |
| Valid joined plots of two or three parcels (they overlap) | 1,522 | 17,201 |
| Of them, built all at once (sharing no parcel) | 889 | 9,387 |
| On the cut from the assets (20 x 20 m): valid, built at once | 1,247, 761 | 17,826, 9,561 |

Read plainly, with the cell lots as the needs:

- **Houses.** With the rectangle in force, about a third of the house parcels of the test blocks
  and a fifth of the city's hold no shipped house: the smallest house lot, 20 x 20 m, is wider and
  deeper than 14 x 18 m. Cut with 20 x 20 m every parcel holds a house, with 23 % fewer parcels on
  the test blocks and 3.5 % fewer in the city. The row houses almost never fit one parcel; they
  live on joined plots, of which the houses' cut offers many (the mapping the user confirmed).
- **Shops.** Every shop parcel in force holds the barber's and the salon's 20 x 20 m lot. The
  rule "smallest need" lets the kiosk set 10 x 10 m and a grain of 100 m2, which gives shop land
  about three and a half times as many parcels; see the disagreement noted above.
- **Industry.** The factory lots, 50 x 40 and 60 x 40 m, fit only about one industry parcel in
  nine in force. Cut with 50 x 40 m every parcel holds the machinery factory, with a third of the
  parcels.

Nothing is decided here: these are the numbers the user decides the profiles in force from.

**Alone and joined: every shipped need placed** (`PARCEL-11` round 11a,
`the_shipped_assets_sites_alone_and_joined` in the same file, an ignored record). The list above
counts single parcels only. Here each distinct need of the shipped pack is placed by the pose
function of [section 18.1](#181-a-site-in-a-parcel) on the cut in force of its land use's
profile: on every free parcel at its frontage (a dead-end parcel at its cap), on every valid
joined plot (the strips' groups, section 10.2, at their own side; the box split's free nodes
above leaf height, section 10.1), and every pose found is checked (18.1, as built). "At once" is
a set of plots that share no parcel: for joined plots the strips' chosen groups and the box
split's lowest joined nodes (in a tree, nodes not one over the other share no land); for all
plots the parcels placed alone plus the joined plots of such a set that hold none of them (the
box split: its lowest free pieces, leaves included). The test blocks are cut as their recorded
results were; the benchmark city's 630 blocks are made from its roads and cut through
`split_road_block` (each block's parcels equal that entry's, asserted). Run fresh on 2026-12-06 in
release (`PARCEL07_PACK=$ARTIFACTS/packs/kuopio PARCEL_BLOCKS_CITY=$ARTIFACTS/city30k.roads
$TEST_BINARY --exact --ignored --nocapture
simulation::parcels::price_list::the_shipped_assets_sites_alone_and_joined`, branch
`parcel-11a` at the commit that adds it, the pack copy byte-identical to the player's), 0.32 s.
Every pose held (145,884 checked, none failed; every valid joined plot took its pose); the
greatest distances: a lot corner through the `f32` pose 1.40 mm outside its plot, the two
readings of a corner 0.28 mm apart, the integer origin 0.71 mm from the exact one.

| Need (assets) | Free parcels, test blocks / city | Alone | Joined plots, valid | Joined, at once | Plots at once, alone or joined |
| --- | --- | --- | --- | --- | --- |
| 20 x 20 m (houses `_left`, `_right`) | 3,348 / 20,753 | 2,249 / 16,820 | 235 / 984 | 187 / 816 | 2,424 / 17,545 |
| 20 x 30 m (houses) | 3,348 / 20,753 | 1,631 / 16,298 | 256 / 985 | 197 / 816 | 1,825 / 17,114 |
| 40 x 30 m (row houses) | 3,348 / 20,753 | 1 / 0 | 1,522 / 17,389 | 889 / 9,486 | 890 / 9,486 |
| 10 x 10 m (kiosk) | 1,216 / 9,316 | all | 943 / 8,689 | 435 / 3,702 | 1,216 / 9,316 |
| 20 x 20 m (barber, salon) | 1,216 / 9,316 | all | 943 / 8,689 | 435 / 3,702 | 1,216 / 9,316 |
| 30 x 40 m (pharmacy) | 1,216 / 9,316 | 754 / 5,955 | 897 / 8,372 | 412 / 3,462 | 807 / 6,348 |
| 40 x 50 m (grocery) | 1,216 / 9,316 | 303 / 2,672 | 781 / 7,521 | 354 / 2,904 | 497 / 3,837 |
| 50 x 40 m (machinery factory) | 1,468 / 10,764 | 170 / 1,242 | 945 / 8,628 | 412 / 3,312 | 489 / 3,767 |
| 60 x 40 m (food processing factory) | 1,468 / 10,764 | 78 / 428 | 857 / 7,583 | 385 / 2,948 | 421 / 3,115 |

Dead-end parcels (test blocks only; the benchmark city has no dead-end side): of 109, a 20 x 20 m
house stands at the cap of 2 and fits only away from the street on 59; 20 x 30 m: 1 and 21; the
row houses: 0 and 8. The single-parcel counts agree with the list above (houses 2,249 + 59 =
2,308, the row houses 1 + 8 = 9: the list took a dead-end parcel anywhere); the city's parcel
counts are today's blocks (round C1 changed large land since the list above was run).

Read plainly:

- **Industry.** One industry parcel in nine holds the machinery factory alone and one in 25 (city)
  to one in 19 (test blocks) the food processing factory. On joined nodes three times as many
  machinery factories (3,767 against 1,242 in the city) and seven times as many food processing
  factories (3,115 against 428) can stand at once.
- **Shops.** Kiosk, barber and salon fit every shop parcel. The pharmacy fits 62 to 64 % of them
  alone; joined nodes add few at once (6,348 against 5,955 in the city). The grocery fits 29 % of
  the city's shop parcels alone, and with joined nodes 3,837 can stand at once.
- **Row houses** stand only on joined plots, as before; the houses' own 20 m lots gain 4 % (city)
  to 8 % (test blocks) from joined plots where no single parcel holds them.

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
  at `h0 = 0`, and for edges of 5 m or more also at each `h >= 0` of the run's vertices. An edge
  search runs over the run's own extent too, in that edge's frame. A run edge on the line of the
  edge searched before it, running the same way, is passed over. A polygon that is frontage all
  round is one run from its first vertex and has no chord.
- **At a dead end.** Along each polygon edge of 1 m or more, at `h0 = 0`, over the polygon's
  extent. An edge on the line of the edge searched before it, running the same way, is passed
  over.
- A pass is exact. A fit with less than one frame unit of play can be missed.
- **Cost.** One search is `O(n log n)` for a polygon of `n` vertices. A run of `f` frontage edges
  takes at most `2f + 1` searches, plus `f` more per edge of 5 m or more. Products stay under
  `2^92`; `i128` holds everything.

**As built (`PARCEL-03`, `rect.rs`).** `rect_fit` is the test at the street and `rect_any` the
test at a dead end. Both return the rectangle found in the frame it was found in: the frame's
anchor and direction, and the rectangle's place and size in frame units; its centre is given as
an exact fraction (the point the paint is read at, [section 2](#2-what-the-player-does)). In one
search the centre is tested at the first free place of each gap between forbidden intervals;
all places of a gap are alike as soon as the rectangle is two frame units wide, which a width in
metres always is. Neither test allocates once its buffers have grown. The kernel's checker
([section 13](#13-tests)) tests every free parcel with them: at the frontage found by geometry,
or anywhere in the parcel at a dead end. The audit is in
[section 13.2](#132-as-built-parcel-03).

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
| dead end | a street side the block maker flags as going round a road end ([section 3.9](#39-street-sides-dead-ends-and-keys)); the split guesses none |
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
- **Dead ends.** The split reads them from the block: a street side flagged as a dead end
  ([section 3.9](#39-street-sides-dead-ends-and-keys)) goes round a road end. Its edges are
  street edges like any other and move in the skeleton; what differs is stated where it applies
  (steps 4, 6 and 10 below, and the building rectangle anywhere in the parcel). **The split never
  guesses a dead end from the outline's shape.**
  The research prototype had no roads and guessed, and its recorded results on the test blocks
  ([section 13.1](#131-as-built-parcel-02)) hold only with its two guesses applied to those
  blocks first. They are kept as a preparation of the test blocks, outside the split
  (`strips/dead_ends.rs`; only tests and the benchmark call it):
  - For each unbroken run of curb returns between two street edges, follow the directions of the
    street edge before, the run's edges (those with length) and the street edge after. The total
    turn is right by 150 degrees or more when the direction passes clockwise through the
    opposite of the first direction (counted exactly, each step under 180 degrees), or when it
    does not and the last direction lies right of the first with `dot < 0` and
    `4 dot^2 >= 3 |a|^2 |b|^2`. Such a run becomes street edges of a side of its own, flagged.
  - A street stub is flagged as it is: an unbroken run of street edges with one side label, not
    the whole outline, at most 1.5 x `W` long, where the outline turns right by at least 45
    degrees at both its first and last vertex (against the nearest edges with length).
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
   and neither is a bend edge (the wall between two legs of a bend). On a dead-end side the
   first exception does not hold: a wall between two of its edges more than 120 degrees apart is
   removed too.
5. **Outward corners.** At an outward corner whose two end edges are both live the outranking
   side *owns*. The wall between the two strips is followed from the corner to its far end; the
   foot of that point on the losing side's curb, as a length along it rounded to a whole
   millimetre once, is the cut point, but never further than the profile depth from the corner
   nor past frontage that gave up. If what is left of a losing side between its cuts is under
   `W`, the owners take all of it (two owners: half each; one owner: all of it, unless an edge of
   the side gave up, in which case the cut stays where it is). At the cut point the losing side's
   own side line is drawn (step 8), and the land on the corner's side of it joins the owner's
   strip; the wall to a face of an owner's street edge more than 120 degrees from the owner's
   edge at the corner stays. If that side line finds no rear, the side is not cut at this corner.
   If a wall already lies along it (within 1 mm), no line is added. Where the cut point is the
   end of the losing side's live frontage, the whole face joins the owner's strip without a
   line. At an inward corner nobody owns and nobody is cut; each row ends on the
   skeleton's bisector, and the curb returns' fan there has gone to the outranking side in
   step 4.
6. **Free frontage and pieces.** A side's frontage runs from its start or cut point to its end or
   cut point. Given-up edges and built parcels' curb intervals are cut out of it. Each free
   interval is cut at the side's boundaries inside it; if the interval ends at a built parcel,
   the half next to that end takes hashed widths from the built parcel's corner instead, and
   the middle of the gap between the two halves is added when the gap is at least
   `2 x (middle - spread)`. Each part is a *piece*; its width is its length along its side. Then:
   - every boundary strictly inside a run of bend edges with at most the greatest width of curb
     is dropped, so one piece takes the bend;
   - on each stretch with more than one piece, while a piece is under `W` it joins its narrower
     neighbour (the earlier on a tie), and a joined piece of `2 x (middle - spread)` or more is
     halved (at most 64 times per stretch);
   - a dead-end side takes neither of these two rules nor any hashed width: it has one boundary
     at half its length when it has twice the drive width of curb (10 m) or more.
7. **Built parcels' points.** Each vertex of a built parcel that lies within 1.5 mm of a wall
   becomes a point of that wall, at its own exact position.
8. **Side lines.** At every boundary between two pieces a side line is drawn from the curb point
   square to the curb (at an outline vertex: square to the chord between the vertex's two
   neighbours) to the first wall of its strip that faces it. The end becomes a point of that wall
   for both sides of the wall; an existing wall point within 1.5 mm is taken instead. A curb is a
   rear when the hit point is not within 2 mm of any piece's frontage on that curb's side. If the
   first wall is further than 1.5 x the profile depth (or is frontage of a piece), the line goes
   to the wall point of the strip nearest in direction, at least 1 m away, within 45 degrees and
   within reach, at which the face opens towards the curb point, if no wall stands between; else
   there is no side line there. Only walls of the line's own strip that face the curb point are
   looked at. Beside a built parcel the line starts at the built parcel's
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
    rear between the two side lines' ends lies beyond the straight line between those ends (none
    more than 0.5 mm short of it), by at least 50 mm somewhere and by at most 3 m, the parcel is
    cut along that straight line and the land beyond is unbuilt, provided the cut parcel still
    passes.
13. **Last resort.** For a group that still fails as a polygon, for the land's edge or against a
    built parcel: (a) at a strip end that is the end of its side (not a closed side) and has no
    side line, a side line square to the side's end edge is drawn there, unless a wall already
    lies along it, and the group is tested again; (b) if it has a straight side line at both
    ends, it is cut straight across between them at the greatest depth, in whole millimetres
    between `D + 3 mm` and the shorter side line less 3 mm, at which the polygon passes, found by
    bisection; the two new points must lie 2 mm clear of the ends of the stretch of side line
    they are put on. After this step every passing group is read again and tested once more.
14. **Re-cut of large parcels.** A passing parcel not at a dead end with area over the re-cut
    limit is handed to the box split ([section 8](#8-box-split)) as a block of its own: its
    frontage edges are the street; its key is `mix(block key ^ mix(mix(x) ^ y ^ 0xFA9))` from its
    smallest vertex; the greatest area is the re-cut limit; the rectangle and the box split's
    other tests are the same. The cut line is square to the chord of the piece's longest frontage
    run, at the middle of that run's extent, then at 3/8 and 5/8 after any refusal, then on the
    turned axis; every piece of that split is cut in the same way, a piece without such a run on
    its own rectangle. The snap of [section 8.3](#83-order-of-work) holds here too. If two or
    more pieces come back and each has `W` of frontage and the building rectangle against the
    block's own street edges, they replace the parcel; otherwise it stays.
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
  leave the land (if all four corners of its cell are right of the edge's line, the nearest
  lattice point is taken). Any other point is rounded to the nearest lattice point, halves away
  from zero. A point is rounded once, when first read, and every face uses that lattice point.
- The open-end angle enters as one written constant, the tangent of 45 degrees as the research
  prototype's platform computed it (`0.9999999999999999`, one unit in the last place under 1):
  a standing wall is put where the two edges run straight on or turn right, or turn left with a
  positive dot product of their directions and a cross product of at most that constant times
  the dot product.
- The faces are kept as a half-edge mesh from the start, linked at the events; no polygon is
  assembled from coordinates.
- The run fails, and the block gets no parcels, on an edge without length, a fold at an outline
  vertex, a broken loop, more than `60 n + 600` events or more than 64 folds in one settle.

### 7.5 Known remainders

On the prototype's 2,147 house blocks nine side lines find no rear (five meet their own strip's
frontage first, four have no wall within reach) and five slices fail as polygons where a wall
reaches the curb inside the frontage; those stay unbuilt. The inside of a V-shaped block comes
out as two large parcels. These are listed so that a port does not take them for its own faults.

The port reproduces them: on the prototype's house list it counts the same nine and five, and
on the 299 test blocks of the repository, like the prototype, no side line without a rear and
one slice that fails as a polygon (block `049_060_0127`). The remainders are reproduced, not
removed ([section 13.3](#133-as-built-parcel-04)).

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
   and all built parcels. A root is tested by tests 1 to 3 of
   [section 8.5](#85-tests-of-a-piece) (frontage, area, the building rectangle); a root that
   fails is left unbuilt.
2. **A piece** (recursive):
   1. If it holds exactly one built parcel and its outer ring is that parcel's polygon, nothing
      is free: stop.
   2. If it has no hole and its area is at most `Amax` (or it is 48 levels deep) it is a *leaf*,
      unless it is longer than 4 x its width: such a piece is cut again if a cut passes (48
      levels deep it is a leaf whatever its length). A piece with a hole is never a leaf by its
      area: it is cut like any other piece and goes to the hole step only when no cut passes.
   3. Fit its rectangle. For attempt 0 (the cut line across the long axis) and then attempt 1
      (the cut turned by 90 degrees):
      - compute the hashed place `tc`;
      - **snap:** among the vertices of the piece whose axis value lies strictly inside the
        extent and within the snap reach of the line, the nearest (ties: the smaller value) gives
        a first candidate line through that vertex; the hashed line is the second candidate;
      - **further places:** the lines at 4/8, 3/8 and 5/8 of the extent, in that order, are three
        more candidates, tried only as long as every refusal so far on this axis was for a sharp
        corner, length or thinness (tests 4 to 6 of section 8.5), because the cut could not be
        made, or because the cut ran through a built parcel; after a refusal by test 1, 2 or 3
        the further places of the axis are given up. The snapped and the hashed line are both
        always tried. A line equal to one already listed is not listed again;
      - for each candidate in turn: make the cut ([section 8.4](#84-the-cut-of-a-piece-along-a-line)).
        If it cannot be made, the candidate is refused. Else every piece of the cut is tested
        ([section 8.5](#85-tests-of-a-piece)), and the first failure refuses the candidate. Then
        every built parcel of the parent must share area with exactly one of the pieces; if one
        shares area with two pieces the cut runs through it, and the candidate is refused (so
        too if it shares area with none).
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
   accepted before it. A candidate that fails is dropped and counted. The frontage a parcel's
   record carries is the one the split counted by its tags
   ([section 13.1](#131-as-built-parcel-02)).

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
   exactly onto the one before it) is taken out; what is left of the two folded edges carries
   the longer edge's tag. A loop with fewer than three points or no area is dropped.
6. **Pieces.** A loop of positive area must be a simple polygon, else the cut cannot be made. A
   loop of negative area must hold no cut segment; it is an untouched hole and goes to the
   smallest positive loop that holds all its points, one of them strictly inside. Fewer than
   two positive loops: the cut cannot be made. A piece lies on the side of the first vertex of
   its loop that is not on the line. **Order of the pieces:** negative side first, then by the
   least other-axis value of the piece's cut end points.

**As built (`PARCEL-03`, `box_split/cut.rs`).** `cut_along_line` takes the rings of a piece with
their edge tags, the outline edges the tags stand for, a direction `u`, an axis and the axis
value of the line, and returns the pieces in order, each with its rings, its side and its cut
end points. Axis 0 measures `dot(u, x)` and axis 1 `cross(u, x)`, so with `u = (1, 0)` axis 0
is a line `x = c` and axis 1 a line `y = c`: this is what the block maker's hole cut calls
([section 3.6](#36-land-that-is-no-simple-polygon)). An edge whose tag names no outline edge (a
cut, a built parcel's edge, blocked frontage) has its crossing made on the edge itself. A cut
costs `O(n log n)` for `n` vertices plus the simple-polygon test of its pieces, `O(n^2)`.

### 8.5 Tests of a piece

In this order; the first failure refuses the cut that made the piece:

1. street frontage at least `F`;
2. area at least `W x D`;
3. the building rectangle fits at the piece's tagged street frontage
   ([section 6](#6-the-building-rectangle)); a piece that has no rectangle of its own
   ([section 8.2](#82-definitions): fewer than three hull points) fails here;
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
  This holds for the parcels of a block's own cut: a piece of the box split's tree, a parcel of
  the strips' cut with no built parcel. It does not hold for a parcel that was made in a region
  round built parcels (after an edit: [section 9.1](#91-strips), step 5, and the region step of
  [section 9.2](#92-box-split-the-tree-and-the-regions)). Once such a parcel is built, the
  region's free land is another shape and is cut afresh, and its other free parcels may change;
  no check fails. Measured with `PARCEL-05` ([section 13.4](#134-as-built-parcel-05)); what to
  do about it is open ([section 15](#15-open-questions)).
- After a road edit beside built parcels the free parcels of the block may change (measured:
  about half of them in the strips). This is accepted (decision of 2026-12-05): free parcels are
  previews until built.
- **A deep closed block under the box split** is given as its roots
  ([section 3.10](#310-deep-blocks-under-the-box-split)): a root's land is the reach or the
  built parcels' land, so a built parcel that lies partly or wholly outside the reach (built
  under the strips, or before a street was removed) is in its root whole and never moves. A
  built parcel within the reach changes no root. One in land that no street reaches is in no
  root and is kept as saved (round C2).

### 9.1 Strips

1. Cut the block with no built parcel (the whole of [section 7.3](#73-order-of-work), the
   re-cut included).
2. Every parcel that shares no area with a built parcel is kept byte for byte. If none shares
   any, stop: the result is the free cut.
3. A kept parcel is given up too when a lost neighbour would leave more than 2 mm and less than
   `W` of free frontage beside a built parcel's curb interval. In full: for a lost parcel with
   frontage `s0..s1` on its side, take the built parcels whose curb intervals on that side
   overlap `s0..s1`, and the least start `lo` and greatest end `hi` of those intervals. The kept
   parcel that ends at `s0` is given up when `2 mm < lo - s0 < W`; the kept parcel that starts at
   `s1` when `2 mm < s1 - hi < W`. A parcel's side is the side that starts at its anchor; one
   pass, so a parcel given up here gives up no further neighbour.
4. The free land is the block less the built and kept parcels (the region step of
   [section 9.2](#92-box-split-the-tree-and-the-regions), blocked frontage included, with the
   smaller of `W` and `D` as its reach).
5. Each region that shares area with a lost parcel is cut as a block of its own by
   [section 7.3](#73-order-of-work), with the block's key:
   - each edge keeps the kind of the outline edge it is a part of; a built or kept parcel's
     edge and a blocked stretch are land edges;
   - a side is one unbroken run of one street side of the block and carries that side's
     dead-end flag; its start and end keys are `mix(mix(x) ^ y)` of the run's first and last
     vertex (the region's smallest vertex for a side that is the whole region). So the widths in
     a region are hashed from where its frontage starts and ends, not from the block's sides;
   - the region's holes are its built parcels: their curb is cut out of the frontage, side lines
     run along their edges, their vertices become wall points, and no parcel may overlap them.
     They do not change the skeleton.

   A region that is no valid block gets no parcels.
6. The new parcels, sorted (by anchor, frontage start and polygon), must be inside the block,
   overlap no built, kept or earlier new parcel, and hold the building rectangle against the
   block's own street edges (anywhere in the parcel at a dead end).

The output is the kept parcels in the free cut's order, then the new parcels. A new parcel's
anchor and frontage interval are those of its region's side.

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
   is put into that ring edge (the nearest, if there are several). In the same way a built parcel's vertex within the rounding of
   another built parcel's edge, on that parcel's outer side, is put into that edge. This never
   changes a built parcel.
2. **Blocked frontage.** For every ring edge that is a street edge and every built parcel: the
   parcel's vertices within the edge's extent, on its inner side and within the blocked frontage
   reach of its line, are taken; if they span more than a point along the edge, the feet of the
   two outermost on the outline's own edge (exact fraction, rounded once) are put into the edge
   and the stretch between them is tagged *blocked*: it is no street frontage for anyone else.
   The band is measured against the ring edge. A vertex already within the lattice rounding of
   the outline's edge is its own foot. A part of the ring edge is blocked when it lies wholly
   inside the stretch.
   This keeps a free parcel from counting frontage along a sliver left in front of a built
   parcel.
3. **Edges.** The ring's edges and the built parcels' edges reversed (tag *built*) are directed
   edges with free land on their left. Every edge is cut at every vertex of any ring that lies
   exactly on it. An edge and its exact reverse cancel.
4. **Faces.** From every unused edge walk: at the head of an edge take the unused edge that
   leaves it first clockwise from the way back. Whenever the walk returns to a point already on
   its path, the stretch since that point is closed off as a loop of its own. Positive loops are
   regions (they must be simple, else they are left unbuilt); negative loops are holes and go to
   the smallest region that holds them (all their points, one of them strictly inside). A hole
   that is no simple ring takes every region that holds it out. If a walk does not close, the
   leaf gets no region.
5. Each region starts at its smallest vertex, gets its key and is a new root. The regions are
   taken in the order of their vertex lists; a hole starts at its smallest vertex, and the holes
   of a region are ordered the same way.

**The hole step.** A region with a hole (built parcels that touch nothing else) is cut along a
line through the hole: for each hole in turn, on the long axis and then the short axis of the
region's rectangle, at the middle of the hole's extent on that axis (rounded down); the first cut
that can be made is taken and each piece is a new root with the key of
[section 8.2](#82-definitions). If none can be made, or the region has no rectangle, it is left
unbuilt. The pieces are not tested as the pieces of an ordinary cut are; each is tested as a
root.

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
  rule, as a starting point: among the free pieces with at least 0.8 of the wanted area in which
  the wanted rectangle fits, the one of smallest area; ties by a hash of the node's key and the
  request, then node order. The final rule belongs to growth and the allocator (`PARCEL-08`).
  In full, as built:
  - A *request* is the wanted rectangle `W x D`, a wanted area `A` and a 64-bit key of the
    caller's (a building's or an arrival's). A request for a rectangle alone has `A = W x D`.
  - A *free piece* is a free node that is above leaf height or is a leaf that became a parcel.
    So one parcel is taken when one will do, and a joined plot only when none does. A leaf that
    the output's tests dropped is no piece.
  - The rectangle fits in a node by the test of [section 6](#6-the-building-rectangle), with
    the node's frontage found by geometry against the block's street edges, as for a parcel.
  - A node above leaf height must also pass the output's exact tests before it is taken: a
    simple polygon of positive area, inside the land, sharing area with no built parcel. A
    parcel passed them at the output; a piece higher up was only ever tested as a piece of a
    cut.
  - Large enough means `5 x (twice the piece's area) >= 8 x A`, in whole square millimetres.
  - Among the pieces left the smallest area wins. Equal areas are parted by
    `mix(node key ^ mix(request key))`, smallest first, then by node number.

**As built (`PARCEL-03`).** `box_split_tree` returns the parcels with the tree: one node per
piece, parents before their children, with the parent, the key, the polygon from its smallest
vertex, the leaf mark, the free mark, the height, and for a free leaf that became a parcel its
number in the output. A root has no parent: the block, a region of free land, a piece of a hole
cut. A leaf that went to the region step is listed and is not free; its regions follow as trees
of their own. `box_split` gives the same parcels without the tree. The second bullet is tested
as it stands ([section 13.2](#132-as-built-parcel-03)).

**As built (`PARCEL-05`, `joined.rs`, `joined/tree.rs`).** The tree read is the tree of the block
as it stands, built parcels included. In it a taken node is a leaf that is not free, every piece
over it is not free, and nothing lies under it. So "free, with no taken node under it or over
it" is the node's own free mark, and no state is kept between cuts. `free_pieces` lists the
pieces a rectangle may take and `joined_nodes` those of them above leaf height. `pick_node`
applies the rule and returns one node, a parcel or a joined plot; the caller builds its polygon
and cuts the block again. The rule itself is one function, `pick_plot`, over a list of areas and
keys; it serves the strips too ([section 10.2](#102-strips)) and is what `PARCEL-08` replaces.
Nothing here saves a plot or decides which building asks for what. Tests and records are in
[section 13.4](#134-as-built-parcel-05).

A piece of a region made round built parcels (after an edit,
[section 9.2](#92-box-split-the-tree-and-the-regions)) is in the tree as any other and may be
taken. The promise that every other parcel stays holds
for pieces of the block's own tree. Inside a region it does not, for a joined plot or for a
single parcel: once a parcel of a region is built, the region's free land is another shape and
is cut afresh ([section 9](#9-built-parcels); measured in
[section 13.4](#134-as-built-parcel-05)).

### 10.2 Strips

Two or three neighbouring parcels along one street may be joined, for buildings such as row
houses. A group must pass all of:

1. none of its parcels is at a dead end;
2. same street side: every parcel's side is the same, and each parcel begins exactly where the
   one before ends. A parcel's side is the side that starts at its anchor, and its place on it
   is its frontage interval, as the strips state them
   ([section 13.1](#131-as-built-parcel-02));
3. same leg: every frontage edge of each parcel on that side lies on one leg, and each parcel
   has such an edge (a corner parcel may join along its own side). A frontage edge is found by
   the geometry of [section 6](#6-the-building-rectangle); where an edge passes that test for
   more than one street edge, the first in outline order counts. The bend edges of a side
   ([section 7.2](#72-preparation)) count as one leg of their own: a parcel that fronts on a
   leg and on a bend edge is out, and a parcel that fronts on bend edges only joins nothing
   but another such parcel;
4. it is least: the wanted rectangle fits in no smaller part of the group. No parcel of it
   carries the rectangle alone with only its edges on that side and leg as frontage; and a
   group of three holds no pair that passes conditions 6 and 7, whatever that pair's frontage;
5. summed frontage at most the wanted width plus the profile's greatest width;
6. the union is one simple polygon: edges are cut at every vertex lying exactly on them, an edge
   and its exact reverse cancel, and the rest is one closed walk that visits no point twice,
   with positive area. It starts at its smallest vertex, and no vertex is dropped from it;
7. the wanted rectangle fits in the union with only the union's edges on that side and leg as
   frontage.

Parcels are not joined across two rows (street to street).

Two kinds of parcel have an anchor that is no side's start: a piece of a re-cut parcel
([section 7.3](#73-order-of-work), step 14) and a parcel made in a region round built parcels
([section 9.1](#91-strips)). They join nothing, unless that point happens to be the start of a
street side; then the parcel is read as any other, by condition 2.

Groups overlap: a parcel may be in several. Along one run of neighbours (one side and leg, each
beginning where the one before ends) the groups are listed by the parcel they end at, the pair
before the three. A greatest set of groups that share no parcel is found on the way: the group
that ends first, then the next that starts after it. Those can all be built at once.

**As built (`PARCEL-05`, `joined/sites.rs`, `joined/union.rs`).** `strip_sites` returns, for one
cut of a block and one wanted rectangle, every valid group with its union, that greatest set,
the parcels that carry the rectangle alone at their own side and leg, and the count of windows
that fail the frontage cap only. `union_of` is condition 6. Integers only. The legs come from
the strips' preparation. Built as one parcel, a group is kept by
[section 9.1](#91-strips) as any built parcel is: the parcels it was made of are the ones that
share area with it, and every other parcel stays.

**Which plot a building takes** on house land is the same rule as in
[section 10.1](#101-box-split) (`pick_strip_plot`, the one function `pick_plot` under it): among
the free parcels in which the wanted rectangle fits by section 6 (at a dead end: anywhere) and
every valid group, with at least 0.8 of the wanted area, the smallest area wins. The key that
parts equal areas is `mix(block key ^ mix(side key ^ mix(start ^ mix(end))))`, of the start key
of the parcel's side and the frontage interval of the parcel or group; where no side starts at
the anchor, the key of the anchor point stands in for the side's. The research had no such
rule for the strips; this one is a starting point, as the box split's is. Tests and records are
in [section 13.4](#134-as-built-parcel-05).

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

  **As built (`PARCEL-04`).** Floating point is used by the skeleton and by the lines drawn
  after it (side lines, corner cuts, flat rears, the last resort's two points): `strips/mesh.rs`,
  `skeleton.rs` and `rows.rs`. Beside the five operations they use only comparisons, negation,
  the constants written in the source and three named conversions, all in `mesh.rs`: integer to
  floating point (exact: every coordinate and length is far under `2^53`), and floating point to
  the nearest integer (halves away from zero) and to the floor, each made from the cast that cuts
  the fraction off and one exact comparison. Absolute value, the greater and the smaller of two
  numbers are comparisons too. The event queues order times by comparison. Rust does not
  contract a product and a sum into a fused multiply-add and does not reorder floating-point
  operations, at any optimisation level or target feature, so the compiled code performs exactly
  the written operations in the written order; the casts are defined by the language (cut off
  toward zero). The argument therefore rests on IEEE 754 for five operations and on nothing a
  platform's mathematics library supplies. Where the prototype called a library (`powi(2)`,
  `round`, `floor`, `abs`, `max`, `min`, `clamp`, and `tan` of 45 degrees once per block) the
  port has the equal exact operation or the written constant, and still gives the prototype's
  hashes on every test block. What was checked here and what is left open is in
  [section 13.3](#133-as-built-parcel-04).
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
| Strips | `R` | the start vertex of its street side (for a parcel made in a region round built parcels, [section 9.1](#91-strips): of the region's side) | where its frontage starts and ends, as lengths along that side | pieces of frontage it was joined from |
| Strips, at a dead end | `Y` | as above | as above | as above |
| Box split, and a piece of a re-cut strips parcel | `Q` | the polygon's first vertex (its smallest) | 0, and its street frontage as the split counted it: the summed rounded lengths of its edges tagged as parts of street edges, blocked stretches left out (for a piece of a re-cut: of its edges on the re-cut parcel's frontage edges) | 1 |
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
is a preparation of the test blocks for the strips ([section 13.3](#133-as-built-parcel-04)). All 299 blocks pass `Block::new` and have simple outlines.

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
The building rectangle joined it with `PARCEL-03`: per free parcel, at its frontage by geometry,
or anywhere in it at a dead end.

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
with no street. A deliberately broken split (item 4) needs a split: the box split's is in
[section 13.2](#132-as-built-parcel-03), the strips' in
[section 13.3](#133-as-built-parcel-04).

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

### 13.2 As built (`PARCEL-03`)

The building rectangle (`rect.rs`), the box split (`box_split.rs`, `box_split/`) and their tests.
Records are of 2026-12-05, branch `parcel-03`. Nothing in the game calls them.

**The prototype's results reproduced.** For the three box-split profiles every one of the 299
test blocks gives the parcel count and the geometry hash of `expected.txt`: 897 results, none
differing, and the three list hashes of [section 13.1](#131-as-built-parcel-02) (city 1,672
parcels `22bfc6e063e55eb7`, industry 1,468 `5939bb87f5105848`, shops 1,216 `8a8a307f6249be5f`).
Each result passes both checks, the rectangle included.

**Where the prototype and this document differed.** The port took the prototype's behaviour and
the wording above was corrected in the same change:

| Section | Was | Is (the prototype's behaviour) |
| --- | --- | --- |
| [6](#6-the-building-rectangle) | every run edge not parallel to the chord is searched | an edge on the line of the edge searched before it is passed over; an edge search uses the run's extent; a polygon that is frontage all round is one run without a chord |
| [8.3](#83-order-of-work), step 1 | a root is tested by section 8.5 | by its tests 1 to 3 only |
| 8.3, step 2 | the further places stop after any refusal but shape and "cannot be made" | a cut refused for running through a built parcel does not stop them either; equal lines are listed once; a piece with a hole is never a leaf by area; 48 levels deep a long piece is a leaf too |
| 8.3, step 2 | a built parcel on two pieces refuses the cut | so does a built parcel that shares area with no piece |
| [8.4](#84-the-cut-of-a-piece-along-a-line) | silent | the tag left by a spike; a hole goes to a loop that holds one of its points strictly; which side a piece is on |
| [8.5](#85-tests-of-a-piece) | silent | a piece without a rectangle of its own fails test 3 |
| [9.2](#92-box-split-the-tree-and-the-regions) | silent | the nearest edge takes a common point; how the blocked band and the feet are measured; a hole that is no simple ring; the order of regions and holes; the hole step's rounding and its untested pieces |
| [13.1](#131-as-built-parcel-02) | a box parcel's `s1` is its frontage by geometry | it is the frontage the split counted by its tags |

**Built parcels** ([section 13](#13-tests), 7). For every test block and box profile three cases
are made from the block's own free parcels:

- *kept:* a third of the parcels built (the generator's draw, one per parcel in output order),
  nothing else changed;
- *moved:* the same built parcels, and the first edit of the generator's stream that moves an
  outline vertex (by up to 2 m);
- *unstreeted:* the same, and the first edit that turns a street edge into no street.

After an edit the built parcels it cuts into are dropped, as the game refuses such an edit. That
is 2,643 cases: 881 per profile, since 16 blocks have no street edge to turn. The prototype cut
the same cases (each written out as one of its fixtures with the built parcels in it, by the
ignored test `write_the_built_cases_for_the_prototype`), with the commands of section 13.1 on
those fixtures and no other flag; its counts and hashes are stored in `expected_built.txt`, and
its own checker counted no fault.

| Profile | Cases | Free parcels | Built parcels carried |
| --- | --- | --- | --- |
| City centre, apartment blocks | 881 | 3,397 | 1,546 |
| Industry | 881 | 2,997 | 1,346 |
| Shops | 881 | 2,421 | 1,173 |

In all 2,643 cases the port gives the prototype's count and hash (the hash covers the free
parcels and then the built ones), the built parcels come out byte for byte, and both checks are
clean. In the 897 *kept* cases the 2,931 other parcels are the same polygons in the same order,
and nothing new appears.

**Built by the other method** ([section 13](#13-tests), 7, the half the box split can run). A
hashed third of the stored strips parcels of 40 blocks is built (149 parcels), and each block is
then cut by the box split with each of the three profiles, as when a block's majority paint
changes ([section 2](#a-block-with-more-than-one-land-use)): 120 cuts, 395 free parcels, both
checks clean. No strips parcel is a piece of the box split's tree, so all of them go through
the region step (253 regions). The other half, box parcels in a block cut by the strips, is
in [section 13.3](#133-as-built-parcel-04).

**The split tree** ([section 10.1](#101-box-split)). On every test block the tree's free leaves
with a parcel number are exactly the output's parcels (4,356 over the three profiles), parents
come before children, and heights are consistent. Joined plots: on every third test block
(shops) each free node one cut above two parcels was built in turn, 146 nodes on 73 blocks. Each
time the next split stops at that piece, every other parcel is the polygon it was, and both
checks are clean. Hand-made blocks cover a built parcel no cut made (the region step), a built
parcel that touches nothing (a hole the split's own cuts part) and a hole no cut can part (the
hole step).

**Generated blocks** ([section 13](#13-tests), 3). Each case is cut free; then a third of its
parcels is built, the generator's edit is applied, and it is cut again. Every cut goes through
the kernel's checker, the rectangle included, and through the separate check (the free parcels
against the land, each other and the built parcels). 750 cases run in the default suite. The
full sweep is an ignored test, 110,000 cases for each of the three profiles (seeds 311 to 313),
run once in a release build:

```bash
cd rust && cargo test --release --lib simulation::parcels::box_split::tests::generated_sweep_full -- --ignored
```

| Cases | Skipped by the generator | Cuts | Free parcels | Built parcels carried | Cuts with a fault: checker, separate check |
| --- | --- | --- | --- | --- | --- |
| 330,000 | 2,927 | 618,297 | 4,658,991 | 895,213 | **0, 0** |

In it 697,398 built parcels were pieces of the tree and ended their branches, 124,645 regions
were made round the others, 3,222 regions went to the hole step, and the final tests dropped 84
candidates. About 140 s on all cores.

The port was also set against the prototype on generated cases, which reach the region step and
the hole step far more often than the test blocks do: seed 71, cases 0 to 2,999 for each
profile, every cut written out as a prototype fixture (the ignored test
`write_generated_cases_for_the_prototype`) and hashed by the prototype with the commands of
section 13.1. 16,950 cuts, 128,966 free parcels: every count and hash equal, and no fault
counted by the prototype's checker. These are not stored; the commands repeat them.

**A deliberately broken build** ([section 13](#13-tests), 4). In a scratch copy the split ignored
its built parcels and skipped the final tests (inside the land, built parcels, earlier parcels,
frontage and rectangle). The same sweep then had a fault in 216,844 of its 618,297 cuts by the
kernel's checker, and in 216,844 by the separate check (79,079, 71,283 and 66,482 for the three
profiles, the same number by both checks in each). In the repository three tests spoil one
parcel of a real result: moved onto its neighbour (caught by both checks), pushed 3 m out of the
land (both checks), and cut down to a millimetre under the rectangle's depth with its frontage
whole (the checker alone: no area is at fault).

**The audit of the rectangle test** (`rect_audit.rs`). A reference in the same file answers the
same question with no code of `rect.rs`: its own frame, square root and list of the searches of
[section 6](#6-the-building-rectangle); and a search of its own, which tries the start of the
extent and the first whole place past the right end of every edge part in the band, and asks at
each whether any polygon edge passes through the open rectangle and whether its centre is
inside (counting crossings). Two generated families:

- *1 mm lattice:* polygons of 3 to 9 points with coordinates of 0 to 10 mm and rectangles of 2
  to 6 mm; here the reference also tries every whole place of every search. No edge reaches
  1 m, so the dead-end test answers "no" throughout this family.
- *400 mm lattice:* the same up to 8 m, a quarter of the vertices moved by up to 2 mm, rectangles
  of 0.8 to 4 m; edges under 1 m and of 5 m or more both occur.

Each simple polygon is judged with three rectangles, at the street and at a dead end. Every
rectangle the kernel returns is also tested in its own frame: the stated size to the frame unit,
and inside the polygon by the reference's test.

| Run | Polygons drawn, judged | Answers at the street: fits, does not | Answers at a dead end: fits, does not | Disagree | Returned rectangles not sound |
| --- | --- | --- | --- | --- | --- |
| Full (seeds 53, 54; ignored test) | 400,000, 303,507 | 327,442, 583,079 | 272,628, 637,893 | **0** | **0** |

12,000 cases run in the default suite. Every one of the 669 parcels of the stored prototype
outputs holds its profile's rectangle (at a dead end: anywhere), and the reference agrees on
them with the profile's rectangle and with rectangles 1.5, 2 and 3 times as large.

```bash
cd rust && cargo test --release --lib simulation::parcels::rect_audit::rectangle_audit_full -- --ignored
```

**Determinism** ([section 13](#13-tests), 6). For each box profile the 299 blocks are cut twice
one after another, on four threads (Rayon), on four threads in reverse order, and with every
outline rotated, reversed and relabelled in three ways: each block gives the hash of
`expected.txt` every time.

**Integers only** ([section 12](#12-determinism)). `rect.rs`, `box_split.rs` and the three files
under `box_split/` name no floating-point type and no floating-point literal (a search for
`f32` and `f64` finds nothing). The one floating-point operation they reach is the first guess
of `geom::isqrt`, which is corrected in integers.

**Cost and the benchmark.** A block of area `A` cut to pieces of at most `Amax` has about
`A / Amax` leaves and twice as many pieces. A piece of `n` vertices tries at most ten cut places;
one costs the cut (`O(n log n)`), the simple-polygon test of its pieces (`O(n^2)`), the building
rectangle (`O(f n log n)` for `f` frontage edges) and the thin test (`O(n)`). The output tests
each of `k` candidates against the outline of `N` vertices (`O(n N)`) and against the accepted
parcels whose boxes meet its own. The buffers of the cut, the rectangle and the shape tests are
kept for the whole block; the pieces themselves are new lists.

`rust/benches/parcel_split_benchmark.rs` cuts the 299 test blocks on one thread. A plain pass
prints the time per block, each block's time being the best of five runs of twenty repetitions,
as the prototype measured it; the block is in normal form before the clock starts. Criterion
then times one pass over all blocks. Recorded 2026-12-05 on the release bench build, pinned to
the performance cores, alone under the machine's timing lock:

```bash
cd rust && cargo bench --bench parcel_split_benchmark --no-run
taskset -c 0,2,4,6,8,10,12,14 $BENCH_BINARY --bench
```

| Profile | Median per block | 95th | Worst | Mean | Per parcel | All 299 blocks (Criterion) |
| --- | --- | --- | --- | --- | --- | --- |
| City centre, apartment blocks | 63.6 us | 937 us | 2.97 ms | 208 us | 37.2 us | 70.08 ms |
| Industry | 61.5 us | 1,036 us | 2.84 ms | 216 us | 44.0 us | 72.21 ms |
| Shops | 53.2 us | 1,007 us | 3.16 ms | 211 us | 51.9 us | 70.19 ms |

Recording the split tree too costs under 1 % (industry: 72.74 ms against 72.21 ms). The research
measured medians of 47 to 89 us and a worst under 5 ms on its own lists of city, industry and
shop blocks ([section 14](#14-evidence-from-the-research-prototype)). On these 299 blocks, in
the same session and with the same pinning, the prototype's own timing command gave a median of
68.9 us, a 95th of 932 us and a worst of 2.89 ms for the city profile, and 66.9 us, 1,004 us and
2.76 ms for industry (its clock also covers its reading of the block). So the port costs what
the prototype did. The median block is small; the mean is three times the median because the
test blocks include large house blocks. The worst block in all three profiles has 307 outline
vertices and gives six to nine parcels. By the bound its time is in the tests that are
quadratic in the vertex count (the simple-polygon test of each cut, the final test against the
outline); it was not profiled then ([section 13.5](#135-as-built-the-kernels-cost) has the
profile). A record, not a budget: nothing in the game calls the split.

**Run record** (2026-12-05 and 2026-12-06, on the final sources).

- `cargo test --lib simulation::parcels`, test profile: 75 tests pass and 5 are ignored (the
  three long sweeps and the two writers of cases for the prototype), 2.1 s.
- `cargo test --lib`, test profile, the whole library: 3,758 pass, none fail, 292 are ignored.
- `cargo test --release --lib simulation::parcels`: 75 pass, 1.6 s. In the same release build
  the generated sweep, the rectangle audit and the audit of the exact tests
  ([section 13.1](#131-as-built-parcel-02)) pass with the counts recorded in the code, 137 s
  together.
- `cargo clippy --all-targets`: no warning in a file of this round. The generator's two
  written-out constants (a full turn, and two over pi) got an `allow` for the lint that had
  stopped clippy on the test build since `PARCEL-02`; its stream is unchanged, as its
  fingerprint test shows.
- `cargo doc --no-deps`: no item without documentation.

### 13.3 As built (`PARCEL-04`)

The strips (`strips.rs`, `strips/`) and their tests. Records are of 2026-12-06, branch
`parcel-04`. Nothing in the game calls them.

| File | Holds |
| --- | --- |
| `strips.rs` | the entry points `strips` and `strips_with_stats`, built parcels ([section 9.1](#91-strips)), the re-cut of large parcels (7.3, step 14) |
| `strips/prep.rs` | the preparation in integers ([section 7.2](#72-preparation)): lengths along a side, hashed widths and boundaries, rank, legs, the curb intervals of built parcels |
| `strips/skeleton.rs` | the wavefront ([section 7.4](#74-the-skeleton-as-computed)) |
| `strips/mesh.rs` | the half-edge mesh every wall point lives in, and the only floating-point operations and conversions the strips use ([section 12](#12-determinism)) |
| `strips/rows.rs` | one cut of a block: steps 2 to 13 and 15 of [section 7.3](#73-order-of-work) |
| `strips/dead_ends.rs` | the prototype's two guesses of dead ends, as a preparation of the test blocks; the split does not call it |
| `box_split.rs`, `box_split/shape.rs` | the re-cut's cut frame along a piece's frontage (`recut`, `frontage_box`) |
| `parcels.rs` | `split_block`: a block cut by the method of its profile |

**The prototype's results reproduced.** For the houses every one of the 299 test blocks gives
the parcel count and the geometry hash of `expected.txt`: none differs, and the list hash is
equal (3,348 parcels, `440f3f8be3bdb5a2`). Each result passes both checks, the rectangle
included. The test blocks are prepared as the prototype cut them: its keys from coordinates
([section 13.1](#131-as-built-parcel-02)) and its guessed dead ends
([section 7.2](#72-preparation)), which flag a side on 50 of the 299 blocks. The prototype's own
counters on these blocks are equal too, block by block
(`$PROTOTYPE run --list $BLOCKS --v2 --least-depth 18000 --v9-strips --csv $ARTIFACTS/run.csv`):

| Count over the 299 blocks | Prototype and port |
| --- | --- |
| Skeletons that failed | 0 |
| Blocks grown twice (a shallow stretch gave up) | 20 |
| Failing groups that joined a neighbour | 152 |
| Parcels cut back to a flat rear | 259 |
| Groups the last resort made pass | 1 |
| Groups left unbuilt | 110 (the prototype: 28 for curb length, 79 for the rectangle, 2 for the land's edge, 1 as a polygon) |
| Passing parcels dropped at the output for overlapping an earlier one | 5 |
| Side lines without a rear | 0 |

Of the 3,348 parcels 109 are at a dead end, and 50 are pieces of 25 large parcels cut again.

**Beyond the test blocks.** The repository carries 299 of the prototype's 15,362 blocks. In a
scratch run outside the repository (2026-12-06) the port cut all 15,362 with the houses'
profile, prepared in the same way, and the prototype hashed the same list with the first
command of [section 13.1](#131-as-built-parcel-02): every block's count and hash are equal
(133,566 parcels, list hash `a9f5ba09acf58cc7`), and the prototype's checker counted no fault.
No skeleton failed. These blocks reach the rare branches the test blocks do not: 55 side lines
without a rear and 31 slices that fail as polygons. The built cases were widened in the same
way: the three cases of each of the prototype's 2,444 house blocks, 7,035 cases with 19,281
built parcels carried and 38,925 free parcels, every count and hash equal.

**Dead ends.** The split reads them from the block and guesses none. `Block` carries all a dead
end needs, unchanged: the edges round a road end are street edges of a side of their own with
`dead_end` set, which is how [section 3.9](#39-street-sides-dead-ends-and-keys) gives a road
end's cap. The prototype's first guess (a run of curb returns) makes exactly that of the run;
its second (a street stub) only sets the flag on a side that is there already. The stub has no
counterpart in section 3.9: in the game a short street side between two inward corners that is
no road end's cap stays an ordinary side. On the 50 test blocks with a guessed dead end the
parcels differ from those of the same block without the flag, and without the flag no test
block has a parcel at a dead end. A hand-made block with a flagged road end gives two parcels
with the drive width of frontage.

**Where the prototype and this document differed.** The port took the prototype's behaviour and
the wording above was corrected in the same change:

| Section | Was | Is (the prototype's behaviour) |
| --- | --- | --- |
| [7.1](#71-values), [7.2](#72-preparation) | dead ends are found from the outline's shape | the split reads a flag; the two guesses are a preparation of the test blocks, outside the split |
| [7.3](#73-order-of-work), step 4 | on a dead-end side every wall between its edges is removed | only the 120 degree exception falls away there; the wall between two legs stays |
| 7.3, step 5 | a losing side with under `W` left gives all of it to its owners | with one owner only when no edge of the side gave up; a cut whose side line finds no rear is undone; a cut along an existing wall adds nothing; a cut at the end of the live frontage takes the whole face |
| 7.3, step 6 | widths run from a built parcel's corner only when the corner is off the side's own boundaries | always, in the half of the stretch next to that corner; the narrow-piece rule runs at most 64 times; a dead-end side takes no hashed width and neither tidy rule |
| 7.3, step 8 | silent | the fallback's wall point is at least 1 m away and the face must open towards the curb point; frontage of a piece is no rear and sends the line to the fallback; only walls of the line's own strip that face the curb point count |
| 7.3, step 12 | every rear point lies beyond the straight line | 0.5 mm of slack |
| 7.3, step 13 | a square line at any strip end without one | only at the end of the side itself, never on a closed side, square to the side's end edge; the depth is at most the shorter side line less 3 mm; the new points stay 2 mm clear of the side line's ends |
| 7.3, step 14 | silent | every piece of the re-cut is cut in the same frame; the snap holds |
| [7.4](#74-the-skeleton-as-computed) | silent | the fallback of a held point; halves round away from zero; the open-end angle as one written constant |
| [9.1](#91-strips) | silent | step 3 in full; a region's kinds, sides, flags and keys (from coordinates); its holes as built parcels; the sort; the order of the output |
| [13.1](#131-as-built-parcel-02) | silent | the anchor of a parcel made in a region; the frontage of a piece of a re-cut |

One difference is the port's alone and changes no result: the prototype computed `tan` of 45
degrees through the platform's library on every block; the port has its value as a written
constant ([section 12](#12-determinism)).

**Built parcels** ([section 13](#13-tests), 7). For every test block the three cases of
[section 13.2](#132-as-built-parcel-03) are made from the block's own strips parcels: *kept*,
*moved* and *unstreeted*. That is 881 cases (16 blocks have no street edge to turn), with 3,251
built parcels carried and 6,652 free parcels. The prototype cut the same cases (written out by
the ignored test `write_the_built_cases_for_the_prototype` of `strips/tests.rs`, with the first
command of section 13.1 on those fixtures); its counts and hashes are stored in
`expected_built_strips.txt`, and its own checker counted no fault.

In all 881 cases the port gives the prototype's count and hash (the hash covers the free
parcels and then the built ones), the built parcels come out byte for byte, and both checks are
clean. Every parcel that section 9.1 keeps is byte for byte the parcel of the cut with no built
parcel, in the same order, and no kept parcel shares area with a built one. In the 299 *kept*
cases the 2,237 other parcels are the same polygons in the same order and nothing new appears.
Over all cases 3,807 parcels of the free cuts were given up (119 of them by step 3, sharing no
built land), 446 regions were cut again, and in the edited cases 3,801 parcels of the free cut
were kept.

**Built by the other method** ([section 13](#13-tests), 7). On every second test block (150
blocks) a hashed third of the box split's parcels is built, for each of the three box profiles,
and the block is then cut by the strips: 450 cuts, 664 built parcels, 3,298 free parcels, both
checks clean (2,412 parcels of the free cuts given up, 394 regions). The other way round a
hashed third of the strips' own parcels is built and the block is cut by each box profile: 450
cuts, 1,593 built parcels, 1,231 free parcels, both checks clean. The box split's own test on
the stored prototype parcels ([section 13.2](#132-as-built-parcel-03)) stands as it was.

**Generated blocks** ([section 13](#13-tests), 3). As for the box split: each case is cut free;
a third of its parcels is built, the generator's edit is applied, and it is cut again; every cut
goes through the kernel's checker, the rectangle included, and through the separate check. The
blocks are prepared as the prototype's were, so the few sides its guesses flag are cut as dead
ends. 500 cases run in the default suite. The full sweep is an ignored test, 100,000 cases for
each of the seeds 411 to 413, run once in a release build:

```bash
cd rust && cargo test --release --lib simulation::parcels::strips::tests::generated_sweep_full -- --ignored
```

| Cases | Skipped by the generator | Cuts | Free parcels | Built parcels carried | Cuts with a fault: checker, separate check |
| --- | --- | --- | --- | --- | --- |
| 300,000 | 2,777 | 573,875 | 9,065,561 | 1,759,971 | **0, 0** |

In it no skeleton failed; 2,046,960 parcels of free cuts were given up round built parcels and
167,489 regions were cut again; 40,959 passing parcels were dropped at the output (they overlap
an earlier parcel, or a new parcel of a region fails the block's own final tests); 23,300 large
parcels were cut again; 594 cuts had a flagged side and gave 67 parcels at a dead end. About
330 s on all cores.

The port was also set against the prototype on generated cases: seed 71, cases 0 to 2,999,
every cut written out as a prototype fixture (the ignored test
`write_generated_cases_for_the_prototype` of `strips/tests.rs`) and hashed by the prototype with
the first command of section 13.1. 5,751 cuts, 91,952 free parcels, 17,811 built parcels
carried: every count and hash equal, and no fault counted by the prototype's checker. These are
not stored; the commands repeat them.

**A deliberately broken build** ([section 13](#13-tests), 4). In a scratch copy the strips
ignored their built parcels (the free cut was returned as it was) and skipped the inside-the-land
test, the built-parcel test and the output's overlap test. The same sweep then had a fault in
251,508 of its 574,059 cuts by the kernel's checker and in 251,195 by the separate check (the
two differ where the shared or outside area is under the separate check's 1 mm2).

**Determinism** ([section 13](#13-tests), 6). The 299 blocks are cut twice one after another,
on four threads (Rayon), on four threads in reverse order, and with every outline rotated,
reversed and relabelled in three ways: each block gives the hash of `expected.txt` every time.

**Floating point as section 12 allows** (searched 2026-12-06). In `strips.rs` and the files
under `strips/`, a search for calls of `sin`, `cos`, `tan`, `atan`, `atan2`, `exp`, `ln`, `log`,
`powi`, `powf`, `mul_add`, `hypot`, `cbrt`, `abs`, `round`, `floor`, `ceil`, `trunc`, `fract`,
`max`, `min`, `clamp`, `signum`, `rem_euclid`, `to_radians`, `to_bits`, `from_bits`, `recip` and
`sqrt` finds one call on a floating-point value: `sqrt`, in `mesh.rs`, the length of a vector.
Every other hit is on an integer. `f32` does not occur. A cast between integer and floating
point occurs in three functions of `mesh.rs` and nowhere else. The prototype's calls outside the
set are listed in [section 12](#12-determinism) with what stands in their place.

**Platforms: open** ([section 13](#13-tests), 8). Not met yet: the release workflow's platforms
have not built this code. What is in place:

- The hashes are pinned in the default suite: the 299 block hashes and the list hash
  (`every_test_block_gives_the_prototypes_count_and_hash`) and the 881 built cases
  (`built_parcels_stay_and_every_built_case_gives_the_prototypes_result`). Any platform's test
  run executes them.
- The argument from the operations used ([section 12](#12-determinism)).
- A local check with other code generation: the module built alone at optimisation levels 0
  and 3, each for the x86-64 baseline and with `-C target-cpu=native` on a processor with AVX2
  and fused multiply-add: the same eleven strips tests pass in all four builds, the two above
  among them. The crate's own test build (level 1, `x86-64-v2`) is a fifth.

Left: the same tests on the release workflow's library builds
([`release.md`](release.md)): Linux and Windows (cross-built) for x86-64, and macOS for arm64
and x86-64. The arm64 build is the one that differs in kind: another processor, with fused
multiply-add in its base instruction set. Nothing could be pushed in this round, so the
workflow did not run. As it stands the workflow builds the library on each platform and runs no
library test, so a step must be added that runs the two pinned tests there (on the macOS runner
for both architectures; the Windows library is cross-built and would run under Wine, as the
smoke test does). Until that has run, the bar is open.

**The remainders of section 7.5.** On the 299 test blocks: no side line without a rear, and one
slice that fails as a polygon, on block `049_060_0127`; the prototype counts the same on the same
block. The nine and five of [section 7.5](#75-known-remainders) are the prototype's counts on its
house list (2,444 blocks, 2,147 of them with street land); in the scratch run above the port
counts nine and five on that list too, with its 19,669 parcels. Reproduced, not removed.

**Cost and the benchmark.** For an outline of `n` edges the skeleton has at most `60 n + 600`
events; a new node lists the lines it can reach and a new standing wall is offered to every live
node, so one growth is `O(n^2 log n)` at worst. (This paragraph first said "near `O(n log n)`
on real blocks, where few nodes are alive at once". That did not hold: every node made is set
against every edge line, so a growth is `O(n^2)` on any block;
[section 13.5](#135-as-built-the-kernels-cost) has the measurement.) The mesh then has
`H = O(n + events)` half-edges. A side line looks at
every half-edge of its strip, so the side lines of `k` pieces cost `O(k H)`. A group's test reads
its face and runs the exact tests: simple (`O(v^2)` for `v` vertices), the building rectangle
(`O(f v log v)` for `f` frontage edges) and inside the land (`O(v n)`); joining tries at most two
neighbours per failing group in each of four rounds. One block is therefore
`O(n^2 + k (H + v n + v^2))`. With built parcels the block is cut once free,
and each region that lost a parcel once more. The bounds are stated in the code
(`strips.rs`, `strips/skeleton.rs`, `strips/rows.rs`). The buffers of the rectangle, the
frontage flags and the curb chain are kept for a cut; the mesh, the side lines and each group's
polygon are new lists per block, as in the prototype. No index: a side line and the inside test
follow the block's size, which is what the worst block shows.

`rust/benches/parcel_split_benchmark.rs` now cuts the 299 test blocks by the strips too, prepared
as the prototype cut them (its keys and its guessed dead ends; 3,348 parcels). Recorded
2026-12-06 on the release bench build, pinned to the performance cores, alone under the
machine's timing lock, with the commands of [section 13.2](#132-as-built-parcel-03):

| Profile | Median per block | 95th | Worst | Mean | Per parcel | All 299 blocks (Criterion) |
| --- | --- | --- | --- | --- | --- | --- |
| Houses (strips) | 115.5 us | 2,326 us | 6.25 ms | 451 us | 40.2 us | 143.66 ms |
| City centre, apartment blocks | 63.9 us | 950 us | 3.00 ms | 211 us | 37.7 us | 70.56 ms |
| Industry | 62.1 us | 1,047 us | 2.88 ms | 219 us | 44.6 us | 72.87 ms |
| Shops | 53.4 us | 1,015 us | 3.20 ms | 213 us | 52.4 us | 70.91 ms |

The three box rows are within 1 % of their record of `PARCEL-03`: the re-cut's frame added
nothing to the box split's own path. For the strips the research measured a median of 128 us and
a worst of about 11 ms on its 2,147 house blocks
([section 14](#14-evidence-from-the-research-prototype)). On these 299 blocks, in the same
session and with the same pinning, the prototype's own timing command gave a median of 125.4 us,
a 95th of 2,311 us, a worst of 6.15 ms and a mean of 447 us (39.9 us per parcel). So the port
costs what the prototype did. The worst block for both is the same one: 338 outline vertices and
24 parcels. The mean is four times the median because a few large blocks carry the time. A
record, not a budget: nothing in the game calls the split.

**Run record** (2026-12-06, on the final sources).

- `cargo test --lib simulation::parcels`, test profile: 94 tests pass and 8 are ignored (the
  four long sweeps and the four writers of cases for the prototype), 3.2 s.
- `cargo test --lib`, test profile, the whole library: 3,777 pass, none fail, 295 are ignored.
- The full generated sweep, the broken build's sweep and the writers of cases were run in a
  release build of the module alone (it needs only the standard library and Rayon): the sweep
  with the counts recorded in the code, about 330 s.
- `cargo clippy --all-targets`: no warning in a file of this module, and none new elsewhere. The
  four the module had are cleared: the generator's three written-out constants keep the
  prototype's digits under an `allow` (its stream is unchanged, as its fingerprint test shows),
  and one remainder test is written with `is_multiple_of`.
- `cargo doc --no-deps`: no item without documentation.

### 13.4 As built (`PARCEL-05`)

Joined plots (`joined.rs`, `joined/`) and their tests. Records are of 2026-12-06, branch
`parcel-05`. Nothing in the game calls them.

| File | Holds |
| --- | --- |
| `joined.rs` | what a building asks of a plot (`PlotRequest`) and the picking rule, `pick_plot` |
| `joined/tree.rs` | box split ([section 10.1](#101-box-split)): the pieces of the tree a rectangle may take, the exact tests of a piece above leaf height, `pick_node` |
| `joined/sites.rs` | strips ([section 10.2](#102-strips)): the groups with their conditions, the greatest set that shares no parcel, the parcels in which a rectangle fits, the key of a parcel or group, `pick_strip_plot` |
| `joined/union.rs` | the exact union of polygons that share boundary (10.2, condition 6) |
| `strips.rs` | `legs`: the leg of each outline edge, from the strips' preparation |

**The prototype's results reproduced.** The wanted rectangles are the research's own: for the
strips its two row-house needs, 40 x 24 m and 45 x 24 m; for the box split the twelve of its
tree runs (21.1 x 27.5, 24.7 x 37.5, 48.45 x 55, 23.35 x 32.5, 33.3 x 32.5 and 24.71 x 15 m, the
profile rectangles of its rounds, then 10 x 10, 20 x 20, 30 x 40, 40 x 50, 50 x 40 and 60 x 40 m,
the lots of the shipped shop and industry assets). The prototype ran on the 299 test blocks
with the flags of [section 13.1](#131-as-built-parcel-02):

```bash
SPLIT_RECTS=40000:24000 $PROTOTYPE join9 --list $BLOCKS --v2 --least-depth 18000 --v9-strips --out $ARTIFACTS/sj_40000
SPLIT_RECTS=45000:24000 $PROTOTYPE join9 --list $BLOCKS --v2 --least-depth 18000 --v9-strips --out $ARTIFACTS/sj_45000
SPLIT_RECTS=40000:24000,45000:24000 $PROTOTYPE fit9 --list $BLOCKS --v2 --least-depth 18000 --v9-strips --csv $ARTIFACTS/fit9.csv
SPLIT_RECTS=21100:27500,24700:37500,48450:55000,23350:32500,33300:32500,24710:15000,10000:10000,20000:20000,30000:40000,40000:50000,50000:40000,60000:40000 \
  $PROTOTYPE tree --list $BLOCKS --profile-values 12,31000,6290,24710,53107,39000,15000 --v2 --v8-box --v7-area 1300 --out $ARTIFACTS/tree_city
```

and `tree` again with the industry and shop flags. `join9` writes a block's chosen groups only,
so these commands ran from a scratch copy of the prototype whose driver also writes every valid
group, the count over the cap and each parcel's frontage interval; no line of the kernel was
changed, and the printed sums are those below. A scratch tool turned the dumps into the two
stored files.

*Strips* (`expected_joined_strips.txt`). Per block and rectangle the port finds the prototype's
chosen groups, its valid groups, its single parcels, its count over the cap and, from `fit9`,
the parcels in which the rectangle fits by section 6: the five counts and one hash are equal on
every one of the 299 blocks, for both rectangles. The hashed text is: the word `chosen`, one
line `count|frontage|x,y;x,y;...;` per chosen group, the word `all`, the same for every valid
group (each list in the order of the groups' polygons, so the listing order plays no part),
then `single`, `capped` and `fit` with the parcel numbers or the count.

| Wanted rectangle | Blocks with a group | Chosen groups (of three parcels) | Every valid group | Over the cap | Parcels that carry it alone at their side and leg | Parcels in which it fits (section 6) |
| --- | --- | --- | --- | --- | --- | --- |
| 40 x 24 m | 250 | 1,086 (75) | 1,849 | 28 | 0 | 17 |
| 45 x 24 m | 247 | 917 (259) | 1,607 | 27 | 0 | 8 |

The chosen groups hold 67.6 % and 63.3 % of the parcels' frontage on these blocks (the
prototype's print). Of the 17 and 8 parcels that hold the rectangle by section 6, 10 and 7 are
at a dead end, where it may stand anywhere; none of them carries it alone at its own side and
leg.

*Box split* (`expected_joined_box.txt`). Per block and profile the port's tree is the
prototype's, piece by piece in the same order: parent, key, leaf mark, free mark, whether the
piece is a parcel, the polygon, and the answer of the building-rectangle test for each of the
twelve rectangles. The count of pieces and one hash of all of that are equal on every block for
the three profiles (897 trees), and so are the counts, per rectangle, of the free leaves that
are parcels and of the free pieces above leaf height in which it fits. The hashed text is one
line per piece, `parent|key|leaf|free|parcel|answers|x,y;x,y;...;`.

| Profile | Pieces | Free pieces above leaf height | Answers "fits" over the twelve rectangles: in parcels, in pieces above leaf height |
| --- | --- | --- | --- |
| City centre, apartment blocks | 3,051 | 1,379 | 10,141, 14,014 |
| Industry | 2,653 | 1,185 | 10,008, 12,686 |
| Shops | 2,159 | 943 | 9,475, 10,522 |

The output's exact tests ([section 10.1](#101-box-split)) refuse none of the 3,507 pieces above
leaf height on these blocks.

**Where the prototype and this document differed.** The port took the prototype's behaviour and
the wording of section 10 was corrected in the same change:

| Section | Was | Is (the prototype's behaviour) |
| --- | --- | --- |
| [10.1](#101-box-split) | the rule picks among "the free nodes" | among the free pieces: a free node above leaf height, or a leaf that became a parcel; one parcel is taken when one will do |
| 10.1 | silent | the rectangle in a node is tested with frontage by geometry; "0.8 of the wanted area" in whole numbers; the tie hash written out |
| [10.2](#102-strips), 2 | "same street side" | a parcel's side is the side starting at its anchor and its place its stated interval; so a piece of a re-cut and a parcel made in a region join only where their anchor is a side's start |
| 10.2, 3 | "a parcel at a bend is out" | the bend edges count as a leg of their own: out is a parcel that fronts on a leg and a bend edge; each parcel must have a frontage edge on its side; the first street edge in outline order counts for an edge |
| 10.2, 4 | "fits in no smaller part" | a parcel alone is tested at its own side and leg only; a pair inside three counts when it passes conditions 6 and 7, also over the cap |
| 10.2, 6 | silent | positive area; the start vertex; no vertex is dropped |
| 10.2 | silent | the order of the groups and the greatest set that shares no parcel |

Two things are the port's own, with no behaviour of the prototype behind them. The output's
exact tests on a piece above leaf height before it is taken (10.1): the prototype's test
script took any piece in which the rectangle fits. And the picking rule over the strips
(10.2): the research picked box-split pieces in a test script and never picked among the
strips' groups. Both are marked for review.

**Each condition alone** ([section 13](#13-tests); `joined/tests.rs`, `joined/union.rs`). For
the box split a hand-made block of 120 x 80 m: a piece is listed when it is free, above leaf
height and holds the rectangle, and is not listed when one of these fails alone (the leaf
height, a leaf the output dropped, a rectangle that fits only higher up, the free mark, a
corner pushed out of the land). With one parcel under a piece built, that piece and every piece
over it are no joined plots and all others stay; with the piece itself built, the tree stops
there and nothing under it is left. For the strips hand-made rows of parcels on a block with two
streets: two neighbours join; then one test per condition in which a group fails that condition
alone, beside the group that passes (a dead end; a start one millimetre off, an anchor that is
no side's start; a parcel round a cut-off corner, against the same polygons where the corner is
no street; three parcels with a pair that carries the rectangle, a parcel that carries it alone;
the cap to the millimetre and by the profile's value; a shared side line one millimetre apart,
two parcels that meet again at a point; a rectangle that would stand at the other street
only). The union on hand cases: a shared edge cut at a vertex of the neighbour, an edge and its
exact reverse cancelling, and six unions refused (apart, meeting at a point, a hole enclosed,
touching itself, a millimetre apart, the same part twice).

**Joined plots built** ([section 9](#9-built-parcels)).

*Box split.* On every test block and for each profile, every joined plot for the profile's own
rectangle is built in turn and the block cut again: 3,507 cuts.

| Profile | Blocks with a joined plot | Joined plots, each built in turn | Parcels outside them, summed over those cuts | Of them changed |
| --- | --- | --- | --- | --- |
| City centre, apartment blocks | 259 | 1,379 | 8,372 | **0** |
| Industry | 247 | 1,185 | 7,106 | **0** |
| Shops | 221 | 943 | 4,965 | **0** |

Each time every parcel outside the piece is the parcel it was, in the same order, and nothing
new appears; the tree meets the piece as a leaf that is not free with nothing under it, and no
region is made; both checks are clean.

*Strips.* The cases are the prototype's own test (`join9` builds the chosen groups of a block
all at once) and every valid group built alone: 3,953 cases with 5,459 built plots. The
prototype cut the same cases (written out by the ignored test
`write_the_joined_cases_for_the_prototype`, hashed with the first command of section 13.1); its
counts and hashes are stored in `expected_joined_built.txt`, and its checker counted no fault.
In all 3,953 cases the port gives the prototype's count and hash, the built plots come out
byte for byte, and both checks are clean.

| Wanted rectangle | Case | Cases | Plots built | Other parcels of the free cut | Of them unchanged: port | Prototype (`join9`) | New parcels |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 40 x 24 m | the chosen groups at once | 250 | 1,086 | 910 | 910 | 910 | 0 |
| 40 x 24 m | every valid group alone | 1,849 | 1,849 | 31,545 | 31,545 | equal cuts | 0 |
| 45 x 24 m | the chosen groups at once | 247 | 917 | 1,045 | 1,045 | 1,045 | 0 |
| 45 x 24 m | every valid group alone | 1,607 | 1,607 | 27,466 | 27,466 | equal cuts | 0 |

[Section 9.1](#91-strips) allows a neighbour to be given up beside a built parcel; on these
cases it gives up none, in the port as in the prototype: a group's parcels are exactly the
parcels that share area with it, and its curb interval is theirs.

**The picking rule** ([section 10.1](#101-box-split)). `pick_plot` alone: the 0.8 limit to the
square millimetre, the smallest piece wherever it stands in the list, equal areas by the hash
(each of three equal pieces is taken by some of 64 request keys, and the pick equals the hash
computed beside it), equal keys by order. Through a tree made by hand of two equal halves: both
halves are taken by some of 64 request keys and the joined plot by none; a rectangle too wide
for a half takes the joined plot whatever the key; a wanted area passes over pieces under 0.8
of it. On the 299 test blocks, three requests per block and profile (a rectangle of the twelve,
one to three times its area, a key, all hashed from the block's key) and three for the strips
(rectangles of 14 x 18 to 45 x 24 m): the picks, as node or parcel numbers and as polygons, are
the same when the blocks are taken one after another again, on four threads, on four threads in
reverse order, and with every outline rotated, reversed and relabelled in three ways.

**Generated blocks** ([section 13](#13-tests), 3). A generated block is cut; then twelve requests
arrive one after another (a rectangle of the lists above, one to three times its area, a hashed
key). Each plot picked is built and the block is cut again, until no free parcel is left or the
twelve are spent. Every cut goes through the kernel's checker with the built plots listed (two
built plots that share area count as a fault here) and through the separate check, built plots
included. 72 and 16 cases run in the default suite. The full sweep is an ignored test, 40,000
cases for each box profile (seeds 521 to 523) and 100,000 for the strips (seed 531), run once in
a release build:

```bash
cd rust && cargo test --release --lib simulation::parcels::joined::tests::generated_sweep_full -- --ignored
```

| Method | Cases | Skipped by the generator | Requests | Took one parcel | Took a joined plot | Found nothing | Cuts | Free parcels | Cuts with a fault: checker, separate check | Other parcels that changed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Box split, three profiles | 120,000 | 1,089 | 761,628 | 535,724 | 85,308 | 140,596 | 739,943 | 7,266,997 | **0, 0** | **0** |
| Strips | 100,000 | 871 | 948,209 | 339,731 | 295,542 | 312,936 | 734,402 | 15,305,811 | **0, 0** | **0** |

A wanted rectangle found a plot in 81.5 % of the box split's requests (city 75.3 %, industry
83.2 %, shops 88.0 %) and in 67.0 % of the strips'. Of the box split's joined plots 18,576 were
more than one cut above the leaves; of the strips' 26,303 joined three parcels. 83,357 and
32,377 cases ended with no free parcel left. After each of the 621,032 and 635,273 plots built,
every parcel outside the plot was still there, byte for byte. Over every tree of the box
split's sweep the output's exact tests were put to all 4,211,299 pieces above leaf height in
which the profile's own rectangle fits, and refused none. About 305 s (box split) and 500 s
(strips) on all cores.

**Pieces of a region.** Every case above starts from a block with nothing built off its cut,
so no region is made. To see what a region does, the generated cases of sections 13.2 and 13.3
were taken after their edit, where built parcels no longer fit the cut, and every free piece
was built in turn, alone (a scratch test on seed 71, not in the repository; box split with the
industry profile on cases 0 to 2,999, strips on cases 0 to 1,499):

| Method | Piece built | Cases | Of them: another free parcel changed | Check faults |
| --- | --- | --- | --- | --- |
| Box split | a piece of the block's own tree, parcel or joined plot | 20,901 | **0** | 0 |
| Box split | a parcel made in a region | 1,192 | 661 | 0 |
| Box split | a joined plot made in a region | 577 | 330 | 0 |
| Strips | a parcel of the cut with no built parcel | 16,402 | **0** | 0 |
| Strips | a parcel made in a region | 1,653 | 624 | 0 |

Regions were made in 496 of the box split's cuts and 616 of the strips'. So the promise of
[section 9](#9-built-parcels) holds for a block's own cut and not inside a region, where a
single parcel moves its neighbours as often as a joined plot does. This is the kernel's and
the prototype's behaviour, found here and changed by nothing in this round;
[open question 15](#15-open-questions) carries it. A piece of a region may therefore be taken
as any other piece ([section 10.1](#101-box-split)).

**Integers only** ([section 12](#12-determinism); searched 2026-12-06). `joined.rs`,
`joined/tree.rs`, `joined/sites.rs` and `joined/union.rs` name no floating-point type, hold no
floating-point literal and make no cast to one (a search for `f32`, `f64`, `as f`, a digit, a
point and a digit, `sqrt`, `powi`, `round(` and `floor(` finds only "0.8" in three comments).
They call the building rectangle and the exact tests, whose one floating-point operation is the
first guess of `geom::isqrt`. The 0.8 of the picking rule is the comparison `5 a >= 8 A`.

**Cost and the benchmark.** The bounds are stated in the code. The pieces of a tree
(`free_pieces`): one building-rectangle test per tree node, `O(t (n s + f n log n))` for `t`
nodes of `n` vertices near `s` street edges with `f` frontage edges, plus the output's exact
tests (`O(n^2 + n N)` against an outline of `N` vertices) on each piece above leaf height in
which the rectangle fits. `pick_node` runs those exact tests on the picked piece only. The
strips' sites (`strip_sites`): the legs once; per parcel its edges against the street edges and
one rectangle test; per window of two or three neighbours (at most two end at each parcel) one
union, `O(V log V + V^2)` for its `V` vertices, and the same two tests on it: for `k` parcels
`O(k (V s + f V log V + V^2))`. The union's and the rectangle's buffers are kept for a call;
each group found is one new polygon.

`rust/benches/parcel_split_benchmark.rs` now also finds the joined plots of the 299 test blocks,
each block cut before the clock starts. Recorded 2026-12-06 on the release bench build, pinned
to the performance cores, alone under the machine's timing lock, with the commands of
[section 13.2](#132-as-built-parcel-03); Criterion, one pass over all blocks:

| Measure | All 299 blocks | Mean per block | Beside the cut of the same blocks |
| --- | --- | --- | --- |
| Strips: the sites for 40 x 24 m (`strip_sites`; 1,849 groups from 3,348 parcels) | 43.84 ms | 147 us | 142.36 ms (0.31) |
| Box split, city: the pieces a 30 x 40 m building may take (`free_pieces`) | 62.90 ms | 210 us | 70.42 ms (0.89) |
| Box split, industry: the same | 60.18 ms | 201 us | 72.78 ms (0.83) |
| Box split, shops: the same | 52.45 ms | 175 us | 70.70 ms (0.74) |
| Box split, industry: one pick for 50 x 40 m (`pick_node`) | 31.67 ms | 106 us | 72.78 ms (0.44) |

The rows of the earlier records are within 1 % of [section 13.3](#133-as-built-parcel-04) in the
same run (houses 142.36 ms, city 70.42 ms, industry 72.78 ms, shops 70.70 ms; the tree
73.05 ms). Listing the pieces of a tree costs nearly as much as cutting the block: the
building-rectangle test is put to every piece, the whole block included, and the exact tests
to every piece above leaf height in which the rectangle fits. The pick measured costs about
half of the listing; the two differ in the rectangle, and in that a pick puts the exact tests
to the picked piece only. Neither was profiled then;
[section 13.5](#135-as-built-the-kernels-cost) has the shares. A caller that
asks many times of one tree would keep the answers per piece; that belongs to the allocator
(`PARCEL-08`). A record, not a budget: nothing in the game calls this.

**Run record** (2026-12-06, on the final sources).

- `cargo test --lib simulation::parcels`, test profile: 145 tests pass and 12 are ignored,
  5.6 s. The joined plots add 21 tests and 3 ignored ones (the two long sweeps and the writer of
  cases for the prototype); the others are the earlier rounds' and the block maker's.
- `cargo test --lib`, test profile, the whole library: 3,828 pass, none fail, 299 are ignored.
- Nothing else moved: the tests of sections 13.2 and 13.3 pass unchanged, so the four list
  hashes of the free cuts and every row of `expected_built.txt` and `expected_built_strips.txt`
  hold.
- The two full sweeps, the writer of cases and the scratch test of the regions were run in a
  release build of the module alone (it needs only the standard library and Rayon), the sweeps
  with the counts recorded in the code.
- `cargo clippy --all-targets`: no warning in a file of this module; the set of warnings is the
  one the branch started from.
- `cargo doc --no-deps`: no item without documentation.

### 13.5 As built: the kernel's cost

The cost and the allocations of the kernel (`geom`, `rect`, `box_split`, `strips`, `joined`),
measured and then cleaned by changes that keep every result. Records are of 2026-12-06, branch
`parcel-kernel-cost`. Nothing in the game calls the kernel, so the times are a record, not a
frame budget.

**No result changed.** After every change the default suite of the module passed, and with it
every pinned product: the 1,196 block results and four list hashes of `expected.txt`
(`every_test_block_gives_the_prototypes_count_and_hash`, one test for the box split and one for
the strips), the 2,643 and 881 rows of `expected_built.txt` and `expected_built_strips.txt`
(`built_parcels_stay_and_every_built_case_gives_the_prototypes_result`, one each), the 897
trees of `expected_joined_box.txt`, the 598 rows of `expected_joined_strips.txt` and the 3,953
rows of `expected_joined_built.txt` (the joined plots' tests), and the stored parcels of
`outputs.txt`. The generated sweeps were run once more at the end (the run record closes this
section).

**How it was measured.** `rust/benches/parcel_split_benchmark.rs` got the same cuts with a
third of each block's parcels built (the parcels whose `mix(block key ^ mix(number))` is a
multiple of three, from the block's own free cut; 1,148, 1,016, 837 and 2,316 free parcels are
left for city, industry, shops and houses) and two modes that leave Criterion out: `--per-block`
prints one line per block and row, and `--passes ROW N [BLOCK]` runs `N` passes of one row and
exits. An ignored test, `cost_record::cost_on_large_generated_blocks`, does the same on
generated blocks of 150 outline vertices or more (seed 71, cases 0 to 2,999: 439 blocks of 150
to 1,853 vertices, 406 at the mean), cut free and again with a third built and the generator's
edit applied.

```bash
cd rust && cargo bench --bench parcel_split_benchmark --no-run
taskset -c 0,2,4,6,8,10,12,14 $BENCH_BINARY --bench        # the times of this section
$BENCH_BINARY --per-block                                  # time against a block's size
heaptrack --record-only -o $ARTIFACTS/houses-1 $BENCH_BINARY --passes houses 1
heaptrack --record-only -o $ARTIFACTS/houses-6 $BENCH_BINARY --passes houses 6
heaptrack_print -f $ARTIFACTS/houses-6.zst                 # "calls to allocation functions"
perf record --call-graph lbr $BENCH_BINARY --passes houses 12
cargo test --release --lib simulation::parcels::cost_record -- --ignored --nocapture
```

Allocations of one pass are the difference of two `heaptrack` runs with different pass counts
(1 and 6; 1 and 3 on the generated blocks), divided by the difference of the counts: the
loading of the blocks, and for the built rows the cuts that make the built parcels, fall out.
The counts repeat exactly. The profiles, the allocation counts and the generated blocks' times
were taken on a release build of the module alone (it needs only the standard library and
Rayon, and builds in seconds); the allocation counts of two rows before and two after were
taken again on the game crate's benchmark executable and are the same numbers. The times of
the test blocks are from the game crate's benchmark executable.

**Where the time went, before any change** (`perf` with call graphs, share of one pass over the
299 test blocks; a guide, not a timing).

| Row | Exact tests of the output | Tests of every candidate | The method's own work | Allocator |
| --- | --- | --- | --- | --- |
| Box split, city | inside the land 21 %, overlap with accepted parcels 9 %, simple polygon 4 %, rectangle 3 %, frontage by geometry 2 % | simple polygon of each cut's pieces 20 %, rectangle 17 %, smallest rectangle 7 %, thin test 4 % | the cut 3 % | 1.5 % |
| Box split, its slowest block (307 vertices, 9 parcels) | inside 18 %, overlap 11 %, frontage 3 %, simple polygon 2 %, rectangle 2 % | simple polygon of each cut's pieces 32 %, rectangle 22 %, smallest rectangle 3 % | the cut 2 % | 0.7 % |
| Strips, houses | overlap at the output 9 % | inside the land 21 %, rectangle 5 %, simple polygon 3 %, frontage 2 % | skeleton 44 %, of it the lines each new node can reach 26 %; legs 6 % (square roots) | 5.3 % |
| Strips, their slowest block (338 vertices, 24 parcels) | overlap 5 % | inside 17 %, rectangle 10 %, simple polygon 3 % | skeleton 51 %, of it the lines of new nodes 39 %; legs 7 % | 2.6 % |
| Strips, a third built | overlap at the output 7 %, with built parcels 6 % | inside 15 %, rectangle 4 %, simple polygon 2 % | skeleton 32 % (lines 19 %); legs 9 %; region step 7 %; built parcels' curb intervals 4 % | 5.0 % |
| Strips, large generated blocks, a third built | overlap at the output 5 %, with built parcels 5 % | inside 25 %, simple polygon 2 % | skeleton 34 % (lines 20 %); built parcels' curb intervals 11 %; region step 6 % | 2.0 % |
| Strips' sites (`strip_sites`) | | rectangle 33 %, simple polygon 15 % | legs 19 % (square roots), union 12 %, the legs of a polygon's edges 9 % | 1.5 % |
| Pieces of a tree (`free_pieces`, industry) | | inside the land 41 %, rectangle 29 %, simple polygon 17 %, frontage by geometry 9 % | | 0.1 % |
| One pick (`pick_node`) | | rectangle 71 %, frontage by geometry 18 %, inside the land 6 % | | 0.1 % |

The generated row's profile holds the making of its sample too: the same cuts, on the smaller
blocks of the same cases.

So the kernel's time is in its exact tests and, for the strips, in the skeleton. Allocation
was 1 to 5 % of a cut's time. Three costs were repeated work and are gone: the legs took the
square root of the same edge lengths again and again (`prep::legs`); the built parcels' curb
intervals of a side were found again for every parcel given up (`keep_round_built`); the
root's smallest rectangle was found twice.

**What was changed.** Only these kinds: a list made in a loop is now a buffer kept by the cut;
a list that grew by doubling is made once at its length; a value computed again is computed
once; a copy of a polygon is a borrow.

- *Strips.* The rounded edge lengths are made once per cut and read by the sides and the legs.
  The skeleton keeps one buffer each for the loop being looked at, the lines a new node
  reaches (the node's own list is then made at its final length, or not at all when it
  reaches none) and a ridge's points; its node lists are made once for three nodes per outline
  edge and the mesh for three points and eight half-edges per edge (a growth on the test
  blocks makes 2.0 nodes per edge at the median and 2.6 at most, 2.0 points and 5.3
  half-edges, at most 2.4 and 7.7). A face is read into a buffer of the cut and the polygon
  returned is a copy at its length. With built parcels the curb intervals of a side are found
  once.
- *Box split.* The loops of a cut are walked in the cut's scratch and copied out at their
  length only when they are kept; the scratch is made once for the block's first cut. The
  root's rectangle goes with it into its first cut, so a piece always arrives with its
  rectangle and the branch for a piece without one is gone (it could not be reached).
- *Region step* (both methods). The directed edges are looked up in two sorted lists (by both
  ends, by start point) in place of an ordered map with a list per edge; among equal keys the
  order is the edges' own numbers, as it was. The base ring, the built parcels and, for the
  strips, the kept parcels are read where they stand.
- One `bounds` and one `boxes_apart` in `geom` stand for the five and four copies there were.

No rule, constant, order of work or tie-break moved, and no floating-point operation of the
skeleton was touched or reordered.

**Allocations on the 299 test blocks,** per block cut and per parcel (for the joined plots: per
block and per group or piece found), one pass over all blocks.

| Row | Parcels, groups or pieces per pass | Allocations per block: before | after | Per parcel: before | after |
| --- | --- | --- | --- | --- | --- |
| Houses (strips) | 3,348 | 1,150 | 439 | 102.7 | 39.2 |
| City centre, apartment blocks | 1,672 | 282 | 190 | 50.5 | 33.9 |
| Industry | 1,468 | 235 | 156 | 47.8 | 31.8 |
| Shops | 1,216 | 212 | 140 | 52.2 | 34.5 |
| Houses, a third built | 2,316 | 1,592 | 578 | 205.6 | 74.6 |
| City centre, a third built | 1,148 | 251 | 172 | 65.3 | 44.9 |
| Industry, a third built | 1,016 | 214 | 146 | 62.9 | 42.9 |
| Shops, a third built | 837 | 190 | 129 | 67.9 | 46.2 |
| Strips: the sites for 40 x 24 m (`strip_sites`) | 1,849 | 56 | 57 | 9.0 | 9.2 |
| Box split: the pieces a 30 x 40 m building may take (`free_pieces`), each profile | 1,799, 1,767, 1,651 | 0 | 0 | 0 | 0 |
| Box split, industry: one pick for 50 x 40 m (`pick_node`) | 218 | 0 | 0 | 0 | 0 |

Whole passes: 343,938 to 131,406 allocations for the houses, 476,090 to 172,721 with a third
built, 84,370 to 56,735 for the city profile. The strips' sites make one list more per block
(the edge lengths). In the profile before the cleaning the allocator took 5 % of a strips cut
and 1.5 % of a box cut, so the fewer allocations are a small part of the time gained; most of
it is the legs and, with built parcels, the curb intervals.

**Times on the 299 test blocks, before and after.** The game crate's release benchmark
executable, one session: control, branch, branch, control, each run alone under the machine's
timing lock and pinned to the performance cores. The control is the branch point's kernel with
this round's benchmark (so that the built rows have a control; its allocation counts are the
"before" column above). The branch is the kernel after the last change to its code; what came
after it is comments, the layout of one import, this document and a type name in the
benchmark. A cell is the mean of the two runs; each block's time is the best of five runs of
twenty repetitions.

| Row | Median, us: control | branch | 95th, us: control | branch | Worst, ms: control | branch | Mean, us: control | branch | Per parcel, us: control | branch | The control's two runs differ by at most |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| City centre, apartment blocks | 63.8 | 61.4 | 936.6 | 931.4 | 2.97 | 2.97 | 208.1 | 205.0 | 37.2 | 36.7 | 0.2 % |
| Industry | 61.8 | 59.4 | 1,033.7 | 1,032.6 | 2.84 | 2.84 | 216.2 | 213.8 | 44.0 | 43.5 | 0.2 % |
| Shops | 53.2 | 51.3 | 1,003.6 | 1,002.8 | 3.16 | 3.17 | 210.7 | 208.9 | 51.8 | 51.3 | 0.5 % |
| Houses (strips) | 113.0 | 92.5 | 2,346.6 | 2,033.1 | 6.19 | 5.65 | 446.4 | 393.0 | 39.8 | 35.1 | 0.3 % |
| City centre, a third built | 58.0 | 55.9 | 908.5 | 893.8 | 2.97 | 2.97 | 194.9 | 192.1 | 50.8 | 50.0 | 0.5 % |
| Industry, a third built | 53.2 | 51.8 | 970.3 | 960.0 | 2.85 | 2.84 | 199.9 | 197.3 | 58.8 | 58.0 | 0.2 % |
| Shops, a third built | 42.9 | 41.8 | 910.1 | 897.3 | 3.17 | 3.17 | 189.1 | 187.2 | 67.5 | 66.8 | 0.2 % |
| Houses, a third built | 190.7 | 160.8 | 3,112.5 | 2,595.1 | 7.58 | 6.58 | 632.9 | 527.0 | 81.7 | 68.0 | 1.0 % |

By the bar of this round (a row is slower when the branch's mean is above the control's by more
than the control's two runs differ): the median is faster on every row, by 3 to 4 % for the box
split and by 18 % and 16 % for the strips, free and built. The worst block is faster for the
strips (6.19 to 5.65 ms, and 7.58 to 6.58 ms with a third built) and level for the city and
industry profiles. **For the shops it is slower:** 3,164.4 to 3,173.1 us free (+0.27 %; the
control's two runs differ by 0.6 us, the branch's by 9.0 us) and 3,167.1 to 3,171.3 us with a
third built (+0.13 %; 1.9 and 3.3 us). It is the 307-vertex block in all three box profiles. On
it the branch runs 0.3 % fewer instructions per cut than the control (78.14 against 78.39
million, counted with `perf stat`) in the same number of cycles within 0.1 %, so no work was
added there; the row is recorded as slower all the same.

| All 299 blocks, one pass (Criterion) | Control, ms | Branch, ms | Change of the means |
| --- | --- | --- | --- |
| Box split, city | 69.81, 69.89 | 68.53, 68.65 | -1.8 % |
| Box split, industry | 71.89, 72.06 | 70.91, 70.85 | -1.5 % |
| Box split, shops | 69.97, 70.00 | 68.99, 69.03 | -1.4 % |
| Box split with its tree, industry | 72.31, 72.44 | 71.28, 71.20 | -1.6 % |
| Strips, houses | 142.02, 142.29 | 126.86, 126.60 | -10.9 % |
| Strips: the sites for 40 x 24 m | 43.75, 43.77 | 37.18, 37.16 | -15.1 % |
| Box split: the pieces for 30 x 40 m, city | 62.64, 62.50 | 62.76, 62.85 | +0.4 % |
| Box split: the pieces for 30 x 40 m, industry | 60.02, 60.03 | 60.19, 60.20 | +0.3 % |
| Box split: the pieces for 30 x 40 m, shops | 52.33, 52.15 | 52.40, 52.39 | +0.3 % |
| Box split, industry: one pick for 50 x 40 m | 31.82, 31.65 | 31.80, 31.80 | +0.2 % |

Two rows of the joined plots are slower beyond the control's spread, by 0.3 to 0.4 %: the
pieces of a tree for the city and industry profiles. Their code was not changed, apart from
`polygons_overlap` calling the shared box test; the shops' row and the pick are level. The
strips' sites gain 15 % from the legs.

**Large generated blocks, free and with a third built** (the sample above: at least 150 outline
vertices, 406 at the mean; the built rows hold the generator's edit too, so a block there is
cut free once and each region that lost a parcel once more). Release build of the module
alone, one thread, alone under the timing lock; a block's time is the best of three cuts.

| Row | Blocks | Built parcels | Free parcels | Allocations per block: before | after | Per parcel: before | after | Median per block: before | after | 95th: before | after | Worst: before | after | Mean: before | after |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Houses (strips) | 439 | 0 | 12,214 | 7,230 | 2,261 | 260 | 81 | 3.51 ms | 3.25 ms | 47.3 ms | 44.9 ms | 272.2 ms | 262.6 ms | 12.3 ms | 11.8 ms |
| Houses, a third built | 431 | 4,083 | 8,053 | 10,396 | 3,287 | 556 | 176 | 6.07 ms | 5.00 ms | 61.6 ms | 50.2 ms | 290.2 ms | 269.4 ms | 17.0 ms | 14.1 ms |
| City centre | 439 | 0 | 6,095 | 906 | 479 | 65 | 34 | 1.82 ms | 1.80 ms | 20.0 ms | 19.9 ms | 60.2 ms | 60.5 ms | 4.97 ms | 4.95 ms |
| City centre, a third built | 423 | 2,021 | 3,966 | 834 | 448 | 89 | 48 | 1.71 ms | 1.70 ms | 21.3 ms | 21.3 ms | 60.3 ms | 60.5 ms | 4.80 ms | 4.78 ms |
| Industry | 439 | 0 | 5,548 | 734 | 381 | 58 | 30 | 1.81 ms | 1.78 ms | 21.5 ms | 21.8 ms | 75.9 ms | 76.4 ms | 5.33 ms | 5.32 ms |
| Industry, a third built | 417 | 1,844 | 3,600 | 695 | 370 | 81 | 43 | 1.63 ms | 1.62 ms | 21.5 ms | 21.3 ms | 60.2 ms | 60.4 ms | 4.81 ms | 4.79 ms |
| Shops | 439 | 0 | 4,682 | 697 | 355 | 65 | 33 | 1.86 ms | 1.83 ms | 25.7 ms | 25.7 ms | 175.1 ms | 175.9 ms | 6.75 ms | 6.75 ms |
| Shops, a third built | 401 | 1,590 | 2,985 | 681 | 353 | 91 | 47 | 1.61 ms | 1.59 ms | 21.2 ms | 21.2 ms | 161.0 ms | 161.3 ms | 5.24 ms | 5.22 ms |

One run of each build. The control had been run once before in the session, not alone on the
machine, and its rows repeat within 1 % (the box split's worst blocks within 0.4 %). The
strips gain 5 % at the mean and 4 % on the worst block (1,826 vertices, 21 parcels); with a
third built 17 % at the mean and 7 % on the worst block, most of it the curb intervals found
once. A strips cut with a third built costs 1.20 times a free one at the mean (1.38 before):
what makes it slow on these blocks is their size, not the built parcels. The box split is
level at the median and the mean (0 to 1.6 % faster). Its worst blocks read 0.2 to 0.7 %
slower after: city 60.21 to 60.48 ms, industry 75.88 to 76.41 ms, shops 175.1 to 175.9 ms,
and 0.2 to 0.4 % with a third built. That is at the edge of what the control's two runs
differ by, and it is recorded as measured.

**Growth with a block's size, and the stated bounds.** On the generated blocks the parcel count
is nearly level (20 to 30 strips parcels, 8 to 15 box parcels a block) while the outline goes
from 150 to 1,850 vertices, so time against vertices shows the bounds. Before the cleaning, per
block, median of each size class:

| Outline vertices (mean) | 173 | 242 | 371 | 540 | 830 | 1,208 | 1,785 | Exponent of time in vertices |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Strips, free | 1.43 ms | 2.71 ms | 5.48 ms | 9.56 ms | 25.8 ms | 55.6 ms | 161 ms | 1.87 |
| Strips, a third built | 2.74 ms | 4.90 ms | 9.25 ms | 18.4 ms | 44.4 ms | 79.4 ms | 205 ms | 1.77 |
| Box split, city, free | 0.84 ms | 1.37 ms | 2.75 ms | 5.10 ms | 11.9 ms | 21.5 ms | 43.3 ms | 1.72 |
| Box split, shops, free | 0.83 ms | 1.34 ms | 2.83 ms | 5.98 ms | 12.9 ms | 26.6 ms | 62.5 ms | 1.85 |

Time per squared vertex is level: 33 to 50 ns for the strips, 14 to 28 ns for the box split.
On the 299 test blocks, where small blocks dominate, the exponents are 1.3 to 1.4.

| Bound as stated | Standing |
| --- | --- |
| Box split, `O((A / Amax) (n^2 + f n log n) + k n N)` ([section 13.2](#132-as-built-parcel-03)) | **Holds.** The pieces of the first cuts have nearly all `N` outline vertices, so the two quadratic terms carry a large block: the simple-polygon test of each candidate cut's pieces (20 % on the test blocks, 32 % on the slowest) and the inside test of the output (21 %, 18 %). |
| Skeleton, "near `O(n log n)` on real blocks, where few nodes are alive at once" ([section 13.3](#133-as-built-parcel-04), `strips/skeleton.rs`) | **Does not hold.** Every node made is set against every edge line (`fill_cands`), alive or not: a growth makes about two nodes per outline edge, so it is `O(n^2)` on any block. The skeleton is 44 % of a strips cut on the test blocks, 51 % on the slowest block and 44 % on the large generated ones; the lines of new nodes alone are 26 %, 39 % and 25 %. The wording is corrected in both places. |
| Strips, rows, `O(k (H + v n + v^2))` (`strips/rows.rs`) | **Holds** for a block with nothing built: the inside test, `O(v n)` per group, is 21 % on the test blocks and 29 % on the large ones. |
| Strips with built parcels, "the block is cut once free, and each region that lost a parcel once more" | **Incomplete.** On top of it: the built parcels' curb intervals, `O(b e)` per side for `b` built vertices and `e` edges of the side (they were found again for every parcel given up: 4 % of a built cut on the test blocks, 11 % on the large ones, now once per side); a built parcel's points on the walls, `O(b H)`; the region step over every built and kept parcel. Now stated in `strips.rs`. |
| Building rectangle, `O(f n log n)` in the summaries of the two methods | **Loose.** [Section 6](#6-the-building-rectangle) has the count: `2 f + 1` searches for a run of `f` edges, plus `f` more per edge of 5 m or more, so up to `O(f^2 n log n)` on a run of long edges. The rectangle is 17 to 22 % of a box cut and 71 % of a pick. |
| The cut of a piece, `O(n log n)` plus the simple-polygon test | **Holds;** the cut itself is 2 to 3 % of a box cut. |
| No allocation in the exact tests, the rectangle, the pieces of a tree and a pick | **Holds:** 0 allocations per pass for `free_pieces` and `pick_node`. |
| The region step, `O(b n)` and `O(E log E + E k)` (`box_split/regions.rs`) | Not contradicted; 7 % of a strips cut with a third built. |

Without a stated bound before this round, and stated now: `Mesh::find` (the chain of joins is
followed, never shortened), `weld_walls`, the two ray casts of a side line (`O(H)` each),
`tidy`, `cut_out`, `keep_round_built`, `recut_large`.

**Left as it is, for a later decision.** Costs that only another order of work or another
test could remove; none was touched. Shares are of the row named, before the cleaning.

1. *The simple-polygon test of every candidate cut* (box split: 20 % on the test blocks, 32 %
   on the slowest block). It tests all pairs of a piece's edges, though only the edges at the
   cut (the cut segments and the edges that end at a new point) can touch anything if the
   parent was simple. Testing those alone would be another test, and it would trust the
   outline, which no step tests for being simple.
2. *The same test once more at the output* (4 % of a box cut). Every candidate that came from
   a cut has passed it there; only a block that is one parcel, and a region, have not. Keeping
   the answer would save it, at the price of the output's tests no longer standing on their
   own.
3. *An early answer in `segments_touch`.* When both ends of one segment are strictly on one
   side of the other's line the answer is "no" and two of the four orientations need not be
   computed. This is exact: the segment then has no point on that line. Tried in a scratch
   copy: every pinned product is equal, the full audit of the exact tests passes, and a pass
   over the 299 blocks is 8 % shorter for each box profile (68.4 to 63.0 ms for the city), 7 %
   for the pieces of a tree, 5 % for the strips' sites and 1 % for the strips. It was not
   applied: it is none of the kinds of change this round was given. It was applied in the
   round after ("The early answer" at the end of this section).
4. *The skeleton's candidate lines* (26 % of a strips cut): `O(n^2)` as above. The first
   nodes, about half of all, are listed twice: when they are made and again when all exist.
   The first listing's answers are overwritten, but its entries stay in the event queue as
   stale ones, so dropping it (about a third of the 26 %) is a change of the order of work.
5. *Inside the land* (21 % of either method's cut): each parcel against the whole outline,
   four passes over it per parcel edge.
6. *The pieces of a tree* (`free_pieces`) cost as much as the cut because every piece is
   tested again for every question: inside the land 41 %, the rectangle 29 %, simple polygon
   17 %. Kept answers per piece belong to the allocator (`PARCEL-08`), as
   [section 13.4](#134-as-built-parcel-05) says.
7. *A box split's candidate cuts are made as lists and thrown away when the tests of a piece
   refuse them.* The cut returns its pieces as new rings (its signature, which the block maker
   calls too); a cut is tried at up to ten places per piece.

**Allocations still made inside a loop,** each with its reason. Per block of the test blocks,
after the cleaning.

| Site | Per block | Why it stays |
| --- | --- | --- |
| Box split: the pieces of each candidate cut (`cut_along_line`: per piece its points, tags, cut ends and ring list; per cut the list of pieces) | 148 of 190 | They are the cut's result, also for a candidate the tests then refuse (item 7 above). |
| Box split: a piece's list of its children's rectangles (`split_piece`), the built parcels dealt to the children (`deal_built`) | 7 and 5 | The first must outlive the recursion into the children; the second is one list per cut made. |
| Strips: a node's own list of the lines it reaches (`fill_cands`) | 101 of 439 | Kept for the node's life and read at later events; made once at its length. A standing wall offered later can make it grow. |
| Strips: per outline edge the list of its wavefront segments (`segs`) and the list of its curb half-edges (`curb`) | 61 and 56 | One short list per edge, kept for the growth and the cut; one flat list for all edges would be another structure. |
| Strips: each tested face's polygon, each group's list of pieces, each side line's list of half-edges, the join step's lists of neighbours | 18, and about 38 for all of `cut_rows`' own lists | The polygon and the lists are kept with the group or the side line; the join step's two lists are made per failing group (about one a block). |
| Strips: a ridge's order along its line (`finish_ridge`), a wall's lists (`weld_walls`) | 5 and 9 | Per ridge and per standing wall, each under 2 % of a cut's allocations. |
| Region step: the points to put into an edge and the blocked stretches (ordered maps per ring); its lists of edges and loops | 53 and 50 of 578 (strips, a third built) | Per edge that gets a point, and a few lists per call; the step runs once per cut, and it is 7 % of that cut's time. |

Made once per cut and not counted above: the wavefront's and the mesh's lists (43 a growth),
the preparation's lists (two per side and a few per block), the scratch of the cut, the
rectangle and the shape tests as they grow to the block's size.

**Dead code.** One branch: a piece without a smallest rectangle inside `split_piece`. The root
is refused before it gets there and a child arrives with the rectangle its test found, so the
branch and the `Option` round the rectangle are gone. Nothing else that the final behaviour
cannot reach was found; the compiler and clippy report no unused item in the module.
`box_split::shape` is public as a whole though only `axis_value` is read outside the box split
(by the cut's contract); it was left, since the cut's documentation links into it.

**Run record** (2026-12-06, on the final sources).

- Pinned products: the module's default suite after every change, the last time in the game
  crate's test profile: `cargo test --lib simulation::parcels`, 164 tests pass and 15 are
  ignored (the block maker's tests included), 4.9 s. `cargo test --lib`, the whole library:
  3,847 pass, none fail, 302 are ignored.
- The four ignored generated sweeps, once, in a release build of the module alone, with the
  counts recorded in the code (a sweep fails on any other count):
  `box_split::tests::generated_sweep_full` (618,297 cuts, 4,658,991 free parcels),
  `strips::tests::generated_sweep_full` (573,875 cuts, 9,065,561),
  `joined::tests::generated_sweep_full_box` (739,943 cuts, 7,266,997) and
  `joined::tests::generated_sweep_full_strips` (734,402 cuts, 15,305,811; no other parcel
  changed): 2,666,517 cuts, and in none of them a fault by the kernel's checker or by the
  separate check.
- `cargo clippy --all-targets`: the set of warnings is the branch point's (13, in other
  modules; none in this one). `cargo doc --no-deps`: no item without documentation.
- Tools: `heaptrack` 1.5 in record-only mode with `heaptrack_print`; `perf` with last-branch
  call graphs (`--call-graph lbr`), since its frame unwinding gave empty stacks on this
  executable.

**The early answer in `segments_touch`** (2026-12-06, branch `parcel-kernel-exit`; the one
change of that round, item 3 of the list above). `geom::segments_touch(a, b, c, d)` now answers
"no" as soon as `c` and `d` are strictly on one side of the line through `a` and `b`, before
the two orientations against the line through `c` and `d` are computed.

*Why no result changes.* `orient(a, b, p)` is an exact whole number, it changes evenly along a
straight line and it is zero at `a` and at `b`. When it has one strict sign at `c` and at `d`,
it has that sign at every point of the closed segment from `c` to `d`, also when `c == d`. So
neither `a` nor `b` is a point of that segment, and the function as it was answered "no" for
the same input: it found no proper crossing (the two signs are equal), no end of the second
segment on the first (neither sign is zero), and `on_segment(c, d, a)` and
`on_segment(c, d, b)` are true only for a point of the closed segment from `c` to `d` (on its
line and within its box, which is one point when `c == d`). A first segment of zero length
never takes the early answer: with `a == b` the value is zero for every `c` and `d`. An
input that does not take the early answer runs the code that ran before. The argument holds
for every input whose coordinate differences fit 64 bits; the module's stay under `2^22`
([section 11](#11-exact-geometry)).

*The test.* `tests::the_early_answer_of_segments_touch_changes_no_result` sets the function
against a copy without the early answer, kept in the test: on all 65,536 quadruples of a
lattice of four values each way (26,840 take the early answer, 27,792 touch), and on 20,000
generated quadruples of seed 61 in all eight ways to write the same two segments (160,000
calls: 42,112 take the early answer, 89,528 touch, 24,592 are two segments on one line,
61,880 have a segment of zero length). The generated second segment is free, on the first
one's line, from a point of the first, of zero length, beside a first of zero length, or one
millimetre off the line on one side or on both; half the cases are drawn at the size of a
whole block, and half are moved 1,000 km or `2^40` mm from the origin. It runs in 0.01 s.

*Pinned products and sweeps.* `cargo test --lib simulation::parcels`: 171 tests pass and 17
are ignored (the block maker's included), 5.0 s; among them the tests named at the head of
this section, so every pinned product is equal. `cargo test --lib`: 3,854 pass, none fail, 304
are ignored. In a release build of the module alone: `tests::audit_sweep_full` passes with its
recorded counts, and the four generated sweeps give the counts of the run record above
(618,297 cuts and 4,658,991 free parcels; 573,875 and 9,065,561; 739,943 and 7,266,997;
734,402 and 15,305,811, no other parcel changed), with no fault by the kernel's checker or by
the separate check. `cargo clippy --all-targets`: the branch point's set of 13 warnings.
`cargo doc --no-deps`: no item without documentation.

*Times on the 299 test blocks.* The method of this section, one session of six runs: first
control, control, branch, branch, control, first control. The control is the branch point's
executable (the cleaned kernel with the block maker merged in), the first control is the
cost round's control (its branch point's kernel), built in that round. A cell is the mean of
two runs.

| Row | Median, us: control | branch | 95th, us: control | branch | Worst, ms: control | branch | Mean, us: control | branch | Per parcel, us: control | branch | The control's two runs differ by at most |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| City centre, apartment blocks | 61.3 | 57.5 | 929.8 | 843.9 | 2.97 | 2.55 | 205.1 | 183.8 | 36.7 | 32.9 | 0.2 % |
| Industry | 59.3 | 55.9 | 1,031.1 | 889.8 | 2.85 | 2.46 | 213.9 | 192.8 | 43.6 | 39.3 | 0.5 % |
| Shops | 51.4 | 47.4 | 1,004.1 | 899.3 | 3.17 | 2.78 | 208.8 | 187.2 | 51.3 | 46.0 | 0.4 % |
| Houses (strips) | 93.0 | 92.0 | 2,018.0 | 2,009.3 | 5.60 | 5.54 | 390.4 | 384.5 | 34.9 | 34.4 | 0.1 % |
| City centre, a third built | 55.8 | 54.4 | 895.3 | 830.9 | 2.96 | 2.55 | 192.1 | 172.9 | 50.0 | 45.1 | 0.1 % |
| Industry, a third built | 51.5 | 48.7 | 957.3 | 885.3 | 2.84 | 2.46 | 197.2 | 178.4 | 58.0 | 52.6 | 0.2 % |
| Shops, a third built | 41.4 | 40.1 | 898.9 | 819.4 | 3.17 | 2.78 | 187.1 | 168.4 | 66.9 | 60.2 | 0.5 % |
| Houses, a third built | 160.0 | 158.4 | 2,582.4 | 2,514.6 | 6.54 | 6.44 | 524.0 | 516.1 | 67.7 | 66.7 | 0.2 % |

| All 299 blocks, one pass (Criterion) | First control, ms | Control, ms | Branch, ms | Branch against control | The control's two runs differ by | Branch against first control |
| --- | --- | --- | --- | --- | --- | --- |
| Box split, city | 69.80, 69.82 | 68.53, 68.64 | 62.45, 62.54 | -8.9 % | 0.16 % | -10.5 % |
| Box split, industry | 71.89, 71.95 | 70.88, 70.90 | 64.93, 64.88 | -8.4 % | 0.03 % | -9.7 % |
| Box split, shops | 69.93, 69.99 | 68.99, 69.09 | 62.83, 62.83 | -9.0 % | 0.14 % | -10.2 % |
| Box split with its tree, industry | 72.31, 72.35 | 71.27, 71.31 | 65.25, 65.26 | -8.5 % | 0.06 % | -9.8 % |
| Strips, houses | 142.09, 142.01 | 125.73, 125.71 | 123.88, 123.81 | -1.5 % | 0.02 % | -12.8 % |
| Strips: the sites for 40 x 24 m | 43.75, 43.72 | 37.25, 37.31 | 34.61, 34.67 | -7.1 % | 0.17 % | -20.8 % |
| Box split: the pieces for 30 x 40 m, city | 62.46, 62.51 | 63.06, 62.71 | 58.15, 58.19 | -7.5 % | 0.56 % | -6.9 % |
| Box split: the pieces for 30 x 40 m, industry | 59.92, 59.92 | 60.49, 60.06 | 55.77, 55.80 | -7.4 % | 0.70 % | -6.9 % |
| Box split: the pieces for 30 x 40 m, shops | 52.19, 52.19 | 52.61, 52.30 | 48.37, 48.38 | -7.8 % | 0.60 % | -7.3 % |
| Box split, industry: one pick for 50 x 40 m | 31.63, 31.65 | 32.34, 31.85 | 31.43, 31.46 | -2.0 % | 1.51 % | -0.6 % |

No cell is slower than the control; every cell is faster by more than the control's two runs
differ. A box cut is 6 to 8 % shorter at the median (3 to 6 % with a third built), 10 % at
the mean and 12 to 14 % on the worst block (the 307-vertex block: 2.97 to 2.55 ms for the
city profile, 3.17 to 2.78 ms for the shops); a strips cut 1 to 1.5 %. A pass over all blocks
gains a little more than the scratch copy read: 8.4 to 9.0 % for the box split (8 % there),
7.4 to 7.8 % for the pieces of a tree (7 %), 7.1 % for the strips' sites (5 %), 1.5 % for the
strips (1 %), 2.0 % for a pick. The gain is largest on large blocks, where the simple-polygon
test of every candidate cut carries the cost.

*The two rows the cost round read slower.* Against the first control the branch is now faster
on both: the shops' worst block by 12.1 % free (3,162.1 to 2,780.3 us) and 12.2 % with a
third built (3,166.3 to 2,781.1 us), the pieces of a tree by 6.9 % for the city and the
industry profile. The early answer covers the earlier reading and does not explain it: this
round's control, the same kernel without the early answer, still reads slower than the first
control on those rows. The shops' worst block: +0.28 % free (3,162.1 to 3,170.9 us; the first
control's two runs differ by 2.3 us and the control's by 10.5 us, so the 8.8 us are within the
control's own two runs, both of which are above both of the first control's) and +0.08 % with
a third built (3,166.3 to 3,168.9 us; 2.4 and 2.4 us). The pieces of a tree: +0.64 % city,
+0.59 % industry, +0.52 % shops, where the control's first run read high (its two runs differ
by 0.6 to 0.7 %); its second run alone is +0.35 %, +0.24 % and +0.21 %. One look with
`perf stat` (one performance core, 600 cuts of the block, 30 passes of the pieces): on the
shops' block
the control runs 0.32 % fewer instructions than the first control, 0.9 % fewer branches, 5 %
fewer mispredicted branches and 6 % fewer instruction-cache misses, in 0.14 % more cycles
free and the same cycles with a third built (runs repeat within 0.3 %); on the pieces of a
tree 0.05 % fewer instructions in 0.11 to 0.15 % more cycles. So the cleaned kernel does no
more work there: it runs fewer instructions at a slightly lower rate per cycle. The look ties
the few tenths of a percent to no routine of the kernel, and no code was changed for them. The
branch runs 13.3 % fewer instructions on the block in 12.2 % fewer cycles; the new test of
the two signs is mispredicted at times (3.4 % more mispredictions than the first control).
No call-graph profile was taken: no row of the branch is slower than either control.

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
| 1 | **A block painted with two land uses.** The split takes one profile per block. Paint edges are ragged at 2 m. | **Decided:** one cut per block by the land use with the most paint; each parcel takes the land use painted at its building rectangle's centre ([section 2](#a-block-with-more-than-one-land-use)). The test of built parcels across the two methods was run in `PARCEL-09` part 1: both checks clean on 90 blocks, built parcels byte for byte ([section 2](#as-built-parcel-09-part-1)). A division along rows is not planned. |
| 2 | **A road edit that would cut into a built parcel.** The split can only refuse. | **Decided:** as today when a road edit meets a building: the building goes, the parcel is released and the preview shows the count; explicit sites refuse the edit ([section 3](#3-from-roads-to-blocks); `PARCEL-10`). |
| 3 | **Deep land no street reaches** stays unbuilt until the player adds a street. Dead-end plots soften this. | In force. Rear plots reached by a drive strip are not planned. |
| 4 | **Blocks 40 to 55 m across** come out as two shallow rows where some real blocks have one row of through plots. | Left as it is; the stroke along one road side lets the player choose one row. |
| 5 | **Curb sampling step** on curves, and the cost it sets (finely sampled curbs cost several times more per parcel). | **Designed (`PARCEL-06` round B1, for the user's review):** no step of its own. The curb is the roadbed's outer chain, which the road's flattening (steps of at most 4 m, sag of at most 5 cm) and the junction layout (0.5 m and 10 degree samples) fix, thinned by 5 cm on the road side only ([section 3.3](#33-the-lattice-and-the-curb-as-sampled)): two vertices on a straight curb, about five on a curb return, one per 4 m on a curve. **The cost, measured in round B3 for the box split** ([section 3.15](#315-build-plan)): on the benchmark city (straight streets; 20 vertices a block at the median, 45 at most) 70 to 86 us a block and 4.5 to 4.8 us a parcel, by profile; on a town with bends, caps and round joins (75 vertices at the median, 181 at most) 265 to 271 us a block and 43.5 to 67.0 us a parcel, the slowest block 0.87 ms. Per outline vertex the two are close (3.3 and 4.5 us), so the cost follows the vertex count: a block on curved streets has about four times the vertices and costs about three times as much. Both checks are clean on every block of both. **The strips, measured in round B4** on the same blocks with no fault and no panic: 90 us a block and 2.7 us a parcel on the city, 567 us a block and 51.6 us a parcel on the town, the slowest block 2.1 ms; per outline vertex 4.8 and 7.0 us, about twice the box split on curves. Open inside it: whether either method's cost on curves needs the chords of [section 3.14](#314-decided-for-review-and-open). |
| 6 | **The order in which buildings ask for plots**, which decides how well joining mixes sizes. | **Decided:** today's growth order is kept. It is measured in `PARCEL-08` and changed only if joining then mixes plot sizes badly. **Measured in round G2** ([19.21](#1921-as-built-round-g2)) on the painted starter town over eight days: 50 lands queued, 49 built, one refused as gone; every house on one parcel (area 1.5 to 6.1 times its need, median about 2.3), row houses on one parcel where a block's majority cut it for industry (2, 2.5 and 3.0 times) or on a joined plot of two house parcels (1, 3.1 times), factories on one industry parcel (2, 1.5 to 1.7 times) or on joined plots of two or three (7, 1.0 to 2.2 times), the pharmacy on two shop parcels (1.3 times). Joining in today's order did not mix sizes badly there; the order is kept. A city-sized record waits for play at round X. |
| 7 | **The plot recipe:** how a building, its drive, parking and yard are laid out inside a parcel that is not a rectangle. | Direction decided: lots in metres first, generated plots later ([section 18](#18-the-plot-inside-a-parcel)). Untested (`PARCEL-11`, `PARCEL-13`). |
| 8 | **Which land uses exist.** Today there are nine profiles: residential, commercial and industrial, each at low, medium and high density, and density is read outside zoning (household cars, demand per use). | **Decided:** the nine stay as the paint values and as what other systems read; each maps to a method and a profile ([section 5](#5-profiles-and-what-a-building-needs)). Open inside it: the values of each profile, and the confirmation that residential medium shares the houses' cut (`PARCEL-07`). |
| 9 | **Buildings much smaller than a land use's grain** (a kiosk on shop land). Today a building keeps exactly its declared plot and a larger lot is trimmed (`ZONE-21`). Joining only goes up the split tree. | **Decided:** no parcel is cut again. The grain of a land use is its smallest building's need; a smaller building takes a whole parcel and the rest is its yard ([section 5](#5-profiles-and-what-a-building-needs)). |
| 10 | **Land kept empty.** Today a "Free" parcel reserves roadside land and grows nothing. | **Decided:** a paint value "keep empty" that zones nothing and is not overwritten by block fill ([section 2](#paint-that-zones-nothing); `PARCEL-09`). |
| 11 | **Paint under a road.** Today a road takes the paint it covers and road undo gives it back. | **Decided:** paint stays where it is and is inert under a road; no road edit writes paint and no undo restores it ([section 2](#2-what-the-player-does); `PARCEL-10`). |
| 12 | **Corner buildings.** Today corner assets (`corner_side`) grow only on a corner lot of exactly their size, and a corner building records its side street. | **Deferred.** No shipped asset declares `corner_side` (2026-12-05); three shop models are corner-shaped and are placed like any other asset. Any building may take a corner parcel. The test of a corner asset's need is designed when the first asset asks for it; a parcel already knows its second street, so nothing in the split has to change for it. |
| 13 | **Road-tool help for block depth.** Today "Snap to zoning grid" spaces parallel roads by whole cells. | **Decided:** the snap goes with the grid (`PARCEL-12`) and nothing replaces it inside the parcel project. A guide at two plot depths of a chosen land use, on the road tool's existing guide lines, is `PARCEL-15`, to be decided after play on real parcels. |
| 14 | **Parks, and land in no parcel.** A parcel is a building plot. | **Decided:** land of a painted block in no parcel is green by default and carries no state; a park is a paint value and a region defined by the paint, never a parcel, cosmetic for now ([section 2](#paint-that-zones-nothing)). Paths, furniture and an effect on the simulation: `PARCEL-14`. |
| 15 | **Free parcels of a region change when one of them is built.** After a road edit beside built parcels a method cuts the free land round them as regions ([section 9](#9-built-parcels)). A region's parcels are cut from the region's own shape, so building one of them makes another region and may move the others. Found by `PARCEL-05`; both methods and the research prototype behave so. | **Accepted (the user, 2026-12-06).** Free parcels are previews until built: whatever builds on parcels (`PARCEL-08`) reads a block's free parcels again after each building it places and keeps no list of them across a build. Measured on generated blocks ([section 13.4](#134-as-built-parcel-05)): another free parcel changed in about half of such cases with the box split and in more than a third with the strips; no check failed, and no built parcel ever moves. To be judged again in play once the old system is removed (`PARCEL-12`): if shifting outlines bother, a region's cut is kept once made (the kernel then tells the built parcels that define a region from those taken from its cut; about two to three rounds, both methods, no prototype to copy). So that this needs no new saved field, `PARCEL-08` saves the order in which a block's parcels were built. **Saved in round S1** ([19.22](#1922-as-built-round-s1)): `parcel_built` by id, the book's counter from 0, never reused, so ascending id is the order of building; with the release counts of `parcel_blocks`. Tested from a loaded game alone (`a_painted_town_saved_at_any_moment_continues_as_the_running_game`). |

---

## 16. Phases

`PARCEL-02` built the foundation, `PARCEL-03` the building rectangle and the box split,
`PARCEL-04` the strips and `PARCEL-05` the joined plots. The order below keeps every phase
before the last invisible to the player: cells and today's tools stay live until `PARCEL-12`.
How phases 6 to 11 enter the running game, in which rounds and lanes, is the wiring plan of
[section 19](#19-wiring-plan).

| Phase | Roadmap | Content |
| --- | --- | --- |
| 1 | `PARCEL-01` | This document and the inventory of what today's zoning does ([section 17](#17-what-the-old-system-does-and-where-it-goes)). Done 2026-12-05. |
| 2 | `PARCEL-02` | Exact geometry, both checks, the test blocks and the generated blocks. Built 2026-12-05 ([section 13.1](#131-as-built-parcel-02)). |
| 3 | `PARCEL-03` | The building rectangle and the box split, with built parcels and the split tree. Built 2026-12-05 ([section 13.2](#132-as-built-parcel-03)). |
| 4 | `PARCEL-04` | The strips, with the restricted floating point and the platform check. Built 2026-12-06 ([section 13.3](#133-as-built-parcel-04)); the platform check waits for the release workflow's builds. |
| 5 | `PARCEL-05` | Joined plots in both methods, and a first rule that picks one. Built 2026-12-06 ([section 13.4](#134-as-built-parcel-05)). |
| 6 | `PARCEL-06` | Blocks, street sides, keys and dead ends from the road graph; which road sides count as street (sidewalk rule, no-build flag, bridges, tunnels); curb sampling; block cache, invalidation and deferred work; the performance contract. Designed 2026-12-05 ([section 3](#3-from-roads-to-blocks)); built in rounds B2 to B6 ([section 3.15](#315-build-plan)). |
| 7 | `PARCEL-07` | Profiles; lots in metres: each asset states its need as its authored site's rectangle, the cell lots go, every shipped asset is re-trimmed; the asset editor's side of it. |
| 8 | `PARCEL-08` | Allocator and growth on parcels: identity and order of parcels as growth's keys and seeds; how a building finds a parcel or a joined plot; explicit sites, fields and extraction areas as built land; grace, removal and release; the save of built parcels. |
| 9 | `PARCEL-09` | The paint raster with the nine land uses, "keep empty" and "park"; the three gestures; the preview; a block with two land uses. Part 1, in Rust with tests only, built 2026-12-06 ([section 2](#as-built-parcel-09-part-1)); part 2 wires it (bridge, tool, drawing, save). |
| 10 | `PARCEL-10` | Road edits over built and painted land: a covered built parcel loses its building, paint is inert under a road. |
| 11 | `PARCEL-11` | An asset's authored site placed whole in a parcel (stage 1 of [section 18](#18-the-plot-inside-a-parcel)); ground under a plot; rendering of parcels and paint; green land in no parcel and the first planting of parks. |
| later | `PARCEL-13` | Generated plots: drive, parking, outbuildings and yard laid out per parcel by recipe (stages 2 to 4 of [section 18](#18-the-plot-inside-a-parcel)). Outside the parcel implementation; may follow `PARCEL-12`. |
| later | `PARCEL-14` | Parks beyond planting: paths and furniture by recipe, and an effect on the simulation when a system exists to read it. |
| later | `PARCEL-15` | A road-tool guide at two plot depths of a chosen land use, in place of "Snap to zoning grid". Decided after play on real parcels. |
| 12 | `PARCEL-12` | Removal of the old zoning: the parcel workflow, the road-generated cells, their tools, saves, tests and documents; new scenario, benchmark and frozen-stock cities and their recorded baselines. |

Round Z0 (2026-12-07) designed zoning by frontage for `PARCEL-09`: once the user accepts it, it
replaces the paint's gestures, built in rounds F1 to F5 ([section 20](#20-zoning-by-frontage)).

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
system, by the same or new means; "goes" means it is dropped on purpose. Where each row marked
`PARCEL-08` stands, with its test or the reason it is left: [19.24](#1924-as-built-round-g3); each
row marked `PARCEL-10`: [19.25](#1925-as-built-round-r1).

| What today's zoning does | Standing in the parcel system | Phase |
| --- | --- | --- |
| **Profiles:** nine built-in profiles (three zone types by three densities), `ZoneType`, `ZoneDensity`, palette colours, greyed "unstocked" profiles | Kept: the nine stay as land uses, palette values and what other systems read; each maps to a method and a profile ([section 5](#5-profiles-and-what-a-building-needs)). Stocked-profile greying is kept. | `PARCEL-07` |
| **Legality:** an asset is legal on a lot when the profile accepts its zone type, density and tags | Kept, plus "its need fits the parcel". | `PARCEL-07`, `PARCEL-08` |
| **Parcel tool:** single, run and both-sides placement of rectangles, gap and size settings, rezone drag | Goes. The stroke along a road side takes its place for zoning a street (built in Rust, [section 2](#as-built-parcel-09-part-1); not wired). | `PARCEL-09`, `PARCEL-12` |
| **"Free" parcels** that reserve land and grow nothing | Replaced by the paint value "keep empty" ([section 2](#paint-that-zones-nothing)); block fill leaves it as it is (built in Rust, not wired). | `PARCEL-09` |
| **Cell generation:** six rows of 10 m squares, shared lattices, curb frames saved per road, curve groups, ownership and support rules, seams | Goes entirely. Blocks and the split replace it. The six rows stay as the 60 m reach of large land ([section 3.5](#35-large-land)). | `PARCEL-06`, `PARCEL-12` |
| **Paint pins geometry:** painted and claimed cells keep lattice frames alive; a cache must equal what a load would generate (`ZONE-27` to `ZONE-29`) | Goes: paint is not an input of geometry. The contract that stays is "a save continues exactly as the running game": free parcels are a pure function of saved state, and the block store keeps no history ([section 3.11](#311-which-blocks-an-edit-touches)). | `PARCEL-06` |
| **Cell tool:** Cell, Marquee, Fill and Brush selectors; paint or erase; preview equals commit; cancel rules; gesture undo | Replaced by brush, block fill and the stroke along a road side on the ground raster. Preview equals commit, the cancel rules and gesture undo are kept. Part 1 built the gestures, preview equal to commit and gesture undo in Rust (`paint::PaintSession`); which events cancel is the bridge's, part 2. | `PARCEL-09` |
| **Lots from painted cells:** frontage runs, the exact cut, "lots never move", lot ids rising along a run | Replaced by the split. "Built parcels never move" is kept; an order of free parcels that growth can rely on is kept ([sections 7.3](#73-order-of-work) and [8.3](#83-order-of-work), output order). | `PARCEL-03` to `PARCEL-05`, `PARCEL-08` |
| **Lot sizes come from the installed assets;** the size list is saved; a pack change retires unsupported empty lots; occupied footprints never move | Kept in a new shape: plot needs come from the assets. `PARCEL-07` part 1 takes the cell lot as the need, in millimetres ([section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)); tight needs and the re-trim of the shipped assets come with `PARCEL-12` (the user, 2026-12-06). Free parcels are derived, so a pack change re-derives them and nothing is saved for it. Built parcels never move. | `PARCEL-07`, `PARCEL-12` |
| **An asset that changes its lot under the same id** takes saved buildings of the old lot through the missing-asset path, at load and in the day's cleanup (`BUILD-08`, `placed_building_asset`); a level change keeps the lot | Kept while the need is the cell lot. What a changed need does to a built parcel is decided with the save of built parcels. Found missing from this table by `PARCEL-07` part 1. | `PARCEL-08`, `PARCEL-12` |
| **A building keeps exactly its declared plot;** a larger lot is trimmed (`ZONE-21`) | Goes: a building takes a whole parcel or joined plot, and the land its site does not use is its yard ([section 5](#5-profiles-and-what-a-building-needs)). | `PARCEL-08`, `PARCEL-11` |
| **Released lots:** a lot whose building leaves returns to free paint and is cut again; a road edit's demolitions keep the lot for the edit to take | Kept: a built parcel whose building leaves stops being saved and its land is free land again. | `PARCEL-08`, `PARCEL-10` |
| **Parcel id as identity and seed:** asset and colour choice with `build_generation`, the home seed, workforce order, hiring owners, queued project keys, sort tie-breaks; storage order is saved; id 0 means placed by the player | Kept. Built parcels need an id with the same roles, `build_generation`, and a saved order; id 0 keeps its meaning. Free parcels need a stable key and order for growth's candidates. New ids and a new order change every city's growth and every recorded fingerprint. | `PARCEL-08` |
| **Corner lots and corner assets;** the side street of a corner building; walls that meet a road refuse an asset; hedges at a corner | Corner assets are deferred: none is shipped ([section 15](#15-open-questions), 12). Kept as behaviour: any building may take a corner parcel, walls that meet a road refuse an asset, hedges at a corner. | `PARCEL-08`, `PARCEL-11` |
| **Freight gates:** an asset is refused where its kerb cut reaches into a junction (`ZONE-19`, `ZONE-23`) | Kept; it is a test of the asset on the parcel, not of the split. | `PARCEL-08` |
| **Reservations between the two workflows** | Goes with the two workflows. | `PARCEL-12` |
| **Explicit sites, fields and extraction areas** block zoning, take zoned land when placed, and refuse roads; placed buildings need a sidewalk | Kept. In the split they are built land inside a block ([section 9](#9-built-parcels)), with id 0. | `PARCEL-08`, `PARCEL-10` |
| **Roads take zoned land:** every road edit removes the lots, buildings and paint it newly covers; plotted land refuses the edit; previews show the count | Kept for buildings and built parcels, and explicit sites still refuse the edit ([section 3](#3-from-roads-to-blocks)). Paint is not removed: it stays and is inert under the road ([section 2](#2-what-the-player-does)). | `PARCEL-10` |
| **Re-lay with inherited paint;** per-edit release scopes; road undo returns paint | Goes: paint stays on the ground and is never written by a road edit. | `PARCEL-10` |
| **Split, merge and reversal of a road keep lots and repair their road reference** (`ZONE-18` open) | Kept in a new shape: a built parcel is a polygon and needs no road reference to exist; its frontage is found from the block. Street-side keys survive splits, merges and a road drawn the other way: they are made of node ids alone ([section 3.9](#39-street-sides-dead-ends-and-keys)). | `PARCEL-06`, `PARCEL-10` |
| **Which road sides zone:** the sidewalk rule, the no-build flag and the road type's zoning flag, bridges and tunnels and their approaches, "land over a bore is free", `sidewalk_under_door` | Kept unchanged. They decide which outline edges are street edges. They are listed with their code in [section 3.8](#38-edge-kinds) and [section 3.7](#37-edges-that-are-not-roads); `sidewalk_under_door` stays a rule of road edits. | `PARCEL-06`, `PARCEL-10` |
| **Terrain:** zoning never changes terrain; the parcel tool refuses lots the site solver fails; cells read no terrain and a lot no design can build on stays empty without a message (`ZONE-25`) | Kept: the split reads no terrain and changes none; the site solver decides at growth. The refusal reason should be shown. | `PARCEL-08`, `PARCEL-11` |
| **Allocator and demand:** candidate discovery and its order, `resolve_slot` checks, claim and release, the occupancy log and revisions demand reads, three days of grace after an incompatible repaint, immediate removal causes, redevelopment reroll, level changes on the same lot, queued spawns that revalidate, memoised refusals | Kept as behaviour on new records. | `PARCEL-08` |
| **Save:** parcel records, cell frames, reserved cells, curve guides, road alignments, lot coverage, the pending lot queue, the lot size catalog; load validation and quarantine | Replaced: the paint raster and the built parcels with their ids, order and generations. Load validates built parcels against the roads and each other. Saves load only at the current version ([`simulation.md`](simulation.md), `SAVE-14`), so no migration is written. | `PARCEL-08`, `PARCEL-09`, `PARCEL-12` |
| **Ground mask:** cells, lots and the paint preview tint the ground, per 512 m chunk, as a 2 m index mask and exact rectangles; refresh rules; the 2 km ring; shown with several tools | Kept as a look, redrawn: the paint raster has the mask's own resolution; parcels are polygons, not rectangles. | `PARCEL-11` |
| **Demolition outlines** on hover | Kept, as polygons. | `PARCEL-10`, `PARCEL-11` |
| **Road tool:** "Snap to zoning grid"; the tool's own copy of the cell store; land per 512 m chunk for hovers | The snap and the copy go; a depth guide is a later row (`PARCEL-15`; [section 15](#15-open-questions), 13). Land for hovers is kept. | `PARCEL-10`, `PARCEL-12` |
| **Deferred lot plans:** a road commit's lot plan runs as a job and is adopted next frame or before any edit, save or growth; the pending queue is saved in service order | Kept as a requirement: growth must read the same parcels in a loaded game as in the running one. The block work after a road commit runs as a job of the same kind, and no queue is saved: blocks are made again from the roads ([section 3.11](#311-which-blocks-an-edit-touches)). | `PARCEL-06` |
| **Performance contracts** of the cell system: pinned ceilings, heap budgets, overlay budgets, "idle is free", products bitwise equal at 0, 10k and 30k background | Replaced by a contract of the same kind for blocks: cost follows the edited blocks, not the city; idle is free. The clauses and first ceilings are in [section 3.12](#312-performance-contract); round B5 measures them. | `PARCEL-06` |
| **Gesture rules that live in GDScript** (`CODE-34`) | Go; the new tool's decisions are made in Rust from the start: every texel a gesture writes is decided in `paint` (part 1). | `PARCEL-09` |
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

Sections 18.1 to 18.8 are the design of `PARCEL-11`, stage 1 below, written in round D11
(2026-12-06, for review). Round 11a built the pose of 18.1 (2026-12-06, for review: 18.1, as
built); the rest is **designed, not built**. Section 18.9
records the later stages from the research.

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

### 18.1 A site in a parcel

Designed in round D11; steps 1, 2, 3 and 5 built in round 11a (as built, at the end of this
section). The facts in sections 18.1 to 18.5 were read on 2026-12-06. Paths in
them leave out `rust/src/simulation/` (`rust/src/` for paths that begin with `nodes/` or
`assets/`; `godot/` is the repository's). A path that begins with `placement`, `site/`,
`lifecycle`, `entrance`, `yard` or `geometry` is under `buildings/allocator/`, one that begins
with `vegetation_api` under `nodes/simulation_node/`.

| Fact | Read from |
| --- | --- |
| A zoned building stands on its lot: centre = the lot's front centre + its inward normal x depth / 2, `facing_dir` = -normal. On a larger cell lot the lot is first trimmed to the asset's plot (`ZONE-21`). | `buildings/allocator/placement.rs` `resolve_slot_replacing`, `commit_resolved_slot`; `zoning/system/cell_lots/plot.rs` `building_plot` |
| Everything a site derives reads only the building's centre, `facing_dir`, `width_cells`, `depth_cells` and asset: the lot rectangle, the level pad (hull of parts, entrance landing and paving, kept 2 m inside the lot), surfaces, walls, Driveways, setback ramps, hedge rows, planting areas. | `buildings/allocator/site/derive.rs` `derive_building_site_client`, `required_flat_support_footprint_local`, `lot_support_inset_m`; `placement.rs` `placement_site_corners`, `placement_walls_meet_roads`, `placement_driveways`; `buildings/allocator/yard.rs` `queue_yard`, `yard_hedge_rows` |
| Asset axes go to the world by a turn, never a mirror: the frontage axis to `facing_dir`, asset +X to `(facing.z, -facing.x)` for a `+Z` frontage. | `buildings/allocator/entrance.rs` `building_local_xz_basis` |
| A zoned building's centre and facing are not saved: a load derives them from its cell lot, and an edit that moves a lot moves its building. Only an explicit building that lost its road saves its pose, as floats. | `buildings/allocator/lifecycle.rs` `recompute_derived_transforms`, `follow_parcel_geometries`; `save/world.rs`, `save/schema.rs` `building_detached_poses` |
| A rigid lot on a curve stands off its road by a verge, measured at the front's two ends and middle, read up to `MAX_FRONT_GAP_M` (4 m; farther reads 0); paving that reaches the lot line runs on across it and the front ramp reaches 0.5 m past it. `MAX_FRONT_GAP_M` is read only in these two files: no placement check reads the verge. | `buildings/allocator/geometry.rs` `lot_front_gaps`, `front_gap_at`; `buildings/allocator/site/ramp.rs` `ROAD_REACH_M` |
| Checks at placement: walls on a road; a freight or corner Driveway into a junction; each Driveway's road height; the support solve (Driveways, roads within 1:2, neighbours, tie-in rays); overlap with a standing level pad or a field. | `placement.rs` `prepare_site_support`, `placement_driveway_at_junction`, `resolve_site_support_connections`, `finalize_site_support`, `placement_overlaps_existing_flat_support` |

**The rule.**

1. **Which rectangle.** The asset's need fits a parcel when the kernel's test finds it there:
   `rect_fit(polygon, front, need.width, need.depth)` ([section 6](#6-the-building-rectangle)),
   `front` being the frontage the plot was picked with: for a strips group the union's edges on
   its side and leg ([section 10.2](#102-strips), condition 7), for every other parcel or plot
   frontage by geometry against the block's street edges. This is growth's legality test
   (`PARCEL-08`); placing reuses its result and searches nothing again. **The rectangle found is
   where the site stands** (section 6): the first place along the first frontage run that holds
   it, lowest height first. A dead-end parcel is tested the same way at its frontage on the cap;
   `rect_any` places nothing, because an authored site's drive must reach the street.
2. **The pose.** Let the rectangle's frame direction be `u` (integers), `û = u / |u|` and
   `n = left(û)` the direction into the land. **The need's `along` axis runs against the
   frame's `t`:** the block outline is counter-clockwise with the land left of its street
   edges, and `building_local_xz_basis` sends a `+Z`-fronted asset's +X to
   `(facing.z, -facing.x)`. On a street along +x with the land at +z the facing is -z, so asset
   +X goes to -x, against `t`: the need's corner at `along = 0` lies at the rectangle's
   high-`t` end. Mapping `along` onto `t` mirrors every site. The need's centre
   goes to the rectangle's centre `C` (`FoundRect::centre`, an exact fraction in the block's
   frame); with the block's origin `O` (`RoadBlock::origin`) the asset's origin stands at
   `X = O + C + (W / 2 - p) û + (q - D / 2) n`, `[p, q]` the need's `origin`, `W x D` its size.
   For every cell lot `p = W / 2` and `q = D / 2`, so `X = O + C`. `facing_dir = -n`.
3. **The one conversion to floats.** `X` (millimetres, from the fraction) and `n` are made `f64`
   metres and then `f32` once, in one function, for `Building::center_x`, `center_y` and
   `facing_dir`. Everything before it is integer: the rectangle, its frame, the need. The checks
   against roads stay today's float checks.
4. **The whole parcel is the building's.** No trim, no `ZONE-21` plot. `width_cells` and
   `depth_cells` stay the asset's lot, which equals the need until `PARCEL-12` makes needs tight
   (then they must carry the need in millimetres; `PARCEL-12`'s). `cell_x` and `cell_y` are 0.
   The parcel's land outside the rectangle is its yard ([18.4](#184-the-yard-and-land-in-no-parcel)).
5. **Saved.** `PARCEL-08` saves with each built parcel the rectangle that placed its building:
   the anchor, the direction, `along` and `across`, six integers in the block's frame, and the
   block origin. A load makes the pose again by steps 2 and 3, bit for bit. A road edit never
   moves it; a redevelopment places the new asset by step 1 again.

| Case | What the rule gives |
| --- | --- |
| Straight frontage | The rectangle's front on the curb (`h = 0`), at the first place from the run's start. |
| Curved frontage | The front on the run's chord at the lowest vertex height that fits, or on one run edge's line; the curb bends away from it by a verge, measured and paved across as today. The verge check below. |
| Dead-end parcel | Placed as any parcel at its frontage on the cap; where the need fits only away from the street, the asset does not take the parcel. Measured in round 11a: a cap is about a drive wide (5 to 27 m on the test blocks' stubs), so of 109 dead-end parcels a 20 x 20 m house stands at the cap of 2 and fits only further in on 59 ([section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1)). |
| Corner parcel | The first frontage run that holds the need: a strips parcel's polygon begins with its own curb, so it faces its own street; a box-split parcel faces the first run after its smallest vertex. `side_road` stays none (no corner asset is shipped, [section 15](#15-open-questions), 12). |
| Joined plot of two or three parcels | One polygon (a box-split node or a strips union), placed by the same rule with the frontage it was picked with. |
| Parcel much larger than the need | The rectangle at its first place; the rest is yard. Where the building should stand in the slack is question 5 of [18.8](#188-risks-measurements-and-questions). |

**What holds afterwards and how it is checked.**

- **The site is inside the parcel.** The rectangle is inside the parcel (exact); the need is
  inside the rectangle (`Wn >= W |u|`, centred); the site is inside its lot (the manifest's
  validation within 1 mm, `assets/asset/validation.rs` `AssetManifest::validate`; a model within
  1 cm, `assets/authoring/export_issues.rs` `first_part_off_lot`). Tested on every shipped
  asset: its lot corners, anchors and surfaces through the `f32` pose lie in the parcel within
  2 mm by the exact test, and the pose read through `PlotNeed::place` equals the pose read
  through `building_local_xz_basis` within 1 mm for every anchor (a `_left` house catches a
  mirror).
- **No overlap with a neighbour's site.** Parcels never overlap (both checks), so neither do
  their rectangles; `placement_overlaps_existing_flat_support` stays as the net.
- **A side with a sidewalk.** A frontage edge is a street edge, a walked side
  ([section 3.8](#38-edge-kinds)); the road the building is attached to
  ([18.2](#182-entrances-exits-and-the-street)) must also take buildings on that side
  (`network/graph/data.rs` `RegionGraph::takes_buildings`).
- **The drive on the street within the parcel's frontage (new check).** The rectangle lies within
  its run's extent, so every Driveway is in front of the parcel's frontage. Each Driveway's point
  on the front line must also stand within `MAX_FRONT_GAP_M` of its connection point on its road
  (`placement.rs` `claimed_road_side_connection_pos` at the Driveway's station); else the asset is
  refused on the parcel (`DrivewayOffStreet`, a new rejection). It refuses a wide rectangle on the
  chord of a sharp curve, which the ramp could not reach, and a Driveway whose station is clamped
  past its road's end where a side runs on through a bend onto another edge.
- **Entrances and exits valid.** The entrance cache derives the door and its lanes as for any
  building (18.2); the build round tests that every placed site's entrance is valid.

**Bounds.** Placing adds `O(1)` to the legality test's own search (`O(n log n)` a search,
section 6); the verge check `O(Driveways x knots of the road)`.

**As built: the pose (`PARCEL-11` round 11a, `simulation/parcels/place.rs`, 2026-12-06, for
review).** Steps 1, 2, 3 and 5 are a pure function of the plot and the need; nothing the game
calls reads it yet.

- `place_site(plot, need, scratch)`: the plot is its polygon in the block's frame, the block's
  origin (`RoadBlock::origin`) and the frontage flags it was picked with. One `rect_fit` of the
  need's `width x depth`; the first rectangle found is the site's. `None` where the need does not
  fit at the frontage; `rect_any` is never called. It returns the rectangle, its saved form and
  the pose.
- **The pose in integers** (`SitePose`): the asset's origin in world millimetres and the facing as
  the integer vector `[u.z, -u.x]` (not a unit vector). The design converted the exact fraction
  straight to floats; as built the origin is rounded to the nearest millimetre first:
  `O + round(C) + round((W / 2 - p) û + (q - D / 2) n)`, `C` by exact division (halves up), the
  second term, which is irrational on a turned frame, by an integer square root (halves away from
  zero). So the origin is within 1 mm of the exact point on each axis, within 0.5 mm for a need
  centred on its origin, which every need an asset gives is (the second term is then 0).
- **The one conversion** (`SitePose::to_engine`): millimetres to `f64` metres to `f32`; the
  facing normalised in `f64` with a square root (exactly rounded by IEEE, so the same on every
  machine) and then made `f32`. A search for `f32` and `f64` in `place.rs` finds only this function
  and the struct it fills.
- **The saved form** (`SavedSite`): the block's origin, the frame's anchor and direction, `along`
  and `across` (`i64`; frame coordinates stay under `2^44`). The design was silent on the
  rectangle's size: it is not saved but made again from the need, `ceil(W |dir|)` by
  `ceil(D |dir|)`, as `rect_fit` sizes it, so the saved rectangle equals the found one (tested).
  `place_site` makes its pose from the saved form, so a load gets the same integers.
- **A strips group's frontage** (`side_frontage`): the design names the union's edges on its
  side and leg; no public function gave them. An edge is frontage when the first street edge of
  the block (outline order) that it lies on by the test of section 6 is on the group's side. For
  a valid group that is its leg too (condition 3 puts every parcel's edges on that side on one
  leg). Every other plot takes `check::frontage_flags`, a dead-end parcel's cap included.
- **Tests** (`place/tests.rs`, by coordinates): a 20 x 30 m parcel with its street on each of the
  four world axes and on a 3-4-5 turn, the asset's centre and facing exact and a `_left` house's
  driveway 16 m from the parcel's start, not 4 m; hand-made `_left` and `_right` needs whose origin
  stands 7 m and 13 m from the left street corner (at 13 m and 7 m along the street from the
  parcel's start, exact on the axis and the 3-4-5 turn, within 1 mm on the
  irrational turn along `(1, 2)`); a need fronting asset `+X`; a curb dipping 1.5 m between two bends (the site on the run's
  chord) and a frontage round a corner; a flag-shaped dead-end parcel that holds the need only
  away from the street (no site) and the dead-end parcels of the test blocks' stubs (12 of 97
  take a 10 x 10 m need at the cap, none a 20 x 20 m house, which fits further in on 50); joined
  plots of two and three strips parcels and every joined node of a box-split block for a 50 x 40 m
  factory; a 10 x 10 m kiosk on a 100 x 80 m parcel; the pose from the saved form equal to the
  bit, on every call. On every site `check_site` tests what holds: the rectangle inside the plot
  (`inside_land` in the frame's integer coordinates, exact); the need inside the rectangle; the
  integer origin within 1 mm of the exact one; each lot corner, read through the `f32` pose and
  the game's `building_local_xz_basis`, where `PlotNeed::place` and the rectangle's frame put it
  within 1 mm (both counted from their own reading of the origin), and inside the plot within
  2 mm. With the mapping of `along` flipped onto `t`, the `_left` and `_right` test and the saved
  form's test fail (the origin 6 m off the exact reading).
- What the design asked that this does not do: the lot corners are checked, not each shipped
  asset's anchors and surfaces (they lie inside the lot by the manifest's validation, within
  1 mm); the town with bends of the 11a row is not run (the record below runs the test blocks and
  the city).

**As built: the placement in the allocator (round G1b, [19.19](#1919-as-built-round-g1b)).**
Step 1's search is `ParcelBook::plot_for` and `place_site` on the plot it picks, with the
frontage it was picked with (`ParcelBook::plot_to_build`); step 4 as written (the whole plot,
no trim, `cell_x` 0); step 5's rectangle is kept beside the built parcel (`BuiltParcels::site`)
for S1. The checks of this section run in `resolve_parcel_slot` in this order: legal on the
land use, the need fits, the attachment (18.2), a sidewalk, no standing support or field
overlapped, `DrivewayOffStreet`, then today's support solve. Every shipped kind is placed flat
and on a slope and refused steeper (19.19's table).

### 18.2 Entrances, exits and the street

| Fact | Read from |
| --- | --- |
| `edge_idx`, `side` and `frontage_t` name the road a building fronts: the Driveway connections, the depart node, the door's projection and the removal of a building with its road read them. A cell lot's come from zoning's frontage; a building keeps them in step with its lot. | `placement.rs` `driveway_connection_candidates`; `lifecycle.rs` `align_building_attachment_to_parcel`; [`entrance_and_exit.md`](entrance_and_exit.md#core-data-model) |
| The entrance cache is derived, never saved: the door from the pose and the `main` anchor, projected onto `edge_idx`'s centreline, with its lanes; rebuilt whole or appended per placed building. | `entrance.rs` `rebuild_entrance_cache`, `append_entrance_cache_for_building` (called from `lifecycle.rs`); [`entrance_and_exit.md`](entrance_and_exit.md#deterministic-derivation-rules) |
| An authored parcel whose road no longer fits is attached again to the nearest zoning road side, found by projection through the road-edge R-tree. | `lifecycle.rs` `closest_repair_frontage`, `parcel_attachment_is_plausible`; `network/graph/spatial.rs` `get_edges_near_point` |

**What replaces the lot's frontage cell: an attachment derived from the pose.** The rectangle's
front centre (`X_c - (D / 2) n`, `X_c` the need's centre) is projected onto the nearest road edge
that takes buildings on the side the point lies on, by `closest_repair_frontage`'s search (ties
by edge id): that gives `edge_idx`, `side`, `frontage_t`, `side_offset` and the front verge
(`lot_front_gaps`). It is a function of the pose and the graph, so a load derives it and
`PARCEL-08` need not save it. The door, Driveways, bays and walks come from the pose as today.

**The explicit rebuild paths.**

1. **Placement:** `place_building_instance` with the attachment marks what it marks today (the
   building revision, the indices, `entrances_dirty`, the site's terrain outbox and ramps, the
   yard); the feasibility cache drops the parcel's poses.
2. **A road edit:** after `BlockStore::update`, every built parcel of a block it made again
   (`BlockStore::last_made`) has its attachment derived again; where it changed, the fields are
   written, `rebuild_building_site_client` and the site change recorded, `entrances_dirty` set
   and the revision bumped (what `align_building_attachment_to_parcel` does today). Splits,
   joins and reversals are covered by the same derivation. No road found: the front road is lost
   and the building goes, `PARCEL-10`'s rule. This replaces `follow_parcel_geometries` and the
   cell lots' frontage refresh for parcel buildings: no geometry follows a road.
3. **A load:** `recompute_derived_transforms` makes a parcel building's pose from its saved
   rectangle and then its attachment; the load's site clients, ramps and entrance cache follow
   as today.
4. **Lanes:** as today.

**Bounds.** `O(edges near the point)` a building through the R-tree; per road edit
`O(built parcels in the blocks it made again)` of those.

**As built (round G1b, [19.19](#1919-as-built-round-g1b)).** The attachment is the projection of
the rectangle's front centre onto the ground roads within 40 m (the road-edge R-tree), the
nearest by its road-side connection point (`claimed_road_side_connection_pos`), ties by edge
id; the side is the one the point lies on and must take buildings. Not `closest_repair_frontage`
itself, which skips a side without a sidewalk and would attach to a farther road. The block's
`frontage` was not read: it could leave out a street the block fronts (19.19, item 1), and
round G1c removed it ([19.20](#1920-as-built-round-g1c)). Rebuild
path 1 is built (`place_building_instance`, the feasibility cache untouched: no pose of a free
parcel is cached yet); path 2 is round R1's (until then `recompute_derived_transforms` keeps a
parcel building's pose and the attachment repair leaves it, 19.19); path 3 is S1's.
**Path 2 as built (round R1, [19.25](#1925-as-built-round-r1)):** the repair's candidates near the
edit's lane closure (not the store's remade blocks), each building on a built parcel among them
given the projection of its saved rectangle's front centre again
(`rederive_parcel_attachments`), in the commit's, the deferred plan's, the undo's and the
whole-city repair; with no road found, or a side without buildings, it stays as it stood, and goes
with a removed road as a lot's building does. A load keeps the saved attachment.

### 18.3 The ground under a plot

| Fact | Read from |
| --- | --- |
| The pad is the support footprint at one height; its sides grade out at 1:2; in the lot's front strip a ramp runs to the road; a pad meets roads within 64 m within 1:2 (`TERRAIN-82`) and standing pads within 64 m within `0.5 d + 2 m` (`TERRAIN-83`); the rest of the lot is graded ground in the cones. | [`terrain.md`](terrain.md#sites-pads-and-paving); `site/grading.rs` `solve_building_site_support_height`; `site/neighbours.rs` `neighbour_support_band`; `placement.rs` `validate_site_support_tie_in` |
| A check of a whole lot's interior that reads no asset exists for zoning's lots; it goes with them, and the paint refuses nothing. | `placement/feasibility/zoning.rs` `zoning_site_feasibility`, called only from `nodes/simulation_node/variant_export/zoning.rs` |
| Verdicts are memoised per asset and pose and listed by the agent tool. | `placement/feasibility.rs` `prepare_site_support_cached`, `prune_site_feasibility`; `placement/lot_verdicts.rs` `lot_verdicts` |
| Per kind on streets climbing 0 to 25 %, level and 10 % across: the hillside fixture's matrix. | [`terrain.md`](terrain.md), the `TERRAIN-82` record |

**No new ground rule.** The site's ground is solved and graded from its rectangle exactly as
from a lot today. A polygon changes nothing: the pad lies 2 m inside the rectangle, the ramp in
its front strip, and no ground rule reads the parcel's outline. The yard outside the rectangle
is graded ground: the source terrain under the cones of the pads, ramps and roads, never
levelled. A slope across a deep parcel falls through the yard behind the site as the pad's 1:2
bank and then natural ground (the fixture's 10 % across builds as level does). The one addition
is 18.1's verge check.

**Too steep is growth's, not the split's.** The split reads no terrain (section 17). Growth's
support solve refuses per parcel and asset, as today, and a parcel no legal asset can build on
stays free. Its reason is shown: the refusal of the first asset in selection order, read from
the feasibility cache (keyed by pose and asset, pruned when no free parcel stands at that pose),
on the paint tool's parcel hover ([18.5](#185-drawing-parcels-and-paint)) and in
`metrum-game query lots`.

**Recomputed when.** The pad height once at placement (saved as today); ramps at publication and
when a road within 7.05 m changes (today's); verdicts when the terrain, road, building or asset
epochs move (today's). Nothing per frame.

**Every kind, flat and on a slope** (the needs are section 5.2's; the cut is the one in force).
The slope column holds unchanged from the lots because the pad, ramp, drive and neighbour rules
read only the rectangle and its pose: round G1c ran the lot's and the parcel's placement of
every kind on the same ground and they part nowhere ([19.20](#1920-as-built-round-g1c)). The
grades are the steepest each kind takes on a parcel on the street of the `TERRAIN-82` hillside
fixture, "along" with the street climbing, "across" with the ground rising or falling behind
the site (both alike); the next grade of the record refuses it, the reason in brackets. A lot
where the hillside matrices place one gives the same verdict at every grade, and the grades
along are the lots' current matrices' (`hillside_kinds.rs`, and `setback_ramps.rs` for the
10 m setback designs).
Round G1b's column quoted `TERRAIN-82`'s first record, taken before the setback designs, which
gave the row houses and the factories 4 % and flat only:

| Kind (assets) | Need | Flat parcel: what it takes, where it stands | Slope |
| --- | --- | --- | --- |
| Houses, 2 x 3 (`house_1` to `_4`, `_level_2`) | 20 x 30 m | One house parcel whose `rect_fit` holds it (any shipped house: 69 % of test-block parcels, 81 % of the city's); front on the curb at the first place, 3.5 m drive; up to 20 m beside and 10 m behind is yard. | `house_1`: 14 % along the street (15 %, setback ramp); 30 % across (35 %, setback ramp); deeper yard is graded bank. |
| Houses, 2 x 2 (`_left`, `_right`) | 20 x 20 m | One house parcel, as above; 3 m side drive. | 13 % along (14 %, setback ramp); 35 % across (40 %, setback ramp). |
| Row houses | 40 x 30 m | A joined plot of two or three house parcels (889 built at once on the test blocks, 9,486 in the city on today's blocks; 11a). | 8 % along (11 %, support tie-in); 35 % across (40 %, tie-in). |
| Kiosk | 10 x 10 m | One shop parcel at its first place, at least 650 m2 of yard; no Driveway (kerb delivery), so no verge check. | 25 % along (30 %, tie-in); 40 % across (45 %, tie-in). |
| Barber, hair salon | 20 x 20 m | Every shop parcel in force holds it; forecourt to the curb. | Barber 15 % along (16 %, setback ramp); 35 % across (40 %, tie-in); the salon is not in the frozen pack. |
| Pharmacy | 30 x 40 m | A shop parcel that holds it (62 to 64 % do, 11a), else a joined node; 4 m freight gate under the junction rule. | 11 % along (12 %, setback ramp); 30 % across (35 %, tie-in). |
| Grocery | 40 x 50 m | A shop parcel (29 % of the city's hold it alone), else a joined node: 3,837 at once in the city against 2,672 alone (11a); 6 m gate; the verge check matters on curves. | 18 % along (20 %, setback ramp); 25 % across (30 %, setback ramp). |
| Machinery factory | 50 x 40 m | A joined node of the industry tree (12 % of parcels hold it alone; 3,767 at once in the city against 1,242 alone, 11a); 6 m gates. | 15 % along (16 %, setback ramp); 30 % across (35 %, tie-in). |
| Food processing factory | 60 x 40 m | A joined node (4 to 5 % of parcels hold it alone; 3,115 at once in the city against 428, 11a); 6 m gates. | 11 % along (12 %, setback ramp); 30 % across (35 %, tie-in). |

### 18.4 The yard and land in no parcel

> **Superseded in part by section 20 (round F5).** The vegetation's rule now reads the zoned-land
> raster that the parcel book derives from its parcels (20.8): "painted" below means a texel
> whose centre lies in a zoned parcel; keep empty and park no longer exist as raster values.
> The facts of the generator, the yard and the clearances still hold.

| Fact | Read from |
| --- | --- |
| Wild vegetation is the generator's: one candidate per cell of the canopy (16 m) and understory (4 m) grids, accepted at the stand rate (0.78, 0.62) inside a stand and at the open rate (0.06, 0.05) outside, rocks at 0.01. Only its parameters and the player's edits are saved. | `simulation/vegetation.rs` `VegetationGenerator::in_stand`, `canopy_accept`; `nodes/simulation_node/vegetation_api.rs` `generated_candidate` |
| It keeps off roads, paving, pads, fields and water, trees 3 m off walkways and 4 m off lamps; a lot's lawn outside the pad takes it as any land does. | `vegetation_api.rs` `placement_clear_for`, `check_site`; `vegetation_api/tree_clearance.rs` `clear` |
| An asset's yard planting is planted once at spawn as saved edits, keyed by parcel and build generation; hedges follow the lot's edges. | `vegetation_api/yard_planting.rs` `plant_area`; `vegetation_api/placement.rs` `publish_yards`; `yard.rs` `YardKey`, `queue_yard` |
| A patch built on the background pool reads a snapshot of its window; crown coverage reads the same decisions. | `vegetation_api/world.rs` `VegetationPatchInputs::take`; `vegetation_api/land_cover.rs` `Coverage::build` |

**One rule, no state.** Where the paint is not none (a land use, keep empty or park), the
generator reads "not in a stand": `in_stand(x, z) && paint(x, z) == none`. So a parcel's yard,
painted land in no parcel, keep-empty land and a park all show the generator's open planting:
ground cover (the terrain's grass and the understory's bushes and rocks at their open rate) and
scattered trees, each a hash of its grid cell and the saved seed. Unpainted land keeps its
stands. Inside the rectangle the asset's own site and yard planting stand as today. A building
placed later clears its pad and paving by today's test, with no edit, and the plants come back
when it goes. A park region is not computed for planting; `PARCEL-14` finds regions for paths and
entries. Nothing new is saved: the raster is saved by `PARCEL-09` part 2. As written the rule
also opens free parcels' land from the moment it is painted; keeping their stands until built
is the other option (question 4 of 18.8).

**Cost.** One raster read a candidate (the chunk map's `O(log chunks)` and `O(1)`). A patch
snapshot copies or shares the raster chunks its window touches (32 KiB each). A paint commit
bumps the vegetation and crown-coverage patches its changed texels touch (`VegetationEdits::bump_patch`
as yard planting does): `O(changes)` to collect, nothing when nothing changed. Idle is free.

**As built (round T3, [19.23](#1923-as-built-round-t3)).** The rule is one line of
`generated_candidate` (`vegetation_api.rs`): `in_stand(x, z) && !painted(x, z)`, the paint read
only inside a stand, through `VegetationWorld::painted`. The read (`vegetation_api/painted_land.rs`
`painted_at`) takes the texel whose half-open square holds the candidate's exact position (an
`f32` times 1000 is exact in `f64`, so the floor is the point's own millimetre) and asks the
raster for it: no allocation, `O(log C)`. The core reads its live raster; a patch snapshot
(`VegetationPatchInputs::take`) copies the chunks its window meets (`PaintRaster::window`, a read
accessor: nothing copied and nothing allocated where nothing is painted). A paint commit, its
undo and its redo (`SimCore::tell_book_of_paint`, and the debug fill of the bridge) bump the
vegetation revision of the patches whose squares hold a texel whose paint **came or went**
(`bump_painted_patches`); one land use painted over another, or park over keep empty, moves no
plant and bumps nothing. A crown coverage reads its nine patches' revisions, so it follows. A load
starts the vegetation over (the renderer's reset), so it bumps nothing. The yard of a building
on a built parcel is laid from its placing rectangle and pose as a lot's: its hedge along the
rectangle's edges, its street sides found against the roads, its planting areas where its asset
puts them; the rest of its parcel is painted land and takes the open planting. While a road
commit's job holds the paint, every vegetation edit and the synchronous queries adopt the book
first; a snapshot and the yards adopt it where their thread may wait for the job and, on a pool
worker, which may not, the snapshot is refused (Godot asks again) and the yards wait for the next
publication; the pick preview answers busy. So nothing saved depends on when a job ends.

### 18.5 Drawing parcels and paint

> **Superseded in part by section 20 (round F5).** The paint's tint is the zoned land's (20.8),
> derived and never saved; there is no paint preview (the drag's preview is the parcels'
> outlines, 20.16) and no park look. The cell overlay's facts and the drawing's budgets still
> hold.

| Fact | Read from |
| --- | --- |
| Cells, lots and the paint preview tint the receiving ground: per 512 m chunk a 2 m index mask and rows of exact rectangles, built in Rust, resident on a 2 km ring, uploaded by GDScript through two global samplers, two chunks a frame; base, graded, site and grass ground call it, so it takes the cloud shadow. | [`zoning.md`](zoning.md#ground-mask-rendering); `nodes/sim/render/zoning_mask.rs` `build_mask`, `MaskRectangle`; `nodes/simulation_node/cell_zoning_api.rs`; `nodes/sim/render/stream/layers/zoning.rs` `ZoningRing`; `godot/scripts/shaders/zoning_ground.gdshaderinc` `apply_zoning_ground`; `godot/scripts/renderers/zoning_ground_masks.gd` |
| Its budgets, measured in round `Z1`: build p50 0.31 ms (300 cells) to 1.18 ms (2,500), a 0.21 to 0.24 ms floor a chunk; polling 120 to 157 us a frame shown, 7 to 12 us hidden; GPU +1.0 to 2.0 % shown at the overview pose; the samplers count against the Compatibility renderer's 16 (`TERRAIN-16`). | [`zoning.md`](zoning.md#ground-mask-rendering) |
| Demolition previews outline four-corner lots: Rust packs the corners, `highlight_mesh.gd` fans each polygon from its first point, right for convex polygons only. | `nodes/simulation_node/network_api/road_tool/batch.rs` (`demolish_lots`); `godot/scripts/renderers/highlight_mesh.gd` `polygons` |
| A glowing band around an outline (building inspector, junction hover); a constrained triangulation of rings. | `godot/scripts/renderers/footprint_halo.gd`; `network/roadbed/geometry.rs` `triangulate_constrained_rings_xz` |

**Common to every option.**

- **One mask path.** Parcel layers use the zoning mask's two samplers, chunk table, ring and
  upload code: no new sampler. While cells exist, the chunk table points at the cell layers or
  at the parcel layers by the tool in use, never both, so the cell overlay's budgets hold; until
  `PARCEL-12` the parcel system is drawn only with the paint tool.
- **Rust decides** every mask, row and line set; GDScript uploads.
- **Polygons in the mask:** a new row kind, a segment (chunk-local start, direction, length)
  with the colours of its two sides. A texel lists its fill row and the segments that cross its
  square, at most four (a texel with more keeps its fill and is counted); the shader takes the
  side of the nearest segment, so edges are exact at any zoom. `O(T + V + E)` a chunk: its
  65,536 texels, the vertices and the texels the edges cross.
- **Whole map:** past the 2 km ring nothing is drawn per parcel. A whole-map view draws the paint
  at 16 m (the majority of 8 x 8 texels; 1,250 x 1,250 x 4 bits = 0.8 MB for 20 km), each block
  by its majority land use, and built land by its buildings.
- Lines drawn over the ground (outlines, the demolition highlight) are unshaded annotations as
  today, not lit world materials.

| Drawn | Options (none chosen) | Cost per edit; per frame | Pictures the user needs |
| --- | --- | --- | --- |
| Paint, while painting and after | (a) the 2 m texels as they are; (b) the same with edges softened over a texel; (c) only the outline of painted areas; (d) any of these only while a paint tool is active | Per commit or preview the chunks it changed, each a 65,536-value pass (the 0.21 ms floor); (b) three more fetches a fragment; (c) `O(border texels)`. Per frame as the mask shown, nothing hidden. | A brush across a block corner and a fill, at 50, 300 and 900 m, day and night. |
| Free parcels (previews that may shift, [section 15](#15-open-questions), 15) | (a) outline; (b) tint by land use; (c) both; (d) only while the paint tool is active | Per edit the cut of the blocks it touched (70 to 567 us a block on the city and the town with bends, 2.1 ms the slowest; [section 15](#15-open-questions), 5) and the chunks they cross; per frame as the mask. | A painted grid town at 300 and 900 m; one parcel built and its region's free parcels shifting (a short clip). |
| Built parcels | (a) nothing: building and yard show it; (b) a quiet outline while a zoning or bulldoze tool is active; (c) a quieter tint, as the occupied cell style (15 %) | Changes only when one is built or released; per frame as above. | A street of houses on parcels wider than their sites, each option. |
| The cut changing with the majority | (a) the preview cuts the touched blocks again on every move (section 2); (b) on release only, the preview shows paint; (c) at most every so many milliseconds | (a) per move the count and cut of the touched blocks plus their chunks, near today's 1.0 to 1.2 ms for a 20 m brush preview; (b) nothing per move | A stroke that turns a block of houses into shops mid-gesture (a clip). |
| Demolition outlines (section 17: polygons) | The covered built parcel's polygon, triangulated in Rust, drawn by `highlight_mesh.gd` from a triangle list. No choice. | `O(v log v)` a polygon per preview change. | None. |
| Green land and parks | Their planting is their drawing (18.4); a tint of keep-empty and park paint belongs to the paint row. | | |

**As built (round T2, [19.17](#1917-as-built-round-t2)).** The paint as (a), live while painting;
free parcels as (a), outlines; built parcels as (b), quiet outlines; both only while the tool
shows them. The paint has its own texture array with its own chunk table and palette, one new
sampler as 19.7 says, sharing the include, its gate, the chunk bounds and the ring with the
cells; outlines are the road tool's line quads on the graded ground, not segment rows in the
mask. The re-cut while the pointer rests is built in round X1 ([19.27](#1927-as-built-round-x1)):
the cut changing with the majority as option (b) with a rest: the paint at every move, the cut of
the touched blocks once the pointer rests. Since round T2b the core is held only
for an outline's plan; its heights are read from the published surface off the core.
**Demolition outlines as built (round R1, [19.25](#1925-as-built-round-r1)):** the stroke's hover
gives each taken built parcel as a triangle list (the roadbed's constrained triangulation of
rings) and its outline as line pairs (`demolish_parcels`, `demolish_parcel_lines`), drawn by
`highlight_mesh.gd` `triangles`; the tools' scripts do not draw them yet.

### 18.6 Build rounds

Each round is about two to three hours for one agent. Each names what must exist before it, not
a round of the wiring plan. Paths as in 18.1.

| Round | Content | Owns | Needs to exist | Tests and bars | Timing | User |
| --- | --- | --- | --- | --- | --- | --- |
| 11a | The pose: the rectangle, the need and the block origin to the world pose (18.1, steps 2 and 3), pure. Built 2026-12-06, for review (18.1, as built; its record in 5.2 and 18.8; the town with bends not run). | `parcels/place.rs` and its tests; one line in `parcels.rs` | The kernel, `PlotNeed`, the test blocks and city (all exist) | Every shipped need on every free parcel of the test blocks, the town with bends and the city: the two pose readings within 1 mm, inside within 2 mm, no mirror. Records: pairs that fit, dead-end parcels that hold a site, pharmacy and grocery on one parcel against joined. | None (own cost recorded) | No |
| 11b | Placing on a parcel: a slot from a parcel and its rectangle, no trim, the verge check, the attachment by projection, the yard key. | `buildings/allocator/placement.rs`, a new `placement/parcel_slot.rs`, `yard.rs` | 11a; `PARCEL-08`'s built parcel record (id, generation, saved rectangle) and growth asking for a slot on a parcel | The hillside fixture's kinds, with the 2 x 2 houses and the salon added, on parcels of a fixture street: the same verdicts as on cell lots; a curved street: verge refusals counted; corner parcels attached to their own street. | R | No |
| 11c | Attachment after road edits and at a load; the entrance cache; the feasibility cache's keys and prune; a free parcel's refusal reason; `query lots` for parcels. | `lifecycle.rs`, `placement/feasibility.rs`, `placement/lot_verdicts.rs`, the `metrum-game` query | 11b; the block store wired; `PARCEL-08`'s save; `PARCEL-10`'s removal rule | Save and load: poses bit for bit; split, join, reverse and widen a road beside built parcels: attachments and entrances equal to a fresh derivation; cost follows the touched blocks (8 and 16 block towns). | R | No |
| 11d | Planting on painted land (18.4) with its invalidation and snapshot. | `nodes/simulation_node/vegetation_api.rs`, `vegetation_api/world.rs`, `vegetation_api/land_cover.rs` | The paint raster wired and saved (`PARCEL-09` part 2) | Unpainted land: the product golden unchanged; painted stand: open-rate counts; snapshot equals live; a commit bumps only its patches. | F | Pictures (11e) |
| 11e | Pictures of every visual option of 18.5 and questions 1, 2, 4 and 5 of 18.8, side by side, with `metrum-game`; no production change. | Scenes and their records | 11b, 11d, the paint tool wired | The pictures each row of 18.5 asks for. | None | Yes: the user chooses |
| 11f | Drawing: the segment rows, the paint and parcel masks, the tool switch, demolition polygons, the hover's refusal reason. | `nodes/sim/render/zoning_mask.rs`, a new `nodes/sim/render/parcel_mask.rs`, `stream/layers/zoning.rs`, `zoning_ground.gdshaderinc`, `zoning_ground_masks.gd`, `highlight_mesh.gd` | 11e's choices; blocks and paint wired; each painted block's cut kept between edits | Mask answers equal the exact polygon test at sampled points; cost follows the edit; within the mask's budgets above. Two rounds if both segment rows and the live re-cut are chosen. | F | Yes: play |

### 18.7 Section 17's rows of `PARCEL-11`

| Row | Where |
| --- | --- |
| A building keeps exactly its declared plot (`ZONE-21`) | 18.1, rule 4: no trim; the rest is yard (18.4). |
| Corner lots and corner assets; walls that meet a road; hedges at a corner | 18.1: corner parcels; `placement_walls_meet_roads` and the corner hedge (`yard_street_edges`) read the pose and keep working; corner assets stay deferred. Hedges on parcel lines: question 2 of 18.8. As built (round T3, [19.23](#1923-as-built-round-t3)): walls on a road are refused on a parcel by the shared support solve (`WallsOnRoad`, since round G1b); a built parcel's yard plans its street sides against the roads from its pose (`replan_street_sides`); corner assets are refused on parcels (round G1b), so a corner parcel takes an ordinary asset facing the first frontage run, and its hedge on the cross street is inset as a corner lot's. |
| Terrain: no terrain change by zoning; a refusal reason shown (`ZONE-25`) | 18.3. As built (round T3): the pad lies within the need's rectangle for every kind, flat and on its slopes (tested); `query lots` gives each free lot's and free parcel's own verdict, its first candidate's refusal when none stands. The paint tool's hover is the drawing's (11f). |
| Ground mask | 18.5. |
| Demolition outlines on hover | 18.5 (with `PARCEL-10`). |
| Section 16's green land and parks' first planting | 18.4. As built (round T3): the one rule; no park region computed, nothing saved. |

### 18.8 Risks, measurements and questions

**Risks.**

- Mapping the need's `along` onto the frame's `t` mirrors every site; 11a's test with a `_left`
  house catches it.
- The pose needs `PARCEL-08` to save the rectangle; without it a load cannot place the building.
- `width_cells` and `depth_cells` carry the need only while needs are cell lots (`PARCEL-12`).
- The attachment by nearest road may pick the cross street at a tight corner; 11b counts it.
- The verge check and the dead-end rule leave some parcels without an authored site until
  `PARCEL-13`. The dead-end rule's number is measured (round 11a, below); the verge check's is
  not (11b).
- A box-split corner parcel faces the first run after its smallest vertex, which is arbitrary in
  the world.
- Free parcels may shift (question 15 of section 15), so their drawing moves while the player
  builds.
- The raster read is new work in every vegetation patch build (F level).

**To be measured before a choice is safe:** the parcels the verge check refuses, by kind, on the
test blocks, the town with bends and the city; the dead-end parcels that hold an authored site;
how many free parcels' sites hug a side line and by how much; corner attachments on the wrong
street (bar: none); the vegetation patch build with paint (F); segments a texel in the parcel
mask and the texels over the cap of four.

**Measured in round 11a** (the record and its table in
[section 5.2](#52-as-built-the-need-and-the-profiles-from-assets-parcel-07-part-1), 2026-12-06):

- **Dead-end parcels that hold an authored site:** almost none. A dead-end parcel's cap is about
  a drive wide (the strips give it the drive width of frontage, 5 to 27 m on the test blocks), so
  of the test blocks' 109 a 20 x 20 m house stands at the cap of 2 and a 20 x 30 m one of 1; the
  20 x 20 m house fits only away from the street on 59 more (question 7). The benchmark city has
  no dead-end side.
- **Pharmacy and grocery, one parcel against joined:** the pharmacy stands alone on 62 to 64 %
  of shop parcels and joined nodes add 4 to 7 % more at once (city 6,348 at once against 5,955
  alone); the grocery stands alone on 25 to 29 % and joined nodes raise what stands at once by
  44 to 64 % (city 3,837 against 2,672).
- **Factories on joined plots** (the number the earlier price list did not give): on the city's
  industry land 1,242 parcels (12 %) hold the machinery factory alone and 3,767 plots at once
  with joined nodes; the food processing factory 428 (4 %) alone and 3,115 at once. On the test
  blocks 170 and 489, 78 and 421.
- **Pairs that fit** (the strips' joined plots): the row houses' 40 x 30 m lot on 1,522 valid
  groups of the test blocks (889 at once) and 17,389 in the city (9,486 at once); a single parcel
  holds it once in 3,348 on the test blocks and never in the city.
- **The pose itself:** 145,884 poses checked on the test blocks and the city, none failed; a lot
  corner through the `f32` pose at most 1.40 mm outside its plot.

**Decided for review** (non-visual, taken by this design): the rectangle found is where the
site stands; the need's centre on the rectangle's centre and `along` against `t`; the attachment
derived from the pose by projection; the placing rectangle saved as integers, not the pose as
floats; a dead-end parcel holds an authored site only at its frontage; the verge refusal; the
paint switches the stand field off; no park region for planting; one sampler set shared with
the cell overlay, never both drawn.

**Questions for the user**, shortest first. The visual ones are left open for the pictures of
round 11e; each says what its options cost.

1. *(visual)* Tree density on painted land: the generator's open rate (about two canopy trees a
   hectare, no new constant) or a town rate (one new constant)?
2. *(visual)* A yard hedge along the site's own lot edges, as authored (no work), or along the
   parcel's lines (hedge planning on polygons, `PARCEL-13`'s kind of work)?
3. *(visual)* The drawing of paint, free parcels and built parcels, and whether the cut is
   previewed live: the rows of 18.5.
4. *(visual)* Free parcels' land: open planting from the moment it is painted (the one raster
   read of 18.4) or the wild stand until built (a test against the block's free parcels for
   each candidate)?
5. *(visual)* A small building on a large parcel: at its first place, against one side line
   (section 6 as written), or centred along the street in its slack (one more pass over the
   search's intervals, and section 6's sentence changed)? Pictures: a kiosk on a shop parcel, a
   20 m house on a 35 m parcel.
6. A Driveway more than 4 m from its road on a curve: refuse the asset there? Recommendation:
   yes, the smallest rule; no generated drive before `PARCEL-13`.
7. A dead-end parcel whose need fits only away from the street: leave it empty until generated
   plots? Recommendation: yes. Counted in round 11a: on the test blocks nearly every dead-end
   parcel stays empty (a house stands at the cap of 2 of 109), so the rule empties dead ends
   until `PARCEL-13`.
8. A box-split corner building faces the first frontage run after the polygon's smallest
   vertex: keep until play shows a need? Recommendation: keep; road class predicted nothing in
   the research ([section 14](#14-evidence-from-the-research-prototype)).

### 18.9 Generated plots (`PARCEL-13`, later)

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

---

## 19. Wiring plan

> **Superseded in part by section 20 (round F5).** Section 19's paint rounds (T1, T2, S1, X0, X1:
> the gestures, the texel preview, the raster's save in `parcel_paint_chunks`, the "Paint land"
> tile) describe the paint that section 20 replaced; F2 to F5 rewrote or removed them (20.15 to
> 20.18). What still holds: the book and its cache, the block store, growth on parcels (G1 to
> G3), the shared undo stack's place for zoning steps, the road edits' take (R1), the drawing's
> mask and outlines, and the records of 19.26.

**Status (round W0, 2026-12-06): a plan, nothing built.** It says how blocks, paint, free
parcels and growth enter the running game: where each thing lives, who owns it, the order of
the rounds and which of them run side by side. It is read with sections 2, 3.11 to 3.13, 9, 10
and 17. Every statement about today's code names the file and routine it was read from (paths
under `rust/src/` unless they start with `godot/`). Choices made without the user are in
[19.11](#1911-risks-open-and-decided-for-review); the user's questions in
[19.12](#1912-questions-for-the-user). The paint's parts of this plan (its gestures in 19.3 and
19.7, and rounds T1, T2, X0 and X1) give way to zoning by frontage once the user accepts it
([section 20](#20-zoning-by-frontage)).

### 19.1 What the wiring meets in today's code

| Thing | Where it is today |
| --- | --- |
| The simulation's state | `SimCore` (`nodes/sim/core/state.rs`): `zoning`, `allocator`, `pending_cell_lots` and the rest, one struct behind the core lock. |
| The roadbed's record of rebuilt owners | Taken in one place: `publish_road_tool_view_with` (`nodes/sim/core/road_tool_context.rs`) calls `RoadbedSystem::take_rebuilt_owners`. Every edit reaches it: a commit through `commit_tail` (`road_commit.rs`, `publish_committed_road_tool_view`, `copy_graph` true), every other edit through `finalize_network_render_products` (`nodes/sim/core/thread.rs`). It already hands the record to parking, deferring the work for a commit (`defer_parking_frontages`) and doing it at once otherwise (`reconcile_parking_frontages`). |
| The commit's deferred work | `commit_tail` (`road_commit.rs`) spawns the cell-lot plan as a `PureJob` (`simulation/core/pure_job.rs`) on the published view's graph and roadbed (`spawn_commit_cell_lots`, `nodes/sim/core/lot_adoption.rs`). |
| Its adoption | `SimCore::adopt_pending_cell_lots` (`lot_adoption.rs`), called first by every editor path that reads lots (46 call sites in `nodes/sim/` outside the tests: `editing.rs`, `undo.rs` `undo_action_internal`, `zoning.rs`, `road_pockets.rs`, `roundabouts.rs`, `cross_section.rs`, `zebra.rs`, `world_definition.rs`, `save_load.rs` `save_game_settled_at`, `road_commit.rs` `commit_road_with_pockets`), and by the frame: `step_frame_observed` (`frame.rs`) waits for the job, then adopts; `run_sim_thread` (`thread.rs`) waits for it outside the core lock first. A load drops it (`apply_loaded_simulation`, `nodes/sim/save_load.rs`), so does a new world (`world_definition.rs`). |
| Growth's lots | Each zone slot's setup (`scan_with`, `simulation/economy/demand/building_actions.rs`) calls `collect_demand_spawn_candidates_from_assets` (`simulation/buildings/allocator/placement.rs`): a parallel pass over every zoning parcel, one preferred asset per lot by the tuple of `select_deterministic_fresh_spawn_asset`, whose hash is `stable_parcel_selection_hash(profile, parcel id, build_generation, key)`. A candidate is `DemandSpawnAction { parcel_id, asset_id }`; candidates sort by `DemandSpawnCandidateSortKey::from_resolved` (the frontage's edge, side and place). |
| Placing and removing | `execute_seeded_demand_spawn_action` → `resolve_slot` → `commit_resolved_slot` (`placement.rs`), which calls `ZoningSystem::occupy_parcel`; removal calls `VacatedLot::vacate` (`allocator/lifecycle.rs`): `vacate_parcel` or `clear_parcel_occupancy`. A building names its lot by `Building::parcel_id`, 0 for none (`allocator/mod.rs`); 135 lines in 32 files outside `simulation/zoning/` and the tests read `.parcel_id`. A building with `parcel_id == 0` and no zone type is an explicit site (`allocator/index.rs`, `indexed_building`). |
| Overlap of buildings | `placement_overlaps_existing_flat_support` (`placement.rs`): a new site's flat support against the fields and every building site near it. |
| The demand pass's books | The pass plans on the customer, business and input books under per-book journals; supply's prepared site rows are owned by buildings and by available zoning parcels, keyed by zoning revisions (`site_rows_key`, `simulation/economy/demand/supply/site_rows.rs`). |
| Road edits over land | `RoadLandSource` and `RoadLandTake::of` (`nodes/sim/core/road_edit_plan.rs`); the hover's copy of that land per 512 m chunk (`road_tool_land.rs`). |
| Undo records | `SimulationSnapshot` (`nodes/sim/core/snapshot.rs`): one optional field per kind of state an edit restores (`cells` for the cell paint a road took). |
| The save | One SQLite file; `SAVE_VERSION` = 134 and `SCHEMA` (`simulation/save/schema.rs`); `SaveGameView` and `write_snapshot`, `load_from_sqlite` (`simulation/save/mod.rs`); zoning in `save/world.rs` and `save/cell_zoning.rs`. Lots are named by `parcel_id` in `buildings`, `pending_demand_spawns`, `demand_hour_plan` and the yard tables (`yard_hedge_modules`, `yard_planting_plants`, with `build_generation`). |
| Today's tools | Cells: `godot/scripts/tools/zoning_cells_tool.gd` sends the pointer's path to `get_zoning_cells_preview_packed` and the release to `apply_zoning_cells_preview` (`nodes/simulation_node/cell_zoning_api.rs`), both under the core lock. Parcels: `godot/scripts/tools/zoning_tool.gd`. The road tool's session reads only its published view, never the core (`nodes/sim/road_tool/session.rs`). |
| The ground mask | 256 by 256 texels of 2 m per 512 m chunk (`TEXEL_M`, `nodes/sim/render/zoning_mask.rs`), uploaded by `godot/scripts/renderers/zoning_ground_masks.gd` as the global `zoning_masks` and sampled in `godot/scripts/shaders/zoning_ground.gdshaderinc`. |
| The schedule | The `cell lots` queue is declared with `state::ZONING` in `nodes/sim/core/schedule.rs`. |

### 19.2 State and ownership

One new field of `SimCore`, `parcels: ParcelBook`, owned by a new module
`simulation/parcels/book.rs` with `book/`. Nothing of it is a field of `ZoningSystem`, and no
file of `simulation/zoning/` changes before `PARCEL-12`.

| Thing | Owner | Saved or derived | Made again by |
| --- | --- | --- | --- |
| Paint raster (`PaintRaster`) | `book.rs` | **Saved** (its held chunks). | Only by paint gestures, their undo and redo. |
| Built parcels: id, polygon in world millimetres, land use, `build_generation` | `book/built.rs` | **Saved**. Ids are never reused; ascending id is the order of building. | Only by a placement, a removal or a road edit's take ([19.3](#193-the-flows)). |
| The book's counters: the next built id; per block key, its release count | `book/built.rs` | **Saved**. | The same events. |
| Block store (`BlockStore`) | `blocks/store.rs`, held by the book | Derived. | At load (from nothing); after every road edit (the rebuilt owners, [3.11](#311-which-blocks-an-edit-touches)). |
| Paint counts per block | `book/free.rs` | Derived. | After a gesture (`blocks_to_count`, `count_block`); for blocks a road edit made. |
| Free parcels of painted blocks, each with its land use, key and the box split's tree | `book/free.rs` | Derived: a cache ([19.4](#194-free-parcels-as-a-cache)). | When stale, by the event's job or by the first reader. |
| The paint session (`PaintSession`) | `nodes/sim/paint.rs` (new), held by `SimCore` | Not state: a gesture in progress. | |
| The building's land | `Building::parcel_id`, read through `LandId` ([19.5](#195-ids-keys-and-seeds)) | Saved, as today's column. | Placement and removal. |

**Rule of access.** Every routine that reads or writes the book first calls
`adopt_pending_cell_lots`, which adopts the book's pending job too (W1 puts that call at the top
of the function, before its early return), so no call site is added. The scheduler's
declarations name the book as `state::ZONING` until `PARCEL-12` renames the bit.

### 19.3 The flows

**A road commit.**

1. `commit_road_in_pool` installs the roadbed (today's code).
2. `publish_road_tool_view_with` takes the rebuilt owners (today's code) and hands them to
   `ParcelBook::note_rebuilt`, which merges them into the book's pending marks. `O(owners)`.
3. `commit_tail`, beside the cell-lot job: `SimCore::spawn_book_work` moves the book's contents
   (store, raster, built parcels, cache) into a `PureJob` (`O(1)`) with the published view's
   graph and roadbed, as the cell-lot job takes them; the book keeps only its pending marks.
   No other writer exists while it runs: every editor path, the bridge's paint calls, a save and
   the frame adopt first; a load or new world drops the job with the book it replaces.
4. The job: `BlockStore::note_rebuilt` with the marks, `BlockStore::update` (`O(edit)`,
   [3.12](#312-performance-contract)); the changed keys (new, gone, other outline) from
   `last_made`; for each, the paint counted again; the painted ones among them cut again
   ([19.4](#194-free-parcels-as-a-cache)), in parallel; gone blocks' entries dropped. Bound: the
   update plus the cut of the changed painted blocks.
5. Adoption: the frame after the commit, or the first adoption point before it, takes the result
   (a wait outside the pools, as `thread.rs` and `frame.rs` wait for the cell lots, whose
   completion W1 makes cover this job too) and moves the contents back: `O(1)`. Marks noted
   while they were away are applied in place then.
6. Paint is never written: paint under new road land stays and counts nowhere, since that land is
   in no block (section 2).

**Any other road edit** (undo, bulldoze, no-build flag, class, in-place edits). Step 2 runs; the
update and the cut of step 4 run in place at once, since `copy_graph` is false there, as parking
reconciles in place on that path. A no-build change also calls `BlockStore::note_edge` from
`set_no_building_spawn_internal` (`nodes/sim/editing.rs`), which sets the flag. `O(edit)`.

**A paint gesture** (bridge calls of [19.7](#197-the-bridge-and-the-tools)).

1. `begin`, `move_to`: `PaintSession` on the live raster, the roadbed's land
   (`RoadbedLand::new`) and the blocks near the press (`PaintBlocks` on the store), under the core
   lock, as today's cell tool. Each move returns the preview's changes. Bounds of section 2.
2. `commit`: `PaintSession::commit(raster)`; the changes go on the shared undo stack (a `paint`
   field of `SimulationSnapshot`); `ParcelBook::note_paint(changes)`: `blocks_to_count`, then
   `count_block` for each. A block whose majority is unchanged has each parcel's land use read
   again (`rect_centre_texel`, `O(parcels)`); a block whose majority changed, or that became
   painted, is stale and is cut by a job started here (step 3 of the commit, the same adoption).
   **As built (round W2):** cut in place at once, in parallel, not by a job
   ([19.14](#1914-as-built-round-w2), decided for review); the rectangle centres are kept with
   the cut, so the re-read is one raster read a parcel.
3. A built parcel whose land use is now another, or none, is reported to growth (the grace of
   today's incompatible repaint, `G3`).
4. Undo and redo: the record's changes applied backwards or forwards, then step 2's
   `note_paint`. The session's own history is not used in the game.

**A growth hour.**

1. Setup, at each zone slot (`scan_with`): beside the cell scan, `collect_parcel_spawn_candidates`
   (allocator, new) runs over the painted blocks' free parcels zoned with the slot's zone type, in
   parallel by block, stale blocks cut first. Per free parcel, the legal assets whose need fits
   (`rect_fit` at the frontage, `rect_any` at a dead end) and one preferred by today's tuple with
   the parcel's land id and generation. An asset whose need fits no single free parcel of the
   block is offered the one plot `pick_plot` gives (`pick_node`, `pick_strip_plot`). `O(free
   parcels + joined requests)`, as the cell scan is `O(lots)`.
2. Candidates sort with the cells' by `from_resolved`: each carries the edge, side and place of
   its frontage, read from the block's street edge ([19.5](#195-ids-keys-and-seeds)).
3. Planning, admission and the queue are today's. The pass reads the book and writes nothing in
   it, so no `journal_*` hook is added and the books' fingerprints are unchanged.
4. A queued spawn at its minute: its land id is read again. A free parcel key is looked up in its
   block's free parcels now (the block cut first if stale); a key no longer there rejects the spawn
   as `ParcelUnavailable`, as a retired lot does today. A found one is placed
   ([19.5](#195-ids-keys-and-seeds)): the built parcel is recorded, the block made stale. So the
   block's free parcels are read again after each building (open question 15).

**As built (round G2, [19.21](#1921-as-built-round-g2)):** steps 1 to 4 as written, but: a
candidate's edge, side and place are its attachment's by projection (18.2), not the block's
street edge; a joined plot's candidate names the free key of the plot's first parcel, and at its
minute the plot is found again by the asset's need; no block is ever stale (W2); the order gained
a parcel's place along its edge, which is 0 for every lot.

**A building removed** (clearance, demolition, expired compatibility, a road's take): the
removal's `VacatedLot` path calls `ParcelBook::release(id)` for a built parcel: the record goes,
the block's release count advances, the block is stale. A road's take removes the building and
releases its parcel in the same edit (`PARCEL-10`; as built in round R1, [19.25](#1925-as-built-round-r1):
released at once, its blocks kept for the undo). **As built (round W2):**
`ParcelBook::add_built(record)` and `ParcelBook::release_built(id)` cut the painted blocks the
parcel shares land with again at once, in place; a release advances the count of each of those
blocks ([19.14](#1914-as-built-round-w2)).

**A load.** The raster and the built parcels are read; the store is made from nothing (round B5:
40 ms on one worker, 10 ms on eight for the benchmark city); every painted block is counted and
cut, in parallel; the built parcels are checked: each inside one block's land and overlapping no
other, else quarantined as today's zoning load quarantines lots (`save/world.rs`). Load time is
reported, not a bar.

**As built (round S1, [19.22](#1922-as-built-round-s1)).** In `load_from_sqlite`, once the
roadbed is built from the loaded graph: the tables read and checked (`save/parcels.rs`); the
store made from nothing (`ParcelBook::from_roads`); the built parcels put back under their ids
(`ParcelBook::restore_saved`), each checked to lie in a block of the store and to overlap none
put back before it; every building on a built parcel given the pose of its saved rectangle and
indexed by its built id (`attach_buildings`), before the derived transforms. In
`apply_loaded_simulation`, once the live asset registry is in the allocator: every building's
land told (`BuildingAllocator::tell_book`, which cuts nothing while no block is cut), then every
painted block counted and cut once (`ParcelBook::cut_loaded`), in parallel, before the warm
planning reads the free parcels. A bad built parcel **refuses the load** with its reason rather
than being quarantined: the running game writes none, and today's quarantine removes the
building before the parking is loaded, whose places of that building then fail the parking check
(a finding about the zoning lots' quarantine too). A built parcel no building stands on is
dropped.

**An idle tick.** Nothing is noted, no job, no cut, no allocation: the store's own clause
([3.12](#312-performance-contract)) and the same counters on the book over a populated day.

### 19.4 Free parcels as a cache

- **Keyed** by block key. An entry holds the block's paint counts, its cut (`PaintedCut`: land
  use, parcels, each parcel's land use), each parcel's key, and for the box split the tree that
  joined plots read (`box_split_tree`).
- **Invalidated** by: the store reporting the block new, gone or changed; a gesture changing the
  block's majority; a built parcel of the block added or released. A gesture that leaves the
  majority re-reads the parcels' land uses only.
- **Cut** by `cut_painted` on the block's split input: the block for the strips, its roots for
  the box split (the reach rule of [3.10](#310-deep-blocks-under-the-box-split), round C2's one
  function, which `paint/zone.rs` calls once that round merges). Where: in the road commit's job,
  in a paint commit's job, or by the first reader of a stale block (a queued spawn's re-read, the
  setup). Nothing is cut for an unpainted block.
- **Memory**: the parcels' polygons and the tree, about 30 parcels a block on the benchmark city
  (20,731 house parcels in 630 blocks); measured by W2 with a record-only heap capture.
- **By place**: the store's list of blocks per 512 m world cell (`PaintBlocks::blocks_in_chunk`,
  which W1 adds to the store's chunk index, [3.13](#313-what-paint-reads)), the outline's inside
  test, then the block's parcels. No new spatial index.
- **As built (round W2, [19.14](#1914-as-built-round-w2)).** Every event cuts its blocks itself:
  a road commit in its job, every other road edit in place, a gesture and a built parcel added
  or released in place at once. So no block is ever stale and every read is `&self`; "the first
  reader of a stale block" is not needed. The built parcels of a block are found by a cell index
  of the built parcels (`BuiltParcels`, derived) and the exact overlap test, so the store's blocks
  stay free of them.

### 19.5 Ids, keys and seeds

**`LandId`**: one `u64` names a building's land in every place today's `parcel_id` stands (the
building, the demand plan and queue, the applicant seed, the yard tables, the selection hash).
Three ranges, decided by the two top bits: a zoning `ParcelId` (a counter from 1,
`zoning/parcels/store.rs`), a built parcel id (`1 << 62` plus the book's counter), a free
parcel key (`1 << 63` plus 63 bits of `mix(block key ^ geometry hash of its polygon)`). In Rust
it is an enum with one encoding, so no saved column changes meaning and no table gains a column.
`PARCEL-12` drops the zoning range. **As built (round G1a, [19.16](#1916-the-audit-of-parcel_id-round-g1a)):**
`LandId` in `allocator/parcel_land.rs`; the book's built parcel id is its counter from 0, and the
land id is `LandId::built(id)`, the counter under `1 << 62`; a free parcel key does not fit the
save's signed columns as they are written today (S1 stores its bits).

- **Free parcel key**: a function of the block key and the polygon, so the same in a loaded game;
  a joined plot's key is that of its polygon. **As built (round G2, [19.21](#1921-as-built-round-g2)):**
  the land a growth candidate names on a joined plot is its first parcel's key, which the book
  indexes; the plot's own key stays the built parcel's record's. The cache maps keys to blocks; a key already held
  by another free parcel (a hash collision, as block keys can collide, 3.13) is not offered, so
  the rule stays exact.
- **Generation** of a free parcel: its block's release count, so a building cleared from a block
  lets its land draw another asset (today's `build_generation`, `RENDER-08`). A built parcel keeps
  the generation it was built under.
- **Frontage**: the street edge of the block outline that the need's rectangle stands at gives the
  building's `edge_idx`, side and place along the edge. The block maker knows it (a section's owner
  and its arm, `blocks/chains.rs`) and does not give it out yet: W2 adds it to `RoadBlock`. **As
  built (round W2):** `RoadBlock::frontage`, one `Option<Frontage { edge, side }>` per outline
  edge, `Some` for every street edge ([19.14](#1914-as-built-round-w2)). The place along the edge
  is the pose's (G1). **As built (round G1b, then G1c):** the building's road comes from the
  projection of 18.2, not from the block; round G1c removed `RoadBlock::frontage`, which nothing
  read ([19.20](#1920-as-built-round-g1c)).
- **Pose**: the need's rectangle where `rect_fit` found it, the asset placed in it by
  `PlotNeed::place` (`assets/asset/plot_need.rs`); the rest of the parcel is its yard. This is
  stage 1 of [section 18](#18-the-plot-inside-a-parcel), built in G1 because growth needs it.
- **Built land of a block**: built parcels, and every building not on a built parcel (explicit
  sites, fields, extraction areas, and while cells live their buildings) as built land with id 0,
  its site's lot cut to the block. **As built (round G1b, [19.19](#1919-as-built-round-g1b)):**
  taken land, kept by the building's handle with no built id (built ids start at 0), its lot's
  rectangle and its field or extraction area's polygon, cut to each painted block less its built
  parcels at every cut.

### 19.6 The save

One `SAVE_VERSION` step, taken by round S1 alone (`save/schema.rs`, `save/mod.rs`, a new
`save/parcels.rs`, `nodes/sim/save_load.rs`):

| Table | Rows |
| --- | --- |
| `parcel_paint_chunks(cell_x, cell_z, texels BLOB)` | One per held chunk, ascending: its 32,768 bytes as the raster keeps them (four bits a texel). Load refuses a wrong length or a value above 11 and recounts the chunk. |
| `parcel_built(parcel_id PRIMARY KEY, polygon BLOB, land_use, build_generation)` | One per built parcel, by id: the polygon as little-endian `i64` pairs in world millimetres, counter-clockwise from its smallest vertex. |
| `parcel_blocks(block_key PRIMARY KEY, releases)` | Blocks with a release count above zero. |
| `parcel_state(singleton, next_built_id)` | The counter. |

Nothing else changes form: buildings, the demand plan and queue, the planning setup and the
yards keep their `parcel_id` columns, holding a `LandId`. A free parcel key has its top bit set:
the buildings' and the queue's columns are written through `i64::try_from` and `u64_to_i64`
today, which refuse it, so S1 writes the bits (`raw() as i64`, read back `as u64`) as the yard
tables already do (round G1a, [19.16](#1916-the-audit-of-parcel_id-round-g1a)). No free parcel, block, count or job is
saved. **Two steps** would be needed if the paint were saved before growth on parcels (`PARCEL-09`
part 2 alone); the plan avoids it by not offering the paint tool to the player before S1
([19.8](#198-coexistence-stages)).

**As built (round S1, [19.22](#1922-as-built-round-s1)): format 135**, one step from 134, in
`save/parcels.rs`. Five tables, written by ascending key:

| Table | Rows |
| --- | --- |
| `parcel_paint_chunks(cell_x, cell_z, texels BLOB)` | As planned: one per held chunk, its 32,768 bytes (`PaintRaster::chunk_bytes`). |
| `parcel_built(parcel_id PRIMARY KEY, polygon BLOB, land_use, build_generation, site BLOB)` | As planned, and the **placing rectangle** (`SavedSite`: the block's origin, anchor, direction, `along`, `across`; eight little-endian `i64`, 64 bytes; `NULL` for a parcel recorded without one), which the plan's table missed. The polygon is written as the record holds it, vertex for vertex; a load refuses one of fewer than three vertices, not counter-clockwise or off the world. Ids are the book's counter from 0, never reused: ascending `parcel_id` is the order of building (section 15, row 15). |
| `parcel_blocks(block_key PRIMARY KEY, releases)` | As planned; the key as its bits. |
| `parcel_state(singleton, next_built_id, owner_slots)` | The counter, and supply's slot count (below). One row in every save. |
| `parcel_supply_owners(slot PRIMARY KEY, free_key, land_use)` | **New**: supply's owner slots of free land (round G2, `supply/parcel_owners.rs`), each held slot with its free key (as its bits) and land use. A slot depends on the order keys came and went, which a load cannot read from the book, and supply's prepared rows are sorted by owner. |

The land id columns (`buildings.parcel_id`, `pending_demand_spawns.parcel_id`,
`demand_hour_plan.parcel_id`) and `buildings.applicant_seed` (a parcel building's seed is the free
key it was placed from, top bit set) are written as their bits (`bits_to_db`, read back by
`bits_from_db`); the planning setup's blob and the yard tables already held raw `u64`s. No other
column changed.

### 19.7 The bridge and the tools

| Call (`nodes/simulation_node/paint_api.rs`, new; core side `nodes/sim/paint.rs`) | Does |
| --- | --- |
| `paint_begin(tool, value, radius_m, at) -> Dictionary` | Adopts first; `PaintSession::begin`. Returns the preview's changes as packed texels and values, by chunk. |
| `paint_move(at) -> Dictionary` | `move_to`; the same return. |
| `paint_commit() -> int`, `paint_cancel()` | Commit as in [19.3](#193-the-flows), returning the texels written, or -1 when the paint changed under the gesture (built as an integer, [19.15](#1915-as-built-round-t1)); cancel. Which events cancel stays the bridge's matter (section 2): the tool script sends escape, right-click, a change of tool or setting and a release over the interface as `paint_cancel`, as today's cell tool does. |
| `paint_values() -> Array` | The twelve values with their names, colours and icons; a land use without stock greyed as today (`stocked_zone_profiles`). |

As built in round T1: the calls' arguments and return in [19.15](#1915-as-built-round-t1).

| Call (`nodes/simulation_node/parcel_draw_api.rs`, new; `nodes/sim/render/paint_mask.rs`, new) | Does |
| --- | --- |
| `try_get_parcel_paint_chunk_states(chunks)`, `try_get_parcel_paint_chunk(x, z)` | A chunk's revision; its 256 by 256 values as one byte each. Nothing while the book is in a job (the "try" of today's cell chunk calls). |
| `try_get_parcels_in_chunk(x, z)` | The free and built parcels of the blocks in the chunk: packed polygons, land use, built or free. |

**As built (round T2, [19.17](#1917-as-built-round-t2)):** chunks are the ground mask's render
chunks; beside these, `try_get_parcel_draw_epochs` (the book's change gates),
`try_get_parcel_paint_preview` (a gesture's preview over the committed paint),
`get_parcel_paint_palette`, `try_get_parcel_chunk_states` (the parcels' revisions), and
`debug_parcel_paint_fill` for tests; `try_get_parcels_in_chunk` also gives the outlines as line
quads on the graded ground. Round T2b adds `try_start_parcel_outlines` (the plan under the core,
the heights in a `ParcelOutlineJob` laid off it) and a ground revision to the parcels' states.

GDScript, new: `tools/paint_tool.gd`, `ui/paint_controls.gd` (T1),
`renderers/parcel_paint_overlay.gd`, `renderers/parcel_outlines.gd` (T2). Edited: the ground
include `shaders/zoning_ground.gdshaderinc` gains a second texture array for the paint (T2);
the palette and the input routing (`ui/zoning_panel.gd`, `ui/main_ui.gd`,
`core/input_manager.gd`) only in round X. As built in round X0
([19.18](#1918-as-built-round-x0)): the paint is a mode of the Zoning tool with a tile of its own
in the Zoning palette; the scene's nodes are made by the input manager. Today's cell and parcel tools, their overlays and their
calls are left as they are and keep working beside the paint.

### 19.8 Coexistence stages

**No switch** (decided for review; the user's question 4 in 19.12). Both systems run in every
city. Each sees the other's buildings as taken land: the parcels by the rule of built land with
id 0 ([19.5](#195-ids-keys-and-seeds)); the cells by today's overlap test of flat supports,
unchanged. Where both are painted, the building placed first wins and the other system's offer
there is refused at placement. The alternative, a per-world choice of land system made at a new
game and saved, is a feature flag: it would be read by growth's setup, the palette and the
overlays, and removed by `PARCEL-12`.

| Stage | After | The player, with parcels | Cells |
| --- | --- | --- | --- |
| 0 | today | nothing | everything |
| 1 | W1, W2 | nothing: blocks and free parcels are kept in the running game, unseen | everything |
| 2 | G1 to G3, T1 to T3, R1 | nothing in the palette; tests paint and grow, the agent tools put a building on an exact plot | everything |
| 3 | S1, X | paints (brush, fill, stroke, keep empty, park), sees paint and parcels; buildings grow on painted parcels; saved | both palettes live |
| 4 | `PARCEL-12` | everything | removed |

### 19.9 Build plan

Rounds of two to three hours for one agent. Two lanes; the rounds of one row run side by side.
Timing levels by `simulation.md`'s path rule: `simulation/parcels` is unlisted and so F.

| Step | Lane A | Lane B |
| --- | --- | --- |
| 1 | W1 | (round C2, the reach rule, ends) |
| 2 | W2 | T1 |
| 3 | G1 | T2 |
| 4 | G2 | T3 |
| 5 | G3 | R1 |
| 6 | S1 | |
| 7 | X (with the user) | |

| Round | Content | Owns | Depends on | Tests and bars | Level | User |
| --- | --- | --- | --- | --- | --- | --- |
| W1 (`PARCEL-06` B6) | `ParcelBook` in `SimCore` with the store, an empty raster and empty built parcels, and the calls the later rounds make (`note_paint`, the free and built parcels' reads), with the least bodies; the tap; the job and its adoption; load and new world; `blocks_in_chunk` and the changed keys in the store. | `core/state.rs` (the field), `core/road_tool_context.rs`, `core/road_commit.rs`, `core/lot_adoption.rs`, `core/thread.rs`, `core/frame.rs`, `sim/save_load.rs`, `sim/world_definition.rs`, `sim/editing.rs` (no-build tap), `parcels.rs`, `parcels/book.rs`, `book/`, `blocks/store.rs` | C2 merged | Test builds compare the store with blocks from nothing at every adoption; idle over a populated day (0 calls); the adoption timed (the open clause of 3.12); the commit's products bitwise equal with the job and in the commit. | F | no |
| W2 (`PARCEL-06`, `PARCEL-09`) | The free-parcel cache: counts, cut, land use per parcel, keys, tree, staleness, the jobs of a paint commit; the frontage's edge and side in `RoadBlock`. | `book/free.rs`, `blocks.rs`, `blocks/` but `store.rs`, `paint/zone.rs` | W1 | After any mixed list of road edits, gestures and builds, the cache equals cutting from nothing; cost follows the edit (counters at three backgrounds); memory per block. | F | no |
| T1 (`PARCEL-09` part 2) | The paint tool: session in the core, commit, undo record, `note_paint`; bridge; tool script; a Godot test of the cancel events. | `sim/paint.rs`, `core/snapshot.rs`, `sim/undo.rs`, `simulation_node.rs`, `simulation_node/paint_api.rs`, `godot/scripts/tools/paint_tool.gd`, `ui/paint_controls.gd`, its Godot test | W1 | Preview equals commit through the bridge; undo and redo restore the raster's hash; a gesture recounts only its blocks; the lock wait of a pointer move measured. | F | no |
| G1 (`PARCEL-08`) | `LandId`; placing an asset on a free parcel or joined plot (pose, frontage); built parcels recorded and released; built land with id 0; the audit of every `.parcel_id` reader. | `allocator/placement.rs`, `allocator/lifecycle.rs`, `allocator/mod.rs`, `allocator/index.rs`, `allocator/parcel_land.rs` (new), `book.rs`, `book/built.rs`, and every other reader of `.parcel_id` the audit changes (none of T2's files) | W2 | Place and remove in any order: both checks clean, built parcels byte for byte, other free parcels as section 9 says; a cell building is built land. | F | no |
| T2 (`PARCEL-09` part 2, `PARCEL-11`) | Drawing: the paint per chunk, its preview, free and built parcels. | `sim/render/paint_mask.rs`, `simulation_node/parcel_draw_api.rs`, `simulation_node.rs`, `renderers/parcel_paint_overlay.gd`, `renderers/parcel_outlines.gd`, `shaders/zoning_ground.gdshaderinc` | T1, W2 | Uploads follow changed chunks only; idle uploads nothing; within the ground mask's budgets (`zoning.md` section 9). | F | visual, at X |
| G2 (`PARCEL-08`) | Growth reads parcels: candidates, joined plots, sort, queued spawns and their re-read, site rows' owners, diagnostics; the order of requests measured (open question 6). | `economy/demand/building_actions.rs`, `demand/queued.rs`, `demand/supply/site_rows.rs`, `allocator/placement.rs` | G1 | A painted test city grows; the engine's determinism tests pass; a pass's book fingerprints unchanged; cells' growth unchanged where nothing is painted. | F | no |
| T3 (`PARCEL-11`) | Yard on a parcel (hedges on its edges, planting), green land in no parcel, the first planting of parks, the pad within the need's rectangle; a refused site's reason shown. | `allocator/yard.rs`, `allocator/site/derive.rs`, `simulation_node/vegetation_api/` | G1 | Every building kind on slopes (yards, pads); green land is derived and unsaved. Built 2026-12-06, for review ([19.23](#1923-as-built-round-t3)). | F | visual, at X |
| G3 (`PARCEL-08`) | Lifecycle: grace after a repaint, level changes on the same parcel, the redevelopment reroll, the missing-asset path (`BUILD-08`), freight gates, walls that meet a road, corner parcels; agent tools put one building on an exact plot. | `allocator/lifecycle.rs`, `economy/demand/viability.rs`, `core/street_scene.rs`, `sim/game_cli/` | G2 | Each inventory row of `PARCEL-08` with a test. Built 2026-12-07, for review ([19.24](#1924-as-built-round-g3)). | F | no |
| R1 (`PARCEL-10`) | Road edits over built parcels: the take, the preview's count, the hover's land, bulldoze, undo restoring built parcels; paint untouched. | `core/road_edit_plan.rs`, `core/road_tool_land.rs`, `core/snapshot.rs`, `sim/undo.rs`, `sim/editing.rs` | G1, T1 | The road-over-zoning rows of the inventory with tests; locality check of road edits (K22). Built 2026-12-07, for review ([19.25](#1925-as-built-round-r1)); the K22 timing and the tools' drawing of the outlines left. | F (K22 rows) | no |
| S1 (`PARCEL-08`, `PARCEL-09` part 2) | The save of 19.6 and the load of 19.3. | `save/schema.rs`, `save/mod.rs`, `save/parcels.rs`, `sim/save_load.rs` | G3, R1 | A game saved after road edits, paint and growth continues with the same free parcels and the same growth as the running one; refused saves of other formats. | F | no |
| X (`PARCEL-09` part 2) | The paint in the palette beside cells, the overlays in the scene, the agent tools' parcel queries. | `ui/zoning_panel.gd`, `ui/main_ui.gd`, `core/input_manager.gd`, the main scene, `sim/game_cli/` | S1, T2, T3 | Godot tests; the user plays. | F | **yes** |

**Shared files, in order** (no two rounds of one step touch the same file): `core/state.rs`:
W1 only. `parcels.rs`, `book.rs`: W1, then W2, G1. `simulation_node.rs`: T1, T2. `core/snapshot.rs`
and `sim/undo.rs`: T1, then R1. `sim/editing.rs`: W1, then R1. `allocator/placement.rs`: G1, then
G2. `allocator/lifecycle.rs`: G1, then G3. `sim/game_cli/`: G3, then X. The save's files: S1 only.
R1 removes buildings through the allocator's existing removal routines and does not edit
`lifecycle.rs`.

**The inventory of section 17, row by row** (rows of other phases only are left out):

| Row | Round |
| --- | --- |
| Legality | G2 |
| Parcel tool; "Free" parcels; cell tool; gesture rules in GDScript | T1 (stroke, keep empty, gestures and cancel in Rust), X |
| Cell generation; paint pins geometry; deferred lot plans; performance contracts | W1, W2 |
| Lots from painted cells (the order of free parcels) | W2 (cut order), G2 |
| An asset that changes its lot | G3 |
| A building keeps exactly its plot | G1 (whole parcel), T3 (yard) |
| Released lots | G1, R1 |
| Parcel id as identity and seed | G1, G2 ([19.5](#195-ids-keys-and-seeds)) |
| Corner lots, walls that meet a road, hedges | G3, T3 |
| Freight gates | G3 |
| Explicit sites, fields, extraction areas | G1 (built land), R1 |
| Roads take zoned land; re-lay with inherited paint | R1 |
| Split, merge and reversal of a road | W1 (keys), R1 (the building's edge kept by today's attachment repair) |
| Which road sides zone | W1 (no-build tap), R1 (`sidewalk_under_door`) |
| Terrain | G2 (the site solver decides), T3 (the reason shown) |
| Allocator and demand | G2, G3 |
| Save | S1 |
| Ground mask | T2 |
| Demolition outlines | R1, T2 |
| Road tool: land for hovers | R1 |
| Agent tools | G3, X |

**An early look before growth (the user, 2026-12-06).** The user sees the paint first and the
whole of it later: after W1, W2, T1 and T2 a round X0 puts the paint tool in the palette and the
overlays in the scene, so that land can be painted and its parcels seen. Nothing grows on parcels
yet and the paint is not saved: until S1 a save and load gives the city back without its paint.
X0 owns what X owns of the palette, the input and the scene; X then adds what is left (growth
shown, the agent tools' parcel queries) and the pictures of section 18's visual options. What
the user says of the tool's feel at X0 (the brush at roads, the dead band, block fill, the
stroke's depth, how a block's cut shows) is taken up in lane B beside lane A's rounds. Built in
round X0, [19.18](#1918-as-built-round-x0).

**The rounds of [section 18.8](#18-the-plot-inside-a-parcel) in this plan.** Section 18 was
designed at the same time as this plan and names its build rounds 11a to 11f; they are these
rounds, not more of them:

| Section 18's round | Here |
| --- | --- |
| 11a, the pure pose function (`parcels/place.rs`) | A round of its own before G1; it needs only the kernel, so it runs in lane B while W1 runs. |
| 11b, placing on a parcel: slot, verge check, street attachment | G1. |
| 11c, attachment after road edits and at load, caches, the refusal reason | G3 (lifecycle, caches, agent tools), R1 (road edits) and S1 (load). |
| 11d, planting on painted land | T3. |
| 11f, drawing | T2, built on the shared basis with the option of each row that is recommended to try first. |
| 11e, pictures of every visual option | Made for X: the user chooses from them, and what T2 and T3 drew by default is changed to the choice. |

### 19.10 What `PARCEL-12` needs from these rounds

The removal then deletes rather than rewrites: `LandId`'s zoning range and its readers; the cell
scan in `scan_with` beside the parcels'; the cell tool and overlays beside the paint's; the
zoning half of `adopt_pending_cell_lots` (then renamed). The rule of built land with id 0 and the
book need no change. G2 leaves a fixture that paints and grows a city, from which the benchmark
and frozen-stock cities are made again.

### 19.11 Risks, open and decided for review

**Risks.**

1. `Building::parcel_id` has 135 readers in 32 files; many take a non-zero id to name a zoning
   parcel (yards skip id 0, `allocator/yard.rs`). G1's audit is a large part of its round; it may
   need a second. Done in round G1a ([19.16](#1916-the-audit-of-parcel_id-round-g1a)): 115 class
   entries in 33 files, 21 of them zoning lookups that G1b gives a parcel answer.
2. Prepared site rows number their parcel owners by zoning storage order
   (`supply/site_rows.rs`); free parcels need owners of their own with an exact change log, or
   every placement rebuilds every row. Answered in round G2 ([19.21](#1921-as-built-round-g2)):
   a slot per free key, kept while the key stands, with a log of the slots that changed.
3. An explicit site, field or extraction area across a 512 m cell line of large land lies in two
   blocks and must be cut to each; the cut must keep the built land inside the land.
4. A bridge whose mouths meet (`PARCEL-17`) makes the store rebuild everything at every edit
   ([3.11](#311-which-blocks-an-edit-touches)): in a real city that is a cost cliff, from W1 on.
   Measured in round W1 on the benchmark city ([19.13](#1913-as-built-round-w1)): 16.1 to
   17.1 ms an edit on eight workers, in the commit's job, against 0.4 to 0.6 ms without it; a
   bridge of 24 m between two of the city's two-lane streets is enough, 18 m and 12 m are not.
5. The store's memory (about 20 kB a block) is held in every city from W1 on.
6. Coexistence: cell lots may still be cut over a parcel building's yard; only supports are kept
   apart. Confirmed in round G1b ([19.19](#1919-as-built-round-g1b)): cell paint and lots do not
   avoid a parcel building's parcel; a cell building whose pad would overlap its pad is refused.
7. Block outlines across platforms ([3.14](#314-decided-for-review-and-open), open): a save moved
   between platforms could cut other free parcels; built parcels are saved and do not move.
8. Not read in this round: how vegetation is kept off lots and yards today (T3 reads it first;
   read in round T3, [19.23](#1923-as-built-round-t3): wild plants keep off pads, paving, roads,
   fields and water by the clearance test of every fetch, a yard's own plants off walls and
   paving; nothing keeps them off a lot's or a parcel's lawn but the rule of 18.4);
   whether `set_no_building_spawn_internal` rebuilds any roadbed piece (W1 reads it; the store's
   `note_edge` covers it either way). Read in W1: it rebuilds none; `note_edge` is called.

**To measure before the choice is safe**: the paint move's wait for the core lock under a loaded
frame (T1; a published view as the road tool's if it shows); the cut of a fill over many blocks
(W2: job or in place; measured and built in place, [19.14](#1914-as-built-round-w2)); growth's setup with a whole city painted against the cell scan (G2); the
mix of plot sizes from joining in today's order (G2, open question 6).

**Decided for review** (each can change without touching the split):

1. The job owns the book's contents while it runs; every reader and writer adopts first. Other
   options: hand the job the changed entries as a value (3.11), or copy the store (1 to 3 ms,
   does not follow the edit, 3.12).
2. One `u64` with three ranges for zoning lots, built parcels and free parcels, so the save
   steps once and no table gains a column. Other option: a land kind column in four tables.
3. A free parcel's generation is its block's release count, saved per block key. Other options:
   one city-wide counter (any release anywhere rerolls every free parcel's asset); none (a
   cleared building's land draws the same asset again).
4. The paint session runs under the core lock, as today's cell tool. Other option: the road
   tool's published view, which needs a copy of the raster.
5. Paint undo is a record on the shared undo stack (see the user's question 5).
6. The site's placement in a parcel (stage 1 of section 18) is built in G1, before the rest of
   `PARCEL-11`, because growth needs a pose.
7. Free parcels are cut in the event's job or by the first reader, never on the frame's
   adoption. As built (W2): in the road commit's job, or in place at once for every other event;
   never on the frame's adoption.

### 19.12 Questions for the user

Shortest first, each with a recommendation.

1. **Where the stages land.** Answered (the user, 2026-12-06): each round merges into `parcel`,
   and `parcel` stays away from `dev` until the user is sure it works; no merge at stage 1.
2. **How paint is drawn** (a visual choice, not decided): the palette's colours as a tint on the
   ground, shown with the paint tool and the zoning view. Recommended to try first; shown side by
   side at X.
3. **The parcel preview while painting** (a visual choice, not decided): live at every pointer
   move, or once the pointer rests. Recommended to try: paint live, parcels when it rests. Built
   to try in round X1, the rest 0.3 s (`paint_tool.gd` `REST_S`; [19.27](#1927-as-built-round-x1)).
   Waiting for the user's play.
4. **A switch between the two systems.** Answered (the user, 2026-12-06): none; both run in
   every city until `PARCEL-12` ([19.8](#198-coexistence-stages)). The cells that roads generate
   are unzoned until painted with the cell tool, so they claim no land from parcels. Whether the
   cell tools are left out of the palette on the branch from round X is decided at X.
5. **Paint and the one undo.** Answered (the user, 2026-12-06): Ctrl+Z takes back the last edit
   of any kind, a paint gesture included, as cell paint does today.
6. **`PARCEL-12` starts only on the user's word** (the user, 2026-12-06): the removal of the old
   zoning is not begun, in any part, before the user has confirmed it.

### 19.13 As built: round W1

**Round W1 (`PARCEL-06` B6, 2026-12-06, branch `parcel-w1`, for review).** The book is in the
running game; nobody sees it (stage 1 of [19.8](#198-coexistence-stages)).

| Thing | Where |
| --- | --- |
| `ParcelBook`: the store, an empty `PaintRaster`, empty `BuiltParcels` (`book/built.rs`: records by id, the next id, releases per block key), the marks noted since the store last read them, counters | `simulation/parcels/book.rs`, `book/built.rs`; the field `SimCore::parcels` (`core/state.rs`) |
| The tap | `publish_road_tool_view_with` (`core/road_tool_context.rs`): the rebuilt owners it takes are handed to `ParcelBook::note_rebuilt` before parking reads them; on every path but a commit's (`copy_graph` false) `ParcelBook::update_in_place` follows at once |
| The job | `commit_tail` (`core/road_commit.rs`), after the cell-lot job's spawn: `ParcelBook::spawn` with the publication's graph and roadbed |
| Adoption | `SimCore::adopt_pending_cell_lots` calls `adopt_parcel_book` first, before its early return (`core/lot_adoption.rs`); the frame waits for the job outside the pools (`parcel_book_completion`, `frame.rs`), so does the sim thread outside the core lock before a tick (`thread.rs`) |
| Load, new world | `ParcelBook::from_roads` in `apply_loaded_simulation` (`sim/save_load.rs`) and `reset_to_blank_world_runtime` (`sim/world_definition.rs`): the store from nothing; the replaced book drops a running job |
| No-build flag | `set_no_building_spawn_internal` (`sim/editing.rs`): `note_edge`, then the update in place |
| Store | `blocks/store.rs`: `blocks_in_chunk`, `block`, `changed_keys`, and `PaintBlocks` for the store |
| Tests | `core/lot_adoption/tests.rs` |

**Where the plan was wrong or silent, and what was built instead.**

1. *The marks* (19.3, step 2). The plan merges the rebuilt owners into "pending marks"; the
   store's own mark type is private to `parcels/blocks/` and `blocks.rs` was not this round's
   file. The book keeps the roadbed's own record (`RebuiltOwners`), with the nodes at each
   noted edge's two ends added when the edge is noted, in the graph of that edit: the store
   marks the node pieces at a rebuilt edge's ends (3.11), and it may read the marks later, in a
   graph a later edit has changed. Marking more pieces than an edit changed costs their read
   and changes nothing.
2. *One completion* (19.3, step 5, "whose completion W1 makes cover this job too"). Built as a
   second completion beside the lot plan's (`SimCore::parcel_book_completion`): `pure_job.rs`
   has no joined completion and is not this round's file. The frame and the sim thread wait for
   both. The book's job does not push the next tick back as a lot plan does (`ROAD-68-G` part
   8): it is a fraction of a millisecond.
3. *A load* (19.3). The store is made from nothing during the load, on the loaded graph and
   roadbed. The roadbed's record of that load says "every owner", and the first publication
   after the load would make the store from nothing again; the book skips that one record when
   the roadbed's generation is the one the store was made from (`made_at`), which nothing but a
   compile changes.
4. *In place only on a compiled roadbed.* An update in place runs only while the roadbed is
   compiled from the graph; otherwise the marks wait for the next publication, which comes only
   when it is. Marks noted while a job holds the store (a publication that did not adopt first:
   `refresh_snapshot_from_core`, the cell tool's apply) wait for the adoption, as the plan says.
5. *Redo.* The game has no road redo (only terrain strokes are redone); the test's list commits
   the undone stroke again.
6. *Risk 8 read.* `set_no_building_spawn_internal` rebuilds no roadbed piece: it sets the flag,
   marks the cell lots, removes the edge's lots and rebuilds entrances. The store is told the
   edge (`note_edge`), as 3.11 says.
7. *The scheduler.* No scheduled system reads or writes the book in W1: the adoption runs in
   `step_frame_observed` before the frame's slots, outside the schedule. No declaration
   changed; `state::ZONING` names the book from the round whose system first reads it (G2).
8. *Keys held twice* (3.13, "keys must be unique"). Two closed blocks with the same corner nodes
   share a key (3.9). `block(key)` and `blocks_in_chunk` leave such a key out, so the paint
   counts neither block (decided for review, below).
9. *Changed keys* (3.13, "another outline"). A key is changed when the blocks that hold it differ
   in anything the split reads (outline, origin, kinds, sides, side keys), not the outline
   alone: free parcels depend on all of it.
10. *The check in test builds* (`ZONE-29`'s form). In debug test builds the store is compared
    with blocks from nothing, whole, with the block indices, after every update in place and at
    the end of every job on the job's own graph and roadbed (`book::check_store`). Release test
    builds hold no check, so the timed runs time none. The tests compare it again on the live
    roads after every adoption.

**Decided for review.**

1. Keys held by two blocks are not offered to the paint (above, 8). Other option: offer the first
   in the store's order; not exact (which block a click fills would depend on entry order).
2. The book's job does not move the next tick (above, 2). Other option: postpone it as the lot
   plan does; the job is short beside a frame.
3. The load's skip by roadbed generation (above, 3). Other option: make the store twice at a load
   (about 10 ms more on eight workers for the benchmark city).

**The record of round W1** (2026-12-06; branch `parcel-w1`, the release test binaries of the
branch point `f4df35f7e` as the control and of the branch; eight workers on the eight
performance cores, under the exclusive timing lock).

*The bars.*

| Bar | Result |
| --- | --- |
| W1-1, the store is blocks from nothing | Met. `the_book_follows_every_road_edit_of_the_game` drives the zoned test city (the cell tests' 800 m grid, every lot built) through the game's own paths: a T split, its undo, the stroke again, a street through a block, its bulldoze, the no-build flag set and cleared, a street made a bridge and a street again, a roundabout and its undo, a road across a world cell line; after each the store equals blocks from nothing, whole, with the block indices of 3.13, and the keys it reports changed are the keys whose blocks changed (exactly where one update read the edit). After a save and a load the store is the running one's, block for block, and follows the next edit. Debug test builds also check after every update in place and every job, in every test of the crate. Three planted faults each failed it: no update in place at the tap, no `note_edge` at the no-build flag, half the changed keys dropped. |
| W1-2, nothing else moved | Met. `nothing_else_moves_with_the_book` runs the same edits on two cities, the book on and off (a test switch): after every edit and four frames the cell claims and generated cells, the cell store's whole state, the lots, the lot queue, the curb alignments, every building's attachment, every entrance, the undo history, the graph's counts, the roadbed's generation, the treasury and the building count are equal. The K22 commit breakdown's `COMMIT_PRODUCTS` (its products two runs must share bitwise) are the same bytes on the control and the branch, all four runs. `cargo test --lib` in debug: 3,905 passed, 0 failed, 308 ignored (the branch point's tests and five new ones, one new ignored); no expectation changed. |
| W1-3, idle is free | Met. The benchmark city (`PopulatedCity::build(30_000)`) stepped for a simulated day with no road edit, 2,700 frames: the book's counters read zero calls before and after (no note, no update, no job, no adoption), and the store's counters did not move, so no code of the store ran and it allocated nothing. In the default suite, 60 frames of the test city likewise. |
| W1-4, the frame pays only the adoption | Met: at most 0.3 us against 0.1 ms. On the benchmark city, 20 commits of each street, each followed by its job's end and the adoption alone: the adoption's median 0.1 us, worst 0.2 us (a street through a block) and 0.3 us (a street out of the city's edge); no mark waited for it, so no update ran in place. The job's own time, off the frame, and its wait are reported apart (below). |
| W1-5, the commit path | Met on the K22 rows the timing runner compares (click to acknowledgement, commit): neither slower, both within the control's spread. Of the records beside them, the click to the routing's adoption reads 0.51 ms later against a spread of 0.44 ms (table below). |
| W1-6, order and threads | Met. `the_book_does_not_depend_on_adoptions_or_workers`: the edits of W1-1 with every job adopted at once on one worker, adopted late (each job sleeps 40 ms and the next edit's own adoption takes it) on eight, and piled up (the marks of all twelve edits read by one update at the end) on eight give the same store, every block and everything `BlockStore::state` lists. `a_load_drops_a_running_job`: a load while a commit's job sleeps drops it; the loaded book is the saved city's, and the job's end changes nothing. |
| W1-7, scope | Met. Only the files of row W1 changed, with the test module `core/lot_adoption/tests.rs` beside `lot_adoption.rs`, and the documents. No `unsafe`, no dependency; the job is a `PureJob` on the background pool. No scheduler declaration changed (above, 7). |
| W1-8, the common gate and `PARCEL-17` | The gate: clippy's warnings are the branch point's set, no new `missing_docs`, the debug suite as above (312 s wall beside a release build), the module's tests 6.0 s. `PARCEL-17` measured, not fixed (below and 19.11, risk 4): while a bridge whose mouths meet stands, one edit costs 16.1 to 17.1 ms on eight workers against 0.4 to 0.6 ms for the same edit without it. |

*W1-5: the K22 commit breakdown at 30,000 residents* (`benchmark_populated_commit_breakdown`,
`METRUM_COMMIT_TIERS=30000`, each binary loading its own commit city, prepared before the session;
one session at 11:03, C B B C, 6 s a run; three commits a run, the median of each run):

```bash
$TEST_BINARY nodes::sim::core::populated_city::routing_benchmark::benchmark_populated_commit_prepare --exact --ignored --nocapture
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 METRUM_COMMIT_TIERS=30000 \
  $TEST_BINARY nodes::sim::core::populated_city::routing_benchmark::benchmark_populated_commit_breakdown --exact --ignored --nocapture
```

| Row, ms | C | B | B | C | Control mean | Branch mean | Control spread |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Click to acknowledgement | 6.227 | 6.238 | 6.163 | 6.367 | 6.297 | 6.201 | 0.140 |
| Commit | 6.195 | 6.204 | 6.108 | 6.337 | 6.266 | 6.156 | 0.142 |
| The first frame after the commit (it adopts the lots and the book) | 11.239 | 10.609 | 11.766 | 10.986 | 11.113 | 11.188 | 0.253 |
| From the click to the routing's adoption | 28.842 | 28.722 | 29.537 | 28.402 | 28.622 | 29.130 | 0.440 |
| The load of the commit city, s | 2.363 | 2.219 | 2.205 | 2.176 | 2.270 | 2.212 | 0.187 |

The runner's K22 rows are the first two; the branch is 0.10 and 0.11 ms faster there, within the
spread. The first frame is 0.08 ms slower in the mean, within the spread. The routing's adoption
reads 0.51 ms later against a spread of 0.44 ms. The book's job runs on the background pool
beside the lot plan and ends before it; the routing rebuild starts when the lot plan ends, so the
job can move that start by at most the workers it took from the plan for its 0.6 to 3.2 ms.
With three commits a run this is not told from noise; it is reported as a miss of this row, not
explained away (the runner's own K22 rows are the two above). The book's job in the K22 runs (its span in the breakdown's job list): 3.1 to
3.2 ms for the first commit after the load (a T split of the border trunk), 0.6 to 1.6 ms for the
others, each over before the lot plan ended, so the frame's wait for it was hidden in the lot
plan's (5.4 to 6.6 ms).

*W1-4 and the load* (`parcel_book_record_on_the_benchmark_city`, the city built in the run):

Built in the run (42 s), eight workers. Per sample the street is committed through the game's
commit, the test waits for the job outside the pools (the wait below: the job's time left after
the commit returned, which the frame, coming a frame later, mostly does not see), adopts it, then
undoes the street.

| 20 samples a street, ms | Job (median; least; 95th; worst) | Wait right after the commit (median; worst) | Adoption (median; worst) |
| --- | --- | --- | --- |
| A street through a block: 61 pieces read, 10 closed blocks made, no cell, 3 keys changed | 1.52; 0.80; 10.3; 11.2 | 0.40; 9.8 | 0.0001; 0.0002 |
| A street of 80 m out of the city's west edge: 23 pieces, 2 closed blocks, 3 cells, 5 keys | 1.99; 0.85; 4.8; 5.5 | 0.94; 4.3 | 0.0001; 0.0003 |

The job runs on the background pool beside the commit's lot plan, both started at the end of
the commit, so its time is not round B5's store alone on one worker (0.28 and 0.80 ms for its
own two streets, drawn by the fixture, which the game's commit draws otherwise: a split with
the game's snapping and clips reads 61 pieces here against 29). The worst samples (10 to 11 ms)
are the job waiting for a worker of the busy pool, not its work: the store's counters are the
same in every sample.

*The store from nothing as a load makes it* (`ParcelBook::from_roads` on the city's roads, 630
blocks): 11.2, 11.7 and 12.0 ms on eight workers. Round B5's 10.3 ms on eight workers for the
store's first update is the same work.

*`PARCEL-17`, risk 4 of 19.11:* a bridge between the middles of two new streets of 60 m in open
land west of the city, drawn into a copy of the city's records with the city's westmost
north-south road as the template (two lanes, kerbside parking), as the store's own test draws
one. At 18 m and 12 m the two mouths do not meet on this road (each node's piece keeps a span
between them); at 24 m they do and the chains stop linking ("a corner where not exactly one
chain ends and one begins"). The store then holds the pure function's result whole and makes
everything again at every edit: three streets through blocks cost 17.1, 16.1 and 16.1 ms each
on eight workers (a full rebuild each), against 0.42 and 0.60 ms for the same streets in a store
without the bridge (the first, 12.6 ms, read every record the fixture's whole re-layout marked,
in both stores). So one such bridge anywhere in a city of this size makes every later road edit
cost the store about 16 ms in the commit's job, off the frame; the adoption stays a move.

### 19.14 As built: round W2

**Round W2 (`PARCEL-06`, `PARCEL-09`, 2026-12-06, branch `parcel-w2`, for review).** The book
keeps the free parcels of every painted block. Nothing is painted in the game yet, so there the
cache stays empty (stage 1 of [19.8](#198-coexistence-stages)); the tests paint through the
book.

| Thing | Where |
| --- | --- |
| The paint's cut | `paint/zone.rs`: `cut_painted(raster, road_block, counts)` cuts the blocks of `split_input` (`blocks::split_blocks`, the same blocks `split_road_block` cuts), root by root, then appends the block's built parcels. Under the box split each root keeps its tree (`box_split_tree`, its parcels moved into the cut's list) as a `CutRoot` with the root's `Block` and its first parcel. Beside each parcel: its land use (`zoned`) and the texel at its rectangle's centre (`centres`); `reread_zoned` reads the land uses again from the centres. `free` counts the free parcels, which come first. |
| The frontage (removed in round G1c, [19.20](#1920-as-built-round-g1c): nothing read it, and its edge ids cost the store its locality) | `RoadBlock::frontage` (`blocks.rs`): per outline edge `Option<Frontage { edge, side }>`, `Some` for every street edge. A chain section names its road (`chains.rs`, `Section::road`): a span's own edge and building side; in a node piece the arm whose side run it is, and for a sector's samples (a side round a bend, a straight or convex join, a dead end's cap) the arm it comes from in the chain's direction. A thinned edge takes its first chain edge's road, in the chain's direction (`closed.rs`); the hole cut carries it by tag (`holes.rs`), large land from its curb edge (`large.rs`), a root from the outline edge it lies on (`reach.rs`). |
| The cache | `book/free.rs`: `FreeParcels`, one more part of the book's contents, so a road commit's job carries it. Per painted block key a `FreeBlock` (its counts, its `PaintedCut`, its free parcels' keys); every free parcel by key. |
| When it is cut | After every store update with work, the keys the store reports changed: in the commit's job and in place (`after_roads`). After a gesture, the blocks `blocks_to_count` finds, at once in place (`ParcelBook::note_paint`, `after_paint`). After a built parcel is added or released, the painted blocks it shares land with, at once in place (`ParcelBook::add_built`, `release_built`, `after_built`). Cuts run in parallel in the shared pool and are installed in ascending key order. |
| Built parcels | `book/built.rs`: `insert`, `remove`, a derived index by world cell, the release count per block key. `ParcelBook::add_built(BuiltRecord)` returns the id; `release_built(id)` advances the count of every block the parcel shared land with. |
| Reads | `ParcelBook::free_parcels(key)`, `free_block(key)`, `painted_blocks_in_chunk(cell, out)`, `free_parcel(free key)` (block, place, parcel, land use), `plot_for(key, request, land_use)` (one free parcel or a joined plot, `FreePlot { key, polygon, parcels }`), `to_world(key, points)`, `free_counters()`. All take `&self` and panic while a job holds the book, as W1's reads do. |
| Free parcel key | `free_parcel_key(block key, polygon)`: `FREE_KEY_BIT` (`1 << 63`; `LandId::FREE_BIT` since round G1a) and the low 63 bits of `mix(block key ^ h)`, `h` the FNV-1a of the polygon's vertices written `x,y;` in the block's frame, as the geometry hash of section 13 writes them. A joined plot's key is made the same way from its polygon. |
| Tests | `book/tests.rs`; the paint's tests (`paint/tests/`) call the new `cut_painted` and check each root. |

**Where the plan was wrong or silent, and what was built instead.**

1. *A gesture's cut* (19.3, a paint gesture's step 2; 19.4). The plan cuts a gesture's stale
   blocks in a job started by the commit. Built: in place at once, in parallel (decided for
   review). The paint tool calls `raster_mut` and `note_paint` and nothing else of the book
   (round T1); a job that held the book after `note_paint` would make the next `raster_mut` (an
   undo, a redo, the next gesture before a frame adopts) panic unless every bridge call adopts
   first. The cost is recorded below: a fill of one block is one cut, the cut of every block of
   the benchmark city is the record's worst case.
2. *No stale block* (19.4, "by the first reader of a stale block"). Every event cuts its own
   blocks, a built parcel added or released included, so every read is `&self` and there is no
   first-reader path.
3. *The built parcels of a block* (19.5, silent). The store's blocks carry none; at each cut the
   built parcels whose boxes touch the block's world cells (the built parcels' cell index) and
   whose land the block shares (the exact overlap test) are given to it, by ascending id. A built
   parcel lies in every block it shares land with, and its release counts in each (decided for
   review).
4. *Which blocks have an entry* (19.4, "per painted block"). A block with a land use painted. A
   block with only "keep empty" or "park" has none. A block none of whose world cells holds paint
   is not scanned: its counts are zero after `O(cells)` lookups, so an empty raster costs a
   commit's job a few lookups per changed key.
5. *Keys held twice.* A block key two blocks hold gets no entry (the store does not offer it,
   19.13); a free parcel key two free parcels hold is not found by `free_parcel` (19.5).
6. *The frontage of a thinned edge* (19.5, silent). An outline edge the thinning made of chain
   edges along two roads (a straight side through a node without a piece) takes the first one's
   road in the chain's direction; a sector's samples take the arm they come from (decided for
   review). The place along the edge is the pose's (G1).
7. *The frontage names graph ids* (19.5). Two graphs of the same roads drawn in another order
   number their edges otherwise and give blocks equal as land and unequal in frontage: the tests
   that compare such blocks compare them as land (`land_of`, `as_land` in `blocks/tests.rs`). A
   split gives the far half of the split edge a new id, so the node at its far end has other
   chains and the store makes the blocks along that half again: a street through a block traces
   7 loops where it traced 4 (the store's pinned counts in `blocks/tests/store.rs`, 9 pieces
   changed where 7). So the commit job's work grew with an empty raster; the K22 row is below.
   **Round G1c** removed the frontage ([19.20](#1920-as-built-round-g1c)): nothing read it, and
   the counts are round B4's again (4 loops, 7 pieces).
8. *The reach rule in the paint's cut* (3.10, 3.13). With the cut through `split_blocks`, the
   deep closed blocks of the town with bends under the box split give their roots' parcels: 217,
   121 and 161 where the whole blocks gave 215, 118 and 158 (section 2's table, both rows kept).
   The paint's test of section 13, item 7 writes the kernel's test blocks as large land, which
   the split is given whole, so it stays the kernel's test (decided for review).
9. *Joined plots of a painted block* (19.3, growth's setup). `plot_for` picks among the free
   parcels and joined plots by `pick_plot`, every parcel of the plot zoned with the asked land
   use (section 2): under the box split the free pieces of every root's tree, in root and tree
   order, whose parcels under them are all zoned so; under the strips a parcel of another land
   use is passed to `strip_sites` and `pick_strip_plot` as taken land. A joined plot's
   parcels are listed so the allocator can tell which free parcels it takes.

**Decided for review.**

1. A gesture's cut in place, not in a job (above, 1). Other option: the plan's job, with every
   bridge call of the paint tool adopting first.
2. The frontage of a thinned edge over two roads, and of a sector's samples (above, 6). Other
   options: the road the longer part runs along; a frontage per chain edge.
3. A built parcel belongs to every block it shares land with, and its release counts in each
   (above, 3). Other option: one block, the one holding its rectangle's centre.
4. The free parcel key hashes the polygon in the block's frame (19.5 named no frame). Other
   option: world millimetres; the block key is in the hash either way.
5. The kernel's test blocks written as large land in the paint's test (above, 8).
6. The joined plot's pick across roots and the land use of its parcels (above, 9).

**The record of round W2** (2026-12-06; branch `parcel-w2`; the release test binaries of the
branch point `918dfa3e2` as the control and of the branch; timed parts on the eight performance
cores, under the exclusive timing lock).

*The bars.*

| Bar | Result |
| --- | --- |
| W2-1, the cache equals cuts from nothing | Met. `the_cache_follows_road_edits_paint_and_built_parcels_in_the_game` builds a grid of 3 by 3 blocks of 100 m through the road tool's commit on a blank world and runs a mixed list through the game's own paths: fills and a brush through `PaintSession` on the book's raster with `note_paint`, a free parcel and a joined plot of industry built with `add_built`, a street through a painted block, its undo, the stroke again, its bulldoze, the no-build flag set and cleared, a spot that leaves a block's majority, a repaint that changes it, a bridge and back, a release, an erase, a street out of the town, a brush across two blocks and a road. After every step the cache equals `cut_painted` on every painted block of `blocks_from_roads`, entry for entry with the index of free parcel keys; test builds also check it inside every update in place, every job, every gesture and every built parcel added or released, beside W1's check of the store. Three planted faults failed it: no cut after road edits (the check in the commit's job panicked, the process aborted), a repaint that changes the majority read as one that keeps it, no cut after a built parcel was added. |
| W2-2, cost follows the edit | Met. `the_cache_costs_what_the_edit_touches_in_any_length_of_town`, a row of 4, 8 and 16 blocks each filled with houses: a fill of one block with industry counts and cuts that block alone; a spot that leaves its majority counts it and reads its land uses again, cutting nothing; a street through the third block cuts exactly the painted blocks the store reports changed; the same counts in all three towns, pinned in the test (blocks counted, texels counted, blocks cut, blocks read again): the fill 1, 1,573, 1, 0; the spot 1, 1,573, 0, 1; the street 2, 1,396, 2, 0, its block's two halves cut and no other block. With nothing changed, nothing is counted, looked at or cut (the cache's counters equal). The cache is reached only from the book's counted calls (a note, an update, a job, a gesture, a built parcel), so W1's idle day stands: `idle_frames_call_nothing_of_the_book` passes, the book's counters unmoved over 60 frames. |
| W2-3, nothing else moved | Met. W1's tests pass unchanged (`lot_adoption/tests.rs`, with the zoning products with the book on and off equal); the block maker's products record (`PARCEL06_RECORD_FULL`, over the module's tests and W1's game tests) is line for line the branch point's apart from the new field: 11,648 and 2,451 block lines, the same sorted hash. Expectations changed, each for this round's two changes: the store's pinned counts of a street through a block (7 loops where 4, 19.14's item 7), the town with bends' box-split counts (item 8), and comparisons of blocks of two graphs numbered otherwise, now as land. `cargo test --lib` in debug: 3,926 passed, 0 failed, 311 ignored. |
| W2-4, both checks on every cached cut | Met. The paint's tests check every root of every cut of the town with bends and three layouts with each of the nine land uses (`fill_and_cut`). On the benchmark city every block filled with each of the four profiles: both checks clean on every root of every cached cut: houses 20,753 free parcels, city centre 12,043, shops 9,316, industry 10,764, 630 roots each. No block of the city is given roots (its blocks are small, 3.10), so the roots' own case is the town with bends' and the reach rule's tests'; no cut had a parcel outside its whole block. |
| W2-5, memory and time | Recorded (below). The adoption with the cache in the book's contents: 0.1 us at the median, 0.2 and 0.3 us at worst (houses, industry), 20 commits each against 0.1 ms. |
| W2-6, order and threads | Met. `the_cache_does_not_depend_on_adoptions_or_workers`: the list of W2-1 adopted at once on one worker, adopted late (every job sleeps 30 ms first) on eight, and with the road edits from the first street to its bulldoze piled up for one update on eight gives the same cache, entry for entry. |
| W2-7, scope | Met. Only `parcels/blocks.rs`, `parcels/blocks/`, `parcels/book.rs`, `parcels/book/`, `parcels/paint.rs`, `parcels/paint/zone.rs`, the paint's tests and the documents changed; not `store.rs`, nothing under `nodes/`. `raster_mut` and `note_paint` keep their signatures (`note_paint` now panics while a job holds the book, as `raster_mut` does). No `unsafe`, no dependency. |
| W2-8, the gate | Clippy's warnings are the branch point's set; no `missing_docs` warning; the debug suite as above (290 s); the module's 237 tests in 6.4 s. The commit job's work grew (19.14 item 7), so one K22 row was run: level, below. |

*W2-5 on the benchmark city* (`free_parcels_record_on_the_benchmark_city`, its roads read from round
B5's file, 630 blocks, every one filled through the fill gesture):

```bash
env RAYON_NUM_THREADS=8 PARCEL_CITY_ROADS=$ARTIFACTS/city30k.roads taskset -c 0,2,4,6,8,10,12,14 \
  $TEST_BINARY simulation::parcels::book::tests::free_parcels_record_on_the_benchmark_city --exact --ignored --nocapture
env PARCEL_HEAP_ONLY=houses ... heaptrack --record-only $TEST_BINARY ...   # and bare-houses, industry, bare-industry
```

Memory, from record-only heap captures of the record's heap mode on eight workers: the bytes
the process leaked at its end with the painted book kept, its cache made and not made (the
difference is the cache; the walk of its vectors beside it, counted by the test):

| Every block filled with | Painted blocks | Free parcels | Cache, heap capture | A block | A parcel | Cache, walked |
| --- | --- | --- | --- | --- | --- | --- |
| Houses (residential low) | 630 | 20,753 | 21.21 - 16.27 = 4.94 MB | 7.8 kB | 238 B | 4.07 MB |
| Industry (industrial low) | 630 | 10,764 | 23.70 - 16.27 = 7.43 MB | 11.8 kB | 690 B | 6.19 MB |

The box split's entry is the larger: each root keeps its tree, about twice as many pieces as
parcels, each with its ring. The store itself holds about 20 kB a block (19.11, risk 5).

Time, eight workers unless named, the medians of two passes:

| Every block filled with | A gesture noting the whole city (find, count, cut): 1 worker; 8 | The cut alone of the 630 blocks: 1 worker; 8 |
| --- | --- | --- |
| Houses | 305.5; 243.5 ms | 58.0; 8.0 ms |
| City centre | 314.3; 245.0 ms | 67.5; 9.6 ms |
| Shops | 303.6; 243.0 ms | 56.9; 8.5 ms |
| Industry | 309.1; 243.7 ms | 64.1; 9.5 ms |

The gesture's time is mostly `blocks_to_count` over its changes (every painted texel of the city,
one by one, on one thread): a fill of one block is one cut, 0.1 ms on average here, and the
paint's own bound is section 2's.

The commit's job after a street through a painted block and after its removal (20 jobs, the
job's own time as the adoption reports it, the store's update and the cut of the painted blocks
it changed, 3 and 2 a job): houses 0.74 ms at the median, 1.07 at worst; industry 0.56 and 0.78
ms. The adoption, what the frame pays: 0.1 us at the median, 0.2 and 0.3 us at worst.

*W2-8: the K22 commit breakdown at 30,000 residents* (as 19.13 ran it: each binary loading its
own commit city, prepared before the session; one session at 14:05, C B B C, 6 s a run; three
commits a run, the median of each run; ms):

| Row | C | B | B | C | Control mean | Branch mean | Control spread |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Click to acknowledgement | 6.277 | 6.521 | 6.220 | 6.544 | 6.411 | 6.370 | 0.267 |
| Commit | 6.245 | 6.488 | 6.188 | 6.505 | 6.375 | 6.338 | 0.260 |
| The first frame after the commit (it adopts the lots and the book) | 11.893 | 11.808 | 11.329 | 15.165 | 13.529 | 11.568 | 3.272 |
| From the click to the routing's adoption | 28.770 | 29.909 | 29.538 | 33.577 | 31.174 | 29.724 | 4.807 |
| The load of the commit city, s | 2.344 | 2.206 | 2.202 | 2.233 | 2.288 | 2.204 | 0.111 |

The runner's K22 rows (the first two) are level: the branch 0.04 ms faster in the mean, within
the spread. With an empty raster the cache costs the job a few lookups per changed key; the
blocks the frontage makes the store remake on a split are within the spread.

### 19.15 As built: round T1

**Round T1 (`PARCEL-09` part 2, 2026-12-06, branch `parcel-t1`, for review).** The paint tool
runs in the game: a gesture on the book's raster, its commit on the one undo stack, the bridge
and a tool script. Nothing draws the paint yet (T2), it is not saved (S1), and the palette does
not offer the tool (X0): the debug console's `paint` command starts it ([`debug.md`](debug.md)).

| Thing | Where |
| --- | --- |
| The gesture: `PaintGesture` with `begin`, `move_to`, `commit`, `cancel`, `preview`; `SimCore::apply_paint_step` for undo and redo; the one call that tells the book (`tell_book_of_paint`) | `nodes/sim/paint.rs`, tests in `nodes/sim/paint/tests.rs` |
| The undo record: `SimulationRuntimeSnapshot::ParcelPaint(PaintStep)`, the texels a commit wrote with their values before and after | `core/snapshot.rs`; pushed, undone and redone in `sim/undo.rs` |
| The bridge: the gesture and its packing buffers on the node | `simulation_node/paint_api.rs`, the field `paint` of `SimulationNode` |
| The tool and its controls; the console command | `godot/scripts/tools/paint_tool.gd`, `godot/scripts/ui/paint_controls.gd`; `ui/debug_console/debug_console.gd` |
| The Godot test | `godot/tests/paint_tool_test.gd` |

**The bridge's calls as built.**

| Call | Arguments | Returns |
| --- | --- | --- |
| `paint_begin(tool, value, radius_m, at)` | `tool`: 0 brush, 1 block fill, 2 stroke along a road side; `value`: a paint code, 0 erase, 1 to 9 the land uses, 10 keep empty, 11 park; `radius_m`: the brush's radius in metres, held to 5 to 100 m; `at`: `Vector2(x, z)` in world metres. Cancels a gesture in progress. | The preview, below. An unknown tool or value or a point that is not finite begins nothing: an inactive, empty preview. |
| `paint_move(at)` | `at` as above. | The whole preview again. Without a gesture the core is not taken. |
| `paint_commit()` | | The texels written; 0 without a gesture or for one that changes nothing (no undo step); -1 when the raster no longer holds the values the preview was made on. |
| `paint_cancel()` | | Nothing. Never takes the core. |
| `paint_values()` | | Twelve Dictionaries in code order: `code`, `name`, `color`, `icon`, `zones` (true for the nine land uses), `stocked` (false for a land use whose zoning profile no enabled pack builds on; greyed, still paintable). A land use's name and colour are its zoning profile's. |

The preview is a Dictionary: `active` (bool), `count` (texels), `chunks` (`PackedInt32Array`, per
512 m chunk `[x, z, first, count]`, chunks ascending), `texels` (`PackedInt32Array`, each changed
texel's index in its chunk, `j * 256 + i` for the 2 m texel `(i, j)` from the chunk's smallest
corner, ascending within a chunk) and `values` (`PackedByteArray`, the code the commit writes
there). Each call that reads the paint waits for the core (as the cell tool's preview does) and
holds it for the gesture's own work; the packing runs after the core is released.

**Where the plan was wrong or silent, and what was built instead.**

1. *Where the session lives* (19.2: "held by `SimCore`"). `core/state.rs` is round W1's file
   alone (19.9), and a gesture in progress is no simulation state. The gesture lives on the
   bridge's node, main thread only, as the road tool's session does; its functions take the
   locked core. A gesture whose raster changed under it is refused at its commit (below, 4).
2. *The undo record* (19.3: "a `paint` field of `SimulationSnapshot`"). Built as a variant of
   `SimulationRuntimeSnapshot`, as cell paint's `CellZoningEdit`: a field would have changed
   every record literal in files of other rounds; the variant is one line, and the record is
   always its own group.
3. *Redo.* The game redoes only terrain strokes (Ctrl+Shift+Z, `redo_terrain_action`). An undone
   paint gesture joins that redo history, in the order undone; redo writes its values after again
   and puts it back on the undo stack, keeping what is left to redo. Any new edit, and the undo of
   any other edit, empties the redo history as before.
4. *The raster changing under a gesture* (section 2 says it must not). An undo or redo can come
   from the simulation thread while the pointer is down. The commit compares every previewed
   texel's value before with the raster (`O(changes log chunks)`, the commit's own bound) and
   writes nothing when one differs (`paint_commit` returns -1). A load mid-gesture whose new
   raster happens to hold the same values would let the gesture commit into the loaded city; the
   undo record stays exact either way.
5. *The commit* applies the preview itself rather than `PaintSession::commit`, which would keep
   every step in the session's own history as well (memory without a bound; `paint/` has no
   commit without history and is not this round's to edit). So the session's history stays
   empty in the game, as 19.3 says.
6. *The blocks near the press* are the blocks whose bounding boxes touch the press's 512 m world
   cell (`PaintBlocks::blocks_in_chunk`): every block that holds the press touches it, and fill
   and stroke read only that block.
7. *What the book is told.* A commit tells `note_paint` the step in the order written, an undo
   the step backwards with old and new exchanged, a redo the step; a cancelled, refused or empty
   gesture tells nothing. "A gesture recounts only its blocks" (row T1's bar) is `note_paint`'s
   body, which round W2 writes; here it only counts the call.
8. *`paint_commit`* returns an integer, not a bool (above), so the tool can tell a refused
   gesture from one that changed nothing.
9. *`paint_values`* also gives each value an icon, the palette's for the land use's zone type
   and density, so the script makes no choice by code.
10. *Files beyond the row.* `nodes/sim/mod.rs` (the module line) and the debug console (the
    `paint` command: the brief's way to start the tool by hand until X0).
11. *A trap for tests:* after a road commit, `finalize_network_render_products` inside the pools
    panics if the book's job is still running (a pool worker may not wait for it); adopt first
    (`adopt_pending_cell_lots`), outside the pools, as the frame does.

**The record of round T1** (2026-12-06; branch `parcel-t1`; fresh runs).

| Bar | Result |
| --- | --- |
| T1-1, preview equals commit | Met. `the_paint_commits_its_preview_and_undoes_on_the_shared_stack`: twenty gestures (brushes of 5 to 100 m, fills, strokes, erasing, keep empty, park) on a town of four closed blocks drawn through the game's commit: the preview the last call gave is the commit's count, and the texels whose value differs between the raster before and after are exactly the preview's, with its values; 17 steps, the three gestures pressed on the middle junction change nothing and leave no step. The Godot test: a brush, a block fill and a stroke through the bridge, each commit returning its last preview's count and the same gesture again previewing nothing. |
| T1-2, undo and redo | Met. After each step, the game's undo (`undo_action_internal`) gives back the raster's hash before it and redo (`redo_terrain_action_internal`) the hash after it; between the steps, two streets and two cell brushes go on the same stack; then all 21 records are undone newest first, the raster passing back through every hash in order to the unpainted town. A save and a load give the city without its paint and with no undo or redo history (`a_stale_gesture_is_refused_and_a_load_drops_the_paint`). The Godot test undoes and redoes each gesture through the simulation thread's commands. |
| T1-3, the book is told | Met. Every commit, undo and redo adds one to the book's `paint_notes` and passes exactly the changed texels (a test record of every list told, held against the raster's difference and the step reversed for an undo); a cancelled gesture, one that changes nothing, a refused one and the road and cell edits tell nothing. |
| T1-4, nothing else moved | Met for Rust: `cargo test --lib` in debug, 3,928 passed, 0 failed, 311 ignored, no expectation changed; the module's five tests take 0.29 s. The cell tool's Godot tests were not run here (the round runs only its own Godot test); the gate runs them. |
| T1-5, the pointer's cost | Below. No paint move holds the core longer than today's cell brush. |
| T1-6, thin scripts | Met. The scripts pass the press, the pointer's points, the gesture, the value and the radius, and receive packed arrays; the land uses' names, colours, icons and stock come from Rust. Each new script has the SPDX line and a `##` header, and none prints. |
| T1-7, scope | Met, with the two files of item 10 above beyond the row. No `unsafe`, no dependency. |
| T1-8, the gate | Clippy's warnings are the branch point's set; no `missing_docs` warning; the Godot test passes headless in a throwaway profile made by `tools/godot_isolated.py` as `run.sh --test` makes them, with no `SCRIPT ERROR`; two planted faults made it fail. |

*T1-5: the time one call holds the core lock* (`paint_pointer_record_on_the_benchmark_city`, the
benchmark city built in the run, `PopulatedCity::build(30_000)`, its book made from its roads as
a load makes it; release, eight workers on the performance cores, under the exclusive timing
lock). The drag moves 3 m a frame: the brushes along 600 m of the city through the middle of its
most central closed block (385 by 60 m), the stroke along that block's south curb 8 m in, the
fill clicked at its middle; today's cell brush at 20 m takes the same drag, its preview of the
whole path so far each frame as `zoning_cells_tool.gd` asks for it (the preview alone; its bridge
call also exports corners under the lock).

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 \
  $TEST_BINARY nodes::sim::paint::tests::paint_pointer_record_on_the_benchmark_city --exact --ignored --nocapture
```

| Gesture | Press, ms | Moves | Move median, ms | Move worst, ms | Texels | Commit, ms |
| --- | --- | --- | --- | --- | --- | --- |
| Brush 20 m (residential low) | 0.041 | 200 | 0.014 | 0.044 | 6,468 | 0.145 |
| Brush 100 m (erase) | 0.145 | 200 | 0.092 | 0.173 | 6,468 | 0.100 |
| Block fill (park) | 0.030 | 39 | 0.000 | 0.000 | 5,758 | 0.082 |
| Stroke (erase) | 0.028 | 121 | 0.023 | 0.073 | 3,077 | 0.038 |
| Today's cell brush 20 m | 0.010 | 200 | 0.305 | 0.616 | 237 cells | |

What the frame waits for: a paint call waits for the core like the cell tool's (the turnstile puts
it ahead of the simulation thread's next frame), so the frame waits at most one call's hold,
0.17 ms at worst here against the cell brush's 0.62 ms; the call itself waits for the frame in
progress, as every waiting bridge call does. The preview is packed after the core is released.
A finding for the drawing round: each move returns the whole preview, so the packing on the main
thread grows with the gesture (6,468 texels sorted at the end of the 20 m drag), not with the move.

**Starting the tool by hand.** Open the debug console (the key left of `1`), type `paint`: the
tool starts with its controls at the top of the screen (the three gestures, the twelve values,
the brush radius, the texels of the last preview and commit); `paint` again stops it. Choose no
other tool first: the paint tool takes the left press before the other tools see it, but not the
camera's keys. Ctrl+Z takes a gesture back, Ctrl+Shift+Z paints it again.

**Decided for review.**

1. The gesture on the node, not in `SimCore` (above, 1). Other option: a field of `SimCore`,
   which needs `core/state.rs` (W1's file) and would let an undo cancel the gesture itself.
2. A stale gesture is refused, not committed on the changed raster (above, 4). Other option:
   commit the preview as seen, writing the old values the undo brought back over.
3. Paint redo shares the terrain strokes' redo history (above, 3). Other option: no paint redo,
   as roads have none.
4. The preview returns the whole change list at every move (the stroke's band shrinks when dragged
   back, so a list of new texels alone would not serve). Other option: the brush's new texels only.
5. The values that zone nothing: "Erase" (light grey, the eraser icon), "Keep empty" (grey, the
   free lots icon), "Park" (green, the parks icon). Visual: changed at X if the user wants.

### 19.16 The audit of `parcel_id` (round G1a)

**Round G1a (`PARCEL-08`, 2026-12-06, branch `parcel-g1a`, for review).** The first half of G1:
the land a building stands on has a type, and every reader of `Building::parcel_id` and of the
values copied from it says what it means. No behaviour changes: no building stands on a parcel of
the new system yet, so every land id in a running game is still a zoning id or 0.

**`LandId`** (`simulation/buildings/allocator/parcel_land.rs`, re-exported by the allocator).
One `u64`, its kind read from the two top bits, as 19.5 gives it:

| Call | Answer |
| --- | --- |
| `LandId::NONE`, `is_none()` | No land: a building placed by the player (today's `parcel_id == 0`). |
| `LandId::from(ParcelId)`, `zoning()` | A zoning lot; `zoning()` is `None` for no land and for land of the parcel system. |
| `LandId::built(id)`, `kind()` gives `Built(id)` | `BUILT_BIT` (`1 << 62`) and the book's counter. |
| `LandId::free(key)`, `kind()` gives `Free(key)` | The free parcel key as the book holds it, `FREE_BIT` (`1 << 63`) set. |
| `raw()`, `from_raw(u64)`, `u64::from` | The number: for a name, a seed, a hash input, a sort key or a saved column. `Display` prints it, so logs read as before. |
| `zoning_lot()` | The zoning lot a zoning lookup reads: the id for a zoning lot, `ParcelId::NONE` for no land. Land of the parcel system fails a debug assertion; a release build gives `ParcelId::NONE`, which no lot holds, so the caller takes its own "no lot" branch. One compare made a mask, no branch. |

`Ord` and `Hash` are the raw value's, so every sort, binary search and hash keyed on today's
number is unchanged. The book shares the bits: `FREE_KEY_BIT` is gone, `free_parcel_key` sets
`LandId::FREE_BIT`; a built parcel keeps the book's counter as its id (from 0) and its land is
`LandId::built(id)`, so the book's tests are unchanged.

**What changed type.** `Building::parcel_id`, `DemandSpawnAction::parcel_id` (the plan, the queue,
the setup's scans), `DemandBuildingActionKey::parcel_id`, the queued construction's
`QueuedConstruction::parcel_id`, the placement's `ResolvedPlacement::parcel_id` and its sort key,
the supply's `begin(parcel, ..)`, its queued workers and its kept doors, and
`demand_site_entrance(_reusing)`. They stay `u64`, taking `raw()`, where a saved column or a key of
its own demands it: the yard key `(u64, u32)` (the yard tables and the vegetation edits' map), the
level-change log's key (read by the building renderer each frame), the census input copy's
encoding, the save's columns, the applicant seed, the hiring trace's owner, the agent tool's and
diagnostics' rows. The bridge copies no land id out: GDScript sees no value that changed.

**Classes.** I: identity or seed (a name, hash input, seed, key or saved column; takes `raw()`, or
carries the value on unchanged). Z: zoning lookup (asks `zoning_lot()`; the answer for land that
is not a zoning lot is stated in a comment at the site). N: "0 means placed by the player" (asks
`is_none()`). O: order (depends on zoning storage order or on ids along a frontage). Hot: the site
runs in a per-frame, per-agent, per-building-per-hour or per-candidate loop.

| File (under `rust/src/`) | Routine: class |
| --- | --- |
| `simulation/buildings/allocator/mod.rs` | the field; `appearance_key`: N, I (seed), hot (render rebuilds); `level_change_key`: I |
| `simulation/buildings/allocator/index.rs` | `indexed_building`: N; `index_appended_building`: N |
| `simulation/buildings/allocator/site/query.rs` | `record_building_site_change`: N |
| `simulation/buildings/allocator/placement/feasibility.rs` | `PoseKey::new`: I |
| `simulation/buildings/allocator/entrance.rs` | `demand_site_entrance`: I (carried); `demand_site_entrance_reusing`: Z, hot (supply rows, proofs) |
| `simulation/buildings/allocator/yard.rs` | `queue_yard`: N, I (yard key); `queue_yard_removal`: N, I |
| `simulation/buildings/allocator/lifecycle.rs` | `VacatedLot::vacate`: Z; `compatibility_expired`: Z, hot (daily, per building); `remove_incompatible_building`: I (carried), Z (remap); `recompute_derived_transforms`: N, Z; `migrate_split_frontages`: N; `migrate_join_frontages`: N; `repair_road_attachment`: N; `attachment_repair_may_act`: N, Z; `follow_parcel_geometries`: I (compares with a zoning id); `sync_cell_lot_attachments`: I (the same); `align_building_attachment_to_parcel`: Z; `resolve_demand_building_action`: Z, hot (per planned action); `apply_level_change_action`: I; `remove_building_at_index`: I (carried), Z (remap) |
| `simulation/buildings/allocator/placement.rs` | `collect_demand_spawn_candidates_from_assets`: I (writes a zoning id), hot (per lot per zone slot); `select_deterministic_fresh_spawn_asset`: I (the selection hash takes the zoning lot's id, not the field), hot; `select_demand_spawn_alternative`: Z, I (carried); `resolve_slot_replacing`: I (writes); `commit_resolved_slot`: Z; `execute_seeded_demand_spawn_action`: Z; `resolve_explicit_service_placement`: N (writes `NONE`); `first_explicit_site_lot`: N; `standing_placement`, `place_building_instance`: I (carried); `validate_site_support_tie_in`, `resolve_site_support_connections`: I (logs); `DemandSpawnCandidateSortKey::from_resolved`: O, hot |
| `simulation/economy/demand/actions.rs` | `matches_building`: I; `demand_building_action_key`: I (carried) |
| `simulation/economy/demand/queued.rs` | `set_queued_construction_with_entrances`: Z, I (home seed; sort and dedup key), hot (per queued entry per slot); `queued_project`, `retire_queued_construction`: I (search key) |
| `simulation/economy/demand/building_actions.rs` | `PlanningScans::write_saved`, `read_saved`: I (saved); `reserve_business_level_change`: I (carried); `plan_private_building_actions`: Z (`available`), I (search key, carried), hot (per candidate); `business_spawn_rejection`: I (carried), hot; `collect_existing_actions`: O (tie-break); `compare_level_change_actions`: O (tie-break) |
| `simulation/economy/demand/supply.rs` | `SiteSupply::new` (supplier and buyer rows): I (carried), hot (per building per rebuild); `reserve_queued`: I; `probe_queued`, `SiteSupply::begin`, `begin_replacement`: I (carried), hot; test only: `project_operation`, `project_proof_for_test`: Z, O |
| `simulation/economy/demand/supply/buyers.rs` | `project_owner`: Z, O (the owner is the zoning lot's storage index), hot |
| `simulation/economy/demand/supply/doors.rs` | `SiteDoors::door`: Z, I (the kept doors' key), hot; `warm_site_doors`: I (writes) |
| `simulation/economy/demand/workforce.rs` | `reset_scanned`: O (a future home's order), I (search key); `add_home`: O, I (seed) |
| `simulation/economy/demand/spawn_need.rs` | `incoming_household_need`: I (seed) |
| `simulation/economy/demand/execution.rs` | `construction_permit`, `counts_queued_home`, `finish_queued_spawn`: I (search key); `check_construction_permit`: I (carried) |
| `simulation/economy/demand/execution/level_change.rs` | `prepare`: I (carried) |
| `simulation/economy/hiring.rs` | `funded_private_operation`: I (trace owner) |
| `simulation/economy/hiring/inputs/encoding.rs` | `put_building`, `read_building`: I (saved census copy) |
| `simulation/economy/hiring/inputs.rs` | `assert_aligned`: I |
| `simulation/save/world.rs` | `save_world`: N, I (column); `load_pending_demand_spawns`, `save_demand_hour_plan`, `spawn_key`, `load_demand_hour_plan`: I (columns); `load_buildings`: N, I; `repaint_building_occupancy`: N, Z (a save is input: land that is no zoning lot is refused as a lot no claim restores, through `zoning()`, no assertion); `repair_quarantined_loaded_parcels`: N, I (compares with quarantined zoning ids) |
| `simulation/save/cell_zoning.rs` | `validate_reservations`: N |
| `simulation/save/mod.rs` | `build_snapshot_maps`: N |
| `simulation/save/vegetation.rs` | `save`, `load`: I (yard key columns, unchanged code) |
| `nodes/sim/undo.rs` | `capture_building_removal_undo`: Z; `can_restore_building_removal_undo`: N; `restore_building_removal_undo`: N, Z (remap, restore), I (carried) |
| `nodes/sim/core/state.rs` | `refresh_demand_construction_queue`: I (carried); `execute_pending_demand_spawn`: I (applicant seed, logs) |
| `nodes/sim/render/building_lod/spatial.rs` | `update`: I (level-change key), hot (per building per frame) |
| `nodes/sim/game_cli/query/yard.rs` | `plants`: I (yard key) |
| `nodes/sim/core/street_scene.rs` | `place_kind_at`: I (writes a zoning id) |
| `nodes/sim/core/scenario/diagnostics.rs` | `business_identity`: N, I; `sample_business`: I |
| `nodes/sim/core/populated_city/day_record.rs` | `semantic_fingerprint`: I |
| `nodes/simulation_node/vegetation_api/placement.rs` | `publish_yards` (the shared lot sides): Z; `replan_street_sides`: Z |

**Counts** (a routine with two classes counts in each). 33 files outside the tests; 115 class
entries: I 66, Z 21, N 22, O 6, and two test-only helpers of `supply.rs` with Z and O. Most in `lifecycle.rs` (14 routines), `placement.rs` (13) and
`save/world.rs` (8). Test code (45 test files, one benchmark and the inline tests of 10 source
files) takes `raw()`, `from_raw`, `from(ParcelId)` and `NONE` on purpose: every land id it builds
is a zoning id or 0; no expectation changed. One probe
changed its number: a "no lot holds this id" check in
`economy/demand/tests/alternatives.rs` asked for `u64::MAX`, which is now a free parcel key, and
asks for the largest zoning id instead.

The search that shows no other raw read (run from the repository root; it prints only the type's
own comment, the yard key's two saved casts in `save/vegetation.rs`, one test fixture's
`as u64` and test lookups of zoning fixtures):

```bash
grep -rnE 'parcel_id( as |\s*[!=]= 0\b)|parcel_by_raw_id\([^)]*\.parcel_id' rust/src --include=*.rs \
  | grep -v '^rust/src/simulation/zoning/'
```

**Hot paths** (G1a-3). Each hot site above changed by its type only, or by `zoning_lot()`'s mask
where it asks the kind: a replaced `parcel_by_raw_id(id)` is the same `parcels.get(ParcelId)` call.
No branch, no allocation is added. So no benchmark was run; the F-level session is the landing's.

**The zoning lookups and their answer for land that is not a zoning lot** (round G1b's work order:
each must give the parcel's answer; today each is unreachable with such land, asserted in debug;
as answered in round G1b: [19.19](#1919-as-built-round-g1b)):

1. `entrance.rs` `demand_site_entrance_reusing`: no door is derived.
2. `lifecycle.rs` `VacatedLot::vacate`: no claim is cleared (G1b: release the built parcel).
3. `lifecycle.rs` `compatibility_expired`: the building's compatibility is lost and it is
   removed, as for a lot that went (G1b: the land use of its built parcel).
4. `lifecycle.rs` `remove_incompatible_building`, `remove_building_at_index` (two remaps) and
   `undo.rs` `restore_building_removal_undo` (remap): no lot is remapped.
5. `lifecycle.rs` `recompute_derived_transforms`: the rebuild fails as for a missing lot.
6. `lifecycle.rs` `attachment_repair_may_act`: no repair. `align_building_attachment_to_parcel`:
   nothing aligned.
7. `lifecycle.rs` `resolve_demand_building_action`: the action finds no building.
8. `placement.rs` `select_demand_spawn_alternative`: no alternative.
9. `placement.rs` `commit_resolved_slot`: no lot trimmed or claimed (G1b: record the built
   parcel).
10. `placement.rs` `execute_seeded_demand_spawn_action`: refused as `ParcelUnavailable` (G1b:
    look the free parcel key up, 19.3 step 4).
11. `queued.rs` `set_queued_construction_with_entrances`: the entry is skipped as stale.
12. `building_actions.rs` `plan_private_building_actions` (`available`): the home is dropped.
13. `supply/buyers.rs` `project_owner`: no owner is staged.
14. `supply/doors.rs` `SiteDoors::door`: nothing is kept; the door is derived (and refused).
15. `save/world.rs` `repaint_building_occupancy`: the load is refused (S1: built parcels).
16. `undo.rs` `capture_building_removal_undo`: no lot captured;
    `restore_building_removal_undo`: no claim restored.
17. `vegetation_api/placement.rs` `publish_yards`: no shared lot side;
    `replan_street_sides`: no street side planned again (T3: the parcel's sides; answered in
    round T3, [19.23](#1923-as-built-round-t3)).

**Order** (risk 2 and the ties). `project_owner` and the test-only `project_operation` number a
project's owner by its zoning lot's storage index, as `supply/site_rows.rs` numbers every free
lot's rows (it reads no land id); free parcels need owners of their own (G2). Three sorts break a
tie by the land id: growth's candidates (`DemandSpawnCandidateSortKey`), the despawn candidates
and the level changes. A future home's order (`workforce.rs`) is its land id. With raw order, a
zoning lot comes before a built parcel and a built parcel before a free one: where both
systems' candidates meet at one tie this orders them, which is a choice for G2 (below).

**Where the plan was wrong or silent, and what was built instead.**

1. *Built parcel ids* (19.5, W2). The plan's built id is `1 << 62` plus the counter; W2's book
   gives the counter alone (from 0). Built: the book keeps it; the land id is
   `LandId::built(id)`. The book's tests are unchanged.
2. *Free keys in the save's columns* (19.6). The plan says the `parcel_id` columns hold a land id
   unchanged. A free parcel key has the top bit set and does not fit SQLite's signed integer: the
   buildings' column (`i64::try_from`) and the queue's and plan's (`u64_to_i64`) refuse it, so a
   game saved with a queued spawn on a free parcel would fail to save. The yard tables cast with
   `as i64` and would round-trip. Not changed here (no such id exists yet); S1 must store the bits
   (`raw() as i64`, read back `as u64`) or keep free keys out of saved rows.
3. *The applicant seed* (19.5 is silent). A demand-placed building's seed is its queued spawn's
   land id; the city counter's seeds start at `CITY_APPLICANT_SEEDS`, `1 << 62`, which is
   `LandId::BUILT_BIT`. A seed taken from a free parcel key (top bit) does not collide; one taken
   from a built parcel's land id would. G1b must seed with the queued spawn's free key, or move the
   city counter.
4. *The yard key and the level-change key* stay `(u64, u32)` raw, as saved columns and a map's
   key; their two zoning lookups convert at the site.
5. *135 readers in 32 files* (19.1, 19.11 risk 1): 115 class entries in 33 files outside the tests
   once the copies are followed; many of the 135 lines were test code and zoning's own.

**The record** (G1a-1). A new ignored test, `land_record`
(`nodes/sim/core/populated_city/land_record.rs`), builds the 2,000-resident populated city,
bulldozes every ninth building with an undo entry, takes the last one back, and runs a day; after
the build, after the demolitions and after each hour's actions slot it hashes the buildings (land
id, asset, generation, applicant seed, appearance key, frontage), the queue, the hour's plan, the
three live books' fingerprints, the semantic fingerprint and the bytes of a save. It then saves,
continues 600 frames and saves again, and loads a given save (one the old build wrote) into a new
core and continues it the same 600 frames. Run on the branch point with the test added and on the
branch, in the test profile (debug assertions on):

```bash
LAND_RECORD_DIR=$ARTIFACTS/before $TEST_BINARY --ignored --exact \
  nodes::sim::core::populated_city::land_record::land_record
LAND_RECORD_DIR=$ARTIFACTS/after LAND_RECORD_LOAD=$ARTIFACTS/before/first.sqlite $TEST_BINARY \
  --ignored --exact nodes::sim::core::populated_city::land_record::land_record
```

All 26 hourly lines equal (715 buildings built, 636 after the demolitions, 654 after the day; 18
queued spawns at hour 1); the first saves are byte-equal; the save the old build wrote, loaded by
the new one and continued, saves the same bytes as both builds' running games
(`b428f387366d8534`). The engine's own comparisons ran in the whole debug suite: the save byte
tests (`scenario::save_cases`), the populated grid's save continuation (`save_ids`), the growth
and demolition determinism tests (`road_over_zoning`), and the test build's check of the live books
after every planning pass.

**Decided for review.**

1. The home of `LandId`: `allocator/parcel_land.rs` as the plan names it. The parcel book reads
   `FREE_BIT` from it; `parcels/land_use.rs` already depends on the allocator, so no new direction.
2. `zoning_lot()`'s release answer for land of the parcel system is `ParcelId::NONE`, one
   function, asserted in debug, with each site's resulting answer stated in a comment at the site
   and in the list above. Other option: an `Option` at every site, which changes every site's
   code shape now and again in G1b.
3. A save's land is checked with `zoning()` (no assertion), since a save is input.
4. Values that are only names stay `u64` and take `raw()` at the copy (the yard key, the
   level-change key, the seeds, the trace owner, rows of the tools); values that reach a zoning
   lookup changed type.

### 19.17 As built: round T2

**Round T2 (`PARCEL-09` part 2, `PARCEL-11`, 2026-12-06, branch `parcel-t2`, for review).** The
paint and the parcels can be drawn: a ground tint per 512 m chunk and outlines on the ground.
Nothing in the scene creates the two renderers yet; round X0 does (below). Built on the shared
basis of [18.5](#185-drawing-parcels-and-paint) with the option of each row that 18.5 and
question 2 and 3 of [19.12](#1912-questions-for-the-user) name to try first (11f of 18.6, first
part).

| Thing | Where |
| --- | --- |
| The paint of a chunk, its revision, a gesture's preview over it, the palette | `nodes/sim/render/paint_mask.rs`: `paint_mask`, `paint_revision`, `mask_revision`, `preview_masks`, `palette` |
| The parcels a chunk draws, their revision, their outlines on the ground | the same file: `parcels_in_chunk`, `parcels_revision`, `OutlineStrips` (`fill`, `drape`), `OutlineMesh` |
| The change gates | `draw_epochs`: the world generation, the book's paint notes, the cache's cuts, re-reads and drops, the next built id, the built count |
| The bridge | `nodes/simulation_node/parcel_draw_api.rs`: `try_get_parcel_draw_epochs`, `try_get_parcel_paint_chunk_states`, `try_get_parcel_paint_chunk`, `try_get_parcel_paint_preview`, `get_parcel_paint_palette`, `try_get_parcel_chunk_states`, `try_get_parcels_in_chunk`, `debug_parcel_paint_fill` |
| The tint's upload | `godot/scripts/renderers/parcel_paint_overlay.gd` |
| The outlines' upload | `godot/scripts/renderers/parcel_outlines.gd` |
| The shader | `godot/scripts/shaders/zoning_ground.gdshaderinc`: `parcel_paint_ground`, the globals `parcel_paint_enabled` and `parcel_paint_masks` (declared in `project.godot`) |
| The built parcels by box | `BuiltParcels::in_box` made public (`book/built.rs`), with its test |
| Tests | `nodes/sim/render/paint_mask/tests.rs`; `godot/tests/parcel_draw_test.gd` |

**What is drawn by default, and where each visual choice lives.**

| Drawn | Default | The choice lives in |
| --- | --- | --- |
| Paint | Each 2 m texel as it is (18.5, paint (a)), in its value's colour (a land use's zoning profile colour, keep empty grey, park green, as the paint tool's palette shows them) at 30 % over the ground, the cells' painted fill; emissive at night as the cells' tint | `paint_mask.rs` `PAINT_ALPHA` and `palette`; the colours in `parcel_draw_api.rs` (`ERASE_COLOUR`, `KEEP_EMPTY_COLOUR`, `PARK_COLOUR`, `land_use_colour`); the mix in `apply_zoning_ground` |
| A gesture's preview | Live at every move: the changed texels in their new value's colour at 50 % (the cells' preview), an erase as light grey at 40 % | `paint_mask.rs` `PREVIEW_ALPHA`, `ERASE_PREVIEW`; `parcel_paint_overlay.gd` `set_preview` |
| Free parcels | Outlines (18.5, free (a)): white at 85 %, 2 px; a free parcel not zoned (its rectangle's centre on keep empty or park) at 40 %, 1.5 px | `parcel_outlines.gd` `LOOKS`; the look of each parcel in `paint_mask.rs` `OutlineLook` |
| Built parcels | Quiet outlines (18.5, built (b)): near-black at 30 %, 1.5 px | the same |
| When | Only while the overlay and the outlines are shown (`shown`, set by the tool that shows them) | the two scripts' `shown` |
| Cells or paint | While the paint overlay is shown the ground draws the paint and no cell; hidden, the cells as before | `zoning_ground` in the include (`parcel_paint_enabled`) |

The parcels of the land being painted shown once the pointer rests (question 3) are **not
built**: the cut of a gesture's blocks on the previewed paint is not in this round (below, left
undone). No new setting selects cells or paint: the overlay's `shown` does, which the paint tool
sets in X0; the cells' overlay keeps its own request.

**How it works.**

- *Chunks* are the zoning ground mask's render chunks (512 m from the world's centre), so the
  paint shares the shader's chunk bounds (`zoning_mask_bounds`) and the streaming core's zoning
  ring (2 km, `ZoningRing`). Mask texel `(u, v)` is the raster texel under its centre; on the
  game's worlds (corner a multiple of 512 m) a chunk is one world cell of the raster and its mask
  is that cell's values byte for byte. The editor sandbox's corner (-256 m) is off the lattice:
  a chunk then reads four raster chunks, still exactly the texel under each centre (tested).
- *The texture array.* `parcel_paint_masks`: layers of 64 by 256 RGBA8, four codes a pixel, so a
  layer is a mask's 65,536 bytes as Rust made them. Layer 0 holds the chunk table (the layer of
  the chunk at bounds index `i` in pixel `i`, red and green; 16,320 chunks, a world of up to
  64 km by 64 km at 512 m) and in its last row the palette (32 entries: a code committed and
  previewed). The shader reads a texel in three fetches (table, mask, palette). The array starts
  at eight layers (512 KiB) and doubles; a doubling uploads every resident layer again, as the
  cells' pool does.
- *Revisions without state.* No field of the node or the core is T2's, so nothing is kept between
  calls. The scripts read the change gates each shown frame (`O(1)`); only when they moved, or
  the ring took chunks, they ask every ring chunk's revision: the paint's is a hash of its 65,536
  codes (0 for none), the parcels' a hash of what names them (block keys and origins, free parcel
  keys and land uses, built ids, land uses and generations; no polygon is read). Then they fetch
  the chunks whose revision changed, two a frame (the cells' `UPLOADS_PER_FRAME`). With nothing
  changed, nothing is read, built or uploaded.
- *Which chunk draws a parcel.* A free parcel is drawn by the chunk holding its block's smallest
  outline vertex, a built parcel by the chunk holding its own first vertex, so each is drawn
  once, whole. A built parcel is drawn whatever its land's paint (it stands until released).
- *Outlines.* The road tool's line quads (`road_tool_line_depth.gdshader`, a constant width on
  screen, depth-tested, pulled 5 cm and 0.2 % of the distance towards the eye), four vertices and
  two triangles a piece, one mesh a chunk: a triangle list, so a concave parcel needs nothing
  more (18.5's fan is not used). Edges are cut at most 8 m long and each point laid on the
  graded ground the terrain renders (`GradedSurface::ground_height_near` after one gather a
  parcel), 15 cm up; since round T2b read off the core, from the published surface, on the
  background pool (below). They are unshaded annotations, as 18.5 says lines over the ground are; the
  tint is mixed into the ground's own lit materials and takes the cloud shadow with them.
- *A gesture's preview* is the arrays `paint_begin` and `paint_move` return (19.7, round T1):
  `set_preview` gives them to Rust, which writes each touched chunk's committed codes with the
  changed texels' new codes marked (bit 16); the script uploads those layers in place of the
  committed ones. `clear_preview` reads the touched chunks again at once, so after a commit the
  new paint replaces the preview without a frame of the old.
- *Busy.* Every `try_` call gives nothing while another thread holds the core or a road commit's
  job holds the book; the scripts try again the next frame.

**Where the plan was wrong or silent, and what was built instead.**

1. *One mask path* (18.5, "the zoning mask's two samplers, chunk table ... no new sampler")
   against 19.7 ("a second texture array"). Built as 19.7 says: one new sampler. The chunk table
   is the array's own layer 0, not the cells' (row layer 0 of `zoning_rows`), which
   `zoning_ground_masks.gd` writes (not T2's file) and which exists only while cell layers are
   resident. Shared with the cells: the include, its gate, the chunk bounds, the ring and the
   upload pattern (two a frame, a doubling pool).
2. *The shader globals* (19.7, silent). A global uniform must be declared in `project.godot`
   before any shader that names it compiles, so two entries were added there
   (`parcel_paint_enabled`, `parcel_paint_masks`); the file is not in row T2's list (decided for
   review).
3. *The gate in the callers.* Every ground shader calls the include only when
   `zoning_mask_enabled` is set, which the cells' overlay writes every frame. The paint overlay
   runs after it (`process_priority` 10) and sets it while shown; hidden, it clears it once,
   and the cells' overlay sets it again the next frame when cells are shown.
4. *A revision that moves only when the chunk's texels change* (19.7). Built as a 64-bit hash
   of the chunk's codes behind the change gates, since no state may be kept: a collision would
   leave a chunk's old picture until its next change (decided for review).
5. *Chunks* (19.7, silent): render chunks, not the raster's world cells; the preview's input is
   by world cell (T1's shape) and Rust maps each texel.
6. *Outlines* (18.5, "polygons in the mask: a new row kind, a segment"; 11f). The segment rows
   in the mask are not built; the outlines are meshes of the road tool's lines, as the brief
   asks ("outlines as the road tool's outlines are drawn"). Their heights are not revised by a
   terrain edit: a brush that lifts or lowers painted land leaves the outlines at the old
   height until the chunk's parcels change (left undone; done in round T2b, below).
7. *The depth-pulled line shader under an orthographic camera.* Its pull towards the eye keeps
   the screen place only in perspective; under an orthographic camera a line along the screen's
   vertical twists (the test's first camera found it). The game's camera is perspective; the
   test uses one. Not fixed (`road_tool_line.gdshaderinc` is not T2's file).
8. *A test fill.* The paint tool's bridge is not on this branch; `debug_parcel_paint_fill` fills a
   block through the book (a `PaintSession` on the raster, then `note_paint`), off the undo
   history, for the Godot test and the agent tools (decided for review).

**Decided for review.**

1. The defaults above: paint at 30 % and preview at 50 % (the cells' fills); free outlines
   white, unzoned fainter, built quiet near-black. Other options: those of 18.5's table, made
   for X as pictures.
2. The paint's colours copied from the paint tool's palette (19.7, round T1) into
   `parcel_draw_api.rs`; once both branches are merged one place should hold them.
3. Revisions as content hashes behind the book's counters (above, 4). Other option: a revision
   counter per raster chunk kept by the raster (`parcels/paint/`, not T2's), or a cache object
   held by the overlay.
4. `project.godot` gains the two globals (above, 2).
5. A built parcel is drawn by the chunk of its first vertex, a free parcel by the chunk of its
   block's smallest vertex (above). Other option: clip every polygon to each chunk it crosses.
6. The test fill on the bridge (above, 8). Other option: remove it in X0 and paint through
   `paint_begin` and `paint_commit` in the test.
7. The outlines' buffers are made per fetch (no node state); a fetch is at most two a frame and
   only on change.

**The record of round T2** (2026-12-06; branch `parcel-t2`).

*The bars.*

| Bar | Result |
| --- | --- |
| T2-1, uploads follow the edit | Met. Rust: `revisions_move_only_for_the_chunks_that_changed` on a grid town across four chunks, through the game's road commit and the paint session: with nothing changed the gates stand; a brush in one block of chunk (0, 0) moves that chunk's paint revision alone; a fill and a street through a painted block move a chunk's parcels revision exactly where its drawn parcels changed, and the street moves no paint revision. Godot (`parcel_draw_test`): blocks painted in chunks (0, 0) and (1, 0): 2 mask uploads, 2 fetches, 2 outline meshes; 30 idle frames ask, fetch and upload nothing (counters `[2, 2, 1, 1, 2, 2, 1]` before and after); a fill in chunk (0, 0): one mask upload and one outline mesh, both of (0, 0); a street through the block in (1, 0): no paint asked or uploaded, one outline mesh, of (1, 0). |
| T2-2, what is drawn is what the book holds | Met. `what_is_drawn_is_what_the_book_holds`: in a town with houses, industry, shops, keep empty, park and a built parcel, every chunk's mask equals its raster chunk texel by texel; the parcels all chunks draw are, together, every painted block's free parcels with their land uses (some not zoned) and the built parcel, each once; no chunk outside the town draws one. `a_mask_off_the_lattice_reads_the_texels_under_its_centres` for a world corner off the 512 m lattice. Pixel probes (rendered): the shop tint inside a shop parcel (dominant channel the palette's), an outline on its edge (0.99, 0.99, 0.99), unpainted block B clear (0, 0, 0), a park preview there (0.21, 0.50, 0.22) and clear again after `clear_preview`. |
| T2-3, within the ground mask's budgets | Paint met, parcels **not met** (the core's part met by round T2b, below). One chunk's paint mask: 0.106 ms at the median, 0.173 ms at worst, under the cells' 0.21 to 0.24 ms floor; 65,536 bytes uploaded a chunk (and the 65,536-byte table layer when a chunk enters or leaves). One chunk's parcels: their polygons and strips 0.026 and 0.020 ms at the median (0.145 and 0.055 at worst), the quads 0.041 and 0.031 ms, but laying the points on the graded ground 9.5 ms (houses) and 12.8 ms (industry) at the median, 31.8 and 30.1 ms at worst, against the cells' 0.31 to 1.18 ms: a miss by about ten times at the median, and the heights are read under the core. 474 kB (houses) and 367 kB (industry) of outline mesh a chunk. Samplers: one more, the array 19.7 names (below). Table below. |
| T2-4, nothing else moved | Rust met: `cargo test --lib` in the test profile 3,933 passed, 0 failed, 312 ignored (W2's 3,926 and 311 with this round's 7 and 1); no expectation changed; the ground include's cell path is unchanged when `parcel_paint_enabled` is false. Godot: the zoning overlays' Godot tests were not run here (the brief allows only this round's test); the gate runs them. |
| T2-5, GDScript is thin | Met. The two scripts read gates, ask revisions, fetch, and upload Rust's bytes and arrays; slot and table bookkeeping only. SPDX lines and `##` headers; no `print`; no `.tscn` changed. |
| T2-6, scope | Met with three registrations outside row T2's list, each one or two lines: `mod parcel_draw_api;` in `simulation_node.rs`, `pub(crate) mod paint_mask;` with its doc line in `nodes/sim/render/mod.rs`, and the two globals in `project.godot` (above, 2). In `parcels/book/`, `BuiltParcels::in_box` made public with a test. No `unsafe`, no dependency. |
| T2-7, the gate | Clippy's warnings are the branch point's set (13 lines, compared as sets); `cargo doc --no-deps` gives no `missing_docs` warning; the module's 7 tests in 0.43 s. The Godot test ran alone, rendered in gamescope's headless backend at 256 by 256, in a throwaway profile and project copy (`tools/godot_isolated.py run`) under the run lock, after one isolated headless import; no `SCRIPT ERROR`. |

*Within the ground mask's budgets* (bar T2-3), on the benchmark city (`PopulatedCity::build(30_000)`,
its own terrain), every block filled through the fill gesture's changes with one land use and
noted; per painted chunk, 21 passes, release, on the performance cores under the exclusive
timing lock:

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 \
  $TEST_BINARY nodes::sim::render::paint_mask::tests::drawing_record_on_the_benchmark_city --exact --ignored --nocapture
```

Built in the run (42 s); 630 blocks; the paint lies in 113 chunks (5,258,890 texels: large land
is filled whole); 21 passes over every painted chunk, 2,373 samples a row; ms:

| Row | Houses: median; worst | Industry: median; worst |
| --- | --- | --- |
| The paint mask | 0.106; 0.173 | 0.106; 0.155 |
| Its revision's hash (64 KiB) | 0.001; 0.022 | 0.001; 0.025 |
| The parcels' revision | 0.016; 0.050 | 0.017; 0.048 |
| The parcels and their strips | 0.026; 0.145 | 0.020; 0.055 |
| The strips on the graded ground (one gather a parcel, a query a point) | 9.548; 31.758 | 12.839; 30.133 |
| The outline quads | 0.041; 0.120 | 0.031; 0.092 |

| Counts | Houses | Industry |
| --- | --- | --- |
| Parcels drawn | 20,753 | 10,764 |
| Outline points (8 m pieces) | 372,809 | 283,253 |
| Quad vertices | 1,408,224 | 1,089,956 |
| Outline mesh a chunk (32 bytes a vertex, 6 indices a quad) | 474 kB | 367 kB |

The miss is the heights: about 3 us a point. Ways to meet the budget, not built: read the heights
from the published surface off the core (`SurfaceView`, as the road tool's view does) and on a
worker; one gather a chunk instead of one a parcel; the heightmap's own sample (`O(1)` a point,
off by the graded pads and the roads' grading, which the line's pull may not cover); fewer points
(16 m pieces). The paint and the polygons are well inside the budget.

*Samplers* (`TERRAIN-16`): the include adds one global `sampler2DArray` to every ground material
that includes it; counted as declarations over the include tree with every branch of the
preprocessor counted (an upper bound, not `TERRAIN-16`'s count after the preprocessor): terrain,
graded terrain, its behind pass and the backdrop 31 → 32, grass 20 → 21, site ground, lot
paving and road 12 → 13. Each stays over the Compatibility renderer's 16 where it already was;
site ground, lot paving and the road stay under it.

**What round X0 does to show it** (done, [19.18](#1918-as-built-round-x0)).

- Make the two renderers beside the cells' overlay (in `ZoningOverlay`'s `_ready`, or the main
  scene), each with `simulation_node` and `stream_node` (the scene's `StreamNode`); call their
  `full_refresh()` where the cells' overlay's is called (a load, a new world).
- Set both `shown` true while the paint tool is active (and in a zoning view of the paint
  palette, if X0 makes one), false otherwise. While shown the cells are not drawn.
- Feed the preview: after each `paint_begin` and `paint_move`, `overlay.set_preview(result)`
  with the Dictionary as returned; after `paint_commit` and `paint_cancel` (and every event the
  tool sends as a cancel), `overlay.clear_preview()`.
- Remove or keep `debug_parcel_paint_fill` (decided for review, 6); add `parcel_draw_test` to
  `run.sh`'s rendered list (640 by 480 group, Forward+), which T2 did not edit.

**Left undone.** The parcels of the land being painted while the pointer rests (a cut of the
touched blocks on the previewed paint, which needs a read of the book's `with_built` or a cut
on a copy of the raster; built in round X1 on a copy of the raster, [19.27](#1927-as-built-round-x1)); the segment rows in the mask (18.5); outline heights after terrain
edits (above, 6; done in round T2b); demolition outlines (round R1); the whole-map view, which this extends by
drawing past the ring a 16 m majority of the same codes in one more layer set of the same
array (1,250 by 1,250 codes, 1.6 MB at a byte a code for 20 km) and no outline.

**Round T2b** (`PARCEL-11`, 2026-12-06, branch `parcel-t2b`, for review): bar T2-3's miss for
the outlines. The core is held only for an outline's plan; the heights are read off it.

*Where the time went* (`perf record --call-graph lbr` on the branch point's release record,
`--no-inline` report, the performance cores' event). Of the heights' samples, 91 % are the
points' own queries: `ground_height_near`, `ground_prepared`, and per point three lattice
vertices' `delta` (87 %) and `evaluate` (69 %) over the seams the parcel's gather lists; the
gathers (`gather_near`, `prepare`) are the other 9 %. One gather a parcel (184 parcels a chunk
for houses, 95 for industry), 3,300 and 2,500 points a chunk at 8 m, about 2.9 us a point. Today's bound
under the core: `O(P x 3 K)` for the chunk's `P` points and the `K` seams a parcel-wide window
lists within the 64 m cap.

*Why nothing under the core meets it.* The bar is 1.18 ms for about 3,300 points: 0.36 us a
point, less than one exact read (three lattice values over `K` seams). A smaller gather for each
point or piece lists fewer seams but prepares once a point, and a preparation alone costs about
5 us (9 % of 9.6 ms over 184 gathers a chunk); the heightmap alone misses the graded pads and
the roads' cuts and fills by metres, far wider than the tolerance; 16 m pieces change what is
drawn. So the brief's first way cannot meet the bar, and the second was built.

*What was built.*

| Part | Where |
| --- | --- |
| The plan, all the core is held for: the chunk's parcels, their strips (no height), their revision and the box of their ground. `O(k (log B + v) + P + L / 8 m)`, no height read | `paint_mask.rs` `OutlinePlan::of`, `outline_box` |
| The heights, off the core: the published surface (`FrameQueries`'s `SurfaceView`, which the release of the core brings up to the core's state), the strips in parallel on the calling pool, each point its own exact query, so the same bits whatever the threads; the mesh after. `O(P x 3 K')` | `OutlinePlan::lay`, `OutlineStrips::drape` |
| The renderer's call: the plan under the core, then a job on the background pool (`thread_pools::spawn`), returned at once with the plan's revision and ground revision; polled each frame; the chunk's old mesh stays drawn until the new one lands, two started a frame | `parcel_draw_api.rs` `try_start_parcel_outlines`, `ParcelOutlineJob::try_take`; `parcel_outlines.gd` |
| The ground revision: the latest source height change of the 512 m regions the chunk's outlines meet (`TerrainSystem::height_revision_for_chunk`, whose edits mark the regions within 96 m), read from the published surface's heightmap, the one the heights come from; a gate (`try_get_parcel_draw_epochs` `[5]`, that heightmap's source generation) and a `grounds` array beside the parcels' states | `paint_mask.rs` `ground_revision`, `published_ground_revision`; `try_get_parcel_chunk_states` |
| Two read-only accessors on the published surface: its heightmap, and its graded queries from any thread | `nodes/sim/core/snapshot/frame_queries.rs` `SurfaceView::terrain`, `with_graded_surface` |
| `try_get_parcels_in_chunk` keeps its whole answer (tests and tools): the plan under the core, then the heights on the shared pool while it waits | `parcel_draw_api.rs` |

*The bars.*

| Bar | Result |
| --- | --- |
| T2b-1, the core held within 1.18 ms at the median | **Met.** The plan under the core: 0.030 ms at the median, 0.103 at worst (houses); 0.024 and 0.099 (industry); against 9.81 and 13.11 ms at the median (parcels and strips, then heights) on the control in the same session. The whole of a chunk's outline work is in the table below. |
| T2b-2, what is drawn is the same | **Met**, tolerance 0: every outline height laid off the core equals the old path's under the core bit for bit. Benchmark city: 372,809 points (houses) and 283,253 (industry), 0 differ, worst 0 m. `outlines_laid_off_the_core_stand_where_the_old_path_laid_them`: the flat test town and a sloped one (the sculpt brush's rise and hollow, more than 3 m of relief, its streets cutting and filling), 0 differ. T2's Rust tests unchanged and passing; its Godot test passes with the same probe values and the same first outline vertex as round T2's log (tint (0.0863, 0.2745, 0.5647), outline (0.9882, 0.9922, 0.9922), unpainted (0, 0, 0), park preview (0.2118, 0.498, 0.2235); first vertex (355.02, 0.149251, 106.715)). |
| T2b-3, uploads follow the edit; a terrain edit lays again the chunks it touches only | **Met.** T2's counters unchanged in what they assert (Rust `revisions_move_only_for_the_chunks_that_changed`; Godot: settled `[2, 2, 1, 1, 2, 2, 1]`, idle the same, a gesture and a street one chunk each). `a_terrain_edit_lays_again_only_the_chunks_it_touches`: with nothing changed nothing moves; a sculpt far inside region (-1, -1) moves chunk (-1, -1)'s ground revision alone; after a sculpt under the south-west block, the chunk laid again stands on the new ground (equal to the core's heights there, points risen). Godot (`parcel_draw_test`, appended): a sculpt inside chunk (1, 0)'s region uploads that chunk's outlines alone, its ground revision moved, (0, 0)'s not, no paint. |
| T2b-4, no allocation a vertex or a parcel; pools; order | Met: see *allocations* below. The parallel laying runs on the project's pools (the background pool for the renderer's job, the shared pool for the waiting call), over the strips in their order, each strip writing only its own points; each value is its own exact query, so neither the split nor the thread count changes a bit (the city's 656,062 points at 8 threads equal the old single-thread path). |
| T2b-5, scope | Met with three things outside the list, each for review: the two accessors in `frame_queries.rs` (above), and a terrain edit appended to `godot/tests/parcel_draw_test.gd` for T2b-3's Godot side. The scripts' public members are as they were. No `unsafe`, no dependency, no save change. |
| T2b-6, the gate | Rust: `cargo clippy --all-targets` gives 15 warnings, none in a file this round touched (the branch point's set); `cargo doc --no-deps` no `missing_docs` warning and no new link warning; debug `cargo test --lib` 3,951 passed, 0 failed, 316 ignored, the module's 8 tests and 1 ignored record in 0.96 s. Godot: `parcel_draw_test` alone through `tools/godot_isolated.py run` in a throwaway profile and project copy, after one isolated headless import, rendered in gamescope's headless backend at 640 by 480 (its own viewport 256 by 256) under the run lock: status 0, `PASS`, no `SCRIPT ERROR`. |

*The record* (2026-12-06, release, `--exact --ignored`, `taskset -c 0,2,4,6,8,10,12,14`,
`RAYON_NUM_THREADS=8`, exclusive timing lock; control the branch point `0124ff61c` and the
branch `40a42a35c` in one session, one run each; the same 113 painted chunks by 21 passes; an
earlier session on the branch's first commit read the same within noise: the plan 0.027 and
0.023 ms at the median):

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 \
  $TEST_BINARY nodes::sim::render::paint_mask::tests::drawing_record_on_the_benchmark_city --exact --ignored --nocapture
```

| Row, ms per chunk (median; worst) | Control houses | Branch houses | Control industry | Branch industry |
| --- | --- | --- | --- | --- |
| **The core held for the outlines** | 0.026 + 9.784; 0.077 + 32.112 (parcels and strips, then heights) | **0.030; 0.103** (the plan) | 0.020 + 13.091; 0.062 + 30.885 | **0.024; 0.099** |
| Parcels and strips (inside the plan on the branch) | 0.026; 0.077 | 0.026; 0.108 | 0.020; 0.062 | 0.019; 0.128 |
| Heights under the core: the old path | 9.784; 32.112 | 12.811; 35.663 (first pass, 113 samples) | 13.091; 30.885 | 13.184; 30.264 (first pass) |
| Ground revision, off the core | | 0.000; 0.001 | | 0.000; 0.002 |
| Heights off the core, one thread: the work (first pass, 113 samples) | | 62.730; 174.818 | | 58.115; 140.185 |
| Heights and quads off the core on the 8-thread pool: the wait for the mesh | | 9.143; 30.034 | | 8.623; 22.094 |
| Outline quads | 0.042; 0.131 | 0.043; 0.184 | 0.031; 0.110 | 0.033; 0.131 |
| Parcels' revision (each ring chunk, when a gate moved) | 0.020; 0.050 | 0.022; 0.065 | 0.020; 0.063 | 0.019; 0.084 |
| Paint mask | 0.109; 0.227 | 0.102; 0.214 | 0.107; 0.150 | 0.100; 0.235 |

Counts as round T2's (20,753 and 10,764 parcels; 474 and 367 kB of outline mesh a chunk).

*A finding: five times the work off the core.* The published surface carries no query index
(`SurfaceView` queries the index-free gather), so a chunk's heights cost 63 and 58 ms of one
thread at the median (175 and 140 at worst), against 12.8 and 13.2 ms for the indexed queries
under the core in the same run. The branch's profile of the laying: lattice evaluation 45 %, the pad-wall marks the
index would keep (`gl0_walled_marks`, found again for each scratch's tiles) 20 %, coverage 6 %,
preparation 5 %. On the background pool the mesh lands 9 ms after the call at the median and
22 to 30 ms at worst, so the outlines of a changed chunk follow the edit by a frame or a few; nothing
waits for it. The cure is outside this round's scope: publish the core's query index with the
surface (one field, cloned in `O(1)`, as the road tool's view already carries it), which would
send the publication's other readers through the index too.

*Allocations* (T2b-4), counted with `heaptrack --record-only` on the branch's release record and
`heaptrack_print`'s allocation stacks, by the frame they come from: 239,967 under the 4,746 plans
(51 a chunk: the growth of the parcels', strips' and keys' buffers, made per call as in T2, its
decided-for-review 7) and 307,143 under the 4,972 layings (62 a chunk: 60 the growth of the
mesh's five arrays, one the array of the strips' slices, and the graded scratches' first warming
on each pool thread, about 1,500 in all). A chunk draws 95 to 184 parcels and 2,500 to 3,300
points, so nothing allocates a parcel or a point; the growth is logarithmic in a chunk's size.

**Decided for review (T2b).**

1. Off the core on the published surface (`SurfaceView`), not the road tool's view. The road
   tool's view has the query index (the old path's cost) but follows the core a publication
   later: an outline laid right after a road commit could stand on the ground before it, with
   nothing to lay it again. The published surface is brought to the core's state by the core's
   own release, before the plan's call returns.
2. A handle (`ParcelOutlineJob`, a `RefCounted`) carries the job to the script, so the node
   keeps no state of T2's; other option: a jobs field in `SimulationNode` (`simulation_node.rs`,
   not T2b's file).
3. The chunk's old mesh stays drawn until the new one lands; other option: the plan drawn at once
   on the heightmap's own heights, then replaced (two uploads an edit, and T2's counters would
   change).
4. The ground revision follows terrain edits only (the heightmap's height regions). A road edit
   or a building pad that regrades ground under another chunk's outlines does not lay them again
   (as in T2); the terrain payload's patch generations would, but they move with every road edit
   near a chunk and would lay chunks whose parcels did not change (T2's "that chunk alone").
5. `try_get_parcels_in_chunk` kept whole for tests and tools, waiting on the shared pool.
6. The Godot test's terrain edit appended (T2b-3), outside T2b-5's list.

**Left undone (T2b).** The query index on the published surface (above); road edits' and
building pads' regrading under another chunk's outlines (4 above); while a brush stroke runs the
outlines follow the stroke's published copy of the heightmap, as the terrain's own readers do.

### 19.18 As built: round X0

**Round X0 (`PARCEL-09` part 2, 2026-12-06, branch `parcel-x0`, for review).** The early look of
[19.9](#199-build-plan): the paint tool is in the Zoning palette beside the cell and parcel tools,
and the paint and its parcels are drawn in the game scene while it runs. Nothing grows on parcels
yet and the paint is not saved (S1): a save and a load give the city back without its paint.

| Thing | Where |
| --- | --- |
| The paint tile and the controls' place in the palette row | `godot/scripts/ui/zoning_panel.gd` (`paint_row`, `paint_button`, `paint_controls`) |
| The tile's handler; the controls in place of the cell controls while the tool runs; the console's way in | `godot/scripts/ui/main_ui.gd` (`_on_land_paint_changed`, `toggle_land_paint`) |
| The tool and the two drawings made beside the other tools; the tool run as the Zoning tool; the preview fed; refresh at a load or new world | `godot/scripts/core/input_manager.gd` (`_make_land_paint`, `set_land_paint`, `is_land_paint`, `land_paint_changed`) |
| The values' names, icons, colours and stock read again each time the tool starts | `godot/scripts/ui/paint_controls.gd` (`refresh_values`) |
| The console's `paint` through the palette | `godot/scripts/tools/paint_tool.gd` (`toggle`) |
| The paint's colours, one definition | `nodes/simulation_node/paint_api.rs` (`paint_colour`), read by `paint_values` and by `get_parcel_paint_palette` in `parcel_draw_api.rs` |
| The Godot test | `godot/tests/parcel_paint_palette_test.gd`; with `paint_tool_test` and `parcel_draw_test` in `run.sh`'s lists |

**How it works.**

- *The scene.* The input manager makes three nodes beside the other tools it makes at start
  (`PaintTool`, `ParcelPaintOverlay`, `ParcelOutlines`, children of the main scene); no `.tscn`
  file changed. The drawings get the simulation node and the scene's `StreamNode`; both are
  refreshed where the cells' overlay is (`_refresh_after_world_load`, a load and a new world).
  The tool's `preview_changed` is connected to the overlay's `set_preview`: each `paint_begin` and
  `paint_move` result is drawn as Rust returned it, and the empty preview the tool publishes at
  a commit and at every cancel clears it (`set_preview` with no texels calls `clear_preview`).
- *The palette.* A "Paint land" tile (the brush icon) stands in its own shell right of the cell
  controls. Its click runs the paint tool; the paint controls (the three gestures, the twelve
  values, the radius) then take the cell controls' place in the row, the zone profiles fold away,
  and the values' names, icons and stock are read again (a land use without stock greyed with
  its note, as the zone tiles are). A click on the marked tile gives Zoning back to the cell tool.
- *One tool at a time.* The paint runs as the Zoning tool (`Tool.ZONING`) with a flag, not as a
  tool of its own: the cell tool and the cells' overlay are off while it runs, and the paint tool
  and both drawings are off otherwise, so cells and paint are never drawn together. Every way
  out of Zoning ends it as it ends the cell tool: another tool (keys or tiles), Esc, right-click,
  Z or the Zoning dock button, a load. Choosing a zone type or profile (its tile, or 1 to 3) gives
  Zoning back to the cell tool. The gesture is cancelled by the tool's own events as round T1
  built them, and by any of the above through the tool's deactivation.
- *Shortcuts.* Ctrl+Z cancels a gesture in progress and takes back the last edit of any kind
  (the shared undo); Ctrl+Shift+Z paints an undone gesture again (the terrain strokes' redo).
  No new key: the paint has no shortcut of its own, and the number keys keep today's slots.
- *Idle.* Neither the tool nor the controls do frame work; hidden, the two drawings return at
  the top of their frame without a bridge call (T2's gate), shown they ask the book's change
  gates once a frame.
- *The colours.* `paint_colour(core, paint)` holds the three values that zone nothing and reads a
  land use's from its zoning profile (keep empty's when none is loaded); the palette's
  `paint_values` and the ground's `get_parcel_paint_palette` both call it.

**Where the plan was wrong or silent, and what was built instead.**

1. *A tool of its own* (19.7, row X, "the same tool exclusivity"). The tool list is a contract
   that existing tests assert (`road_walkway_preset_test` checks `InputManager.Tool`'s names, and
   the dock's buttons), and X0-2 forbids changing their expectations; the paint is therefore a
   mode of the Zoning tool, which gives it Zoning's exclusivity, cancels and dock mark for free.
2. *The nodes in the main scene* (19.9, row X, "the main scene"). Made at start by the input
   manager, as it makes the select, bulldoze, zebra and roundabout tools and the gridlock and
   junction drawings, rather than added to `Main.tscn`: no scene file changes.
3. *The paint controls' place.* They replace the cell controls in the row while the tool runs
   (19.9 is silent); beside them the row would be about 1,300 pixels wide.
4. *The stock* (19.7: greyed "as today"). The zone tiles read stock each time their menu opens;
   the paint controls were made once, before the packs load, so they read it again each time
   the tool starts (`refresh_values`).
5. *The gate's list* (the brief names T1's and T2's tests). This round's test joins them, headless
   beside the zoning tests; `parcel_draw_test` runs in the rendered 640 by 480 list (Forward+, its
   own 256 by 256 viewport), as 19.17 says.
6. *The headless window* is 64 by 64 pixels: the test sets the root window to the game's 1,920
   by 1,080 so the palette and the town are on it and pointer events reach them.

**Decided for review.**

1. The paint as a mode of the Zoning tool (above, 1). Other option: a tool of its own in
   `InputManager.Tool`, which changes the tool list existing tests assert.
2. The tile's place and look: its own shell right of the cell controls, the brush icon, "Paint
   land". Other options: a third workflow beside "Cells" and "Parcels" in the cell controls; a
   dock button of its own (the dock's buttons are asserted too).
3. The paint controls replace the cell controls while the tool runs (above, 3).
4. A click on the marked tile, and the console's `paint` when the tool runs, give Zoning back to
   the cell tool rather than ending Zoning. Esc ends it.
5. No shortcut for the paint, and the number keys unchanged while it runs (1 to 3 pick a zone
   type and so the cell tool; the cell tools' keys do nothing while their tiles are hidden).
6. The console's `paint` stays as a second way in: it opens the Zoning palette with the paint tool.
7. `debug_parcel_paint_fill` is kept: `parcel_draw_test` and the agent tools fill a block with it
   off the undo history.
8. This round's test is added to `run.sh`'s headless list (above, 5).
9. While the cell tool fades out (a fifth of a second after the paint starts) the cells' overlay
   still runs; the ground draws the paint meanwhile, as T2's gate says.

**The record of round X0** (2026-12-06; branch `parcel-x0`; fresh runs; every Godot run in a
throwaway profile and project copy made by `tools/godot_isolated.py`, as `run.sh --test` makes
them, under the run lock, the rendered one in gamescope's headless backend; no `SCRIPT ERROR` in
any log).

| Bar | Result |
| --- | --- |
| X0-1, the path by hand | Met. `parcel_paint_palette_test`, headless, by pointer and key events through `Input` on a town of four blocks in the game scene: Z opens Zoning with the cell tool; a click on the paint tile runs the paint tool in its place with both drawings shown and its controls in place of the cell controls; clicks on the controls' tiles pick the gestures and values; a brush drag previews (fed to the overlay) and its release commits exactly the last preview, which clears; a block fill and a stroke write texels; the paint's chunk revisions follow; Ctrl+Z gives back the revisions before the stroke and Ctrl+Shift+Z those after it; R in the middle of a drag ends the paint tool, cancels the gesture, clears the preview, hides both drawings, and its release writes nothing. Two planted faults (the preview not fed; the outlines left shown) made it fail with four errors. |
| X0-2, nothing else moved | Met. Z, 1, the cell controls' Fill tile and a click fill cells as before after the paint (the cell revisions move, the paint's do not). Existing Godot tests run fresh on this branch, all passed with no expectation changed: `zoning_cells_tool_test`, `zoning_road_tool_test`, `zoning_stock_test`, `zoning_reference_test`, `debug_console_test`, `road_walkway_preset_test` (the tool list and the dock), `inspect_lifecycle_test` (Esc), `road_types_test` (number keys), `selection_gesture_test`, `simulation_speed_input_test`, `network_tool_chunk_renderer_test` (the palette built without a scene), `camera_motion_test`, `wayland_input_test`, `core_busy_input_test`, `agent_inspector_test`. No `.tscn` changed. |
| X0-3, the colours | Met. One definition (`paint_colour`). The colours `paint_values` gives and the palette bytes `get_parcel_paint_palette` gives, printed by the test, are byte for byte the same with the branch point's library and this round's. `paint_tool_test` passes headless and `parcel_draw_test` rendered with its probes unchanged: tint (0.086, 0.275, 0.565), outline (0.99, 0.99, 0.99), unpainted (0, 0, 0), park preview (0.21, 0.50, 0.22). |
| X0-4, thin scripts | Met. The scripts pass events, tiles and Rust's arrays; no texel, block or land-use decision. Every edited or new `.gd` keeps its SPDX line and `##` header; no `print` added to a game script. |
| X0-5, idle | Met. With the paint tool not chosen, 30 frames, and 30 more with the cell tool running, ask, fetch and upload nothing (all seven counters of both drawings 0); with the tool chosen and nothing changing, 30 frames leave them as they were; hidden again after R, 30 frames leave them as they were. The paint tool does no frame work. |
| X0-6, scope | Met. The palette, input and console files above, `paint_tool.gd`, `paint_controls.gd`, the two API files, `run.sh`'s two lists, the new test and `docs/`. The two renderer scripts are unchanged. No `unsafe`, no dependency, no save change. |
| X0-7, the gate | Met. `cargo test --lib` in debug: 3,940 passed, 0 failed, 314 ignored; the bridge module's tests (`nodes::simulation_node`) 117 in 3.2 s. Clippy's warnings are the branch point's set (15 lines, compared as sets); `cargo doc --no-deps` gives no `missing_docs` warning. Godot: this round's test headless (8 s), `paint_tool_test` headless, `parcel_draw_test` rendered at 640 by 480, and the fifteen tests of X0-2, each alone. |

### 19.19 As built: round G1b

**Round G1b (`PARCEL-08`, section 18's round 11b, 2026-12-06, branch `parcel-g1b`, for review).**
The second half of G1: a building is placed on a free parcel or a joined plot of the book and
removed from it through the allocator, and every other building is taken land for the parcels.
Nothing in the running game places one yet (growth reads parcels from round G2); the tests do.
Not saved (round S1).

| Thing | Where |
| --- | --- |
| The slot: `resolve_parcel_slot(asset, plot, block, ...)`, a refusal with its reason (`ParcelSlotRejection`) | `allocator/placement/parcel_slot.rs` |
| The placement: `place_on_parcel(book, slot, ...)`; `Building::parcel_id = LandId::built(id)`; the building by its built id (`BuildingAllocator::parcel_buildings`, derived) | `parcel_slot.rs`, `allocator/mod.rs` |
| The plot as a placement reads it: `ParcelBook::plot_to_build(block, &FreePlot, land use)`, `free_parcel_to_build(key)` (`PlotToBuild`: block, key, origin, polygon, frontage flags, land use, generation, parcels); `FreePlot::side` for a strips group | `parcels/book.rs`, `book/free.rs` |
| The built parcel with its placing rectangle: `add_built_site(record, SavedSite)`, `BuiltParcels::site(id)`; `restore_built(id, record, site)` for an undo | `book.rs`, `book/built.rs` |
| Taken land (built land with no built id): `ParcelBook::set_taken_land(owner, polygons)`, `BuiltParcels::taken(owner)`; cut into each painted block (`free::taken_in_block`) | `book.rs`, `book/built.rs`, `book/free.rs` |
| The tap: two outboxes of the allocator, `land_noted` (every recorded site change: placement, move, removal) and `released_parcels` (built parcels whose buildings went), emptied into the book by `BuildingAllocator::tell_book` at each adoption of the book | `allocator/parcel_land.rs`, `allocator/site/query.rs` (`record_building_site_change`), `nodes/sim/core/lot_adoption.rs` (`adopt_parcel_book`) |
| What the book was told, counted: `LandCounters` | `book.rs` |
| Tests | `allocator/placement/parcel_slot/tests.rs` |

**The placement, as built.**

1. `ParcelBook::plot_for` picks the plot for the asset's need (`AssetEntry::plot_need`, its cell
   lot in millimetres), and `plot_to_build` gives its frontage flags: a strips group's edges on
   its side (`place::side_frontage` on the strips' block), any other plot's by geometry against
   the block's street edges (`check::frontage_flags`).
2. `resolve_parcel_slot`: the asset must be a zoned private building with an economy that
   resolves (as for a lot) and legal on the plot's land use (the one zoning profile of its zone
   type and density; corner assets are refused, section 15, 12). `place::place_site` gives the
   rectangle, the saved form and the pose; the pose goes to `f32` once (`SitePose::to_engine`).
3. The street attachment: the rectangle's front centre projected onto the ground roads near it
   (the road-edge R-tree, 40 m), the nearest by its road-side connection point, ties by edge id,
   as `closest_repair_frontage` picks: edge, side and `frontage_t`. The side must take buildings
   (`NoSidewalk`).
4. The checks: today's overlap with standing flat supports and fields (`Overlaps`); every
   Driveway's point on the front line within `MAX_FRONT_GAP_M` of its connection point
   (`DrivewayOffStreet`); today's `prepare_site_support` on the rectangle as on a lot (walls on
   a road, a Driveway at a junction, the Driveways' road heights, the pad, its setback ramps, the
   neighbours, the tie-in): `Site(reason)`.
5. `place_on_parcel`: `add_built_site` records the plot's world polygon, land use and generation
   (the block's release count) with the saved rectangle; the building is placed by
   `place_building_instance`, today's one placement (indices, entrance cache, site and terrain
   outbox, yard, construction), with the land `LandId::built(id)` and the applicant seed the
   plot's free key. `width_cells` and `depth_cells` are the asset's lot, `cell_x` and `cell_y` 0.

**The removal.** Both removal routines (`remove_building_at_index`, `remove_incompatible_building`:
demolition, clearance, expired compatibility, a road's take, the missing-asset path through
them) give up the land in one place (`vacate_land`): a zoning lot as before; a built parcel is
put in the release outbox whatever `VacatedLot` says, and released at the next adoption
(`release_built`: the record goes, each of its blocks' release count moves, its painted blocks
are cut again). Undo of a demolition captures the built parcel's record and rectangle before the
removal and puts it back under its id at the restore (`restore_built`: the release counts go back).

**Taken land (step 5, 19.5's "built land with id 0").** Every building not on a built parcel
takes its lot's rectangle (the pose and lot as `placement_site_corners` reads them, to the
millimetre) and the polygon of its field or extraction area (`FieldClearanceIndex::polygon_of`),
each counter-clockwise, kept by its owner (the building's handle bits). In each cut, the taken
land whose boxes touch the block's world cells is joined, cut to the outline and less the
block's built parcels (two integer overlays, `blocks/overlay.rs`), and each piece goes to the
split as a built parcel after the real ones. So no free parcel is offered across a cell
building, an explicit site, a field or an extraction area, and the cache's check from nothing
holds with it.

- *The tap and its bound.* `record_building_site_change` pushes the building's handle (one
  `Vec` push, the only change to today's placement and removal paths); `tell_book` at each
  adoption sorts the handles noted and sets each one's land: `O(1)` with nothing noted, else
  `O(k log k)` and per building a compare, and the index update and the cut of the painted
  blocks under its old and new land only when it changed. With nothing painted anywhere no
  block is looked up: a counter and no cut. After a load, a new world, a cleared store or a
  field or area written, every building is told again (`O(B)`). **Round G1c:** a field or area
  written notes only the buildings it touches, and an undo's restore its own building
  ([19.20](#1920-as-built-round-g1c)); the whole telling stays for a fresh book and a cleared
  store.
- *What it does not cover.* A taken piece with a hole (a building's land round a built parcel)
  is left out, since a built parcel is one simple polygon. The cells' own lots and paint do not
  read the parcel book (below).

**The other way: the cells beside a parcel building** (risk 6 of 19.11). A parcel building is
no explicit site to the cells (its land id is not none), so cell paint, cell lots and their
generation do not avoid its parcel: a cell lot may be cut over its yard or its site. What keeps
a cell building off it is placement's overlap test of flat supports
(`placement_overlaps_existing_flat_support`): a cell building whose pad would overlap a standing
pad (or a field) is refused, `SlotUnavailable` (tested: a lot made over a parcel house and its
spawn refused). A cell building whose pad clears the parcel building's pad may stand on that
parcel's yard. Exact keeping-apart of the two systems' land needs the cells to read the book,
which `PARCEL-12` makes moot.

**Section 19.16's zoning lookups, as answered** (numbers as in 19.16):

| Site | Answer for a built parcel | Test |
| --- | --- | --- |
| 1 `demand_site_entrance_reusing` | The door from the building's pose, its street from its attachment; a free key derives none (G2) | the zoning lookups test |
| 2 `VacatedLot::vacate` (now `vacate_land`) | The built parcel released through the outbox | the any-order test |
| 3 `compatibility_expired` | Kept while its road stands and takes buildings; a repaint's land use is G3's (grace) | the zoning lookups test |
| 4 the remaps of `remove_incompatible_building`, `remove_building_at_index`, undo's restore | No lot to remap (`zoning()`), the building found by handle | the zoning lookups and undo tests |
| 5 `recompute_derived_transforms` | The building keeps its pose; side offset and verges derived again | the zoning lookups test |
| 6 `attachment_repair_may_act`, `align_building_attachment_to_parcel` | No lot repair or alignment; its attachment after a road edit is R1's (18.2, path 2) | a street splitting its road |
| 7 `resolve_demand_building_action` | The building by its built id (`parcel_buildings`) | the zoning lookups test |
| 9 `commit_resolved_slot` | Unreachable with parcel land: a parcel placement goes through `place_on_parcel` | none |
| 16 undo's capture and restore | The built parcel captured and restored under its id | the undo test |
| 8, 10 to 14 (alternatives, a queued spawn's re-read, queued construction, planning's `available`, project owners, kept doors) | Left to G2: they name free keys of growth's candidates; each keeps its stated answer. Answered in round G2 ([19.21](#1921-as-built-round-g2)) | none |
| 15 `repaint_building_occupancy` | Left to S1 (the load) | none |
| 17 `publish_yards`, `replan_street_sides` | Left to T3 (the parcel's sides); a parcel building's yard key is its built land id, and in debug builds these two still assert, so a parcel building's yard reaching them in the game is T3's. Round G2: no hedge and no planting yet, no assertion ([19.21](#1921-as-built-round-g2)). Round T3: the yard laid from the rectangle and pose ([19.23](#1923-as-built-round-t3)) | none |

**Where the documents were wrong or silent, and what was built instead.**

1. *The attachment from the block's frontage* (the brief; 19.5: "the street edge of the block
   outline that the need's rectangle stands at gives the building's `edge_idx`"). On the grid
   town a block's `RoadBlock::frontage` named only three of its four streets: an outline edge the
   thinning made straight through a corner takes the road of its first chain edge, the cross
   street's arm (19.14, decided item 2), so the south curb of a block was labelled with the cross
   street, and a barber at a corner was attached 14 m away and refused as `DrivewayOffStreet`.
   Built: 18.2's own design, the projection onto the nearest road by the R-tree; the block's
   frontage is not read. Recorded for W2's rule; not changed here (not this round's file).
2. *The rectangle saved where S1 saves it* (18.1, step 5). The built parcel's record keeps its
   three fields; the rectangle is kept beside it in `BuiltParcels` (`site(id)`), so W2's tests
   and the record's byte-for-byte form are unchanged.
3. *Built land with id 0* (19.5). Built ids are the book's counter from 0 (19.16), so id 0 names
   a real built parcel. Taken land is kept apart from the built parcels, by owner, with no id.
4. *A field's or extraction area's land.* 19.5 names "its site's lot"; a field's land is its
   field polygon as well, which reaches far past the lot: both are taken.
5. *The one tap* (step 5). A placement's tap alone would miss moves (a lot that follows a road
   edit) and undo's restore: the tap is the site change record every one of those makes, and
   the restore notes its building itself.
6. *18.3's slope column* ("holds unchanged"). Measured on a parcel of large land beside one
   straight street climbing along it (`every_kind_on_every_grade_record`), the kinds build to
   other grades than the hillside matrix's on lots: below. **Round G1c** found the column was
   out of date, not the parcels: lots and parcels agree on the same ground
   ([19.20](#1920-as-built-round-g1c)); the table below is corrected.
7. *Removal while the book is in a job.* The release cannot reach the book from the allocator,
   which does not own it; the outbox waits for the next adoption, which every reader makes
   first, so no reader sees the parcel still built.

**Every kind on a parcel, flat and sloped** (bar G1b-3; the land north of one straight street
of 160 m on a 512 m world climbing along the street, painted with the kind's land use; the
first plot `plot_for` gives; `every_kind_builds_flat_and_on_its_slope_and_is_refused_steeper`
asserts the steepest that builds and the next grade's refusal). **Corrected in round G1c**
([19.20](#1920-as-built-round-g1c)): the grades between were G1b's coarse list, so three refusals
came later than they do, and the last column is the lots' current matrices, which agree:

| Kind | Need | Flat | Steepest built | Refused at | Reason | Hillside matrix on lots |
| --- | --- | --- | --- | --- | --- | --- |
| `house_1` | 20 x 30 m | yes | 14 % | 15 % | setback ramp too steep | 14 % |
| `house_1_left`, `_right` | 20 x 20 m | yes | 13 % | 14 % | setback ramp too steep | 13 % (G1c's record; not in the matrices) |
| `rowhouse_1` (joined plot) | 40 x 30 m | yes | 8 % | 11 % | support tie-in | 8 % (`setback_ramps.rs`) |
| `kiosk_1` | 10 x 10 m | yes | 25 % | 30 % | support tie-in | 25 % |
| `barber_1` | 20 x 20 m | yes | 15 % | 16 % | setback ramp too steep | 15 % |
| `pharmacy_1` | 30 x 40 m | yes | 11 % | 12 % | setback ramp too steep | 11 % |
| `grocery_store_1` | 40 x 50 m | yes | 18 % | 20 % | setback ramp too steep | 18 % |
| `machinery_factory_1` | 50 x 40 m | yes | 15 % | 16 % | setback ramp too steep | 15 % (`setback_ramps.rs`) |
| `food_processing_factory_1` | 60 x 40 m | yes | 11 % | 12 % | setback ramp too steep | 11 % (`setback_ramps.rs`) |

The grades between were those of G1b's record (0, 4, 8, 11, 14, 15, 18, 25, 30 %); round G1c's
add 7, 12, 13, 16 and 20 %, and the ground across the street (18.3). G1b's reading that the row
houses and the factories build steeper here than on lots compared with `TERRAIN-82`'s first
record; the lots' current matrices give the same grades as the parcels.
The mirror (18.8): every anchor of a `_left` and a `_right` house placed on parcels stands,
through the building's pose and `building_local_xz_basis`, where the need's reading of the
saved rectangle puts it within 1 cm, and their drives stand at opposite ends of their sites.

**Decided for review.**

1. Ties between lands of the two systems keep the raw id's order as the last tie-break (the
   orchestrator's decision, from G1a): a zoning lot before a built parcel before a free key.
2. A building's applicant seed on a parcel is the free key it was placed from, never the built
   id (`CITY_APPLICANT_SEEDS` shares the built range's bit) (the orchestrator's decision).
3. Owners for supply's rows are round G2's (the orchestrator's decision).
4. The attachment by projection onto the nearest ground road (18.2's design), not the block's
   frontage labels (item 1 above). Other option: fix the thinning's label in W2's block maker
   and read the frontage.
5. A built parcel is released whatever `VacatedLot` says, a road's take included (19.3: "a
   road's take removes the building and releases its parcel in the same edit"), through an
   outbox read at the next adoption. Other option: hand the book to every removal routine
   (their signatures and every caller change).
6. The compatibility check keeps a parcel building while its road stands, with no land-use
   test: the land use of its built parcel and a repaint's grace are G3's. Other option: give the
   check the book now (it has none in the schedule's daily phase).
7. Taken land as the lot's rectangle and the field or area polygon, joined and cut per block at
   each cut; a piece with a hole left out. Other option: subtract the taken land from the block
   outline before the split (a change of the split's input, sections 6 to 12 frozen).
8. A field or extraction area written, or the store cleared, tells every building again
   (`O(B)` on that edit). Other option: an index of the areas' owners. **Replaced in round G1c**
   ([19.20](#1920-as-built-round-g1c)): the write's own list of touched owners.
9. Corner assets are refused on parcels (`NotLegal`; no corner asset is shipped, section 15,
   12).

**The record of round G1b** (2026-12-06; branch `parcel-g1b` from `4cd0a929a`; fresh runs).

| Bar | Result |
| --- | --- |
| G1b-1, place and remove in any order | Met. `buildings_are_placed_and_removed_on_parcels_in_any_order`: on the grid town of 3 by 3 blocks of 100 m (round W2's), with the frozen pack's stock, a block each of houses, row houses (joined plots of two or three parcels) and shops, two of industry (a factory on a joined node of the box split's tree each) and one of shops for the grocery, and the large land west of the grid painted with houses: 14 buildings placed (the three houses, two row houses, kiosk, barber, pharmacy, grocery, both factories, two houses on large land, one more house) and removed in three orders (as placed, reversed, odd first). After every step: the cache equals cuts from nothing (round W2's check), both checks of the kernel are clean on every cached cut, every built parcel is the polygon placed byte for byte, and once all are removed every block's free parcels are those of the painted town. `placing_the_same_list_twice_gives_the_same_city`: two towns given the same list give the same land ids, poses and attachments as bits, the same built parcels with their rectangles, and the same semantic fingerprint. |
| G1b-2, a whole building | Met. `a_building_on_a_parcel_is_a_whole_building`: its entrance on its own road and side, a side with a sidewalk, with walking and driving lanes; a car route from the town's far corner to both ends of its road (`find_path` on a routing hierarchy built from the town); its pad solved and its site published; in the 512 m building index; removed, the semantic fingerprint (without the treasury, which a demolition pays), the building index, the entrances, the sites, the book's built parcels, taken land and free parcels equal those before it was placed. |
| G1b-3, every kind | Met: the table above; `every_kind_builds_flat_and_on_its_slope_and_is_refused_steeper` and the mirror test `a_left_and_a_right_house_stand_as_their_sites_say`. |
| G1b-4, the two systems | Met as stated above. `a_cell_lot_building_is_taken_land_and_keeps_off_parcel_buildings`: a house on a zoning lot in a painted block takes its lot, no free parcel crosses it, a parcel house placed after stands clear of it, both removed give the painted block's parcels back; a lot made over a parcel house and its spawn: `SlotUnavailable`. `explicit_sites_fields_and_extraction_areas_are_taken_land`: an explicit farm with a 4 ha field and an explicit mine with a 4 ha extraction area each take their lot and area; no free parcel of the large land beside crosses them (4 and 4, and 5 and 5 free parcels in the two blocks); removed, 6 and 6. |
| G1b-5, nothing else moved | Met. Round G1a's land record (`land_record`, the test profile with debug assertions on) on the branch point and on the branch: all 26 hourly lines equal, the first save byte-equal, and the branch point's save loaded by the branch and continued saves the same bytes (`b428f387366d8534`). `cargo test --lib` in debug: 3,942 passed, 0 failed, 315 ignored (the branch point's 3,933 and 313 with this round's nine and two); no expectation changed. W1's and W2's tests pass unchanged in what they assert (W2's helpers were made `pub(crate)` for this round's tests). |
| G1b-6, 19.16's sites | Met for the sites a parcel building reaches (the table above, each with a test); 8, 10 to 15 and 17 listed for G2, S1 and T3 with their reasons. No release-build path removes, refuses or ignores a parcel building as a missing lot: the compatibility check, the remaps, the derived transforms, the attachment repair and the planned actions give the parcel's answer. |
| G1b-7, cost | Met as a record (below): the book's part 0.28 and 0.24 ms at the median, 1.1 and 1.2 ms at worst; the allocator's 0.08 ms to place, 4.2 ms the bulldoze; the tap on a cell-lot removal far from paint one count and no cut. |
| G1b-8, scope | Beyond the row's files: `nodes/sim/core/lot_adoption.rs` (the tap's one call), `nodes/sim/core/snapshot.rs` and `nodes/sim/undo.rs` (undo, site 16), `allocator/entrance.rs` and `allocator/site/query.rs` (sites 1 and the tap), `agriculture/clearance.rs` (`polygon_of`, an accessor), `parcels/blocks.rs` and `blocks/overlay.rs` (the overlay made visible to the book), `book/tests.rs` (helpers made `pub(crate)`). `parcels/place.rs` unchanged. No `unsafe`, no dependency. |
| G1b-9, the gate | Clippy's warnings are the branch point's set; no `missing_docs` warning; the debug suite as above (7 min 12 s wall beside a release build); this round's tests 2.1 s, the parcel module's 5.9 s. |

*G1b-7: a placement and a removal on the benchmark city*
(`parcel_placement_record_on_the_benchmark_city`; the city built in the run,
`PopulatedCity::build(30_000)`, its book made from its roads as a load makes it; every block of
large land round the city filled with houses through the fill gesture; a house placed on the
plot `plot_for` picks in each of 30 of those blocks and removed again; release, eight workers on
the performance cores, under the exclusive timing lock; one run, the binary of `448aafa03` with
this test's timed release; its two removal rows printed under the earlier labels):

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 \
  $TEST_BINARY simulation::buildings::allocator::placement::parcel_slot::tests::parcel_placement_record_on_the_benchmark_city --exact --ignored --nocapture
```

| 30 samples, ms | Median | Worst |
| --- | --- | --- |
| Book: the built parcel added, its block cut again (`add_built_site`) | 0.275 | 1.130 |
| Book: the built parcel released, its blocks cut again (`release_built_of_building`) | 0.235 | 1.185 |
| Allocator: the slot resolved and the building placed (`resolve_parcel_slot`, `place_building_instance`) | 0.078 | 0.105 |
| Allocator: the bulldoze and the adoption after it (today's removal: evictions, remaps, undo capture) | 4.210 | 4.782 |

Bounds: the book's part is `blocks_under` (`O(k (log B + v n))`) and the cut of the painted
blocks the parcel lies in (the cut's own cost, section 3.12); the allocator's is one `rect_fit`,
the attachment's `O(log E + r x knots)` and today's support solve.

The first telling of every building's land (as after a load): 10,462 buildings, 4.33 ms, no
block cut (nothing painted under them). **The tap on a cell-lot building with nothing painted
near it** (the building nearest the city's centre removed, then put back by undo): the removal
told one owner, its land changed, no block cut, the adoption after it 0.0003 ms. A finding: the
undo told every building again (10,463), because the restore writes the field and extraction
indexes (`field_clearance_mut`), which mark a full telling (decided item 8): about 4.3 ms on an
undo of a demolition in this city, no cut (round G1c: one building, [19.20](#1920-as-built-round-g1c)). Today's cell placement path changed by one `Vec`
push in `record_building_site_change` and the land's release in one match, so the C B B C
benchmark of that path was not run; the F-level session is the landing's.

### 19.20 As built: round G1c

**Round G1c (`PARCEL-08`, 2026-12-06, branch `parcel-g1c`, for review).** Three findings of
round G1b ([19.19](#1919-as-built-round-g1b)), each read to its cause. Nothing in the running
game places on a parcel yet; no rule of the split or the terrain changed.

**1. The block's frontage labels, removed.** Round W2 gave each street edge of a block's
outline the road edge and side it fronts (`RoadBlock::frontage`, [19.14](#1914-as-built-round-w2)).
Its readers, from the code: none in the game. The placement attaches a building by projecting
its rectangle's front onto the roads near it (18.2, round G1b); the paint's cut, the book, the
drawing and the bridge never read it; the roots (`reach.rs`) only carried it to their own
blocks. The rest were the tests' comparisons "as land" (`land_of`, `as_land`), which existed to
ignore it, the paint tests' hand-made blocks and the store benchmark's `without_keys`. So it was
removed, with its making in the chains, loops, hole cut, large land and roots; the block maker
is round W1's again but for `split_blocks` (W2's, kept) and the overlay G1b made visible. What
it cost: it named graph edge ids, so a road split gave the far half of the split edge a new id,
the node at its far end other chains, and the store remade every block along that half.

- *Products.* The block maker's products record (`PARCEL06_RECORD_FULL` over the parcel
  module's tests and W1's book tests, section 3.15) holds every line of the record taken before
  round W2 (the binary of `918dfa3e2`): the 67 tests in both, 16,771 lines with their hashes,
  equal; every one of the 12,186 lines made on pool workers there is in the new record. Against
  the branch point every full line (land, place, key, outline, kinds, sides) is equal and every
  hash line differs: the field is gone and nothing else moved.
- *The store's pinned counts* are round B4's again: a street through a block 4 loops, 7 pieces
  changed, 684 chain vertices, 4 blocks (W2: 7, 9, 1,248, 7); an edit on a town's edge 5 loops,
  8 pieces, 4 blocks (W2: 6, 9, 5); the benchmark city's street 4, 4 and 7 (W2: 7, 7, 9). The
  store equals blocks from nothing after every edit of the existing lists (the store's tests,
  unchanged), and W2's and G1b's tests pass with what they assert about parcels unchanged.
- *The store benchmark's record* (the method and workload of 3.12, `--record 1500` on the
  roads file of round B5, one run under the exclusive timing lock on the eight performance
  cores, 51 s, release bench binary of the tree at `38f2f7cba`): every product hash of the
  record (the blocks each edit made, with and without keys, and the lists after) is round C1's;
  the counters are round B4's and B5's at every background and in every sample.

  | Median block work, one worker, ms | Half | Whole | Double | Ratio |
  | --- | --- | --- | --- | --- |
  | A street through a block: round B5 | 0.281 | 0.283 | 0.286 | 1.017 |
  | Round C1 | 0.283 | 0.286 | 0.288 | 1.018 |
  | Round G1c | 0.284 | 0.287 | 0.290 | 1.021 |
  | A street out of the city's edge: round B5 | 0.652 | 0.655 | 0.657 | 1.008 |
  | Round C1 (large land changed, 3.5) | 0.796 | 0.797 | 0.799 | 1.004 |
  | Round G1c | 0.799 | 0.801 | 0.802 | 1.005 |

  Both bars of 3.12 (1 ms, a ratio of 1.1) are met. On eight workers the street through a block
  takes 0.192, 0.205 and 0.210 ms (ratio 1.093; C1 0.180, 0.187, 0.191) and the street out
  0.781, 0.777 and 0.788 ms: the contract's bar is one worker's.

**2. Parcels and lots on the same ground.** G1b's table read the row houses to 8 % on a parcel
against 4 % on lots, the machinery factory 15 % against 4 % and the food factory 11 % against
flat only. From the code: both placements end in the one support solve,
`prepare_site_support` (walls on a road, a Driveway at a junction, the Driveways' road heights,
the front gaps, the pad, its setback ramps, the neighbours, the tie-in), the lot's from
`execute_demand_spawn_action`, the parcel's from `resolve_parcel_slot`; neither runs a ground
check the other does not. Run side by side on the `TERRAIN-82` fixture's street
(`lots_and_parcels_on_the_same_ground_record`: every kind of the frozen pack, the street
climbing 0 to 30 % along it and the ground rising and falling 0 to 60 % across it, 340 grades a
placement): (a) a lot where the hillside matrices place one (the street's middle, its front
10 m from the centreline), (b) the parcel `plot_for` picks, (c) a lot at the parcel's own pose.
(c) gives (b)'s centre and support height wherever a lot can stand there (to 1 cm once: the
grocery at 14 %, the lot's pose read from cells), and (a) gives (b)'s verdict and reason at all
340 grades. So the solves do not part. (c) is refused `FrontageOutOfBounds` for the kiosk, the
barber and the pharmacy on the level street (flat and across), where their first place on the
parcel begins at the street's end and a zoning lot's frontage runs out: the lot tool's limit,
no ground rule; on the climbing street they stand there and agree.

What G1b compared with: the "hillside matrix" of 18.3 was `TERRAIN-82`'s first record
(2026-11-30), taken before the setback ramp (`BUILD-05`) and the frozen pack's 10 m setback
designs, which moved the row houses and both factories out of `hillside_kinds.rs` into
`setback_ramps.rs`. In `hillside_kinds.rs` the default of 4 % now covers only the coal mine and
the small parking lot; `setback_ramps.rs` gives the row houses 8 %, the machinery factory 15 %
and the food factory 11 %, the parcels' own grades. G1b's grade list (0, 4, 8, 11, 14, 15, 18,
25, 30 %) also left gaps: the 2 x 2 houses build to 13 %, and the barber, pharmacy, grocery and
factories are refused at 16, 12, 20 and 12 to 16 %, earlier than its table said. No rule was
changed; 18.3's sentence and table and 19.19's table are corrected.

| Kind | Along the street: steepest, refused at (reason) | Across, rising or falling: steepest, refused at (reason) |
| --- | --- | --- |
| `house_1` | 14 %, 15 % (setback ramp) | 30 %, 35 % (setback ramp) |
| `house_1_left`, `_right` | 13 %, 14 % (setback ramp) | 35 %, 40 % (setback ramp) |
| `rowhouse_1` (joined plot) | 8 %, 11 % (tie-in) | 35 %, 40 % (tie-in) |
| `kiosk_1` | 25 %, 30 % (tie-in) | 40 %, 45 % (tie-in) |
| `barber_1` | 15 %, 16 % (setback ramp) | 35 %, 40 % (tie-in) |
| `pharmacy_1` | 11 %, 12 % (setback ramp) | 30 %, 35 % (tie-in) |
| `grocery_store_1` | 18 %, 20 % (setback ramp) | 25 %, 30 % (setback ramp) |
| `machinery_factory_1` | 15 %, 16 % (setback ramp) | 30 %, 35 % (tie-in) |
| `food_processing_factory_1` | 11 %, 12 % (setback ramp) | 30 %, 35 % (tie-in) |

`every_kind_builds_flat_and_on_its_slope_and_is_refused_steeper` asserts each kind flat, on
its steepest grade and refused on the next, along, rising across and falling across, with the
lot's verdict equal on every sloped grade. Rising and falling across gave the same grades for
every kind. The grades are those of the record (along 0, 4, 7, 8, 11 to 16, 18, 20, 25, 30 %;
across in steps of 5 % from 20 %), so a refusal lies between the two named.

**3. The tap tells what an edit touches.** G1b's writers of the field and extraction-area
indexes (`field_clearance_mut`, `extraction_clearance_mut`) set a flag that made the next
adoption tell every building's land again: any field or area written, the removal of a farm
or mine (its swap remap writes the index), and every undo of a demolition (the restore writes
both indexes), 4.3 ms at 10,462 buildings. Built: the two writers return `AreaWrites`
(`allocator/parcel_land.rs`), the index's own three writes, each noting for the tap the
building of every polygon it adds, replaces or drops: the write's own list of touched owners,
read as handles at the write, so a later swap removal moves nothing of it. `set` notes the
building when it held a polygon or is given one; `clear` notes every owner it held (a load's
rebuild); a swap removal's remap notes nothing (the removed building's own site change notes
it, the moved one keeps its polygon). The undo's restore already notes its building. The
whole telling stays where it is the truth: a fresh book (a load, a new world) and a cleared
store. Bound: `O(1)` a write beyond the index's own, `O(n)` a clear of `n` owners; the tap's
telling is then `O(k log k)` for the `k` noted, as for a placement. `FieldClearanceIndex`
gained one accessor (`owners`); `extraction.rs` one `mut`.

- *By counters* (`the_tap_tells_what_an_edit_touches_in_a_town_of_any_size`): a flat street with
  an explicit farm and a 4 ha field and houses on zoning lots along it, 8 buildings and twice
  as long with 16, nothing painted: a house's demolition, its undo, and the field written again
  each tell one owner, change one and cut no block, in both towns; after a save and a load the
  fresh book is told every building once (8 and 16).
- *The book equals telling everything* (`the_tapped_book_equals_telling_everything`): two
  streets, land beside the farm painted with houses, a field, an extraction area, two houses on
  parcels, one on a zoning lot, the field written again over the painted land, the demolition
  and undo of a parcel house, the lot house, the farm and the mine, then the farm removed: after
  every step, telling every building again changes no owner's land, cuts no block, and leaves
  the taken land and every free parcel as they were. A planted fault (`set` noting nothing)
  failed both tests.

**The record of round G1c** (2026-12-06; branch `parcel-g1c` from `0124ff61c`; fresh runs).

| Bar | Result |
| --- | --- |
| G1c-1, the frontage | Met. Readers: none in the game (above); removed. The store's pinned counts are round B4's and B5's again; the store equals blocks from nothing after every edit of the existing lists; W2's and G1b's tests pass unchanged in what they assert about parcels. The benchmark's record: medians 0.284 to 0.802 ms, ratios 1.021 and 1.005 (bars 1 ms and 1.1). |
| G1c-2, parcels and lots | Met: the cause above, the two solves side by side on 340 grades; 18.3's and 19.19's tables corrected; `every_kind_builds_flat_and_on_its_slope_and_is_refused_steeper` for every kind, along and across both ways. |
| G1c-3, the tap | Met: one owner told for a demolition, its undo and a field write, in towns of 8 and 16 buildings; a load tells each building once; the book equals telling everything after a mixed list; a planted fault caught. |
| G1c-4, nothing else moved | Met. Round G1a's land record (`land_record`, the test profile) on the branch point and on the branch: all 27 lines equal (built, demolished, 24 hours, the saves), the first save byte-equal, and the branch point's save loaded and continued saves the same bytes (`b428f387366d8534`, as in G1b). `cargo test --lib` in debug: 3,951 passed, 0 failed, 316 ignored. No expectation changed but the store's pinned counts (back to B4's) and the kinds table (finding 2). |
| G1c-5, scope | `parcels/blocks.rs`, `parcels/blocks/` and their tests, `parcels/paint/tests.rs` (the hand-made blocks lose the field), the store benchmark, `allocator/placement/parcel_slot.rs` (a comment) and its tests, `allocator/mod.rs` and `allocator/parcel_land.rs` (the writers), `agriculture/clearance.rs` (`owners`) and `extraction.rs` (one `mut`), the documents. Not `godot/`, `nodes/`, the vegetation API or growth; no save change, no `unsafe`, no dependency. |
| G1c-6, the gate | Clippy's warnings are the branch point's set; no new `rustdoc` warning (no `missing_docs`); the debug suite as above (5 min 5 s wall); the parcel module 233 passed, 23 ignored in 6.2 s; the allocator's parcel tests 11 in 5.7 s. |

**Decided for review.**

1. The frontage removed rather than fixed at corners: nothing reads it, and a label of graph
   ids costs the store its locality on every split. Other option: fix the thinning's label and
   keep the cost, if a later round needs a block to name its roads (the projection of 18.2 does
   not).
2. Finding 2 answered as "the matrix was measured otherwise": the table and sentences corrected,
   no rule changed. The grades across the street (25 to 40 %) are a record of today's rules on a
   plane with the street level; no fixture of the terrain asserts them for lots.
3. The tap's list of touched owners is the index writes' own (handles noted at the write), not
   an index of area owners kept beside the indexes: no new structure. A write of nothing over
   nothing notes no one; a clear notes every owner held.
4. A cleared store (a new world) keeps the whole telling, as a fresh book does.

**Left undone.** The G1b record on the benchmark city (`parcel_placement_record_on_the_benchmark_city`,
a release build) was not run again: its undo line would now tell one building where it told
10,463; the counters of the towns of 8 and 16 buildings are this round's evidence. Cell paint
and cell lots avoiding a parcel building's yard (19.11, risk 6), growth on parcels, the save and
anything drawn are later rounds'.

### 19.21 As built: round G2

**Round G2 (`PARCEL-08`, 2026-12-06, branch `parcel-g2`, for review).** Growth reads parcels:
in the running game, buildings grow on painted land beside the cell lots, through today's
planning, admission and queue. Where nothing is painted with the paint tool, growth is today's
bit for bit. The save of built parcels and of the paint is round S1's; until it lands, a save of
a city with buildings on painted land is refused (below).

| Thing | Where |
| --- | --- |
| The scan of the painted blocks' free parcels, beside the cell scan in each zone slot's setup | `allocator/placement/parcel_slot/growth.rs` (`collect_parcel_spawn_candidates`), called by `collect_demand_spawn_candidates_from_assets` (`placement.rs`) |
| The book in planning: `BuildingSiteEnvironment::parcels` (the book as the frame adopted it; `None` while a road commit's job holds it, and in fixtures without paint) | `allocator/placement/feasibility.rs`; set in `nodes/sim/core/state.rs` |
| A land's plot read again (`free_land_plot`), the proposed site's pose and door (`free_land_pose`), a queued spawn's placement (`execute_parcel_spawn`), the alternative on the same land (`parcel_spawn_alternative`), availability (`free_land_available`) | `growth.rs` |
| The owners of supply's rows for free land (risk 2) | `economy/demand/supply/parcel_owners.rs`, read by `supply.rs`, `supply/site_rows.rs`, `supply/buyers.rs` |
| The save guard | `SimCore::parcel_land_save_refusal`, `nodes/sim/save_load.rs`; shown by `get_save_refusal` (`nodes/simulation_node/world_api.rs`) through the save browser's refusal line (`godot/scripts/core/input_manager.gd`) |
| Tests | `parcel_slot/growth_tests.rs`, `nodes/sim/core/scenario/parcel_cases.rs`, `supply/parcel_owners.rs` |

**A growth hour, as built** (19.3, "a growth hour").

1. *The scan.* At each zone slot's setup, beside the cell lots, every painted block with a free
   parcel zoned for the slot's zone is read, in parallel by block on the extension's pools; the
   candidates are sorted with the lots' after, so the result does not depend on the workers.
   For each zoned free parcel (a key held twice is not offered, 19.5) the legal assets of its
   land use's one profile, corner assets left out, are tried: the need's pose by
   `place_site` (`rect_fit` at the frontage flags `plot_to_build` gives, a dead end's cap
   included), the attachment by projection (18.2), the sidewalk, the overlap with standing pads
   and fields, `DrivewayOffStreet`, and today's site solve through the shared feasibility cache,
   as the lots' are solved. The preferred asset is the least of today's selection tuple
   (`spawn_selection_key`, which the cell scan now shares) with the parcel's free key as the
   land and its block's release count as the generation. An asset whose need fits no single free
   parcel of its land use in the block asks the block once per distinct need for the plot the
   picking rule gives (`ParcelBook::plot_for`, keyed by the block's key), and the plot's best
   asset is offered there.
2. *The land of a candidate.* One parcel: its free key. A joined plot: the free key of its first
   parcel (its least place among the block's parcels), so the book finds the land again from the
   key alone, in a running game and a loaded one; where a single parcel's candidate names the
   same land, it stands (one parcel is taken when one will do).
3. *The order.* `DemandSpawnCandidateSortKey` gained `place`: a parcel's `frontage_t` along its
   attachment's edge, after the side and the "beside a building" rule; every cell lot has 0
   there, so the lots' order is unchanged. A parcel candidate sorts by its attachment's edge and
   side, then by its place along the edge, then by need and profile, then by the raw land id
   (a zoning lot before a built parcel before a free key, decided in G1b). The rule of growth
   beside standing buildings (`ZONE-20` rule G) is not applied to parcels (decided for review).
4. *Planning, admission and the queue* are today's. Nothing of the pass writes the book; supply's
   owner table and the kept doors are derived tables of the supply (below), not books of the
   pass, so no `journal_*` hook was added and the books' fingerprints are unchanged.
5. *At its minute* a queued spawn on free land reads its land again (`free_land_plot`): the free
   parcel, when the asset's need fits it; else the plot the picking rule gives the need in the
   parcel's block now, when that plot's first parcel is still the land's. Anything else is gone:
   `ParcelUnavailable`, as a retired lot's. A found plot is resolved with every check of
   `resolve_parcel_slot` and placed by `place_on_parcel`, the applicant stream seeded with the
   queued land's key (19.16, 3). So a block's free parcels are read again after each building.

**Bound of the scan.** `O(F x N + J)` placements for the `F` zoned free parcels of the painted
blocks, the `N` distinct needs of their land uses' assets (a pose and attachment once per need
on a parcel) and the `J` joined requests (one per block and distinct need), each one `rect_fit`,
the attachment and a cached site solve; `O(B / p)` blocks a worker. With nothing painted it is
one count: `O(1)` a slot. Per worker the rectangle scratch, the frontage flags, the poses of a
parcel, the asset id of the placement tried and the block's flags are reused, so nothing is
allocated per parcel or per asset tried; what is allocated: one `Block` per block read (its
normal form), the plots of joined requests, and one asset id per candidate offered (as the cell
scan's). The site solves on a cache miss allocate as the lots' do, and the placement's checks
shared with the lots (the pad's polygon of the overlap test) allocate what they allocate for a
lot. The parcel scan's cached solves of free land are pruned by the scan of their zone
(`prune_parcel_site_feasibility`): a key it no longer read goes; the cell scan's own prune
leaves them. That prune walks the cache once a scan, as the lots' prune does, while any solve of
free land is cached; never in a city where nothing was painted.

**Owners of supply's rows** (19.11, risk 2). A free parcel key the book holds once takes a slot
(`ParcelOwners`), kept while the key stands; a key that goes lets its slot go; new keys, in
ascending order, take the least slot let go, then the next. Its owner is the live building count
plus the zoning lots plus its slot, fixed for the epoch as the lots' are. A slot whose key or
land use changed is logged (`IndexChangeLog`) under the slots' revision, which is the ninth field
of `site_rows_key`, so the prepared rows regenerate those owners alone (the lots' own merge, the
slots following the lots in its parcel block), as a lot whose occupancy changed; a free parcel's
rows are those of the legal assets of its land use whose door stands on its plot. The table is
read again only when the book's free revision moved: `O(1)` otherwise, else `O(B + P)` compares
of keys for `B` painted blocks and `P` free parcels and `O(log P)` a key that came or went; with
nothing painted `O(1)`. Unsaved: after a load the first preparation makes the rows whole, as
today. The kept doors of free land (`SiteDoors`) are dropped whenever the book's free revision
moves, since a free parcel's plot is a preview; the lots' kept doors are not.

**19.16's sites, as answered** (numbers as in 19.16):

| Site | Answer for free land of the parcel system | Test |
| --- | --- | --- |
| 1 `demand_site_entrance(_reusing)` | The door of the site the land's plot gives the asset now (`free_land_pose`); none without the book | the zoning lookups test |
| 8 `select_demand_spawn_alternative` | The least selection tuple among the land's other accepted assets, each on the plot its own need takes from the land; none without the book | the zoning lookups test |
| 10 `execute_seeded_demand_spawn_action` | Placed through the book (`execute_parcel_spawn`); without the book `ParcelUnavailable` | the zoning lookups test, the three previews tests |
| 11 `set_queued_construction_with_entrances` | An entry on land the book holds is kept, one on land gone is skipped as stale | the zoning lookups test |
| 12 `plan_private_building_actions` (`available`) | `free_land_available`: the book holds the key | the zoning lookups test |
| 13 `supply/buyers.rs` `project_owner` | The key's slot after the lots; a key with no slot (new since the preparation) stages no owner | the owners test, the painted town (shops and factories funded) |
| 14 `supply/doors.rs` `SiteDoors::door` | Kept as a lot's, dropped when the book's free parcels change; test builds check the kept door equals a fresh derivation | the painted town |
| 17 `publish_yards`, `replan_street_sides` | A building on land of the parcel system gets no hedge and no planting yet (the yard round's, T3); no street side planned again; no assertion. Replaced in round T3 ([19.23](#1923-as-built-round-t3)): its hedge and planting as a lot's | the zoning lookups test |

No release path removes, refuses or ignores a parcel building as a missing zoning lot: the
remaining zoning lookups of land ask `zoning()` (no assertion) and give the parcel's answer above.

**The save guard (temporary; removed in round S1, [19.22](#1922-as-built-round-s1)).** `SimCore::parcel_land_save_refusal` was asked
at the one entry every save takes (`save_game_at`, under `save_game_settled` and
`save_game_internal`; the game's save, the debug console's and the tests'; the game has no
autosave): a building on a built parcel, or a queued, planned or optional spawn on free land,
refuses the save before anything is written, with a reason the save browser shows on its status
line, as it shows a refused load. A building on a parcel would not load (19.16, site 15), and a
free key does not fit the queue's and plan's signed columns (19.16, 2), whose writer already
refused it without a reason. A city with paint and none of these saves as today, without its
paint (unchanged from round T1).

**Where the documents were wrong or silent, and what was built instead.**

1. *The frontage from the block* (19.3, step 2; 19.5). Round G1c removed the block's frontage;
   a candidate's edge, side and place are its attachment's, by projection (18.2).
2. *A joined plot's key* (19.5: "a joined plot's key is that of its polygon"). The book indexes
   single free parcels only, so a queued spawn could not find a joined plot by its polygon's key.
   The plot's built parcel and record keep their polygon; the candidate's land is the plot's
   first parcel's key, and the plot is found again by the need (above).
3. *Staleness and "the block cut first if stale"* (19.3, step 4; 19.4). No block is stale since
   W2: every read is of a current cut.
4. *"No journal hook"* (19.3, step 3) holds; silent on supply's owners and doors, which are new
   derived tables of the supply (above).
5. *The applicant seed* (19.16, 3): the queued land's key, for a joined plot its first parcel's,
   which planning seeded its proposal with; the plot's own key (G1b's `place_on_parcel`
   default) is used only when no seed is given.
6. *The save guard* (the brief named buildings): it also refuses queued and planned spawns on
   free land, whose save failed already, now with a reason.
7. *Availability counts* (silent): free parcels count as free lots of their zone, a parcel
   neither offered alone nor in a joined plot as unusable, a land use with no stocked asset as
   missing assets; the display reads them.

**The record of round G2** (2026-12-06; branch `parcel-g2` from `2a8b56370`; fresh runs).

| Bar | Result |
| --- | --- |
| G2-1, a painted town grows | Met. `a_painted_town_grows_on_parcels_of_every_land_use` (`GrowthScenario::painted_town`: the starter town's roads, border and frozen stock, painted with the paint tool's brush for houses, row houses' land, shops and industry, no cell painted), eight days: 49 buildings, every one on a built parcel (residential low 34, residential medium 3, commercial low 3, industrial low 9); one row house and seven factories on joined plots (two row houses and two factories on single parcels of blocks cut by industry's profile or holding them alone); no two built parcels share area; every building's entrance on its own road and side, a side with a sidewalk, with walking lanes; 44 households, 78 residents, 62 employed, 79 jobs, homes occupied and workplaces staffed. The book's cache equals cutting from nothing and both kernel checks are clean every sixth hour in the test and inside every book update (test builds); the books' fingerprints hold after every planning pass (test builds). |
| G2-2, determinism | Met. `a_painted_town_grows_the_same_way_twice`: 192 hourly hashes (buildings with land, asset, generation, seed, pose, attachment, households and workers; the queue; the built parcels; the city's counts) equal in two runs, and equal with `RAYON_NUM_THREADS=1` and `8` (two processes, the files compared). The engine's determinism and save tests pass in the debug suite. |
| G2-3, cells unchanged | Met for nothing painted: round G1a's land record on the branch point and on the branch, all 27 lines equal, the first save byte-equal, the branch point's save loaded and continued to the same bytes (`b428f387366d8534`). With both: `cells_and_paint_on_the_same_land_keep_their_buildings_apart` (the starter town's cells with its west street painted again for houses, six days): 64 cell buildings and 12 parcel buildings, no pad of one overlapping a pad of the other. Not covered: that the cell half grows as it would alone (the two systems share one demand, so a parcel building takes demand a lot would have had; not equal by design), and cell lots cut over a parcel building's yard (risk 6). |
| G2-4, previews | Met. `a_queued_spawn_reads_its_land_again_after_a_neighbour_builds`, `..._after_a_road_edit`, `..._after_a_repaint` (the painted grid town of round G1b): every candidate executed in turn reads its land just before; a land that is gone is refused `ParcelUnavailable`, a placement's built parcel is the plot read then, never the scan's; the same candidates again find their lands gone; a street through the house block leaves its candidates gone; a house parcel painted for shops or kept empty is not built with a house. |
| G2-5, cost | Met with nothing painted; with paint reported (below). By counters (`the_scan_reads_painted_blocks_only_and_cuts_nothing`): the scan cuts no block and reads each zoned free parcel of the painted blocks once; with nothing painted it offers and reads nothing. No allocation per parcel or per asset tried in the scan's own loops: checked by reading (the buffers named above); the shared placement checks allocate as on a lot. Timed in release on the P-cores, eight workers: the economy contract's bench C B B C with nothing painted, every row level and the records equal; the zone slot's scan on the benchmark city painted with houses, 8.7 ms warm for 4,891 free parcels against 1.6 ms for the cell scan's 1,647 free lots. |
| G2-6, the save guard | Met. `a_city_with_buildings_on_painted_land_is_not_saved`: the painted town before any growth saves (its paint not saved, round T1); after three days its save is refused with the guard's reason, no file is made, and a file already at the path keeps its bytes. |
| G2-7, the zoning lookups | Met: the table above, each with its test; site 17 lays nothing and asserts nothing. |
| G2-8, scope | Beyond the row's files: the book's reads (`book.rs`, `book/free.rs`), `BuildingSiteEnvironment` (`placement/feasibility.rs`, with the prune of free land's solves) and a `parcels: None` line where 30 fixtures and editor paths build one, `placement/lot_verdicts.rs` and `game_cli/query.rs` (the lot query), `allocator/entrance.rs` (site 1), `allocator/lifecycle.rs` (the book passed through `execute_single_demand_spawn_action`), the demand's planning, permit and supply signatures (`system.rs`, `execution.rs`, `execution/level_change.rs`, `supply.rs` and its files), `nodes/sim/core/state.rs` (the book given to the slots), `nodes/sim/save_load.rs` and `simulation_node/world_api.rs` (the guard), `godot/scripts/core/input_manager.gd` (the guard's message in the save browser's refusal line, the path a refused load uses), the two vegetation functions, `nodes/sim/core/scenario.rs` (the painted town, test only). No save schema, table, column or version; nothing under `nodes/sim/render/`, the drawing API, `parcels/blocks*` or the paint; no `unsafe`, no dependency. |
| G2-9, the gate | Clippy's warnings are the branch point's set; no `missing_docs` and the same `rustdoc` warnings; `cargo test --lib` in debug: 3,962 passed, 0 failed, 317 ignored (5 min 36 s wall); the parcel module 233 passed, 23 ignored in 5.8 s; this round's 12 tests in 6.9 s. |

*G2-5, timed* (2026-12-06, release, `taskset -c 0,2,4,6,8,10,12,14`, `RAYON_NUM_THREADS=8`,
`METRUM_DEBUG=0`, each run under the exclusive timing lock and under five minutes; control: the
branch point `2a8b56370`; branch: `e11c27dbd`).

The economy contract's bench (`economy_tick_benchmark -- /10k`, the 10k populated city, nothing
painted), in the order control, branch, branch, control (Criterion's estimate of the mean):

| Row | C1 | B1 | B2 | C2 |
| --- | --- | --- | --- | --- |
| `operational_hour`, ms (the hour's fixed slots and its four planning slots with their setups) | 2.117 | 2.232 | 2.079 | 2.178 |
| `daily_settlement`, us | 1.144 | 1.153 | 1.058 | 1.137 |

The control's spread is 0.061 ms an hour; the branch's runs lie within it of the control's (B1
0.054 ms over C2, B2 below C1), the means 2.156 against 2.147 ms. The day-15 records are equal in
all four runs. The contract's 40 ms an hour and 10 ms a day are met.

The zone slot's scan (`collect_demand_spawn_candidates_from_assets`, the setup's spawn-site
part) on the 30,000-resident benchmark city, every one of its 630 blocks filled with houses
(4,891 free parcels left beside its cell buildings, which are taken land; 2,899 house candidates
offered), `parcel_scan_record_on_the_benchmark_city`, 15 samples a row in the order a game meets
them, medians (least, greatest), ms:

| Zone slot | Cell scan alone | Book with no paint | Painted, first scan | Painted, warm |
| --- | --- | --- | --- | --- |
| Residential | 0.105 (0.082, 0.343) | 0.087 (0.079, 0.140) | 47.32 | 8.66 (7.82, 11.12) |
| Commercial (1,647 free lots) | 1.556 (1.487, 2.031) | 1.605 (1.504, 4.254) | 1.64 | 1.68 (1.53, 4.52) |
| Industrial | 0.115 (0.099, 0.534) | 0.100 (0.086, 0.114) | 0.17 | 0.119 (0.100, 0.150) |

With paint the residential setup pays 8.6 ms more on eight workers, about 1.8 us a free parcel
against the cell scan's 0.9 us a free lot (commercial, same city): each parcel places its two
distinct needs and attaches them before the cached solves, which a lot does not. The first scan
after the city was painted solves every pose (47 ms, once). A first run interleaving the books
showed that a scan of another book prunes the painted book's cached solves, so every painted
sample was cold (43.9 ms); the record above runs them as a game does. No F-level session was run
(the orchestrator's).

**Decided for review.**

1. A joined plot's candidate names its first parcel's free key, and the plot is found again from
   the land and the asset's need. Other options: index joined plot keys in the book (a write
   from the scan, which the pass must not make), or carry the block's key in the queued action
   (a field the saved queue does not hold).
2. A single parcel's candidate stands over a joined plot's on the same land; joined plots are
   asked only for an asset whose need fits no single free parcel of its land use in the block,
   once per distinct need, keyed by the block's key (`PlotRequest::for_rect`).
3. Growth beside standing buildings (`ZONE-20` rule G) is not applied to parcel candidates
   (`beside_order` 1 for all); their order along an edge is their place on it.
4. The save guard also refuses queued, planned and optional spawns on free land (their write
   failed already), so a painted city in which growth has planned on paint cannot be saved
   until those spawns are built or refused. Other option: leave them out of the save (a change
   of the save's writer, S1's).
5. A parcel building's yard lays no hedge and plants nothing until T3, rather than hedges on the
   rows its cell lot would give.
6. Free land's kept doors are dropped whenever the book's free parcels change anywhere; the
   lots' kept doors are not touched.
7. A key that comes after the epoch's preparation has no owner until the next one: its project
   is refused that hour, as a lot that went.
8. The test fixture paints with the brush 35 m off each street's centreline, since a brush
   pressed on a road paints nothing (the brush's rule, round T1); the cell town's strokes run on
   the centreline.

**What the user would notice.** In a debug or release build of the branch, land painted with the
paint tool now grows buildings of its land use, by demand, beside the cells; row houses and
factories take joined plots where no parcel holds them. A city with such a building, or with
growth about to build on paint, cannot be saved: the save browser shows why. Painted buildings
get no hedges or yard planting yet, and growth beside standing buildings does not lead on painted
land. Nothing changes in a city where nothing is painted.

**Left to later rounds.** The lifecycle round (G3): grace after a repaint, level changes on a
built parcel (the level-change path passes no book), the redevelopment reroll, the missing-asset
path, freight gates and walls that meet a road on parcels, corner parcels, the agent tools'
exact plot. The save round (S1): saving built parcels, paint and free keys in the queue, plan and
setup; removing this round's guard; owners and kept doors made at load. The yard round (T3): a
parcel building's hedges and planting. Cell paint and lots avoiding a parcel building's yard
(risk 6) stays open: only pads are kept apart.

### 19.22 As built: round S1

**Round S1 (`PARCEL-08`, `PARCEL-09` part 2, 2026-12-06, branch `parcel-s1`, for review).** The
paint, the built parcels and every land id are saved: a game with buildings on painted land saves
and loads, and the loaded game continues as the running one. Save format 135, one step from 134;
older saves are refused with the existing message, with no migration. The temporary save guard of
round G2 is gone.

| Thing | Where |
| --- | --- |
| The five tables (19.6 as built), their writer and reader with every check | `simulation/save/parcels.rs`, `save/schema.rs` (`SAVE_VERSION` 135) |
| Land ids and seeds written as bits (`bits_to_db`, `bits_from_db`) | `save/mod.rs`; `save/world.rs` (buildings, queue, plan) |
| Site 15 answered: a building on a built parcel claims no zoning lot; a free key on a building is refused | `save/world.rs` `repaint_building_occupancy` |
| The book at a load: `ParcelBook::restore_saved`, `ParcelBook::cut_loaded`; `BuiltParcels::release_counts`, `BuiltParcels::loaded`; `FreeParcels::after_load` | `parcels/book.rs`, `book/built.rs`, `book/free.rs` |
| The raster's bytes for the writer (`PaintRaster::chunk_bytes`, read only) | `parcels/paint/raster.rs` |
| Supply's owner slots saved and put back, the warm preparation's hold | `economy/demand/supply/parcel_owners.rs` (`SavedParcelOwners`, `restore`, `hold`), `supply.rs`, `system.rs` |
| The load's order and the guard's removal | `save/mod.rs` `load_from_sqlite`, `nodes/sim/save_load.rs`; `simulation_node/world_api.rs` and `godot/scripts/core/input_manager.gd` back to before round G2 |
| Tests | `save/parcels/tests.rs`, `nodes/sim/core/scenario/parcel_save_cases.rs`, the owners' test in `parcel_owners.rs`, the raster's in `raster.rs` |

**The save.** `save_game_at` refuses (writes nothing) while a road commit's job holds the book or
the allocator still holds a removal's built parcel to release; `save_game_settled` adopts both
first, as the game's save does. A paint gesture in progress is no state: its preview is not in the
raster until it commits, so the save holds the paint before the gesture, the gesture goes on after
the save and commits as it would have. Every table is written by ascending key, so one state saves
one set of bytes. The writer's bound: `O(C + n v + R + S)` for the `C` held chunks (32 KiB each),
the `n` built parcels of `v` vertices, the `R` blocks with releases and the `S` held owner slots;
nothing in it grows with the city's buildings, roads or agents.

**The load, step by step** (19.3 as built). (1) The tables are read and checked. (2) Once the
roadbed is built from the loaded graph, the store is made from nothing. (3) The built parcels are
checked against the buildings (each building on a built parcel the save holds, one building a
parcel, no building on a free key; a parcel no building stands on dropped) and put back under
their ids, each in a block of the store and overlapping none before it; the counter and the
release counts as saved. (4) Each building on a built parcel takes the pose its saved rectangle
makes with its asset's need (`SavedSite::pose`, then one conversion to floats, as the placement
made it), and is indexed by its built id (`parcel_buildings`), before the derived transforms,
which keep the pose; its attachment (edge, side, place) is the saved columns', and its entrances,
site and ramps are rebuilt by the load's existing paths. (5) Supply's owner slots are put back in
the loaded demand. (6) Once the live registry is in the allocator, every building's land is told
to the book (taken land; nothing is cut while no block is), then every painted block is counted
and cut once, in parallel, before the warm planning reads the free parcels. (7) The warm planning
runs with the owner slots held (no sync). Queued, planned and set-up spawns keep their free keys
and read them again at their minute, as the running game does; nothing is looked up at the load.
The paint's undo history is dropped with every edit's (`clear_world_transient_state`).

**Supply's owners and doors.** The kept doors of free land are a cache that test builds check
against a fresh derivation and that is dropped whenever the book's free parcels change: rebuilt,
not saved. The owner slots are saved: a slot is given in the order keys came and went, which the
book does not hold, and the prepared rows are sorted by owner, so a fresh numbering could order
two equal suppliers otherwise. The slots' revision and change log are not saved: the first
preparation after a load makes the rows whole. Without the `blocks` the running table compares
against, a put-back table's first sync lets go every slot whose key and land use the book no
longer holds, which is what the running table's next sync does (tested: the same slots after
paint erased and painted between the save and the sync). The load's warm preparation does not
sync: the running game syncs at its next planning preparation, not at the save, and a sync at the
load's moment as well could give a key that came and went between the two a slot the running game
never gave. A record: with the slots not restored, both test towns still ran 24 hours alike; the
fixtures show no case where the numbering changed an outcome, so the slots are saved for exactness,
not because a difference was seen.

**What a load refuses** (bar S1-4; none panics, each tested): a paint chunk of the wrong length,
with a value above 11, painting outside the world, holding no paint, or off the world; a built
parcel's polygon of fewer than three vertices, not counter-clockwise or off the world, its land
use unknown, its rectangle out of the bounds its pose's integer steps need, its id at or above the
counter; a release count of zero; a supply slot at or above the count, a key without the free bit
or held twice, a count out of range; a building on a built parcel the save does not hold or on a
free key, two buildings on one built parcel; a built parcel in no block of the loaded roads or
overlapping one put back before it; a building on a built parcel with no rectangle, or whose asset
no longer gives the lot it was placed with (**replaced in round G3**: such a building loads broken
and the day's cleanup clears it, [19.24](#1924-as-built-round-g3)). 19.3 planned a quarantine for the built parcels:
today's quarantine of zoning lots removes the building before the parking is loaded, and the
parking's places of that building then fail its source check, so such a load is refused anyway,
naming the parking; a refusal with its own reason is the honest outcome (decided for review).

**Where the documents were wrong or silent, and what was built instead.**

1. *19.6's four tables* missed the placing rectangle (round G1b kept it for this round, 18.1
   step 5) and supply's owner slots of free land (round G2 said "unsaved"); both are saved, in
   `parcel_built.site` and `parcel_supply_owners` with the count in `parcel_state`.
2. *The applicant seed* (19.6 named the land columns only): a parcel building's seed is the free
   key it was placed from, top bit set, which the checked writer refused; written as bits too.
3. *19.3's quarantine*: a refusal, above.
4. *19.21's "unsaved, the first preparation makes the rows whole"* for the owners: the slots are
   saved (above); the rows are still made whole.
5. *19.3 silent on the order*: taken land is told before the cut, so each painted block is cut
   once at a load; a telling with no painted block under it cuts nothing (`set_taken_land` no
   longer calls the cut with no block).
6. *`SavedSite`'s note* (`parcels/place.rs`: "an asset whose lot changed is cleared at load,
   `BUILD-08`"): for a building on a parcel the load refuses instead (decided for review); the
   lifecycle round's missing-asset path (G3) decides what replaces the refusal.
7. *The save's byte check right after a road commit or a building's removal* finds one column
   that differs between a running game's save and its loaded game's, with or without paint:
   `scheduler_state.freight_route_validity` (0 running, 2 loaded; a saved 0 restores nothing and
   the loaded cache's default revisions then match). Not of this round; the starter town without
   paint shows it after a road commit; recorded as a finding, the saves at the end of the run
   compare equal.

**The record of round S1** (2026-12-06; branch `parcel-s1` from `2f5f3880f`; fresh runs).

| Bar | Result |
| --- | --- |
| S1-1, a game saved continues as the running one | Met. `a_painted_town_saved_at_any_moment_continues_as_the_running_game`: round G2's painted town, grown a day, then saved at four moments, each loaded into a fresh starter town and run on four hours beside the game that never stopped, the same city hour by hour (round G2's hour hash: every building's land, asset, generation, seed, pose, attachment, households and workers; the queue; the built parcels; the city's counts) and the same book (the paint's hash, the built parcels with their rectangles, the release counts and the counter, every painted block's free parcels with their keys and land uses, supply's owner slots), the save bytes equal at the end: (1) with a spawn on free land waiting in the queue (44 buildings, all on built parcels, 99 owner slots of which 47 held); (2) right after a street through the shops' block; (3) right after a block filled with houses; (4) right after a building on a parcel was bulldozed (a release counted). `a_town_of_cells_and_paint_saved_continues_as_the_running_game`: round G2's town of cells and paint, grown three days (76 buildings, 12 of them on built parcels), six hours alike. Right after the save, each loaded game's poses of its buildings on parcels equal the running game's bit for bit, every land id and seed is equal, and the book is equal. |
| S1-2, the same state gives the same bytes | Met. Two saves of one state are byte-equal and a save, a load and a save again are byte-equal: at every moment above but (2) and (4), whose one differing column is the freight finding (item 7 above), not of this round; the existing comparisons (`save_cases`, the save continuations of `balance_cases`, `census_cases`) pass in the debug suite. |
| S1-3, round trip by hand cases | Met. `paint_round_trips_at_the_worlds_edge_and_an_emptied_chunk_is_not_saved` (a world whose last chunks are part chunks: texels at its last corner and at chunk borders, every code, a chunk painted and emptied again, which is not saved); `built_parcels_releases_counter_and_slots_round_trip` (on round W2's grid town: built id 0 with its rectangle, a released one's block count, the counter, a block key and a free key of every bit set below the top (`u64::MAX`), written, read and put back into a book made from the same roads, equal); the pose bit for bit on the painted town (S1-1); joined plots are among the saved built parcels there (row houses and factories, round G2). |
| S1-4, bad input refused | Met as refusals (above; `bad_parcel_rows_are_refused`, `a_damaged_parcel_save_is_refused_or_quarantined`: 12 damaged saves of the grown painted town and 9 bad rows by hand, each refused with its reason; a save with a built parcel no building stands on loads without it). No case quarantines (decided for review). |
| S1-5, cells unchanged | Met. Round G1a's land record (`land_record`, test profile, debug assertions on) on the branch point and on the branch: all 26 hourly lines equal but the save hash; the first save, the running game's and the resumed game's: every one of the 84 old tables' rows equal, only `save_meta` differs, the new tables empty and `parcel_state` `(1, 0, 0)`; on the branch the resumed game saves the running game's bytes (`6983a1266e0f5b6f`). Every existing save test passes with two changed expectations: the format pinned at 135 (`footpath_widths_round_trip_in_the_current_format`), and round T1's test that a load drops the paint now asserts it keeps it (`a_stale_gesture_is_refused_and_a_load_keeps_the_paint`). An older save is refused with the existing message (`an_older_save_is_refused_with_its_format_named`). |
| S1-6, the order of building | Met: `parcel_built` by id, the counter from 0, never reused; from the loaded game alone the standing buildings' built ids sorted ascending are the order in which they first stood in the running game (S1-1's test). |
| S1-7, cost | A record (below), on the branch only: no control binary was built for the unpainted city, so its comparison is by parts. The parcel writer's bound is `O(C + n v + R + S)` (the paint, the built parcels, the blocks with releases, the owner slots). |
| S1-8, scope | Beyond the row's files: `economy/demand/supply/parcel_owners.rs`, `supply.rs`, `system.rs` and `demand.rs` (the slots saved and put back, the hold); `parcels/book.rs`, `book/built.rs`, `book/free.rs` (the load's rebuild); `parcels/paint/raster.rs` (a read accessor with its test); the save tests that build a save view by hand (`save/tests.rs`, `save/tests/cell_zoning.rs`, a `parcels` field); round T1's paint test; round G2's guard test removed from `scenario/parcel_cases.rs`; the Kuopio recorder's `KUOPIO_RESAVE` mode (`core/tests/road_terrain_plan.rs`). Nothing in `simulation/zoning/`, the drawing, `parcels/blocks*`, growth's scan or the allocator; no `unsafe`, no dependency. |
| S1-9, the gate | Clippy's warnings are the branch point's set; no `missing_docs` (rustdoc's 85 warnings, none of this round's); debug `cargo test --lib`: 3,971 passed, 0 failed, 318 ignored (4 min 40 s wall; the first run, before the two expectations above were changed: 3,969 passed and those two failed); the parcel module 234 passed, 23 ignored in 5.7 s; this round's tests 10 in 4.3 s. |

*S1-7: the benchmark city's save and load* (`parcel_save_record_on_the_benchmark_city`;
`PopulatedCity::build(30_000)`, 10,462 buildings, its book made from its roads as a load makes
it; release, eight workers on the performance cores, under the exclusive timing lock, five
samples a row, medians; one run; the binary of `5e7dc6a6f` less a test's `mut`):

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 PARCEL_SAVE_SAMPLES=5 \
  $TEST_BINARY --exact --ignored --nocapture \
  simulation::save::parcels::tests::parcel_save_record_on_the_benchmark_city
```

| | Unpainted | Every block painted with houses (630 blocks, 113 chunks) |
| --- | --- | --- |
| Save, whole (ms) | 523.0 | 458.6 |
| Of it, the parcel writer (ms) | 0.011 | 0.545 |
| File (bytes) | 84,115,456 | 87,879,680 |
| Of it, the parcel tables' payload (bytes) | 0 | 3,702,784 (4.2 %) |
| Load, whole (ms, three samples) | 2,142 | 2,233 |
| Of it: the tables read and checked (ms) | 0.40 | 82.35 |
| the store from nothing | 11.24 | 11.82 |
| the built parcels put back | 0.001 | 0.001 |
| every building's land told | 3.60 | 3.54 |
| the painted blocks cut | 0.00 | 26.27 |

The save's time is the disk's (its `fsync`s): the two runs' difference is noise, not the paint.
The paint's reading costs 0.73 ms a chunk, every texel of a chunk read and each painted one
written through `PaintRaster::set` (the paint module offers no bulk writer, which this round was
not to add); a fully painted 18 km world (1,296 chunks) would take about 0.9 s at a load. The
store from nothing and the telling of every building were already a load's (round W1 made the
store in `apply_loaded_simulation`, round G1b told the land at the first adoption); this round
moved them into the load's own order. No built parcel stands in the benchmark city (none grows in
the run); the painted town's 49 are a few kilobytes.

**Decided for review.**

1. A bad built parcel (in no block, overlapping another, without its rectangle, its asset no
   longer giving its lot) refuses the load with its reason rather than being quarantined; today's
   quarantine of zoning lots would fail the load at the parking check anyway. A load on a world
   where a pack was removed is then refused while a building on a parcel uses its asset; the
   lifecycle round's missing-asset path (G3) may replace the refusal (it does:
   [19.24](#1924-as-built-round-g3)). Other options: save the
   need's size in the rectangle so the pose needs no asset (a building kept broken), or quarantine
   with the parking's places of the removed building retired too.
2. A built parcel no building stands on is dropped at a load (logged), not refused.
3. Supply's owner slots are saved, with the count, and the load's warm preparation holds their
   sync. Other option: number them afresh at a load (the fixtures ran alike for 24 hours without
   them, but the rows are sorted by owner).
4. The `parcel_state` row is written in every save, so a city with no paint saves one more row
   than format 134 beside the empty tables.
5. `save_game_at` refuses while the book is in a road commit's job or a removal's built parcel
   waits to be released, rather than adopting (it holds the core by reference); every game path
   saves through `save_game_settled`, which adopts.
6. The Kuopio reference save is re-saved, not replayed: the replay no longer gives the pinned city.

**What the user would notice.** On this branch a city painted with the paint tool, with buildings
grown on its parcels, saves and loads with its paint, its parcels and its buildings as they were;
the save browser no longer refuses such a city. Saves of format 134 and older are refused with the
existing message, and saves made on this branch are refused by builds of other branches (format
135). A save whose parcel data are damaged, or whose parcel buildings' assets were removed or
changed size, is refused with a reason.

**Left to later rounds.** The freight finding (item 7 of the list above) is not of this round. The
lifecycle round (G3): the missing-asset path for buildings on parcels. A control timing of the
unpainted city's save and load against the branch point was not run.

### 19.23 As built: round T3

**Round T3 (`PARCEL-11`, 2026-12-06, branch `parcel-t3`, for review).** The yard of a building on
a parcel, open planting on painted land and the first planting of parks (18.4). Nothing is
saved that was not saved before: no table, column or format change.

| Thing | Where |
| --- | --- |
| The rule: `in_stand(x, z) && !painted(x, z)` | `nodes/simulation_node/vegetation_api.rs` `generated_candidate`; the read `VegetationWorld::painted` (`vegetation_api/world.rs`) and `painted_at` (`vegetation_api/painted_land.rs`) |
| The snapshot's paint | `PaintRaster::window` (`parcels/paint/raster.rs`, a read accessor with its test), copied by `VegetationPatchInputs::take` |
| The invalidation | `bump_painted_patches` (`painted_land.rs`), called by `SimCore::tell_book_of_paint` (`nodes/sim/paint.rs`: a commit, undo, redo) and the bridge's debug fill (`parcel_draw_api.rs`) |
| The book's rule of access | edits adopt first (`prepare_edit`), the synchronous queries adopt, `take` and `publish_yards` adopt where their thread may wait and otherwise refuse or wait (`paint_readable`), the pick preview answers busy |
| Site 17 | `vegetation_api/placement.rs` `publish_yards`, `replan_street_sides` (a built parcel's building by its handle, `parcel_buildings`) |
| A refused site's reason | `LotVerdict::lot_refusal` (`allocator/placement/lot_verdicts.rs`), `query lots` rows' `lot_verdict` and the summary's `refused_lots` (`nodes/sim/game_cli/query.rs`) |
| Tests | `vegetation_api/painted_land/tests.rs` (the rule, the invalidation), `painted_land/yard_tests.rs` (the yards), `placement/lot_verdicts/tests.rs`; the records in `vegetation_api/paint_record.rs` |

**The rule as built.** Where the paint of the texel that holds a candidate is not none, the
candidate is decided at the open rate; elsewhere as before. The texel is the one whose half-open
2 m square holds the candidate's exact position: an `f32` times 1000 is exact in `f64`, so the
floor of it is the point's own millimetre. The paint is read only inside a stand, so a candidate
costs at most one raster read (the chunk map's `O(log C)`, no allocation), and a world with no
paint holds no chunk to search. Every candidate is still a hash of its cell and the saved seed;
only the rate it is held against changes. Keep empty, park and every land use read alike; a
painted block's land in no parcel, a parcel's yard beyond its building's rectangle and a park all
take the open planting by this rule and nothing else: no park region, no parcel test, no state.

**Invalidation.** A paint commit, its undo and its redo bump the vegetation revision of every
patch whose square holds a texel whose paint came (none to a value) or went (a value to none):
the patch keys of the texel square's least corner and its last `f32` inside, which bound every
candidate's, sorted and deduplicated, `O(c log c)` for `c` changes. A land use painted over
another moves no plant and bumps nothing (the design said "the changed texels"; this is the same
set less the texels whose answer cannot change). A crown coverage reads the revisions of its nine
patches, so it follows. A load starts the vegetation over (the renderer's reset), so it bumps
nothing.

**The book's rule of access.** The generator reads the paint, which a road commit's job holds
until the next tick frame adopts it (at most one tick, paused or not). Every vegetation edit
(`remove_at`, the brush, a point add, a hedge line) and the synchronous queries adopt first. A
patch snapshot and the yards' publication adopt the book where their thread may wait for the job
(`paint_readable`: outside the extension's pools); on a pool worker, which must never wait for a
job (`pure_job`), the snapshot is refused (the renderer asks again, as on a busy core) and the
yards stay queued, in their order, for the next publication. So what a yard plants never depends
on when a job ends. The pick preview answers busy. The core's own read answers "none" while a job
holds the paint; only a read-only preview (the bulldoze hover) can meet it. A first version
refused every snapshot and deferred every yard while a job held the book; four existing tests
that commit a road and then publish yards or take a snapshot at once failed with it, so the
adoption where waiting is allowed was built instead.

**The yard of a building on a parcel.** `queue_yard` already queued it (its land is a built
parcel's id); `publish_yards` now lays it as a lot's: the asset's hedge rows planned on the
rectangle's edges (the lot `width_cells x depth_cells` centred on the pose, which is the need's
rectangle until `PARCEL-12`), its street sides found against the roads from the pose
(`replan_street_sides`, the building found by its handle), its planting areas mapped through the
pose. On a lot, a hedge between two neighbours across a curve moves onto the line between them,
which both lots know before either is built; a built parcel's neighbour stands on a rectangle of
its own, placed before or after, so no line is shared in advance: a yard laid beside a standing
one lays no module where that one's hedge runs within `YARD_SHARE_M` (2.5 m) across its row, the
rule that gives two lots on a straight street one hedge. The yard tables' key is the built land id
and generation, as round G1a left it; a removal takes the yard's saved edits, and the generated
plants over its lot, the open planting of its painted parcel, return by the clearance test of
every fetch.

**Section 17's rows** (18.7). Walls that meet a road are refused on a parcel by the shared support
solve (`WallsOnRoad`, round G1b). Hedges where a parcel meets a cross street are inset as a corner
lot's (`yard_street_edges` reads the pose). Corner assets are refused on parcels (round G1b), so a
corner parcel takes an ordinary asset facing the first frontage run that holds it; a corner
house's side hedge on the cross street is inset, and no asset turns to face the corner. The pad
lies within the need's rectangle for every kind, flat and on its slopes (tested below). A refused
site's reason: each `query lots` row carries its lot's verdict, `ok` when a candidate stands, else
the refusal of its first candidate in selection order (18.3: why a free parcel stays empty);
the summary counts the refused lots. The paint tool's hover showing it is the drawing's (11f).

**The visual choices** (the user's, from pictures, round 11e). Each is the option section 18
names first and lives in one place:

| Choice | Built | Where | Pictures the user needs |
| --- | --- | --- | --- |
| Tree density on painted land | The generator's open rate (canopy 0.06, understory 0.05, rocks 0.01 everywhere) | `simulation/vegetation.rs` `canopy_accept`, `understory_accept` (the rates `CANOPY_OPEN_ACCEPT`, `UNDERSTORY_OPEN_ACCEPT`); a town rate would be one constant and one branch on `painted` in `generated_candidate` | A painted house block that was forest, at 50, 300 and 900 m, built and unbuilt, against a town rate |
| Hedges | Along the building's own rectangle, as a lot's | `allocator/yard.rs` `yard_hedge_rows` (the lot `YardLot` from `width_cells`, `depth_cells`); hedges on the parcel's lines would plan rows from the built parcel's polygon there | A street of houses on parcels wider than their sites, hedges on the rectangle against on the parcel lines |
| Painted land with no building | Open from the moment it is painted | the rule's one line in `generated_candidate`; keeping stands until built would test the free parcels there | A forest block painted, before and after its first building |
| A small building on a large parcel | At the first place, as placed today | `parcels/place.rs` `place_site` (unchanged here) | A kiosk on a shop parcel; a 20 m house on a 35 m parcel |

**Where the documents were wrong or silent, and what was built instead.**

1. *"A paint commit bumps the patches its changed texels touch"* (18.4): the texels whose paint
   came or went, a subset; a land use over another changes no plant.
2. *"A patch snapshot copies or shares the raster chunks"* (18.4): copies (`PaintRaster::window`).
   Sharing would put the raster's chunks behind shared pointers, a change of the paint module
   that this round was not to make; the copy costs 3.3 us a 64 m patch (record below).
3. *A load bumps the patches* (the brief): a load starts the vegetation over in the renderer
   (`VegetationResidency::reset`, the land covers cleared), so nothing is bumped.
4. *Silent: the generator while a road commit's job holds the paint.* The book's rule of access
   above.
5. *"Two neighbours share a side as two lots do"* (the brief): a lot's shared line across a
   curve is known before either neighbour is built; a parcel's is not, so the later yard skips
   what the earlier one's hedge covers within `YARD_SHARE_M` (above). A row's end joins a hedge
   within 1.25 m and runs on by half its width, so a yard's hedge may stand up to 1.75 m beyond
   its rectangle at a joint, as a lot's does.
6. *18.3: the reason "read from the feasibility cache"*: `query lots` solves each candidate afresh
   as it did; the lot's verdict is its first candidate's refusal among those rows.
7. *The scope named `allocator/site/derive.rs`*: nothing changed there; the pad is derived from
   the rectangle as on a lot, and the test holds it inside the need's rectangle on every kind.
8. *A finding, not of this round*: the save keeps a hedge module's zero yaw without its sign
   (`-0.0` loads as `0.0`, the same turn), on lots and parcels alike; a comparison of yards
   across a load compares values, not bits.

**The record of round T3** (2026-12-06; branch `parcel-t3` from `55d8d9f0c`; fresh runs).

| Bar | Result |
| --- | --- |
| T3-1, unpainted land untouched | Met. The window of the benchmark city (below): the products' hash `5438555d3c68abb8` (7,264 plants) on the control and the branch, unpainted, in all eight runs. A cell town's yards (`cell_town_yards_record`: the starter town with every house authoring a hedge and a planting area, four days on its cell lots): 66 buildings, 98 yard records, 5,596 plants, hash `821ffb8f8c2e6de1` on both. Every existing vegetation and yard test passes unchanged, the product golden and the yard planting's pinned fingerprint among them; one expectation changed: round G2's site 17 test, which pinned the stopgap this round replaces (a building on a parcel now has its yard exactly when its asset authors one). |
| T3-2, the rule by coordinates | Met. `a_painted_stand_takes_the_open_rate_cell_by_cell`: every candidate of both layers in a 512 m square, its west half painted, is accepted exactly when its cell's hash is at most the stand rate (stand, unpainted), the open rate (painted, or no stand) or the rock rate; the painted stand's canopy and understory accept at the open rate's share. `erasing_brings_the_stand_back_and_every_paint_opens_it_alike`: keep empty, park and a second land use give the land use's products bit for bit; erased, the stand comes back bit for bit and the raster holds no chunk; four quarters from snapshots taken and built in two orders equal the live patches and coverages; a second world painted alike gives the same products. |
| T3-3, yards on parcels | Met. `every_kind_lays_its_yard_on_a_parcel_flat_and_on_its_slopes`: the 13 kinds of the frozen pack and a house with a planting area, each flat, on its steepest grade along the street and on its steepest across, rising and falling (section 18.3's table): a yard exactly where the asset authors one (the level-2 houses' hedges, the planted house's areas), every plant standing, inside its rectangle (a hedge up to a joint's reach beyond, within 3 m of its lines), a planted plant inside its area, none on a road; the pad inside the need's rectangle. `neighbours_on_parcels_share_a_side_and_keep_off_each_other`: a painted grid town's house block filled with level-2 and planted houses side by side, with a row house, a pharmacy, a factory and a house on the large land (at least ten placed), none of a yard on another building's lot or a road, no side hedged twice, hedged neighbours within the share distance found. `a_removal_takes_the_yard_and_the_open_planting_comes_back`: the yard's records and plants go; every generated candidate over the lot equals the town where it never stood. `a_save_and_a_load_give_the_same_yards_and_continue_alike`: equal yards and edited cells at the load, and frame by frame for 600 frames with a house placed and one bulldozed in both. The hour hash of rounds G2 and S1 holds the yards; the painted town grows no house that authors a yard, so that part of S1's comparison is carried by this test. |
| T3-4, uploads and builds follow the edit | Met. `a_paint_edit_bumps_the_patches_its_texels_touch_and_no_other`: a brush commit, its undo and its redo bump exactly the patches whose squares hold a texel whose paint came or went (computed independently from the two rasters), every other 64 m square's scatter unchanged; shops painted over the houses bump nothing; 30 idle frames move no revision; the same texels and patches in a town twice as long. `a_placement_bumps_the_patches_its_site_touches`: a placement bumps only patches its lot touches, changes terrain payloads only near its site and no world-wide revision; the same counts in a street twice as long. |
| T3-5, cost | Met for unpainted (below; the coverage row at the edge of the control's spread); painted reported. No allocation per candidate: checked by reading (`painted_at` computes a texel and asks the chunk map, `PaintRaster::get`; nothing is allocated, as in the scatter's per-cell body). |
| T3-6, no assertion left | Met. Site 17's two calls take every land kind (`LandKind::Zoning`, `Built`, and none for `None` and `Free`, which hold no building). `a_painted_town_grows_with_yards`: round G2's painted town with every house authoring a hedge and a planting area, four days in the debug suite: at least ten yards laid, each checked as above, nothing tripped. |
| T3-7, scope | Beyond the row's files: `nodes/sim/paint.rs` (one call in `tell_book_of_paint`) and the bridge's debug fill (`parcel_draw_api.rs`, one line), which are the invalidation's two entries; `parcels/paint/raster.rs` (the read accessor `window`, with its test); `placement/parcel_slot/growth_tests.rs` (G2's stopgap expectation); `nodes/sim/core/scenario/parcel_cases.rs` (the yards in the hour hash); `docs/agent_tools.md` (the query's new fields); `docs/terrain.md` (the snapshot's paint). No save schema, table, column or version; nothing in `simulation/zoning/`, growth, `parcels/blocks*` or the drawing; no GDScript; no `unsafe`, no dependency. |
| T3-8, the gate | Clippy's warnings are the branch point's set; `cargo doc`: no `missing_docs`, the same 86 warnings; debug `cargo test --lib`: 3,983 passed, 0 failed, 320 ignored (338 s wall); the parcel module 235 passed, 23 ignored in 5.5 s; this round's vegetation tests 9 in 2.7 s. No Godot test or still was run: no script and no render-side code changed; the patches reach the renderer through the existing revisions (above). |

*T3-5, timed* (2026-12-06, release, `taskset -c 0,2,4,6,8,10,12,14`, `RAYON_NUM_THREADS=8`,
`METRUM_DEBUG=0`, each run under the exclusive timing lock and under five minutes; control: the
branch point `55d8d9f0c` with the record's file added; branch: `a082cfe36`). The record
(`vegetation_patch_record_on_the_benchmark_city`): the 30,000-resident benchmark city, 256
patches of 64 m around its buildings' centre, each snapshotted as the background jobs take it and
its scatter (both layers) and crown coverage built sequentially from the snapshot; five samples a
run after one warm pass, medians per patch; then every one of the city's 630 blocks painted with
houses (113 chunks) and the same again.

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 VEG_RECORD_SAMPLES=5 \
  $TEST_BINARY --exact --ignored --nocapture \
  nodes::simulation_node::vegetation_api::paint_record::vegetation_patch_record_on_the_benchmark_city
```

| Per patch, ms | C1 | B1 | B2 | C2 |
| --- | --- | --- | --- | --- |
| Unpainted: snapshot | 0.0381 | 0.0378 | 0.0378 | 0.0381 |
| Unpainted: scatter | 0.8094 | 0.8078 | 0.8094 | 0.8101 |
| Unpainted: crown coverage | 0.2640 | 0.2654 | 0.2653 | 0.2647 |
| Painted: snapshot | 0.0383 | 0.0414 | 0.0414 | 0.0380 |
| Painted: scatter | 0.8085 | 0.2477 | 0.2482 | 0.8103 |
| Painted: crown coverage | 0.2638 | 0.0916 | 0.0922 | 0.2637 |

Unpainted, the control's spread is 0.0000 ms (snapshot), 0.0007 (scatter) and 0.0007 (coverage);
no branch run lies beyond it, the coverage's B1 exactly at its edge (the branch's mean 1.0 us, 0.4 %,
above the control's). Painted, the control's products do not change (the rule is absent); the
branch's are the open planting, 1,128 plants against 7,264, hash `5cc1fec7b38135f5`. The
estimate of 18.4 holds: the snapshot copies the window's chunks (192 m square, one to four chunks)
for 3.3 us more a patch; the reads cost less than the plants they remove, so a painted patch's
scatter and coverage take a third of an unpainted one's. A first session, before the window's
"holds no paint" flag, had the coverage row 1.3 us over the control (0.2645 and 0.2637 against
0.2652 and 0.2658); the flag answers an unpainted window without a lookup.

**Decided for review.**

1. Only texels whose paint came or went bump their patches. Other option: every changed texel,
   as 18.4 worded it (more uploads, no plant changes).
2. While a road commit's job holds the paint: adopt where the thread may wait, else refuse the
   snapshot and keep the yards queued. Other options: always adopt (would wait on a pool worker,
   which panics by design), or keep a copy of the paint for the vegetation (state duplicated).
3. Neighbours on parcels share a side by the share distance, not by a shared line (above).
4. The four visual choices as section 18 names first (table above).
5. A lot's verdict in `query lots` is its first candidate's refusal, `noplot` included.
6. Round G2's site 17 test now asserts a yard exactly when the asset authors one; the hour hash
   of rounds G2 and S1 holds the yards (by value).
7. The snapshot copies the window's chunks rather than sharing them.

**What the user would notice.** Land painted with the paint tool, keep-empty land and parks lose
their forest: the generator's open planting stands there instead (scattered trees, bushes, the
terrain's grass), and erasing the paint brings the forest back as it was. A building on a parcel
gets its hedges and yard planting as on a cell lot, and the rest of its parcel is open land.
Nothing changes where nothing is painted. `metrum-game query lots` says why a free parcel stays
empty.

**Left to later rounds.** The pictures of the visual choices (11e) and the drawing, with the
paint tool's hover showing a refusal (11f); park paths and furniture (`PARCEL-14`); generated
surroundings (`PARCEL-13`); the lifecycle paths (G3); the published surface's query index.

### 19.24 As built: round G3

**Round G3 (`PARCEL-08`, 2026-12-07, branch `parcel-g3`, for review).** The life of a building on
a parcel: a pack changed under a saved city, a repaint under a building, level changes, the
redevelopment reroll, removal by every cause, freight gates and walls, the agent tools' exact
plot. Every path is the one a cell lot's building takes, given the parcel's answer where the lot
had one. No save schema, table, column or format change; nothing in `simulation/zoning/`.

| Thing | Where |
| --- | --- |
| A missing or changed asset at a load: the building loads broken, posed on its saved rectangle | `save/parcels.rs` (`restore`, `attach_buildings`, `need_of`) |
| The land use under a building on a parcel: `painted_land_use(book, site, need)` | `allocator/parcel_land.rs` |
| The compatibility check reads it (the grace) | `allocator/lifecycle.rs` `compatibility_expired`, its callers `nodes/sim/core/entity_days.rs` and `demand_requests.rs` |
| A level change on a built parcel keeps its need | `allocator/lifecycle.rs` `level_change_target` |
| The exact plot: `free_parcel_at(core, point)`, `place_on_free_parcel(core, asset, key)` | `nodes/sim/core/street_scene.rs` |
| The tools' `paint` and `place_parcel` operations, the `parcels` query | `nodes/sim/game_cli/stage/parcels.rs`, `game_cli/query/parcels.rs` |
| Tests | `nodes/sim/core/scenario/parcel_life_cases.rs`; the tools' in `game_cli/tests.rs` |

**1. A pack changed under a saved city** (`BUILD-08`; round S1's refusal replaced). A building on
a built parcel whose asset is gone, or no longer gives the lot it was placed with, is what it is
on a lot: the buildings' reader loads it broken (`placed_building_asset`), and the day's cleanup
clears it (`compatibility_expired` finds no asset, the removal queue removes it,
`remove_incompatible_building`, `vacate_land` puts its built parcel in the outbox, the next
adoption releases it and cuts its blocks again). Until then it stands where it stood: its pose is
its saved rectangle's with the building's own saved lot as the need (`width_cells` along the
street, `depth_cells` back, centred), the frame a cell building stands on its lot in
(`recompute_derived_transforms`) and the rectangle its yard is laid on; for every shipped asset
(frontage along Z) that is the need it was placed with. So the load needs nothing of the asset,
removes nothing, and round S1's parking trap (`PARCEL-19`: a building removed before the parking
is read) does not arise. With the pack unchanged the load is S1's, line for line: `need_of` gives
the asset's need as before.

What a load does with each kind of bad built parcel now:

| Built parcel | At a load |
| --- | --- |
| Its building's asset gone, or its lot changed | Loads broken on its rectangle; the day's cleanup clears it and releases the parcel (above) |
| Its asset changed its zone, density or tags (lot unchanged) | Loads whole; at its daily phase the paint under it no longer accepts it: today's grace, then cleared (2 below) |
| In no block of the loaded roads, overlapping one put back before it, without a rectangle | Refused, round S1's reasons. Not an asset matter and not written by the running game; the missing-asset path cannot rescue them cleanly (a broken building on a built id the book did not restore, or two buildings' land overlapping), so S1's refusal stays |
| No building stands on it | Dropped (logged), as in S1 |

**2. A repaint under a building** (section 2). The paint under a built parcel erased, kept empty,
made park or painted with another land use leaves the building and its parcel. The building's
compatibility, at its daily phase and when the removal queue checks it again, is the cell lot's
rule with the parcel's profile: the land use painted at the centre of its building rectangle
(`SavedSite::rect(need).centre()`, an exact fraction, the texel holding it, as a free parcel's land
use is read) must be a land use whose zoning profile accepts the asset (`asset_is_legal`, the test
`resolve_parcel_slot` makes). None, keep empty, park or a land use that does not accept it starts
today's three days of grace (`REZONE_GRACE_DAYS`); painting an accepting land use back ends it at
the next check; when the grace runs out the removal queue clears the building and only then is
its parcel released. No need-fits test: the parcel never moves under its building. An editing
path's maintenance (the no-build and zoning-off road edits, `maintain`) holds no book and leaves a
parcel building's grace as it stands; it still removes one whose road went. A cell lot's grace
also starts at its building's daily phase after a repaint (the cell commit runs no
maintenance), so the two systems start and end it on the same days. One raster read per parcel
building and phase, `O(log C)`; nothing for any other building.

**3. Level changes** (a level is wealth, not density). Today's path is land-blind: the target
takes the same lot and zone, the standing placement (`standing_placement`, the building's own
pose) is solved again, the building keeps its land, generation, seed and yard key. On a built
parcel one comparison is added: the target must need the plot the standing asset needs
(`plot_need` equal), so its rectangle and pose are unchanged (equal cells give an equal need but
for a frontage on the other axis). The path passes no book and needs none.

**4. The redevelopment reroll** (`RENDER-08`). A building's draw is keyed by its land and
generation. A released built parcel moves each of its blocks' release count, which is the
generation of the block's free parcels; the parcel's land comes back as a free parcel, usually
under the same key, so the next building there draws with the next generation. A cell lot today
(`ZONE-22`) returns to free paint and is cut again: the next building stands on a new lot (a new
land id, its generation 0). Either way the next draw is under a land and generation pair not
drawn before. Measured on the mixed town: the parcel's land rebuilt under the same free key with
generation 0 then 1; the lot's land rebuilt as lot 121 with generation 0 (it was lot 1).

**5. Removal by every cause.** Every removal of a building on a parcel goes through
`vacate_land`, whatever the cause: the bulldoze tool (`remove_building_for_bulldoze`), growth's
clearance (`remove_cleared_building`), an expired compatibility and a missing asset
(`remove_incompatible_building`), a road's take (round R1's). Tested for the first four beside a
cell lot's house: nothing is left behind (record below).

**6. The inventory's other rows.** Freight gates and walls that meet a road are tests of the asset
in the support solve lots and parcels share (`prepare_site_support`, round G1b's step 4), and
refuse an asset on a parcel as on a lot (`Site(DrivewayAtJunction)`, `Site(WallsOnRoad)`).
Corner assets stay refused on parcels (round G1b, section 15 row 12): no shipped asset declares
`corner_side`, so in the price list's terms the refusal costs nothing today (no free parcel of
the test blocks or the city loses a candidate); a corner parcel takes an ordinary asset facing
the first frontage run that holds it. Explicit sites, fields and extraction areas are taken land
(round G1b).

**7. The agent tools.** `metrum-game` scenes paint with the game's paint gesture (`{"op":
"paint"}`) and put one building on an exact free parcel by its key or a point in it
(`{"op":"place_parcel"}`), and `query SAVE parcels` lists the book's free and built parcels
([`agent_tools.md`](agent_tools.md#metrum-game)). For example: a street from -120 to 120 m, `{"op":
"paint","value":"residential_low","tool":"brush","radius":32,"at":[-100,35],"to":[[100,35]]}`,
then `{"op":"place_parcel","asset":"kuopio-test:building.residential.house_1","at":[-60,25]}`
builds the house on the free parcel holding that point; a kiosk there is refused `NotLegal`.

**Section 17's rows of `PARCEL-08`** (bar G3-6):

| Row | Standing | Test |
| --- | --- | --- |
| Legality | Built: the asset legal on the plot's land use at placement (G1b, G2) and while it stands (2 above) | `the_zoning_lookups_give_a_parcel_buildings_answer`, `a_repaint_under_a_building_starts_the_grace_of_a_lot` |
| Lots from painted cells (the order of free parcels) | Built (W2, G2) | `a_painted_town_grows_the_same_way_twice` |
| An asset that changes its lot | Built (1 above) | `a_pack_changed_under_a_saved_city_takes_its_buildings_through_the_missing_asset_path`, `every_removal_leaves_nothing_behind_on_a_parcel_and_on_a_lot` |
| A building keeps exactly its plot | Built (G1b whole parcel, T3 yard) | `buildings_are_placed_and_removed_on_parcels_in_any_order`, `every_kind_lays_its_yard_on_a_parcel_flat_and_on_its_slopes` |
| Released lots | Built for every cause but a road's take (5 above); the take is `PARCEL-10` (R1) | `every_removal_leaves_nothing_behind_on_a_parcel_and_on_a_lot` |
| Parcel id as identity and seed | Built (G1b, G2, S1; the generation, 4 above) | `placing_the_same_list_twice_gives_the_same_city`, `a_parcel_cleared_and_built_again_draws_with_the_next_generation` |
| Corner lots; walls that meet a road; hedges at a corner | Walls built (6 above); hedges at a corner built (T3); corner assets left refused until one ships (section 15 row 12) | `freight_gates_and_walls_that_meet_a_road_refuse_an_asset_on_a_parcel`, T3's yard tests |
| Freight gates | Built (6 above) | `freight_gates_and_walls_that_meet_a_road_refuse_an_asset_on_a_parcel` |
| Explicit sites, fields and extraction areas | Built as taken land (G1b); refusing roads is `PARCEL-10` (R1) | `explicit_sites_fields_and_extraction_areas_are_taken_land` |
| Terrain | Built (G1b, G1c, the site solver; T3 the reason shown) | `every_kind_builds_flat_and_on_its_slope_and_is_refused_steeper` |
| Allocator and demand | Built: candidates and their order, queued spawns that revalidate, memoised refusals (G2); slot checks, claim and release (G1b); grace, immediate removal causes, the reroll, level changes (G3) | G2's tests, `a_repaint_under_a_building_starts_the_grace_of_a_lot`, `every_removal_leaves_nothing_behind_on_a_parcel_and_on_a_lot`, `a_level_change_keeps_the_parcel_as_a_lot`, `a_parcel_cleared_and_built_again_draws_with_the_next_generation` |
| Save; load validation and quarantine | Built (S1; a changed pack, 1 above); a quarantine of other bad built parcels left refused | `a_painted_town_saved_at_any_moment_continues_as_the_running_game`, `a_damaged_parcel_save_is_refused_or_quarantined` |
| Agent tools | Built: paint, one building on an exact plot, the book read back (7 above); the drawing's queries are round X's | `a_scene_paints_a_block_and_builds_on_a_named_plot` |

**Where the documents were wrong or silent, and what was built instead.**

1. *The brief's "the building is cleared at load (and in the day's cleanup, as `BUILD-08`
   does)"*: `BUILD-08` clears nothing at a load; the building loads broken and the day's cleanup
   clears it. Built so for parcels (decided for review).
2. *`zoning.md`'s "a still compatible lot retains its id and advances its redevelopment
   generation"* (the cell slice before `ZONE-22`): since `ZONE-22` a cleared cell lot returns to
   free paint and is cut again, a new lot with generation 0. The reroll on lots comes from the
   new land; on parcels from the generation (4 above).
3. *19.19's decided item 6 and the compatibility check's comment* ("a repaint's land use is
   growth's to report, G3"): replaced by 2 above.
4. *Supply's owner slots "equal" before and after a building* (the brief's G3-3): the slot a key
   holds follows the order keys came and went (round S1), so after a parcel was built and released
   the same keys hold other slots; compared as the keys held and their land uses.
5. *Silent: the book in an editing path's maintenance*: none; such a path leaves a parcel
   building's grace as it stands (2 above).
6. *Silent: an asset that keeps its lot but changes its zone, density or tags*: on a lot, the lot's
   profile check; on a parcel, the paint's (table above).

**The record of round G3** (2026-12-07; branch `parcel-g3` from `f71398e51`; fresh runs, the
test profile with debug assertions on; the ignored tests run by hand: `$TEST_BINARY --ignored
--exact --nocapture nodes::sim::core::scenario::parcel_life_cases::a_painted_town_lives_for_weeks`,
with `PARCEL_LIFE_RECORD` and `RAYON_NUM_THREADS` set, and `...::a_pack_changed_under_a_saved_city_continues_alike_and_grows_again`).

| Bar | Result |
| --- | --- |
| G3-1, a pack changed under a saved city | Met. `a_pack_changed_under_a_saved_city_takes_its_buildings_through_the_missing_asset_path`: round G2's mixed town (cells and paint) grown three days and saved; its most built house (`house_1`, on 5 parcels and 11 lots) removed from the pack, and in a second load given a lot one cell deeper: both loads succeed, the 16 houses load broken and every other building's land, asset, pose bits, generation and seed equal the unchanged pack's load; a day and an hour of the day's slots clear all 16, release their parcels (none left in `parcel_buildings` or the book) and free their lots, and a free parcel lies over each cleared parcel's land. `a_pack_changed_under_a_saved_city_continues_alike_and_grows_again` (ignored; the game's frames, four days, two loads of each pack side by side): for each pack, the two loads' 96 hour hashes equal (round G2's hash: buildings with land, asset, generation, seed, pose and attachment, households and workers, the queue, the built parcels, the yards), the 16 cleared by the 25th hour, and in four days one of the five cleared parcels' land built again, in both packs (12 s). The grid town's missing-asset case of G3-3 compares the whole town with one where the houses never stood. With the pack unchanged the load is round S1's: `need_of` gives the asset's need, and S1's save tests pass unchanged. |
| G3-2, each path through the game's entry, beside a cell lot | Met. Removal: `every_removal_leaves_nothing_behind_on_a_parcel_and_on_a_lot` (the bulldoze tool; the hour's plan's clearances queued by `queue_hour_clearances` and served by the removal window; a repaint, the daily phases and the removal queue; a load and the day's cleanup). Grace: `a_repaint_under_a_building_starts_the_grace_of_a_lot` (the mixed town: five parcel houses repainted none, keep empty, park, shops, none then houses again; two lot houses erased, one painted back; all seven in grace at their next daily phase with three days; at the next the two painted back are out of it and the other five have two; a phase later one; at the one after the five are cleared, parcels and lot alike, and only then are the four parcels released). Level: `a_level_change_keeps_the_parcel_as_a_lot` (a parcel house and a lot house changed a level through the level-change queue at its slots; land, generation, seed, pose bits, lot cells, the built parcel's record, rectangle and handle unchanged). Reroll: `a_parcel_cleared_and_built_again_draws_with_the_next_generation` (4 above). |
| G3-3, nothing left behind | Met for the four causes, each on a parcel house and a lot house of round G1b's grid town, against the same town with the same land edits where they never stood: round G1b's comparison (the semantic fingerprint but clock, record and treasury; the 512 m building index; the entrances; the sites; the built parcels, taken land and every painted block's free parcels), the yards laid, supply's owner slots of free land (the keys and land uses held; the slot numbers follow history, item 4 above), and neither building named by a parking place or a dock; the built parcel released, its block's release count one more, a free parcel over its land, the lot free. |
| G3-4, the painted town lives | Met. `a_painted_town_lives_for_weeks` (ignored, run by hand, test profile): round G2's painted town with level-2 homes registered, 21 days; day 5 the industry street kept empty, day 7 every third house bulldozed, day 10 the industry street painted again, day 11 saved, loaded and run six hours beside the running game (round S1's `continue_alike`: the city and the book hour by hour, the save bytes at the end); the book's cache against cuts from nothing and both kernel checks every sixth hour; 79 buildings placed, 23 removed, 41 level changes, 56 standing at the end, no assertion. The 504 hour hashes are equal in three runs, two on eight workers and one on one (`RAYON_NUM_THREADS`, files compared). 7 s a run. |
| G3-5, cells unchanged | Met. Round G1a's land record (`land_record`, test profile) on the branch point and on the branch: every line equal, the branch point's save loaded and continued to the same bytes (`6983a1266e0f5b6f`). `cargo test --lib` in debug: 3,991 passed, 0 failed, 322 ignored (394 s wall), the branch point's 3,983 and 320 with this round's eight and two; no existing expectation changed (round G1b's zoning lookups test passes the book to the check it calls). |
| G3-6, section 17 settled | Met: the table above. |
| G3-7, the agent tools | Met. `a_scene_paints_a_block_and_builds_on_a_named_plot`: a scene paints houses beside its street with the game's gesture, builds a house on the free parcel holding a point, refuses a kiosk there (`NotLegal`), builds a second house on a free parcel named by its key from `query parcels`, and reads both back from the save with their buildings, land uses and the free parcels left; `--box` narrows the rows. The tools' other tests pass. |
| G3-8, cost | Met by bounds and counters, no benchmark: the day's cleanup adds one raster read, `O(log C)`, per building on a parcel at its phase and its removal's check, and nothing for another building; `the_days_cleanup_reads_the_paint_for_parcel_buildings_alone`: a day of the mixed town read the paint 12 times for its 12 parcel buildings, the cell town of the same streets none (so the benchmark city, which has no parcel building, none). The hourly pass is unchanged; the daily phase and the removal queue changed by one argument and a branch taken only for a built parcel, so the economy contract's bench was not run. The load's broken pose is `O(1)` per such building; a level change's need comparison `O(1)`. |
| G3-9, scope | Beyond the files named: `nodes/sim/core/entity_days.rs` and `demand_requests.rs` (the book passed to the check), `allocator/mod.rs` and `placement.rs` (test re-exports), `parcels/place.rs` (one doc comment), the scenario test files (helpers made visible), `docs/building_allocator.md` and `docs/buildings.md` (a sentence each). Nothing in `simulation/zoning/`, the drawing, the paint tool's scripts or `parcels/blocks*`; `economy/demand/viability.rs` unchanged (the grace lives in the allocator's check); no save schema, table, column or version; no `unsafe`, no dependency. |
| G3-10, the gate | Clippy's warnings are the branch point's set; `cargo doc`: no `missing_docs`, the same 86 warnings; the debug suite as above; the parcel module 235 passed, 23 ignored in 6.7 s; this round's tests 8 in 8.2 s. No GDScript or Godot-covered tool changed, so no Godot test was run. |

**Decided for review.**

1. A building on a parcel whose asset is gone or changed its lot loads broken and is cleared by the
   day's cleanup, as on a lot; it is not removed during the load. Other option: clear it at the
   end of the load, after the parking is read (`PARCEL-19`'s order), which would make a changed
   pack's load differ from a cell lot's.
2. Such a building stands on its saved rectangle with its saved lot as the need (the cells' frame:
   `width_cells` along the street, centred). Other option: the current asset's need when the id
   still exists (a lot one cell deeper would move the broken building's centre by half a cell).
3. Built parcels in no block, overlapping, or without a rectangle keep round S1's refusal.
4. A parcel building's compatibility is the legality of its asset under the land use painted at
   its rectangle's centre, nothing more; with no book (an editing path's maintenance) its grace
   is left as it stands.
5. A level change on a built parcel needs the standing asset's plot need, exactly.
6. Corner assets stay refused on parcels until one ships.
7. The tools' `place_parcel` puts a building on one free parcel only (no joined plot); an asset
   whose need does not fit it is refused with the slot's reason.
8. `PARCEL-08` is set done, for review, with the corner assets left (section 15 row 12), the road's
   take `PARCEL-10`'s and the drawing's queries round X's.
9. Test helpers of earlier rounds made visible to these tests (`balance_cases`,
   `parcel_save_cases`, `parcel_cases`, round G1b's `parcel_slot::tests`, re-exported for tests by
   the allocator).

**What the user would notice.** On this branch a city whose saved buildings on painted land use an
asset that was removed from its pack, or whose lot changed, loads (it was refused): those
buildings stand broken until their daily phase, are cleared within a day, and their land grows
again. Painting a built parcel's land with something else (erasing it, keeping it empty, a park,
another land use) no longer leaves its building standing for good: after three days of grace it
is cleared, unless a land use that accepts it is painted back. Buildings on painted land change
level in place as on lots. Nothing changes where nothing is painted.

**Left.** Corner assets on parcels (section 15 row 12, when one ships). A road's take of a built
parcel and its undo are round R1's (`PARCEL-10`). `PARCEL-19` (S1's quarantine and the parking)
does not arise for assets any more; the other bad built parcels are refused, not quarantined.

### 19.25 As built: round R1

**Round R1 (`PARCEL-10`, 2026-12-07, branch `parcel-r1`, for review).** Road edits over built
parcels and painted land. A road edit takes the buildings on the built parcels its new road land
covers, as it takes a lot's building; the preview's count is the commit's; the parcels are
released through the one release path; the edit's undo gives the buildings and their parcels back
whole; every building on a built parcel along an edited road takes the road its rectangle
projects onto; no road edit and no undo writes paint. Cells, lots and their buildings take,
demolish and undo as before. No save schema, table, column or format change; nothing in
`simulation/zoning/`, `parcels/blocks*` or the road graph's and roadbed's geometry.

| Thing | Where |
| --- | --- |
| The take: `RoadLandTake::built` (ids ascending) and `built_points`; `RoadLandSource::visit_built_parcels` (the book's cell index on the core, the road tool's land in the hover); the contact interior `built_parcel_contact_interior` (the polygon inset by `BUILT_PARCEL_CONTACT_INSET_M`, 2 cm) | `nodes/sim/core/road_edit_plan.rs` |
| The road tool's land per world cell of the book (`LandBuilt`, published when `ParcelBook::built_revision` moves, only the cells whose `built_cell_revisions` moved) | `nodes/sim/core/road_tool_land.rs`, `parcels/book.rs` |
| The commit: `TakenLand` (cells and the taken buildings' journals); a building on a built parcel removed as the bulldoze removes one (`remove_building_journaled`), after the lots' batch | `nodes/sim/editing.rs` |
| The undo record: `SimulationSnapshot::taken` (`TakenBuildings`: the journals and an open flag), `keep_taken_buildings`, `seal_road_take`, `close_road_take`, the chained check `can_restore_taken_buildings` | `nodes/sim/core/snapshot.rs`, `nodes/sim/undo.rs`, `core/lot_adoption.rs`, `core/frame.rs` |
| The release counts taken back where they were moved: `BuildingRemovalUndo::released_from`, `ParcelBook::blocks_of_built`, `ParcelBook::restore_built(.., released)` | `core/snapshot.rs`, `parcels/book.rs` |
| The attachment after a road edit (18.2, path 2): `BuildingAllocator::rederive_parcel_attachments`, called by the commit's, the deferred plan's and the undo's repair (`repair_commit_entrances`) and the whole-city repair (`rebuild_building_entrances_internal`); `placed_need` moved from the save to the allocator | `allocator/placement/parcel_slot.rs`, `allocator/parcel_land.rs` |
| The hover's outlines: `parcel_highlight`, `view_parcel_highlight`, `core_parcel_highlight` (round R1b); every demolition verdict's `demolish_parcels` (triangle list) and `demolish_parcel_lines`; the road tool's `road_tool_preview_parcels`; `highlight_mesh.gd` `demolition` and `demolition_of` (round R1b, in place of R1's `triangles`) | `nodes/simulation_node/network_api/road_tool/preview.rs`, `session.rs`, `session/overlay.rs`, `batch.rs`, `roundabouts.rs`, `network_api.rs`, `zoning_api.rs`, `godot/scripts/renderers/highlight_mesh.gd` |
| The tools that draw them (round R1b): the road tool, the roundabout tool, the select tool (Road Properties' widenings, the Junction window's pockets), the service and industry building tools, the field editor; Road Properties' question | `godot/scripts/tools/road_tool.gd`, `roundabout_tool.gd`, `select_tool.gd`, `service_building_tool.gd`, `industry_building_tool.gd`, `field_edit_tool.gd`, `godot/scripts/ui/junction_window.gd`, `road_properties_window.gd` |
| Road Properties' verdict: a widening's demolition is undoable when only buildings on built parcels go | `nodes/sim/cross_section.rs` |
| Tests | `nodes/sim/core/scenario/parcel_road_cases.rs` with `parcel_road_cases/take_cost.rs` and `edit_kinds.rs` (round R1b); the outline's in `road_tool/preview.rs`; the Godot demolition tests' parcel town (`write_parcel_town_fixture`, `core/tests/road_over_zoning/preview.rs`) |

**The take.** `RoadLandTake::of` keeps its rules for cells, lots and plotted land, and adds the
built parcels: for each cover (a piece the edit installs, or an extra footprint such as a
roundabout's island) the built parcels whose bounding boxes meet the cover's box are found by the
book's cell index (`BuiltParcels::in_box`, the 512 m world cells) and taken when the cover overlaps
the parcel's contact interior with positive area and no replaced piece does (only ground pieces
cover land, as for lots: a bridge's deck and a tunnel take nothing, their approaches and mouths
do). The contact interior is the polygon moved 2 cm inward along each corner's mitre (capped at
ten times the inset): a built parcel's street edges lie on the curb chain rounded to the
millimetre, and the pieces are `f32`. The buildings standing on the taken parcels join the take's
buildings; a plotted reservation still refuses first, so explicit sites, fields and extraction
areas refuse the edit with today's reasons and nothing is taken. Bound: per cover `O(c log n + k
x the cover's triangles in each parcel's box)` for the `c` world cells its box touches and the `k`
parcels whose boxes meet it; no scan of the city. An explicit building's or a field's placement
takes built parcels by the same rules (it shares the take), without journals: placements have no
undo.

**What each kind of road edit takes, and what it does to the other buildings on parcels.** Every
kind that changes road land goes through the same take and the same removal:

| Edit | Takes | The others |
| --- | --- | --- |
| A new stroke (`commit_road`, a batch's strokes, a stroke's pockets) | The built parcels its pieces newly cover (tested; a batch of three strokes, round R1b) | Along the roads it split or joined: attached again by projection (tested) |
| An in-place edit: width and type (Road Properties), a pocket, a roundabout and its island, a crossing toggle, a class change | The built parcels the rebuilt pieces or the island newly cover (tested: the widening; round R1b the pocket, 1 house, the ring with its island, 2, kerbside parking added on both kerbs, 2, the crossing toggle, none) | As above (tested) |
| A bulldoze of a road, of a ring | The built parcels the re-laid ends newly cover (round R1b's test: the side street's removal re-lays the junction it dissolves and takes none; no town of the fixtures has a re-laid end over a parcel) | Attached again by projection to another road within 40 m; with none, the building goes with its road as a lot's does (`SAVE-07`) and its undo does not bring it back (tested: all six houses of the test street found another road) |
| A bridge or a tunnel and its approaches | Nothing under a deck or a bore; the approaches' and mouths' ground pieces as a stroke's (round R1b: a bridge and a tunnel through the house block take none of the five houses the same stroke on the ground takes; their approaches and mouths lie outside the block) | As a stroke |
| A placement (an explicit building, a field, an extraction area) | The built parcels its lot or polygon covers, without journals (no undo); round R1b releases their parcels before the site is placed (tested: a parking lot over two houses on parcels) | As a stroke |
| The no-build flag | Nothing (it changes no road land) | Those on the flagged side go with the editing path's maintenance as a lot's building does (round G3), their parcels released (tested); the others are attached again |

**The removal and the undo record.** The commit removes the take's lot buildings in one batch as
before (`demolish_for_road`, no journal), then each building on a built parcel as the bulldoze
removes one, but for its entrance rebuild (`remove_building_journaled`: the bulldoze's capture,
evacuation, removal and site publication, sealed as the bulldoze seals its journal; round R1b),
in the order of the take, found by handle across the batch's swap-removes. Its swap-remove keeps
a current entrance cache current, as the batch's do, and the edit's own repair after its lane
rebuild (`repair_commit_entrances`, the undo's and the in-place edits' own) derives the entrances
of the buildings its roads reach, or the whole cache once when it was stale before the edit. Its
built parcel is released at once through `vacate_land` and an adoption of the book, on the blocks
of the roads before the edit's store follows the edit; the journal keeps those blocks
(`released_from`). A placement's take (no journals) adopts the book once after its batch, so the
land under the placed site is free when it is placed. The journals go on the edit's own undo
record (`TakenBuildings`), in removal order; a stroke's pockets' journals fold into the stroke's
record after its own.

The newest journal of the newest undo group (a batch's strokes share one) is sealed again (the
building revision it expects) at every adoption of the book and the cell lots, which every editor
path, the undo and every frame make first, so the edit's own attachment repair and its deferred
lot plan are inside the seal; the frame closes the group before its slots run. Should buildings
have been placed or removed after the take within the edit (a later stroke of a batch or a pocket
took a lot's building, a removed road's buildings went), the journals no longer name the stores'
indices: the newest is left unsealed and the undo is refused whole, logged
(`road_take_unsealed`, `road_take_undo_refused`), as a bulldoze's undo once the city moved on;
the road and the buildings stay as the edit left them and the record stays on the stack. The undo
checks the group's journals as one chain in removal order: the newest with the bulldoze's checks
(same day, the stores' counts, the revision, the land), each older one against the next (its
counts the next one's plus its own removal), before anything is restored: a group restores whole
or not at all. It restores each record's journals newest first, before that record's graph, newest
record first, on the roads they were removed from; the built parcel comes back under its id with
its record and rectangle, the release counts taken back on `released_from`; the graph's restore
then attaches them again by projection with the buildings along the restored roads. Redo is the
stroke committed again, which takes the same built parcels. Bounds, per building taken: the
bulldoze's capture and removal, their scans of the agents and households (`O(A / P + H)`) and the
zone index rebuilt for the rehousing's vacancy list (`O(B)`, sequential: the evacuation's claims
leave the index unkept, so the kept index's `O(V log V)` repair does not apply); no entrance
rebuild (round R1 paid a whole-city one, `O(B / P)` with the whole city's attachment repair, per
building); `O(1)` a seal, `O(group records)` a group's. The journals hold the day, as a bulldoze's
do, so the undo of a road edit that took buildings on parcels is refused after midnight (the
bulldoze's rule: closed utility bills are not reopened).

**The attachment after a road edit (18.2, path 2).** `rederive_parcel_attachments` gives each
building on a built parcel among the repair's candidates (the buildings in the 512 m chunks the
edit's lane rebuild closure reaches; every building on a built parcel in the whole-city repair) the
projection its placement made: the front centre of the rectangle `SavedSite::rect` makes for its
need (`placed_need`) onto the ground roads within 40 m, nearest by road-side connection point,
ties by edge id, on a side that takes buildings. Where the edge, side, place, side offset or front
verges differ they are written, a changed verge rebuilding the site client; the entrances follow
in the repair's own entrance update. A projection that finds no road, or a side that takes no
buildings, leaves the building as it stands, and one whose road was removed then goes with it.
Bound: `O(log n + log E + r x knots)` a building. So a split, a merge, a road drawn the other way
or one replaced leaves the building where it stood, attached as a placement on the edited roads
would attach it; the save keeps the attachment, so a load gives the same.

**The hover.** The road tool's land holds the book's built parcels per world cell with their
occupants' handles, published when the book's revision of built parcels moved, only the cells it
moved in (idle: nothing). The stroke's hover takes them with the commit's rules, so the preview's
count (`demolish_count`) is the commit's. The built parcels taken are drawn as their polygons:
`demolish_parcels`, a triangle list made in Rust by the roadbed's constrained triangulation of
rings, so a concave parcel is drawn as it is, on the view's graded ground 8 cm above it, and
`demolish_parcel_lines`, its outline as line pairs. Round R1b draws them: every verdict that
outlines a demolition carries the two keys (the road tool's preview and batch preview, the
roundabout hover, Road Properties' widening, the Junction window's pocket, the service and
industry placement hovers, the field and extraction area quote), the road tool's session keeps
them with its standing preview (`road_tool_preview_parcels`), and each tool's script draws its
verdict's lots and built parcels as one highlight (`HighlightMesh.demolition`: the lots fanned as
before, the parcels' triangles as Rust gave them). `O(v log v)` a polygon per preview change; the
scripts copy the points once.

**Section 17's rows of `PARCEL-10`** (bar R1-1 to R1-7):

| Row | Standing | Test |
| --- | --- | --- |
| Released lots (a road's take) | Built: the take's parcels released through `vacate_land`, the release count moved, the land free | `a_stroke_takes_the_built_parcels_it_covers_and_its_undo_gives_them_back`, `a_widening_takes_the_built_parcels_it_covers_and_its_undo_gives_them_back` |
| Explicit sites, fields and extraction areas refuse roads | Kept unchanged: the plotted check precedes the take | the road-over-zoning tests of `ZONE-09`, `ZONE-10` and `ZONE-11` (unchanged, passing); round R1b's `plotted_land_on_painted_land_refuses_a_stroke_preview_and_commit_alike` |
| Roads take zoned land: buildings and built parcels, the preview's count | Built for built parcels, by every kind of road edit; paint stays | the stroke and widening tests above; `the_no_build_flag_takes_no_land_and_its_road_sides_buildings_go_as_a_lots`; round R1b's `edit_kinds` tests (each kind, a batch) |
| Re-lay with inherited paint; release scopes; road undo returns paint | Goes for the paint system (no road edit or undo writes the raster); kept for cells | `paint_under_a_road_stays_and_counts_again_when_the_road_goes`; the hashes in every test above |
| Split, merge and reversal of a road keep their buildings | Built: the attachment by projection (`ZONE-18`'s lot repair untouched) | `buildings_on_parcels_follow_their_road_through_split_merge_and_reversal` |
| Which road sides zone: `sidewalk_under_door` | Kept as a rule of road edits: a building on a parcel stands on a side that takes buildings after every edit, its door on that road | `assert_attached` in the tests above |
| Demolition outlines on hover | Built: in Rust (`demolish_parcels`, `demolish_parcel_lines`) and, round R1b, drawn by every tool that outlines a demolition | `a_concave_built_parcel_is_highlighted_as_its_polygon`; the Godot tests `road_tool_demolition_test` (the scene's triangles read back are Rust's, four of the six parcels taken concave, cleared when the stroke moves off), `road_edit_demolition_test`, `placement_demolition_test` |
| Road tool: land for hovers | Built: the built parcels per world cell | the stroke test (the preview's take off the core) |

**Where the documents were wrong or silent, and what was built instead.**

1. *`zoning.md`, roads over zoning, rule 6* ("Undo of a road edit gives the road and the paint
   back, never the buildings"): still true of lots' buildings; buildings on built parcels come
   back (the user's frame for this round: Ctrl+Z takes back the last edit of any kind). The two
   systems now differ on one edit's undo; noted there.
2. *18.2, path 2* ("every built parcel of a block the store made again"): the repair's candidates
   are the buildings near the edit's lane closure, which the commit already finds; a block the
   store remade lies within them. The store's changed blocks are not read.
3. *19.3, "a building removed"*: a road's take releases its parcel at once, not at the next
   adoption, so the undo can take the release counts back on the blocks they were moved on; the
   blocks are kept with the journal (`released_from`), since an edit changes the blocks under it.
4. *Silent: how close a road must come.* A road must enter a built parcel by more than 2 cm to
   take it (the contact interior), as a cell's interior keeps the roundings out.
5. *Silent: the undo of a road removal renumbers lanes.* The test street's removal and its undo
   give every attachment back bit for bit, but the entrances name the rebuilt lanes' new ids
   (today's road undo): the city is compared by its attachments there, not whole.
6. *Silent: the lot's demolition in Road Properties.* `demolition_permanent` now counts only the
   buildings an undo does not restore.

**The record of round R1** (2026-12-07; branch `parcel-r1` from `033cbc3d2`; fresh runs, the
test profile with debug assertions on).

| Bar | Result |
| --- | --- |
| R1-1, each kind | Met for a new stroke and an in-place widening on the grid town with six houses on parcels beside a cell lot's house: the hover's take, off the core, names the built parcels and buildings the commit takes (5 of 6 for the stroke through the house block, 2 of 6 for the south street widened to two lanes each way); after the commit no built parcel lies under a road (a scan of every built parcel against the published roadbed's ground pieces); the cache equals cuts from nothing and both kernel checks are clean; the lot's house stands. Split, merge, removal, a road drawn the other way and the no-build flag take none (tested). Not tested one by one: pockets, roundabouts, bridges and tunnels, crossing and class changes, a bulldoze whose re-laid ends cover a parcel (the same take and removal as the two tested). |
| R1-2, undo and redo | Met for the stroke and the widening: undo gives back round G3's comparison (the semantic fingerprint but clock, record and treasury; the building index; entrances; sites; built parcels, taken land and free parcels), the yards, the book's hash (built ids, polygons, rectangles, generations, release counts, the counter, supply's owner slots by key) and the raster's hash; residents and jobs are restored by the journals; the same edit committed again takes the same. Interleaved on one stack with a paint gesture and a cell edit (`road_undo_interleaves_with_paint_and_cell_edits_on_one_stack`): each undo a step back, the paint's redo, the stroke again taking the same. |
| R1-3, refusals | Met by the unchanged plotted check and its tests (the take's rules for plotted land are unchanged; the road-over-zoning suite passes with no expectation changed). No new test on a painted town. |
| R1-4, attachments | Met for a split (one of six houses renamed to the new half), a merge (the side street bulldozed), the street removed (all six attached to the cross streets) and drawn again the other way, and the widening: every building on a built parcel names a live edge on a side that takes buildings, its entrance is on that road with a foot lane, a car route reaches its road, deriving every attachment again changes none, and the entrance cache equals one rebuilt whole; each undo gives every attachment back bit for bit. |
| R1-5, paint | Met: the raster's hash is unchanged by every road edit and road undo of the tests; a road drawn into painted large land and removed: the cache equals cuts from nothing after each, and with the road gone the free parcels are those of before. |
| R1-6, locality | Met by counters on the grid town: the stroke's take reads, per new piece, the built parcels of the world cells its box touches (102) and tests those whose box meets it (21), equal to a scan; with 4 and 8 houses added beside the town the take is the same and the counts grow only by those the pieces' cells and boxes reach (170 and 238 read, 27 and 32 tested). **Not met:** the K22 commit breakdown at 30k (C B B C) and the record on the benchmark city painted near the stroke were not run (no release build in the round's time). The cost the round adds with nothing painted: one empty check of the book's built parcels per cover in the take, one per publication of the road tool's land, a map lookup per repair candidate. |
| R1-7, outlines | Met in Rust: a concave (L-shaped) parcel's triangles cover its area exactly and none reaches into the notch; the land's built parcels publish only the world cells whose revision moved, and nothing when idle. Not met in the game: the road tool's and the other tools' scripts still draw only `demolish_lots`; the hookup is a line in each (`HighlightMesh.triangles(preview.demolish_parcels, preview.demolish_parcel_lines)`), left for the round that may edit them. |
| R1-8, cells unchanged | Met. Round G1a's land record (`land_record`, test profile) on the branch point and on the branch: all 27 lines equal, the first save byte-equal, and the branch point's save loaded and continued on the branch to the same bytes (`6983a1266e0f5b6f`). The road-over-zoning tests pass with no expectation changed (one test reads the take's paint through `TakenLand::cells`). `cargo test --lib` in debug: 3,999 passed, 0 failed, 322 ignored (the branch point's 3,991 and 322 with this round's eight). |
| R1-9, scope | Beyond the row's files: `core/road_edit_site.rs` (the core land's book), `core/lot_adoption.rs` and `core/frame.rs` (the seal), `cross_section.rs`, `road_pockets.rs`, `roundabouts.rs`, `zebra.rs`, `editing/terrain_brush.rs` (each edit's journals kept; the record's new field), `allocator/placement/parcel_slot.rs` and `allocator/parcel_land.rs` (the attachment, `placed_need`), `save/parcels.rs` (`placed_need` moved out, nothing else), `network/roadbed.rs` (the triangulation made visible outside tests), `road_tool/preview.rs`, `highlight_mesh.gd`. No save change, no `unsafe`, no dependency. |
| R1-10, the gate | Clippy's warnings are the branch point's set (15 lines, compared as sets); `cargo doc`: no `missing_docs`, the same 86 warnings; the debug suite as above, 287 s wall; the parcel module 235 passed, 23 ignored in 6.0 s; this round's tests 8 in 4.0 s. No Godot test was run: no tool script draws the new keys, and `highlight_mesh.gd`'s existing functions are unchanged. |

**Round R1b (`PARCEL-10`, 2026-12-07, branch `parcel-r1b`, for review).** What round R1 left: the
cost of a take, a batch's undo, the edit kinds not tested one by one, the outlines in the tools
and the timing. The paragraphs and tables above are corrected to what is built now.

1. *The cost of a take.* Round R1 removed each building on a built parcel with the bulldoze's
   whole-city entrance rebuild and attachment repair, `O(B / P)` per building: a stroke that took
   five rebuilt the entrance cache six times. The removal now keeps the cache by its swap-remove,
   as the lot batch's removals do, and the edit's own local repair after its lane rebuild derives
   the entrances its roads reach (or the whole cache once, when it was stale before the edit).
   Each taken building still pays the bulldoze's capture and removal: its scans of the agents and
   households and the zone index rebuilt for the rehousing's vacancy list (`O(B)`, sequential:
   the evacuation's claims leave the index unkept). The city after the edit and after its undo is
   round R1's bit for bit (round R1's tests unchanged in what they assert; the products of the
   stroke and the widening recorded on round R1's build), but for one evicted family's place
   after the stroke: round R1 re-derived, mid-edit, the door of the next house it took on the
   edited graph and the old lanes, so its two residents stood on the road there; now they stand
   at its door as it stood before the edit, as the lot batch sets every occupant it evicts (two
   agents' place along the lane; buildings, households, book and every other part are the same
   bytes, and the undo's city is the same bytes).
2. *A batch's undo.* Round R1 checked each stroke's journals against the city as it stands, so
   the first stroke's newest journal, which expects the city as that stroke left it, refused the
   group. The group's journals are now one chain in removal order, sealed and closed by group: a
   batch of three strokes taking three and two houses on parcels (the third none) undoes whole.
   Where a later stroke's lot batch (a lot's house, which never comes back) removes a building
   between two journals, the stores no longer match them: the undo is refused whole, logged
   (`road_take_undo_refused`), the road and buildings stay as the batch left them and the record
   stays, as a bulldoze's undo once the city moved on. The same strokes in the other order (the
   lot's house first) undo whole. Round R1 dropped the journals in this case and gave the road
   back without the buildings; that is no longer done (decided for review, below).
3. *The edit kinds*, each over the grid town through the game's entry with round R1's assertions
   (the commit takes what the verdict or hover showed; no built parcel under a ground piece by a
   scan; cache equal to cuts from nothing and both kernel checks; paint unchanged; attachments by
   projection; every door's parking equal to a rebuild after the edit and after its undo; undo
   gives back round R1's comparison; applied again, the same): a 40 m pocket (1 house), a 60 m
   ring with its island (2), kerbside parking added on both kerbs (2), a crossing toggle (none), a
   bridge and a tunnel through the house block (none: the five houses the same stroke takes on
   the ground stand by the deck and over the bore), the side street's bulldoze (none), a batch;
   and the refusals on painted land: a parking lot, a field and an extraction area in a stroke's
   way refuse it with `plotted_building_overlap`, `field_overlap` and
   `extraction_area_overlap`, the hover and the commit alike, nothing changed.
4. *The outlines in the tools*: every verdict that outlines a demolition carries the built
   parcels (above, the hover), and each tool draws them with its lots (`HighlightMesh.demolition`).
   The three Godot demolition tests load a parcel town beside their fixtures
   (`<fixture>.parcels.sqlite`, written by their recorders through `write_parcel_town_fixture`):
   the road tool's stroke through the house block outlines the six built parcels it takes, four of
   them concave, and the scene's triangles read back are Rust's triangle list and cover the
   parcels' area; moved off to the side street it outlines nothing; Road Properties' widening
   carries the parcels and asks without "cannot be undone"; the parking lot's hover over two
   houses on parcels outlines them and its click takes them.

**Where the documents were wrong or silent, and what was built instead (round R1b).**

1. *This section, the removal* ("the bulldoze's ... entrance rebuild", the bound `O(B)` per
   building): rewritten above.
2. *This section, the dropped journals* ("the undo then gives the road back as for a lot's
   building"): the undo now refuses whole; rewritten above.
3. *This section, the batch's known limit*: removed; the remaining refusal is stated above.
4. *Silent: a placement's take of built parcels.* An explicit building, field or extraction area
   over houses on parcels removed them with its batch but released their parcels only at the
   next adoption, so its own check that the land under the lot was free failed (a debug
   assertion: the game's debug build panicked placing a parking lot over a house on a parcel,
   found by the Godot placement test). The take now adopts the book after its batch when it took
   built parcels.
5. *Silent: the parking audit of test builds during a take.* Each removal of the take publishes
   its site, and the test builds audit the doors' parking against a rebuild on the edited graph,
   whose doors the edit refreshes only after its lane rebuild: the audit failed mid-edit on a
   pocket (round R1's code alike). It waits for the take's end (`pause_parking_audit`); the edit
   kinds' tests audit every door after each edit and undo.
6. *`ui.md`, `roads.md`, `zoning.md`: Road Properties' question* said "This cannot be undone."
   for every demolition; it now drops that sentence when only buildings on built parcels go
   (`demolition_permanent`).

**Decided for review (round R1b).**

1. A take whose journals no longer match the stores is refused at its undo, not dropped. Other
   option: round R1's drop (the undo gives the road back, the buildings stay gone, logged). The
   refusal keeps everything as the edit left it but, as a bulldoze's refused undo, holds the undo
   stack: no older edit can be undone past it. The player is told nothing either way (a refused
   Ctrl+Z has no message in the game today); a message is recommended, in the input path. Built
   in round X1 ([19.27](#1927-as-built-round-x1)): every refused undo or redo says why, once.
2. The evicted family's place after a take (item 1): their door as it stood before the edit, as
   the lot batch does. Other option: re-derive each door before its building's evacuation, which
   is round R1's mid-edit state on the old lanes.
3. The zone index rebuilt per taken building is kept (about 1 ms a building on the benchmark
   city, below): keeping it across the evacuation's claims changes the allocator's vacancy path.
   The undo's restore keeps round R1's cost (each restored building rebuilds the zone index and
   every entrance): 7 to 54 ms added for 1 to 10 buildings on the benchmark city.
4. The parking audit's pause during the take, in test builds only.

**The record of round R1b** (2026-12-07; branch `parcel-r1b` from `ecb7f1430`; fresh runs;
release test binaries on eight workers on the performance cores under the exclusive timing lock;
debug test builds for the counters).

| Bar | Result |
| --- | --- |
| R1b-1, the take's cost | Met. By the allocator's test counters, the stroke through the house block that takes five houses on parcels rebuilds the entrance cache whole once, as the side street that takes nothing does (round R1: six); it derives two entrances by list in the town of 7 buildings and in the town of 14 (its other blocks built up); `a_takes_entrance_work_follows_its_neighbourhood`. On the benchmark city the whole rebuilds during the commit are 1, 5 and 10 for 1, 5 and 10 houses taken on round R1's code, 0 on the branch. Bit for bit: round R1's tests pass unchanged; the products of the stroke and the widening and their undos equal round R1's but for the one evicted family above (`the_take_leaves_the_city_as_recorded`). |
| R1b-2, a batch's undo | Met: one Ctrl+Z gives back round R1's comparison after a batch of three strokes taking 3, 2 and 0 houses on parcels (round R1's code refuses it, tested on its build); the refusal where a lot's house is taken between journals is tested (nothing changes, the record stays) and logged. |
| R1b-3, the edit kinds | Met for each kind listed in item 3, with the refusals. Not met in one point: no fixture town has a bulldoze whose re-laid ends cover a parcel; the bulldoze's test takes none and holds every other assertion. |
| R1b-4, the Godot tests | Met: `road_tool_demolition_test`, `road_edit_demolition_test` and `placement_demolition_test` pass with the parcel town added and their lot cases unchanged; the scene's triangles read back are Rust's and cover the concave parcels' area; `road_cross_section_test`, `road_pocket_test`, `road_roundabouts_test`, `field_edit_tool_test` and `road_builder_test` pass. Each in a throwaway profile made by `tools/godot_isolated.py` (headless, the branch's test-profile library), under the run lock; no `SCRIPT ERROR`. |
| R1b-5, the timing | Met: the K22 table below, no row slower; the record below. |
| R1b-6, cells unchanged | Met: round G1a's land record (`land_record`, test profile) on the branch point and on the branch: all 27 lines equal (and equal to round R1's record of `033cbc3d2`), the first save byte-equal; the road-over-zoning tests pass with no expectation changed (119 passed); `cargo test --lib` in debug: 4,011 passed, 0 failed, 323 ignored (431 s wall beside two release builds). |
| R1b-7, scope | Round R1's files; the verdict dictionaries of the tools that outline a demolition (`network_api.rs`, `roundabouts.rs`, `zoning_api.rs`, `road_tool/batch.rs`, `session.rs`, `session/overlay.rs`); the tools' scripts and `road_properties_window.gd`; the three Godot tests and their recorders; the allocator's test counters (`work_for_test`) and the parking audit's pause (test builds); `docs/`. No geometry, `parcels/blocks*`, `simulation/zoning/` or save change; no `unsafe`, no dependency. |
| R1b-8, the gate | Clippy's warnings are the branch point's set (compared as sets without line numbers); `cargo doc`: no `missing_docs`, 86 warnings as before; the debug suite as above; the parcel road cases 20 tests (one ignored) in 7.5 s. |

*The K22 commit breakdown at 30,000 residents* (`benchmark_populated_commit_breakdown`,
`METRUM_COMMIT_TIERS=30000`, each binary loading its own commit city, prepared before the session;
control `033cbc3d2`, the commit before round R1, against the branch `fd3c30f66`; one session at
03:34, C B B C, about 6 s a run; three commits a run, the median of each run; `COMMIT_PRODUCTS`
the same bytes in all four runs):

| Row, ms | C | B | B | C | Control mean | Branch mean | Control spread | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Click to acknowledgement | 6.379 | 5.885 | 6.277 | 6.575 | 6.477 | 6.081 | 0.195 | not slower (0.40 faster) |
| Commit | 6.350 | 5.854 | 6.246 | 6.544 | 6.447 | 6.050 | 0.194 | not slower (0.40 faster) |
| The first frame after the commit | 13.350 | 10.968 | 11.113 | 14.625 | 13.988 | 11.040 | 1.275 | not slower (2.95 faster) |
| From the click to the routing's adoption | 28.712 | 28.358 | 28.802 | 31.843 | 30.277 | 28.580 | 3.131 | within |
| The load of the commit city, s | 2.190 | 2.195 | 2.191 | 2.195 | 2.193 | 2.193 | 0.005 | within |

A branch faster than its control beyond the spread is not taken as a gain: nothing on this path
got cheaper with nothing painted. An earlier session the same night (03:10, the branch at
`962cbaa38`, the same commit path) read click to acknowledgement 6.464 against 6.424, commit 6.432
against 6.393, the first frame 13.122 against 11.555, the routing's adoption 31.027 against
29.170 (control mean against branch mean; spreads 0.69, 0.69, 2.02, 2.22 ms): within.

*The record on the benchmark city* (`parcel_take_record_on_the_benchmark_city`,
`PopulatedCity::build(30_000)` built in the run, 10,476 buildings and 30,311 agents after a block
of 400 by 150 m laid south of the border trunk and painted along it; 14 houses on parcels along the
trunk, a family in each; strokes along the row through 1, 5 and 10 of them; medians of 5 samples
each; the same strokes with the houses bulldozed take nothing, and the difference is the take's
added time; the binary of round R1's removal is the branch with `editing.rs` and `undo.rs` of
`ecb7f1430`):

| Added ms, houses taken | Plan (hover) | Commit | First adoption | Undo |
| --- | --- | --- | --- | --- |
| Round R1's removal, 1 | -0.04 | 6.0 | -0.4 | 9.0 |
| Round R1's removal, 5 | 0.25 | 17.4 | 0.1 | 28.6 |
| Round R1's removal, 10 | 0.76 | 31.3 | 0.0 | 52.3 |
| The branch, 1 | 0.22 | 3.9 | 0.5 | 7.0 |
| The branch, 5 | -0.14 | 8.1 | 0.1 | 32.5 |
| The branch, 10 | 0.01 | 13.7 | -0.1 | 54.1 |

The commits taking nothing read 41.1 to 42.2 ms (the stroke's own commit with its undo record on
this city); the plan reads 2.1 to 3.5 ms either way, so the take adds nothing measurable to the
hover. Each taken building now adds about 1 ms to the commit (round R1: about 3 ms), the bulldoze's
capture and removal of item 1; the undo's restore keeps round R1's cost. One-time setup apart: the
city's build 36 s, the block, paint and placements 1.2 s.

### 19.26 Landing-level timing of the branch (round L1)

**Round L1 (2026-12-07, branch `parcel-l1` at `30403630f`, a measurement, no code change).** The
project's level-L session (`PERF-19`, [`simulation.md`](simulation.md#timing-levels-and-the-session-runner-perf-19))
on the whole branch, every parcel round merged up to R1b, against the commit it grew from,
`39e078622`. Every row is for the benchmark cities with nothing painted, where the parcel system
idles; the path rule reads F (the branch touches per-frame and unlisted paths), so L covers it.

*Build identity.* Release library test executables (`cargo test --release --lib --no-run`, one
codegen unit, `CODE-39`), each built from its own checkout with its own target directory, one
after the other through the build slot (15 min 18 s and 15 min 17 s): control `39e078622`,
SHA-256 `118a99dad6bdc1e4`, save format 134; branch `30403630f`, SHA-256 `387f95ecb72548e3`,
save format 135. The format step gives the two sides different snapshot keys (control
`0fda03d4553ce124`, branch `f21e05c4f0659b2a`): each side prepared its own cities, in parallel,
from nothing (baseline and fiscal at 10k and 30k, the K22 commit city at 30k; 267 s).

*The session.* One boot, 04:37 to 04:50 (prepare from 04:33), at night, no build, Godot, cargo or
backup running before or after (the runner's pre- and post-checks; load average 6.7 at the start,
the prepare's tail). The merge form, so
that the control is timed in the session on every row rather than read from a cache it has no
rows in (its binary is new and its rows would be keyed by another format). Eight workers pinned to
the performance cores (`0,2,4,6,8,10,12,14`), `RAYON_NUM_THREADS=8`, `METRUM_DEBUG=0`, the runner's
exclusive locks; both sides' snapshots in one directory of the round's own:

```bash
./run.sh --timing --level L --merge --base 39e078622 \
    --control <the control's $TEST_BINARY> --branch "$TEST_BINARY" \
    --control-cache "$ARTIFACTS/snapshots" --branch-cache "$ARTIFACTS/snapshots" \
    --artifacts "$ARTIFACTS/session"
```

The timed phase took 12.6 min (32x days 13 s, 1x days 147 to 150 s, K22 5.5 s, the contract
48 s a side). The runner exited 2: branch acceptance misses that are not a known exception.

*The rows* (ms unless named; acceptance is `PERF-07`'s 8 ms on the worst unpreempted frame, the
p99.9 and the worst preempted frame less its wait):

| Row | Side | Mean | p99 | p99.9 | Worst unpreempted | Preempted less wait | Over 8 ms (unpreempted + preempted) | Preempted frames | Verdict |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| p07-1, 30k 32x | control | 3.943 | 9.54 | 15.20 | 15.42 | 15.24 | 33 + 2 | 129 | fail (all three) |
| p07-2, 30k 32x | branch | 3.954 | 9.58 | 15.13 | 15.92 | 6.16 | 36 + 0 | 121 | fail (unpreempted, p99.9) |
| p07-3, 30k 32x | branch | 3.962 | 9.75 | 15.54 | 15.99 | 9.81 | 36 + 2 | 133 | fail (all three) |
| p07-4, 30k 32x | control | 3.947 | 9.86 | 15.63 | 15.73 | 12.17 | 33 + 1 | 124 | fail (all three) |
| p07-5, 30k 1x | control | 1.691 | 2.88 | 4.78 | 13.79 | 3.26 | 24 + 1 | 1,644 | fail (unpreempted) |
| p07-6, 30k 1x | branch | 1.673 | 2.84 | 4.71 | 14.16 | 10.21 | 23 + 4 | 1,672 | fail (unpreempted, preempted) |
| p07-7, 30k 1x | branch | 1.659 | 2.84 | 4.56 | 13.64 | 13.30 | 23 + 2 | 1,523 | fail (unpreempted, preempted) |
| p07-8, 30k 1x | control | 1.675 | 2.83 | 4.57 | 13.88 | 2.86 | 24 + 1 | 1,565 | fail (unpreempted) |

The comparison (the runner's tolerance 2σ·√(1/n_ctl + 1/n_br), two runs a side; no group noisy):

| Metric | 32x control | 32x branch | Delta | Tolerance | 1x control | 1x branch | Delta | Tolerance |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `mean_ms` | 3.945 | 3.958 | +0.3% | 1.4% | 1.683 | 1.666 | -1.0% | 1.4% |
| `p99_ms` | 9.699 | 9.666 | -0.3% | 3.4% | 2.859 | 2.842 | -0.6% | 3.4% |
| `p999_ms` | 15.42 | 15.34 | -0.5% | 8.0% | 4.673 | 4.632 | -0.9% | 8.0% |
| `max_unpreempted_ms` | 15.57 | 15.96 | +2.5% | 6.0% | 13.83 | 13.90 | +0.5% | 6.0% |
| `mean_agent_ms` | 1.939 | 1.942 | +0.1% | 2.5% | 1.185 | 1.171 | -1.2% | 2.5% |
| `mean_snapshot_ms` | 0.7070 | 0.7064 | -0.1% | 2.5% | 0.4094 | 0.4061 | -0.8% | 2.5% |
| `mean_slot_ms` | 1.239 | 1.249 | +0.8% | 2.5% | 0.05021 | 0.0505 | +0.6% | 2.5% |
| `mean_pathing_ms` | 0.002727 | 0.002835 | +4.0% | 2.5% | 0.000261 | 0.000306 | +17.3% | 2.5% |
| `load_s` | 2.277 | 2.303 | +1.2% | 7.0% | 2.283 | 2.296 | +0.5% | 7.0% |
| Raw maximum (reported) | 15.75 | 15.96 | | | 13.98 | 14.01 | | |
| Frames over 8 ms (reported, mean a day) | 34.5 | 37 | | | 25 | 26 | | |

Every compared metric is level; the runner gives the pathing rows (a few microseconds a frame)
"level" under their absolute floor. The day's own records are equal on both sides at each speed
(`GrowthDayRecord` of day 13: 17,167 households, 10,462 buildings, the same treasury to the
cent): with nothing painted the branch runs the control's day.

| Row | Control | Branch | Limit | Verdict |
| --- | --- | --- | --- | --- |
| K22 at 30k, click to acknowledgement (median of three commits) | 6.25 | 6.42 (the median sample preempted, 0.66 ms wait) | none at L (compared) | reported: +0.17 ms, inside the control spread of 0.20 ms round R1b recorded (19.25); `COMMIT_PRODUCTS` the same bytes |
| K22 at 30k, commit | 6.22 | 6.39 | none at L | as above |
| Economy contract, 10k hour mean; day mean | 1.98; 0.009 | 2.00; 0.001 | 40; 10 | met |
| Economy contract, 30k hour mean; day mean | 13.38; 0.001 | 13.32; 0.001 | 120; 30 | met |
| Economy contract, fiscal 10k and 30k hour means | 4.70, 78.97 | 4.78, 76.62 | 40, 120 | met |
| Economy contract, work scaling | `buyer_sites_built` per rebuild 1.50 to 2,278.71; fiscal `cch_searches` 3,576 to 17,088 | the same numbers | 3.4981x (1.2x the household ratio) | fail on both sides |

The contract's work counters are equal on both sides, every one; only its times differ.

*Attribution.* Every acceptance miss is **also in the control**, frame for frame. The runner names
one known exception (`PERF-17`, minute 4 of an hour at 32x); no frame over the limit for a
missed key is a minute-4 frame, so it covers none. Each day's two lists of its 12 worst frames
(all, and unpreempted) hold, on both sides and at both speeds, the frames at minute 1 of an hour
(hh:01) and nothing else but four preempted frames whose time less their wait is under 2.5 ms:
the hourly work of that minute is 7.6 to 12.7 ms (`hourly_ms`), with 0.7 to 3.0 ms of agent
tick and 0.3 to 1.4 ms of snapshot. The worst
six of every day are the same hours on both sides (02:01, 03:01, 07:01, 11:01, 16:01, 20:01), at
11.3 to 12.7 ms of hourly work (control 12.94 to 15.77 ms whole, branch 13.29 to 15.99 ms). The
branch's 1x misses of the preempted key are two of those hh:01 frames that a wait happened to
touch (17:01, 11.54 ms less 1.33 ms; 16:01, 13.87 less 0.56); the control's 1x lists have them
unpreempted at the same size, and its 32x run p07-1 misses the same key on 02:01 (15.77 less
0.52). The frames over 8 ms outside the lists (22 to 26 more a day at 32x, 13 to 15 at 1x) are not in
the records; the over-8 counts are reported only. The 1x counts (23 to 24 unpreempted a day) are
consistent with the day's 24 minute-1 frames, which the lists show at 10 to 14 ms. This class of frame is the open `PERF-38` (the 30k frozen-stock
city's 8 ms misses at the hourly minute-1 planning); nothing in it is the branch's. The contract's
two work-scaling failures are the same counters with the same values on both sides (the kind
`PERF-42` records). `load_s`: level (+1.2% and +0.5% against 7%), with the branch writing and
reading its empty parcel tables.

*The painted day was not run.* The runner's day rows load only the prepared baseline city (its
`perf_fixture_meta` revision, tier and fixed clock checked by every load, and the file checked to
be the prepared one by the runner), and no parcel round left a saved painted city: rounds W2, G2,
S1 and R1b each built `PopulatedCity::build(30_000)` inside their own record test, painted it in
memory and dropped it (S1's save went to a temporary file it removed), and none grew buildings on
parcels in the 30k city. A painted day needs a fourth fixture beside the baseline, fiscal and
commit cities: the baseline painted by the records' block fill with each land use (or a recipe of
them), run until growth has built on parcels, saved at a fixed clock with its own revision (the
paint recipe in the key), prepared by `perf_contract_prepare`, and a way for
`perf07_frame_budget` and the runner to choose it (an environment variable and a runner option).
That is code and a new fixture, outside a measurement round.

**Decided for review.**

1. The merge form (`--merge`) rather than the landing form: the control binary had no cached rows
   in this boot, so the landing form would have timed its 1x day but skipped its K22 and contract
   rows as cache-only; the merge form times every control row in the same session.
2. Both sides' snapshots in a directory of the round's own (`--control-cache` and
   `--branch-cache`, one directory), not the shared cache, so the round left no cities behind;
   each side generated its own, as two keys require anyway. The runner's row cache (keyed by
   binary and boot) is in the main checkout's target directory and cannot be moved by an option.

### 19.27 As built: round X1

**Round X1 (`PARCEL-09` part 2, 2026-12-07, branch `parcel-x1`, for review).** What the paint
tool still owed the player: the parcels of the land being painted once the pointer rests, a word
when an undo is refused, and why a parcel stays empty. No save change; nothing of the old zoning,
growth, `parcels/blocks*` or the outline looks changed.

| Thing | Where |
| --- | --- |
| The rest preview: the copies under the core (`RestPlan::of`), the cut off it (`RestPlan::cut`), the laying (`RestChunk::lay`) | `nodes/sim/render/paint_mask/rest.rs`, tests in `rest/tests.rs` |
| A chunk's parcels by block: `ChunkParcels::blocks` and `built_first`, filled by `parcels_in_chunk` | `nodes/sim/render/paint_mask.rs` |
| The book's reads the preview needs: `BuiltParcels::near` (a copy of the built parcels and taken land polygons that meet a box, indexed off the core by `NearBuilt::index`; with its test) and `free::entry_from_nothing` (a block's count and cut from nothing) | `parcels/book/built.rs`, `parcels/book/free.rs` |
| The bridge: `start_parcel_rest_preview` returning a `ParcelRestJob` (`try_take`), `get_parcel_rest_plans` | `nodes/simulation_node/parcel_draw_api.rs`; the gesture's changes through `PaintBridge::preview` (`paint_api.rs`) |
| The rest: `REST_S`, one one-shot timer, the signals `rest_changed` (during a gesture) and `hover_changed` (with none) | `godot/scripts/tools/paint_tool.gd` |
| The drawing of the preview: the chunks' meshes in place of the standing ones (`_on_rest_changed`, `_show_rest`, `clear_rest_preview`, `rest_chunks`, `drawn_mesh`; counters `rest_starts`, `rest_uploads`) | `godot/scripts/renderers/parcel_outlines.gd` |
| The undo's outcome: `UndoOutcome`, `UndoRefusal`, `UndoOutcome::refusal_text`, `SimCore::undo_with_outcome`, `redo_with_outcome` | `nodes/sim/undo.rs` |
| Its way back to the bridge: `SimCommand::Undo { answer }` and `RedoTerrain { answer }`, the node's `undo_answer`, `take_undo_answer` | `nodes/sim/core/thread.rs`, `nodes/simulation_node.rs`, `system_api.rs` |
| The notice: one line on the HUD's warning plate, watched after Ctrl+Z and Ctrl+Shift+Z | `godot/scripts/ui/undo_notice.gd`, made by `core/input_manager.gd` |
| Why a parcel stays empty: `SimCore::empty_parcel_at`, `refusal_line`; one free parcel's rows of the lot query, `BuildingAllocator::free_parcel_refusal`; the bridge's `paint_refusal_at`; the line | `nodes/sim/paint.rs`; `allocator/placement/lot_verdicts.rs`; `paint_api.rs`; `godot/scripts/ui/paint_controls.gd` |
| Tests | Rust: `rest/tests.rs`, `nodes/sim/paint/tests.rs` (the reason), `parcel_road_cases/edit_kinds.rs` (the refusals); Godot: `parcel_paint_rest_test.gd`, `parcel_paint_notice_test.gd` (beside the road demolition test, on its fixture), one assertion added to `parcel_paint_palette_test.gd` |

**How the preview works.**

- *When.* Every pointer move restarts one one-shot timer of `REST_S` (0.3 s); a press starts it
  too. When it fires during a gesture, the tool says `rest_changed(true)`; the next move, the
  commit or any cancel says `rest_changed(false)`. A pointer that moves faster than the rest time
  and one that stays still once rested cost nothing a frame: the timer is the engine's, and the
  outlines do nothing for a rest but on its two edges.
- *Under the core* (`RestPlan::of`, the bridge waiting for the core as a paint move does): from
  the box of the gesture's changed texels (found before the core is taken), the blocks of the
  store whose bounding boxes meet it, per world cell as the store lists them (every block that
  holds a changed texel's centre is among them), copied; the raster's chunks under those blocks
  (`PaintRaster::window`); the built parcels and taken land polygons that meet those blocks' box
  (`BuiltParcels::near`, a block's cut keeps only land that shares area with it; indexed by cell
  off the core); and, for each render chunk that draws one of those blocks, its standing parcels
  by block (`parcels_in_chunk`). No count, no cut, no height.
- *Off the core*, on the background pool (`RestPlan::cut`, then `RestChunk::lay`): the copy of
  the raster takes the changes; the blocks to count again are found as the commit finds them
  (`blocks_to_count` over the copies); each is counted and cut from nothing
  (`entry_from_nothing`: the majority, the reach rule's cut through `cut_painted`, each parcel's
  land use at its rectangle's centre), in parallel. Each render chunk that draws a touched block
  gets its whole parcel list in `parcels_in_chunk`'s order (the touched blocks' new parcels in
  place of their standing ones, none for a block no longer painted, its built parcels as they
  stand), laid on the published surface as the standing outlines are.
- *Drawn.* The chunks' meshes are shown in place of their standing meshes, which stay hidden and
  come back unchanged when the preview ends. A newer rest, a move, a commit or a cancel drops the
  job's handle, and the job stops at its next step. A preview therefore uploads the touched
  chunks' outlines only.
- *Equal to the commit.* By the cache's rule (its entries equal cuts from nothing, bar W2-1), a
  block cut from nothing on the previewed paint is the entry the commit gives it: a block whose
  majority stands keeps its polygons and reads its land uses again, one whose majority changed
  is cut by the other profile. The tests hold the preview's chunk lists, and in Godot the
  preview's meshes, equal to the commit's.

**The visual choice and the constants to tune in play.**

| Choice | Built | Where |
| --- | --- | --- |
| When the parcels of the land being painted show (19.12, question 3) | Once the pointer rests during a gesture; the paint live at every move | `REST_S` = 0.3 s in `paint_tool.gd` (also the hover's rest for the reason line) |
| How they show | As free parcels' outlines (round T2's looks, unchanged), each chunk whole in place of its standing outlines | `parcel_outlines.gd` `_show_rest` |
| A refused undo's word | One line on the gridlock notice's warning plate, the third HUD row, for 4 s | `undo_notice.gd` `HOLD_S`, `ROW`; the words in `UndoOutcome::refusal_text` |
| Why a parcel stays empty | One line in the paint tool's controls, after the texel count | `paint_controls.gd` `_on_hover`; the words in `refusal_line` (`nodes/sim/paint.rs`) |

**A refused undo or redo.** The simulation thread runs the undo as before and answers the bridge
with its outcome on a channel of one, as a road commit answers; the input manager, after Ctrl+Z
or Ctrl+Shift+Z, has the notice read the answer once a frame until it comes (`take_undo_answer`
takes no lock), then stop. What is refused and what stays on the stack is unchanged. The lines:

| Refusal | When | The line |
| --- | --- | --- |
| `NextDay` | A building removal's journal (a bulldoze, or a road edit's buildings on built parcels) from an earlier day | Cannot undo: the buildings were removed before midnight |
| `BuildingsChanged` | A bulldoze's journal no longer names the city (buildings, households, residents or freight changed, or its land is taken) | Cannot undo: the city has changed since the building was removed |
| `RoadTakeChanged` | A road edit's taken buildings no longer match the city (round R1b's refused batch among them) | Cannot undo: the city has changed since the road took the buildings on its parcels |
| `CellsTaken` | A cell gesture whose cells are reserved or built on now | Cannot undo: the zoned land is reserved or built on now |
| `ZoningTaken` | A road edit whose erased cells or parcels cannot come back | Cannot undo: the zoning the road erased cannot come back: its land is taken |
| `SidewalkInUse` | A building placed since needs the sidewalk the undo takes away | Cannot undo: a building placed since needs the sidewalk it would remove |
| `Terrain` | A redone terrain stroke whose roads cannot follow the ground | Cannot redo: (the terrain brush's reason) |

A done undo, or nothing to undo, shows nothing.

**The reason line.** With the paint tool chosen and no gesture, a rest on a zoned free parcel
asks Rust once (`paint_refusal_at`, which waits for the core): the free parcel under the point
(the painted blocks of its world cell, the block that holds it, the free parcel that holds it)
and its lot verdict as `query lots` computes it (`free_parcel_refusal`: the same rows,
`free_parcel_rows`, split out of `free_land_verdicts`, and the same first-refusal rule). The
line shows the words for it and nothing for a parcel some building of its land use takes, for a
parcel of a land use with no building in the enabled packs (the palette greys those), off the
painted land or on a road; the next move clears it.

| Refusal | The line |
| --- | --- |
| `noplot`, `NoFit` | Too small for any building of this land use |
| `Site(SiteSupportTieInInvalid)`, `Site(SetbackRampTooSteep)`, `Site(NeighborSiteHeightConflict)` | Too steep for any building of this land use |
| `NoSidewalk` | No sidewalk on this side of the street |
| `DrivewayOffStreet` | A driveway here would miss the street |
| `NoStreet` | No street frontage for a building of this land use |
| `Overlaps` | Another building or a field stands in the way |
| `NotLegal`, `AssetUnavailable` | No building of this land use is available |
| `Site(WallsOnRoad)` | A building here would stand on the road |
| `Site(DrivewayAtJunction)` | A driveway here would reach into a junction |
| any other | No building of this land use can stand here (the refusal's name) |

**Where the documents were wrong or silent, and what was built instead.**

1. *18.5, the cut changing with the majority* (options (a) to (c), none chosen): built as (b)
   with a rest, the option 19.12 names to try: the paint at every move, the cut once the pointer
   rests, not on release only.
2. *19.25, "a message in the input path"*: the undo runs on the simulation thread and answered
   nothing. Built: the outcome comes back on the command's own channel, as a road commit's
   acknowledgement does, and the input manager only starts the notice's watch.
3. *18.3 and the brief, "no sidewalk" as a reason a parcel stays empty*: the cut offers no free
   parcel beside a street side without a sidewalk. With the sidewalk removed after the paint,
   the store makes the block again and the parcels on that side go; on a street of large land
   the whole painted entry goes. No test town gave a free parcel refused `NoSidewalk`; the words
   are tested alone.
4. *Silent: a land use with no building in the enabled packs.* `query lots` gives its parcels
   no row, so no reason; the line shows nothing, as the palette already greys the land use.
5. *Silent: "the most blocks a 100 m brush can touch".* The roads hold the brush to the block of
   each stamp, so one press touches one block; the record measures drags along and across the
   streets.
6. *Silent: where the rest is decided.* In the tool script (`REST_S`), as the pointer's other
   timings are; Rust decides what is cut and drawn.

**Decided for review.**

1. The rest time, 0.3 s, and the preview shown only at rest (above). Other options: 18.5's (a),
   every move (a cut per move off the core and an upload per move), or (b) on release only.
2. A previewed chunk is laid whole (its other blocks' standing parcels with the touched blocks'
   new ones), so it is the commit's mesh byte for byte and nothing hides parts of a mesh; the cost
   is the laying of whole chunks off the core (record below). Other option: lay the touched
   blocks alone and clip them out of the standing meshes.
3. A touched block whose majority stands is cut again from nothing in the preview rather than
   read again from the cache: one more cut off the core, no read of the live cache by the job.
4. Under the core only copies; `blocks_to_count` over the copies off it, since its cost follows
   the gesture's whole preview (the commit's own search, section 19.14's record). Other option:
   find the touched blocks under the core and copy only theirs.
5. The outlines find the paint tool as a sibling (`../PaintTool`), as they find the stream node,
   since the input manager was to change only for the notice. Other option: one connect line in
   `_make_land_paint`.
6. The notice is the gridlock notice's plate in the third row (under the gridlock and the
   stranded-walker notices), 4 s, the same line for an undo and a redo with its verb.
7. The refusal reasons split a building removal's refusal by its journal's day: `NextDay` when
   the day changed, else `BuildingsChanged` or `RoadTakeChanged`.
8. The reason line only with no gesture, on the same rest; nothing for a land use with no
   building (above, 4).
9. `free_parcel_refusal` and the split of `free_land_verdicts` in `allocator/placement/lot_verdicts.rs`,
   a file outside the round's list: the per-parcel read the line needs without running the whole
   city's query.
10. The Godot test reaches a refused road take by taking a building with the no-build flag
    (which keeps no undo record) after the road, not by round R1b's batch, which needs a batch
    commit with a lot's house; the batch's refusal is tested at the core's level
    (`a_refused_undo_says_why_and_an_accepted_one_nothing`). The bulldoze's refusal the same way.
11. `redo_terrain_action_internal` is now the tests' entry only (`#[cfg(test)]`); the thread asks
    `redo_with_outcome`.

**The record of round X1** (2026-12-07; branch `parcel-x1` from `dad878a41`; fresh runs; the
debug test profile for the suite; every Godot run alone in a throwaway profile and project copy
made by `tools/godot_isolated.py` with the branch's debug library, under the run lock, headless
but `parcel_draw_test`, which ran in gamescope's headless backend at 640 by 480; no `SCRIPT ERROR`
in any log).

| Bar | Result |
| --- | --- |
| X1-1, preview equals commit | Met. Rust: `the_parcels_previewed_at_rest_are_those_the_commit_gives` on the grid town (four render chunks) through the game's paint gesture: a 45 m brush of industry that turns the house block's majority (the block cut again by the box split), a block fill of the unpainted middle block, a stroke along a curb, a 30 m brush in a block holding a building's taken land, a spot on a house parcel's rectangle centre (the same polygons, a land use changed) and an erasing fill: every previewed chunk's list (blocks, polygons in millimetres, looks, land uses) equals the drawing's list after the commit, and every other chunk of the town is unchanged by the commit; a change on road land previews nothing. A planted fault (the cut without the changes written) failed it. Godot (`parcel_paint_rest_test`, by pointer events in the game scene on a town of four blocks): a 45 m brush of industry across block NE, a block fill of block NW and a stroke along block SE, each held still mid-gesture: the previewed chunk's mesh arrays equal the standing mesh laid after the release (708, 548 and 832 vertices); a move, and Escape, show the standing mesh again, the same mesh object, and the next rest previews again. A planted fault (the standing mesh not hidden) failed it. |
| X1-2, no hitch | Met (table below): the core is held for the plan 0.046 to 0.120 ms at the median and 0.151 ms at worst, against round T1's paint move (0.014 to 0.092 ms at the median, 0.173 ms at worst; another session, the same machine); the cut and the laying run off the core (0.26 to 1.75 ms and 3.4 to 25 ms at the median); one or two chunks' outlines are uploaded a rest. A first build copied the built land of the blocks' whole world cells with its cell index under the core: 0.199 ms at the median and 0.293 ms at worst for the drag across the streets (a miss), so the copy now takes only the land that meets the blocks' box and is indexed off the core. |
| X1-3, idle is free | Met. Godot: five moves a frame apart plan nothing (Rust's count of plans, the outlines' starts and uploads unchanged); at rest one plan and one mesh a chunk, then nothing over a second with the pointer still; with the tool not chosen a still and a moving pointer plan nothing, and round X0's idle start asserts no plan. The reason line: one read a rest, none over a second still (`parcel_paint_notice_test`). Rust: a plan is made only by the bridge's `start_parcel_rest_preview` (`get_parcel_rest_plans` counts them); the tool's rest is one engine timer. |
| X1-4, refused undo | Met, with the road take's refusal in Godot reached otherwise than by round R1b's batch. Godot (`parcel_paint_notice_test`, Ctrl+Z through the input routing on R1b's parcel town): an accepted undo of the road through the house block shows nothing; half the road drawn again and a building taken meanwhile by the no-build flag, Ctrl+Z is refused (nothing changes) and the line "Cannot undo: the city has changed since the road took the buildings on its parcels" shows once, then goes after its hold; on the town loaded again, a house bulldozed and a building taken so, "Cannot undo: the city has changed since the building was removed". A planted fault (the line not shown) failed it. Rust (`a_refused_undo_says_why_and_an_accepted_one_nothing`): round R1b's refused batch answers `RoadTakeChanged` with the record kept, the same stroke's undo after midnight `NextDay`, the same day `Done` with no line. The other refusals (`CellsTaken`, `ZoningTaken`, `SidewalkInUse`, `Terrain`) go through the same outcome and notice; no test reaches them. |
| X1-5, the reason line | Met for a parcel too small and one too steep, **not met for one whose side has no sidewalk** (no such free parcel exists: above, 3). Rust (`a_resting_pointer_reads_why_a_free_parcel_stays_empty`): on round T3's street town flat and on ground rising 45 % behind it, and on the four-block town with a street side's sidewalk removed either way, the read at every zoned free parcel's rectangle centre finds that parcel and gives exactly the lot verdict `query lots` gives it: none, `noplot` (too small) and `Site(SiteSupportTieInInvalid)` (too steep) among them; a road gives nothing. Godot: on T3's flat street town with the frozen test pack, a rest on each of the 7 zoned free parcels shows Rust's reason for it ("Too small for any building of this land use" on one, nothing on six that can be built) and the line clears when the pointer moves. A planted fault (the line left empty) failed it. |
| X1-6, nothing else moved | Met. `cargo test --lib` in debug: 4,017 passed, 0 failed, 324 ignored (round R1b's 4,011 and 323 with this round's 6 and 1), no expectation changed; the paint's, the drawing's and the book's tests unchanged. Godot, fresh: on the branch's last library `paint_tool_test`, `parcel_paint_palette_test` (one assertion added), `parcel_draw_test` (probes as round T2b's: tint (0.0863, 0.2745, 0.5647), outline (0.9882, 0.9922, 0.9922), unpainted (0, 0, 0), park preview (0.2118, 0.498, 0.2235), first vertex (355.02, 0.149251, 106.715)) and this round's two tests; on the library of step 3 (before the built land's copy was narrowed, which only the preview reads) `zoning_cells_tool_test`, `zoning_road_tool_test`, `road_tool_demolition_test`, `debug_console_test`, `road_lane_edit_test`, `crosswalk_toggle_test`: all passed. |
| X1-7, scope | Met with files beyond the list, each for its part: `core/thread.rs` (the undo's answer), `simulation_node.rs` (its receiver), `system_api.rs` (the undo calls and `take_undo_answer`), `allocator/placement/lot_verdicts.rs` (one parcel's rows), `parcels/book.rs` (one re-export), `godot/scripts/ui/undo_notice.gd` (new), and tests: `tests/global_pool.rs` (the command's new field), `parcel_road_cases/edit_kinds.rs`, `paint_mask/tests.rs` (helpers made visible). No `unsafe`, no dependency, no save change. |
| X1-8, the gate | Clippy's warnings are the branch point's set (13, compared as file and message); `cargo doc --no-deps`: no `missing_docs`, 85 warnings, none in a file this round touched; the debug suite above (294 s wall); the paint's and the drawing's modules with this round's tests 18 passed and 3 ignored in 2.1 s, the parcel module 236 and 23 ignored in 5.6 s. Godot as in X1-6. |

*X1-2, the record* (`rest_preview_record_on_the_benchmark_city`; release test binary of
`1bea38d59`, on the eight performance cores under the exclusive timing lock; the 30,000-resident
benchmark city built in the run, its 630 blocks filled with houses, then the four rests through the
game's paint gesture, 21 samples each; ms, median and worst):

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 $TEST_BINARY \
  nodes::sim::render::paint_mask::rest::tests::rest_preview_record_on_the_benchmark_city --exact --ignored --nocapture
```

| Rest | Texels | Blocks touched | Chunks uploaded (outline vertices) | Plan under the core | Of it: built land | Cut, off | Lay, off |
| --- | --- | --- | --- | --- | --- | --- | --- |
| A 20 m spot in the central block | 338 | 1 | 1 (3,404; 129 kB) | 0.048; 0.083 | 0.024; 0.044 | 0.363; 0.449 | 3.646; 4.458 |
| A 100 m press there | 2,882 | 1 | 1 (3,292; 125 kB) | 0.046; 0.059 | 0.023; 0.036 | 0.259; 0.320 | 3.385; 3.789 |
| Round T1's 600 m drag of a 100 m brush along the block | 11,136 | 2 | 2 (8,892; 338 kB) | 0.086; 0.112 | 0.039; 0.063 | 0.642; 0.740 | 9.022; 9.566 |
| The same drag across the streets | 32,352 | 7 | 2 (6,828; 259 kB) | 0.120; 0.151 | 0.070; 0.092 | 1.747; 1.798 | 25.274; 41.510 |

The plan's other parts: the blocks 0.004 to 0.011 ms, the raster's chunks 0.002 to 0.006 ms, the
standing parcels 0.016 to 0.031 ms at the median; the box and the copy of the changes before the
core 0.001 to 0.026 ms. The roads hold the brush to the block of each stamp, so one press touches
one block, whatever its radius. The laying is a whole chunk's (the standing parcels with the new),
on the background pool; at worst the outlines show 42 ms after the rest. The reason line's read
held the core 0.187 ms at the median and 0.273 ms at worst (the central block's 4 zoned free
parcels after the adoption that told the book the buildings' land, all buildable; 21 samples),
once a rest.

**What the user would notice.** With the paint tool, holding the pointer still for a third of a
second mid-gesture shows the parcels the paint would make, in place of the old ones of those
blocks; moving on shows the old ones again until the next rest, and the release makes them real
(the old outlines show for a few frames until the new ones are laid). A refused Ctrl+Z or
Ctrl+Shift+Z now says why in a yellow line at the top of the screen. Resting on a painted parcel
that nothing can be built on says why beside the paint tool's controls.

**Left to later rounds.** The user's play and choices: the rest time, the preview's look, the
lines' words. A refusal of `NoSidewalk` on a parcel (none reachable today) and Godot tests of the
refusals no test reaches (`CellsTaken`, `ZoningTaken`, `SidewalkInUse`, a redo's `Terrain`).

### 19.28 The visual choices pictured (round X2)

**Round X2 (`PARCEL-11` 11e, 2026-12-07, branch `parcel-x2`, for review).** Side-by-side pictures
of the visual choices of 18.5, 18.8 and 19.23 for the user, who chooses looks from pictures; the
round's picture page holds them. Nothing is chosen and nothing of the game changed: each
alternative was a throwaway build of the one place named below, switched at start-up, and is not
merged. Two choices were dropped on the user's word of the same day, since the tool that zones
land is being replaced by zoning along street frontage: how zoned land is drawn (the 2 m texels at
30 %, softened edges, an outline only, 15 % and 50 %) and how a block's parcels that the zoning
does not reach are outlined (the unzoned look). Below, "zoned land" is land a land use is given
to, whatever the tool.

| Choice | Built today, where | Alternatives pictured | What adopting each would take |
| --- | --- | --- | --- |
| Free parcels | White outlines at 85 %, 2 px (`parcel_outlines.gd` `LOOKS`, the look from `paint_mask.rs` `OutlineLook`) | A tint per parcel, no outline; outline and tint | A tint needs the parcels in the ground mask: a Rust pass per chunk that finds each texel's parcel (pictured on the 2 m texels, so its edges step by 2 m) or 18.5's segment rows for exact edges, the chunk's mask made again when its parcels change, and a shader change in `zoning_ground.gdshaderinc`. No save matter. |
| Built parcels | Quiet outlines, near-black at 30 %, 1.5 px (the same two places) | Nothing; a 15 % tint in the land use's colour in place of the zoned land's 30 % | Nothing: the built look's opacity in `LOOKS` (a constant). The tint: the free tint's mask pass and shader change. No save matter. |
| Trees on zoned land | The generator's open rate (`simulation/vegetation.rs` `canopy_accept`, `understory_accept`; the rule's line in `vegetation_api.rs` `generated_candidate`) | A town rate four times the open rate; none | One constant and one branch on the zoning in `generated_candidate`, which then reads the zoning for every candidate, not only inside a stand (`O(log C)` a candidate). No save matter: generated plants are not saved. |
| Hedges | Along the building's own rectangle (`allocator/yard.rs` `yard_hedge_rows`, the lot from `width_cells` and `depth_cells`) | Along the parcel's lines | Hedge rows planned from the built parcel's polygon (pictured: on the parcel's box in the building's frame, which is the parcel for the four-sided parcels shown; a polygon of more sides needs rows on its edges, `PARCEL-13`'s kind of work). Touches saves: hedge modules are saved yard records; no format change, but a city saved before keeps its rectangle hedges. |
| Zoned land with no building yet | Opened (stand off) from the moment it is zoned (the same rule's line) | Wild forest until built: open only on built parcels | A rule change in `generated_candidate`, the patch snapshot (`VegetationPatchInputs::take`) carrying the built parcels it meets, and the vegetation patches bumped when a building is placed or released. As pictured, park and keep-empty land, which hold no building, also keep their stand. No save matter. |
| A small building on a large parcel | At the first place, against one side line (`parcels/place.rs` `place_site`, through `rect.rs` `rect_fit`) | Centred along the frontage in the slack of the first gap that holds it | One more step over the search's intervals for the placement only (where a free parcel's land use is read is unchanged), and section 6's sentence changed. Touches saves: the placing rectangle is saved; no format change, but a city saved before keeps its buildings' places. |

**The scenes** (specs, jobs and commands with the round's picture page): a town of six blocks of
the street scene's 512 m world, each zoned whole (houses, shops, industry, a park, houses, row
houses), with frozen test pack buildings on some parcels: houses on single parcels, a grocery, a
food factory and a row house on joined plots of two parcels, a kiosk and a pharmacy, and level-2
houses that author hedges; the same town on a 5 % slope for trees, hedges and land left wild. Near
views about 60 m from their target, far views about 400 m, 11:00, clear sky, 1920 by 1080.

**Found in the pictures.** Built today against no built outlines: 1.1 % of the near view's
pixels differ (at most 76 of 255) and 0.6 % of the far view's; the quiet outlines are hard to
see. The town rate shows few more plants than the open rate in these views (5.6 % of the near
view's pixels, 3.0 % of the far view's). Every other pair differs plainly.

**The tools, extended** (kept): `metrum-game` `place_parcel` takes `"joined": true`, the plot
growth gives the asset at that free parcel (`free_land_plot`), so a scene can put a row house or a
factory on a joined plot; stills jobs take `"parcels": true`, which shows the parcel system's
drawings as its tool shows them and waits for both to land before each still, and `"env"`, set
for every `metrum-game` call and the Godot launch ([`agent_tools.md`](agent_tools.md#stills)).

**The record** (fresh): with no switch set, the alternatives' build draws all 13 built-today
stills of the town, the slope and the partly zoned scene bit for bit as a build of the tools'
commits alone (`tools/game.py stills diff`: 13 of 13 identical). Every rendered run was isolated
(`tools/game.py stills shoot`: a throwaway profile, a headless compositor, the run lock and the
exclusive timing lock, a timeout).

**Decided for review.** The tint per parcel is drawn in the land use's colour at 40 %, lighter and
darker by the parcel's place in its block's cut so that neighbours differ; the town rate is four
times the open rate; hedges on the parcel's lines use the parcel's box; land left wild keeps the
stand on park and keep-empty land too; the centred building is centred in the first gap that
holds it.

---

## 20. Zoning by frontage

**Status (round Z0, 2026-12-07): a design for the user's review; nothing is built.** The user
played the paint ([section 2](#2-what-the-player-does)) and found it the wrong tool for land uses:
a block is cut whole by one land use, so commercial paint lands on house-sized parcels; the brush
and the road-side stroke read as a block fill; paint behind the parcels does nothing; a parcel is
zoned or not by an invisible centre point; paint in one place changes the cut in another. This
section replaces the paint's three gestures for land uses with zoning by street frontage. Once
the user accepts it, sections 2, 18.4, 18.5 and the paint's parts of 19 are marked as superseded
by it; until a round builds it they describe the game on the branch. The kernel (sections 6 to 12)
is not changed: this section chooses what it is given. Statements about today's code name the
file and routine (paths under `rust/src/` unless they start with `godot/`). What was tried on the
kernel is in [20.12](#2012-tried-on-the-kernel); choices made without the user, risks and the
user's questions in [20.13](#2013-risks-decided-for-review-and-questions).

### 20.1 What the user decided (2026-12-07)

| # | Decision | Held in |
| --- | --- | --- |
| 1 | The player marks a stretch of a road side with a land use, and that stretch defines the land that is parcelled: from the curb back to a depth, between straight lines at its two ends. | 20.2, 20.3 |
| 2 | The land use is chosen first, then the drag: parcels of that land use's size appear at once. No empty parcels given a type afterwards. | 20.6 |
| 3 | Each stretch is cut with its own land use's profile; land uses in one block do not interfere. | 20.3 |
| 4 | Rezoning is the same drag with another land use: free parcels there are cut again, buildings stay (today's grace). Erase and keep empty are the same drag. A click in a block zones every side of the block, as a gesture of its own (8). | 20.5, 20.6 |
| 5 | A click that only changes the land use, between land uses that share a cut, recolours the parcel; nothing moves. Across cuts it is the drag. | 20.6 |
| 6 | It replaces the paint tool's three gestures for land uses. | 20.6, 20.9 |
| 7 | Later, as an option: the player sets the depth by pulling back after the drag; the number and width of plots stay the profile's. Room is left; nothing is built. | 20.10 |
| 8 | Only the marked stretch is zoned and parcelled; the rest of the block's frontage and the land behind it stay without parcels. Zoning a block's sides at once is a separate gesture with its own tile. | 20.3, 20.6 |
| 9 | Parks are dropped from the tool. | 20.7 |

Earlier decisions stand: shipped assets as they are, profiles in force, a building on a whole
parcel or a joined plot, residential medium on the houses' cut, free parcels previews until built,
built parcels never move, no switch between the old system and this, `PARCEL-12` only on the
user's word, Ctrl+Z takes back any edit, GDScript thin, determinism, the performance rules.

### 20.2 The model: what is stored

Three stores were weighed. A stretch is "a land use on a part of one road side".

| Event or need | (a) The ground raster kept, a drag writing a band, the frontage read back | (b) Intervals on a block's street sides, keyed by the sides' keys | (c) Lines on the ground, matched to street sides by geometry |
| --- | --- | --- | --- |
| A road split by a node on its other side; a joint made or dissolved; a road drawn the other way | Unchanged | Unchanged (3.9's keys) | Unchanged: the curb stays on its line |
| A new street into the zoned side | The rest stays on both sides | The side's keys change at the new node: the stretch matches no side unless the road edit re-keys it, which makes road edits writers of zoning and road undo its restorer | The rest stays on both sides: each block matches its part |
| Two nodes merged | Unchanged | The alias changes a key: the same re-keying | Unchanged |
| A road removed and drawn again in the same place | Comes back | Lost unless both end nodes survived | Comes back |
| A road moved by an in-place edit (a lane added, a handle moved) | Kept while the curb stays in the band | Kept; positions measured from the side's start slide along a changed curb | Kept within 4 m (below); beyond it the stretch zones nothing until a curb comes back |
| Save | 32 KiB per 512 m chunk touched | Small rows | Small rows |
| Undo | The texel journal, as today | Zoning steps, and road steps that re-keyed | Zoning steps only; no road edit writes a line |
| Exactness | Ends fall on 2 m texel lines; at a sharp corner a band reaches the next street's curb | Exact | Exact ends; a stated tolerance says which curb a line belongs to |
| A depth per stretch (decision 7) | No place for it | A field | A field |

**Chosen: (c), lines on the ground.** It keeps the rule of 2026-12-05 that zoning lives on the
ground and no road edit writes it, so road edits, their undo and the save stay as they are, and it
is exact where (a) is not. (b) would make every road edit that splits or merges a zoned side a
writer of zoning.

**A frontage line** is what a gesture stores.

| Field | Is |
| --- | --- |
| `id` | From the book's counter, never reused: ascending id is the order the lines were drawn in. |
| `value` | 1 to 9 a land use (`LandUse` ids, `parcels/land_use.rs`), 10 keep empty, 0 erase (unzones what it covers). |
| `points` | Two or more world lattice points in millimetres: the stretch's two ends on the curb and the curb's vertices between them, as the block's outline had them when the line was drawn. The land lies on the left of each segment. |

The book holds them in id order with a cell index of their boxes grown by 4 m, per 512 m world
cell, as it indexes built parcels (`book/built.rs`, `BuiltParcels::in_box`). No new spatial
structure.

**What a line zones** (integers only; `T` = 4,000 mm):

1. A segment `p -> q` of a line and a street edge `a -> b` of a block *run together* when their
   directions differ by at most 45 degrees: `dot > 0` and `|cross| <= dot`.
2. Where they run together, the points of the edge within the segment's extent
   (`0 <= dot(x - p, q - p) <= |q - p|^2`) and within `T` of its line
   (`cross(q - p, x - p)^2 <= T^2 |q - p|^2`) are zoned by the line: one interval of the edge, its
   ends exact fractions, each put on the side as a length along it (the edge's start on the side
   plus the fraction of its rounded length, rounded to the nearest millimetre: the lengths of
   section 7.2).
3. A line's intervals on one side are joined across gaps shorter than `T` (a curb resampled since
   the line was drawn leaves gaps of centimetres between two segments' parts on a bend).
4. At each place of a side, the line of the greatest id that zones it gives the value; erase or no
   line: unzoned.

`T` is more than a curb moves when a lane is added to its side (3.5 m) and less than the 10 m
between the two curbs of the narrowest street with sidewalks; the facing curb runs the other way
and is never zoned, and roads alongside each other are refused ([`roads.md`](roads.md#roads-alongside-are-refused-round-js5d)),
so no other curb runs the same way within `T`. **Bound:** `O(e l)` for the `e` street edges of a
block and the `l` segments of the lines in its world cells, then `O(k log k)` for `k` intervals.

**What a gesture writes.** A drag writes one line, the block gesture one line per run of each of
the block's sides that is not kept empty, the recolouring click one line per part of the parcel's
frontage ([20.6](#206-the-tool)). Each new line takes the next id. Of the older lines that the new
ones cover in part, every one that then zones nothing anywhere is dropped; a new erase line that
hides nothing is not kept. The step's undo record holds the new lines and the dropped ones: undo
takes the new lines out and puts the dropped ones back under their ids, redo the reverse; the
counter does not go back. The store only grows by what the player draws, and a street rezoned
over and over keeps one line.

**When its road goes and comes back.** A line under a removed road zones nothing, has no parcels
and is not drawn, and stays stored; a road drawn again along the same curb (within `T`, the same
way) is zoned again, with the same parcels where its blocks are the same. A road moved by more
than `T` leaves its zoning behind on the ground the same way. A new street into a zoned side cuts
the stretch: the part under the new road land is in no block, and each block on either side keeps
its own part.

**The save** (format 136, one step from 135: `save/schema.rs`, `save/parcels.rs`).
`parcel_paint_chunks` goes. New: `parcel_lines(line_id PRIMARY KEY, value, points BLOB)`, the
points as little-endian `i64` pairs. `parcel_state` gains `next_line_id`. `parcel_built` (its
`land_use` as today), `parcel_blocks` and `parcel_supply_owners` are unchanged. A load refuses a
line of fewer than two points, a segment of no length, a value above 10, an id at or above the
counter or a point off the world. Nothing derived is saved.

### 20.3 The cut

**The unit stays the block** of the store: one cut, one cache entry and one key range per block
([19.4](#194-free-parcels-as-a-cache), [19.5](#195-ids-keys-and-seeds)); a free parcel's key stays
`free_parcel_key(block key, polygon)` (`book/free.rs`). A block with no zoned land use has no
entry. What the block maker gives is unchanged.

**A cut** is a profile in force; land uses whose profiles in force are equal share it
(`LandUse::profile_in_force`, `ProfileName::in_force`, `parcels/land_use.rs`). Today there are four:
houses (residential low and medium), city (residential high, commercial medium and high), shops
(commercial low) and industry (industrial low, medium and high). By the profiles in force
residential high shares the city cut, so decision 5's recolouring works between it and commercial
medium and high too.

**The cut of a block**, in this order:

1. **The curb is split** at the ends of the zoned intervals ([20.2](#202-the-model-what-is-stored)):
   each end is the point at its length along the side by section 7.2's rule (the fraction of the
   edge, inward rounding), so the new vertex lies on the edge or within the rounding inside it.
   *As built (F1):* at the ends of each cut's runs only; two land uses of one cut side by side are
   one run and get no vertex between them, so a recolouring moves no parcel (20.14).
   *As built (F1b):* a split whose place falls within a built parcel's frontage (between two
   neighbouring vertices of the parcel on that curb edge, within the lattice rounding) is made
   at the nearer of the two, the first on a tie: the inward rounding would put the vertex inside
   the parcel, whose curb edge runs nearer the curb. Two ends taken to one corner leave a piece
   without length, dropped. Then each vertex of a built parcel that the split outline leaves
   outside it, within the lattice rounding (squared distance at most 2 mm2), is put on its
   nearest edge, the piece split there in two of the same run. A block zoned whole is not split,
   and nothing moves.
2. **The cuts are made one after another**, in the order of each cut's least land-use id:
   houses, city, shops, industry. For each cut with frontage zoned with one of its land uses:
   1. *Its copy of the block.* The outline of step 1. A piece of street edge zoned with a land use
      of this cut stays a street edge; every other piece of street edge becomes a land edge marked
      *unzoned curb*. Curb returns, land edges and dead-end flags are the block's. Each run of this
      cut's street pieces within one side is a side, with that side's dead-end flag; a run's end at
      the side's end takes the side's key, any other end the key `mix(mix(x) ^ y)` of its point in
      the block's frame, as a region's side does ([section 9.1](#91-strips), step 5). The block's
      built parcels and taken land as today (`book/free.rs`, `with_built`).
   2. *Its land.* The strips are given the copy whole; they stop at their depth. The box split is
      given the copy's land within the reach of its street edges by [3.10](#310-deep-blocks-under-the-box-split)
      (`blocks/reach.rs`, `roots_of`), for large land too when the copy has unzoned curb, with one
      change: where a frontage stops at unzoned curb its apron ends square, with no quarter circle
      (`large.rs`, `street_shapes`, lays one only where the curb goes on in a land edge of the
      block itself).
   3. *Less the earlier cuts.* From the land of 2 are taken, for every earlier cut, its **claim**
      and its free parcels, and every built parcel or taken land that shares area with an earlier
      claim. A box split's claim is its land of 2. The strips' claim is the land within the
      profile's depth (40 m) of the copy's street edges: the shapes of [3.5](#35-large-land), step
      2, at that depth, square at unzoned curb, and where a run reaches its side's end at a curb
      return, the strip of its last edge produced through the corner by the depth, up to the next
      street's curb. Each parcel taken out is widened by the seam of 3.5 (the parcel and the seam's
      hull of each of its edges) and the edges along it are labelled, not thinned, as 3.10 joins a
      built parcel; so the overlay's rounding cannot make two cuts' parcels overlap. *As built
      (F1b):* the take-out seam is 5 mm on each axis, not 3.5's 2 mm: wider than the overlay can
      move a crossing (the bound of 20.14, round F1b). A built parcel this cut keeps (one no
      earlier claim holds) is taken out of the clip exactly, not widened, the earlier free parcels
      taking precedence; its edges are labelled, and the roots are made to hold it whole (3.10).
      *As built (F1c):* a kept built parcel's edge can run within a millimetre of an earlier
      cut's parcel (a strip's side line or rear made on the built parcel's edge, 7.3 step 7), and
      there the land has no seam: the overlay's rounding of a crossing on that edge took the
      root's edge up to 0.34 mm into the earlier parcel by its vertex. Each vertex of a polygon
      the land was kept off (an earlier cut's free parcel, a built parcel in an earlier claim)
      that a root's outer ring holds strictly inside is put on the ring's nearest edge
      (`reach::kept_off_put_back`), so the ring passes through it and the parcel's edges stay
      on its far side.
      Land whose
      outline then fails the exact test, or whose hole no line cuts, gives this cut no parcels in
      that block (counted). *As built (F1c):* so does a copy with unzoned curb whose roots
      cannot be made with nothing taken: given whole, as 3.10 gives a block, its land would
      front on curb its cut does not zone (test block `a5f20824c7459573`, shops on the middle
      half of every side: 44 parcel edges on unzoned curb).
   4. *The kernel cuts it*: `split_block` per root, the box split's tree kept (`box_split_tree`), as
      `paint/zone.rs`, `cut_painted`, cuts today.
3. **Each parcel's land use** is the land use of its cut with the most zoned frontage along it
   (its edges on the copy's street edges by the frontage rule of section 6), a tie to the lower id.
   A built parcel's is the land use of any cut with the most zoned frontage along it on the
   block's street edges; none when it has none.
4. **The entry**: the cuts' free parcels in the order of the cuts, then the built parcels, with
   keys and trees as today.

**A block zoned wholly with one land use gives today's parcels exactly.** Step 1 splits nothing
(every interval is a whole side), the copy is the block with its own sides and keys, and step 2.3
takes nothing: the kernel is given today's input, byte for byte. Tried on the 299 test blocks
([20.12](#2012-tried-on-the-kernel), 1). A closed block keeps 3.10 as today and large land wholly
zoned is given whole, as today. The prototype's pinned results and the counts of section 2's
table therefore stand for such blocks; they are checked again by cutting every test block and the
benchmark city's blocks zoned whole with each land use against the recorded hashes (round F1).

**Worked examples.** Metres; `x` east, `y` is world z. A block of four two-lane streets with
1.5 m sidewalks, their centre lines on `x = 0`, `x = 160`, `y = 0` and `y = 120`: the curbs are
`x = 5`, `x = 155`, `y = 5` and `y = 115`, each corner a curb return of 2 m radius in four chords.
The south side runs from (7, 5) to (153, 5), 146 m; the east side from (155, 7) to (155, 113),
106 m. Each example is a run of the scratch test of 20.12 with these coordinates; the block
maker's own returns are sampled finer.

1. *Part of one side.* Houses from 30 to 100 m along the south side. The curb is split at
   (37, 5) and (107, 5); the strips grow from that piece alone and end at standing walls square to
   the curb (a moving edge meeting a standing one at 135 degrees or more, 7.3 step 2): three
   parcels, `x` 37 to 61.4, 61.4 to 80.8 and 80.8 to 107, each from `y = 5` to `y = 45`. The rest
   of the block has no parcel. Shops from 30 to 100 m along the east side instead: two parcels,
   `y` 37 to 61.3 and 61.3 to 107, each from `x = 94.5` to the curb (60.5 m, the reach), square
   at both ends.
2. *The user's case: houses along the south street, shops along the east street*, the west and
   north unzoned. Houses first: six parcels along the south curb, `x` 7 to 32.5, 32.5 to 57.7,
   57.7 to 81.9, 81.9 to 106.1, 106.1 to 133.6 and 133.6 to 153, 40 m deep. The corner parcels
   take their curb returns and end at `x = 7.4` and `x = 152.6`, 2.4 m short of the unzoned or
   shop curb (the standing wall at the return's end). The houses' claim is `y` 5 to 45 from the
   west curb to the east curb. Shops: the east band (`x` 94.5 to 155) less that claim: two
   parcels, `y` 45 to 69.3 and 69.3 to 113 (with the north-east curb return), both from
   `x = 94.5` to the east curb. **The line between them** is `y = 45`, the houses' rear, from
   `x = 94.5` to the east curb; the strip `x` 152.6 to 155, `y` 7.5 to 45 along the east curb is
   in the houses' claim and in no parcel. Of the shops' 106 m, 68 m front shop parcels.
3. *The corner.* At a corner between two cuts the earlier cut takes it (houses before shops): its
   claim reaches the other street's curb, as in example 2. The player who wants a shop on the
   corner stops the house stretch short of it: the shops' band then reaches the south curb there.
   Between two stretches of one cut, today's corner rule holds (the outranking side owns,
   7.3 step 5; the box split has none). With the shops first the six houses of example 2 become
   three (`x` 7 to 81.9) and the shops take the corner, 60.5 m along the south street: the reason
   the strips go first ([20.13](#2013-risks-decided-for-review-and-questions)).
4. *Strips beside box split on one side.* Houses on the first 73 m of the south side, shops on
   the rest: houses `x` 7 to 32.5, 32.5 to 58.6 and 58.6 to 80; shops `x` 80 to 106 and 106 to
   the south-east return, from the curb to `y = 65.5`. The line between them is the stretch end,
   `x = 80`, from the curb to `y = 45`; above `y = 45` the shops reach `x = 80` too, since the
   houses claim nothing behind their rows.
5. *A box-split stretch's land* is the reach of its own frontage, 60.5 m, square at its ends and
   carried round a curb return to the next street's curb at a corner (3.10's cut of a return to its
   street), less what earlier cuts took. Against a neighbour of a later cut it is bounded by
   nothing: the later cut takes what is left.
6. *Unzoned frontage* gives no parcel and moves nothing: in every copy it is a standing land edge.
   It shapes its neighbours only as the block's edge does: a strip ends square at it or slides
   along it under 135 degrees, and a box split's land stops at its line.
7. *Two rows facing.* Houses along the south and north streets alone: six parcels on each, both
   rows 40 m deep (`y` 5 to 45 and 75 to 115); the land between, `y` 45 to 75, and the west and
   east frontage have no parcel.
8. *Large land* is cut as a closed block: the same copy, the same claims; its box split is given
   the reach of its zoned frontage when some of its curb is unzoned. A stretch can run on across
   a world cell's line into the next block of large land; each block matches its own part.
9. *A deep block*: the strips stop at 40 m and the box split at the reach; the land behind is
   in no parcel (decision 8).
10. *A dead end*: a dead-end side is zoned like any other; a run within it keeps the dead-end flag
    (drive-width frontage, one boundary at half its length, 7.3 step 6). The drag follows the
    curb round a cap ([20.6](#206-the-tool)).
11. *A stretch too short for one parcel* (shorter than the cut's `W`, or left without room by an
    earlier cut) is stored and zoned and gives no parcel; it is drawn as its curb line. The drag
    refuses a stretch shorter than `W`.

**Keys and edits.** A run's keys come from the block's side keys and from the stretch ends'
points, so an edit of the zoning changes the keys only of the runs whose ends moved, and a road
edit changes the keys 3.9 says. A run's ends are set by its cut, not by its lines: two lines of
residential low and medium side by side are one run of the houses' cut, so recolouring moves no
parcel. The free parcels' hashed widths move only from the side of a run whose end moved (7.2's
widths are hashed from both ends to the middle).

### 20.4 What is kept of the kernel's guarantees

| Guarantee | Kept by | Proved by |
| --- | --- | --- |
| No overlap, within a cut | The kernel, unchanged | Both checks on every cut's own result, as today |
| No overlap, between cuts and with built parcels | Step 2.3: earlier claims, earlier free parcels widened by the take-out seam (5 mm, wider than the overlay's bound), built parcels in earlier claims taken out; kept built parcels taken out of the clip exactly and held whole by the roots (round F1b); the kept-off polygons' vertices a root holds put on its ring (round F1c) | The exact overlap test and the slab check on every pair of the block's parcels across cuts (new); the seam shift measured on every later cut's part against the bound |
| Nothing outside the land | Each copy lies inside the block (inward rounding); each root inside its copy once F1 rounds the overlay's crossings on the outline inward | The inside test and the slab check against the block's own outline, not the root's (new: [20.12](#2012-tried-on-the-kernel), 2, found today's reach rule failing it) |
| Exact integers | Lines, matching and copies are integers; the kernel as today | As today |
| Both checks | Unchanged | Run on every sweep of 20.12, made tests |
| Built parcels byte for byte | Built parcels are inputs; none is cut or moved; one in an earlier claim is taken out of later land, not changed | Every built parcel of a block in the entry equals its record, in every sweep with built parcels |
| Order of work independent of threads and of edits | Blocks cut in parallel, installed by key (`FreeParcels::recount`, `book/free.rs`); the cuts in the fixed order; lines by id; no cut reads another block | The determinism test of section 13, item 6, on blocks with two cuts; the same lines added in two orders of ids give the same entry where no line overlaps another |
| Cost follows the edit | A gesture changes the blocks its lines match (by the lines' cell index); a road edit the store's changed keys, matched again | The counters of 19.4 at three backgrounds, as W2 |
| Joined plots | Within one cut, as today. A plot may span two stretches of one land use that touch (one run); never two cuts (an earlier cut's parcels are not land of a later one) | 10.1's and 10.2's tests on copies with two runs |
| Question 15 | Within a cut as accepted. Across cuts a later cut reads only the earlier claims and the earlier parcels outside them, so a region's re-cut changes later parcels only where an earlier parcel stands outside its claim | Measured in F1 on generated blocks with two cuts |
| A block zoned wholly gives today's parcels | Step 1 splits nothing and step 2.3 takes nothing | 598 of 598 ([20.12](#2012-tried-on-the-kernel), 1); then the recorded hashes |

New sweeps for F1: the patterns of 20.12 on the 299 test blocks, on the generated blocks of
section 13, item 3, and on the benchmark city's and the town with bends' blocks from the block
maker, each with a third of the parcels built and then rezoned across cuts.

### 20.5 Rezoning and the life of a building

- **Within a cut** (residential low to medium; commercial medium to high; residential high to
  commercial medium): the copy and the cut do not change; each parcel's land use is read again.
- **Across cuts**: the free parcels on the stretch are cut again by the new cut, in its order;
  built parcels stay. The old cut's run is shorter, so its parcels near the new end change; the
  rest of its run keeps its widths (hashed from its other end).
- **Erase**: the stretch's free parcels go; built ones stay.
- **A building whose stretch is rezoned or erased**: its built parcel's land use is read as step 3
  says (the most zoned frontage along it). One its asset is not accepted by starts today's grace
  (`allocator/lifecycle.rs`, `compatibility_expired`, three days), and the land use read back ends
  it, as round G3 built it for the paint ([19.24](#1924-as-built-round-g3)). The read stays where
  it is: `allocator/parcel_land.rs`, `painted_land_use`, reads the texel at the centre of the
  building's rectangle, and that texel now holds its parcel's land use ([20.8](#208-drawing)).
- **A road edit through a stretch** writes no line. The store's changed blocks are matched and cut
  again; land under the new road is in no block; a built parcel the road covers is taken by
  round R1's rules ([19.25](#1925-as-built-round-r1)); undo gives the blocks back and with them the
  same zoning.

### 20.6 The tool

It takes the paint tool's tile and place in the Zoning palette ([19.18](#1918-as-built-round-x0));
the cell tools stay. Rust decides every line, end and parcel; the script passes pointer events and
draws what Rust returns. Preview equals commit: both are the same pure function of the lines the
gesture would write.

| Control | Is |
| --- | --- |
| Values | The nine land uses (unstocked ones greyed as today), keep empty, erase. No park. |
| Street (the default) | The drag and the click below. |
| Block (its own tile) | A click inside a block writes one line per run of each of its sides that is not kept empty (decision 8). |

| Event | Street |
| --- | --- |
| Hover | The road side a press would take is drawn as a line along its curb; the parcel under the pointer is outlined, with its land use, and the reason a zoned free parcel stays empty (round X1's line). |
| Press | Picks the **run**: the street edge nearest to the press (exact squared distances, the first in outline order on a tie) among the blocks near it, and its side, followed through a dead end's cap and across a world cell's line into the next block, up to a curb return or a land edge. One run per drag. |
| Move | The cursor is put on the run at its nearest point; the stretch is the curb between the press's place and the cursor's, whichever way. An end within 3 m of the run's end or of a parcel's frontage end there is put on it (the nearest; the smaller length on a tie). The stretch is drawn live as a line in the value's colour, and the parcels the commit would give in place of the touched blocks' parcels. |
| Release | Commits one line ([20.2](#202-the-model-what-is-stored)) as one undo step. A land use's stretch shorter than its cut's `W` commits nothing and says why. Erase and keep empty have no least length. |
| Click (press and release within 1 m) | On a parcel of a land use that shares a cut with the chosen one: one line per part of the parcel's frontage, which recolours it (decision 5). On a parcel of another cut: nothing, and the line says "drag along the street to rezone". Elsewhere: nothing. |
| Escape, right-click, a change of tool or value, a release over the interface | Cancel, as the paint's today ([19.15](#1915-as-built-round-t1)). |
| Ctrl+Z, Ctrl+Shift+Z | The shared undo and the redo, as the paint's. |

The parcels of the touched blocks are cut off the core as round X1 built it (the core held only to
copy the lines and the blocks), at every move with one cut in flight; X1's rest of 0.3 s is the
fallback if that is slow.

*As built (F3, [20.16](#2016-as-built-round-f3)):* the press copies under the core what the moves
read (the blocks near the run, the lines, the built land, the standing outlines of their chunks,
the run's parcels for the snaps); a move takes no core. The run follows a side across any cut of
the land (a world cell's line or a hole cut) where another block's street side begins within 2 mm
of its end, the same way; the blocks near a press are those within 50 m of it, and a press with no
street edge within 50 m takes nothing. Hover, the value tiles and the Street and Block tiles'
looks are round F4's; the paint tile's two controls are Street and Block.

*As built (F4, [20.17](#2017-as-built-round-f4)):* the hover draws the run a press at the pointer
takes (the press's own pick) or, with Block, the lines the click writes, and outlines the parcel
under the pointer with its land use and "free" or "built"; it asks the core under a try-lock, at
most once a frame, and lays nothing when the answer did not change. A press that takes nothing
says why. The drag's status line gives the value and the stretch's length ("12 m of at least
23 m" when short); an end on a snap place is marked across the curb; the release says what it gave
in one line. The values are the nine land uses, keep empty and erase, each with a one-line tooltip
from Rust; no park. Escape and right-click end the drag and keep the tool.

### 20.7 Keep empty; parks dropped

**Keep empty** is a value of a line like a land use: no parcel fronts on it (in every copy it is
unzoned curb), the block gesture writes nothing over it (as block fill leaves it today), it takes
no land from its neighbours, and it is drawn as its curb line. It replaces today's "Free" parcels.

**Parks are dropped** (decision 9). The paint's park value (code 11 of `paint/value.rs`), its tile,
its colour (`nodes/simulation_node/paint_api.rs`, `paint_colour`) and its open planting (round T3's
rule read park as painted land, `vegetation_api/painted_land.rs`) go with the paint; the new tool
has no park value, gesture, storage or drawing. Parks remain a later, separate track (`PARCEL-14`),
which this design does not touch.

### 20.8 Drawing

The default to build; the options are the user's from pictures later (section 18.5):

- **Free parcels**: a tint in their land use's colour and today's outlines. The tint goes through
  the paint's ground texture as round T2 built it (`nodes/sim/render/paint_mask.rs`,
  `renderers/parcel_paint_overlay.gd`), its source now the **zoned-land raster**: the raster type of
  the paint (`paint/raster.rs`) kept as a derived product of the book, each 2 m texel holding the
  land use of the parcel whose polygon holds its centre (the row scan of `paint/scan.rs`), written
  when a block's entry changes and never saved. Edges are those of 2 m texels under the exact
  outlines; the segment rows of 18.5 stay an option.
- **Built parcels**: today's quiet outline.
- **Zoned frontage**: while the tool runs, each line's zoned frontage as a line along the curb in
  its value's colour, keep empty included: what shows a stretch that has no parcel.
- **Unzoned frontage**: nothing.

*As built (F4, [20.17](#2017-as-built-round-f4)):* the zoned frontage is a line per zoned piece of
each block's zoning, in its value's look (keep empty dashed), laid in the chunk's outline mesh and
revised with it; a block zoned only with keep empty has no cache entry, so its pieces are matched
when its chunk is planned. The previewed chunks of a drag carry the lines the release gives.

The same raster serves two readers unchanged: the vegetation's rule (`vegetation_api/world.rs`,
`painted`; `painted_land.rs`, `painted_at`, `paint_window`) now opens stands on zoned parcels, and
the lifecycle's read above. A block's entry changing bumps the vegetation patches whose squares
hold a texel whose value came or went (`bump_painted_patches`, today fed by a gesture's texels).

### 20.9 What of today's code stays, changes and goes

| Module | Stays | Changes | Goes |
| --- | --- | --- | --- |
| `parcels/paint/raster.rs`, `scan.rs` | The raster and the row scan | The raster becomes derived (20.8) | Its save |
| `paint/brush.rs`, `fill.rs`, `stroke.rs`, `roads.rs`, `change.rs`, `session.rs` | `fill.rs` `block_at` (the block gesture's pick); `stroke.rs`'s curb places (`CurbPos`, the nearest-point rule) move to the drag | | The brush, the dead band, road land for the brush, the stroke's band, the paint session |
| `paint/value.rs` | | | Park; the paint values give way to line values |
| `paint/zone.rs` | `cut_painted`'s shape (roots, trees, centres) | The cut by lines and copies (20.3) | `count_block`, `PaintCounts::majority`, `blocks_to_count`, `rect_centre_texel` |
| `blocks/reach.rs`, `blocks/large.rs` | Everything | A depth for the claim and square ends at unzoned curb (`ring_shapes`, `street_shapes`); the roots' crossings on the outline rounded inward (20.12, 2) | |
| `book/free.rs`, `book.rs` | The cache, keys, trees, `plot_for`, `with_built` | Entries made from lines; `note_paint` becomes the lines' step; the derived raster written | Counts |
| `nodes/sim/paint.rs`, `simulation_node/paint_api.rs`, `core/snapshot.rs`, `sim/undo.rs` | The undo record's place (`ParcelPaint`) | The session draws lines; the bridge's calls (begin, move, commit, cancel, click, block) | Texel previews |
| `godot/scripts/tools/paint_tool.gd`, `ui/paint_controls.gd`, `ui/zoning_panel.gd` | The tile, rest timer, hover | Values and the two tiles; gestures of 20.6 | Brush radius, the three paint gestures |
| `nodes/sim/render/paint_mask.rs`, `parcel_draw_api.rs`, `renderers/parcel_outlines.gd` | Mask, upload, outlines | The mask's source; curb lines | |
| `vegetation_api/painted_land.rs`, `world.rs` | The rule and its reads | What the raster means | |
| Growth's scan (`placement/parcel_slot/growth.rs`, `supply/parcel_owners.rs`, `placement/lot_verdicts.rs`) | Reads `cut.zoned` as today | | |
| The lifecycle's grace (`allocator/parcel_land.rs`, `painted_land_use`) | The read | What the texel means | |
| `save/parcels.rs`, `save/schema.rs` | Built parcels, blocks, owners | `parcel_lines`, the counter, format 136 | `parcel_paint_chunks` |
| Road edits (`core/road_edit_plan.rs`, R1) | All | | |
| Agent tools (`game_cli/stage/parcels.rs`, `query/parcels.rs`) | The query, `place_parcel` | `paint` becomes `zone` (`from`, `to` or `block`, `value`) | |
| Tests and fixtures | The kernel's, the blocks', growth's, the save's | Scenarios that paint (`core/scenario/parcel_*_cases.rs`, `debug_parcel_paint_fill`) zone by lines | `paint/tests/`, `sim/paint/tests.rs`, the four Godot paint tests rewritten |

**Thrown away**, by today's line counts: the gestures and session of `paint/` (about 1,300 lines)
and their tests (about 1,700), the park value and the brush's road land; rewritten: the core
session and its tests (about 900), the bridge (about 380), the tool script and controls (about 310)
and the Godot tests of the paint (about 1,200). Kept unchanged or nearly: the kernel, the block
maker, the book's cache and keys, growth, the lifecycle, built parcels and their save, the
drawing's mask and outlines, the vegetation's rule. About 3,000 lines go and 2,800 are rewritten,
against some 38,000 lines of `simulation/parcels/`.

*As built (rounds F2 to F5, [20.18](#2018-as-built-round-f5)):* every item of the "Goes"
column is gone. F2: the raster's save (`parcel_paint_chunks`), `count_block`,
`PaintCounts::majority`, `blocks_to_count`, `rect_centre_texel`, the book's counts. F3: the texel
previews (`preview_masks`), the brush radius and the three paint gestures in the scripts. F5: the
brush (`brush.rs`) and its dead band, the brush's road land (`roads.rs`), block fill
(`fill.rs`: its `block_at` had only the stroke as reader; the Block gesture's pick is
`nodes/sim/paint/run.rs`, `block_at`, since F4), the stroke's band and its curb places
(`stroke.rs`; the drag's own are `run.rs`'s since F3), the paint session (`session.rs`) and its
texel set (`change.rs`, `TexelSet`), the park and the paint values (`value.rs`: the raster holds
a land use or none, `RASTER_CODES`; the colours are read by line value), the palette's preview
entries, and the paint's tests. What stays of `parcels/paint/`: the raster (`raster.rs`), the
row scan (`scan.rs`), the texel change the book nets for the vegetation (`change.rs`,
`TexelChange`) and the store's by-cell offer (`zone.rs`, `PaintBlocks`): 761 lines with the
router and their tests, from 3,060 before F5. The modules and the bridge's calls keep their `paint` names (20.18).

### 20.10 Room for the depth option

A line gains `depth` (millimetres, or none: the profile's). It enters at one place: step 2's copy
of the cut, where a run's street pieces would carry their lines' depth. The strips' depth and a
box split's reach are values of the copy, the claim's shapes take a depth already (20.3), and the
gesture would set it by a pull after the drag. A run whose lines carry two depths would be split
at the change as at a stretch end. The save gains one column. Nothing else changes.

### 20.11 Build plan

One round at a time, two to three hours each, timing level F (`simulation/parcels` is unlisted).
The game on the branch works after each; the user can try the drag after F3.

| Round | Content | Owns | Depends on | Tests and bars | The user after it |
| --- | --- | --- | --- | --- | --- |
| F1 (`PARCEL-09`) | Lines, their matching, the cut by lines (20.3: split curb, copies, claims, taking out, land use by frontage); the reach rule's depth and square ends; the roots' crossings rounded inward | `parcels.rs`, `parcels/frontage.rs`, `frontage/` (new), `blocks/reach.rs`, `blocks/large.rs` | Z0 accepted | Every test block and city block zoned whole: today's hashes; the sweeps of 20.12 as tests, both checks clean, nothing outside, no overlap across cuts; determinism; the cost of a two-cut block recorded | Nothing |
| F2 | The book on lines: the cache from lines, the derived raster, the lines' undo step, the save (format 136), the agent tools' `zone`; the paint's gestures refused | `book.rs`, `book/`, `paint/zone.rs`, `save/parcels.rs`, `save/schema.rs`, `sim/game_cli/` | F1 | A city zoned by lines grows, saves and loads with the same free parcels; the cache equals cuts from nothing after mixed edits; cost follows the edit | Nothing (the agent tools zone) |
| F3 | The drag in the game: the session (drag, block, recolouring click), the bridge, the undo record; the paint tile's stroke and fill call the drag and the block gesture | `nodes/sim/paint.rs`, `simulation_node/paint_api.rs`, `core/snapshot.rs`, `sim/undo.rs`, `tools/paint_tool.gd` (gesture codes only) | F2 | Preview equals commit through the bridge; undo and redo restore the lines; Godot tests of the drag and the block | **Tries the drag, the cut per stretch and the drawing** |
| F4 | The tool proper: values, the two tiles, hover, curb lines, live parcels, snap, least stretch | `tools/paint_tool.gd`, `ui/paint_controls.gd`, `ui/zoning_panel.gd`, `renderers/parcel_outlines.gd`, `parcel_draw_api.rs` | F3 | Godot tests by pointer events; idle uploads nothing | Plays the tool |
| F5 | The paint's gestures, park and their tests removed; sections 2, 18.4, 18.5, 19 marked superseded; the record; pictures of the drawing options | `paint/`, `vegetation_api/`, Godot tests, `docs/` | F4 | The full gate; the F-level timing | Chooses the look |

### 20.12 Tried on the kernel

A scratch test (round Z0, not merged) built the copy of 20.3 from the test blocks' own street sides
and cut it with the kernel's entry points (`strips`, `box_split`, the reach rule's own routines),
checking every result with `check_parcels` per cut and with the exact overlap and inside tests and
`slab_check::check_block` against the block's own outline. The 299 test blocks as closed blocks,
houses (strips) and shops (box split); the `test` profile, 2026-12-07.

1. **Zoned whole, one cut**: 598 of 598 cuts equal to today's (`strips`; `split_road_block`), the
   copy equal to the block's input.
2. **One cut, the middle half of every side** (1,124 sides, 50.3 km): houses 1,948 parcels, both
   checks clean, 93.1 % of the zoned frontage in parcels, 291 sides too short for any; shops 690
   parcels, no overlap, 91.6 %, 250 sides with none, but **118 parcels up to a fraction of a
   millimetre outside the block**. Today's reach rule does the same on these blocks: of 1,179 shop
   parcels, **85 lie outside the land** by both checks (areas of 95 to 12,000 mm2): a root's
   vertices where the overlay crosses the outline are rounded to the nearest lattice point, and a
   parcel on that edge then stands up to 0.71 mm past the curb. The game's blocks on straight
   streets did not show it (round C2); survey outlines do. F1 owns the fix (crossings on the
   outline rounded inward, as 8.4 does).
3. **20 m stretches** at a quarter of every side: houses 876 parcels, clean; shops none (20 m is
   under their `W` of 23.35 m).
4. **Two cuts on alternate sides**, houses first (58.8 km of houses, 41.8 km of shops), the rule of
   20.3: houses 2,207 parcels (90.5 %, as alone), shops 285 (46.9 %; 306 of 498 shop sides have
   none: the houses take every corner and these blocks are small), no overlap across cuts by
   either check, 2 cuts whose land could not be made. Taking out without the claim left L-shaped
   land at corners (example 2 gave one shop of 4,100 m2 instead of two); taking out without the
   seam gave 199 overlapping pairs by both checks; passing the houses as built land to the box
   split gave 801 faults of the kernel's check (built parcels partly outside its land). Shops
   first (the houses then given the shops' parcels as built land, 9.1): houses 1,103 parcels
   (48.2 %) against 2,207, shops 658 (94.8 %). Parcels outside the block by 2's rounding: 129.
5. **Houses and shops on halves of each side**: houses 1,921, shops 324 (37.3 %), no overlap;
   4 cuts whose land could not be made; 171 parcels outside by 2's rounding.
6. **Rezoned with built parcels**: every block cut for houses, every third parcel built (1,184),
   then alternate sides rezoned to shops: with every built parcel of another cut taken out of the
   shops' land, no fault of the kernel's check, no overlap by either check, the built parcels
   untouched, 55 shop parcels, 67 shop cuts whose land could not be made (no parcels), 51
   parcels outside by 2's rounding. The rule of 20.3 (only those in an earlier claim taken out) is
   **not tried**.
7. **The examples of 20.3** are this test's runs, both checks clean.

**Not tried in Z0:** lines matched to real curbs after road edits (the tolerance `T`), the block
maker's blocks (large land, the city, the town with bends), dead ends, joined plots across two
stretches, threads and orders of edits, generated blocks, the cost in release builds. *All tried
in round F1, with its built code: [20.14](#2014-as-built-round-f1).* Times of the scratch
runs (not a measurement): about 0.9 ms a block for houses alone, 1.4 ms for shops alone and
6.5 ms for a block of two cuts with its claims and seams, single-threaded.

### 20.13 Risks, decided for review and questions

**Risks.**

1. *The later cut loses its corners and shallow land.* On small blocks shops kept under half of
   their zoned frontage (20.12, 4). The player sees it in the preview and can leave corners to the
   later cut by stopping the earlier stretch short.
2. *Slivers.* A stretch's end at a corner leaves 2 to 2.5 m along the next street's curb in no
   parcel (example 2); land behind a strips stretch is in none (decision 8).
3. *Land that cannot be made* after taking out: 2 to 67 cuts in the sweeps give no parcels; safe,
   counted, to be watched in F1.
4. *Today's reach rule leaves parcels outside the land* by under a millimetre (20.12, 2). Every
   partial box-split stretch goes through it, so F1 must fix it first.
5. *Cost*: a block of two cuts cost several times one cut (the overlays of the claim and the
   seams); measured in F1 against the edit path's budget.
6. *The tolerance `T`* is not tried on real road edits.

**Decided for review.**

1. Lines on the ground (c), not intervals on keys (b) or the raster (a).
2. `T` = 4 m, a 45-degree direction test, gaps under `T` joined, the latest line wins.
3. The cuts in the order of their least land-use id, houses first; claims and seams between cuts.
4. Keep empty takes no land from its neighbours; the block gesture never writes over it.
5. The drag's run goes round a dead end's cap and across world cell lines; ends snap within 3 m;
   a land use's least stretch is its cut's `W`.
6. A parcel's land use is the most zoned frontage along it.
7. Zoned land is drawn by a derived 2 m raster of parcels, which the vegetation and the grace read
   unchanged.
8. The user first tries the drag through the paint tile's gestures (F3), before the tool's own
   controls (F4).

**Answered by the user (2026-12-07): the design is accepted, each question as recommended.**

1. A road removed and drawn again in the same place gets its zoning back: no road edit writes
   zoning.
2. Parcels are shown live during the drag; the rest is kept as the fallback.
3. At a corner between two land uses of different cuts the houses take it; the player gives a
   corner to shops by stopping the houses short of it.

### 20.14 As built: round F1

**Status (round F1, 2026-12-07, branch `parcel-f1`, for review; Rust and tests only; rounds F1b
and F1c below close most of what F1 left).** Nothing in
the running game calls `parcels::frontage`: the paint tool, growth on parcels and the save are as
before. Round F2 moves the book onto lines.

**What is built.**

- `parcels/frontage/lines.rs`: `LineValue` (erase 0, the nine land uses by id, keep empty 10),
  `FrontageLine` (`id`, `value`, `points` in world millimetres, `depth`: stored and hashed, read by
  nothing, 20.10), and `FrontageLines`: the lines in id order with an index of `(world cell, id)`
  for each line's box grown by `T` (a `BTreeSet`, the book's pattern of `BuiltParcels::in_box`),
  `draw` (next id), `restore` (an undo puts a line back under its id), `remove`, `in_box`, `hash`
  (FNV-1a of the counter and every line in id order). A line is refused with fewer than two
  points, a segment of no length, a point off the world or a depth of zero or less.
- `parcels/frontage/matching.rs`: `match_block` gives a block's `BlockZoning` (per side of the
  block in normal form, its zoned pieces in order), `blocks_of_line` the store's blocks of the
  cells a line's box touches. The rule of 20.2 in integers: run-together by `dot > 0`,
  `|cross| <= dot`; the interval's ends found by halving over whole millimetres with exact tests
  at half millimetres (the band's ends are irrational, so no fraction is formed); joined across
  gaps under `T` per line and side; the greatest id wins, erase and nothing unzoned, neighbours of
  one value joined.
- `parcels/frontage/cut.rs`: `Cut` (the land uses whose profiles in force are equal, named by the
  least of them, made in that order), `cut_block(block, zoning) -> Option<FrontageCut>`: the free
  parcels cut by cut, then the built ones; each parcel's land use; the parts the kernel was given
  (with the box split's trees); each cut's record (its copy, the unzoned-curb flags, the zoned
  length, whether its land could not be made).
- `blocks/reach.rs`: `frontage_land` (the reach rule on a cut's copy: square ends at unzoned curb,
  large land too when it has unzoned curb, less `Taken`: the earlier claims and the polygons
  widened by the seam), `claim_shapes` (a strips cut's claim). `blocks/large.rs`: the shapes' depth
  a parameter (`street_shapes`, `apron_reach`, `cut_return_to_streets`); large land and the reach
  rule pass `APRON_DEPTH_MM`, unchanged.

**Where the design was silent or wrong, and what was written instead.**

1. *Step 1 splits the curb at each cut's run ends, not at every land-use end.* Two land uses of
   one cut side by side are one run (20.3, "keys and edits"); a split vertex between them would
   move the strips' skeleton. Tested: residential low and medium side by side give the parcels of
   the side zoned with one of them.
2. *Built parcels in an earlier claim* are found by the exact overlap test against each claim's
   outer rings; a box split's land with a hole holding a built parcel is not looked into.
3. *A box split's claim* is its land of step 2 after built parcels beyond the reach joined it, and
   the copy's outline when the copy is given whole.
4. *The strips' claim at a corner* (the strip of a run's last edge produced through the corner by
   the depth) is the square `depth x depth` past the edge's end on its land side, made from the
   apron's own integer normal (`apron_reach`), added to the shapes of 3.5 at the depth.
5. *A free parcel with no zoned frontage found* by geometry takes its cut's land use with the most
   zoned length in the block (the sweeps' checks found no free parcel without a land use of its
   cut).
6. *A cut whose roots cannot be made and that took nothing* is given its copy whole, as 3.10 gives
   a block; once something was taken it gives no parcels (counted). Since round F1c a copy with
   unzoned curb gives no parcels either.
7. *A strips cut after another cut* (none today: houses are always first) would be given the
   earlier free parcels as built land (9.1), the one way the strips can keep off them.
8. *The reach rule with built parcels* (3.10) was changed in two places found by the rezoning
   sweeps: an edge of a built parcel along the block's outline lays no seam (a hull's edges two
   millimetres off a long curved curb run were snapped onto it by the overlay, cutting the land
   along the curb), and a built parcel that the roots hold only in part by the exact inside test
   joins the land and the roots are made once more. Both change only blocks with built parcels
   beyond the reach.
9. *Matching's end places* are whole millimetres by halving on exact tests at half millimetres;
   20.2's "exact fractions" are irrational at the band's ends.
10. *The reach rule's roots inside the block* (20.12, 2; 20.13, risk 4): a root's vertex at an end
    of an edge on outline edge `i` that lies outside that edge goes to the inward rounding of its
    projection, held to the edge; one then still outside the block goes so onto its nearest
    outline edge (a corner, or a crossing of land taken out with the outline); and an outline
    vertex the overlay's snapping left strictly inside a root's outer ring (one test block: a vertex
    0.26 mm off a 50 m run) is put back on the ring.

**The bars, as run** (build of `parcel-f1` at round F1's last commit; release records with
`$TEST_BINARY --ignored --exact <test> --nocapture`, `PARCEL_CITY_ROADS` naming the benchmark
city's roads and `PARCEL_KUOPIO` set; the cost on one thread pinned to the P-cores under the
exclusive timing lock):

- *A block zoned whole is today's block* (`every_block_zoned_whole_is_todays_block`): the copy is
  the block's input byte for byte; the 299 test blocks give the four pinned list hashes; every
  block of the layouts, the town with bends (42), the benchmark city (630) and Kuopio (78), zoned
  whole with each cut's land use, gives today's parcels hash for hash. A sample is in the default
  suite.
- *The worked examples* 1, 2, 4 and 7 of 20.3 give the design's coordinates to the tenth of a
  metre (`frontage/tests/cuts.rs`).
- *Matching through the game's road edits* (`the_zoning_follows_the_game_s_road_edits`, a blank
  world through the game's commit, undo, bulldoze and Road Properties): a street on the far side
  of a zoned road: unchanged; a street into the zoned side: the stretch cut in two, each block its
  own part; its undo (the node dissolved): back exactly; the road removed: its stretch zones
  nothing; drawn again from the other end, and again the same way: back exactly; widened to two
  lanes each way (its curb 3.5 m into the block, within `T`): still zoned end to end; narrowed:
  back exactly. No edit wrote a line (the set's hash). A line reads the store's blocks of the
  cells its box touches and no other (`blocks_of_line`'s counters).
- *Determinism*: one worker or eight, blocks in either order, an outline turned, written
  clockwise and its sides relabelled: the same cuts and free parcels' keys; lines drawn in two
  orders where none overlaps: the same zoning.
- *Only the marked stretch*: on the example block no parcel fronts on unzoned curb and none lies
  beyond the perpendicular at its stretch's ends by more than 2 mm. On survey outlines the
  measure is not a bound: the strips slide along a standing wall under 135 degrees (7.3, step 2),
  and a box split's land is the union of its cut's runs' reaches, so a parcel of one run can lie
  behind the next run of the same cut (measured up to 383 m of overshoot on the generated
  blocks' middle halves; 0.4 mm and 1.1 mm on the benchmark city's).
- *The reach fix* (`the_reach_rules_products_recorded`, before and after): 85 of 1,179 shop
  parcels (and 85 of each other box profile's) outside the land on the 299 blocks before, none
  after; none on the layouts, the city or Kuopio either way. 63 test blocks' roots moved (189
  block-profile results): 62 by 1.00 or 1.41 mm at a vertex, one by a vertex put back (block 39 of
  the file); parcel counts unchanged; no block of the game's moved.

**The sweeps** (`the_sweeps_of_section_20_12`; parcels, the share of zoned frontage in a parcel's
frontage, cuts whose land could not be made, parts given that gave no parcel; then the faults: of
the kernel's check and the separate check per part, outside the block by the exact test, and
pairs of parcels of different cuts, or a free and a built parcel, sharing area):

| Blocks | Pattern | Houses | City | Shops | Industry | Faults |
| --- | --- | --- | --- | --- | --- | --- |
| 299 test | middle half | 1,948, 93.1 %, 0, 8 | | | | 0 |
| 299 test | middle half, shops / city alone | | 882, 95.4 %, 0, 150 | 690, 91.6 %, 0, 178 | | 0 |
| 299 test | alternate sides | 2,207, 90.5 %, 0, 7 | | 283, 46.5 %, 3, 125 | | 0 |
| 299 test | three cuts side by side | 1,872, 96.3 % | 335, 56.6 %, 6 | 107, 27.0 %, 5 | | 0 |
| 299 test | four cuts side by side | 1,565, 98.2 % | 348, 62.9 %, 4 | 117, 32.3 %, 2 | 55, 27.0 %, 7 | 0 |
| 299 test | four cuts on quarters | 801, 76.5 % | 322, 60.1 % | 197, 37.8 %, 22 | 160, 28.5 %, 45 | **1 shared area** |
| 299 test | ends at every tenth | 510, 42.0 % | 107, 17.7 % | 71, 10.0 %, 42 | 73, 11.1 %, 63 | 0 |
| 299 test | a third built, alternate sides | 1,399, 56.8 % | | 177, 22.0 %, 7 | | **kernel 29, shared 1** |
| 299 test | a third built, four cuts | 958 | 184 | 36 | 17 | **kernel 91, shared 5** |
| 299 test | a third built, tenths | 149 | 25 | 20 | 28 | **kernel 1,155** |
| 1,000 generated | the six patterns without built | 4,316 to 11,905 | | | | 0 |
| 1,000 generated | a third built, three patterns | | | | | **kernel 225 / 387 / 5,306, shared 8 / 11 / 1** |
| layouts, town with bends | all nine patterns | | | | | 0 |
| layouts, town with bends | a third built | | | | | **kernel 2 to 162** |
| benchmark city (630) | all nine patterns | 2,996 to 11,583 | | 1,572 to 5,710 | | 0 |
| benchmark city | a third built | 7,498 / 1,714 / 2,376 | | | | **shared 85 / 125 / 25, kernel 0 / 4 / 25** |
| Kuopio (78) | all nine patterns | | | | | 0 |
| Kuopio | a third built | | | | | **kernel 18 / 23 / 218** |

Over every set: nothing outside the block, no built parcel moved, every free parcel's land use
its cut's. Section 20.12's numbers for the same patterns are reproduced (houses 1,948 and 2,207,
shops 690 and 283).

**Not met, and why (round F1 stopped there, as its brief says).**

1. *Two cuts' parcels share area without built parcels in one case*
   (`two_cuts_share_area_on_one_survey_block`, ignored, failing): a houses parcel's side line
   meets the houses' claim's rear; the overlay snaps the crossing of that rear with the seam's
   hull onto the parcel's own edge, 2 mm away, and a shops parcel shares 50 mm2 with it. A
   take-out seam of 5 mm (and of 10 mm) instead of section 3.5's 2 mm clears it on the 299 blocks
   (measured with a scratch change, not built: the seam is the design's).
2. *With a third of the parcels built, the per-cut checks fail.* (a) The reach rule's own handling
   of built parcels (3.10) leaves a built parcel partly outside its root: today's rule alone, on
   the 299 blocks with a third of the houses built, faults 47 of 307 roots
   (`the_reach_rule_with_a_third_built`; 57 before this round's two changes of 3.10, item 8 above):
   the hole cut of 3.6 can run through a built parcel. A later cut repeats it for every built
   parcel it keeps, hence the large counts. (b) Section 20.3 keeps a built parcel that no earlier
   claim holds, and the clip is made less it widened by the seam (as the Z0 scratch did); next to
   an earlier free parcel the two seams overlap, and the later cut's land reaches 2 mm into the
   earlier parcel: the shared areas of the city's rezoned sweeps.

**Options for the two, recommended first** (for the user and the next round; nothing of them is
built):

- For 1: a take-out seam of 5 mm (the parcels taken out widened by 5 mm on each axis, the claims
  as they are; invisible at a 2 m texel and a curb's sampling). Or keep 2 mm and test each later
  parcel against the earlier ones exactly, dropping one that shares area (a heuristic: rejected).
- For 2 (a): the hole cut of 3.6 given the built parcels, its line kept off them (`holes.rs`, a
  change of the block maker's own rule); or a root's built parcel that the cut divides joined to
  one of the two roots. 2 (b): the earlier free parcels take precedence: the clip less the kept
  built parcels exactly (not widened), then the land joined with each kept built parcel exactly,
  so neither seam reaches the other polygon; or keep empty every built parcel of another cut that
  touches an earlier free parcel. Both need the sweeps run again with the kernel's check.

**The cost** (`the_cost_of_one_two_and_three_cuts`, one thread, release, the best of three per
block; every side zoned: one cut shops; two houses and shops on alternate sides; three houses,
city and shops side by side; beside today's cut of one profile):

| Blocks | Today houses | Today shops | One cut | Two cuts | Three cuts |
| --- | --- | --- | --- | --- | --- |
| 299 test blocks, median / worst | 109 us / 4.9 ms | 136 us / 181 ms | 142 us / 180 ms | 496 us / 378 ms | 627 us / 713 ms |
| The benchmark city (630), median / worst | 74 / 337 us | 72 / 185 us | 77 / 193 us | 627 / 779 us | 1,233 / 1,579 us |
| The town with bends (42), median / worst | 391 us / 1.9 ms | 496 us / 2.3 ms | 515 us / 2.4 ms | 1.3 / 6.5 ms | 2.4 / 5.8 ms |

A block of two cuts costs about eight times one cut on the city (the claims' and seams' overlays;
20.13, risk 5); the worst survey block (a 2 km outline) is the box split's own cost today. Records,
not a frame budget: the cut runs off the frame (19.4, 20.6).

**Decided for review.**

1. The curb split at each cut's run ends only (above, 1).
2. The reach rule's two changes for built parcels (above, 8), and the vertex rounding (10).
3. A run's end keys are `point_key` of the split vertex in the block's frame (`hash::point_key`,
   the `mix(mix(x) ^ y)` of 20.3).
4. A copy's key and its roots' keys are the block's (`root_key(block key, k)`): two cuts' roots
   share keys, free parcels' keys stay `free_parcel_key(block key, polygon)`.
5. `LineValue` and the line set live in `frontage/`; the paint's `Paint` codes 0 to 10 are the same
   numbers, and F5 drops `Paint` with the paint (`paint/value.rs` untouched).
6. Matching drops nothing: a stretch shorter than its cut's `W` is zoned and gives no parcel; the
   drag refuses it (20.6, F3).
7. Two visibility lines outside the round's files: `blocks.rs` (the reach rule's frontage entry
   points to `frontage`, and the block maker's test module to `frontage`'s tests) and
   `blocks/tests.rs` (its reach tests' block sets).

**What round F2 calls.** `frontage::{FrontageLines, FrontageLine, LineValue, LINE_TOLERANCE_MM}`
(the book holds a `FrontageLines`: `draw`, `restore`, `remove`, `in_box`, `hash`, `next_id`);
`match_block(&RoadBlock, &Block, &FrontageLines, &mut MatchCounters) -> BlockZoning`;
`blocks_of_line(&FrontageLines, &FrontageLine, &BlockStore, &mut Vec<u64>, &mut MatchCounters)`
for the blocks a gesture's lines touch; `cut_block(&RoadBlock, &BlockZoning) -> Option<FrontageCut>`
(the block as `with_built` gives it): `parcels` (free cut by cut, then built), `free`,
`land_use` per parcel, `parts` (`CutPart`: the block given, its first parcel, its box split tree,
as `paint::CutRoot` has them), `cuts` (`CutRecord`), `cut_of(index)`. `FrontageCut` takes the
place of `paint::PaintedCut` in `book/free.rs`'s `FreeBlock`; `zoned` becomes `land_use`, the
centres go.

**Round F1b (2026-12-07, branch `parcel-f1b`, for review; Rust and tests only).** The two
guarantees F1 left unmet, closed, and a third cause the rezoned sweeps found on the way.

*The causes, confirmed on their blocks before any change.*

1. *Two cuts sharing area without built parcels* (test block `253a4ba95c1c159f`, four cuts on
   the quarters). In the shops cut's take-out overlay, the houses parcel's rear edge
   (34746, 114765)-(35747, 102501) is taken out with its seam hull, whose west edge
   (34744, 114763)-(35745, 102499) runs 2.16 mm west of it. The city parcel cut before the shops
   was cut along that hull edge (its vertex (35049, 111021) 0.42 mm off it), so the city parcel's
   own seam hull has an edge (35051, 111023)-(34746, 114765) within 0.42 mm of the houses
   parcel's edge for 3.7 m: stacked seams of one width make nearly coincident edges. The shops
   land's edge (61936, 110792)-(1438, 111300) crosses the hull edge at (35049.7, 111017.8); among
   those near-coincident edges the overlay's second pass split the hull edge at (35052, 111018),
   the crossing with the houses parcel's own edge, 2.3 mm from the hull edge. The land's edge
   from (35745, 102499) to (35052, 111018) ends 0.17 mm inside the houses parcel: 50 mm2 shared.
2. *(a) Built parcels the reach rule's roots hold in part* (`the_reach_rule_with_a_third_built`,
   test blocks, a third of the houses built: 47 roots faulted, 57 holdings of a built parcel in part). Two causes,
   not one. 31 holdings in 10 blocks are the hole cut's line through a built parcel (block
   `13b5fee5fef54f15`: five pieces, built parcel 4 held by pieces 0, 1 and 4, metres out of each).
   26 in 21 blocks are the rounding at the curb, 0.01 to 0.74 mm: in block `74a852e70607c7b6` the root's
   edge runs from the crossing (227660, 38920), rounded inward, to (232082, 77676), 0.11 mm inside
   the built parcel's vertex (230041, 59787) that lies 0.02 mm from the curb; in block
   `d1ee033b1db85330` the overlay dropped the outline vertex (150511, 123333) and the crossing
   (150513, 123333) was rounded inward to (150513, 123332), 1.0 mm inside a built parcel.
   *(b) A kept built parcel's seam against an earlier free parcel* (benchmark city, block
   `ec1177b844f7073f`, alternate sides): a shops parcel holds the strip `y` 541,000 to 541,002 from
   `x` 459,011 to 488,500, the 2 mm seam of the built parcel below `y = 541,000`, inside the
   houses parcel above it. Of the city's 138 printed pairs, 110 share area by a vertex exactly
   2.0 mm deep.
3. *Found in F1b: the curb split inside built parcels* (test blocks rezoned at every tenth with a
   third built, 1,010 kernel faults): a split vertex is the inward rounding of its place, and a
   built parcel's curb edge runs nearer the curb, so the copy's vertex lies inside the parcel
   (block `9435164690f8ec68`: (39150, 40013), 0.59 mm inside; up to 0.92 mm), and the copy's
   chord from it runs inside the parcel's vertices beyond.

*The bound, and the take-out seam.* The overlay (`blocks/overlay.rs`: the crate's list solver at
absolute precision, snapping radius `2^0`) computes each crossing, rounds it to the nearest
lattice point (at most `sqrt 2 / 2 = 0.71` mm off), and snaps it onto an end of one of its two
edges when that end lies within 1 mm of the rounded point (`middle_cross`: squared distance at
most the radius, 1): 1.71 mm in one pass. It splits the edges there and repeats the pass while
any crossing was rounded; a crossing of edges already moved can move again, and the library sets
no limit on the passes. Case 1 is a second pass (2.3 mm, more than one pass's 1.71). The bound
taken is two passes, `2 x 1.7071 = 3.415` mm (`reach::OVERLAY_SHIFT_BOUND_UM`); measured over
every set and pattern of the sweeps, the greatest shift is **1.191 mm** (1.000 mm on the test blocks, 1.191 on the generated blocks, 0.975 on the benchmark city) (below). The take-out
seam (`reach::TAKE_OUT_SEAM_MM`) is 5 mm on each axis, more than the bound, so no vertex of a
later cut's land reaches the polygon it was kept off (a compile-time assert holds the seam above
the bound). The seam of section 3.5 (2 mm, large land and built parcels beyond the reach) is not
changed. *The test*: every sweep measures, on each later cut's part holding no built parcel, the
seam less the least distance to an earlier cut's free parcel (`seam_shift_um`, in floats from
the segments' distances; a polygon sharing area counts the seam whole and the depth more); the
default suite's sample, the pinned block's test and the full sweeps fail past the bound.

*The rules as built.*

- *Kept built parcels (2 (b))*: the later cut's clip less each kept built parcel exactly, not
  widened, the parcel's edges labelled (not thinned); then the roots hold it whole by the put-back
  below (20.3, step 2.3).
- *The roots hold their built parcels whole (2 (a), the curb)*: `reach::built_put_back` on each
  part's outer ring (3.10), and `reach::draft_put_back` on each piece of a root's hole cut.
- *The hole cut's line off built parcels (2 (a), the cut)*: section 3.6's rule, the line moved to
  the nearest value no built parcel of the piece blocks (`holes::cut_holes_keeping`). The
  alternative (a divided built parcel joined to one piece) was not built: see "not met".
- *The curb split and built parcels (3)*: a split within a built parcel's frontage at the nearer
  corner of that frontage edge, and a built parcel's vertex left outside the split outline put
  on it (20.3, step 1).

*The bars, as run* (release build of `parcel-f1b` at its fix commit; `$TEST_BINARY --ignored
--exact <test> --nocapture`, `PARCEL_CITY_ROADS` naming the benchmark city's roads and
`PARCEL_KUOPIO` set):

- *No shared area (F1b-1)*: over all 16 sets and nine patterns plus the three rezonings, zero
  parcels outside the block's land; **9 pairs still share area**, all in rezonings with built
  parcels: the test blocks' four cuts side by side (1), the generated blocks' alternate sides (4)
  and four cuts side by side (3), a ring road and a road in a block's alternate sides (1); the
  six rows without built parcels and every other row have none. The pinned survey block shares
  none (`two_cuts_share_area_on_one_survey_block`, no longer ignored). Cause, measured: a free
  parcel of a later cut whose land held a kept built parcel in part; the put-back dropped the
  land's vertices inside the parcel and the chord between their neighbours runs up to 0.78 mm
  into an earlier cut's free parcel (generated block `70ae1f3be4be692b`: a shops edge from
  (622499, 582868) to the houses parcel's vertex (629183, 627251)). Dropping only vertices
  between two curb edges clears these but leaves 147 kernel faults on the same rows (tried, not
  kept).
- *Zero faults (F1b-2)*: the kernel's check and the separate check per part: **0** over every
  set and pattern, built parcels included (F1: 7,675 and 7,637); no built parcel moved.
- *The reach rule with built parcels (F1b-3)*: roots holding a built parcel in part: **0** on the
  299 test blocks (F1: 57 holdings, 47 roots faulting) and on every game set (layouts, the town
  with bends, the benchmark city's 630 blocks, Kuopio's 78); kernel faults 0. **But 7 test blocks
  and 1 block of the town with bends whose roots without built parcels are made are given whole
  with them** (the roots could not be made). Two paths, found by diagnostics: a hole no line can
  cut off the built parcels on either axis (the third built along every curb covers both axes of
  the hole's box; new in F1b: `24c5de86eeb8332f`, `2b243f640ef0963c`, `8557aaee4b181fb3`,
  `8c01c0b3091e7234`), and a root not simple once built parcels joined it (F1's rule failed so
  too, uncounted: `872aaa84caf285d7`, `d47a7f4ac9cdd1b5`, `da36be104d98c504`,
  `f85d9f9168f9059f`; after the put-back `0fc219acd90d0e2d` fails and `f7faeef7e50334ba` no
  longer does). The assertion of `the_reach_rule_with_a_third_built` on that count fails.
- *The seam's bound (F1b-4)*: above; the greatest shift 1.191 mm against 3.415.
- *Nothing else moved (F1b-5)*: every block zoned whole is today's block, hash for hash
  (`every_block_zoned_whole_is_todays_block`: the four pinned hashes, every layout, the town with
  bends, the benchmark city and Kuopio, no cut differing); the reach rule's products on every
  block without built parcels the same as round F1's record, 3,402 of 3,402
  (`the_reach_rules_products_recorded`); the worked examples, matching, determinism and the
  marked-stretch test pass with no expectation changed; the block maker's, book's, paint's and
  growth's tests pass unchanged. Only blocks with built parcels move: those whose roots or copies
  held a built parcel in part or cut one, which were faults before.
- *Counts beside F1's (F1b-6)*, parcels per cut (change from F1) and the share of zoned frontage
  in a parcel's frontage:

| Blocks | Pattern | Houses | City | Shops | Industry |
| --- | --- | --- | --- | --- | --- |
| 299 test | alternate sides | 2,207 (0), 90.5 % | | 287 (+4), 47.2 % | |
| 299 test | three cuts side by side | 1,872 (0), 96.3 % | 338 (+3), 57.3 % | 110 (+3), 27.5 % | |
| 299 test | four cuts side by side | 1,565 (0), 98.2 % | 350 (+2), 63.5 % | 119 (+2), 32.6 % | 55 (0), 26.6 % |
| 299 test | four cuts on quarters | 801 (0), 76.5 % | 324 (+2), 60.5 % | 198 (+1), 38.5 % | 158 (-2), 28.0 % |
| 299 test | ends at every tenth | 510 (0), 42.0 % | 107 (0), 17.7 % | 75 (+4), 10.8 % | 87 (+14), 13.4 % |
| 299 test | a third built, alternate sides | 1,399 (0), 56.8 % | | 184 (+7), 23.5 % | |
| 299 test | a third built, four cuts | 958 (0), 59.2 % | 224 (+40), 33.7 % | 33 (-3), 7.3 % | 17 (0), 6.0 % |
| 299 test | a third built, tenths | 257 (+108), 20.2 % | 32 (+7), 4.6 % | 25 (+5), 2.8 % | 33 (+5), 4.1 % |
| benchmark city (630) | the six patterns without built | unchanged | unchanged | unchanged | 2,568 (-2) on quarters |
| benchmark city | a third built, alternate sides | 7,498 (0), 59.7 % | | 1,888 (-2), 27.8 % | |
| benchmark city | a third built, four cuts | 1,714 (0), 55.0 % | 2,723 (+11), 46.4 % | 1,298 (+2), 26.6 % | 0 |
| benchmark city | a third built, tenths | 2,228 (-148), 40.7 % | 1,225 (-104), 30.0 % | 692 (+21), 16.0 % | 714 (+65), 16.4 % |

  Without built parcels no row loses more than 2 parcels to the wider seam (the test blocks'
  industry on quarters, 160 to 158; the city's, 2,570 to 2,568); most rows of later cuts gain a
  few, as fewer of their parts give nothing. With built parcels the rezoned rows move more: a
  stretch's end inside a built parcel's frontage now goes to its corner (the city's tenths lose
  148 houses and 104 city parcels, the test blocks' gain 108 houses); F1's numbers there came from
  cuts with kernel faults. The whole table per row is `F1_SWEEP` in the sweeps' log.
- *Cost (F1b-7)* (`the_cost_of_one_two_and_three_cuts`, one thread, release, pinned to the
  P-cores under the exclusive lock, the best of three per block):

| Blocks | One cut | Two cuts | Three cuts | F1: one / two / three |
| --- | --- | --- | --- | --- |
| 299 test blocks, median / worst | 140 us / 180 ms | 476 us / 373 ms | 661 us / 704 ms | 142 us / 180 ms, 496 us / 378 ms, 627 us / 713 ms |
| The benchmark city (630), median / worst | 77 / 187 us | 632 / 924 us | 1,235 / 1,370 us | 77 / 193, 627 / 779, 1,233 / 1,579 us |
| The town with bends (42), median / worst | 504 us / 2.4 ms | 1.39 / 7.0 ms | 2.43 / 6.2 ms | 515 us / 2.4 ms, 1.35 / 6.5 ms, 2.35 / 5.8 ms |

  No two-cut median more than 3 % slower than F1's; the city's two-cut worst block 19 % slower
  (924 against 779 us), under the quarter. The bounds of the changed routines:
  `built_put_back` `O(b v (m + n))` per ring for the built parcels it holds in part, nothing
  otherwise; `draft_put_back` `O(b v m)`; `line_off_built` `O(b log b)` per cut plus `O(b n)` for
  the exact overlap test of each built parcel with the piece; `off_built` `O(b v)` per split;
  `built_on_curb` `O(b v m)` for a block with built parcels whose copy leaves one out; the
  take-out seam's hulls as before.

**Not met, and why (round F1b).**

1. *F1b-1: 9 pairs share area*, all with built parcels (above): the exact put-back's dropped
   vertices make a chord that can cross an earlier free parcel. Options: drop no vertex and put
   the parcel's own boundary into the ring between the two crossings (a ring surgery on the
   exact crossings, rounded off the parcel); or take the earlier free parcels out once more after
   the put-back (one more overlay, then the put-back's rounding again).
2. *F1b-3: 4 test blocks whose roots the hole cut cannot make with built parcels* (above): on
   those, a third of the parcels along every curb leaves no line through the hole's box on either
   axis. The alternative of the brief (a divided built parcel joined to one piece) was not built:
   the piece that takes it needs the parcel's far side as its edge between the two crossings of
   the cut with the parcel's edges, and the crossings rounded off the parcel; the next round's.
   The full sweeps' test and the reach test fail on these two counts and on F1's assertion that
   no free parcel fronts on unzoned curb (34 to 740 per rezoned row; F1's run had 15,578 over
   all rows, its record says the measure is no bound on survey outlines), which is unchanged.

**Decided for review (round F1b).**

1. The bound: two of the overlay's passes, 3.415 mm, from the library's per-pass rounding and
   snapping; the library bounds no number of passes; the sweeps' worst is 1.191 mm. The take-out
   seam 5 mm.
2. A built parcel's vertices put on the ring where a root or a copy holds it in part, and a
   ring's vertices inside it dropped (not an overlay union: a union rounds its crossings too).
3. A stretch's end inside a built parcel's frontage taken to the nearer corner of the parcel's
   frontage edge (moves a run's end by up to half a built parcel's frontage).
4. The hole cut's line kept off built parcels by the nearest unblocked value on each axis; a
   piece with none on either axis is a defect, as 3.6's rule has it.
5. One visibility line in `blocks.rs` (`nearest_edge` and, for tests, the two constants) and
   `holes::cut_holes` kept as `cut_holes_keeping(land, &[])` so `closed.rs` and `large.rs`'s
   calls are untouched.

**What rounds F2 and F3 need to know.** Nothing of the API F2 calls changed (`cut_block`,
`match_block`, the lines). A block with built parcels may now be given whole by the reach rule
where a hole cut finds no line (counted); the cut of such a copy gives no parcels for later cuts
(`CutRecord::failed`). `TAKE_OUT_SEAM_MM` and `OVERLAY_SHIFT_BOUND_UM` live in `blocks/reach.rs`.

**Round F1c (2026-12-07, branch `parcel-f1c`, for review; Rust and tests only).** What F1b left:
shared area beside built parcels, holes no line cuts clear of built parcels, and free parcels
fronting on curb their cut does not zone.

*The causes, by coordinates.*

1. *Shared area beside built parcels* (F1b's 9 pairs; 2 of them free-and-built pairs the
   printing missed). Two of the 9 were F1b's dropped vertices (the put-back's chord). The other
   7 have a different cause: a kept built parcel's edge runs within a millimetre of an earlier
   cut's free parcel (a strip's side line or rear made on the built parcel's edge, 7.3 step 7),
   and there the later land has no seam: the clip is less the built parcel exactly. The
   overlay's rounding of a crossing on that edge took the root's edge into the earlier parcel by
   its vertex. Test block `cad62d0b6816680f` (rezoned on four cuts side by side): the houses
   parcel's rear (21409, 58257)-(16888, 59251) lies 0.69 mm off the built parcel's edge
   (5433, 61770)-(42364, 53651); the city root's edge runs from (16887, 59251) to
   (21419, 58255), both crossings of a seam hull with that edge, rounded; the houses vertex
   (16888, 59251) lies 0.215 mm inside it (262 mm2 shared). On the generated blocks the same,
   0.29 to 0.34 mm deep (vertex (820950, 502948) inside a shops edge from the built parcel's
   vertex (825987, 502190)).
2. *Roots that could not be made with built parcels.* Two kinds. (a) A hole no value on either
   axis cuts clear of built parcels (`24c5de86eeb8332f`, `2b243f640ef0963c`, `8557aaee4b181fb3`,
   `8c01c0b3091e7234`). (b) F1's rule's own failures (`d47a7f4ac9cdd1b5`, `da36be104d98c504`,
   `f85d9f9168f9059f`): a street side not one run. Where a built parcel joined beyond the reach
   stands on the curb, the 2 mm hull of its side edge ends within a millimetre or two of the
   curb, and the overlay kept a few millimetres of the hull's end, or a short rear from it, as
   the land's edge: block `d47a…`, a 4 mm edge (331739, 91973)-(331743, 91973) on the seam of a
   built parcel's side edge, 0.6 mm outside the curb, read as land between two street edges of
   side 2.
3. *Free parcels on unzoned curb* (F1's measure). Four causes. (i) The measure: a parcel's edge
   on another street edge's line was matched to the first street edge whose line it lay on,
   outside that edge's extent, and counted at its clamped end with no length (most of the
   survey blocks' strips cases). (ii) By design: a box-split parcel's edge on unzoned curb within
   its cut's land of step 2, the union of its runs' reaches as 3.10 lays them (another run's
   apron, a curb return carried round to the next street, a quarter circle at the block's own
   land edge). (iii) A fault: a built parcel joined beyond the reach laid its 2 mm seam on its
   side edge down to the curb, and the strip of land along the hull, beside the parcel, went to
   a free parcel as a 2 mm arm reaching the curb (benchmark city `773b62007b495023`, rezoned at
   every tenth: a city parcel's arm (151995, 315000)-(151997, 355002) along a built parcel's
   side edge, fronting 2 mm on curb zoned for another cut; 628 such edges on the game's sets, all
   rezonings with built parcels). (iv) A fault: a copy with unzoned curb whose roots could not
   be made (a hole no line cuts, without built parcels) was given whole, its whole land cut
   (`a5f20824c7459573`, shops on the middle half of every side: 44 edges).

*The rules as built.*

- *F1b's first option where it is needed* (3.10): where dropping a run of a root's vertices
  inside a built parcel would leave a chord into a polygon the land was kept off or out of the
  block, the run is replaced by the parcel's boundary between the exact crossings, rounded off
  it (`reach::around_built`); elsewhere F1b's drop stands; on hole-cut pieces the surgery always.
  Made everywhere, the surgery held both bars but split street sides on the benchmark city (its
  new edges along a parcel's frontage are rears): the city cut of the rezoning at every tenth
  failed in 84 blocks against F1b's 39 (debug build, measured): hence the condition. The second
  option (the earlier free parcels taken out once more after the put-back) was not tried: the
  first holds both bars, and the second adds an overlay whose rounding is the cause.
- *The vertices of the polygons a later cut's land was kept off are put on a root's ring* when
  it holds them strictly inside (`reach::kept_off_put_back`, 20.3 step 2.3), and the built
  parcels are put back once more after.
- *Edges on the outline keep the outline's label* in land with built parcels
  (`reach::onto_outline`).
- *A divided built parcel is joined whole to one piece* of the hole cut where no value is clear
  of the built parcels (3.6, `holes::join_built`).
- *No seam on a joined built parcel's edge with an end on the outline* (3.10).
- *A copy with unzoned curb whose roots cannot be made gives no parcels* (20.3, step 2.3), as one
  that took something; F1's decision 6 stands for a copy without unzoned curb.

*The marked stretch, measured by cause* (`frontage/tests/sweeps.rs`, `beyond`). A free parcel's
frontage edge by geometry on the curb of its run's side outside every run of its cut is (a) a
strip's own rule: its side line slid along the next curb edge where the curb turns under 135
degrees at the run's end, or its row reached the facing curb of its own side within its depth
(7.3, steps 2 and 3); (b) a box-split parcel's edge within its cut's land of step 2 (the reach as
3.10 lays it, computed on the copy without built parcels, within 2 mm); (c) anything else, a
fault. The overshoot beyond the perpendicular at a run's end inside its side is measured only on
the parcel whose frontage ends there (on a curved run a parcel far along it lies past the end's
half-plane), and split the same way: within the cut's land of step 2 (the strips' claim at their
depth, the box split's reach), at a sharp turn or on the block's own edge (a strip), or the
overshoot proper.

*The bars, as run* (release build of `parcel-f1c` at its last code commit; `$TEST_BINARY
--ignored --exact <test> --nocapture`, `PARCEL_CITY_ROADS` naming the benchmark city's roads,
`PARCEL_KUOPIO` set and `F1_VERBOSE` for the sweeps' printed cases; the cost on one thread pinned
to the P-cores under the exclusive timing lock):

- *No shared area, nothing outside (F1c-1)*: over all 16 sets, nine patterns and three
  rezonings, **0** pairs of parcels of different cuts (or a free and a built parcel) sharing area
  and **0** parcels outside the block's land (F1b: 9 pairs). The test block `cad62d0b6816680f`
  rezoned is pinned in the default suite (`the_pinned_blocks_with_a_third_built`).
- *Zero faults (F1c-2)*: the kernel's check and the separate check per part **0** on every row;
  no built parcel moved.
- *Roots with built parcels (F1c-3)*: the reach rule with a third built
  (`the_reach_rule_with_a_third_built`) holds no built parcel in part and has no fault on any
  set; blocks given whole for a root not made: **2** of the 299 test blocks (F1b: 7 test blocks
  and 1 of the town with bends), none of the game's. Both are the hole cut's: `8557aaee4b181fb3`,
  whose hole (3.1 m by 1.3 m) lies between two arms of one built parcel joined beyond the reach,
  so the lines tried divide that parcel in two segments (refused); and `8c01c0b3091e7234`,
  where the joins tried at a parcel on a corner's curb return gave a ring that is not simple. The test still fails on that count. `2b243f640ef0963c` and `24c5de86eeb8332f` are cut
  with a joined parcel; `d47a7f4ac9cdd1b5`, `da36be104d98c504` and `f85d9f9168f9059f` by the
  outline's labels. Given whole with built parcels and without a hole cut: none.
- *The marked stretch (F1c-4)*, the full sweeps' sums per set (each row is `F1_SWEEP` in the
  sweeps' log):

| Blocks | (c) | (a) | (b) | Overshoot proper, strips / box split |
| --- | --- | --- | --- | --- |
| 299 test | 5 | 7 | 302 | 38.7 m / 56.4 m |
| 1,000 generated | 74 | 765 | 2,593 | 42.8 m / 72.0 m |
| layouts (11) | 0 | 0 | 16 | 0 / 0 |
| town with bends | 0 | 0 | 60 | 24.9 m / 0 |
| benchmark city (630) | 0 | 0 | 99 | 0 / 32.0 m |
| Kuopio (78) | 0 | 0 | 19 | 0 / 0 |

  (c) is **zero on every game set, in every pattern, built or not** (F1b's measure: 34 to 740
  per rezoned row). The full sweeps' assertion is now exact for (c) and fails on the survey sets'
  79: 35 are a strip at the start of a run that starts a closed side (a side that is a whole
  ring), fronting on the side's last stretch: the same slide as (a), across the side's two ends,
  which the measure does not join (a miscount, by coordinates: generated runs (0, 93732) of a
  side of 374,929 mm with an edge at (334819, 374929)); 3 are strips' edges 0.05 to 0.6 m before
  a run's start on generated blocks; 1 a box-split parcel's edge 3.3 m past a run's end on a
  generated block rezoned with built parcels; 40 are strips on survey outlines whose frontage
  reaches unzoned curb of their side apart from their run (test block `9e6e0702cdae137b`: run
  (35837, 107512) of side 1, edges from 113,636 to 143,350 mm), not explained. *Not met:* the overshoot bound on the game's
  sets. Within the cut's land and the strips' slides the overshoot is by design; what is left is
  the town with bends on quarters (strips, 24.9 m: block `fa3bd3966d4f39f3`, a strip whose
  frontage runs round a bend from its run's start, its far vertices past the start's
  half-plane and outside the claim, the claim's turn triangle not reaching the skeleton's mitred
  rear) and the benchmark city rezoned at every tenth (box split, 32.0 m: a 2 mm seam strip
  along a joined built parcel's edges off the curb, outside the reach, given to a free parcel).
  No bound is asserted.
- *Nothing else moved (F1c-5)*: every block zoned whole is today's block, hash for hash (the
  four pinned hashes, every layout, the town with bends, the benchmark city and Kuopio, no cut
  differing); the reach rule's products on every block without built parcels the same as F1b's
  record, 3,402 of 3,402; the worked examples, matching, determinism and the marked-stretch test
  pass unchanged; the greatest seam shift 1.191 mm against 3.415. Rows without built parcels
  moved only where a copy with unzoned curb could not be made: the test blocks' shops and city on
  the middle half (3 cuts each, 3 and 5 parcels fewer) and city and industry on alternate sides
  (3 cuts, 8 parcels fewer; 1 cut, 1 parcel more).
- *Counts beside F1b's (F1c-6)*, the rows that moved (parcels, change, share of zoned frontage
  in a parcel's frontage, cuts given no parcels and their change):

| Blocks | Row | Moved |
| --- | --- | --- |
| 299 test | rezoned, alternate sides | shops 190 (+6), 24.2 %, 2 failed (-4) |
| 299 test | rezoned, four cuts | city 232 (+8), 35.0 %, 5 (-4); shops 32 (-1); industry 17 (0) |
| 299 test | rezoned, tenths | city 50 (+18), 7.6 %, 10 (-15); shops 25 (0) |
| 1,000 generated | rezoned, alternate sides | shops 1,244 (+42), 30.6 %, 3 (-13) |
| 1,000 generated | rezoned, four cuts | city 1,296 (+48), 39.8 %, 4 (-15); shops 52 (-5) |
| 1,000 generated | rezoned, tenths | city 789 (+119), 23.1 %, 36 (-68); shops 196 (-5); industry 181 (-1) |
| town with bends | rezoned, four cuts | city 29 (+1), 0 failed (-1); industry 3 failed (-1) |
| town with bends | rezoned, tenths | city 7 (+3), 1 failed (-5) |
| benchmark city | rezoned, four cuts | city 2,709 (-14), 46.4 %; shops 1,295 (-3) |
| benchmark city | rezoned, tenths | city 1,230 (+5), 29.9 %, 39 failed (0) |
| Kuopio | rezoned, tenths | city 2 (0), 2 failed (+2) |

  Over all rows, cuts given no parcels: city 128 (F1b 228), shops 1,166 (1,181), industry 1,108
  (1,108). The benchmark city's city cut on four cuts loses 14 parcels: the 2 mm arms along
  built parcels' side edges are gone. Kuopio's two new failed city cuts are a finding.
- *Cost (F1c-6)* (`the_cost_of_one_two_and_three_cuts`, one thread, release, pinned, the best of
  three per block):

| Blocks | One cut | Two cuts | Three cuts | F1b: one / two / three |
| --- | --- | --- | --- | --- |
| 299 test blocks, median / worst | 144 us / 180 ms | 461 us / 373 ms | 676 us / 704 ms | 140 us / 180 ms, 476 us / 373 ms, 661 us / 704 ms |
| The benchmark city (630), median / worst | 78 / 190 us | 634 / 939 us | 1,240 / 1,380 us | 77 / 187, 632 / 924, 1,235 / 1,370 us |
| The town with bends (42), median / worst | 517 us / 2.4 ms | 1.39 / 7.0 ms | 2.45 / 6.2 ms | 504 us / 2.4 ms, 1.39 / 7.0 ms, 2.43 / 6.2 ms |

  No two-cut median more than 0.3 % over F1b's (the test blocks 3 % under). The bounds of the
  new routines: `around_built` `O(v (m + v))` per run inside a parcel; `drop_or_around`
  `O(m (v + k w))`; `kept_off_put_back` `O(t v (m + n))`; `onto_outline` `O(h n)`; `join_built`
  `O(v + m^2)` per joined parcel, at most `O(b)` values tried on a piece where no value is clear.

**Not met, and why (round F1c).**

1. *F1c-3: 2 test blocks given whole* (above): a hole inside the arms of one built parcel, and a
   join on a curb return whose ring is not simple. Options: join a parcel the line divides in
   two segments to one piece across both (the hole then lies in the taker), or give the hole to
   the built parcel's root as land out of reach; for the second, the join's handing over of the
   land's ring within the parcel's frontage to be followed past a curb return.
2. *F1c-4 on survey outlines: 79 edges of (c)* (above): 35 a miscount at a closed side's two
   ends (the measure to join them), 44 not explained by coordinates. *The overshoot bound:* not
   asserted; two causes on the game's sets (a strip's mitred rear past a bend; a joined built
   parcel's 2 mm seam off the curb given to a free parcel). Options for the second: no seam on a
   joined built parcel at all (tried: then 1 to 3 built parcels were left partly outside their
   part on the game's rezonings), or the seam strips outside the reach taken out of the land.

**Decided for review (round F1c).**

1. The ring surgery of F1b's first option only where a dropped run's chord would cross into a
   polygon the land was kept off or out of the block, and the earlier parcels' vertices put on
   the ring (the cause of 7 of the 9 pairs was not the put-back's chord); both change only land
   with built parcels.
2. A divided built parcel goes to the piece it reaches farther into by its box, the negative
   side on a tie; the values tried are the box's middle, then the values just clear of one
   built parcel's box, nearest the middle first.
3. No 2 mm seam on a joined built parcel's edge with an end on the outline (a change of 3.10's
   rule for built parcels beyond the reach; blocks without built parcels unchanged).
4. A copy with unzoned curb whose roots cannot be made gives no parcels (F1's decision 6 kept
   for a copy without unzoned curb).
5. The measure of the marked stretch: (a), (b) and (c) as above, the facing curb within the
   strips' depth read as the strips' own rule, (b) read on the copy's land without built
   parcels within 2 mm.

**What rounds F2 and F3 need to know.** No API changed (`cut_block`, `match_block`, the lines).
`Given::Failed` now also comes from a copy with unzoned curb whose roots cannot be made
(`CutRecord::failed`). `holes::crossing` and `holes::round_off` are shared by the hole cut's join
and the reach rule's surgery.
### 20.15 As built: round F2

**Status (round F2, 2026-12-07, branch `parcel-f2`, for review; landed with F3).** The parcel book
holds frontage lines and cuts every block by them: the free parcels of the game come from lines,
not from paint. The paint tool's three gestures are refused in the core (the bridge answers an
inactive, empty preview with the reason); the agent tools zone by lines. Round F3 builds the drag.

**What is built** (20.9's rows as built).

| Module | As built |
| --- | --- |
| `parcels/book.rs`, `book/lines.rs` (new) | The book holds a `FrontageLines`. `ParcelBook::write_lines` is the line step of 20.2: each line takes the next id; the older lines whose boxes meet a new line's that won somewhere before the step and win nowhere after it are dropped; a new erase line whose removal changes no zoning is not kept; the blocks of the cells of the step's lines (`blocks_of_line`) are matched again at once. A line *wins* a place when it is the line of the greatest id there; it wins somewhere when giving it another value changes the zoning of one of its blocks (taken out and put back under its id). `LineStep` (the new lines kept, the lines dropped) is the undo record; `apply_lines` takes it back or applies it again; the counter never goes back. `block_lines` (the block gesture: one line per run of each street side not kept empty) and `stretch_line` (the street side nearest a point in a block, between two points' places on it) give the lines of the two gestures the tools and the tests make. |
| `book/free.rs` | `FreeBlock` holds the block's origin, its `BlockZoning`, its `FrontageCut` and its free parcels' keys. An entry is `cut_block(with_built(block), match_block(block))`; a road update matches and cuts the store's changed keys; a line step matches the blocks of its cells and keeps an entry whose zoning is unchanged; a built parcel added or released cuts its zoned blocks again with their zoning. `plot_for` picks within the cut of the asked land use (its box-split parts' trees, or its strips part with every parcel of another land use as taken land); `plot_to_build` reads a strips group's frontage on that cut's part. |
| The zoned-land raster (`book/free.rs`, the paint's `PaintRaster` and row scan) | Derived: each 2 m texel whose centre a parcel of an entry holds (the row scan's half-open rule) holds that parcel's land use, a free parcel's or a built parcel's as `cut_block` reads it (the most zoned frontage along it, none without any: 20.3 step 3 and 20.5); a parcel with none is not written. Written when an entry is made or dropped, every clear of an install before every write; never saved. The texels whose value came or went are netted per install and kept until the core takes them (`take_zoned_changes`: after a line step, its undo and redo, and at every adoption of the book), which bumps the vegetation patches (`bump_painted_patches`). A load drops them: the vegetation starts over. |
| `paint/zone.rs` | Only the `PaintBlocks` trait stays. `count_block`, `PaintCounts` and its majority, `PaintCounters`, `blocks_to_count`, `rect_centre_texel`, `cut_painted`, `PaintedCut`, `CutRoot` and `reread_zoned` are gone. |
| `nodes/sim/paint.rs` | `PaintGesture` refuses every press with `GESTURE_REFUSED` (logged on the `buildings` channel; the bridge's dictionaries carry it as `refusal`). `PaintStep` wraps a `LineStep` in the snapshot's `ParcelPaint` record, undone and redone as before. `SimCore::zone_lines`, `zone_stretch` and `zone_block_at` write a step and push its record. |
| `save/schema.rs`, `save/parcels.rs` | Format 136: `parcel_lines(line_id, value, points)`, `parcel_state.next_line_id`, no `parcel_paint_chunks`. The load refuses a counter of zero, an id of zero or at or above the counter, a value above 10, points that are not whole little-endian pairs, a line of fewer than two points, a segment of no length or a point off the world (`FrontageLines::restore`, with `FrontageLines::with_counter`, the one change of `frontage/`'s API). A line's depth is not saved: none is set yet (20.10). The Kuopio reference save was re-saved as round S1 re-saved it: the format-135 file given the new table and column, then `record_kuopio_reference_save` with `KUOPIO_RESAVE`; a second run writes the same bytes; against the format-135 file only `save_meta` and `parcel_state` differ. |
| Agent tools (`game_cli/stage/parcels.rs`, `query/parcels.rs`) | `{"op":"zone","value":V,"from":[x,z],"to":[x,z]}` and `{"op":"zone","value":V,"block":[x,z]}` in place of `paint`; `query SAVE parcels` gives a row per line and each free parcel's `cut`, the summary `lines`. |
| Readers | Growth's scan, supply's owners, the lot verdicts, the drawing's parcel lists and `empty_parcel_at` read `cut.land_use` where they read `cut.zoned`. The drawing's paint gate counts the raster's texels written. The rest preview (round X1) cuts the touched blocks by a copy of the lines: with the gestures refused it draws the standing parcels; F3 rewrites it. |

**Decided where the design was silent, for review.**

1. *What "covers in part" and "zones nothing" mean* (20.2): an older line is dropped when its box
   meets a new line's and it won somewhere before the step and wins nowhere after it. A line that
   wins nowhere before (under a removed road, or covered by a line of its own value) is kept. An
   erase line is kept when taking it out changes some zoning.
2. *The raster's rule*: free and built parcels, each with its land use from the cut (20.3 step 3);
   a built parcel with no zoned frontage writes nothing, so the lifecycle reads none there and the
   grace starts (20.5's erase).
3. *A step with a bad line is refused whole*, checked on a scratch set first; the counter does not
   move.
4. *The block gesture's line ends* inside an edge are the nearest whole millimetre to the run's
   end along it.
5. *The tools' stretch* stays on one block's side; a world cell's line cuts large land, so a stretch
   across it is two `zone` operations.
6. *Test fixtures*: the grid towns zoned with the paint's fill are zoned by the block gesture's
   lines (a block zoned whole is today's cut, 20.14); round G2's mixed town by the block gesture on
   the large land the brush strips lay in (the paint's majority cut those blocks whole); the
   painted starter town by stretches 12 m off each street, with commercial medium (the city's cut)
   added east of the east street, so the large land north-west holds houses and shops.
7. *The vegetation rule's tests by coordinates* (T3-2) keep a raster written by hand (a test-only
   setter): the rule reads any raster. The bump test (T3-4) is fed by lines; its "land use over
   another" step rezones within one cut, which moves no parcel.

**The bars, as run** (debug test build of the round's last commit unless named).

- *F2-1*: the painted starter town zoned by line steps (houses, city, shops, industry on their
  streets; two cuts in the large land north-west) equals cuts from nothing after a day's growth,
  holds all four cuts and a block of two (`a_painted_town_saved_at_any_moment_continues_as_the_running_game`);
  it grows on parcels and, saved at four moments and loaded, gives the same lines (the set's hash,
  counter included), built parcels, zoned land and free parcels with their keys (`book_hash`),
  and runs on alike. A save of format 135 is refused with today's message
  (`an_older_save_is_refused_with_its_format_named`).
- *F2-2 and F2-4*: `the_cache_follows_lines_roads_and_built_parcels_in_the_game`: 120 steps on the
  grid town (sides zoned with each land use, parts rezoned within and across cuts, kept empty,
  erased, block gestures, ten built parcels added, released and put back, streets through blocks
  drawn, removed, drawn again and undone, a grid street removed and drawn again in place, and the
  undo and redo of line steps and road edits), the cache and the raster equal to cuts and a raster
  from nothing after every step (and inside every update in debug builds). The same list adopted at
  once on one worker, late on eight and with the road edits of two rounds piled up gives the same
  cache, lines and raster. The lifecycle's grace (`a_repaint_under_a_building_starts_the_grace_of_a_lot`)
  passes with each house's frontage zoned by a line step (erase, keep empty, industry, shops) and
  one zoned back for houses; the removal by grace runs on a recolouring to residential medium.
- *F2-3*: `line_steps_undo_and_redo_exactly_and_roads_write_no_line`: five steps undone and redone,
  the lines (ids included), the cache and the raster equal at every state, the counter never going
  back; a stretch zoned six times keeps one line; a street through the zoned block, its undo, the
  zoned side's street removed and drawn again write no line, and the parcels come back.
- *F2-5 by counters* (`a_line_step_costs_what_its_cells_hold_in_any_length_of_town`; blocks
  matched, lines read, blocks cut, blocks kept): a stretch zoned with houses (2, 2, 1, 1), rezoned
  with shops (10, 14, 1, 1: the older line's "wins" test matches its blocks twice before and after),
  a street through the third block (2, 0, 0, 0), the same in towns of 8, 16 and 24 blocks and with
  every block past the step's world cell zoned; with the blocks of its own cell zoned too it reads
  more lines (11 and 59) and still matches and cuts the same blocks. A step matches only the blocks
  of its lines' cells whose boxes meet a line's box grown by `T` (`blocks_near`: exactly the blocks
  `match_block` reads the line for). An idle update does nothing.
- *F2-6*: the agent tools' tests (`a_scene_zones_a_street_and_builds_on_a_named_plot`,
  `a_scene_builds_a_row_house_on_a_joined_plot`, the parse refusals) pass; an isolated run of
  `metrum-game scene` (debug build) on a town of six blocks zoned by `from`/`to` (houses on one
  block's south side, shops on its east side, commercial medium on the next block's south side)
  and by `block` (industry, residential medium) gives 23 free parcels in four zoned blocks, every
  cut, the first block holding houses and shops; `query parcels` lists its 9 lines and each
  parcel's cut. A point a few metres from a corner is nearer the other street's curb: the stretch
  then lies on that side, as the drag's press does (20.6).
- *F2-7, Godot*: the five Godot tests of the paint were run headless in throwaway profiles
  (`tools/godot_isolated.py`, the round's debug library; `parcel_draw_test` under gamescope's
  headless backend); none gives a `SCRIPT ERROR`. They fail until round F3 rewrites them, each on a
  refused gesture: `paint_tool_test` ("brush previews texels", "block fill previews texels",
  "stroke previews texels", "A cancelled gesture leaves nothing to commit"),
  `parcel_paint_palette_test` ("the brush previews texels: 0", "a drag in block SW previews: 0", "the
  fill paints the block: []", "the release commits the last preview through the bridge: [], 0" and
  the drawing's follow-ons), `parcel_paint_rest_test` ("the pointer rests and the parcels are
  previewed" for each gesture), `parcel_paint_notice_test` ("zoned free parcels north of the street:
  0" and its two follow-ons); `parcel_draw_test` zones through `debug_parcel_paint_fill` (now the
  block gesture) and fails one assertion that this round changes on purpose: "a road edit asks and
  uploads no paint" (the zoned land follows the parcels a road edit cuts).

*The release record* (`free_parcels_record_on_the_benchmark_city`, the round's last commit,
release test build, eight workers on the performance cores under the exclusive timing lock,
`PARCEL_CITY_ROADS` naming the benchmark city's roads):

```bash
taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 PARCEL_CITY_ROADS=$ARTIFACTS/city30k.roads \
  $TEST_BINARY simulation::parcels::book::tests::free_parcels_record_on_the_benchmark_city --exact --ignored --nocapture
```

- Every block zoned whole by the block gesture's 2,366 lines as one step: 287 to 330 ms on one
  worker, 228 to 263 ms on eight (houses, city, shops, industry); both kernel checks clean on every
  part (20,753, 12,043, 9,316 and 10,764 free parcels in 630 blocks). The step's own work (the
  drop test of each line against the older ones, the raster's writes) runs on one thread; only the
  cuts are parallel, hence the small gain from eight workers.
- *F2-5, timed*: a line step (a stretch on one street side, its rezoning across cuts, its undo; 20
  stretches) on the city bare: 0.06 ms median, 0.15 ms worst a step, 7 blocks matched and 3 cut a
  stretch; on the city zoned whole with houses: 1.45 ms median, 1.56 ms worst, 15 blocks matched
  and the same 3 cut. The difference is the cut of a block of two cuts (round F1's cost table: six
  to eight times one cut), not a scan: the blocks read follow the stretch. The book's step is what
  a line step holds the core for (with the vegetation's bump), against a paint commit's 0.04 to
  0.15 ms (19.15, T1-5). An idle update with the city zoned does nothing.
- *F2-2 on the city*: a hundred mixed steps on the zoned city (line steps across cuts, their undo
  and redo, a street through a block drawn and removed as twenty road jobs each way), then the
  cache equal to cuts from nothing; the road jobs 1.14 ms median, 2.49 ms worst; 2,370 lines held.

**Tests removed** (they tested only what this round removes): the count, majority and centre
rule of paint (`paint/tests/zoning.rs`: three tests), the fill-and-cut sweeps and the counting
cost of paint (`paint/tests/town.rs`: three; the cut by lines is swept by round F1's tests), the
paint gesture's commit, cancel and stale refusal in the core and its pointer record
(`nodes/sim/paint/tests.rs`: four), and the rest preview of a gesture (`paint_mask/rest/tests.rs`:
three). Round W2's book tests and S1's paint round trip are rewritten for lines.

**Expectations changed** (fixtures that painted and now zone): the road-edit tests compare the
lines' hash where they compared the raster's ("a road edit writes no line"; the raster follows the
parcels); round R1b's recorded city (`PRODUCTS` of `take_cost.rs`) recorded again; the drawing
test sees no unzoned free parcel (keep empty makes none, 20.7) and the zoned land moving with a
road edit; the vegetation bump test's same-land-use step is a recolouring within one cut; round
G3's removal by grace recolours the parcel to residential medium; the save test's step after a
road edit zones a block that exists (the paint's fill there held no block and wrote nothing); the
save version's pin is 136.

**What round F3 calls.** `ParcelBook::write_lines(Vec<(LineValue, Vec<Point>)>) -> Result<LineStep,
LineError>` and `apply_lines(&LineStep, forward)`; `SimCore::zone_lines` (the step, its undo
record pushed as `ParcelPaint(PaintStep(LineStep))`, the vegetation told), `zone_stretch`,
`zone_block_at`; `book::block_lines` and `book::stretch_line` for the gestures' lines;
`free::entry_from_nothing(&FrontageLines, block, built, world)` for a preview cut off the core on
a copy of the lines with the gesture's lines drawn. `PaintGesture`'s methods keep their shapes and
refuse; `nodes/sim/render/paint_mask/rest.rs` copies the lines and cuts the touched blocks, to be
fed the drag's lines. Traps: the undo of a road edit tells the book only at the next publication
(`finalize_network_render_products`, the next frame), so a test that undoes a road must publish
before it checks; `debug_parcel_paint_fill` is now a line step on the undo stack; the raster's
changes wait in the book until the core takes them (every adoption does).

### 20.16 As built: round F3

**Status (round F3, 2026-12-07, branch `parcel-f3`, for review; lands with F2).** The player zones
by the drag in the game: the paint tile's two controls are Street (the drag along a street side and
the recolouring click) and Block (a click inside a block). Rust decides every line, end, snap and
parcel; the scripts pass world points and draw what Rust returns. The tool's face (value tiles,
the Street and Block tiles' looks, hover, curb lines of standing zoning) is round F4's.

**First: the two failures of F1b with F2** (one commit before the drag).

1. *The widening's product* (`take_cost.rs`, `the_take_leaves_the_city_as_recorded`). Widening the
   house block's south street by two lanes moves its south curb from `z = -145` to `-141.5` and
   leaves the block's west curb running from (-145.000, -57.000) to (-144.980, -139.785); the kept
   built house parcel west of the block's middle has its curb vertex (-144.988, -106.908) 0.06 mm
   outside that curb. Before F1b the houses' cut of the widened block gave no free parcel at all
   (its record not failed: the strips gave none); F1b's rule of 20.3 step 1 (a built parcel's
   vertex left outside the split outline within the rounding is put on its nearest edge) puts it
   on the curb, and the cut gives four free house parcels along the new south curb on the land of
   the taken houses (x -145 to -55, z -141.5 to -106.9). The cut is right and F2's record was a
   fault's; the widening's edit hash is recorded again with this cause beside it. The stroke's
   product and both undos are the same bytes.
2. *The painted town's residential medium* (`a_painted_town_grows_on_parcels_of_every_land_use`).
   F1b's 5 mm take-out seam moved the shops' and industry's parcels beside the houses' claims by
   3 mm (an industry parcel's edge from `z = -65.502` to `-65.505`), so their keys changed, and a
   key seeds growth's choice of asset: a machinery factory at (225, -90.5) where a food factory
   stood at (225, -95.5) by hour 2, fewer jobs, and a town that settles at 19 households by day 9
   and grows no more to day 17, demanding no row house. The centre street's 14 medium parcels are
   the same polygons and keys in both trees, and the book gives a row house (40 by 30 m) the same
   joined plot of two parcels on each of the two medium blocks: a fixture's sensitivity, no fault
   of the cut. The fixture zones the west cross street's north half residential medium too
   (`GrowthScenario::painted_town`), with the cause in its comment; the town's other users
   (`parcel_save_cases`, `parcel_life_cases`, the yard test) pass unchanged.

**What is built.**

| Thing | Where |
| --- | --- |
| The run: the pick (the street edge nearest the press among the store's blocks within 50 m, exact squared distances, the first block by key and edge in outline order on a tie), followed both ways through a cap (two street edges of different sides meet only there, 3.9) and across a cut of the land (a land edge, and another block's street side beginning within 2 mm of the end, the same way); places by 7.2's lengths; the stretch's points; the frontage ends of parcels on it; the snap; the recolouring click's lines | `nodes/sim/paint/run.rs` |
| The session: `ZoningDrag` (`press` under the core, `begin` off it, `move_to`, `commit`, `cancel`, `refuse`), `DragControl`, the words (`DRAG_TO_REZONE`, `PARK_REFUSED`, `TOO_SHORT`, `CHANGED`) | `nodes/sim/paint/drag.rs`, tests in `drag/tests.rs` |
| The live preview: `RestCopy::of` (the copies, once a press, from the run's box grown by `T`), `RestCopy::index` (the built land indexed off the core), `RestPlan::cut` (a copy of the lines with the gesture's lines drawn under the commit's ids, every copied block whose box meets a line's grown box cut from nothing in parallel, each chunk's list merged), `RestChunk::lay` | `nodes/sim/render/paint_mask/rest.rs` |
| The stretch's curb line: `OutlineStrips::fill_lines`, `curb_mesh`, `OutlineLook::Stretch` (look 3) | `nodes/sim/render/paint_mask.rs` |
| The bridge (below) | `simulation_node/paint_api.rs`, `parcel_draw_api.rs` |
| The tool, the controls, the drawing | `godot/scripts/tools/paint_tool.gd`, `ui/paint_controls.gd`, `renderers/parcel_outlines.gd` (the previewed chunks and the curb line), `renderers/parcel_paint_overlay.gd` (its texel preview gone), `core/input_manager.gd` (one connection gone) |

**The bridge's calls as built.**

| Call | Arguments | Returns |
| --- | --- | --- |
| `paint_begin(control, value, at)` | `control` 0 Street, 1 Block; `value` 0 erase, 1 to 9 the land uses, 10 keep empty (11, park, is refused with its words); `at` `Vector2(x, z)` metres. Drops a drag in progress. Waits for the core and holds it for the pick and the copies. | The answer: `active`, `control`, `length_m` (the stretch along the run), `least_m` (the cut's `W`, 0 for erase and keep empty), `long_enough`, `lines`, `reason` (empty for none), `pending` (a preview cut in flight or waiting), `curb` (the stretch's lines laid on the published ground as the outlines' triangle list: `vertices`, `uv`, `uv2`, `custom0`, `indices`). Inactive for an unknown control or value, no street within 50 m or a Block press in no block. |
| `paint_move(at)` | as above | The answer. Never takes the core; a move whose lines changed starts the preview's cut when none is in flight. |
| `paint_commit(at)` | the release point | `written` (lines the step wrote), `click`, `reason`. Waits for the core. Drops the preview. |
| `paint_cancel()` | | Nothing; never takes the core. |
| `paint_preview()` | | `ready`; once landed `chunks` (`x, z` pairs), `meshes` (each chunk's whole outline mesh), `blocks`, `cut_ms`, `lay_ms`; `pending`. A result the lines moved on from is not given. Never takes the core. |
| `get_zone_previews()` | | Previews cut since the node was made (the idle tests' count). |
| `paint_values()`, `paint_refusal_at(at)`, `debug_parcel_paint_fill(at, value)` | as before | as before |

`start_parcel_rest_preview`, `ParcelRestJob`, `get_parcel_rest_plans` and
`try_get_parcel_paint_preview` are gone, with `paint_mask::preview_masks`.

**Decided where the design was silent, for review.**

1. *Which cuts a run crosses:* every cut of the land where another block's street side begins
   within 2 mm of the run's end the same way (a world cell's line and a hole cut alike), not the
   cell line alone; a closed side (a ring) is a run from its first edge and does not wrap.
2. *The blocks near a press* are those whose boxes lie within 50 m of it; a press with no street
   edge within 50 m takes nothing.
3. *The snap's tie* goes to the smaller place along the run ("the smaller length"), the press's end
   snapped once at the press; the frontage ends are the vertices of the run's blocks' parcels
   (free and built, within 5 mm of the run) where one of the parcel's edges leaves the curb.
4. *The click:* the parcel under the press, free or built; a land use of the same cut but the
   same land use writes nothing; erase and keep empty clicked on a parcel say "Drag along the
   street to rezone"; the recolouring's line ends are rounded into the parcel's frontage (rounded
   out, a line's end 1 mm past the run's would move the run's end and re-cut its parcels).
5. *The Block control* writes the pressed block's lines at the release wherever the pointer is.
6. *A changed city:* a release whose copied blocks no longer stand as the store holds them, or whose
   lines changed (the book's line-step counter), writes nothing and says so; built parcels added
   meanwhile by growth do not refuse it (the preview then lacks them).
7. *The preview's drawing:* the previewed chunk meshes stand in place of the standing ones until
   the next landed preview, the release or a cancel; the stretch is a 4 px line of look 3 in the
   value's colour (the outline palette's colour and width: F4's to choose).
8. *Rest:* round X1's rest stays only for the reason line with no drag; during a drag the preview
   is live.

**The bars, as run** (debug test build of the round's last commit unless named).

- *F3-1, preview equals commit.* Rust (`the_preview_of_the_last_move_is_what_the_release_zones`,
  `the_press_takes_the_run_of_the_nearest_street_edge`): on round W2's grid town, a stretch of
  houses, shops, city and industry, a rezoning across cuts, an erase, a keep empty, a Block click,
  a stretch across the world cell's line and one round a dead end's cap: every touched block's
  previewed entry (polygons, land uses, keys, zoning) equals the cache's after the release, and
  the cache equals cuts from nothing; a cancel writes nothing and leaves the free revision.
  Godot (`parcel_paint_rest_test`, by pointer events): a drag of industry over houses, a Block click
  of shops and a drag of residential medium, each held still: the previewed chunk's mesh arrays
  equal the standing mesh laid after the release (744, 548 and 960 vertices); a move back to the
  press and Escape show the standing meshes, the same objects.
- *F3-2, only the marked stretch.* The user's case by coordinates: houses dragged from x = -140 to
  -75 along block (-100, -100)'s south street, shops from z = -120 to -62 along its east street:
  every line's points on its curb between its ends; three house parcels (27.8, 16.5 and 20.7 m
  wide) on the first, one shop parcel (58 m) on the second, every free parcel of the block fronting
  its own line, nothing elsewhere. A click beside a road and a click in a block's middle write no
  line; the Street control never zones a block.
- *F3-3, the events* (`drag/tests.rs`): the pick and its tie to the smaller key (a press on the
  centre line between two curbs), the nearer curb a metre off it, nothing within reach of a field's
  middle; the run across the cell lines (the land round the grid, four blocks); a run side, cap,
  side round a dead end (a drag round it zones 60 m and more); the same line either way from the
  press; the snap to the run's end (1.5 m short of a curb return), to a parcel's frontage end
  (pressed 2 m past it), the nearest and the smaller on a tie (`snap`'s own cases); 20 m of shops
  refused with `TOO_SHORT` and nothing written, 3 m of erase and of keep empty written; the
  recolouring click on a middle parcel and on both end parcels of a run (polygons unchanged, the
  land use residential medium), across cuts `DRAG_TO_REZONE` and nothing written; a road drawn
  through the block while the pointer is down: `CHANGED`, nothing written; a second press drops
  the first; park refused.
- *F3-4, undo and redo* (`each_gesture_is_one_undo_step`): a drag, a Block click (four lines) and a
  rezoning drag, each one step; after each undo and redo the lines (ids included), the raster's
  chunks and every entry equal the state before or after; a road through the zoned block after the
  last gesture: the road's undo first gives the gesture's parcels back, the next undo the step
  before. The refused undo's notice is round X1's, unchanged (`parcel_paint_notice_test` passes).
  Godot (`paint_tool_test`): a drag's undo and redo through the simulation thread take its shop
  parcels away and back; `parcel_paint_palette_test` does the same by Ctrl+Z and Ctrl+Shift+Z.
- *F3-5, no hitch* (`drag_record_on_the_benchmark_city`, release test build of the round's
  last code commit, eight workers on the performance cores under the exclusive timing lock; the
  benchmark city's roads as round F2's record reads them; 21 sampled presses, 17 of them on a
  street, each dragged 20 moves of 3 m with shops; ms, median and worst):

  ```bash
  taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 PARCEL_CITY_ROADS=$ARTIFACTS/city30k.roads \
    $TEST_BINARY nodes::sim::paint::drag::tests::drag_record_on_the_benchmark_city --exact --ignored --nocapture
  ```

  | City | Press, core held | Move, no core | Cut a move, off the core | Release's step, core held | Chunks a preview |
  | --- | --- | --- | --- | --- | --- |
  | Bare | 0.012; 0.039 | 0.000; 0.002 | 0.015; 0.152 | 0.047; 0.086 | 1 |
  | Zoned whole with houses | 0.111; 0.153 | 0.000; 0.001 | 0.958; 1.130 | 1.399; 1.617 | 0 or 1 |

  The core is held at the press only (0.012 to 0.111 ms at the median, 0.153 at worst), within a
  paint move's 0.02 to 0.17 ms (19.15); a move holds it not at all. The release's step is round
  F2's line step (0.06 to 1.45 ms at the median there; 0.047 and 1.399 here, 1.617 at worst
  against F2's 1.56). The run across the most blocks among the sampled presses has 2 sides in 2
  blocks, 534 m: pressed at its start and dragged to its end, the press 0.010 and 0.089 ms, the cut
  0.105 and 1.561 ms (worst 0.124 and 1.641), 2 chunks uploaded. Met, with the run "across the
  most blocks" the longest of the sample, not a search of the city.
- *F3-6, idle is free.* Godot: with the tool not chosen, no preview is cut or drawn
  (`get_zone_previews`, the outlines' counters) and the drawings ask and upload nothing; with it
  chosen and the pointer still, nothing is asked, cut or uploaded over 30 frames and the tool has
  no frame work (`is_processing` false); a preview landed and the pointer still for a second cuts
  and draws nothing more. Rust: a move takes no core; a preview is cut only by a move that changed
  the lines, a press with lines, or a poll after one.
- *F3-7, the Godot tests.* `paint_tool_test`, `parcel_paint_palette_test`, `parcel_paint_rest_test`,
  `parcel_paint_notice_test` (headless) and `parcel_draw_test` (gamescope's headless backend, 640
  by 480) each passed five times in a row, alone in throwaway profiles made by
  `tools/godot_isolated.py` with `DISPLAY` and `WAYLAND_DISPLAY` unset, under the run lock, on the
  round's debug library; no `SCRIPT ERROR` in any log. The draw test's probes are round X1's (tint
  (0.0863, 0.2745, 0.5647), outline (0.9882, 0.9922, 0.9922), unzoned (0, 0, 0), first vertex
  (355.02, 0.149251, 106.715)); the stretch along block B's curb reads (0.7765, 0.8235, 0.9843),
  blue first, as the shops' colour.
- *F3-8, nothing else moved.* `cargo test --lib` in debug: 4,030 passed, 0 failed, 328 ignored
  (373 s); the paint's, the drawing's and the bridge's modules 17 passed, 2 ignored, in 1.8 s. No
  expectation of the book's, the frontage's, growth's, the save's, the road edits' or the cell
  tools' tests changed but the two of the first step.

**Tests removed** (their subject went): `nodes/sim/paint/tests.rs`,
`a_paint_gesture_is_refused_and_a_line_step_undoes_on_the_shared_stack` (the refused gestures; its
undo half is `each_gesture_is_one_undo_step`); `paint_api.rs`, `tool_value_and_point_codes_are_checked`
(the brush's tool codes and radius; the point's rounding kept as `points_are_checked`) and
`the_preview_is_packed_by_chunk` (the texel preview's packing); `paint_mask/tests.rs`,
`a_preview_marks_its_texels_over_the_committed_paint` (`preview_masks`).

**Godot assertions dropped**, with the behaviour they tested: `paint_tool_test`: a texel preview
packed by chunk (its runs, its count, its values), "the commit writes the last preview", "the same
gesture again changes nothing", undo and redo by the texels previewed (now by the shop parcels
drawn), the radius's cancel, its control and its metres, "Fill hides the radius" (the brush and
texel preview went); `parcel_paint_palette_test`: "the preview is fed to the paint overlay" and the
overlay's preview cleared at the release (the tint's preview went; the outlines' preview is
asserted instead), the brush's, fill's and stroke's texels (now the drag's stretch, the Block
click's lines and a second drag); `parcel_paint_rest_test`: "a pointer moving faster than the rest
time plans nothing", "one plan, one mesh a chunk" and "the next rest previews again" (the rest
during a gesture went: the preview is live; a still pointer after it still cuts nothing);
`parcel_draw_test`: "a road edit asks and uploads no paint" (the zoned land follows the parcels a
road edit cuts, round F2; now "uploads the zoned land of that chunk alone"), the park preview in
one chunk, its pixel and its clearing (texel previews went; the drag's curb line, its pixel and
its cancel instead).

**What round F4 needs.** The answer and the preview's dictionaries above; the controls' tiles in
`paint_controls.gd` (`_controls`, `_values`, the status and reason labels); the stretch's look is
`LOOKS[3]` in `parcel_outlines.gd` (`STRETCH_LOOK`, its colour set per value from `paint_values`),
drawn by `OutlineLook::Stretch` in Rust; standing zoning has no curb line yet (20.8's "zoned
frontage"); hover is not built. Traps: the tool's `preview["pending"]` follows its poll, a test
waits on it and on `is_processing()`; the enum is `DragControl` (`Control` shadows Godot's class);
a click is decided in Rust (release within 1 m of the press), so the release must pass its point;
`get_zone_previews` counts cuts, not landed previews; the press copies the blocks within the run's
box grown by 4 m, so a Block press on a large block copies its neighbours too.

### 20.17 As built: round F4

**Status (round F4, 2026-12-08, branch `parcel-f4`, for review).** The tool's face: what a press
would take is drawn before the press, zoned frontage is drawn along the curb whether or not it has
parcels, the tiles are the tool's own (no park) and every word the player reads comes from Rust.

**What is built.**

| Thing | Where |
| --- | --- |
| The hover: the Street control's run by `Run::pick` (the press's own routine), the Block control's block by `block_at` and its lines by `block_lines` (the Block press's and the block gesture's own); the parcel under the pointer (a parcel of the zoned block holding it, free or built, else a built parcel by ascending id) | `nodes/sim/paint/hover.rs` (`Hover::at`, `lines`, `status`); `run.rs` (`block_at`, shared with `ZoningDrag::press` and `SimCore::zone_block_at`) |
| The zoned frontage's curb lines: one line per zoned piece of a block's zoning (`BlockZoning`, the cache's own match), its points as the drag's stretch over the same places (`Run::stretch` on the side's run), in the value's look | `run.rs` (`zoned_curbs`); `render/paint_mask.rs` (`ChunkParcels::curb_*`, `parcels_in_chunk`, `kept_blocks`, `OutlineStrips::fill`) |
| Blocks zoned only with keep empty (no entry in the cache: no land use) | `paint_mask.rs`, `kept_blocks`: the chunk's owned blocks with no entry whose box a keep-empty line's grown box meets are matched when the chunk is planned; the revision hashes the ids of the keep-empty and erase lines that can zone them (no match at the revision) |
| Revisions | `parcels_revision` hashes each painted block's zoning too, and the kept blocks; `draw_epochs` gains the line steps (`[5]`), the ground moves to `[6]`: a keep-empty step cuts nothing |
| The preview's curb lines | `paint_mask/rest.rs`, `merged`: the touched blocks' lines from their new entries (or, with none, their new zoning), the others' copied, in the chunk's order, so a previewed chunk equals the chunk after the release |
| The snap's marks: each end of the stretch on a snap place (the run's end or a parcel's frontage end), a 4 m line across the curb into the land | `drag.rs` (`ZoningDrag::marks`, `SNAP_MARK_MM`), `run.rs` (`Run::tick`) |
| The words: the values' names and tooltips, the tool tile, the two controls' tiles, the drag's status line, the release's line, the hover's line, no street within reach, not in a block | `nodes/sim/paint/words.rs` (the one place); `drag.rs` (`status`, `said`, `parcels_fronting`) |
| The tool's values | `words::TOOL_VALUES`: the nine land uses by id, keep empty, erase; no park. The core's park refusal (`PARK_REFUSED`) stays for round F5 |
| Scripts | `tools/paint_tool.gd` (hover: one question a frame at most, asked again on a held core, none over the interface or with the pointer still; Escape and right-click take the key), `ui/paint_controls.gd` (tiles from Rust, codes by position, a status line of fixed width), `ui/zoning_panel.gd` (the tile's words from Rust), `renderers/parcel_outlines.gd` (`LOOKS`, the hover's mesh) |

**The bridge's new calls and keys.**

| Call | Returns |
| --- | --- |
| `paint_hover(control, at)` | `busy` (a held core or a road commit's job: ask again next frame); else `ms` (the core held), `changed`; when changed: `found` (a press here takes a run or a block), `parcel`, `status`, `curb` (look 4). A still answer is not laid again. |
| `paint_hover_clear()` | Forgets the last hover drawn. Never takes the core. |
| `get_paint_hover_counts()` | `[questions answered, meshes laid]` |
| `paint_values()` | Now the tool's eleven values in tile order, each with `tooltip`. |
| `paint_control_tiles()`, `paint_tool_tile()` | The control tiles (`code`, `icon`, `name`, `tooltip`) and the tool tile (`name`, `tooltip`). |
| `paint_begin`, `paint_move` | The answer gains `status` and `snaps`; `curb` holds the snap marks (look 15). A press that takes nothing says why (`reason`). |
| `paint_commit` | Gains `line` (the release's words) and `parcels` (free parcels of the value fronting the new lines). |
| `try_get_parcel_draw_epochs` | Seven numbers: `[5]` the line steps, `[6]` the ground. |

**Where every look is set** (for the visual round: values, not code). The look numbers:
`OutlineLook::number` (`render/paint_mask.rs`): 0 free, 1 free not zoned, 2 built, 3 stretch, 4
hover, 5 to 14 the curb of value code 1 to 10 (`CURB_LOOK_BASE` + code), 15 snap. Colour, width in
pixels, dash and gap: the one table `LOOKS` in `renderers/parcel_outlines.gd`; a colour of `null`
there is the value's, from Rust's `paint_values` (`paint_api.rs`, `paint_colour`: a land use's
zoning profile colour, `KEEP_EMPTY_COLOUR`, `ERASE_COLOUR`), used by the stretch (3), the snap (15)
and each curb look. Keep empty's curb is dashed (8 px on, 6 off). The snap mark's length is
`SNAP_MARK_MM`; the lines' lift `OUTLINE_LIFT_M`; the status line's width `STATUS_WIDTH`
(`paint_controls.gd`). Every word: `words.rs`.

**Decided where the design was silent, for review.**

1. *The hover reads the core under a try-lock*, not a published copy: the pick reads the store's
   blocks within 50 m, as the press does; a copy would be a second spatial index of the store. Its
   hold is recorded below.
2. *The hover's run is drawn whole* (the side and its continuations), in look 4; the Block hover
   draws the lines the click would write (not the sides kept empty).
3. *The parcel under the pointer* is outlined in the hover's look with its land use and "free" or
   "built"; with none under the pointer the status line keeps a release's words until the hover
   has something to say.
4. *A snap is marked* when a stretch's end lies on a snap place, whether the pointer was pulled
   there or lay on it.
5. *Keep empty's curb lines on a block with no land use* are derived when the chunk is planned
   (match of those blocks only); a block whose cut fails (no entry with a land use zoned) draws
   no curb line: rare, counted by the cut's own counters.
6. *The release's count* is the free parcels of the value in the blocks the lines can zone with
   two vertices on a new line; a Block click counts the block's.
7. *Escape and right-click during a drag take the key*: the drag ends and the tool stays (before,
   Escape also left the tool).
8. *The tiles' order*: residential low, medium, high, commercial low, medium, high, industrial low,
   medium, high, keep empty, erase.
9. *A hover over the street with no parcel says nothing*: the status line keeps the last
   release's words until the hover has something to say (a parcel, or no street within reach).
10. *The agent tools drive the tool* (`drag`, `hover`, `undo`, `redo`), with a check that every
    free parcel fronts a line of its own land use (`stray_free_parcels`): the play-through needed
    the drag's run (across cuts of the land, round a cap), which the `zone` operation's one-side
    stretch does not follow.

**The bars, as run** (2026-12-08; debug test build of the round's last commit unless named).

- *F4-1, hover equals press* (`the_hover_is_the_press`, `the_hover_is_the_press_on_the_benchmark_city`):
  on round W2's grid town with two lines zoned, 225 points on a 33 m grid: the hover's run is
  the press's at each (163 with a run, 62 with none), the Block hover's lines the Block press's
  (166 in a block). On the benchmark city, bare and zoned whole with houses, 701 points each (21
  sampled presses, 20 places along each run on the curb and 2 m out on the street; 697 with a
  run): equal at every one. Far from every street the hover finds nothing, draws nothing and says
  `NO_STREET`; over a house parcel it outlines it and says "... · free".
- *F4-2, the curb lines* (`the_curb_lines_equal_a_derivation_from_nothing`): 63 steps on the grid
  town (20 gestures of every value, keep empty on a block with no land use, Block clicks, a
  recolouring click, the undo of each line step and ten redos, a street through a zoned block
  and its undo twice, ten gestures again): after each, every chunk's curb lines from the cache
  equal the matching's from nothing, each in its value's look, none for erase; after each
  gesture that wrote, each previewed chunk's curb lines equal the chunk's after the release. On
  the benchmark city (`a_session_on_the_benchmark_city`): 17 drags of every value from 21 sampled
  presses (4 with no street within reach), 80 m each, the same checks, then all taken back.
- *F4-3, cost* (`face_record_on_the_benchmark_city`, release test build of commit `b7fbba7e2`'s
  code, eight workers on the performance cores under the exclusive timing lock; ms, median and
  worst):

  ```bash
  taskset -c 0,2,4,6,8,10,12,14 env RAYON_NUM_THREADS=8 METRUM_DEBUG=0 PARCEL_CITY_ROADS=$ARTIFACTS/city30k.roads \
    $TEST_BINARY nodes::sim::paint::drag::face_tests::face_record_on_the_benchmark_city --exact --ignored --nocapture
  ```

  | City | Hover question, core held (try-lock) | Chunk plan, core held | Release's step | Its parcel count |
  | --- | --- | --- | --- | --- |
  | Bare | 0.003; 0.009 | 0.010; 0.016 | 0.115; 0.177 | 0.002; 0.004 |
  | Zoned whole with houses | 0.003; 0.076 | 0.048; 0.091 (2,366 curb lines in 107 chunks) | 1.452; 1.605 | 0.004; 0.006 |

  The hover holds the core under a try-lock for its pick and the parcel's lookup only (340 points
  a city). Along each of 17 runs, 20 pointer places on the street give one answer: one upload (the
  Godot test: three moves along one run lay one mesh). A line step moved the revision of exactly
  the chunks that own the blocks it cut (one chunk in each of 17 steps): no other chunk is laid
  again. The release's step with its count, 1.456 ms at the median, is 4.1 % over round F3's
  record (1.399) and 1.7 % over F3's record run again in the same session (1.432; worst 1.594):
  under the 10 % finding line; the step itself is round F2's, unchanged. Idle (Godot,
  `parcel_zoning_face_test`): 120 frames with the tool off and 120 with it on and the pointer
  still ask, cut and upload nothing (the hover's questions, its meshes, the outlines' fetches and
  uploads, the drag's previews).
- *F4-4, the tiles and the words* (`parcel_zoning_face_test`, `paint_tool_test`): the tool tile,
  eleven values in Rust's order with Rust's names and one-line tooltips, no park, Street and
  Block with Rust's tooltips; a short stretch says "of at least" during the drag and "too short"
  at the release; the release names its parcels; the snapped end is marked (look 15); keep empty
  says "Kept ... empty"; every word from `nodes/sim/paint/words.rs` (the press's refusals, the
  drag's `drag_status`, the release's `release_line`, the hover's `hover_status`, the tiles'
  `value_tooltip`, `CONTROL_TILES`, `TOOL_TILE`); the scripts choose none.
- *F4-6, the Godot tests*: `parcel_zoning_face_test` (new, in `run.sh`'s list),
  `paint_tool_test`, `parcel_paint_palette_test`, `parcel_paint_rest_test`,
  `parcel_paint_notice_test` (headless) and `parcel_draw_test` (gamescope's headless backend,
  640 by 480) each passed five times through `tools/godot_isolated.py` in throwaway profiles under
  the run lock, on the round's debug library; no `SCRIPT ERROR` in any log. `cargo test --lib` in
  debug: 4,034 passed, 0 failed, 331 ignored (316 s); the paint's, the drawing's, the bridge's
  modules and the agent tools' drag test 21 passed, 5 ignored, in 2.1 s. No expectation of the
  kernel, the block maker, the frontage, the book, growth, the lifecycle, the save or the road
  edits changed.

**The play-through** (the agent tools' new operations on the starter town, a 2 km world with a
main street and three cross streets ending in dead ends; `metrum-game scene`, debug build).
Houses (9 parcels on 210 m) along the west cross street's east side, shops (5 on 210 m) on the
centre street's west side of the same land, city (3 on 160 m) along the main street's south side,
industry (6 on 210 m), residential medium across the world cell's line at x = -512 (18 on 400 m,
two blocks), shops towards the east street's north dead end (1 on 35 m), a recolouring click (one
house to residential medium), keep empty (100 m), an erase of 40 m, a Block click, 10 m of shops
(refused with its numbers), the nine steps undone and redone (the book's numbers equal at each
state), three days of growth (5 built parcels), and the houses' built stretch rezoned with shops.
After every gesture: `stray` 0 (every free parcel fronts a line of its own land use) and the curb
lines counted per chunk. Rough edges, with coordinates:

1. *Fixed:* the status line grew with Rust's words, so the centred tiles moved under the pointer
   between its move and its click (the face test missed its tiles). The line has a fixed width,
   its text clipped.
2. *Fixed:* Escape during a drag also left the zoning tool. The drag's cancel takes the key.
3. *Fixed:* a move before a press left a hover question waiting, which replaced the release's
   words at the next frame. The press drops it; a hover with no words keeps the release's.
4. *Fixed:* a hover over the interface asked Rust and changed the words under the tiles. It keeps
   its last answer there.
5. *Left, the block maker's:* the starter town's cross streets end at z = 250 and -250 without a
   cap: the large land beside them is cut square at the street's end ((195, 250) to (134.5, 250),
   a land edge), so a drag towards (200, 256) stops at the end of one side (243 m), as the hover
   shows. The run goes round a cap where the block has one (round F3). Recommendation: the block
   maker carries the curb round a dead end of large land (`blocks/`).
6. *Left, with words:* a Block click at (100, 100), in open land 95 m from every street, is in no
   block (large land reaches only so far from its streets); the hover finds no block there and the
   words now say "No block here: click inside a block, near its streets".
7. *Left, with words:* rezoning the built houses at (-197, -230) to (-197, -150) with shops gives
   no parcel (the built parcels stay, the land between them is too narrow): the release says
   "80 m zoned, but no parcel fits there". On the benchmark city zoned with houses, 7 of 17 shop
   stretches of 60 m gave none (the houses' claims, 20.13 risk 1). The preview shows it before the
   release.
8. *Left:* a click with a value of another cut on a built parcel says "Drag along the street to
   rezone", as 20.6 says; a player may expect a click to rezone. As designed.

No stills were taken: every item above is read by numbers, and the hover is a pointer state the
stills tool does not shoot.

**Tests removed:** none. **Godot assertions changed:** `paint_tool_test`'s "Twelve values" and
"Value %d is listed whole" by code index became eleven values in Rust's order with tooltips and no
park; the value tiles are found by their code (`value_tile`) in the four paint tests, not by their
place. **Rust tests changed:** `paint_mask/tests.rs` reads a look's number by `OutlineLook::number`
and the gates as six numbers.

**What round F5 and the visual round need.** Park: `PARK_REFUSED` and the bridge's refusal of code
11 (`paint_api.rs`, `paint_begin`), `Paint::Park` in the palette and colour (`paint_colour`,
`get_parcel_paint_palette`), the old paint's values (`parcels/paint/value.rs`) go with F5; the
tool no longer lists park (`words::TOOL_VALUES`). The looks: see "Where every look is set" above;
the shader holds 16 looks, all used (`OutlineLook::number`). The words: `words.rs`. Traps: the
hover is asked by `_process` only after a pointer move with no drag and stops when answered; a test
waits until the tool stops processing (`docs/debug.md`). Blocks zoned only with keep empty have no
cache entry; their curb lines come from `kept_blocks` at the chunk's plan and its revision. The
draw gates are seven numbers now.

### 20.18 As built: round F5

**Status (round F5, 2026-12-08, branch `parcel-f5`, for review).** What was left of the paint is
gone: the brush, block fill, the stroke along a road side, the paint session, the paint values
and the park. The parcel system has one zoning model, the frontage lines of 20.2, and one tool,
the drag of 20.6. Nothing the game computes moved (the products below). The undo trap round F4's
play-through met is the shared undo stack's rule, not the lines' record; it is reproduced,
tested and left with a proposed row. The modules and the bridge's calls keep their `paint` names.

**The inventory** (every item of 20.9's "Goes" column and every park read of the parcel system
under `simulation/parcels/`, `nodes/` and `godot/`; the cell zoning's and the assets' own parks
are not the parcel system's):

| Item | Where it was | State |
| --- | --- | --- |
| The brush, its radii, counters and trace; the dead band | `parcels/paint/brush.rs` | Removed now (no reader outside its tests since F3) |
| Road land for the brush (`RoadEdge`, `RoadLand`, `RoadbedLand`, `near_road`, `ROAD_REACH_MM`) | `paint/roads.rs` | Removed now (read only by the brush) |
| Block fill (`fill_changes`) and its `block_at` | `paint/fill.rs` | Removed now; the Block gesture's pick is `nodes/sim/paint/run.rs`, `block_at` (F4), the old one's only reader was the stroke |
| The stroke's band and its curb places (`Stroke`, `stroke_changes`, `stroke_depth`) | `paint/stroke.rs` | Removed now; the drag's places are `run.rs`'s (F3) |
| The paint session (`PaintSession`, `PaintTool`) and its texel set (`TexelSet`) | `paint/session.rs`, `paint/change.rs` | Removed now (no reader since F2 refused the gestures) |
| The paint values (`Paint`, `PAINT_VALUES`, `kept_by_fill`) and park (code 11) | `paint/value.rs` | Removed now: the raster holds a land use or none (`RASTER_CODES`, 10 codes); `TexelChange` holds land uses |
| The park's refusal (`PARK_REFUSED`, the bridge's code 11) | `nodes/sim/paint/drag.rs`, `paint_api.rs` `paint_begin` | Removed now: code 11 is an unknown value, as 12 is |
| The park's colour (`PARK_COLOUR`, `Paint::Park` in `paint_colour`) and the palette's entries 10 and 11 | `paint_api.rs`, `parcel_draw_api.rs` `get_parcel_paint_palette` | Removed now: `paint_colour` takes a `LineValue`; the palette gives the nine land uses |
| The texel previews' palette entries (`PREVIEW_BIT`, `PREVIEW_ALPHA`, `ERASE_PREVIEW`) | `render/paint_mask.rs` | Removed now (no mask byte carries the preview bit since F3); the palette keeps its 32 entries, the shader's row |
| Park in the lifecycle's read and the vegetation's rule | `allocator/parcel_land.rs` `painted_land_use`; `vegetation_api/painted_land.rs` | Removed now (the match arm and the doc lines); the reads are unchanged |
| Park in the scripts' headers; the Godot test's "Park is refused with its words" | `tools/paint_tool.gd`, `ui/paint_controls.gd`, `tests/paint_tool_test.gd` | Removed now; the test asks that code 11 begins nothing |
| "No park" in the face test and `words::TOOL_VALUES`' doc; the agent tools' parse test of `"value": "park"` | `parcel_zoning_face_test.gd`, `words.rs`, `game_cli/tests.rs` | Stay: they test that the tool offers no park and that a scene naming it is refused |
| The gesture refusal (`GESTURE_REFUSED`) | `nodes/sim/paint.rs` | Gone already (F3) |
| The raster's save, the counts and the majority, `rect_centre_texel` | `save/`, `paint/zone.rs`, `book/` | Gone already (F2) |
| The texel previews, the brush radius, the three gestures in the scripts | `render/paint_mask.rs`, `tools/paint_tool.gd`, `ui/paint_controls.gd` | Gone already (F3) |
| `debug_parcel_paint_fill` | `parcel_draw_api.rs`; read by `parcel_draw_test.gd` (three calls) | Stays: the block gesture for tests (F2); its name is the open rename's |
| Dead bridge calls, signals and variables | `paint_api.rs`, `parcel_draw_api.rs`; the tool's scripts | None found: each of the 16 `paint` calls and 6 draw calls has a script reader; each of the tool's five signals a listener |
| The raster's lattice accessors (`texel_at`, `centre`, `size`, `scan`, `chunk_bytes`) | `paint/raster.rs` | Stay: `texel_at_fraction` is the lifecycle's read, `scan`, `size` and `texel_at` the tests', `chunk_bytes` the bytes the recorded products of the road-edit scenarios and the drag's undo test hash |

**Removed, by line counts** (`git diff --numstat` of the removal commit): 2,521 lines out, 208 in,
27 files. `simulation/parcels/paint/` went from 3,060 lines to 761: `brush.rs` 365, `roads.rs`
291, `stroke.rs` 259, `session.rs` 207, `value.rs` 75 and `fill.rs` 63 whole (1,260 lines of
code), the paint's tests 957 (`tests.rs` 213, `tests/gestures.rs` 454, `tests/session.rs` 290),
`change.rs` 105 to 20.

**Tests removed** (16; each tested only what went; what stayed is covered as named):
`a_point_is_road_or_land_with_its_distance`, `a_wedge_at_a_vertex_tells_road_from_land` (the
brush's road land); `the_disc_holds_the_texel_centres_within_its_radius_at_three_radii`,
`a_segment_stamps_every_texel_it_touches_in_order`, `a_drag_gives_the_same_texels_at_two_sampling_rates`,
`a_road_between_cursor_and_texel_holds_the_brush`, `after_crossing_a_road_the_brush_waits_out_the_dead_band`,
`a_brush_through_real_roads_paints_one_side` (the brush); `block_fill_paints_the_block_and_never_keep_empty_or_park`,
`block_fill_on_large_land` (block fill; the Block gesture is F3's `a_click_recolours_within_a_cut_and_nothing_else`
and F2's `the_cache_follows_lines_roads_and_built_parcels_in_the_game`);
`the_stroke_paints_a_band_beside_the_curb_clipped_to_the_block` (the stroke; the drag is F3's
`the_press_takes_the_run_of_the_nearest_street_edge`); `preview_equals_commit_and_undo_and_redo_restore_the_raster`,
`a_cancelled_gesture_changes_nothing_and_a_commit_clears_redo`,
`a_brush_gesture_after_the_first_allocates_nothing_per_texel` (the paint session; the drag's
preview, cancel and undo are F3's `the_preview_of_the_last_move_is_what_the_release_zones`,
`a_drag_whose_streets_changed_writes_nothing`, `each_gesture_is_one_undo_step` and this round's
matrix); `every_code_names_one_value` (the paint values; the line values' is F1's);
`a_set_holds_each_texel_once_and_keeps_its_memory` (the texel set). Moved, not removed:
`texel_centres_never_lie_on_a_world_cell_line` into `raster.rs`.

**Expectations changed, all in removed code's tests:** the raster's tests write land uses where
they wrote park and keep empty (`raster.rs`); the vegetation rule's bar T3-2 checks that another
land use (industrial high) gives what houses give, where it checked keep empty and park, which the
raster no longer holds (`painted_land/tests.rs`); the palette's test checks entries past the nine
land uses clear, where it checked the preview entries (`the_palette_draws_none_clear`); the mask
off the lattice writes codes 1 to 9, not 1 to 11; the drag's test refuses a press with
`NO_STREET` where it refused park; the Godot `paint_tool_test` asks that code 11 begins nothing.

**The products that must stay, and stayed** (the debug suite of the round's commits, unchanged
expectations): the road-edit scenarios' recorded products (`take_cost.rs`, `PRODUCTS`: the
stroke's and the widening's edit hashes, their zoned land hashed from the raster's chunk bytes as
before); the book's cache and raster against cuts from nothing (F2's 120 mixed steps, F3's and
F4's drag and face tests); the painted town's growth and save (`parcel_save_cases`,
`parcel_life_cases`); the vegetation rule's stands; the save's round trip (format 136, no step);
the six Godot tests of the tool (below). The first suite run after the removal failed one
product, the take's city: the test hash had been rewritten to the raster's own FNV hash; the
chunk bytes and the test's own hash were put back, and the product equals the recorded one.

**The undo trap** (round F4's play-through: "undoing past the zoning steps into the town's own
edits leaves later redos failing"). *Cause, from the undo records:* the game's redo history holds
only terrain strokes and line steps (`nodes/sim/undo.rs`, `undo_with_outcome` and
`redo_with_outcome`); a road commit or removal has no redo, and its undo clears the history,
since a redo history must replay in order. In the play-through the tenth undo took the starter
town's last road edit; every redo after it answered "nothing to redo" (`done` false), silently.
*Not a fault of the lines:* every line step's undo and redo restored the lines (ids, values and
points), every zoned block's entry and the raster exactly, before and after road edits. *Tests*
(`nodes/sim/paint/drag/undo_tests.rs`): `undoing_past_the_zoning_into_a_road_edit_ends_the_redo_history`
(three line steps undone and redone short of the road; then a fourth undo takes the grid town's
last road commit, four redos do nothing and change nothing, the book exact) and the matrix
`every_gesture_undoes_and_redoes_among_road_edits_and_buildings`: a stretch, a Block step, a
recolouring click, an erase and a keep empty on two blocks, four times, between a road commit
through a zoned block, a grid street's removal joining two zoned blocks and a building's parcel
added on a zoned block (as a placement records it; buildings are no undo step); then every step
undone from the top, each zoning step redone and undone again at its place, the last five undone
and redone together: the lines equal the recorded state at every step both ways, the cache and
the raster equal cuts and a raster from nothing at every step, and above the building every
entry and the raster's hash too; a road edit's undo leaves nothing to redo. 23 steps, 2.1 s
together in debug. *Left, with a proposed row* (`UI-18`): a road commit or removal gets a redo
(its record kept for the redo history, as a terrain stroke's is), or the HUD says that the
history ended ("Nothing to redo: a road edit was undone"); the user's choice.

**The polish of the tool.** *Words* (`nodes/sim/paint/words.rs`, read as a player): the Street
tile's "recolour it within its kind" is "recolour it with a land use of the same parcel size";
the Block tile's "but the frontage kept empty" is "except the stretches kept empty"; no word says
"paint" or a code. *A stretch with no parcel:* the release line's "but no parcel fits there" is
one constant, `NO_PARCEL_FITS`, the single place where the cut's reason will be read (round F1d
may add a reason code to `CutRecord`; it was not on `parcel` when this round began). *A land use
without stock:* the tile's tooltip and the release line say it with one constant, `NO_STOCK`
("no buildings for this land use in the enabled packs"); the release of such a land use's lines
ends with it (`words::land_use_stocked`, shared with `paint_values`). Test:
`a_land_use_without_stock_says_so_on_its_tile_and_at_the_release`. *The debug console:* `paint`
is listed as "paint (zoning by street on or off)" and its answers say "Zoning by street"
(`debug_console.gd`, `paint_tool.gd` `toggle`). *Headers:* `parcels/paint.rs` names the module
the zoned-land raster; `paint/zone.rs` and `paint/change.rs` say what reads them; the vegetation
rule's header reads the zoned land; the tool's scripts no longer name park.

**Names left** (the open rename, 20.11's "the modules keep their `paint` names"): 16 bridge calls
(`paint_begin` ... `paint_preview`, `try_get_parcel_paint_chunk_states`, `try_get_parcel_paint_chunk`,
`get_parcel_paint_palette`, `debug_parcel_paint_fill`) named on 99 lines in 13 Rust and GDScript
files; 12 modules and scripts (`parcels/paint`, `nodes/sim/paint`, `render/paint_mask`,
`paint_api`, `painted_land`, `paint_tool.gd`, `paint_controls.gd`, `parcel_paint_overlay.gd` and
the four `paint` Godot tests); 253 lines naming those paths or the types `PaintRaster`,
`PaintStep`, `PaintBlocks`, `PaintBridge` and `ParcelPaint`. No behaviour hangs on them.

**Decided for review.**

1. *The raster's values are land uses* (`Option<LandUse>`, codes 0 to 9), not a line value: the
   raster is derived from parcels, and a parcel's land use is a land use or none (20.3 step 3);
   keep empty and erase never reach it.
2. *The palette keeps 32 entries*, the shader's palette row, with entries past the nine land uses
   clear: the shader and the overlay script are unchanged.
3. *`chunk_bytes` stays* with a reader: the recorded products hash the raster's bytes; rewriting
   the hash would change a recorded product for no behaviour.
4. *The undo trap is left* (the shared stack's rule) with the proposed row `UI-18`.
5. *The matrix's building* is a built parcel added to the book as a placement records it, not a
   placed asset: the grid town loads no pack, and a placement is no undo step either way.
6. *The no-stock words join the release line* after its own words ("; no buildings for this land
   use in the enabled packs"), for a land use's release that wrote lines.

**The bars, as run** (2026-12-08; debug builds of the round's commits unless named).

- *F5-1, the inventory:* the table above. In the parcel system's code and scripts
  (`simulation/parcels/`, `nodes/sim/paint*`, `render/paint_mask*`, `paint_api.rs`,
  `parcel_draw_api.rs`, `vegetation_api/painted_land*`, `allocator/parcel_land.rs`, the tool's
  scripts) `grep` finds no line for the brush (`Brush`, `brush_changes`, `BRUSH_`), the dead band,
  the stroke's band (`Stroke`, `stroke_changes`, `stroke_depth`), the paint session
  (`PaintSession`; `PaintTool` is the Godot node's name), the gesture refusals
  (`GESTURE_REFUSED`, `PARK_REFUSED`), `fill_changes`, `TexelSet`, `kept_by_fill` or
  `PAINT_VALUES`; `park` on three doc lines that say there is none (`words.rs`, `paint_api.rs`,
  `parcels/paint.rs`). 2,521 lines removed, 208 added (the removal commit).
- *F5-2, nothing moved:* `cargo test --lib` in debug, the round's last code commit: 4,022 passed,
  0 failed, 331 ignored (318 s); `simulation::parcels`, the paint's, the drawing's, the bridge's
  and the vegetation rule's modules 265 passed, 33 ignored, 9.8 s. Against the branch point's
  list, 16 tests removed (above), 3 added (the two undo tests and the words test), one renamed
  (the palette's), one moved (the texel centres'). The recorded products listed above equal.
- *F5-3, the undo trap:* reproduced, its cause stated (the shared stack's rule), left with
  `UI-18`; the matrix passes (2.1 s with the trap's test).
- *F5-4, the Godot tests:* `parcel_zoning_face_test`, `paint_tool_test`,
  `parcel_paint_palette_test`, `parcel_paint_rest_test`, `parcel_paint_notice_test` (headless)
  and `parcel_draw_test` (gamescope's headless backend, 640 by 480) each passed five times in a
  row through `tools/godot_isolated.py` in throwaway profiles, under the run lock, with
  `DISPLAY` and `WAYLAND_DISPLAY` unset, on the round's debug library; no `SCRIPT ERROR` in any
  log. The draw test's tint probe reads (0.0863, 0.2745, 0.5647), the outline (0.9882, 0.9922,
  0.9922) and unzoned ground (0, 0, 0), as round F3 read them. Every signal of the tool has a
  listener, every bridge call a script reader, every variable a reader.
- *F5-7, scope:* `simulation/parcels/paint*`, `parcels/book/free.rs` (three lines of the removed
  type), `nodes/sim/paint*`, `render/paint_mask*`, `paint_api.rs`, `parcel_draw_api.rs`,
  `vegetation_api/painted_land*`, the tool's scripts and tests, `debug_console.gd` (the command's
  words), `docs/`; and `simulation/buildings/allocator/parcel_land.rs`, outside the brief's list:
  its match named `Paint::Park` and `Paint::KeepEmpty`, so removing the type changed its read to
  the raster's land use (the same value). No `unsafe`, no dependency, no save format step (136),
  nothing of the cell zoning, `frontage/` or `blocks/`.
- *F5-8, the gate:* `cargo clippy --all-targets`: the warnings of the branch point, at the same
  places (12 files, none touched by the round); `cargo doc --no-deps`: no `missing_docs`
  warning, none in a touched file.

**The timing, as run.**

TIMING-PENDING: the session runs after this record is committed.

**What the visual round needs.** *Where every look is set* (values, not code): the outline looks
by number in `OutlineLook::number` (`nodes/sim/render/paint_mask.rs`: 0 free, 1 free not zoned, 2
built, 3 stretch, 4 hover, 5 to 14 the curb of value codes 1 to 10, 15 snap; all 16 of the
shader's slots used); their colour, width in pixels, dash and gap in the one table `LOOKS` of
`godot/scripts/renderers/parcel_outlines.gd`, a `null` colour being the value's; the values'
colours in `paint_api.rs`, `paint_colour` (a land use's zoning profile colour, `KEEP_EMPTY_COLOUR`,
`ERASE_COLOUR`), read by the tiles, the stretch, the snap, the curb lines and the ground tint;
the tint's opacity `PAINT_ALPHA` (`paint_mask.rs`); the snap mark's length `SNAP_MARK_MM`
(`drag.rs`); the lines' lift `OUTLINE_LIFT_M` (`parcel_draw_api.rs`); the status line's width
`STATUS_WIDTH` and the no-stock ink `NO_STOCK_INK` (`paint_controls.gd`); the tool tile's icon
("brush", `ui/zoning_panel.gd`) and the controls' and values' icons (`words::CONTROL_TILES`,
`paint_api.rs` `LAND_USE_ICONS`); every word in `words.rs`. *What a still can show today:* the
stills tool (`stills_capture.gd`) shows the tint and the standing outlines as the tool shows them,
the curb lines of standing zoning included (they are laid in the chunk's outline mesh); a scene
zoned by `zone` or `drag` gives the town to shoot. *What it cannot:* a drag in progress (the
stretch, the live preview, the snap marks) and the hover are pointer states the stills tool does
not drive; the tiles and the status line are interface, not world. Pictures of those need the
stills tool to hold a drag (press and moves through the bridge) or a Godot test's capture.
