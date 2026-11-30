/**
 * The transcript editor: CodeMirror 6 with one document line for each line
 * of the transcript (as decided in P1-07, `docs/reference/EDITOR_DECISION.md`).
 *
 * - Times in the margin are buttons that play from the line (pointer only:
 *   CodeMirror hides its gutter from screen readers, so Alt+T says the line's
 *   time and the status line shows it).
 * - Every recognised word is a mark mapped through edits, with its time and
 *   whether the speech model was unsure of it (dotted underline). The word
 *   being said is highlighted in amber ("you are here").
 * - Words the spelling check does not know have a wavy underline.
 * - Find marks every match; the current one is stronger.
 * - A filter keeps lines and cues one to one, so each change is a list of
 *   lines with their words before and after: the row-level save.
 * - Undo and Redo are the core's (the store's change log), not CodeMirror's:
 *   the editor asks for them, and their results come back as changes marked
 *   {@link fromCore}, which are never sent back.
 *
 * APIs checked against the type definitions shipped with @codemirror/view
 * 6.43.15 and @codemirror/state 6.7.6 (the versions pinned in package.json)
 * and the guide at codemirror.net.
 */
import {
	Annotation,
	EditorSelection,
	EditorState,
	RangeSet,
	RangeSetBuilder,
	RangeValue,
	StateEffect,
	StateField,
	Transaction,
	type ChangeSpec,
	type Extension,
	type Range,
	type TransactionSpec
} from '@codemirror/state';
import {
	Decoration,
	EditorView,
	GutterMarker,
	gutter,
	keymap,
	type DecorationSet
} from '@codemirror/view';
import { defaultKeymap } from '@codemirror/commands';
import type { EditSort, LineSpelling, Span, WordView_Serialize as WordView } from '../bindings';
import { clockMs, count, lineAt, spokenMs } from './model';

/** A change that came from the core (Undo, Redo, Replace all, going back): not saved again. */
export const fromCore = Annotation.define<boolean>();

/** A deliberate change of the lines themselves (P3-09's split and join), let through the filter. */
export const cueStructure = Annotation.define<boolean>();

/** One recognised word, kept through edits. */
export class WordMark extends RangeValue {
	constructor(
		/** When it was said, ms from the sermon's start; null for a word typed. */
		readonly start: number | null,
		/** Where to play from for it. */
		readonly play: number,
		readonly unsure: boolean
	) {
		super();
	}
	eq(other: RangeValue): boolean {
		return (
			other instanceof WordMark &&
			other.start === this.start &&
			other.play === this.play &&
			other.unsure === this.unsure
		);
	}
}

/** What the editor shows of one line. */
export interface EditorLine {
	start: number;
	text: string;
	words: readonly WordView[];
}

/** Line `index`'s words are now `words` (positions in the line as it reads now). */
export const setLineWords = StateEffect.define<{ index: number; words: readonly WordView[] }>();
/** Line `index`'s misspelt words, or every line's at once. */
export const setLineSpelling = StateEffect.define<{ index: number; spans: readonly Span[] }>();
export const setAllSpelling = StateEffect.define<{ index: number; spans: readonly Span[] }[]>();
/** A word added to the dictionary: its marks go (any capitals). */
export const knownWord = StateEffect.define<string>();
/** Find's matches and the current one. */
export const setMatches = StateEffect.define<{ ranges: [number, number][]; current: number }>();
/** Where the spoken word is, or null. */
export const setNow = StateEffect.define<{ line: number; from: number; to: number } | null>({
	map: (v, m) => v && { line: v.line, from: m.mapPos(v.from), to: m.mapPos(v.to, -1) }
});

const unsureMark = Decoration.mark({ class: 'cm-unsure' });
const misspeltMark = Decoration.mark({ class: 'cm-misspelt' });
const matchMark = Decoration.mark({ class: 'cm-match' });
const currentMatchMark = Decoration.mark({ class: 'cm-match cm-match-current' });
const nowMark = Decoration.mark({ class: 'cm-now' });

