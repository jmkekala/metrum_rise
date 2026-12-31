// SPDX-License-Identifier: GPL-3.0-or-later

//! A part's chimneys against its imported bounds (`CIV-07`).

use super::model::MeshPart;

// The sidecar rounds to 0.1 mm; a top may lie this far outside the imported bounds.
const BOUNDS_TOLERANCE_M: f32 = 0.001;

/// Refuses a chimney whose top lies outside its part's imported bounds: run once the bounds are
/// imported, as a pack load does. O(chimneys).
pub fn check_chimneys_in_bounds(part: &MeshPart) -> Result<(), String> {
    let Some([min, max]) = part.imported_bounds else {
        return Ok(());
    };
    for chimney in &part.chimneys {
        let outside = (0..3).any(|axis| {
            chimney.top[axis] < min[axis] - BOUNDS_TOLERANCE_M
                || chimney.top[axis] > max[axis] + BOUNDS_TOLERANCE_M
        });
        if outside {
            return Err(format!(
                "mesh part '{}' chimney '{}' has its top outside the part's bounds",
                part.name, chimney.name
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::asset::{Chimney, ChimneyKind};

    #[test]
    fn a_top_outside_the_imported_bounds_is_refused() {
        let mut part = MeshPart::single_lod0("stack", "stack.glb");
        part.chimneys.push(Chimney {
            name: "flue".into(),
            kind: ChimneyKind::Factory,
            top: [1.0, 30.0, -1.0],
            width_m: 1.5,
        });
        assert!(check_chimneys_in_bounds(&part).is_ok(), "no bounds yet");
        part.imported_bounds = Some([[-2.0, 0.0, -2.0], [2.0, 30.0, 2.0]]);
        assert!(check_chimneys_in_bounds(&part).is_ok());
        for axis in 0..3 {
            let mut outside = part.clone();
            outside.chimneys[0].top[axis] = if axis == 1 { 30.01 } else { 2.01 };
            assert!(check_chimneys_in_bounds(&outside).is_err(), "axis {axis}");
        }
    }
}
