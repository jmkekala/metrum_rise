// SPDX-License-Identifier: GPL-3.0-or-later

//! The lots' lamps in the street lamps' book (`PARCEL-94`): their heads in the grid, the far map
//! and the pool as a brute reading gives them, their edits equal to a full pack, and every street
//! lamp product bit for bit as without them once they are gone.

use super::super::fixtures::{book, brute_pool, town};
use super::*;

const DOWN: [f32; 3] = [0.0, -1.0, 0.0];

fn two() -> YardLamp {
    YardLamp { height_m: 6.0, offset_m: 0.75, count: 2 }
}

fn mast() -> YardLamp {
    YardLamp { height_m: 12.0, offset_m: 0.45, count: 1 }
}

// A lot row of piece `code` at `at`, its +Z turned to the world's `z`.
fn row(code: f32, at: [f32; 3], z: [f32; 2]) -> [f32; 16] {
    [
        z[1], 0.0, z[0], at[0], 0.0, 1.0, 0.0, at[1], -z[0], 0.0, z[1], at[2], code, 1.0, 0.0, 0.0,
    ]
}

// Every head of the book, a street lamp's or a lot's, with its kind and range.
fn all_heads(book: &LampBook) -> Vec<([f32; 3], u8, f32)> {
    let street = (book.chunks.values())
        .flat_map(|c| c.heads.iter().zip(&c.kinds))
        .map(|(&h, &k)| (h, k, kind_reach(usize::from(k))));
    let lots = (book.lots.chunks.values())
        .flat_map(|c| c.heads.iter().zip(&c.kinds))
        .map(|(&h, &k)| (h, k, book.lots.reach(k)));
    street.chain(lots).collect()
}

/// A lamp's heads stand where its row turns and moves them, a row of another piece gives none, and
/// the same rows again change nothing.
#[test]
fn a_rows_heads_stand_where_its_lamp_does() {
    let (mut book, mut far) = (book(), vec![0u8; FAR_BYTES]);
    book.set_lot_lamps(&[(21, two()), (24, mast())], [1.0; 4], &mut far);
    assert_eq!(book.lots.ranges().collect::<Vec<_>>(), [26.0, 32.0]);
    let rows = [
        row(21.0, [100.0, 3.0, 50.0], [1.0, 0.0]),
        row(22.0, [120.0, 3.0, 50.0], [0.0, 1.0]),
        row(24.0, [530.0, -2.0, 60.0], [0.0, -1.0]),
    ]
    .concat();
    book.recentre_grid([0, 0], &mut vec![0u8; CELL_BYTES]);
    book.set_lot_rows((0, 0), &rows, &mut far);
    let chunk = &book.lots.chunks[&(0, 0)];
    assert_eq!(chunk.heads, [[100.75, 9.0, 50.0], [99.25, 9.0, 50.0], [530.0, 10.0, 59.55]]);
    assert_eq!(chunk.kinds, [KINDS as u8, KINDS as u8, KINDS as u8 + 1]);
    // the mast stands 18 m past its chunk's edge: a query beyond the edge still finds it
    assert_eq!(book.lots.stray_m, 18.0);
    assert_eq!(book.lots.over([520.0, 0.0], [600.0, 100.0]).count(), 1);
    assert_eq!(book.lots.over([540.0, 0.0], [600.0, 100.0]).count(), 0);
    assert_eq!(book.lots.edits.len(), 1);
    book.set_lot_rows((0, 0), &rows, &mut far);
    assert_eq!(book.lots.edits.len(), 1, "the same rows change nothing");
    book.set_lot_rows((0, 0), &rows[16..32], &mut far);
    assert!(book.lots.chunks.is_empty() && book.lots.edits.len() == 2, "no lamp left");
}

