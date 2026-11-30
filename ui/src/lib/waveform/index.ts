/**
 * The waveform (P3-03), for the Boundaries page and the player.
 *
 * ```svelte
 * <Waveform
 *   durationMs={sermon.durationMs}
 *   loadPeaks={corePeaks(sermon.id)}
 *   bind:startMs
 *   bind:endMs
 *   positionMs={player.positionMs}
 *   sections={parts}
 *   onseek={(ms) => player.seek(ms)}
 *   onboundschange={(bounds, how) => save(bounds)}
 * />
 * ```
 */
import { commands } from '../bindings';
import type { PeakLoader } from './peaks';

export { default as Waveform } from './Waveform.svelte';
export { clampBound, clampBounds, MIN_LENGTH_MS } from './bounds';
export type { Bounds, BoundsChange, Edge } from './bounds';
export { dragging } from './drag.svelte';
export { keyAction, type KeyAction, type Target } from './keys';
export type { PeakLoader, PeakSlice } from './peaks';
export { KIND_NAMES, type Section, type SectionKind } from './sections';
export { clock, spoken } from './time';
export type { View } from './view';

/** Peaks for sermon `project` from the core. The interface never sees the file. */
export function corePeaks(project: string): PeakLoader {
	return async (binMs, fromMs, toMs) => {
		const whole = (ms: number) => Math.max(0, Math.min(0xffff_ffff, Math.round(ms)));
		const answer = await commands.peaksGet(project, binMs, whole(fromMs), whole(toMs));
		if (answer.status === 'error')
			throw new Error(
				answer.error.kind === 'unavailable'
					? answer.error.message
					: 'This library is open in another Sermon Studio window.'
			);
		return answer.data;
	};
}
