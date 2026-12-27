# SPDX-License-Identifier: GPL-3.0-or-later

## Deterministic solar and lunar geometry and scene-referred atmospheric lighting.
## The season is an explicit input independent of elapsed lunar days.
extends RefCounted
class_name DayCycle

const LATITUDE_DEG := 62.0
const MIDSUMMER := 172
const HOUR_ANGLE_PER_HOUR_DEG := 15.0

## Hour used by scenes that have no simulation clock to read, such as the asset editor.
const FALLBACK_HOUR := 10.5

## Named hours the player can hold the rendered daylight at, in menu order.
const PRESET_HOURS := {
	"Early Morning": 4.5,
	"Morning": 6.0,
	"Midday": 12.0,
	"Afternoon": 16.0,
	"Evening": 19.5,
	"Golden Hour": 20.25,
	"Sunset": 21.3,
	"Midnight": 0.0,
}

# The moon keeps a month: it rides the ecliptic one synodic period behind the sun, so it drifts
# east among the stars by about its own width an hour, rises some 50 minutes later each day and
# waxes and wanes. The orbit's 5 degree tilt and every perturbation are left out. A new city
# starts on a waxing gibbous moon, up in the afternoon and full four days later.
const SYNODIC_MONTH_DAYS := 29.530589
const MOON_AGE_AT_DAY_ZERO := 11.0
const OBLIQUITY_DEG := 23.44
const MOON_COLOR := Color(0.58, 0.70, 1.00, 1.0)
const MOON_ENERGY := 0.26
const MOON_INDIRECT_ENERGY := 0.10
const MOON_DISK_COLOR := Color(0.92, 0.94, 1.00, 1.0)
const MOON_DISK_INTENSITY := 0.85
const MOON_DISK_DEG := 0.62
const MOON_HALO_DEG := 3.20
const MOON_HALO_STRENGTH := 0.06
# Share of the night disk brightness a moon keeps in a daylit sky, where it reads pale.
const MOON_DISK_DAY_SCALE := 0.35
# Moonlight follows the lit fraction squared: a quarter moon gives about a quarter of a full
# one's light (really nearer a tenth), a thin crescent next to nothing.
const MOON_PHASE_EXPONENT := 2.0

const SUN_ENERGY_PEAK := 1.56
const SUN_INDIRECT_ENERGY_PEAK := 0.35

# Shadow fill (`RENDER-86`): a share of the sun moved into the sky fill while the sun keys the
# scene, so a shadow keeps about 0.3 of the sunlit light instead of 0.21, where a sunlit boreal
# heath photographed from the air keeps about 0.3. Both terms scale with the transmitted sun, so
# night and twilight are untouched. Each kind of surface gets back exactly what its sun lost,
# so lit ground keeps its brightness and colour at noon (42 degrees):
# - environment-lit materials (plants, trees, impostors, buildings) had ambient 0.28 against a
#   flat-ground sun of 1.06 and get 0.42 against 0.92;
# - the ground shaders that emit their own ambient floor (terrain, grass, site ground, water)
#   already keep about half their light in shadow: a paired noon shot put their sun term at
#   GROUND_SUN_PER_AMBIENT of their ambient floor. A flat +64% there washed lit grass out by
#   30% (2026-12-15), so the floor gains only what the sun lost, (1 - scale) * that ratio.
const SHADOW_FILL_SUN_SCALE := 0.87
# Gain of the environment ambient at full key scale.
const SHADOW_FILL_AMBIENT := 0.49
# The ground shaders' noon sun term per unit of their ambient floor, measured from the lit
# open-grass change between the old balance and a +64% floor (+26% green, +33% red).
const GROUND_SUN_PER_AMBIENT := 0.83
# Gain of the ambient floor the ground shaders emit themselves: energy-preserving at noon.
const SHADOW_FILL_GROUND := (1.0 - SHADOW_FILL_SUN_SCALE) * GROUND_SUN_PER_AMBIENT
# 1 for the fill, 0 for the old balance: METRUM_SHADOW_FILL=0 for a paired look. Read once.
static var _shadow_fill := -1.0

