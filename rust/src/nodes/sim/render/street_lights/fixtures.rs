// SPDX-License-Identifier: GPL-3.0-or-later

//! Helpers of `street_lights::tests` that other test modules use too.

use crate::nodes::sim::render::street_lights::{
    Candidate, KINDS, LampBook, POOL_RADIUS_M, candidate_order,
};
use godot::prelude::*;
use sha2::Digest;

pub(super) const GOLDEN: &str = include_str!("golden.txt");

pub(super) fn golden(tag: &str) -> Vec<&'static str> {
    GOLDEN
        .lines()
        .find(|line| line.split(' ').next() == Some(tag))
        .unwrap_or_else(|| panic!("golden lacks {tag}"))
        .split(' ')
        .skip(1)
        .collect()
}

pub(super) fn hex_bytes(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).expect("hex"))
        .collect()
}

pub(super) fn hex_f32(text: &str) -> Vec<f32> {
    hex_bytes(text)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

pub(super) fn linear() -> Vec<[f32; 4]> {
    hex_f32(golden("linear")[0]).as_chunks::<4>().0.to_vec()
}

pub(super) fn book() -> LampBook {
    let mut book = LampBook::default();
    book.set_kinds(&[[1.0, 0.82, 0.62, 1.0]; KINDS], &linear(), &[true; KINDS]);
    book
}

// A synthetic town: rows of lamps along streets across several chunks, fractional positions.
pub(super) fn town(book: &mut LampBook, far: &mut [u8]) {
    book.configure_chunks(512.0, [-2048.0, -2048.0]);
    for cz in 0..8 {
        for cx in 0..8 {
            let origin = [
                -2048.0 + cx as f32 * 512.0 + 256.0,
                0.0,
                -2048.0 + cz as f32 * 512.0 + 256.0,
            ];
            let mut lights = Vec::new();
            for street in 0..6 {
                for step in 0..17 {
                    let x = -250.0 + step as f32 * 29.37 + street as f32 * 0.31;
                    let z = -240.0 + street as f32 * 83.1 + (step % 3) as f32 * 0.77;
                    let kind = ((cx + cz + street + step) % 5) as f32;
                    lights.extend_from_slice(&[
                        x,
                        0.2 * street as f32,
                        z,
                        step as f32 * 0.37,
                        kind,
                    ]);
                }
            }
            book.set_chunk((cx, cz), origin, &lights, far);
        }
    }
}

// Every head within the radius, sorted by the pool's order: the brute-force nearest.
pub(super) fn brute_pool(book: &LampBook, eye: [f32; 3]) -> Vec<Candidate> {
    let mut all: Vec<Candidate> = book
        .chunks
        .values()
        .flat_map(|chunk| chunk.heads.iter().zip(&chunk.kinds))
        .chain((book.lots.chunks.values()).flat_map(|lot| lot.heads.iter().zip(&lot.kinds)))
        .map(|(head, &kind)| {
            let d: [f32; 3] = std::array::from_fn(|i| eye[i] - head[i]);
            Candidate {
                distance_sq: d[0] * d[0] + d[1] * d[1] + d[2] * d[2],
                head: *head,
                kind,
            }
        })
        .filter(|c| f64::from(c.distance_sq) < POOL_RADIUS_M * POOL_RADIUS_M)
        .collect();
    all.sort_by(candidate_order);
    all
}
