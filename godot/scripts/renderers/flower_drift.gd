# SPDX-License-Identifier: GPL-3.0-or-later

## Builds the planted flowers' and shrubs' meshes from the pack's own models (flower_drift.gdshader
## draws them). A flower's model is one plant alone; here its cards are dealt out over a drift of
## smaller plants with grass between them, so placements half a metre to a metre apart close into
## one bed, and a single click grows a clump. A shrub keeps its whole model.
extends RefCounted

const LEAF := 0
const BLOOM := 1
const BLADE := 2
# Distance a drift changes to its few-card level, metres.
const FAR_M := 45.0
const NEVER_M := 100000.0
# Per flower: plants in the drift, its radius (m), leaf and bloom cards a plant, the cards that
# make one bloom, how much narrower than modelled a bloom stands, the plants' size band, and the
# grass blades between them with their height (m).
const DRIFTS := {
	"lupine": {"plants": 6, "radius": 0.52, "leaves": 17, "blooms": 2, "cards": 2, "narrow": 0.62,
		"size": Vector2(0.68, 1.02), "blades": 40, "blade_m": 0.42},
	"phlox": {"plants": 5, "radius": 0.52, "leaves": 22, "blooms": 5, "cards": 2, "narrow": 0.85,
		"size": Vector2(0.70, 1.02), "blades": 28, "blade_m": 0.26},
	"peony": {"plants": 2, "radius": 0.34, "leaves": 84, "blooms": 8, "cards": 1, "narrow": 1.0,
		"size": Vector2(0.82, 1.02), "blades": 24, "blade_m": 0.22},
	"summer_flowers": {"plants": 7, "radius": 0.36, "leaves": 13, "blooms": 5, "cards": 1, "narrow": 0.95,
		"size": Vector2(0.75, 1.1), "blades": 24, "blade_m": 0.14},
}
const SHRUB_BLADES := 26
const SHRUB_BLADE_M := 0.20
const SWAY_PER_M := 0.18

## The card surface of `form`: `arrays` are its model's cards (four vertices each, blooms in the
## atlas's upper half), `mean` the atlas's mean colour. Startup only, O(cards).
static func surface(form: String, arrays: Array, mean: Array, blooming: bool) -> Array:
	var leaves: Array[int] = []
	var blooms: Array[int] = []
	var uvs: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV]
	for card in range(uvs.size() / 4):
		var v := (uvs[card * 4].y + uvs[card * 4 + 2].y) * 0.5
		(blooms if blooming and v < 0.5 else leaves).append(card)
	var out := {"vertex": PackedVector3Array(), "normal": PackedVector3Array(), "color": PackedColorArray(),
		"uv": PackedVector2Array(), "uv2": PackedVector2Array(), "custom": PackedFloat32Array(),
		"index": PackedInt32Array()}
	var rng := RandomNumberGenerator.new()
	rng.seed = hash(form)
	if not DRIFTS.has(form):
		for card in leaves + blooms:
			_card(out, arrays, mean, card, Transform3D.IDENTITY, Vector2.ZERO, 1.0,
				Vector3(0.0, 0.0, NEVER_M), BLOOM if card in blooms else LEAF, 0.0)
		_blades(out, rng, SHRUB_BLADES, 0.45, SHRUB_BLADE_M)
		return _arrays(out)
	var drift: Dictionary = DRIFTS[form]
	var plants := int(drift.plants)
	var per: int = drift.cards
	for plant in range(plants):
		# The sunflower spiral fills the drift evenly; the jitter hides it. The first plants stand in
		# the middle and stay when the drift thins.
		var angle := plant * 2.39996 + rng.randf_range(-0.5, 0.5)
		var at: Vector2 = Vector2.from_angle(angle) * float(drift.radius) * sqrt((plant + 0.25) / plants)
		var size := rng.randf_range(drift.size.x, drift.size.y) * (1.0 - 0.22 * at.length() / float(drift.radius))
		var grow := Transform3D(Basis(Vector3.UP, rng.randf() * TAU).scaled(Vector3.ONE * size),
			Vector3(at.x, 0.0, at.y))
		var rank := 0.0 if plant < 2 else float(plant) / plants
		for far in [false, true]:
			var level := Vector3(1.0, FAR_M, NEVER_M) if far else Vector3(0.0, 0.0, FAR_M)
			# The far level: fewer, larger cards of about the same cover.
			var start := rng.randi() % leaves.size()
			var count := clampi(int(drift.leaves) / 4, 6, 14) if far else int(drift.leaves)
			for i in range(count):
				# Evenly through the model's own order, so the plant keeps its shape.
				_card(out, arrays, mean, leaves[(start + i * leaves.size() / count) % leaves.size()], grow, at,
					2.4 if far else 1.0, level, LEAF, rank)
			for i in range(maxi(2, int(drift.blooms) * 2 / 3) if far else int(drift.blooms)):
				var first := blooms[rng.randi() % (blooms.size() / per) * per]
				for card in range(first, first + (1 if far else per)):
					_card(out, arrays, mean, card, grow, at,
						float(drift.narrow) * (1.9 if far else 1.0), level, BLOOM, rank)
	_blades(out, rng, int(drift.blades), float(drift.radius) * 1.15, float(drift.blade_m))
	return _arrays(out)

