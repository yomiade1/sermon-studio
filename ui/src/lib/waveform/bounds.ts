/**
 * A section's start and end, in milliseconds from the start of the
 * recording, and the clamp every move goes through: the start never passes
 * the end, both stay inside the recording, and a section is never shorter
 * than `minLengthMs`.
 */

export type Edge = 'start' | 'end';

export interface Bounds {
	startMs: number;
	endMs: number;
}

/** How a change was made: a key, a handle drag, or a Shift-drag range. */
export type BoundsChange = 'key' | 'drag' | 'range';

/** The shortest section, unless the page asks for another. */
export const MIN_LENGTH_MS = 1000;

/**
 * Where `edge` may go when asked for `ms`, with the other edge where it is.
 * Whole milliseconds.
 */
export function clampBound(
	edge: Edge,
	ms: number,
	bounds: Bounds,
	durationMs: number,
	minLengthMs = MIN_LENGTH_MS
): number {
	const duration = Math.max(0, durationMs);
	const gap = Math.min(Math.max(0, minLengthMs), duration);
	const value = Number.isFinite(ms) ? ms : edge === 'start' ? bounds.startMs : bounds.endMs;
	const [lo, hi] =
		edge === 'start'
			? [0, Math.max(0, Math.min(bounds.endMs, duration) - gap)]
			: [Math.min(duration, Math.max(0, bounds.startMs) + gap), duration];
	return Math.round(Math.max(lo, Math.min(value, hi)));
}

/** Both edges made safe: inside the recording, in order, at least `minLengthMs` apart. */
export function clampBounds(
	bounds: Bounds,
	durationMs: number,
	minLengthMs = MIN_LENGTH_MS
): Bounds {
	const duration = Math.max(0, durationMs);
	const gap = Math.min(Math.max(0, minLengthMs), duration);
	const startMs = Math.round(Math.max(0, Math.min(bounds.startMs, duration - gap)));
	const endMs = Math.round(Math.max(startMs + gap, Math.min(bounds.endMs, duration)));
	return { startMs, endMs };
}
