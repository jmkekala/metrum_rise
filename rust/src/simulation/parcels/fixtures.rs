// SPDX-License-Identifier: GPL-3.0-or-later

//! The test blocks and the research prototype's recorded results (`docs/parcels.md` section 13,
//! item 2). Test support.
//!
//! The files are in `rust/tests/data/parcels/`: `blocks.txt` (299 block outlines of four
//! Finnish cities, from National Land Survey of Finland data, CC BY 4.0), `expected.txt` (per
//! block and per list the prototype's parcel count and geometry hash, for the four profiles)
//! and `outputs.txt` (the prototype's parcels on 40 of the blocks).
//!
//! Survey data has no roads, so a test block has no stable keys of its own. [`RawBlock`] makes
//! them the way the prototype did, from the coordinates of each side's ends; the recorded
//! hashes hold only with these keys.

use super::hash::point_key;
use super::strips::dead_ends::guess_dead_ends;
use super::types::{
    Block, BlockError, BlockInput, EdgeKind, NO_SIDE, Parcel, ParcelKind, Point, Profile,
    StreetSide,
};
use std::sync::OnceLock;

/// A block as survey data or the generator gives it: an outline with a kind and a street side
/// label per edge, and nothing stable to make keys from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawBlock {
    /// The outline, either way round.
    pub outline: Vec<Point>,
    /// Kind of each edge.
    pub kinds: Vec<EdgeKind>,
    /// Street side label of each edge; any number, equal on the edges of one side, negative
    /// for none. Read for street edges only.
    pub labels: Vec<i32>,
}

impl RawBlock {
    /// The block in normal form, with the prototype's keys: each side's start key is
    /// [`point_key`] of its start vertex and its end key that of its end vertex, both read on
    /// the counter-clockwise outline.
    ///
    /// No dead end is marked: survey data has none. The prototype guessed them from the
    /// outline's shape (`docs/parcels.md` section 7.2):
    /// [`RawBlock::to_block_with_guessed_dead_ends`] makes that guess for the strips' tests.
    pub fn to_block(&self, key: u64) -> Result<Block, BlockError> {
        self.to_block_with_dead_ends(key, &[])
    }

    /// As [`RawBlock::to_block`], with dead ends marked: a side is a dead end when `dead` (one
    /// flag per edge, or empty for none) is set on any of its edges.
    pub fn to_block_with_dead_ends(&self, key: u64, dead: &[bool]) -> Result<Block, BlockError> {
        let n = self.outline.len();
        if self.kinds.len() != n || self.labels.len() != n {
            return Err(BlockError::LengthMismatch);
        }
        // labels to side numbers, in order of first use
        let mut seen: Vec<i32> = Vec::new();
        let mut sides: Vec<StreetSide> = Vec::new();
        let mut edge_side = vec![NO_SIDE; n];
        for e in 0..n {
            if self.kinds[e] != EdgeKind::Street || self.labels[e] < 0 {
                continue;
            }
            let index = match seen.iter().position(|&l| l == self.labels[e]) {
                Some(i) => i,
                None => {
                    seen.push(self.labels[e]);
                    sides.push(StreetSide {
                        start_key: 0,
                        end_key: 0,
                        dead_end: false,
                        rim: None,
                    });
                    seen.len() - 1
                }
            };
            edge_side[e] = index as u32;
            sides[index].dead_end |= dead.get(e).copied().unwrap_or(false);
        }
        let input = BlockInput {
            corners: Vec::new(),
            key,
            outline: self.outline.clone(),
            edge_kind: self.kinds.clone(),
            edge_side,
            sides,
            built: Vec::new(),
        };
        let mut block = Block::new(&input)?;
        let count = block.outline.len();
        for side in block.sides.iter_mut() {
            let first = side.first_edge as usize;
            side.start_key = point_key(block.outline[first]);
            side.end_key = point_key(block.outline[(first + side.edge_count as usize) % count]);
        }
        Ok(block)
    }
}

impl RawBlock {
    /// The block in normal form with the prototype's keys and the dead ends the prototype
    /// guessed from its shape ([`guess_dead_ends`]): what the prototype's recorded strips
    /// results were cut from.
    pub fn to_block_with_guessed_dead_ends(
        &self,
        key: u64,
        profile: &Profile,
    ) -> Result<Block, BlockError> {
        let mut guessed = self.clone();
        let dead = guess_dead_ends(
            &self.outline,
            &mut guessed.kinds,
            &mut guessed.labels,
            profile.rect_width * 3 / 2,
        );
        guessed.to_block_with_dead_ends(key, &dead)
    }
}