# Palette stops keyed by true solar elevation in degrees. Anything outside the range clamps
# to the end stop; anything between blends linearly, so the curve is continuous everywhere.
const STOP_ELEVATION_DEG := [-16.0, -8.0, -4.0, -1.2, 0.0, 2.5, 6.0, 14.0, 26.0, 42.0]

# Sky display grade, in linear light before the tone curve.
const EXPOSURE := 18.0
const SATURATION := 1.25
const WARMTH := 0.055
static var air := SkyAtmosphere.new()

# What the ACES curve of default_environment.tres needs by day and by night, as (tone exposure, sky
# gain, ambient gain); the hours between blend over TONE_BLEND_DEG of sun elevation. ACES is
# brighter and steeper than the AgX curve the palette was tuned on. By day the ambient gain lifts
# the shade that ACES alone leaves as dark as it was, and the sky gain keeps the blue below the
# curve's shoulder. By night the three hold the street at the brightness AgX gave it.
static var tone_day := Vector3(1.15, 0.75, 1.6)
static var tone_night := Vector3(0.92, 0.95, 1.55)
const TONE_BLEND_DEG := Vector2(-2.0, 8.0)

# How far the ground albedo is pulled toward its own luminance. Night is desaturated, not just
# dark: the ambient tint is a multiplier, so on its own it leaves a vivid green ground reading
# as daylight with the brightness turned down.
const AMBIENT_DESATURATION := [0.65, 0.61, 0.50, 0.33, 0.21, 0.10, 0.02, 0.0, 0.0, 0.0]

# Disk brightness is independent of how much the sun lights the ground, so a setting sun can
# stay visible as a disk after it has stopped being a useful key light.
const SUN_DISK_INTENSITY := [0.0, 0.0, 0.0, 0.22, 0.55, 1.05, 1.25, 1.38, 1.44, 1.45]

# A low sun reads larger and hazier than an overhead one. One factor drives all three of the
# disk size, the halo width and the halo strength, which keeps the sunset tuned in one place.
const SUN_DISK_DEG_LOW := 1.05
const SUN_DISK_DEG_HIGH := 0.62
const SUN_HALO_DEG_LOW := 15.0
const SUN_HALO_DEG_HIGH := 7.5
const SUN_HALO_STRENGTH_LOW := 0.55
const SUN_HALO_STRENGTH_HIGH := 0.20
const LOW_SUN_FADE_END_DEG := 18.0

# How much of the key light's colour the depth fog scatters back toward the viewer. Uniform
# haze reads as a flat wall at the horizon; scattering makes the air bright toward the sun and
# cool away from it, which is most of what makes a low sun read as golden rather than as smog.
const FOG_SUN_SCATTER_LOW := 0.55
const FOG_SUN_SCATTER_HIGH := 0.06