function lineStarts(lines: readonly EditorLine[]): number[] {
	const out: number[] = [];
	let pos = 0;
	for (const l of lines) {
		out.push(pos);
		pos += l.text.length + 1;
	}
	return out;
}

/** Keeps the words' and unsure marks' sets for lines whose words are replaced. */
function replaceLine<T extends RangeValue>(
	set: RangeSet<T>,
	from: number,
	to: number,
	add: Range<T>[]
): RangeSet<T> {
	return set.update({
		filter: (a, b) => b < from || a > to,
		filterFrom: from,
		filterTo: to,
		add,
		sort: true
	});
}

/**
 * Keeps every change inside one line, so lines and cues stay one to one. A
 * deletion across a line break becomes one deletion in each line and the
 * breaks stay; a typed or pasted line break becomes a space; deleting only a
 * line break (Backspace at the start of a line) does nothing.
 */
export const keepLines = EditorState.transactionFilter.of((tr) => {
	if (!tr.docChanged || tr.annotation(cueStructure) || tr.annotation(fromCore)) return tr;
	const doc = tr.startState.doc;
	let rewritten = false;
	const specs: ChangeSpec[] = [];
	let cursor = -1;
	tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
		const text = inserted.toString();
		const flat = text.replace(/\r?\n/g, ' ');
		const crosses = doc.lineAt(fromA).number !== doc.lineAt(toA).number;
		if (!crosses && flat === text) {
			specs.push({ from: fromA, to: toA, insert: text });
			return;
		}
		rewritten = true;
		let first = true;
		for (let pos = fromA; pos <= toA;) {
			const line = doc.lineAt(pos);
			const end = Math.min(line.to, toA);
			if (first || end > pos) {
				specs.push({ from: pos, to: end, insert: first ? flat : '' });
				if (first) cursor = pos + flat.length;
			}
			first = false;
			pos = line.to + 1;
		}
	});
	if (!rewritten) return tr;
	const changes = tr.startState.changes(specs);
	const spec: TransactionSpec = {
		changes,
		selection: EditorSelection.cursor(
			changes.empty ? tr.startState.selection.main.head : changes.mapPos(Math.max(0, cursor), -1)
		),
		userEvent: tr.annotation(Transaction.userEvent),
		scrollIntoView: true
	};
	return spec;
});

/** A line's change in one transaction: its index and its words before and after. */
export interface LineChange {
	index: number;
	before: string;
	after: string;
}

/** The lines one transaction changed, with their words before and after. */
export function lineChangesOf(tr: Transaction): LineChange[] {
	const touched = new Set<number>();
	const doc = tr.startState.doc;
	tr.changes.iterChanges((fromA, toA) => {
		const a = doc.lineAt(fromA).number;
		const b = doc.lineAt(toA).number;
		for (let n = a; n <= b; n++) touched.add(n);
	});
	return [...touched]
		.sort((a, b) => a - b)
		.map((n) => ({ index: n - 1, before: doc.line(n).text, after: tr.state.doc.line(n).text }))
		.filter((c) => c.before !== c.after);
}

/** Typing, or another kind of edit (a cut, a paste, a replacement, several lines). */
export function sortOf(tr: Transaction, lines: number): EditSort {
	if (lines !== 1) return 'edit';
	if (tr.isUserEvent('input.paste') || tr.isUserEvent('input.drop')) return 'edit';
	if (tr.isUserEvent('delete.cut') || tr.isUserEvent('input.replace')) return 'edit';
	return 'typing';
}

