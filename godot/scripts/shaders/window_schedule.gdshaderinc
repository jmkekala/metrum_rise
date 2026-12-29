#ifndef WINDOW_SCHEDULE_INCLUDED
#define WINDOW_SCHEDULE_INCLUDED

// Fixed per-building parameters: sun threshold, bedtime (22..26.5) or closing hour (18..19), wake
// or opening hour, profile: 0 dark, 1 a home that sleeps, 2 a home awake all night, 3 a business,
// 4 a workplace that closes; a quarter more is a home for one household, whose lamps are switched
// off at once instead of fading. The hour in y is from noon to 30, the one in z before noon.
// Shift the day boundary to noon so sleeping crosses midnight without discontinuity.
float window_activity(vec4 schedule, float hour, float sun_elevation) {
	float daylight = 1.0 - smoothstep(schedule.x - 0.35, schedule.x + 0.35, sun_elevation);
	float phase = mod(hour + 12.0, 24.0);
	float fade = fract(schedule.w) > 0.1 ? 0.005 : 0.1;
	float asleep = smoothstep(schedule.y - 12.0, schedule.y - 12.0 + fade, phase)
		* (1.0 - smoothstep(schedule.z + 12.0, schedule.z + 12.0 + fade, phase));
	float awake = schedule.w > 1.5 && schedule.w < 3.5 ? 1.0 : 1.0 - asleep;
	return schedule.w < 0.5 ? 0.0 : daylight * awake;
}

#endif