## One sampled lighting state.
##
## Reused across frames: [method DayCycle.sample_into] writes every field in place, so the
## per-frame path allocates nothing.
class Sample:
	extends RefCounted

	## Day fraction this sample was taken at, in `0.0..1.0`.
	var day_fraction := 0.0
	## True solar elevation in degrees. Negative when the sun is below the horizon.
	var sun_elevation_deg := 0.0
	## Solar azimuth in degrees, measured from north and increasing eastward.
	var sun_azimuth_deg := 180.0
	## Unit vector pointing from the world toward the sun, whether or not it is up.
	var sun_direction := Vector3.UP
	## World-to-celestial rotation for the night sky; see [method DayCycle.celestial_basis].
	var celestial_basis := Basis.IDENTITY
	## Unit vector pointing toward whichever body is the current key light.
	var key_direction := Vector3.UP
	## Key light tint.
	var key_color := Color.WHITE
	## Key light energy. Zero through the dead band between sunset and moonrise.
	var key_energy := 0.0
	## Key light indirect energy.
	var key_indirect_energy := 0.0
	## True while the moon rather than the sun is the key light.
	var is_moonlit := false
	## Sky dome colour straight up.
	var sky_zenith := Color.WHITE
	## Sky dome colour at the horizon. Also the base for the nadir band.
	var sky_horizon := Color.WHITE
	## RGB exposure and twilight fill shared with the visible sky.
	var haze := 0.0
	var afterglow := 0.0
	var sky_gain := Vector3.ONE
	var twilight := Vector3.ZERO
	## Share of the visible sky the radiance cubemap keeps for reflections.
	var sky_radiance_scale := 1.0
	## How far the low sun dims `sky_gain`, 0 to 1.
	var golden := 0.0
	## Unlit side of the cloud layer.
	var cloud_shadow := Color.WHITE
	## Lit side of the cloud layer.
	var cloud_light := Color.WHITE
	## Environment ambient colour.
	var ambient_color := Color.WHITE
	## Environment ambient energy.
	var ambient_energy := 0.0
	## Multiplier for shaders that bake their own ambient floor rather than reading the
	## environment. White at noon, dim blue at midnight.
	var ambient_light_scale := Color.WHITE
	var tonemap_exposure := 1.0
	## The ambient floor for growing ground, meadow grass and forest floor: it follows the
	## environment ambient the plants and trees take, and equals ambient_light_scale at the
	## reference noon balance (RENDER-88).
	var floor_ambient_light := Color.WHITE
	## How far the ground albedo is pulled toward luminance. Zero by day.
	var ambient_desaturation := 0.0
	## Depth-fog colour, which is what carries aerial perspective.
	var fog_color := Color.WHITE
	## How strongly the depth fog scatters the key light's colour toward the viewer.
	var fog_sun_scatter := FOG_SUN_SCATTER_HIGH
	## Direction toward the sun disk drawn in the sky shader.
	var sun_disk_direction := Vector3.UP
	## Sun disk tint.
	var sun_disk_color := Color.WHITE
	## Sun disk brightness. Zero once the sun is well below the horizon.
	var sun_disk_intensity := 0.0
	## Sun disk angular diameter in degrees.
	var sun_disk_deg := SUN_DISK_DEG_HIGH
	## Sun halo angular radius in degrees.
	var sun_halo_deg := SUN_HALO_DEG_HIGH
	## Sun halo strength.
	var sun_halo_strength := SUN_HALO_STRENGTH_HIGH
	## Direction toward the moon disk drawn in the sky shader.
	var moon_disk_direction := Vector3.DOWN
	## Moon disk brightness, before its phase; the sky shader shades the unlit part.
	var moon_disk_intensity := 0.0
	## Moon elevation in degrees.
	var moon_elevation_deg := 0.0
	## Lit fraction of the moon's disk, 0 at new moon and 1 at full.
	var moon_illumination := 1.0

## Circular orbit relative to the northern solstice, in radians.
static func solar_longitude(day_of_year: int) -> float:
	return PI * 0.5 + TAU * (day_of_year - MIDSUMMER) / 365.0

## Declination of the sun in radians for a one-based day of year.
static func solar_declination(day_of_year: int = MIDSUMMER) -> float:
	return asin(sin(deg_to_rad(OBLIQUITY_DEG)) * sin(solar_longitude(day_of_year)))

## Returns the solar elevation and azimuth in degrees for a day fraction.
##
## `x` is elevation above the horizon, `y` is azimuth measured from north and increasing
## eastward, so the sun runs east at dawn, south at noon and west at dusk.
static func solar_position_deg(day_fraction: float, day_of_year: int = MIDSUMMER) -> Vector2:
	var hour_angle := deg_to_rad(
		(fposmod(day_fraction, 1.0) * 24.0 - 12.0) * HOUR_ANGLE_PER_HOUR_DEG
	)
	var latitude := deg_to_rad(LATITUDE_DEG)
	var declination := solar_declination(day_of_year)
	var sin_elevation := (
		sin(latitude) * sin(declination)
		+ cos(latitude) * cos(declination) * cos(hour_angle)
	)
	var elevation := asin(clampf(sin_elevation, -1.0, 1.0))
	var azimuth := atan2(
		-cos(declination) * sin(hour_angle),
		cos(latitude) * sin(declination) - sin(latitude) * cos(declination) * cos(hour_angle)
	)
	# atan2 returns (-180, 180]; the documented convention is a compass bearing, so due south
	# reads as 180 rather than as -180 and the afternoon reads as 180..360 rather than negative.
	return Vector2(rad_to_deg(elevation), fposmod(rad_to_deg(azimuth), 360.0))

