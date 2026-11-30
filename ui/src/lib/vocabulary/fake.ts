/**
 * An in-memory core for Names and words: it answers the `vocabulary_*`
 * commands as `src-tauri/src/vocabulary.rs` does, for the unit tests and
 * the mock core of browser tests. It is never part of the app's own path to
 * the core.
 *
 * Like the core, the four lists keep a word once (any capitals), Added
 * words is shared by every sermon, corrections find words as Find and
 * replace does (Match capitals, Whole words only) within each line, Apply
 * needs "Let me apply approved corrections", applies the approved ones in
 * order as one undo step, and Undo last corrections is refused once a later
 * change is on top. An imported list comes in with its approvals off.
 */
import type {
	CorrectionPolicy,
	CorrectionPreview,
	CorrectionView,
	CorrectionsOutcome_Serialize as CorrectionsOutcome,
	EditOutcome_Serialize as EditOutcome,
	ImportedList,
	LibraryError,
	LineChangeView,
	VocabularyView,
	WordListKind
} from '../bindings';
import type { commands } from '../shell/bridge';
import { clockMs, findIn, spokenMs } from '../transcript/model';

/** The commands the panel uses; the fake and the app give the same. */
export interface VocabularyCommands {
	vocabularyGet: typeof commands.vocabularyGet;
	vocabularyAddTerm: typeof commands.vocabularyAddTerm;
	vocabularyRemoveTerm: typeof commands.vocabularyRemoveTerm;
	vocabularyAddBibleNames: typeof commands.vocabularyAddBibleNames;
	vocabularySetCorrection: typeof commands.vocabularySetCorrection;
	vocabularyRemoveCorrection: typeof commands.vocabularyRemoveCorrection;
	vocabularySetOptions: typeof commands.vocabularySetOptions;
	vocabularyPreview: typeof commands.vocabularyPreview;
	vocabularyApply: typeof commands.vocabularyApply;
	vocabularyUndo: typeof commands.vocabularyUndo;
	vocabularyImport: typeof commands.vocabularyImport;
	vocabularyUndoImport: typeof commands.vocabularyUndoImport;
	vocabularyExport: typeof commands.vocabularyExport;
}

/** A line of the sermon the corrections work on. */
export interface FakeLine {
	id: number;
	start: number;
	text: string;
}

/** The sermon's lines and its undo history, as the transcript has them. */
export interface VocabularyLines {
	lines: () => readonly FakeLine[];
	/** Saves corrections as one undo step and says what changed. */
	correct: (changes: { id: number; before: string; after: string }[]) => EditOutcome;
	/** The latest undo step's kind, if any. */
	latest: () => string | null;
	/** Whether any corrections step is still there to undo. */
	anyCorrections: () => boolean;
	/** Undoes the latest step and says what changed. */
	undo: () => EditOutcome;
	/** Added words: Add to dictionary's list, for every sermon. */
	added: string[];
}

/** The common Bible names (1.1.1 `BIBLICAL_TERMS`). */
export const BIBLE_NAMES = [
	'Nebuchadnezzar',
	'Melchizedek',
	'Habakkuk',
	'Zephaniah',
	'Gethsemane',
	'Ecclesiastes'
] as const;

const NAMES: Record<Exclude<WordListKind, 'added'>, string> = {
	church: 'Church names',
	preachers: 'Preachers',
	bible: 'Bible names',
	other: 'Church words'
};

/** The sample sermon of the unit tests: invented words, no real recording. */
export const VOCABULARY_SAMPLE: readonly FakeLine[] = [
	{ id: 1, start: 2_000, text: 'Please turn with me to Habakuk chapter three.' },
	{ id: 2, start: 9_000, text: 'Habakuk waited, and so did pastor jon.' },
	{ id: 3, start: 75_000, text: 'Let us pray together.' }
];

/** An in-memory sermon with its own undo history, for the unit tests. */
export function sampleLines(start: readonly FakeLine[] = VOCABULARY_SAMPLE): VocabularyLines {
	const lines = start.map((l) => ({ ...l }));
	const steps: { kind: string; changes: { id: number; before: string; after: string }[] }[] = [];
	const outcome = (ids: number[]): EditOutcome => ({
		lines: lines
			.filter((l) => ids.includes(l.id))
			.map((l) => ({ id: l.id, text: l.text, words: [], misspelt: null })),
		history: { undo: (steps.at(-1)?.kind as 'corrections' | undefined) ?? null, redo: null }
	});
	return {
		lines: () => lines,
		added: [],
		latest: () => steps.at(-1)?.kind ?? null,
		anyCorrections: () => steps.some((s) => s.kind === 'corrections'),
		correct(changes) {
			steps.push({ kind: 'corrections', changes });
			for (const c of changes) {
				const l = lines.find((x) => x.id === c.id);
				if (l) l.text = c.after;
			}
			return outcome(changes.map((c) => c.id));
		},
		undo() {
			const step = steps.pop();
			if (!step) return outcome([]);
			for (const c of step.changes) {
				const l = lines.find((x) => x.id === c.id);
				if (l) l.text = c.before;
			}
			return outcome(step.changes.map((c) => c.id));
		}
	};
}

