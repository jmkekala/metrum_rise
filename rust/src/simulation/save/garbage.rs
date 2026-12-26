// SPDX-License-Identifier: GPL-3.0-or-later

//! How full the garbage bins are, by building. The table may be missing: a city saved before
//! there was one loads, and its bins are filled by chance.

use rusqlite::{Connection, OptionalExtension, params};

use super::{SaveLoadError, SaveLoadResult};
use crate::simulation::buildings::bin_fill::{BinStore, Fall, FilledBin};
use crate::simulation::buildings::bins::{BinKind, Household};

/// The bins of a city as a save keeps them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SavedGarbage {
    /// The buildings and households the day's sweep counted at its start, once one started.
    pub(crate) sweep: Option<(u64, u64)>,
    /// The indices of the buildings and their bins, in order.
    pub(crate) stores: Vec<(usize, BinStore)>,
}

// Bytes of a bin: its kind, litres, and the minutes it was emptied and became full.
const BIN_BYTES: usize = 13;

pub(super) fn save(conn: &Connection, garbage: &SavedGarbage) -> SaveLoadResult<()> {
    let (buildings, households) = match garbage.sweep {
        Some((buildings, households)) => (buildings as i64, households as i64),
        None => (-1, -1),
    };
    conn.execute(
        "INSERT INTO garbage_sweep(buildings, households) VALUES (?1, ?2)",
        params![buildings, households],
    )?;
    let mut stmt =
        conn.prepare("INSERT INTO garbage_bins VALUES (?1, ?2, ?3, ?4)")?;
    let mut bytes = Vec::new();
    for (building, store) in &garbage.stores {
        bytes.clear();
        for bin in &store.bins {
            bytes.push(bin.kind as u8);
            bytes.extend(bin.litres.to_le_bytes());
            bytes.extend(bin.emptied.to_le_bytes());
            bytes.extend(bin.full_since.to_le_bytes());
        }
        let falls = if store.bins.iter().any(|bin| bin.fall.is_some()) {
            let places: Vec<_> = store.bins.iter().map(|bin| bin.fall).collect();
            Some(serde_json::to_vec(&places).map_err(|e| SaveLoadError::custom(e.to_string()))?)
        } else {
            None
        };
        stmt.execute(params![*building as i64, store.who as u8, bytes, falls])?;
    }
    Ok(())
}

/// The saved bins, or `None` in a save without them.
pub(super) fn load(conn: &Connection) -> SaveLoadResult<Option<SavedGarbage>> {
    let has_table = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'garbage_bins'",
            [],
            |_| Ok(()),
        )
        .optional()?;
    if has_table.is_none() {
        return Ok(None);
    }
    let (buildings, households): (i64, i64) =
        conn.query_row("SELECT buildings, households FROM garbage_sweep", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let sweep = u64::try_from(buildings).ok().zip(u64::try_from(households).ok());
    let mut stores = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT * FROM garbage_bins ORDER BY building_id",
    )?;
    let falls = stmt.column_index("falls").ok();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let bytes: Vec<u8> = row.get(2)?;
        let bins = bytes.chunks(BIN_BYTES).map(bin).collect::<Option<Vec<_>>>();
        let (mut bins, who) = bins
            .zip(household(row.get(1)?))
            .ok_or_else(|| SaveLoadError::custom("invalid garbage bins"))?;
        if let Some(column) = falls
            && let Some(data) = row.get::<_, Option<Vec<u8>>>(column)?
        {
            let places: Vec<Option<Fall>> = serde_json::from_slice(&data)
                .map_err(|e| SaveLoadError::custom(e.to_string()))?;
            if places.len() != bins.len() {
                return Err(SaveLoadError::custom("invalid fallen bins"));
            }
            for (bin, fall) in bins.iter_mut().zip(places) {
                bin.fall = fall;
            }
        }
        stores.push((row.get::<_, i64>(0)? as usize, BinStore { bins, who }));
    }
    Ok(Some(SavedGarbage { sweep, stores }))
}

fn household(saved: u8) -> Option<Household> {
    use Household::{Business, Flats, House, Row};
    [House, Row, Flats, Business].into_iter().find(|&who| who as u8 == saved)
}

fn bin(bytes: &[u8]) -> Option<FilledBin> {
    let word = |from: usize| bytes.get(from..from + 4)?.try_into().ok();
    let kind = match bytes.first()? {
        0 => BinKind::SmallGreen,
        1 => BinKind::SmallBrown,
        2 => BinKind::BigGreen,
        _ => return None,
    };
    let litres = f32::from_le_bytes(word(1)?);
    (litres >= 0.0 && litres.is_finite()).then_some(FilledBin {
        kind,
        fall: None,
        litres,
        emptied: u32::from_le_bytes(word(5)?),
        full_since: u32::from_le_bytes(word(9)?),
    })
}
