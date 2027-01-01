// SPDX-License-Identifier: GPL-3.0-or-later

//! The signs over buildings with a trouble that lasts (`docs/ui.md` "Signs over buildings",
//! `RENDER-163`): which stand for a building, a street or several streets, where, and their
//! drawing. A sign is a canvas item of its own, drawn once and from then on only moved and
//! faded. `building_signs.gd` asks the simulation for the buildings and answers the clicks.

use godot::classes::rendering_server::CanvasItemTextureFilter;
use godot::classes::{Camera3D, Font, RenderingServer, StyleBox, Texture2D};
use godot::global::HorizontalAlignment;
use godot::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Floats a building in `SimulationNode.get_building_signs`.
const FLOATS: usize = 6;
const GROUP_S: f32 = 0.2;
const FADE_S: f32 = 0.3;
/// How near each other two signs may stand on the screen, in signs; those already apart come
/// nearer and those already joined go further before that changes.
const APART: f32 = 1.25;
const STREETS_APART: f32 = 2.0;
const SLACK: f32 = 1.25;
const OVER_ROOF_M: f32 = 1.0;
/// Signs are grouped and drawn so far beyond the screen's edge, in signs.
const MARGIN: f32 = 3.0;
/// The plate of a group's number, in heights of its figures.
const PLATE_HIGH: f32 = 1.5;
const SHADE: f32 = 0.16;
/// A light that differs less is the same to the eye.
const LIGHT_STEP: f32 = 1.0 / 256.0;

/// What the signs are placed for: the camera, the screen and a sign's size on it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    eye: Transform3D,
    near: f32,
    fov_deg: f32,
    screen: Vector2,
    sign: f32,
}

impl View {
    // Where `at` is on the screen, as `Camera3D.unproject_position` has it; none beside or behind
    // the camera.
    fn place(&self, at: Vector3) -> Option<Vector2> {
        let to = at - self.eye.origin;
        let depth = -self.eye.basis.col_c().dot(to);
        if depth < self.near {
            return None;
        }
        let half = (self.fov_deg.to_radians() * 0.5).tan() * depth;
        let right = self.eye.basis.col_a().dot(to) / (half * self.screen.x / self.screen.y);
        let up = self.eye.basis.col_b().dot(to) / half;
        Some(Vector2::new(0.5 + 0.5 * right, 0.5 - 0.5 * up) * self.screen)
    }

    fn sees(&self, place: Vector2) -> bool {
        let margin = self.sign * MARGIN;
        place.x >= -margin
            && place.y >= -margin
            && place.x < self.screen.x + margin
            && place.y < self.screen.y + margin
    }
}

/// A building alone by its place, a group by its first street.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Building([u32; 3]),
    Street(i32),
}

#[derive(Clone, Debug)]
struct Sign {
    /// Where it stands and where it should, in the world.
    at: Vector3,
    goal: Vector3,
    count: usize,
    /// How far its buildings reach from its middle.
    reach: f32,
    alpha: f32,
    stays: bool,
}

#[derive(Default)]
struct Street {
    id: i32,
    days: f32,
    middle: Vector3,
    buildings: Vec<Vector3>,
}

/// Which signs there are and where.
#[derive(Default)]
struct Book {
    /// The longest waiting first.
    streets: Vec<Street>,
    signs: BTreeMap<Key, Sign>,
    /// The streets that show their buildings, and which street's sign each of the others shares.
    split: BTreeSet<i32>,
    joined: HashMap<i32, i32>,
    group_wait_s: f32,
    /// What the signs were last placed for, whether they were grouped for that, and whether one
    /// still moves or fades.
    view: Option<View>,
    is_grouped: bool,
    is_easing: bool,
}

impl Book {
    // Takes the buildings as the simulation gives them.
    fn set_rows(&mut self, rows: &[f32]) {
        self.is_grouped = false;
        let mut streets: BTreeMap<i32, Street> = BTreeMap::new();
        for row in rows.as_chunks::<FLOATS>().0 {
            let id = row[4] as i32;
            let street = streets.entry(id).or_default();
            street.id = id;
            street.days = street.days.max(row[3]);
            street
                .buildings
                .push(Vector3::new(row[0], row[1] + OVER_ROOF_M, row[2]));
        }
        self.streets = streets.into_values().collect();
        for street in &mut self.streets {
            street.middle = middle_of(&street.buildings);
        }
        // The first of neighbours that share a sign is the longest waiting; the sort is stable.
        self.streets.sort_by(|a, b| b.days.total_cmp(&a.days));
    }

