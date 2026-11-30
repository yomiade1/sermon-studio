/**
 * An in-memory core for Speakers: it answers `speakers_get`,
 * `speakers_change`, `speakers_undo`, `speakers_guess` and
 * `speakers_guess_stop` as `src-tauri/src/speakers.rs` does, over a short
 * synthetic service, for the unit tests, the gallery and the mock core of
 * browser tests. It is never part of the app's own path to the core.
 *
 * Like the core, a new speaker takes the first free `speaker_<n>`, a part
 * must end after it starts and inside the recording, a part that overlaps
 * another marks both as talking over, a guess replaces every speaker and
 * part, and Undo reverses the latest step.
 */
import type {
	PartView,
	SpeakerChange,
	SpeakerError,
	SpeakersOutcome,
	SpeakersView,
	SpeakerView
} from './types';

type Answer<T> = Promise<{ status: 'ok'; data: T } | { status: 'error'; error: SpeakerError }>;

/** The commands the panel uses; the fake and the app give the same. */
export interface SpeakersCommands {
	speakersGet: (id: string, cut: string) => Answer<SpeakersView>;
	speakersChange: (id: string, cut: string, change: SpeakerChange) => Answer<SpeakersOutcome>;
	speakersUndo: (id: string, cut: string) => Answer<SpeakersOutcome>;
	speakersGuess: (id: string, cut: string, count: number) => Answer<SpeakersOutcome>;
	speakersGuessStop: () => Promise<boolean>;
}

/** The service: 2 minutes, the sermon from 0:30 to 1:30. */
export const SAMPLE_DURATION_MS = 120_000;
const SERMON: [number, number] = [30_000, 90_000];

interface State {
	speakers: { key: string; name: string }[];
	parts: PartView[];
	preacher: string;
	guessed: boolean;
	nextId: number;
}

function initial(): State {
	const parts: PartView[] = [];
	const who = ['speaker_1', 'speaker_1', 'speaker_2', '', 'speaker_2', 'speaker_2'];
	for (let i = 0; i < 30; i++) {
		parts.push({
			id: i,
			startMs: i * 4_000,
			endMs: i * 4_000 + 2_000,
			speaker: who[i % who.length],
			overlap: false,
			checked: i < 2
		});
	}
	return {
		speakers: [
			{ key: 'speaker_1', name: 'Speaker 1' },
			{ key: 'speaker_2', name: 'Speaker 2' }
		],
		parts,
		preacher: '',
		guessed: true,
		nextId: parts.length
	};
}

const clone = (s: State): State => ({
	speakers: s.speakers.map((x) => ({ ...x })),
	parts: s.parts.map((p) => ({ ...p })),
	preacher: s.preacher,
	guessed: s.guessed,
	nextId: s.nextId
});

const plural = (n: number, one: string, many: string) => (n === 1 ? `1 ${one}` : `${n} ${many}`);