export interface EditorHooks {
	/** The person changed lines: save them. */
	onEdit?: (changes: LineChange[], sort: EditSort) => void;
	onUndo?: () => void;
	onRedo?: () => void;
	/** Play from `ms` (from the sermon's start). */
	onPlay?: (ms: number) => void;
	onFind?: () => void;
	/** F7 and Shift+F7: the next or previous misspelt word. */
	onSpellingNext?: (dir: 1 | -1) => void;
	/** The caret moved, or the selection changed. */
	onSelection?: (state: EditorState) => void;
	/** Enter: split line `line` (from 0) at `at`, in UTF-16 code units. */
	onSplit?: (line: number, at: number) => void;
}

export interface EditorOptions {
	lines: readonly EditorLine[];
	readOnly: boolean;
	/** The editor's name for screen readers. */
	label: string;
	/** Id of the element with the key help. */
	describedBy?: string;
	hooks: EditorHooks;
}

export interface TranscriptEditor {
	doc: string;
	extension: Extension;
	/** The line starts, ms from the sermon's start, by line index. */
	starts: readonly number[];
	/** Moves the highlight to `ms`; scrolls it into view when `follow`. Returns whether it moved. */
	setTime: (view: EditorView, ms: number, follow: boolean) => boolean;
	/** The word marks, for tests and Alt+Enter. */
	words: StateField<RangeSet<WordMark>>;
	misspelt: StateField<DecorationSet>;
	unsure: StateField<DecorationSet>;
	/** The word mark at `pos`, if any. */
	wordAt: (state: EditorState, pos: number) => { from: number; to: number; mark: WordMark } | null;
	/** The line of the spoken word, or -1. */
	nowLine: (state: EditorState) => number;
}