    // One frame: groups the signs anew where that is due and brings each nearer to its place and
    // its look. Whether the screen changes. Grouping ([`Self::group`]) at most five times a
    // second, and `O(signs)` a frame while the view moves or a sign comes, goes or slides, else `O(1)`.
    fn advance(&mut self, view: View, delta_s: f32) -> bool {
        let mut changes = self.view != Some(view);
        self.view = Some(view);
        self.is_grouped &= !changes;
        self.group_wait_s -= delta_s;
        if self.group_wait_s <= 0.0 && !self.is_grouped {
            self.group_wait_s = GROUP_S;
            self.group(&view);
            self.is_grouped = true;
            self.is_easing = true;
            // A number may have changed where nothing moves.
            changes = true;
        }
        if self.is_easing {
            self.is_easing = self.ease(delta_s);
        }
        changes || self.is_easing
    }

    // Whether a sign was not yet where and as it should be.
    fn ease(&mut self, delta_s: f32) -> bool {
        let mut moves = false;
        let step = delta_s / FADE_S;
        let nearer = 1.0 - (-delta_s / (FADE_S * 0.4)).exp();
        self.signs.retain(|_, sign| {
            let alpha = if sign.stays {
                sign.alpha + step
            } else {
                sign.alpha - step
            };
            let alpha = alpha.clamp(0.0, 1.0);
            moves |= alpha != sign.alpha || sign.at != sign.goal;
            sign.alpha = alpha;
            sign.at += (sign.goal - sign.at) * nearer;
            if sign.at.distance_squared_to(sign.goal) < 0.01 {
                sign.at = sign.goal;
            }
            sign.stays || alpha > 0.0
        });
        moves
    }

    // Which signs there are, seen from `view`.
    fn group(&mut self, view: &View) {
        for sign in self.signs.values_mut() {
            sign.stays = false;
        }
        let streets = std::mem::take(&mut self.streets);
        let side = view.sign * STREETS_APART * SLACK;
        let mut split = BTreeSet::new();
        let mut joined = HashMap::new();
        // The streets with a sign for all, by square of the screen, and what each stands for.
        let mut squares: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut places = vec![Vector2::ZERO; streets.len()];
        let mut members: BTreeMap<usize, Vec<Vector3>> = BTreeMap::new();
        for (i, street) in streets.iter().enumerate() {
            if street.buildings.len() > 1 && self.has_room(view, street) {
                split.insert(street.id);
                for &at in &street.buildings {
                    self.put(street.id, &[at]);
                }
                continue;
            }
            let Some(place) = view.place(street.middle).filter(|&place| view.sees(place)) else {
                continue;
            };
            let square = (
                (place.x / side).floor() as i32,
                (place.y / side).floor() as i32,
            );
            let held = self.joined.get(&street.id);
            let mut with = (i, f32::INFINITY);
            for x in square.0 - 1..=square.0 + 1 {
                for z in square.1 - 1..=square.1 + 1 {
                    for &other in squares.get(&(x, z)).into_iter().flatten() {
                        let far = places[other].distance_to(place);
                        let holds = held == Some(&streets[other].id);
                        let room = if holds {
                            side
                        } else {
                            view.sign * STREETS_APART
                        };
                        if far < room && far < with.1 {
                            with = (other, far);
                        }
                    }
                }
            }
            joined.insert(street.id, streets[with.0].id);
            if with.0 == i {
                places[i] = place;
                squares.entry(square).or_default().push(i);
            }
            members.entry(with.0).or_default().extend(&street.buildings);
        }
        for (first, buildings) in members {
            self.put(streets[first].id, &buildings);
        }
        self.streets = streets;
        self.split = split;
        self.joined = joined;
    }

