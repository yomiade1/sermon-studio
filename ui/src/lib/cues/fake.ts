/**
 * An in-memory core for Lines and timings: it answers `cues_view`,
 * `cues_act`, `cues_tidy`, `cues_suggest` and `cues_suggest_stop` as
 * `src-tauri/src/cues.rs` does, for the unit tests, the gallery and the
 * mock core of browser tests. It is never part of the app's own path to
 * the core.
 *
 * It works on a host's lines: its own short made-up sermon, or the
 * Transcript mock's (`transcript/mock.ts`), so the page shows each change.
 * Like the core, it keeps 1.1.1's rules for times, splits only between
 * words, removes lines so Undo brings them back, and records each change as
 * one undo step on the host's history. Wording suggestions are off unless
 * `control.wording` says otherwise, and a suggestion changes no words.
 */
import type {
	CuesOutcome_Serialize as CuesOutcome,
	CuesView,
	History_Serialize as History,
	LibraryError,
	LineAction,
	StepKind,
	WordingState
} from '../bindings';
import type { CuesCommands } from './cues.svelte';
import { timeText } from './times';

/** What the fake needs of a line. */
export interface HostLine {
	id: number;
	start: number;
	end: number;
	text: string;
}

/** Where the lines live, and their undo history. */
export interface CuesHost<L extends HostLine> {
	/** The lines in order, changed in place. */
	lines: L[];
	/** A new line, made from `from` where it is a part of it. */
	make: (id: number, start: number, end: number, text: string, from: L | null) => L;
	clone: (line: L) => L;
	/** One undo step: `restore(false)` undoes it, `restore(true)` makes it again. */
	record: (kind: StepKind, restore: (redo: boolean) => void) => void;
	history: () => History;
	/** The lines changed shape: index them again. */
	changed: () => void;
}

export interface CuesFakeControl {
	/** `off` (the default), `missing` (on, but not included) or `ready`. */
	wording: 'off' | 'missing' | 'ready';
	/** The words a suggestion gives; `null` makes it fail. */
	suggestion: string | null;
	/** Milliseconds a suggestion takes. */
	suggestDelay: number;
	/** Lines a suggestion was made for, by id. */
	suggested: number[];
	/** The Readable paragraphs were shaped by hand in 1.1.1. */
	handShaped: boolean;
	/** Every action, in the order it arrived. */
	actions: LineAction[];
	/** Milliseconds every answer waits. */
	delay: number;
}

export const TURNED_OFF = 'Suggest tidier wording is turned off. It is an optional test feature.';
export const NOT_INCLUDED =
	'Suggest tidier wording is not included in this version of Sermon Studio. Nothing is downloaded.';

type Answer<T> = { status: 'ok'; data: T } | { status: 'error'; error: LibraryError };

class Refused extends Error {}

/** A short made-up sermon of its own, for unit tests and the gallery. */
export function sampleHost(): CuesHost<HostLine> {
	const lines: HostLine[] = [
		{ id: 1, start: 0, end: 4_000, text: 'We read Ruth chapter one together.' },
		{ id: 2, start: 4_000, end: 8_000, text: 'Where you go, I will go.' },
		{ id: 3, start: 8_000, end: 12_000, text: 'Faithfulness shows up day after day.' },
		{ id: 4, start: 12_000, end: 16_000, text: 'So we gonna keep showing up.' }
	];
	const steps: { kind: StepKind; restore: (redo: boolean) => void; undone: boolean }[] = [];
	return {
		lines,
		make: (id, start, end, text) => ({ id, start, end, text }),
		clone: (l) => ({ ...l }),
		record: (kind, restore) => {
			for (let i = steps.length - 1; i >= 0; i--) if (steps[i].undone) steps.splice(i, 1);
			steps.push({ kind, restore, undone: false });
		},
		history: () => ({
			undo: steps.findLast((s) => !s.undone)?.kind ?? null,
			redo: steps.find((s) => s.undone)?.kind ?? null
		}),
		changed: () => {}
	};
}