export function transcriptEditor(options: EditorOptions): TranscriptEditor {
	const { lines, hooks } = options;
	const starts = lines.map((l) => l.start);
	const markers = lines.map((l) => new TimeMarker(l.start, false));
	const nowMarkers = lines.map((l) => new TimeMarker(l.start, true));
	const lineFrom = lineStarts(lines);

	function wordRanges(index: number, from: number, words: readonly WordView[]) {
		const all: Range<WordMark>[] = [];
		const unsure: Range<Decoration>[] = [];
		for (const w of words) {
			if (w.to <= w.from) continue;
			all.push(new WordMark(w.start, w.play, w.unsure).range(from + w.from, from + w.to));
			if (w.unsure) unsure.push(unsureMark.range(from + w.from, from + w.to));
		}
		return { all, unsure, index };
	}

	const words = StateField.define<RangeSet<WordMark>>({
		create() {
			const b = new RangeSetBuilder<WordMark>();
			lines.forEach((l, i) => {
				for (const w of l.words)
					if (w.to > w.from)
						b.add(
							lineFrom[i] + w.from,
							lineFrom[i] + w.to,
							new WordMark(w.start, w.play, w.unsure)
						);
			});
			return b.finish();
		},
		update(value, tr) {
			let next = tr.docChanged ? value.map(tr.changes) : value;
			for (const e of tr.effects) {
				if (!e.is(setLineWords)) continue;
				const line = tr.state.doc.line(e.value.index + 1);
				next = replaceLine(
					next,
					line.from,
					line.to,
					wordRanges(e.value.index, line.from, e.value.words).all
				);
			}
			return next;
		}
	});

	const unsure = StateField.define<DecorationSet>({
		create() {
			const b = new RangeSetBuilder<Decoration>();
			lines.forEach((l, i) => {
				for (const w of l.words)
					if (w.unsure && w.to > w.from)
						b.add(lineFrom[i] + w.from, lineFrom[i] + w.to, unsureMark);
			});
			return b.finish();
		},
		update(value, tr) {
			let next = tr.docChanged ? value.map(tr.changes) : value;
			for (const e of tr.effects) {
				if (!e.is(setLineWords)) continue;
				const line = tr.state.doc.line(e.value.index + 1);
				next = replaceLine(
					next,
					line.from,
					line.to,
					wordRanges(e.value.index, line.from, e.value.words).unsure
				);
			}
			return next;
		},
		provide: (f) => EditorView.decorations.from(f)
	});

	const misspelt = StateField.define<DecorationSet>({
		create: () => Decoration.none,
		update(value, tr) {
			let next = tr.docChanged ? value.map(tr.changes) : value;
			for (const e of tr.effects) {
				if (e.is(setAllSpelling)) {
					const b = new RangeSetBuilder<Decoration>();
					const sorted = [...e.value].sort((a, z) => a.index - z.index);
					for (const { index, spans } of sorted) {
						if (index < 0 || index >= tr.state.doc.lines) continue;
						const line = tr.state.doc.line(index + 1);
						for (const s of spans)
							if (s.to > s.from && line.from + s.to <= line.to)
								b.add(line.from + s.from, line.from + s.to, misspeltMark);
					}
					next = b.finish();
				} else if (e.is(setLineSpelling)) {
					const line = tr.state.doc.line(e.value.index + 1);
					next = replaceLine(
						next,
						line.from,
						line.to,
						e.value.spans
							.filter((s) => s.to > s.from && line.from + s.to <= line.to)
							.map((s) => misspeltMark.range(line.from + s.from, line.from + s.to))
					);
				} else if (e.is(knownWord)) {
					const word = e.value.toLowerCase();
					const doc = tr.state.doc;
					next = next.update({
						filter: (from, to) => doc.sliceString(from, to).toLowerCase() !== word
					});
				}
			}
			return next;
		},
		provide: (f) => EditorView.decorations.from(f)
	});

	const matches = StateField.define<DecorationSet>({
		create: () => Decoration.none,
		update(value, tr) {
			let next = tr.docChanged ? value.map(tr.changes) : value;
			for (const e of tr.effects) {
				if (!e.is(setMatches)) continue;
				const b = new RangeSetBuilder<Decoration>();
				e.value.ranges.forEach(([from, to], i) =>
					b.add(from, to, i === e.value.current ? currentMatchMark : matchMark)
				);
				next = b.finish();
			}
			return next;
		},
		provide: (f) => EditorView.decorations.from(f)
	});

	const now = StateField.define<{ line: number; from: number; to: number } | null>({
		create: () => null,
		update(value, tr) {
			let next = value;
			if (next && tr.docChanged)
				next = {
					line: next.line,
					from: tr.changes.mapPos(next.from),
					to: tr.changes.mapPos(next.to, -1)
				};
			for (const e of tr.effects) if (e.is(setNow)) next = e.value;
			return next;
		},
		provide: (f) =>
			EditorView.decorations.from(f, (v) =>
				v && v.to > v.from ? Decoration.set([nowMark.range(v.from, v.to)]) : Decoration.none
			)
	});

	const timeGutter = gutter({
		class: 'cm-time-gutter',
		lineMarker(view, line) {
			const n = view.state.doc.lineAt(line.from).number - 1;
			const playing = view.state.field(now);
			return (playing && playing.line === n ? nowMarkers[n] : markers[n]) ?? null;
		},
		lineMarkerChange: (u) => u.startState.field(now)?.line !== u.state.field(now)?.line,
		initialSpacer: () => new TimeMarker(5_400_000, false),
		domEventHandlers: {
			click(view, line, event) {
				const target = event.target as HTMLElement | null;
				if (!target?.closest('button')) return false;
				const n = view.state.doc.lineAt(line.from).number - 1;
				hooks.onPlay?.(starts[n] ?? 0);
				return true;
			}
		}
	});

	function lineOf(state: EditorState, pos = state.selection.main.head): number {
		return state.doc.lineAt(pos).number - 1;
	}

	function wordAt(
		state: EditorState,
		pos: number
	): { from: number; to: number; mark: WordMark } | null {
		const found: { from: number; to: number; mark: WordMark }[] = [];
		const line = state.doc.lineAt(pos);
		state.field(words).between(line.from, line.to, (from, to, mark) => {
			if (pos >= from && pos <= to) {
				found.push({ from, to, mark });
				return false;
			}
			return undefined;
		});
		return found[0] ?? null;
	}

	/** Where to play from for the caret: its word's time, else the line's start. */
	function playFromCaret(state: EditorState): number {
		const head = state.selection.main.head;
		const w = wordAt(state, head);
		if (w) return w.mark.play;
		// The nearest word before the caret in the line.
		const line = state.doc.lineAt(head);
		let play = starts[line.number - 1] ?? 0;
		state.field(words).between(line.from, head, (_from, _to, mark) => {
			play = mark.play;
		});
		return play;
	}

	function moveToUnsure(dir: 1 | -1) {
		return (view: EditorView): boolean => {
			const set = view.state.field(unsure);
			const head = view.state.selection.main.head;
			const all: { from: number; to: number }[] = [];
			set.between(0, view.state.doc.length, (from, to) => {
				all.push({ from, to });
			});
			if (!all.length) {
				view.dispatch({ effects: EditorView.announce.of('There are no unsure words.') });
				return true;
			}
			let i =
				dir === 1 ? all.findIndex((r) => r.from > head) : all.findLastIndex((r) => r.to < head);
			if (i < 0) i = dir === 1 ? 0 : all.length - 1;
			const r = all[i];
			const n = lineOf(view.state, r.from);
			view.dispatch({
				selection: EditorSelection.range(r.from, r.to),
				scrollIntoView: true,
				effects: EditorView.announce.of(
					`Unsure word ${count(i + 1)} of ${count(all.length)}: ${view.state.sliceDoc(r.from, r.to)}. Line ${count(n + 1)}, at ${spokenMs(starts[n] ?? 0)}.`
				)
			});
			return true;
		};
	}

	const edits: Extension = options.readOnly
		? []
		: [
				keymap.of([
					{ key: 'Mod-z', run: () => (hooks.onUndo?.(), true), preventDefault: true },
					{ key: 'Mod-y', run: () => (hooks.onRedo?.(), true), preventDefault: true },
					{ key: 'Mod-Shift-z', run: () => (hooks.onRedo?.(), true), preventDefault: true },
					{
						key: 'Enter',
						run: (view) => {
							const sel = view.state.selection.main;
							if (hooks.onSplit && sel.empty) {
								const line = view.state.doc.lineAt(sel.head);
								hooks.onSplit(line.number - 1, sel.head - line.from);
								return true;
							}
							view.dispatch({
								effects: EditorView.announce.of(
									'Each line stays one line. A line break is not added.'
								)
							});
							return true;
						}
					},
					{ key: 'F7', run: () => (hooks.onSpellingNext?.(1), true) },
					{ key: 'Shift-F7', run: () => (hooks.onSpellingNext?.(-1), true) }
				]),
				keepLines,
				EditorView.updateListener.of((u) => {
					if (!u.docChanged || !hooks.onEdit) return;
					for (const tr of u.transactions) {
						if (!tr.docChanged || tr.annotation(fromCore)) continue;
						const changes = lineChangesOf(tr);
						if (changes.length) hooks.onEdit(changes, sortOf(tr, changes.length));
					}
				})
			];

	const keys = keymap.of([
		{ key: 'Mod-f', run: () => (hooks.onFind?.(), true), preventDefault: true },
		{
			key: 'Alt-Enter',
			run: (view) => {
				const ms = playFromCaret(view.state);
				hooks.onPlay?.(ms);
				view.dispatch({ effects: EditorView.announce.of(`Playing from ${spokenMs(ms)}.`) });
				return true;
			}
		},
		{
			key: 'Alt-t',
			run: (view) => {
				const n = lineOf(view.state);
				view.dispatch({
					effects: EditorView.announce.of(
						`Line ${count(n + 1)} of ${count(lines.length)}, at ${spokenMs(starts[n] ?? 0)}.`
					)
				});
				return true;
			}
		},
		{ key: 'F8', run: moveToUnsure(1) },
		{ key: 'Shift-F8', run: moveToUnsure(-1) },
		...defaultKeymap
	]);

	const pointer = EditorView.domEventHandlers({
		mousedown(event, view) {
			// Click a word to play from it: a plain click in a view that cannot be
			// changed, Alt and click where the words can be typed in.
			if (event.button !== 0 || !(options.readOnly || event.altKey)) return false;
			const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
			if (pos === null) return false;
			const w = wordAt(view.state, pos);
			if (!w) return false;
			hooks.onPlay?.(w.mark.play);
			if (event.altKey) event.preventDefault();
			return Boolean(event.altKey);
		}
	});

	function setTime(view: EditorView, ms: number, follow: boolean): boolean {
		const n = lineAt(starts, ms);
		type Now = { line: number; from: number; to: number };
		const candidates: Now[] = [];
		if (n >= 0 && n < view.state.doc.lines) {
			const line = view.state.doc.line(n + 1);
			view.state.field(words).between(line.from, line.to, (from, to, mark) => {
				if (mark.start !== null && mark.start <= ms) candidates.push({ line: n, from, to });
			});
			if (!candidates.length) candidates.push({ line: n, from: line.from, to: line.from });
		}
		const found: Now | null = candidates.at(-1) ?? null;
		const prev = view.state.field(now);
		if (
			prev === found ||
			(prev &&
				found &&
				prev.from === found.from &&
				prev.to === found.to &&
				prev.line === found.line)
		)
			return false;
		const effects: StateEffect<unknown>[] = [setNow.of(found)];
		if (follow && found && (!prev || prev.line !== found.line || found.to > found.from))
			effects.push(EditorView.scrollIntoView(found.from, { y: 'nearest', yMargin: 96 }));
		view.dispatch({ effects });
		return true;
	}

	return {
		doc: lines.map((l) => l.text).join('\n'),
		starts,
		words,
		misspelt,
		unsure,
		wordAt,
		setTime,
		nowLine: (state) => state.field(now)?.line ?? -1,
		extension: [
			edits,
			keys,
			words,
			unsure,
			misspelt,
			matches,
			now,
			timeGutter,
			pointer,
			EditorView.lineWrapping,
			options.readOnly ? EditorState.readOnly.of(true) : [],
			EditorView.updateListener.of((u) => {
				if (u.selectionSet || u.focusChanged) hooks.onSelection?.(u.state);
			}),
			EditorView.contentAttributes.of({
				'aria-label': options.label,
				// Already focusable as contenteditable; said outright so axe's
				// scrollable-region check sees a focusable element (P1-07).
				tabindex: '0',
				// The core checks spelling; the web view's own check would mark
				// words differently and offer no Add to dictionary.
				spellcheck: 'false',
				lang: 'en',
				...(options.describedBy ? { 'aria-describedby': options.describedBy } : {})
			}),
			theme
		]
	};
}

