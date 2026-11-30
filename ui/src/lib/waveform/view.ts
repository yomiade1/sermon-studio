/**
 * The stretch of the service the waveform shows, and the peak level drawn
 * for it. The moves are 1.1.1's (`ui/waveform.py`): zoom about the playhead
 * when it is in view, pan by half a screen, the whole service, and the
 * sermon with a tenth (at least a second) either side.
 */
import type { Bounds } from './bounds';

export interface View {
	startMs: number;
	endMs: number;
}

/** The narrowest view: one second, as in 1.1.1. */
export const MIN_SPAN_MS = 1000;

/** Bin lengths the core may hold, finest first. */
export const LEVELS_MS = [10, 100, 1000, 10_000] as const;

/** A view of at least a second, inside the recording. */
export function setView(startMs: number, endMs: number, durationMs: number): View {
	const duration = Math.max(0, durationMs);
	const span = Math.min(duration, Math.max(Math.min(MIN_SPAN_MS, duration), endMs - startMs));
	const start = Math.max(0, Math.min(startMs, duration - span));
	return { startMs: start, endMs: start + span };
}

export function whole(durationMs: number): View {
	return setView(0, durationMs, durationMs);
}

/** Zoom in (`factor` 2) or out (0.5) about the playhead, or the middle when it is out of view. */
export function zoom(view: View, factor: number, positionMs: number, durationMs: number): View {
	const centre =
		positionMs >= view.startMs && positionMs <= view.endMs
			? positionMs
			: (view.startMs + view.endMs) / 2;
	const span = (view.endMs - view.startMs) / factor;
	return setView(centre - span / 2, centre + span / 2, durationMs);
}

/** Half a screen earlier (-1) or later (1). */
export function pan(view: View, direction: number, durationMs: number): View {
	const shift = (direction * (view.endMs - view.startMs)) / 2;
	return setView(view.startMs + shift, view.endMs + shift, durationMs);
}

/** The sermon, with a tenth of its length (at least a second) either side. */
export function showBounds(bounds: Bounds, durationMs: number): View {
	const padding = Math.max(1000, (bounds.endMs - bounds.startMs) * 0.1);
	return setView(bounds.startMs - padding, bounds.endMs + padding, durationMs);
}

/** The same view, moved so `ms` is in the middle when it was out of view. */
export function reveal(view: View, ms: number, durationMs: number): View {
	if (ms >= view.startMs && ms <= view.endMs) return view;
	const span = view.endMs - view.startMs;
	return setView(ms - span / 2, ms + span / 2, durationMs);
}

/**
 * The level to draw: the coarsest whose bins are no longer than one bar,
 * so each bar is the loudest of one or more whole bins; the finest when even
 * that is too coarse.
 */
export function levelFor(view: View, bars: number): number {
	const perBar = (view.endMs - view.startMs) / Math.max(1, bars);
	let chosen: number = LEVELS_MS[0];
	for (const level of LEVELS_MS) if (level <= perBar) chosen = level;
	return chosen;
}

export function timeToX(ms: number, view: View, width: number): number {
	return ((ms - view.startMs) / Math.max(1, view.endMs - view.startMs)) * width;
}

export function xToTime(x: number, view: View, width: number): number {
	const ratio = Math.max(0, Math.min(1, x / Math.max(1, width)));
	return view.startMs + ratio * (view.endMs - view.startMs);
}
