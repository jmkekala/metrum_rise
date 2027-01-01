# SPDX-License-Identifier: GPL-3.0-or-later

## Keeps the sun's shadow edges still while the sun moves (docs/terrain.md "Still shadow edges",
## RENDER-115).
##
## Godot snaps each shadow cascade to whole texels counted from the world's origin along the light's
## axes. A light that turns swings that grid about the origin: 1 km out it slides over the ground at
## 4 m a second at the game's normal pace, and every shadow edge flickers. Here the light turns in
## steps that move the grid by whole texels where the camera looks, so it stays where it was. The
## cascades' texels are whole multiples of each other, so one step suits all of them.
extends RefCounted

# The most the light may lag or jump where the texels allow it, and the turn that starts afresh.
const MAX_STEP_RAD := 0.0009
const RESTART_RAD := 0.02
# Texels of cascades 1 to 3 over the first one's, near the ground and from above. Near the ground the
# first cascade ends about 15 m off instead of 42 m; from above nothing is that near.
const NEAR_RATIOS: Array[float] = [3.0, 9.0, 27.0]
const HIGH_RATIOS: Array[float] = [2.0, 4.0, 8.0]
# The camera heights over the ground between which the last choice is kept.
const NEAR_BELOW_M := 30.0
const HIGH_ABOVE_M := 40.0
# Frames the view angle must rest before the cascades follow it: a speeding car widens it, and
# texels that change size flicker as much as sliding ones.
const REST_FRAMES := 20
# Focus points are this far ahead of the camera at most.
const REACH_M := 200.0

var _basis := Basis.IDENTITY
var _started := false
var _near_ground := false
var _seen_angle := -1.0
var _rested := 0
var _angle := -1.0
# World size of a texel per cascade, coarsest last.
var _texels := PackedFloat32Array()


## Lays the cascades of `sun` out for `camera`, `height` over the ground.
func fit(sun: DirectionalLight3D, camera: Camera3D, height: float) -> void:
	var size := camera.get_viewport().get_visible_rect().size
	if camera.projection != Camera3D.PROJECTION_PERSPECTIVE or size.y <= 0.0:
		_texels.clear()
		return
	_near_ground = height < (HIGH_ABOVE_M if _near_ground else NEAR_BELOW_M)
	var far := maxf(minf(sun.directional_shadow_max_distance, camera.far), camera.near + 0.001)
	# How far a corner of the view is off its axis, squared, per metre squared of distance.
	var spread := _spread(camera.fov, size)
	_rested = _rested + 1 if is_equal_approx(camera.fov, _seen_angle) else 0
	_seen_angle = camera.fov
	if _angle < 0.0 or _rested >= REST_FRAMES:
		_angle = camera.fov
	var four := sun.directional_shadow_mode == DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
	var ratios: Array[float] = NEAR_RATIOS if _near_ground else HIGH_RATIOS
	if not four:
		ratios = [ratios[1]]
	var atlas := float(atlas_size(4 if four else 2))
	var texture := atlas * 0.5 if four else atlas
	var texels := layout(far, camera.near, _spread(_angle, size), ratios, sun, texture)
	var ends := ends_for(texels, far, camera.near, spread, sun, texture)
	for i in ratios.size():
		sun.set("directional_shadow_split_%d" % (i + 1), (ends[i] - camera.near) / (far - camera.near))
	_texels = texels


## Whether another `fit()` for the same camera would leave the cascades as they are.
func is_settled() -> bool:
	return _angle == _seen_angle


## Texels along a side of the map that holds every cascade: twice the project's for four of them.
static func atlas_size(splits: int) -> int:
	var size: int = ProjectSettings.get_setting_with_override("rendering/lights_and_shadows/directional_shadow/size")
	return size * 2 if splits == 4 else size