/** A line's time in the margin: a button that plays from it (pointer only; see above). */
class TimeMarker extends GutterMarker {
	constructor(
		readonly start: number,
		readonly now: boolean
	) {
		super();
		this.elementClass = now ? 'cm-now-time' : '';
	}
	eq(other: GutterMarker): boolean {
		return other instanceof TimeMarker && other.start === this.start && other.now === this.now;
	}
	toDOM(): Node {
		const button = document.createElement('button');
		button.type = 'button';
		button.tabIndex = -1;
		button.className = 'cm-time num';
		const time = clockMs(this.start);
		button.textContent = time;
		button.setAttribute('aria-label', `Play from ${time}`);
		return button;
	}
}

/** Applies the core's words for the lines an edit changed, where the line still reads the same. */
export function lineUpdates(
	state: EditorState,
	updates: readonly {
		index: number;
		text: string;
		words: readonly WordView[];
		misspelt?: readonly Span[] | null;
	}[]
): StateEffect<unknown>[] {
	const effects: StateEffect<unknown>[] = [];
	for (const u of updates) {
		if (u.index < 0 || u.index >= state.doc.lines) continue;
		if (state.doc.line(u.index + 1).text !== u.text) continue;
		effects.push(setLineWords.of({ index: u.index, words: u.words }));
		if (u.misspelt) effects.push(setLineSpelling.of({ index: u.index, spans: u.misspelt }));
	}
	return effects;
}

