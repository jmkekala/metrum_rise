// SPDX-License-Identifier: GPL-3.0-or-later

//! The split's hashes: the `mix` finaliser every stable choice is made with, and the geometry
//! hash that pins a result in the tests (`docs/parcels.md` sections 7.2 and 13).
//!
//! Both are fixed bit for bit: recorded results of the research prototype are compared against
//! them, and widths and cut places are hashes of stable keys.

use super::types::Parcel;
use std::fmt::{self, Write};

/// The splitmix64 finaliser: one well-mixed 64-bit value from another.
///
/// Every hashed choice of the split (a width, a cut place, a derived key) goes through it, so a
/// result depends on stable keys only and never on a random stream.
pub fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The key of a point: `mix(mix(x) ^ y)`.
///
/// The key of a built parcel's curb corner in the strips' hashed widths, and the stand-in for a
/// side's stable key where a block has none of its own (the test blocks).
pub fn point_key(p: super::types::Point) -> u64 {
    mix(mix(p[0] as u64) ^ p[1] as u64)
}

/// A running 64-bit FNV-1a hash. Text written into it is hashed byte by byte and stored nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv1a(u64);

impl Fnv1a {
    /// The hash of no bytes (the FNV offset basis).
    pub const fn new() -> Fnv1a {
        Fnv1a(0xcbf2_9ce4_8422_2325)
    }

    /// Takes more bytes into the hash.
    pub fn update(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    /// The hash of everything taken so far.
    pub const fn finish(self) -> u64 {
        self.0
    }
}

impl Default for Fnv1a {
    fn default() -> Fnv1a {
        Fnv1a::new()
    }
}

impl Write for Fnv1a {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.update(s.as_bytes());
        Ok(())
    }
}

/// 64-bit FNV-1a of a byte string.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = Fnv1a::new();
    h.update(bytes);
    h.finish()
}

/// The geometry hash of one block's result: FNV-1a over one text line per parcel, in output
/// order.
///
/// A line is `[ax, ay]|s0|s1|pieces|built|kk|x,y;x,y;...;` and a line feed, where `[ax, ay]` is
/// the parcel's anchor, `s0` and `s1` its frontage interval, `built` the word `true` or `false`,
/// `kk` the kind's letter twice, and `x,y;` each polygon vertex in order. All numbers are
/// decimal. Built parcels, when a result lists them, come after the free ones.
///
/// `O(total vertices)`, no allocation.
pub fn block_hash(parcels: &[Parcel]) -> u64 {
    let mut h = Fnv1a::new();
    for p in parcels {
        let code = p.kind.code();
        // writing into the hash cannot fail
        let _ = write!(
            h,
            "[{}, {}]|{}|{}|{}|{}|{}{}|",
            p.anchor[0],
            p.anchor[1],
            p.front_start,
            p.front_end,
            p.pieces,
            p.kind == super::types::ParcelKind::Built,
            code,
            code
        );
        for q in &p.polygon {
            let _ = write!(h, "{},{};", q[0], q[1]);
        }
        let _ = h.write_char('\n');
    }
    h.finish()
}

/// The hash of a list of blocks: FNV-1a over the blocks' hashes in list order, each written as
/// 16 lower-case hexadecimal digits with nothing between them.
pub fn list_hash(block_hashes: impl IntoIterator<Item = u64>) -> u64 {
    let mut h = Fnv1a::new();
    for b in block_hashes {
        let _ = write!(h, "{b:016x}");
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::parcels::types::{BuiltParcel, ParcelKind};

    #[test]
    fn mix_matches_the_reference_values_of_splitmix64() {
        // splitmix64 seeded with 0 gives these first two outputs; `mix(z)` is the output for the
        // state `z + golden`, so `mix(0)` is the first and `mix(golden)` the second.
        assert_eq!(mix(0), 0xE220_A839_7B1D_CDAF);
        assert_eq!(mix(0x9E37_79B9_7F4A_7C15), 0x6E78_9E6A_A1B9_65F4);
    }

    #[test]
    fn fnv1a_matches_its_published_test_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn block_hash_is_the_hash_of_the_written_lines() {
        let strip = Parcel {
            polygon: vec![[0, 0], [14_000, 0], [14_000, 18_000], [0, -5]],
            kind: ParcelKind::Strip,
            anchor: [-3, 7],
            front_start: 10,
            front_end: 14_010,
            pieces: 2,
        };
        let built = Parcel::built(&BuiltParcel {
            polygon: vec![[1, 2], [3, 4], [5, 6]],
        });
        let text = "[-3, 7]|10|14010|2|false|RR|0,0;14000,0;14000,18000;0,-5;\n\
                    [-9223372036854775808, -9223372036854775808]|0|0|0|true|PP|1,2;3,4;5,6;\n";
        assert_eq!(block_hash(&[strip, built]), fnv1a(text.as_bytes()));
        assert_eq!(block_hash(&[]), fnv1a(b""));
    }

    #[test]
    fn list_hash_is_the_hash_of_the_hex_digits() {
        assert_eq!(
            list_hash([0x1, 0xabcdef]),
            fnv1a(b"00000000000000010000000000abcdef")
        );
    }
}