/// The prototype's block key for survey ids: a hash of the city code, the district and the
/// block number, never of coordinates.
pub fn survey_key(city: &str, district: u64, block: u64) -> u64 {
    use super::hash::{fnv1a, mix};
    mix(mix(district) ^ mix(block ^ mix(fnv1a(city.as_bytes()))))
}

/// The key of every generated block: the prototype's key for city "fuzz", district 0, block 0.
pub fn generated_key() -> u64 {
    survey_key("fuzz", 0, 0)
}

/// One block of `blocks.txt`.
#[derive(Clone, Debug)]
pub struct TestBlock {
    /// The block's name: city code, district and block number, or a made-up block's name.
    pub name: String,
    /// The group it was chosen through: `named4`, `named8`, `stub9`, `house`, `industry`,
    /// `shop`, `city` or `inner`.
    pub group: String,
    /// The block key the prototype used.
    pub key: u64,
    /// Outline, kinds and labels as stored.
    pub raw: RawBlock,
}

impl TestBlock {
    /// The block in normal form with the prototype's keys.
    pub fn block(&self) -> Result<Block, BlockError> {
        self.raw.to_block(self.key)
    }
}

/// The industry profile the prototype's results were recorded with: 21.1 x 27.5 m, grain
/// 2,000 m2, the shipped value until round UN2 (`PARCEL-42`, `docs/parcels.md` 20.33) sized the
/// game's industry grain for the largest factory. The kernel's tests that hand a profile to the
/// kernel themselves keep it: the kernel did not change, and the prototype's hashes are its.
pub const RECORDED_INDUSTRY: Profile = Profile::box_split(13, 21_100, 27_500, 2_000_000_000);

/// The four profiles the prototype's results are recorded for, in the files' column order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestProfile {
    /// [`Profile::HOUSES`], the strips.
    Houses,
    /// [`Profile::CITY`], box split.
    City,
    /// [`RECORDED_INDUSTRY`], box split.
    Industry,
    /// [`Profile::SHOPS`], box split.
    Shops,
}

impl TestProfile {
    /// All four, in column order.
    pub const ALL: [TestProfile; 4] = [
        TestProfile::Houses,
        TestProfile::City,
        TestProfile::Industry,
        TestProfile::Shops,
    ];

    /// The profile's values.
    pub fn profile(self) -> Profile {
        match self {
            TestProfile::Houses => Profile::HOUSES,
            TestProfile::City => Profile::CITY,
            TestProfile::Industry => RECORDED_INDUSTRY,
            TestProfile::Shops => Profile::SHOPS,
        }
    }

    /// The profile's name in the files.
    pub fn name(self) -> &'static str {
        match self {
            TestProfile::Houses => "houses",
            TestProfile::City => "city",
            TestProfile::Industry => "industry",
            TestProfile::Shops => "shops",
        }
    }

    fn from_name(name: &str) -> TestProfile {
        *TestProfile::ALL
            .iter()
            .find(|p| p.name() == name)
            .unwrap_or_else(|| panic!("unknown profile {name}"))
    }
}

/// The prototype's result on one block for one profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpectedResult {
    /// Free parcels.
    pub parcels: u32,
    /// The block's geometry hash.
    pub hash: u64,
}

/// The prototype's result on the whole list for one profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExpectedList {
    /// Blocks in the list.
    pub blocks: u32,
    /// Free parcels in all blocks.
    pub parcels: u32,
    /// The list hash.
    pub hash: u64,
}

/// `expected.txt`: what the split methods must reproduce (`PARCEL-03` the box split's three
/// columns, `PARCEL-04` the strips').
#[derive(Clone, Debug)]
pub struct Expected {
    /// Per profile, in [`TestProfile::ALL`] order: the whole list.
    pub lists: [ExpectedList; 4],
    /// Per block of `blocks.txt`, in file order: its name and its result per profile.
    pub blocks: Vec<(String, [ExpectedResult; 4])>,
}

/// One stored result of `outputs.txt`: the prototype's parcels on one block for one profile.
#[derive(Clone, Debug)]
pub struct StoredResult {
    /// The block's name in `blocks.txt`.
    pub block: String,
    /// The profile it was cut with.
    pub profile: TestProfile,
    /// The geometry hash the prototype printed for it.
    pub hash: u64,
    /// The parcels, in output order.
    pub parcels: Vec<Parcel>,
}