## The direction-to-light `target` as the light should take it: the last basis, turned by whole
## texels around `focus`.
func turn(target: Vector3, focus: Vector3) -> Basis:
	if not _started or _basis.z.angle_to(target) > RESTART_RAD:
		_started = true
		var up := Vector3.UP if absf(target.y) < 0.999 else Vector3.FORWARD
		_basis = Basis.looking_at(-target, up)
		return _basis
	# A turn by `a` about the light's x axis moves the grid along y by `a * depth`, and the reverse.
	var depth := absf(_basis.z.dot(focus))
	var step := MAX_STEP_RAD
	for i in range(_texels.size() - 1, -1, -1):
		step = _texels[i] / maxf(depth, 0.001)
		if step <= MAX_STEP_RAD:
			break
	step = minf(step, MAX_STEP_RAD * 2.0)
	var way := _basis.z.cross(target)
	var turned := _basis.x * snappedf(way.dot(_basis.x), step) + _basis.y * snappedf(way.dot(_basis.y), step)
	if turned != Vector3.ZERO:
		_basis = (Basis(turned.normalized(), turned.length()) * _basis).orthonormalized()
	return _basis


## The point on the ground the camera looks at, no farther than REACH_M.
static func focus_of(camera: Camera3D, height: float) -> Vector3:
	var ahead := -camera.global_basis.z
	return camera.global_position + ahead * clampf(height / maxf(-ahead.y, 0.1), 8.0, REACH_M)


## Texel sizes per cascade: the last covers the view out to `far`, the others a whole share of it.
static func layout(far: float, near: float, spread: float, ratios: Array[float], sun: DirectionalLight3D,
		texture: float) -> PackedFloat32Array:
	var count := ratios.size()
	var begin := near
	var texels := PackedFloat32Array()
	# The last cascade's start hangs on the earlier ones and theirs on its texel; it settles at once.
	for pass_index in 4:
		var last := _texel(_radius(begin, far, spread, texture), sun, texture)
		texels.clear()
		for i in count:
			texels.append(last / ratios[count - 1] * (ratios[i - 1] if i > 0 else 1.0))
		texels.append(last)
		var ends := ends_for(texels, far, near, spread, sun, texture)
		begin = _begin(count, ends, near, sun)
	return texels


## Where each cascade but the last must end for its texels to have the size in `texels`.
static func ends_for(texels: PackedFloat32Array, far: float, near: float, spread: float,
		sun: DirectionalLight3D, texture: float) -> PackedFloat32Array:
	var ends := PackedFloat32Array()
	for i in texels.size() - 1:
		var n := _begin(i, ends, near, sun)
		var soft := tan(deg_to_rad(sun.light_angular_distance))
		var radius := (texels[i] * texture * 0.5 - soft * sun.directional_shadow_pancake_size) / (1.0 + 2.0 * soft)
		radius *= (texture - 2.0) / texture
		# _radius() solved for its far end.
		var a := 0.25 + spread
		var c := n * n * 0.25 - radius * radius
		var end := (n * 0.5 + sqrt(maxf(n * n * 0.25 - 4.0 * a * c, 0.0))) / (2.0 * a)
		ends.append(clampf(end, (ends[i - 1] if i > 0 else near) + 0.5, far))
	return ends


# Cascades that blend start where the one before them starts.
static func _begin(cascade: int, ends: PackedFloat32Array, near: float, sun: DirectionalLight3D) -> float:
	var back := 2 if sun.directional_shadow_blend_splits else 1
	return ends[cascade - back] if cascade >= back else near


static func _spread(angle_deg: float, size: Vector2) -> float:
	var half := tan(deg_to_rad(angle_deg * 0.5))
	return half * half * (1.0 + pow(size.x / size.y, 2.0))


# The engine's own sums (RendererSceneCull::_light_instance_setup_directional_shadow, 4.7).
static func _radius(near: float, far: float, spread: float, texture: float) -> float:
	return sqrt(pow((far - near) * 0.5, 2.0) + spread * far * far) * texture / (texture - 2.0)


static func _texel(radius: float, sun: DirectionalLight3D, texture: float) -> float:
	var soft := tan(deg_to_rad(sun.light_angular_distance))
	return 2.0 * (radius + soft * (2.0 * radius + sun.directional_shadow_pancake_size)) / texture