    // Whether no two buildings' signs of `street` would stand on each other. It ends at the first
    // two that would; a street with room for all of its `n` buildings takes `n * n / 2` comparisons.
    fn has_room(&self, view: &View, street: &Street) -> bool {
        let room = view.sign
            * if self.split.contains(&street.id) {
                1.0
            } else {
                APART
            };
        let mut places: Vec<Vector2> = Vec::with_capacity(street.buildings.len());
        let mut is_seen = false;
        // One beside or behind the camera is out of sight, and near.
        for place in street.buildings.iter().filter_map(|&at| view.place(at)) {
            is_seen |= view.sees(place);
            if (places.iter()).any(|o| (o.x - place.x).abs() < room && (o.y - place.y).abs() < room)
            {
                return false;
            }
            places.push(place);
        }
        is_seen
    }

    // The sign of `buildings`, of `street` and those that share its sign.
    fn put(&mut self, street: i32, buildings: &[Vector3]) {
        let (key, middle) = match buildings {
            // Adding zero makes one of both zeros.
            &[at] => (
                Key::Building([at.x, at.y, at.z].map(|v| (v + 0.0).to_bits())),
                at,
            ),
            _ => (Key::Street(street), middle_of(buildings)),
        };
        let sign = self.signs.entry(key).or_insert_with(|| Sign {
            at: middle,
            goal: middle,
            count: 0,
            reach: 0.0,
            alpha: 0.0,
            stays: true,
        });
        sign.goal = middle;
        sign.count = buildings.len();
        sign.stays = true;
        sign.reach = buildings
            .iter()
            .map(|at| at.distance_to(middle))
            .fold(0.0, f32::max);
    }

    // The signs on the screen, or just beside it, with the upper left corner of each one's symbol, the
    // nearest last. The symbol stands over the number, whose plate (`plate_high`) stands on the
    // roof.
    fn placed(&self, plate_high: f32, out: &mut Vec<(Key, f32, Vector2)>) {
        out.clear();
        let Some(view) = &self.view else {
            return;
        };
        for (&key, sign) in &self.signs {
            let Some(mut foot) = view.place(sign.at).filter(|&place| view.sees(place)) else {
                continue;
            };
            if sign.count > 1 {
                foot.y -= plate_high;
            }
            let corner = (foot - Vector2::new(view.sign * 0.5, view.sign)).round();
            out.push((key, sign.at.distance_squared_to(view.eye.origin), corner));
        }
        out.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    }
}

fn middle_of(buildings: &[Vector3]) -> Vector3 {
    let share = 1.0 / buildings.len().max(1) as f32;
    buildings
        .iter()
        .fold(Vector3::ZERO, |sum, &at| sum + at * share)
}

/// What a sign is drawn with.
struct Look {
    parent: Rid,
    icon: Gd<Texture2D>,
    font: Gd<Font>,
    plate: Gd<StyleBox>,
    ink: Color,
    line: f32,
    font_size: i32,
}

impl Look {
    fn plate_high(&self) -> f32 {
        (self.font_size as f32 * PLATE_HIGH).round()
    }

    // Draws a sign of `count` buildings into the new canvas item `item`, its symbol `size` wide
    // from the item's origin. In full light; the item's modulation dims and fades all of it.
    fn draw(&mut self, item: Rid, size: f32, count: usize) {
        let symbol = Rect2::new(Vector2::ZERO, Vector2::new(size, size));
        let under = Rect2::new(Vector2::new(0.0, self.line), symbol.size);
        for grow in [0.0, self.line] {
            self.icon
                .draw_rect_ex(item, under.grow(grow), false)
                .modulate(Color::from_rgba(0.0, 0.0, 0.0, SHADE))
                .done();
        }
        self.icon.draw_rect(item, symbol, false);
        if count == 1 {
            return;
        }
        let text = count.to_string();
        let wide = self
            .font
            .get_string_size_ex(&text)
            .font_size(self.font_size)
            .done()
            .x;
        let tall = self.plate_high();
        let left = (size * 0.5 - wide * 0.5 - tall * 0.3).round();
        let plate = Rect2::new(
            Vector2::new(left, size),
            Vector2::new((wide + tall * 0.6).ceil(), tall),
        );
        self.plate.draw(item, plate);
        let ascent = self.font.get_ascent_ex().font_size(self.font_size).done();
        let descent = self.font.get_descent_ex().font_size(self.font_size).done();
        let base = size + (tall + ascent - descent) * 0.5;
        self.font
            .draw_string_ex(
                item,
                Vector2::new(plate.center().x - wide * 0.5, base),
                &text,
            )
            .alignment(HorizontalAlignment::LEFT)
            .font_size(self.font_size)
            .modulate(self.ink)
            .done();
    }
}