/** Every line's misspelt words, from `transcript_spelling`, by line index. */
export function spellingEffect(
	byIndex: { index: number; spans: readonly Span[] }[]
): StateEffect<unknown> {
	return setAllSpelling.of(byIndex);
}

export type { LineSpelling };

const theme = EditorView.theme({
	'&': {
		color: 'var(--text)',
		backgroundColor: 'var(--surface)',
		border: '1px solid var(--border-strong)',
		borderRadius: 'var(--r-m)'
	},
	'&.cm-focused': {
		outline: 'var(--ring-width) solid var(--focus)',
		outlineOffset: 'var(--ring-offset)'
	},
	'.cm-scroller': { fontFamily: 'var(--font-read)', lineHeight: '1.75' },
	'.cm-content': {
		fontSize: 'calc(var(--fs-lg) * 1.1)',
		caretColor: 'var(--text)',
		padding: 'var(--space-4) 0',
		maxWidth: '44rem'
	},
	'.cm-line': { padding: '0.15rem var(--space-3)' },
	'.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--text)' },
	'.cm-gutters': {
		backgroundColor: 'var(--surface)',
		color: 'var(--subtle)',
		border: 'none',
		borderTopLeftRadius: 'var(--r-m)',
		borderBottomLeftRadius: 'var(--r-m)'
	},
	'.cm-time-gutter .cm-gutterElement': {
		padding: '0.15rem var(--space-1) 0 var(--space-2)',
		textAlign: 'right'
	},
	'.cm-time': {
		font: 'inherit',
		fontFamily: 'var(--font-ui)',
		fontSize: 'var(--fs-sm)',
		lineHeight: 'calc(calc(var(--fs-lg) * 1.1) * 1.75)',
		color: 'var(--subtle)',
		background: 'transparent',
		border: 'none',
		borderRadius: 'var(--r-s)',
		padding: '0 var(--space-1)',
		cursor: 'pointer'
	},
	'.cm-time:hover': { color: 'var(--accent-ink)', textDecoration: 'underline' },
	'.cm-now-time .cm-time': { color: 'var(--text)', fontWeight: '600' },
	'.cm-unsure': {
		textDecoration: 'underline dotted var(--warn)',
		textDecorationThickness: '2px',
		textUnderlineOffset: '4px'
	},
	'.cm-misspelt': {
		textDecoration: 'underline wavy var(--danger)',
		textDecorationThickness: '1px',
		textUnderlineOffset: '5px'
	},
	'.cm-unsure .cm-misspelt, .cm-misspelt .cm-unsure': {
		textDecoration: 'underline wavy var(--danger)'
	},
	'.cm-match': {
		backgroundColor: 'var(--accent-soft)',
		boxShadow: '0 0 0 1px var(--accent-soft)',
		borderRadius: '3px'
	},
	'.cm-match-current': {
		outline: '2px solid var(--accent)',
		outlineOffset: '0'
	},
	// In Windows contrast themes --now-soft is the system Mark colour; keep it rather than
	// letting the browser drop the background. The page sets MarkText on top.
	'.cm-now': {
		forcedColorAdjust: 'none',
		backgroundColor: 'var(--now-soft)',
		color: 'var(--text)',
		boxShadow: '0 0 0 2px var(--now-soft)',
		borderRadius: '3px'
	}
});
