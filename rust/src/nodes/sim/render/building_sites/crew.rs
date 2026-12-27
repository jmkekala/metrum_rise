// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the crew of the sites round the camera walks and stands, the lamps that are lit there, and
//! what is solid. All of it is in a site's own frame, the street towards +Z.

use super::draw::{Draw, Seen};
use super::plan::Thing;
use super::slice::Model;
use glam::{Mat4, Quat, Vec2, Vec3, Vec4Swizzles};
use godot::prelude::*;

// How far the drawn things stay inside the ground kept for them.
const ROOM_M: f32 = 0.15;

fn points(line: Option<[Vec3; 2]>) -> PackedVector3Array {
    line.map_or_else(PackedVector3Array::new, |ends| {
        ends.iter().map(|p| Vector3::new(p.x, p.y, p.z)).collect()
    })
}

fn transform(pose: Mat4) -> Transform3D {
    let v = |v: glam::Vec4| Vector3::new(v.x, v.y, v.z);
    Transform3D::new(Basis::from_cols(v(pose.x_axis), v(pose.y_axis), v(pose.z_axis)), v(pose.w_axis))
}

// Middle and half size of all on the ground nobody gets through at progress `p`.
fn solids(model: &Model, p: f32) -> Vec<[Vec2; 2]> {
    let mut found: Vec<[Vec2; 2]> = model.floors[0].slab.iter()
        .map(|slab| [slab.w_axis.xz(), Vec2::new(slab.x_axis.x, slab.z_axis.z) * 0.5])
        .collect();
    if p < 0.985 {
        found.extend(model.plan.fence_lines);
    }
    for thing in &model.plan.things {
        let [at, half] = thing.room;
        let (from, to) = match thing.thing {
            Thing::Digger | Thing::IdleDigger => {
                if p < 0.34 {
                    // Its tracks, not all it reaches.
                    let half = Vec2::splat(1.4 * thing.pose.x_axis.truncate().length());
                    found.push([thing.pose.w_axis.xz(), half]);
                }
                continue;
            }
            Thing::Rebar => continue,
            Thing::Crane => (0.10, 0.86),
            Thing::Hut | Thing::HutOnHut => (0.0, 0.93),
            Thing::Van => (0.03, 0.955),
            Thing::Car(_) => (0.03, 0.93),
            Thing::Toilet | Thing::Lamp => (0.0, 0.92),
            Thing::Skip => (0.10, 0.94),
            Thing::Bricks | Thing::Blocks | Thing::Timber | Thing::Mixer => (0.08, 0.80),
        };
        if p >= from && p < to {
            found.push([at, half - Vec2::splat(ROOM_M)]);
        }
    }
    found
}

impl Draw {
    // Five numbers a site: the middle of its street side, x and z, the way to the street and its progress.
    pub(crate) fn site_mouths(&self, eye: Vec3, reach: f32) -> PackedFloat32Array {
        self.seen.iter().filter(|site| site.at.distance(eye) < reach).filter_map(|site| {
            let model = self.models.get(&site.asset)?.get()?;
            let [[left, half], [right, _], ..] = model.plan.fence_lines;
            let at = Vec3::new((left.x + right.x) * 0.5, 0.0, left.y + half.y);
            let turn = Quat::from_rotation_y(site.facing[0].atan2(site.facing[1]));
            let (at, out) = (site.at + turn * at, turn * Vec3::Z);
            Some([at.x, at.z, out.x, out.z, site.p])
        }).flatten().collect()
    }

    /// The sites within `reach` of `eye`, the nearest first. O(active sites) and the things on those.
    pub(crate) fn sites_near(&self, eye: Vec3, reach: f32) -> VarArray {
        let mut near: Vec<(f32, &Seen, &Model)> = self.seen.iter()
            .filter_map(|site| {
                let far = site.at.distance(eye);
                let model = self.models.get(&site.asset).and_then(|model| model.get())?;
                (far < reach).then_some((far, site, model))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut found = VarArray::new();
        for (_, site, model) in near {
            let p = site.p;
            let plan = &model.plan;
            let works = (0.02..0.95).contains(&p);
            let by_day = works && !site.is_night;
            let walk = plan.walk.filter(|_| by_day).map(|ends| ends.map(|v| Vec3::new(v.x, 0.05, v.y)));
            let cut = ((p - 0.12) / 0.60).clamp(0.0, 1.0) * model.top;
            // On the deck under the top one, whose posts and rails are round them.
            let deck = model.shown_lifts(p, cut).checked_sub(2).filter(|_| by_day)
                .and_then(|level| model.lifts[level].lane.map(|ends| {
                    ends.map(|v| Vec3::new(v.x, (level + 1) as f32 * 2.0, v.y))
                }));
            let stand = |v: Vec2, yaw: f32| Vector4::new(v.x, 0.05, v.y, yaw);
            let gate = plan.gate.filter(|_| works).map(|at| stand(at, 0.4));
            let helper = plan.helper.filter(|_| by_day && p < 0.34).map(|(at, yaw)| stand(at, yaw));
            let pose = Mat4::from_rotation_translation(
                Quat::from_rotation_y(site.facing[0].atan2(site.facing[1])), site.at);
            let lamps: Array<Transform3D> = plan.things.iter()
                .filter(|thing| thing.thing == Thing::Lamp && p < 0.92)
                .map(|thing| transform(thing.pose))
                .collect();
            let solid: PackedFloat32Array = solids(model, p).iter()
                .flat_map(|[at, half]| [at.x, at.y, half.x, half.y])
                .collect();
            found.push(&vdict! {
                "key": site.key as i64,
                "pose": transform(pose),
                "runs": self.runs,
                "walk": points(walk),
                "deck": points(deck),
                "gate": gate.map_or(Variant::nil(), |v| v.to_variant()),
                "helper": helper.map_or(Variant::nil(), |v| v.to_variant()),
                "lamps": lamps,
                "solid": solid,
            }.to_variant());
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::sim::render::building_sites::slice;
    use crate::simulation::buildings::allocator::LotRect;

    #[test]
    fn the_gate_stays_open_and_nothing_is_left_at_the_end() {
        let model = slice::build("".as_ref(), &[], [0.0, 0.0, 1.0], LotRect::centred([4, 5], 10.0));
        let open = |p: f32, at: Vec2| solids(&model, p).iter()
            .all(|[middle, half]| (at - *middle).abs().cmpgt(*half).any());
        assert!(open(0.5, Vec2::new(0.0, 24.6)) && open(0.5, Vec2::new(0.0, 22.0)));
        assert!(!open(0.5, Vec2::new(10.0, 24.6)));
        assert_eq!(solids(&model, 0.99).len(), model.floors[0].slab.len());
    }
}