export function fakeCues<L extends HostLine>(host: CuesHost<L>, options: { length?: number } = {}) {
	const length = options.length ?? Math.max(20_000, (host.lines.at(-1)?.end ?? 0) + 4_000);
	let nextId = Math.max(0, ...host.lines.map((l) => l.id)) + 1;
	let stopped = false;
	const control: CuesFakeControl = {
		wording: 'off',
		suggestion: 'So we are going to keep showing up.',
		suggestDelay: 0,
		suggested: [],
		handShaped: true,
		actions: [],
		delay: 0
	};

	const refuse = (message: string): never => {
		throw new Refused(message);
	};

	function wording(): WordingState {
		if (control.wording === 'off') return { state: 'unavailable', message: TURNED_OFF };
		if (control.wording === 'missing') return { state: 'unavailable', message: NOT_INCLUDED };
		return { state: 'ready' };
	}

	function view(): CuesView {
		return { length, canTidy: control.handShaped, suggestionsUsed: 0, wording: wording() };
	}

	const indexOf = (id: number) => {
		const i = host.lines.findIndex((l) => l.id === id);
		if (i < 0) refuse('That line is not in this sermon. Open the sermon again and try again.');
		return i;
	};

	function checkTimes(start: number, end: number) {
		if (end <= start) refuse('The end time must come after the start time.');
		if (start < 0 || end > length)
			refuse(
				`Each line must start and end inside the sermon, between 0:00 and ${timeText(length)}.`
			);
	}

	/** Changes the lines as `change` does, as one undo step. */
	function step(change: () => void) {
		const before = host.lines.map(host.clone);
		change();
		const after = host.lines.map(host.clone);
		host.changed();
		host.record('lines', (redo) => {
			host.lines.splice(0, host.lines.length, ...(redo ? after : before).map(host.clone));
			host.changed();
		});
	}

	function outcome(message: string, line: number | null): CuesOutcome {
		return { message, line, history: host.history(), view: view() };
	}

	function act(action: LineAction): CuesOutcome {
		const lines = host.lines;
		switch (action.kind) {
			case 'join': {
				const at = action.lines.map(indexOf).sort((a, b) => a - b);
				if (at.length < 2 || at.some((x, i) => i > 0 && x !== at[i - 1] + 1))
					refuse('Select two or more lines that are next to each other.');
				const first = lines[at[0]];
				step(() => {
					const parts = at.map((i) => lines[i]);
					const joined = host.make(
						first.id,
						Math.min(...parts.map((p) => p.start)),
						Math.max(...parts.map((p) => p.end)),
						parts.map((p) => p.text.trim()).join(' '),
						first
					);
					lines.splice(at[0], at.length, joined);
				});
				return outcome(`Joined ${at.length} lines.`, first.id);
			}
			case 'split': {
				const i = indexOf(action.line);
				const line = lines[i];
				const head = line.text.slice(0, action.at);
				const tail = line.text.slice(action.at);
				if (!head.trim() || !tail.trim() || (!/\s$/.test(head) && !/^\s/.test(tail)))
					refuse('Put the cursor between two words to split the line.');
				// The second part starts when its first word was said: here, in proportion.
				const share = head.trim().split(/\s+/).length / line.text.trim().split(/\s+/).length;
				const at = Math.round(line.start + (line.end - line.start) * share);
				const id = nextId++;
				step(() => {
					lines.splice(
						i,
						1,
						host.make(line.id, line.start, at, head.trim(), line),
						host.make(id, at, line.end, tail.trim(), line)
					);
				});
				return outcome('Split the line in two.', id);
			}
			case 'add': {
				if (!action.text.trim()) refuse('Type the words for the new line.');
				checkTimes(action.startMs, action.endMs);
				const id = nextId++;
				step(() => {
					const at = lines.findLastIndex((l) => l.start <= action.startMs) + 1;
					lines.splice(
						at,
						0,
						host.make(id, action.startMs, action.endMs, action.text.trim(), null)
					);
				});
				return outcome('Added a line.', id);
			}
			case 'remove': {
				const at = action.lines.map(indexOf);
				if (at.length >= lines.length)
					refuse('A sermon keeps at least one line. Change its words instead.');
				step(() => {
					for (const i of [...at].sort((a, b) => b - a)) lines.splice(i, 1);
				});
				const n = at.length;
				return outcome(
					`Removed ${n === 1 ? '1 line' : `${n} lines`}. Undo brings ${n === 1 ? 'it' : 'them'} back.`,
					null
				);
			}
			case 'retime': {
				const i = indexOf(action.line);
				checkTimes(action.startMs, action.endMs);
				const before = lines[i - 1];
				const after = lines[i + 1];
				if ((before && action.startMs < before.start) || (after && action.startMs > after.start))
					refuse('Keep the lines in order of their start times. Lines may overlap.');
				const line = lines[i];
				step(() => {
					lines[i] = host.make(line.id, action.startMs, action.endMs, line.text, line);
				});
				return outcome("Changed the line's times.", line.id);
			}
		}
	}

	function tidy(): CuesOutcome {
		if (!control.handShaped) return outcome('The paragraphs are already tidy.', null);
		control.handShaped = false;
		host.record('tidy', (redo) => {
			control.handShaped = !redo;
		});
		return outcome('Paragraphs tidied. The words did not change.', null);
	}

	async function suggest(line: number): Promise<CuesOutcome> {
		const state = wording();
		if (state.state === 'unavailable') refuse(state.message);
		const i = indexOf(line);
		if (!host.lines[i].text.trim())
			refuse('Choose a line with words, at most 1,800 characters long.');
		stopped = false;
		const until = Date.now() + control.suggestDelay;
		while (Date.now() < until) {
			if (stopped) refuse('Stopped. No suggestion was made.');
			await new Promise((r) => setTimeout(r, 20));
		}
		if (stopped) refuse('Stopped. No suggestion was made.');
		if (control.suggestion === null)
			refuse('The wording helper could not make a suggestion. The transcript is unchanged.');
		control.suggested.push(line);
		host.record('review', () => {});
		return outcome(
			'A wording suggestion was added to Passages to check. Listen to the line before you use it.',
			line
		);
	}

	async function answer<T>(run: () => T | Promise<T>): Promise<Answer<T>> {
		if (control.delay) await new Promise((r) => setTimeout(r, control.delay));
		try {
			return { status: 'ok', data: await run() };
		} catch (e) {
			if (e instanceof Refused)
				return { status: 'error', error: { kind: 'unavailable', message: e.message } };
			throw e;
		}
	}

	const commands: CuesCommands = {
		cuesView: () => answer(view),
		cuesAct: (_cut, action) =>
			answer(() => {
				control.actions.push(action);
				return act(action);
			}),
		cuesTidy: () => answer(tidy),
		cuesSuggest: (_cut, line) => answer(() => suggest(line)),
		cuesSuggestStop: () => {
			stopped = true;
			return Promise.resolve();
		}
	};

	/** For the mock core: answers `cues_*` commands by name. */
	async function byName(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const unwrap = async <T>(got: Promise<Answer<T>>) => {
			const r = await got;
			// The core rejects with the error itself, as Tauri sends it.
			// eslint-disable-next-line @typescript-eslint/only-throw-error
			if (r.status === 'error') throw r.error;
			return r.data;
		};
		const cut = args.cut as number;
		switch (cmd) {
			case 'cues_view':
				return unwrap(commands.cuesView(cut));
			case 'cues_act':
				return unwrap(commands.cuesAct(cut, args.action as LineAction));
			case 'cues_tidy':
				return unwrap(commands.cuesTidy(cut));
			case 'cues_suggest':
				return unwrap(commands.cuesSuggest(cut, args.line as number));
			case 'cues_suggest_stop':
				await commands.cuesSuggestStop();
				return null;
			default:
				throw new Error(`The mock core has no command ${cmd}`);
		}
	}

	return { control, commands, answer: byName };
}