/** An in-memory Speakers. `delay` makes each answer wait; `guessMs` makes a guess take that long. */
export function fakeSpeakers(options: { delay?: number; guessMs?: number; empty?: boolean } = {}) {
	const fresh = (): State =>
		options.empty
			? { speakers: [], parts: [], preacher: '', guessed: false, nextId: 0 }
			: initial();
	let state = fresh();
	let history: State[] = [];
	let stop: (() => void) | null = null;
	const calls: { cmd: string; change?: SpeakerChange; count?: number }[] = [];

	function view(): SpeakersView {
		const parts = [...state.parts].sort((a, b) => a.startMs - b.startMs || a.id - b.id);
		const checked = parts.filter((p) => p.checked).length;
		const speakers: SpeakerView[] = state.speakers.map((s) => ({
			...s,
			parts: parts.filter((p) => p.speaker === s.key).length
		}));
		return {
			speakers,
			parts,
			preacher: state.preacher,
			durationMs: SAMPLE_DURATION_MS,
			sermonStartMs: SERMON[0],
			sermonEndMs: SERMON[1],
			guessed: state.guessed,
			summary: parts.length
				? `${plural(parts.length, 'part', 'parts')}, ${checked} checked`
				: 'No parts yet',
			undo: history.length ? 'Undo speaker change' : null
		};
	}

	const wait = (ms = options.delay) =>
		ms ? new Promise((r) => setTimeout(r, ms)) : Promise.resolve();
	const ok = async <T>(data: T) => {
		await wait();
		return { status: 'ok' as const, data };
	};
	const refused = async (message: string) => {
		await wait();
		return { status: 'error' as const, error: { kind: 'refused' as const, message } };
	};
	const name = (key: string) => state.speakers.find((s) => s.key === key)?.name ?? 'Not known';

	function putPart(id: number | null, part: Omit<PartView, 'id'>): string | { refused: string } {
		if (part.startMs < 0 || part.endMs <= part.startMs || part.endMs > SAMPLE_DURATION_MS)
			return { refused: 'A part must start before it ends, inside the recording.' };
		if (part.speaker && !state.speakers.some((s) => s.key === part.speaker))
			return { refused: 'That speaker is not in this recording.' };
		const others = state.parts.filter(
			(p) => p.id !== id && p.startMs < part.endMs && p.endMs > part.startMs
		);
		for (const o of others) o.overlap = true;
		const saved = { ...part, overlap: part.overlap || others.length > 0 };
		if (id === null) {
			const newId = state.nextId++;
			state.parts.push({ id: newId, ...saved });
			return String(newId);
		}
		const at = state.parts.findIndex((p) => p.id === id);
		state.parts[at] = { id, ...saved };
		return String(id);
	}

	function change(
		c: SpeakerChange
	): { message: string; focus: string | null } | { refused: string } {
		switch (c.change) {
			case 'addSpeaker':
			case 'renameSpeaker': {
				const text = c.name.trim().slice(0, 200);
				if (!text) return { refused: 'Type the speaker’s name.' };
				if (c.change === 'renameSpeaker') {
					const s = state.speakers.find((x) => x.key === c.key);
					if (!s) return { refused: 'That speaker is not in this recording.' };
					s.name = text;
					return { message: 'Speaker renamed.', focus: c.key };
				}
				let n = state.speakers.length + 1;
				while (state.speakers.some((s) => s.key === `speaker_${n}`)) n++;
				state.speakers.push({ key: `speaker_${n}`, name: text });
				return { message: 'Speaker added.', focus: `speaker_${n}` };
			}
			case 'addPart': {
				let start = Math.max(0, c.startMs);
				let end = start + 2_000;
				if (end > SAMPLE_DURATION_MS) {
					end = SAMPLE_DURATION_MS;
					start = Math.max(0, end - 2_000);
				}
				const done = putPart(null, {
					startMs: start,
					endMs: end,
					speaker: '',
					overlap: false,
					checked: false
				});
				if (typeof done !== 'string') return done;
				return { message: 'Part added. Set its times and speaker.', focus: done };
			}
			case 'setPart': {
				if (!state.parts.some((p) => p.id === c.id))
					return { refused: 'That part is not in this recording any more.' };
				const done = putPart(c.id, {
					startMs: c.startMs,
					endMs: c.endMs,
					speaker: c.speaker,
					overlap: c.overlap,
					checked: c.checked
				});
				if (typeof done !== 'string') return done;
				return { message: `Part saved: ${name(c.speaker)}.`, focus: done };
			}
			case 'removePart': {
				if (!state.parts.some((p) => p.id === c.id))
					return { refused: 'That part is not in this recording any more.' };
				state.parts = state.parts.filter((p) => p.id !== c.id);
				return { message: 'Part removed.', focus: null };
			}
			case 'choosePreacher': {
				if (c.key && !state.speakers.some((s) => s.key === c.key))
					return { refused: 'That speaker is not in this recording.' };
				state.preacher = c.key;
				return {
					message: c.key ? `${name(c.key)} is the preacher.` : 'No preacher chosen.',
					focus: null
				};
			}
		}
	}

	const commands: SpeakersCommands = {
		speakersGet: async () => {
			calls.push({ cmd: 'speakers_get' });
			return ok(view());
		},
		speakersChange: async (_id, _cut, c) => {
			calls.push({ cmd: 'speakers_change', change: c });
			const before = clone(state);
			const done = change(c);
			if ('refused' in done) {
				state = before;
				return refused(done.refused);
			}
			const same = JSON.stringify(before) === JSON.stringify(state);
			if (!same) history.push(before);
			return ok({ view: view(), message: done.message, focus: done.focus });
		},
		speakersUndo: async () => {
			calls.push({ cmd: 'speakers_undo' });
			const last = history.pop();
			if (!last) return ok({ view: view(), message: 'There is nothing to undo.', focus: null });
			state = last;
			return ok({ view: view(), message: 'Undone: speaker change.', focus: null });
		},
		speakersGuess: async (_id, _cut, count) => {
			calls.push({ cmd: 'speakers_guess', count });
			if (count < 1 || count > 12) return refused('Choose 1 to 12 speakers.');
			const stopped = await new Promise<boolean>((resolve) => {
				const timer = setTimeout(() => resolve(false), options.guessMs ?? 0);
				stop = () => {
					clearTimeout(timer);
					resolve(true);
				};
			});
			stop = null;
			if (stopped) return { status: 'error' as const, error: { kind: 'stopped' as const } };
			history.push(clone(state));
			const parts: PartView[] = [];
			for (let i = 0; i < 60; i++) {
				const group = Math.floor(i / 3) % count;
				parts.push({
					id: i,
					startMs: i * 2_000,
					endMs: i * 2_000 + 2_000,
					speaker: i % 7 === 6 ? '' : `speaker_${group + 1}`,
					overlap: false,
					checked: false
				});
			}
			state = {
				speakers: Array.from({ length: count }, (_, g) => ({
					key: `speaker_${g + 1}`,
					name: `Speaker ${g + 1}`
				})),
				parts,
				preacher: '',
				guessed: true,
				nextId: parts.length
			};
			return ok({
				view: view(),
				message: `Guesses are ready: ${plural(count, 'speaker', 'speakers')}. Listen to each part and correct any that are wrong.`,
				focus: null
			});
		},
		speakersGuessStop: () => {
			calls.push({ cmd: 'speakers_guess_stop' });
			const s = stop;
			s?.();
			return Promise.resolve(s !== null);
		}
	};

	/** For the mock core: answers a command by its name, or `undefined`. */
	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const unwrap = async <T>(
			p: Promise<{ status: 'ok'; data: T } | { status: 'error'; error: SpeakerError }>
		) => {
			const r = await p;
			// The core's typed errors reach the interface as thrown values.
			// eslint-disable-next-line @typescript-eslint/only-throw-error
			if (r.status === 'error') throw r.error;
			return r.data;
		};
		const id = typeof args.id === 'string' ? args.id : '';
		const cut = typeof args.cut === 'string' ? args.cut : '';
		switch (cmd) {
			case 'speakers_get':
				return unwrap(commands.speakersGet(id, cut));
			case 'speakers_change':
				return unwrap(commands.speakersChange(id, cut, args.change as SpeakerChange));
			case 'speakers_undo':
				return unwrap(commands.speakersUndo(id, cut));
			case 'speakers_guess':
				return unwrap(commands.speakersGuess(id, cut, Number(args.count)));
			case 'speakers_guess_stop':
				return commands.speakersGuessStop();
			default:
				return undefined;
		}
	}

	return {
		commands,
		answer,
		calls,
		/** Starts again from the sample service. */
		reset() {
			state = fresh();
			history = [];
		}
	};
}