/// A sign's canvas item and what it was last given.
struct Drawn {
    item: Rid,
    count: usize,
    corner: Vector2,
    rank: i32,
    tint: Color,
    is_shown: bool,
    // The call of `show` that last had it on the screen.
    pass: u32,
}

/// The signs over buildings as one layer of the screen, below the control they are given.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct SignBoard {
    book: Book,
    look: Option<Look>,
    drawn: BTreeMap<Key, Drawn>,
    light: f32,
    // Kept for its room.
    placed: Vec<(Key, f32, Vector2)>,
    // Counts the calls of `show`.
    pass: u32,
}

#[godot_api]
impl SignBoard {
    /// Draws from now on below the canvas item `parent`, with `icon` for the symbol, and for a
    /// group's number the box `plate`, `font` and `ink`. `line` is the plate's border and the
    /// shade's width, in pixels. For another scale of the interface again.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn set_look(
        &mut self,
        parent: Rid,
        icon: Gd<Texture2D>,
        font: Gd<Font>,
        plate: Gd<StyleBox>,
        ink: Color,
        line: f32,
        font_size: i32,
    ) {
        self.clear_items();
        self.look = Some(Look {
            parent,
            icon,
            font,
            plate,
            ink,
            line,
            font_size,
        });
        self.book.view = None;
    }

    /// Takes the buildings as `SimulationNode.get_building_signs` gives them.
    #[func]
    pub fn set_rows(&mut self, rows: PackedFloat32Array) {
        self.book.set_rows(rows.as_slice());
    }

    /// One frame: the signs stand over their buildings as `camera` sees them on a screen of
    /// `screen` pixels, each `size` wide, in the day's `light` (0 to 1). `O(signs log signs)` while
    /// the view moves or a sign changes (they are drawn back to front), `O(1)` else.
    #[func]
    pub fn frame(
        &mut self,
        camera: Gd<Camera3D>,
        screen: Vector2,
        size: f32,
        light: f32,
        delta_s: f32,
    ) {
        let view = View {
            eye: camera.get_camera_transform(),
            near: camera.get_near(),
            fov_deg: camera.get_fov(),
            screen,
            sign: size,
        };
        let is_lit = (light - self.light).abs() < LIGHT_STEP;
        if self.book.advance(view, delta_s) || !is_lit {
            self.light = light;
            self.show();
        }
    }

    /// The sign whose symbol is at `point` of the screen, the nearest if several: `at`, its place in
    /// the world, `count`, its buildings, and `reach`, how far they stand from it. Empty for none.
    /// `O(signs)`.
    #[func]
    pub fn pick(&mut self, point: Vector2) -> VarDictionary {
        let (book, high) = (&self.book, self.look.as_ref().map_or(0.0, Look::plate_high));
        let size = book.view.map_or(0.0, |view| view.sign);
        book.placed(high, &mut self.placed);
        let found = (self.placed.iter().rev())
            .filter(|(_, _, corner)| {
                let from = point - *corner;
                from.x >= 0.0 && from.y >= 0.0 && from.x < size && from.y < size
            })
            .map(|(key, _, _)| &book.signs[key])
            .find(|sign| sign.stays);
        found.map_or_else(VarDictionary::new, |sign| {
            vdict! { "at": sign.goal, "count": sign.count as i64, "reach": sign.reach }
        })
    }

    /// The signs there are, for the tests: `at` and `count` as [`Self::pick`], `alpha`, and
    /// `corner`, its symbol's upper left on the screen, for one that is drawn.
    #[func]
    pub fn get_signs(&self) -> Array<VarDictionary> {
        (self.book.signs.iter().filter(|(_, sign)| sign.stays))
            .map(|(key, sign)| {
                let mut out =
                    vdict! { "at": sign.goal, "count": sign.count as i64, "alpha": sign.alpha };
                if let Some(drawn) = self.drawn.get(key).filter(|drawn| drawn.is_shown) {
                    out.set("corner", drawn.corner);
                }
                out
            })
            .collect()
    }

    /// The canvas items there are, hidden ones and those fading out too, for the tests.
    #[func]
    pub fn get_item_count(&self) -> i64 {
        self.drawn.len() as i64
    }

    /// Frees every canvas item. To be called before the board goes.
    #[func]
    pub fn clear_items(&mut self) {
        let mut server = RenderingServer::singleton();
        for (_, drawn) in std::mem::take(&mut self.drawn) {
            server.free_rid(drawn.item);
        }
    }

    // Brings the canvas items to the book's state: each is drawn when it comes or its number
    // changes, and told of a place, an order or a tint only when that is another.
    fn show(&mut self) {
        let (Some(look), Some(view)) = (self.look.as_mut(), self.book.view) else {
            return;
        };
        let mut server = RenderingServer::singleton();
        let signs = &self.book.signs;
        self.book.placed(look.plate_high(), &mut self.placed);
        self.drawn.retain(|key, drawn| {
            let stays = signs.contains_key(key);
            if !stays {
                server.free_rid(drawn.item);
            }
            stays
        });
        self.pass = self.pass.wrapping_add(1);
        for (rank, &(key, _, corner)) in self.placed.iter().enumerate() {
            let sign = &signs[&key];
            let drawn = self.drawn.entry(key).or_insert_with(|| {
                let item = server.canvas_item_create();
                server.canvas_item_set_parent(item, look.parent);
                server.canvas_item_set_default_texture_filter(
                    item,
                    CanvasItemTextureFilter::LINEAR_WITH_MIPMAPS,
                );
                let corner = Vector2::new(f32::NAN, 0.0);
                Drawn {
                    item,
                    count: 0,
                    corner,
                    rank: -1,
                    tint: Color::WHITE,
                    is_shown: true,
                    pass: 0,
                }
            });
            drawn.pass = self.pass;
            if drawn.count != sign.count {
                if drawn.count > 0 {
                    server.canvas_item_clear(drawn.item);
                }
                look.draw(drawn.item, view.sign, sign.count);
                drawn.count = sign.count;
            }
            if drawn.corner != corner {
                server.canvas_item_set_transform(
                    drawn.item,
                    Transform2D::IDENTITY.translated(corner),
                );
                drawn.corner = corner;
            }
            if drawn.rank != rank as i32 {
                drawn.rank = rank as i32;
                server.canvas_item_set_draw_index(drawn.item, drawn.rank);
            }
            let tint = Color::from_rgba(self.light, self.light, self.light, sign.alpha);
            if drawn.tint != tint {
                server.canvas_item_set_modulate(drawn.item, tint);
                drawn.tint = tint;
            }
        }
        for drawn in self.drawn.values_mut() {
            let is_shown = drawn.pass == self.pass;
            if drawn.is_shown != is_shown {
                server.canvas_item_set_visible(drawn.item, is_shown);
                drawn.is_shown = is_shown;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.05;

    // Straight down from `height` over the middle of the two streets, north up.
    fn down(height: f32) -> View {
        let basis = Basis::from_cols(Vector3::RIGHT, Vector3::FORWARD, Vector3::UP);
        View {
            eye: Transform3D::new(basis, Vector3::new(40.0, height, 50.0)),
            near: 0.05,
            fov_deg: 75.0,
            screen: Vector2::new(1600.0, 1000.0),
            sign: 32.0,
        }
    }

    // Two streets of four and three houses 25 m apart, 100 m from each other, and a lone house.
    fn rows() -> Vec<f32> {
        let mut rows = Vec::new();
        for i in 0..4 {
            rows.extend([25.0 * i as f32, 8.0, 0.0, 3.0, 11.0, 0.0]);
        }
        for i in 0..3 {
            rows.extend([25.0 * i as f32, 8.0, 100.0, 5.0, 12.0, 0.0]);
        }
        rows.extend([900.0, 8.0, 0.0, 2.0, 13.0, 0.0]);
        rows
    }

    fn look(book: &mut Book, height: f32, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            book.advance(down(height), DT);
        }
    }

    fn counts(book: &Book) -> Vec<usize> {
        let mut out: Vec<usize> = book
            .signs
            .values()
            .filter(|s| s.stays)
            .map(|s| s.count)
            .collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn a_building_a_street_or_several_have_one_sign_as_the_screen_has_room() {
        let mut book = Book::default();
        book.set_rows(&rows());
        look(&mut book, 150.0, 0.6);
        assert_eq!(counts(&book), [1; 7], "the lone house is out of sight");
        assert!(book.signs.values().all(|sign| sign.alpha == 1.0));
        look(&mut book, 900.0, 0.6);
        assert_eq!(counts(&book), [1, 3, 4]);
        let street = &book.signs[&Key::Street(11)];
        assert_eq!(
            (street.at, street.reach),
            (Vector3::new(37.5, 9.0, 0.0), 37.5)
        );
        look(&mut book, 5000.0, 0.6);
        // Both streets, and the lone house as far off as it is then.
        assert_eq!(counts(&book), [1, 7]);
        assert!(
            book.signs.contains_key(&Key::Street(12)),
            "the longest waiting street's"
        );
    }

    // What has split up joins again only when it is clearly closer together.
    #[test]
    fn nothing_flickers_where_a_street_splits_up() {
        let mut book = Book::default();
        book.set_rows(&rows());
        look(&mut book, 150.0, 0.6);
        let mut is_joined_at = |height: i32| {
            look(&mut book, height as f32, 0.25);
            counts(&book).last() > Some(&1)
        };
        let together = (150..900)
            .step_by(10)
            .find(|&h| is_joined_at(h))
            .expect("it joins");
        let apart = (100..together)
            .rev()
            .step_by(10)
            .find(|&h| !is_joined_at(h))
            .expect("it splits");
        assert!(
            apart < together - 20,
            "apart at {apart} m, together at {together} m"
        );
    }

    #[test]
    fn a_still_view_at_rest_changes_nothing() {
        let mut book = Book::default();
        book.set_rows(&rows());
        look(&mut book, 150.0, 2.0);
        assert!(!book.advance(down(150.0), DT));
        assert!(book.advance(down(151.0), DT), "the view moved");
        look(&mut book, 151.0, 2.0);
        // Emptied bins take their signs away, by fading.
        book.set_rows(&[]);
        look(&mut book, 151.0, 0.25);
        assert!(counts(&book).is_empty() && !book.signs.is_empty());
        look(&mut book, 151.0, 2.0);
        assert!(book.signs.is_empty() && !book.advance(down(151.0), DT));
    }

    // A group's symbol stands on its number's plate, and of two signs the nearer is drawn last.
    #[test]
    fn the_nearest_sign_is_placed_last_and_none_behind_the_camera() {
        let mut book = Book::default();
        let high = [40.0, 90.0, 50.0, 3.0, 1.0, 0.0];
        let low = [41.0, 8.0, 50.0, 3.0, 2.0, 0.0];
        let above = [40.0, 300.0, 50.0, 3.0, 3.0, 0.0];
        book.set_rows(&[high, low, above].concat());
        book.view = Some(down(150.0));
        for (street, at) in [
            (1, [40.0, 91.0, 50.0]),
            (2, [41.0, 9.0, 50.0]),
            (3, [40.0, 301.0, 50.0]),
        ] {
            book.put(street, &[Vector3::from_array(at)]);
        }
        let mut placed = Vec::new();
        book.placed(21.0, &mut placed);
        assert_eq!(placed.len(), 2);
        assert_eq!(
            placed[1].2,
            Vector2::new(800.0 - 16.0, 500.0 - 32.0),
            "the nearer, in the middle"
        );
        book.signs.clear();
        book.put(
            1,
            &[Vector3::new(39.0, 9.0, 50.0), Vector3::new(41.0, 9.0, 50.0)],
        );
        book.placed(21.0, &mut placed);
        assert_eq!(placed[0].2, Vector2::new(800.0 - 16.0, 500.0 - 32.0 - 21.0));
    }
}