// Data lines of a file: no comment lines, no empty lines.
fn data_lines(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn number<T: std::str::FromStr>(token: Option<&str>, what: &str) -> T {
    token
        .and_then(|t| t.parse().ok())
        .unwrap_or_else(|| panic!("test data: bad or missing {what}"))
}

fn hex(token: Option<&str>, what: &str) -> u64 {
    token
        .and_then(|t| u64::from_str_radix(t, 16).ok())
        .unwrap_or_else(|| panic!("test data: bad or missing {what}"))
}

/// The blocks of `blocks.txt`, in file order. Parsed once.
pub fn test_blocks() -> &'static [TestBlock] {
    static BLOCKS: OnceLock<Vec<TestBlock>> = OnceLock::new();
    BLOCKS.get_or_init(|| {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/data/parcels/blocks.txt"
        ));
        data_lines(text)
            .map(|line| {
                let mut t = line.split(' ');
                let name = t.next().unwrap_or_default().to_string();
                let group = t.next().unwrap_or_default().to_string();
                let key = hex(t.next(), "block key");
                let n: usize = number(t.next(), "vertex count");
                let mut raw = RawBlock {
                    outline: Vec::with_capacity(n),
                    kinds: Vec::with_capacity(n),
                    labels: Vec::with_capacity(n),
                };
                for _ in 0..n {
                    raw.outline
                        .push([number(t.next(), "x"), number(t.next(), "y")]);
                    let kind = EdgeKind::from_code(number(t.next(), "kind"));
                    raw.kinds
                        .push(kind.unwrap_or_else(|| panic!("test data: bad edge kind")));
                    raw.labels.push(number(t.next(), "side label"));
                }
                assert!(
                    t.next().is_none(),
                    "test data: {name} has more tokens than vertices"
                );
                TestBlock {
                    name,
                    group,
                    key,
                    raw,
                }
            })
            .collect()
    })
}

/// The block of `blocks.txt` with this name.
pub fn test_block(name: &str) -> &'static TestBlock {
    test_blocks()
        .iter()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("no test block {name}"))
}

/// `expected.txt`. Parsed once.
pub fn expected() -> &'static Expected {
    static EXPECTED: OnceLock<Expected> = OnceLock::new();
    EXPECTED.get_or_init(|| {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/data/parcels/expected.txt"
        ));
        let mut lists = [ExpectedList {
            blocks: 0,
            parcels: 0,
            hash: 0,
        }; 4];
        let mut blocks = Vec::new();
        for line in data_lines(text) {
            let mut t = line.split(' ');
            let first = t.next().unwrap_or_default();
            if first == "list" {
                let profile = TestProfile::from_name(t.next().unwrap_or_default());
                lists[profile as usize] = ExpectedList {
                    blocks: number(t.next(), "block count"),
                    parcels: number(t.next(), "parcel count"),
                    hash: hex(t.next(), "list hash"),
                };
                continue;
            }
            let mut row = [ExpectedResult {
                parcels: 0,
                hash: 0,
            }; 4];
            for r in row.iter_mut() {
                *r = ExpectedResult {
                    parcels: number(t.next(), "parcel count"),
                    hash: hex(t.next(), "block hash"),
                };
            }
            blocks.push((first.to_string(), row));
        }
        Expected { lists, blocks }
    })
}

/// The results of `outputs.txt`, in file order. Parsed once.
pub fn stored_results() -> &'static [StoredResult] {
    static RESULTS: OnceLock<Vec<StoredResult>> = OnceLock::new();
    RESULTS.get_or_init(|| {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/data/parcels/outputs.txt"
        ));
        let mut results: Vec<StoredResult> = Vec::new();
        let mut counts: Vec<usize> = Vec::new();
        for line in data_lines(text) {
            let mut t = line.split(' ');
            let first = t.next().unwrap_or_default();
            if first == "result" {
                let block = t.next().unwrap_or_default().to_string();
                let profile = TestProfile::from_name(t.next().unwrap_or_default());
                counts.push(number(t.next(), "parcel count"));
                let hash = hex(t.next(), "block hash");
                results.push(StoredResult {
                    block,
                    profile,
                    hash,
                    parcels: Vec::new(),
                });
                continue;
            }
            let kind = match first {
                "R" => ParcelKind::Strip,
                "Y" => ParcelKind::DeadEnd,
                "Q" => ParcelKind::Box,
                other => panic!("test data: unknown parcel kind {other}"),
            };
            let anchor = [number(t.next(), "anchor x"), number(t.next(), "anchor y")];
            let front_start = number(t.next(), "frontage start");
            let front_end = number(t.next(), "frontage end");
            let pieces = number(t.next(), "pieces");
            let mut polygon = Vec::new();
            while let Some(x) = t.next() {
                polygon.push([number(Some(x), "x"), number(t.next(), "y")]);
            }
            let result = results
                .last_mut()
                .unwrap_or_else(|| panic!("test data: parcel first"));
            result.parcels.push(Parcel {
                polygon,
                kind,
                anchor,
                front_start,
                front_end,
                pieces,
            });
        }
        for (r, &count) in results.iter().zip(&counts) {
            assert_eq!(r.parcels.len(), count, "test data: parcels of {}", r.block);
        }
        results
    })
}