# One card of the model, moved to its plant; `wide` scales it about its own axis (its v direction).
static func _card(out: Dictionary, arrays: Array, mean: Array, card: int, grow: Transform3D,
		foot: Vector2, wide: float, level: Vector3, kind: int, rank: float) -> void:
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var first := card * 4
	var base: int = out.vertex.size()
	for k in range(4):
		# Corners 0-1 and 2-3 are the card's two ends.
		var pair := first + (k ^ 1)
		var middle := (points[first + k] + points[pair]) * 0.5
		var at := grow * (middle + (points[first + k] - middle) * wide)
		var tint: Color = arrays[Mesh.ARRAY_COLOR][first + k]
		out.vertex.append(at)
		out.normal.append((grow.basis.orthonormalized() * arrays[Mesh.ARRAY_NORMAL][first + k] as Vector3))
		out.color.append(Color(tint.r * mean[0], tint.g * mean[1], tint.b * mean[2],
			clampf(at.y * SWAY_PER_M, 0.0, 0.8)))
		out.uv.append(arrays[Mesh.ARRAY_TEX_UV][first + k])
		out.uv2.append(foot)
		out.custom.append_array(PackedFloat32Array([level.x, level.y, level.z, kind * 2.0 + rank]))
	out.index.append_array(PackedInt32Array([base, base + 1, base + 2, base, base + 2, base + 3]))

# Single tapered blades, one triangle each, fanned out from the ground between the plants.
static func _blades(out: Dictionary, rng: RandomNumberGenerator, count: int, radius: float,
		height: float) -> void:
	for blade in range(count):
		var foot := Vector2.from_angle(rng.randf() * TAU) * radius * sqrt(rng.randf())
		var lean := Vector2.from_angle(rng.randf() * TAU) * rng.randf_range(0.05, 0.4) * height
		var side := Vector2.from_angle(rng.randf() * TAU) * 0.012
		var tall := height * rng.randf_range(0.55, 1.15)
		var base: int = out.vertex.size()
		for at: Vector3 in [Vector3(foot.x - side.x, -0.03, foot.y - side.y),
				Vector3(foot.x + side.x, -0.03, foot.y + side.y),
				Vector3(foot.x + lean.x, tall, foot.y + lean.y)]:
			out.vertex.append(at)
			out.normal.append(Vector3.UP)
			out.color.append(Color(1, 1, 1, clampf(at.y * SWAY_PER_M * 1.5, 0.0, 0.8)))
			out.uv.append(Vector2.ZERO)
			out.uv2.append(foot)
			out.custom.append_array(PackedFloat32Array([0.0, 0.0, NEVER_M, BLADE * 2.0]))
		out.index.append_array(PackedInt32Array([base, base + 1, base + 2]))

static func _arrays(out: Dictionary) -> Array:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = out.vertex
	arrays[Mesh.ARRAY_NORMAL] = out.normal
	arrays[Mesh.ARRAY_COLOR] = out.color
	arrays[Mesh.ARRAY_TEX_UV] = out.uv
	arrays[Mesh.ARRAY_TEX_UV2] = out.uv2
	arrays[Mesh.ARRAY_CUSTOM0] = out.custom
	arrays[Mesh.ARRAY_INDEX] = out.index
	return arrays