type Answer<T> = { status: 'ok'; data: T } | { status: 'error'; error: LibraryError };

function ok<T>(data: T): Answer<T> {
	return { status: 'ok', data };
}

function refused<T>(message: string): Answer<T> {
	return { status: 'error', error: { kind: 'unavailable', message } };
}

interface Profile {
	lists: Record<Exclude<WordListKind, 'added'>, string[]>;
	hints: boolean;
	policy: CorrectionPolicy;
	corrections: CorrectionView[];
}

function copy(p: Profile): Profile {
	return {
		lists: {
			church: [...p.lists.church],
			preachers: [...p.lists.preachers],
			bible: [...p.lists.bible],
			other: [...p.lists.other]
		},
		hints: p.hints,
		policy: p.policy,
		corrections: p.corrections.map((c) => ({ ...c }))
	};
}

/** `text` with the correction made, as the core's `Rule::apply_to`. */
export function corrected(c: CorrectionView, text: string): string {
	const found = findIn(text, { text: c.find, matchCase: c.matchCase, wholeWord: c.wholeWord });
	if (!found.length) return text;
	let out = '';
	let at = 0;
	for (const [a, b] of found) {
		out += text.slice(at, a) + c.replace;
		at = b;
	}
	return out + text.slice(at);
}

export interface VocabularyControl {
	/** The file names exported. */
	exported: string[];
	/** Make the next answer fail with this message. */
	fail: string | null;
	/** Milliseconds every answer waits. */
	delay: number;
}