## Rotation from world directions to the celestial frame the night sky is drawn in: z is the
## celestial pole, north at [constant LATITUDE_DEG] above the horizon, and x is right ascension
## zero, where the sun stands. The frame turns once per day about the pole with the sun's hour
## angle, so the stars rise and set with it and hold still while the clock is paused.
##
## Its columns are the rows of the rotation: the shader dots a world direction with each.
static func celestial_basis(day_fraction: float) -> Basis:
	var hour_angle := deg_to_rad(
		(fposmod(day_fraction, 1.0) * 24.0 - 12.0) * HOUR_ANGLE_PER_HOUR_DEG
	)
	var latitude := deg_to_rad(LATITUDE_DEG)
	var east := Vector3(1.0, 0.0, 0.0)
	var pole := Vector3(0.0, sin(latitude), -cos(latitude))
	# Where the celestial equator crosses the meridian, due south.
	var equator := Vector3(0.0, cos(latitude), sin(latitude))
	return Basis(
		cos(hour_angle) * equator - sin(hour_angle) * east,
		sin(hour_angle) * equator + cos(hour_angle) * east,
		pole
	)

## Direction toward the moon in the celestial frame of [method celestial_basis] for a time in
## days since the city's first midnight. The moon leads the sun along the ecliptic by its
## elongation, which grows through one full turn per [constant SYNODIC_MONTH_DAYS]; the sun
## has right ascension zero in this rotating frame.
static func moon_celestial_direction(days: float, day_of_year: int = MIDSUMMER) -> Vector3:
	var obliquity := deg_to_rad(OBLIQUITY_DEG)
	var sun_longitude := solar_longitude(day_of_year)
	var sun_ascension := atan2(cos(obliquity) * sin(sun_longitude), cos(sun_longitude))
	var age := fposmod(days + MOON_AGE_AT_DAY_ZERO, SYNODIC_MONTH_DAYS) / SYNODIC_MONTH_DAYS
	var longitude := sun_longitude + TAU * age
	var ecliptic := Vector3(
		cos(longitude), cos(obliquity) * sin(longitude), sin(obliquity) * sin(longitude)
	)
	return ecliptic.rotated(Vector3(0.0, 0.0, 1.0), -sun_ascension)

## Converts an elevation/azimuth pair in degrees to a world direction.
##
## North is -Z and east is +X, matching the hillshade convention already used by the terrain
## and site-ground shaders.
static func direction_from_position(elevation_deg: float, azimuth_deg: float) -> Vector3:
	var elevation := deg_to_rad(elevation_deg)
	var azimuth := deg_to_rad(azimuth_deg)
	var horizontal := cos(elevation)
	return Vector3(
		sin(azimuth) * horizontal,
		sin(elevation),
		-cos(azimuth) * horizontal
	).normalized()

## Returns a fresh reusable sample. Callers keep one and pass it to [method sample_into].
static func create_sample() -> Sample:
	return Sample.new()

