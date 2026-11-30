/**
 * The waveform's keys, as 1.1.1 has them (`ui/waveform.py`).
 *
 * On a handle (the start or the end, 1.1.1's `TrimHandle`):
 * - Left or Down: 1 second earlier; Right or Up: 1 second later.
 *   Shift moves 10 seconds and Alt a tenth (Alt wins when both are held).
 * - Home: the start of the recording; End: its end.
 * - Page Up: 10 seconds later; Page Down: 10 seconds earlier (the slider's
 *   page step).
 *
 * On the waveform itself, which moves the playhead:
 * - the same arrows, Shift and Alt, Home and End, as a seek;
 * - Page Up and Page Down show an earlier or later stretch.
 *
 * On both, as 1.1.1 passes them from a handle to the waveform:
 * - I puts the start at the playhead, O puts the end there;
 * - plus (or =) zooms in, minus zooms out.
 *
 * With Ctrl held nothing is taken, so the player's Ctrl+Space and
 * Ctrl+Left and Right keep working.
 *
 * Every move is clamped (`bounds.ts`), so the start never passes the end.
 */
import { clampBound, type Bounds, type Edge } from './bounds';

/** What the keys move: a handle, or the playhead. */
export type Target = Edge | 'playhead';

export interface KeyInput {
	key: string;
	shiftKey?: boolean;
	altKey?: boolean;
	ctrlKey?: boolean;
	metaKey?: boolean;
}

export interface KeyState extends Bounds {
	positionMs: number;
	durationMs: number;
	/** The shortest a section may be. */
	minLengthMs: number;
}

export type KeyAction =
	| { kind: 'bound'; edge: Edge; ms: number }
	| { kind: 'seek'; ms: number }
	| { kind: 'zoom'; factor: 2 | 0.5 }
	| { kind: 'pan'; direction: -1 | 1 };

/** One second, ten with Shift, a tenth with Alt. */
export function step(input: KeyInput): number {
	if (input.altKey) return 100;
	if (input.shiftKey) return 10_000;
	return 1000;
}

const PAGE = 10_000;

function move(target: Target, ms: number, s: KeyState): KeyAction {
	if (target === 'playhead') {
		return { kind: 'seek', ms: Math.round(Math.max(0, Math.min(ms, s.durationMs))) };
	}
	return {
		kind: 'bound',
		edge: target,
		ms: clampBound(target, ms, s, s.durationMs, s.minLengthMs)
	};
}

/**
 * What a key does on `target`, or `null` when the waveform does not take it
 * (the caller then leaves the event alone).
 */
export function keyAction(target: Target, input: KeyInput, s: KeyState): KeyAction | null {
	if (input.ctrlKey || input.metaKey) return null;
	const current =
		target === 'start' ? s.startMs : target === 'end' ? s.endMs : Math.max(0, s.positionMs);
	switch (input.key) {
		case 'ArrowLeft':
		case 'ArrowDown':
			return move(target, current - step(input), s);
		case 'ArrowRight':
		case 'ArrowUp':
			return move(target, current + step(input), s);
		case 'Home':
			return move(target, 0, s);
		case 'End':
			return move(target, s.durationMs, s);
		case 'PageUp':
			return target === 'playhead'
				? { kind: 'pan', direction: -1 }
				: move(target, current + PAGE, s);
		case 'PageDown':
			return target === 'playhead'
				? { kind: 'pan', direction: 1 }
				: move(target, current - PAGE, s);
		case 'i':
		case 'I':
			return move('start', s.positionMs, s);
		case 'o':
		case 'O':
			return move('end', s.positionMs, s);
		case '+':
		case '=':
			return { kind: 'zoom', factor: 2 };
		case '-':
			return { kind: 'zoom', factor: 0.5 };
		default:
			return null;
	}
}