/** The fake core over `source`'s lines (the sample sermon by default). */
export function fakeVocabulary(source: VocabularyLines = sampleLines()) {
	let profile: Profile = {
		lists: { church: [], preachers: [], bible: [], other: [] },
		hints: false,
		policy: 'suggest',
		corrections: []
	};
	let beforeImport: Profile | null = null;
	let ids = 0;
	const control: VocabularyControl = { exported: [], fail: null, delay: 0 };

	/** What each correction that matches would change; approved ones in order, as Apply does. */
	function changes(approvedOnly: boolean): CorrectionPreview[] {
		const texts = new Map(source.lines().map((l) => [l.id, l.text]));
		const now = new Map(texts);
		const out: CorrectionPreview[] = [];
		for (const c of profile.corrections) {
			const matches = source.lines().some((l) => corrected(c, l.text) !== l.text);
			if (!matches || (approvedOnly && !c.approved)) continue;
			const lines: LineChangeView[] = [];
			for (const l of source.lines()) {
				const before = c.approved ? (texts.get(l.id) ?? l.text) : (now.get(l.id) ?? l.text);
				const after = corrected(c, before);
				if (after === before) continue;
				if (c.approved) texts.set(l.id, after);
				lines.push({
					id: l.id,
					time: clockMs(l.start),
					spokenTime: spokenMs(l.start),
					before: before.trim(),
					after: after.trim()
				});
			}
			out.push({ correction: { ...c }, lines });
		}
		return out;
	}

	function view(): VocabularyView {
		return {
			lists: [
				...(Object.keys(NAMES) as (keyof typeof NAMES)[]).map((kind) => ({
					kind,
					name: NAMES[kind],
					terms: [...profile.lists[kind]]
				})),
				{ kind: 'added' as const, name: 'Added words', terms: [...source.added] }
			],
			hints: profile.hints,
			policy: profile.policy,
			corrections: profile.corrections.map((c) => ({ ...c })),
			ready: changes(true).length,
			canUndo: source.latest() === 'corrections'
		};
	}

	function addTo(list: string[], term: string): string | null {
		const t = term.trim();
		if (!t || t.length > 200) return 'A word or name in Names and words has 1 to 200 characters.';
		if (!list.some((x) => x.toLowerCase() === t.toLowerCase())) list.push(t);
		return null;
	}

	async function wait() {
		if (control.delay) await new Promise((r) => setTimeout(r, control.delay));
	}

	function failing<T>(): Answer<T> | null {
		if (control.fail === null) return null;
		const message = control.fail;
		control.fail = null;
		return refused(message);
	}

	const commands: VocabularyCommands = {
		async vocabularyGet() {
			await wait();
			return failing() ?? ok(view());
		},
		async vocabularyAddTerm(_cut, list, term) {
			await wait();
			const failed = failing<VocabularyView>();
			if (failed) return failed;
			const problem = addTo(list === 'added' ? source.added : profile.lists[list], term);
			return problem ? refused(problem) : ok(view());
		},
		async vocabularyRemoveTerm(_cut, list, term) {
			await wait();
			const terms = list === 'added' ? source.added : profile.lists[list];
			const i = terms.indexOf(term);
			if (i >= 0) terms.splice(i, 1);
			return ok(view());
		},
		async vocabularyAddBibleNames() {
			await wait();
			for (const name of BIBLE_NAMES) addTo(profile.lists.bible, name);
			return ok(view());
		},
		async vocabularySetCorrection(_cut, correction) {
			await wait();
			const failed = failing<VocabularyView>();
			if (failed) return failed;
			if (!correction.find || correction.find.length > 200 || correction.replace.length > 200)
				return refused(
					'Each correction needs words to find and words to replace them with, each of at most 200 characters.'
				);
			const found = profile.corrections.findIndex((c) => c.id === correction.id);
			if (found >= 0) profile.corrections[found] = { ...correction };
			else
				profile.corrections.push({
					...correction,
					id: correction.id || (++ids).toString(16).padStart(32, '0')
				});
			return ok(view());
		},
		async vocabularyRemoveCorrection(_cut, id) {
			await wait();
			profile.corrections = profile.corrections.filter((c) => c.id !== id);
			return ok(view());
		},
		async vocabularySetOptions(_cut, hints, policy) {
			await wait();
			if (hints !== null) profile.hints = hints;
			if (policy !== null) profile.policy = policy;
			return ok(view());
		},
		async vocabularyPreview(_cut, approvedOnly) {
			await wait();
			return ok(changes(approvedOnly));
		},
		async vocabularyApply() {
			await wait();
			const failed = failing<CorrectionsOutcome>();
			if (failed) return failed;
			if (profile.policy !== 'approved')
				return refused(
					'Corrections are set to only be suggested. Choose “Let me apply approved corrections” first.'
				);
			const byLine = new Map<number, { id: number; before: string; after: string }>();
			const texts = new Map(source.lines().map((l) => [l.id, l.text]));
			for (const c of changes(true))
				for (const l of c.lines) {
					const now = texts.get(l.id) ?? '';
					const after = corrected(c.correction, now);
					texts.set(l.id, after);
					const had = byLine.get(l.id);
					byLine.set(l.id, { id: l.id, before: had?.before ?? now, after });
				}
			const edits = [...byLine.values()];
			const outcome = edits.length
				? source.correct(edits)
				: { lines: [], history: { undo: null, redo: null } };
			return ok({ outcome, view: view() });
		},
		async vocabularyUndo() {
			await wait();
			if (source.latest() !== 'corrections')
				return refused(
					source.anyCorrections()
						? 'There are later changes. Undo those first, or go back to a saved version, before undoing these corrections.'
						: 'There are no corrections to undo.'
				);
			const outcome = source.undo();
			return ok({ outcome, view: view() });
		},
		async vocabularyImport() {
			await wait();
			beforeImport = copy(profile);
			profile = {
				lists: { church: ['Grace Chapel'], preachers: [], bible: ['Habakkuk'], other: [] },
				hints: false,
				policy: 'suggest',
				corrections: [
					{
						id: 'f'.repeat(32),
						find: 'Habakuk',
						replace: 'Habakkuk',
						approved: false,
						matchCase: false,
						wholeWord: true
					}
				]
			};
			return ok({ fileName: 'names-and-words.json', view: view() } satisfies ImportedList);
		},
		async vocabularyUndoImport() {
			await wait();
			if (!beforeImport) return refused('There is no import to undo.');
			profile = beforeImport;
			beforeImport = null;
			return ok(view());
		},
		async vocabularyExport() {
			await wait();
			control.exported.push('names-and-words.json');
			return ok('names-and-words.json');
		}
	};

	/** For the mock core: a Tauri command name and its arguments. */
	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const a = args as Record<string, never>;
		const call = (): Promise<Answer<unknown>> => {
			switch (cmd) {
				case 'vocabulary_get':
					return commands.vocabularyGet(a.cut);
				case 'vocabulary_add_term':
					return commands.vocabularyAddTerm(a.cut, a.list, a.term);
				case 'vocabulary_remove_term':
					return commands.vocabularyRemoveTerm(a.cut, a.list, a.term);
				case 'vocabulary_add_bible_names':
					return commands.vocabularyAddBibleNames(a.cut);
				case 'vocabulary_set_correction':
					return commands.vocabularySetCorrection(a.cut, a.correction);
				case 'vocabulary_remove_correction':
					return commands.vocabularyRemoveCorrection(a.cut, a.id);
				case 'vocabulary_set_options':
					return commands.vocabularySetOptions(a.cut, a.hints, a.policy);
				case 'vocabulary_preview':
					return commands.vocabularyPreview(a.cut, a.approvedOnly);
				case 'vocabulary_apply':
					return commands.vocabularyApply(a.cut);
				case 'vocabulary_undo':
					return commands.vocabularyUndo(a.cut);
				case 'vocabulary_import':
					return commands.vocabularyImport(a.cut);
				case 'vocabulary_undo_import':
					return commands.vocabularyUndoImport(a.cut);
				case 'vocabulary_export':
					return commands.vocabularyExport(a.cut);
				default:
					throw new Error(`The mock core has no command ${cmd}`);
			}
		};
		const result = await call();
		// The core rejects with the error itself, as Tauri sends it.
		// eslint-disable-next-line @typescript-eslint/only-throw-error
		if (result.status === 'error') throw result.error;
		return result.data;
	}

	return { commands, answer, control };
}
