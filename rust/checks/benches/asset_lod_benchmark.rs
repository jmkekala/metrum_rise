// SPDX-License-Identifier: GPL-3.0-or-later

//! Isolated allocation-free authored LOD projection/selection, without a world or Godot, and the
//! plan and the row build of a cemetery's grave rows (`PARCEL-98`).

use criterion::{Criterion, black_box, criterion_group, criterion_main};
use glam::{Mat4, Vec2, Vec3};
use metrum_rise::assets::asset::{GraveBed, GraveKind, GraveLines, plan_grave_rows};
use metrum_rise::assets::lod_policy::{LodQuality, projected_size_pixels, select_lod};
use metrum_rise::nodes::sim::core::grave_row_build;
use std::time::Duration;

fn bench_policy(c: &mut Criterion) {
    let mut group = c.benchmark_group("AssetLod");
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(2));
    group.sample_size(30);
    let matrix = Mat4::perspective_rh_gl(60_f32.to_radians(), 16.0 / 9.0, 0.1, 5000.0)
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -100.0));
    group.bench_function("project_and_select", |b| {
        b.iter(|| {
            let pixels = projected_size_pixels(
                black_box(-Vec3::splat(10.0)),
                black_box(Vec3::splat(10.0)),
                black_box(matrix),
                black_box(Vec2::new(1920.0, 1080.0)),
            );
            black_box(select_lod(
                pixels,
                black_box(4),
                black_box(Some(1)),
                LodQuality::Balanced,
            ))
        })
    });
    group.bench_function("select_only", |b| {
        b.iter(|| {
            black_box(select_lod(
                black_box(200.0),
                black_box(4),
                black_box(Some(1)),
                LodQuality::Balanced,
            ))
        })
    });
    group.finish();
}

// A cemetery's row plan (`PARCEL-98`), made when it is placed, loaded or reloaded: the churchyard's
// 78 rows and the large cemetery's 420; and the plan with its instance rows written.
fn bench_grave_rows(c: &mut Criterion) {
    let mut group = c.benchmark_group("GraveRows");
    let kinds = [Some(GraveKind {
        graves: 5,
        cell_mm: [6_000, 2_500],
        pivot_mm: [0, -780],
        variants: 1,
    }); 3];
    for (rows, [width, depth]) in [(78, [39.0, 41.5]), (420, [87.0, 96.0])] {
        let bed = GraveBed {
            min: [-width / 2.0, 0.0],
            max: [width / 2.0, depth],
            lines: GraveLines::X,
            rows: (1..=3).map(|n| format!("prop.grave.hautarivi_{n}")).collect(),
            service_way_m: 3.0,
        };
        let beds = [bed];
        assert_eq!(plan_grave_rows(&beds, &kinds, [0.0; 2]).len(), rows);
        group.bench_function(format!("build_{rows}"), |b| {
            b.iter(|| grave_row_build(black_box(&beds), black_box(&kinds)))
        });
        group.bench_function(format!("plan_{rows}"), |b| {
            b.iter(|| plan_grave_rows(black_box(&beds), black_box(&kinds), black_box([0.0; 2])))
        });
    }
    group.finish();
}

criterion_group!(benches, bench_policy, bench_grave_rows);
criterion_main!(benches);