## Writes the lighting state for `day_fraction` of day number `day` into `out`.
##
## Pure and allocation-free: the same day and fraction always produce the same values, and
## nothing outside `out` is touched. Only the moon reads the day number.
static func sample_into(day_fraction: float, out: Sample, day: int = 0,
		day_of_year: int = MIDSUMMER, aerosol := 0.0) -> void:
	var fraction := fposmod(day_fraction, 1.0)
	var position := solar_position_deg(fraction, day_of_year)
	var elevation: float = position.x
	var azimuth: float = position.y
	var at := _locate(elevation)

	out.day_fraction = fraction
	out.sun_elevation_deg = elevation
	out.sun_azimuth_deg = azimuth
	out.sun_direction = direction_from_position(elevation, azimuth)
	out.celestial_basis = celestial_basis(fraction)

	# Exposure rises as the solar path through dense air lengthens. A blue
	# diffuse floor carries civil twilight when direct scattering dies out.
	var civil := smoothstep(-13.0, -5.0, elevation) * (1.0 - smoothstep(-4.0, 4.0, elevation))
	# Extra slant optical depth above the atlas baseline. Cap the air mass
	# near the tangent and let the elevated ice stay lit after ground sunset.
	out.afterglow = smoothstep(-3.5, 0.5, elevation) * (1.0 - smoothstep(2.0, 7.0, elevation))
	var low := smoothstep(-3.5, 0.0, elevation) * (1.0 - smoothstep(7.0, 15.0, elevation))
	var depth := 0.036 * aerosol * low / maxf(out.sun_direction.y, 0.035)
	out.haze = 1.0 - exp(-depth)
	var exposure := EXPOSURE * (1.0 + 0.7 * (1.0 - smoothstep(-5.0, 16.0, elevation)))
	# Keep contrast through the long shoulder between gold and midday.
	var shoulder := smoothstep(13.0, 20.0, elevation) * (1.0 - smoothstep(20.0, 32.0, elevation))
	exposure *= 1.0 - 0.26 * shoulder
	var tone := tone_night.lerp(tone_day, smoothstep(TONE_BLEND_DEG.x, TONE_BLEND_DEG.y, elevation))
	out.tonemap_exposure = tone.x
	exposure *= tone.y
	# Ease off the AgX blue compensation at grazing angles. The solar
	# meridian stays warm without tinting the opposite sky orange.
	var golden := smoothstep(0.0, 9.0, elevation) * (1.0 - smoothstep(12.0, 26.0, elevation))
	out.golden = golden
	out.sky_gain = Vector3(0.74 + 0.26 * civil, 1.02 + 0.18 * civil, 2.15).lerp(Vector3(0.39, 0.39, 0.48), golden) * exposure
	out.twilight = Vector3(0.002, 0.004, 0.010) + Vector3(0.21, 0.38, 0.77) * civil
	var fill_color := Color(out.twilight.x, out.twilight.y, out.twilight.z)
	var horizon := air.horizon(elevation)
	var gain := Color(out.sky_gain.x, out.sky_gain.y, out.sky_gain.z)
	out.sky_zenith = (air.zenith(elevation) * gain + fill_color * 0.45).linear_to_srgb()
	# Compress the forward peak for the omnidirectional haze and water tint.
	var band := horizon * gain
	var horizon_light := band / (Color.WHITE + band * 0.4) + fill_color
	# This one colour stands for every bearing in the fog, the cloud haze and the water, so at
	# sunset it stays near the mean of the ring rather than taking the solar side's copper.
	horizon_light = horizon_light.lerp(Color(1.05, 0.19, 0.08).lerp(Color(0.62, 0.31, 0.21), out.afterglow),
		out.haze * (1.0 - 0.35 * out.afterglow))
	out.sky_horizon = horizon_light.linear_to_srgb()
	out.sky_radiance_scale = 0.34
	out.fog_color = (horizon_light * 0.52).linear_to_srgb()
	var diffuse := air.ambient(elevation)
	var bounce := Color(0.009, 0.013, 0.023) + fill_color * 0.165
	var diffuse_fill := diffuse * Color(10.5, 7.1, 3.1) + bounce
	# Diffuse return from the low, warm sky reaches the shaded forest too.
	var rake := smoothstep(0.0, 6.0, elevation) * (1.0 - smoothstep(10.0, 18.0, elevation))
	var ambient := diffuse_fill + Color(0.104, 0.073, 0.034) * rake
	ambient += Color(0.058, 0.042, 0.037) * out.afterglow
	out.ambient_color = (ambient / 0.44).linear_to_srgb()
	out.ambient_energy = 0.44
	out.ambient_light_scale = Color(ambient.r / 0.112, ambient.g / 0.151, ambient.b / 0.151)
	out.ambient_desaturation = _float_at(AMBIENT_DESATURATION, at)
	var direct := air.direct(elevation) * Color(1.0, 1.0 - WARMTH, 1.0 - 2.0 * WARMTH)
	# At sunset part of the light on the ground arrives scattered around the sun rather than along
	# the beam, so the haze takes less of it and it is amber where the beam alone is pure red.
	var beam_depth := depth * (1.0 - 0.7 * out.afterglow)
	var beam := direct * Color(exp(-0.4 * beam_depth), exp(-beam_depth), exp(-1.6 * beam_depth))
	direct *= Color(exp(-0.4 * depth), exp(-depth), exp(-1.6 * depth))
	var tint := (beam / maxf(beam.r, 0.001)).lerp(Color(1.0, 0.42, 0.14), 0.6 * out.afterglow).linear_to_srgb()

	# Linear hemispheric fill and the exposed sunlit limit, shared with the sky cubemap.
	var sky_fill := diffuse_fill * 6.0 + fill_color * 0.18
	sky_fill = sky_fill.lerp(Color(0.20, 0.16, 0.21), out.haze * out.afterglow)
	out.cloud_shadow = sky_fill.linear_to_srgb()
	# The cloud base sees a shorter path than the surface.
	var underside := Color(0.55, 0.17, 0.075) * out.afterglow * out.haze
	out.cloud_light = (sky_fill + direct * 3.2 + underside).linear_to_srgb()

	out.sky_zenith.a = 1.0
	out.sky_horizon.a = 1.0
	out.fog_color.a = 1.0
	out.ambient_color.a = 1.0
	out.cloud_shadow.a = 1.0
	out.cloud_light.a = 1.0
	tint.a = 1.0

	var low_sun := 1.0 - smoothstep(0.0, LOW_SUN_FADE_END_DEG, elevation)
	out.sun_disk_direction = out.sun_direction
	out.sun_disk_color = tint.lerp(Color(1.0, 0.62, 0.25), out.afterglow)
	out.sun_disk_intensity = _float_at(SUN_DISK_INTENSITY, at) * (1.0 + 8.0 * low)
	out.fog_sun_scatter = lerpf(FOG_SUN_SCATTER_HIGH, FOG_SUN_SCATTER_LOW, low_sun)
	out.sun_disk_deg = lerpf(SUN_DISK_DEG_HIGH, SUN_DISK_DEG_LOW, low_sun)
	out.sun_halo_deg = lerpf(SUN_HALO_DEG_HIGH, SUN_HALO_DEG_LOW, low_sun)
	out.sun_halo_strength = lerpf(SUN_HALO_STRENGTH_HIGH, SUN_HALO_STRENGTH_LOW, low_sun)

	# The moon lights the ground only once the sun has stopped contributing, so the key light
	# is swapped while both bodies give nothing and the swap cannot be seen. Its disk stays in a
	# daylit sky, paler.
	var celestial := out.celestial_basis
	out.moon_disk_direction = celestial * moon_celestial_direction(float(day) + fraction, day_of_year)
	out.moon_elevation_deg = rad_to_deg(asin(clampf(out.moon_disk_direction.y, -1.0, 1.0)))
	out.moon_illumination = 0.5 * (1.0 - out.moon_disk_direction.dot(out.sun_direction))
	var night_gate := smoothstep(-1.0, -7.0, elevation)
	# Diffuse civil twilight overwhelms lunar shadows. Leave the disk visible,
	# but keep the directional light and its cascades off until blue hour ends.
	var moon_gate := (
		smoothstep(-4.0, -7.0, elevation) * smoothstep(0.0, 4.0, out.moon_elevation_deg)
		* pow(out.moon_illumination, MOON_PHASE_EXPONENT)
	)
	out.moon_disk_intensity = MOON_DISK_INTENSITY * lerpf(MOON_DISK_DAY_SCALE, 1.0, night_gate)

	var key_scale := smoothstep(0.0, 2.5, elevation) * beam.r / 0.95
	var sun_energy := key_scale * SUN_ENERGY_PEAK * (1.0 + 0.45 * rake + 0.6 * out.afterglow + 0.5 * (1.0 - smoothstep(0.5, 3.5, elevation)))
	var fill := key_scale * shadow_fill()
	# RENDER-88. Distant forest uses the same relative fill as the plants
	# it replaces, normalized to the open ground balance at full daylight.
	var floor_gain := (1.0 + SHADOW_FILL_AMBIENT * fill) * (
		(1.0 + SHADOW_FILL_GROUND * shadow_fill()) / (1.0 + SHADOW_FILL_AMBIENT * shadow_fill())
	)
	out.ambient_energy *= tone.z
	out.ambient_light_scale *= tone.z
	out.floor_ambient_light = out.ambient_light_scale * floor_gain
	out.floor_ambient_light.a = 1.0
	if sun_energy > 0.0:
		out.is_moonlit = false
		out.key_direction = out.sun_direction
		out.key_color = tint
		out.key_energy = sun_energy * lerpf(1.0, SHADOW_FILL_SUN_SCALE, fill)
		out.ambient_energy *= 1.0 + SHADOW_FILL_AMBIENT * fill
		var ground_gain := 1.0 + SHADOW_FILL_GROUND * fill
		out.ambient_light_scale.r *= ground_gain
		out.ambient_light_scale.g *= ground_gain
		out.ambient_light_scale.b *= ground_gain
		out.key_indirect_energy = (
			key_scale * SUN_INDIRECT_ENERGY_PEAK
		)
	else:
		out.is_moonlit = true
		out.key_direction = out.moon_disk_direction
		out.key_color = MOON_COLOR
		out.key_energy = MOON_ENERGY * moon_gate
		out.key_indirect_energy = MOON_INDIRECT_ENERGY * moon_gate