/// The bars: the lots' heads fill the grid, the map and the pool as a reading of every head does,
/// an edit's re-pack and patch equal a full build, and with the lots' lamps gone every street
/// lamp product is the one it was, bit for bit.
#[test]
fn lot_lamps_join_the_street_lamps_and_leave_no_trace() {
    let (mut book, mut far, mut cells) = (book(), vec![0u8; FAR_BYTES], vec![0u8; CELL_BYTES]);
    town(&mut book, &mut far);
    let eye = [131.7, 9.0, -77.2];
    let frames = |book: &mut LampBook, cells: &mut [u8], far: &mut [u8]| {
        (0..8).fold(0, |flags, _| flags | book.update(eye, DOWN, 1.0, cells, far))
    };
    assert_eq!(frames(&mut book, &mut cells, &mut far), 7);
    let (bare_cells, bare_pool) = (cells.clone(), book.pool.clone());
    book.rebuild_far([0.0, 0.0], &mut far);
    let bare_far = far.clone();
    book.set_lot_lamps(&[(21, two()), (24, mast())], [1.0, 0.8, 0.6, 1.0], &mut far);
    assert!(far == bare_far && book.lots.edits.is_empty(), "lamp kinds alone change nothing");
    for (key, at) in [((0, -1), 100.0), ((-1, 0), -490.0), ((0, 0), 505.0)] {
        let z = key.1 as f32 * 512.0 + 430.0;
        // dense enough to fill the pool, and cells past their sixteen
        let rows: Vec<f32> = (0..24)
            .flat_map(|k| row([21.0, 24.0][k % 2], [at + 2.0 * k as f32, 0.0, z], [0.6, 0.8]))
            .collect();
        book.set_lot_rows(key, &rows, &mut far);
    }
    let patched = far.clone();
    book.rebuild_far([0.0, 0.0], &mut far);
    let light = |bytes: &[u8]| -> Vec<f32> { (0..bytes.len() / 4).map(|i| read_f32(bytes, i)).collect() };
    let worst = (light(&patched).iter().zip(light(&far))).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 1e-5 && far != bare_far, "{worst}");
    frames(&mut book, &mut cells, &mut far);
    assert_eq!(book.fullest_cell().0, CAPACITY as u8);
    let window = book.grid.expect("built");
    let (mut full, packed) = (vec![0u8; CELL_BYTES], cells.clone());
    book.recentre_grid(window.cell, &mut full);
    assert!(packed == full && packed != bare_cells, "the edits' re-pack equals a full pack");
    // each cell holds the heads whose range meets it, the first of the stable order when full
    let mut heads = all_heads(&book);
    heads.sort_by(|a, b| {
        let row = |h: &([f32; 3], u8, f32)| Row { head: h.0, kind: h.1, reach: h.2 };
        row_order(&row(a), &row(b))
    });
    for cell in 0..SIDE * SIDE {
        let low = [(cell % SIDE) as f32, (cell / SIDE) as f32];
        let low: [f32; 2] = std::array::from_fn(|i| window.origin[i] + low[i] * CELL_M);
        let wanted: Vec<f32> = (heads.iter())
            .filter(|(h, _, reach)| {
                let gap = |p: f32, l: f32| (l - p).max(p - l - CELL_M).max(0.0);
                gap(h[0], low[0]).powi(2) + gap(h[2], low[1]).powi(2) <= reach * reach
            })
            .take(CAPACITY)
            .flat_map(|&(h, kind, _)| [h[0], h[1], h[2], f32::from(kind) + 1.0])
            .collect();
        let start = cell * CELL_FLOATS;
        let got: Vec<f32> = (start..start + CELL_FLOATS).map(|i| read_f32(&full, i)).collect();
        assert!(got[..wanted.len()] == wanted[..], "cell {cell}");
        assert!(got[wanted.len()..].iter().all(|&v| v == 0.0), "cell {cell} ends");
    }
    // the pool: the nearest of all
    let brute = brute_pool(&book, eye);
    assert!(brute[..POOL_SIZE].iter().any(|c| usize::from(c.kind) >= KINDS));
    book.assign_pool(eye);
    for (i, c) in brute[..POOL_SIZE].iter().enumerate() {
        assert_eq!(book.pool[4 + i * 4..8 + i * 4], [c.head[0], c.head[1], c.head[2], f32::from(c.kind)]);
    }
    // gone: a payload that lists none of them
    book.keep_lot_chunks(|_| false, &mut far);
    frames(&mut book, &mut cells, &mut far);
    book.rebuild_far([0.0, 0.0], &mut far);
    assert!(cells == bare_cells && far == bare_far && book.pool == bare_pool);
}

/// The tallest lamp (`YARD_LAMP_MAX_M`) reaches at most the stated 25 cells, wherever it stands.
#[test]
fn a_mast_reaches_at_most_twenty_five_cells() {
    let mut most = 0;
    for step in 0..33 * 33 {
        let at = [(step % 33) as f32 * 0.5 + 800.0, 12.0, (step / 33) as f32 * 0.5 + 800.0];
        let (mut bytes, mut counts) = (vec![0u8; CELL_BYTES], vec![0u8; SIDE * SIDE]);
        let mut rows = CellRows { bytes: &mut bytes, counts: &mut counts, z_base: 0, refused: 0 };
        pack_head(&mut rows, at, 6.0, REACH_MAX_M, [0.0, 0.0], CellRect::WINDOW);
        most = most.max(counts.iter().filter(|&&n| n > 0).count());
    }
    assert!((21..=25).contains(&most), "{most}");
}