## Returns 1 when the shadow fill applies and 0 for the old sun and sky balance, which
## METRUM_SHADOW_FILL=0 asks for, for a paired look at the same scene. Read once.
static func shadow_fill() -> float:
	if _shadow_fill < 0.0:
		_shadow_fill = 0.0 if OS.get_environment("METRUM_SHADOW_FILL").strip_edges() == "0" else 1.0
	return _shadow_fill

## Returns the day fraction a pinned clock override requests, or `-1.0` when none is set.
##
## `METRUM_TIME_OF_DAY` accepts an hour of day such as `20.5`. It exists so screenshots and
## GPU probe trials can hold one lighting state instead of drifting through the cycle.
static func pinned_day_fraction() -> float:
	var requested := OS.get_environment("METRUM_TIME_OF_DAY").strip_edges()
	if requested.is_empty() or not requested.is_valid_float():
		return -1.0
	return fposmod(requested.to_float() / 24.0, 1.0)

# Returns the lower stop index in `x` and the blend weight toward the next stop in `y`.
static func _locate(elevation_deg: float) -> Vector2:
	var last := STOP_ELEVATION_DEG.size() - 1
	if elevation_deg <= float(STOP_ELEVATION_DEG[0]):
		return Vector2(0.0, 0.0)
	if elevation_deg >= float(STOP_ELEVATION_DEG[last]):
		return Vector2(float(last), 0.0)
	for index in range(last):
		var upper := float(STOP_ELEVATION_DEG[index + 1])
		if elevation_deg < upper:
			var lower := float(STOP_ELEVATION_DEG[index])
			return Vector2(float(index), (elevation_deg - lower) / (upper - lower))
	return Vector2(float(last), 0.0)

static func _color_at(stops: Array, at: Vector2) -> Color:
	var index := int(at.x)
	if at.y <= 0.0:
		return stops[index]
	return (stops[index] as Color).lerp(stops[index + 1], at.y)

static func _float_at(stops: Array, at: Vector2) -> float:
	var index := int(at.x)
	if at.y <= 0.0:
		return float(stops[index])
	return lerpf(float(stops[index]), float(stops[index + 1]), at.y)
