/**
 * CodeMirror 6 setup for the editor spike (P1-07): one cue per document line, a time gutter,
 * the spoken-word highlight, "unsure word" marks, soft wrap, and a filter that keeps every
 * edit inside one cue so each change maps to row-level saves.
 *
 * APIs checked against the type definitions shipped with @codemirror/view 6.43.15 and
 * @codemirror/state 6.7.6 (the versions pinned in package.json).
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
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { UNSURE_BELOW, cueAt, formatTime, spokenTime, wordAt, type Cue } from './transcript.js';

/** One recognised word, tracked through edits so the highlight still finds it. */
export class WordMark extends RangeValue {
	constructor(
		readonly cue: number,
		readonly index: number
	) {
		super();
	}
	eq(other: RangeValue): boolean {
		return other instanceof WordMark && other.cue === this.cue && other.index === this.index;
	}
}

/** The document: cue texts joined by line breaks. Line n (1-based) is cue n - 1. */
export function docText(cues: readonly Cue[]): string {
	return cues.map((c) => c.text).join('\n');
}

function lineStarts(cues: readonly Cue[]): number[] {
	const starts: number[] = [];
	let pos = 0;
	for (const c of cues) {
		starts.push(pos);
		pos += c.text.length + 1;
	}
	return starts;
}

function buildWords(cues: readonly Cue[]): RangeSet<WordMark> {
	const b = new RangeSetBuilder<WordMark>();
	const starts = lineStarts(cues);
	cues.forEach((c, i) => {
		c.words.forEach((w, k) => b.add(starts[i] + w.from, starts[i] + w.to, new WordMark(i, k)));
	});
	return b.finish();
}

const unsureMark = Decoration.mark({ class: 'cm-unsure' });

function buildUnsure(cues: readonly Cue[]): DecorationSet {
	const b = new RangeSetBuilder<Decoration>();
	const starts = lineStarts(cues);
	cues.forEach((c, i) => {
		for (const w of c.words) {
			if (w.probability < UNSURE_BELOW) b.add(starts[i] + w.from, starts[i] + w.to, unsureMark);
		}
	});
	return b.finish();
}

/** Where the spoken word is, or null when nothing is playing yet. */
export interface NowWord {
	cue: number;
	from: number;
	to: number;
}

export const setNow = StateEffect.define<NowWord | null>({
	map: (v, mapping) =>
		v && { cue: v.cue, from: mapping.mapPos(v.from), to: mapping.mapPos(v.to, -1) }
});

const nowMark = Decoration.mark({ class: 'cm-now' });

const nowField = StateField.define<NowWord | null>({
	create: () => null,
	update(value, tr) {
		let next = value;
		if (next && tr.docChanged) {
			next = {
				cue: next.cue,
				from: tr.changes.mapPos(next.from),
				to: tr.changes.mapPos(next.to, -1)
			};
		}
		for (const e of tr.effects) if (e.is(setNow)) next = e.value;
		return next;
	},
	provide: (f) =>
		EditorView.decorations.from(f, (v) =>
			v && v.to > v.from ? Decoration.set([nowMark.range(v.from, v.to)]) : Decoration.none
		)
});

class TimeMarker extends GutterMarker {
	constructor(
		readonly label: string,
		readonly now: boolean
	) {
		super();
		this.elementClass = now ? 'cm-now-time' : '';
	}
	eq(other: GutterMarker): boolean {
		return other instanceof TimeMarker && other.label === this.label && other.now === this.now;
	}
	toDOM(): Node {
		const span = document.createElement('span');
		span.className = 'num';
		span.textContent = this.label;
		return span;
	}
}

export interface CueChange {
	cue: number;
	before: string;
	after: string;
}

export interface TranscriptOptions {
	cues: readonly Cue[];
	/** Called once per transaction with one entry per cue it touched: the row-level save. */
	onCueChanges?: (changes: CueChange[], tr: Transaction) => void;
	/** Play from a time, from the gutter or Alt+Enter. */
	onPlayFrom?: (seconds: number) => void;
	/** Ctrl+Space. */
	onTogglePlay?: () => void;
}

/**
 * Keep every change inside one line, so lines and cues stay one to one. A deletion that
 * crosses a line break is split into per-line deletions that keep the breaks; a pasted line
 * break becomes a space; deleting only a line break (Backspace at the start of a cue) does
 * nothing. Splitting and joining cues are their own commands in Phase 3.
 */
/** Mark a transaction as a deliberate split or join of cues, which the filter lets through. */
export const cueStructure = Annotation.define<boolean>();

export const keepCueBoundaries = EditorState.transactionFilter.of((tr) => {
	if (!tr.docChanged || tr.annotation(cueStructure)) return tr;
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
	const empty = changes.empty;
	const spec: TransactionSpec = {
		changes,
		selection: EditorSelection.cursor(
			empty ? tr.startState.selection.main.head : changes.mapPos(Math.max(0, cursor), -1)
		),
		userEvent: tr.annotation(Transaction.userEvent),
		scrollIntoView: true
	};
	return spec;
});

/** The cue rows one transaction changed, with their text before and after. */
export function cueChangesOf(tr: Transaction): CueChange[] {
	const touched = new Set<number>();
	const doc = tr.startState.doc;
	tr.changes.iterChanges((fromA, toA) => {
		const a = doc.lineAt(fromA).number;
		const b = doc.lineAt(toA).number;
		for (let n = a; n <= b; n++) touched.add(n);
	});
	return [...touched].map((n) => ({
		cue: n - 1,
		before: doc.line(n).text,
		after: tr.state.doc.line(n).text
	}));
}

export interface Transcript {
	extension: Extension;
	doc: string;
	/** Move the spoken-word highlight to time `t`. Returns true when it moved. */
	setTime: (view: EditorView, t: number, follow: boolean) => boolean;
	/** Words and unsure marks, as they stand after edits. */
	words: StateField<RangeSet<WordMark>>;
	unsure: StateField<DecorationSet>;
}

export function transcript(options: TranscriptOptions): Transcript {
	const { cues } = options;
	const words = StateField.define<RangeSet<WordMark>>({
		create: () => buildWords(cues),
		update: (v, tr) => (tr.docChanged ? v.map(tr.changes) : v)
	});
	const unsure = StateField.define<DecorationSet>({
		create: () => buildUnsure(cues),
		update: (v, tr) => (tr.docChanged ? v.map(tr.changes) : v),
		provide: (f) => EditorView.decorations.from(f)
	});

	const markers = cues.map((c) => new TimeMarker(formatTime(c.start), false));
	const nowMarkers = cues.map((c) => new TimeMarker(formatTime(c.start), true));

	const timeGutter = gutter({
		class: 'cm-time-gutter',
		lineMarker(view, line) {
			const n = view.state.doc.lineAt(line.from).number - 1;
			const now = view.state.field(nowField);
			return (now && now.cue === n ? nowMarkers[n] : markers[n]) ?? null;
		},
		lineMarkerChange: (u) => u.startState.field(nowField)?.cue !== u.state.field(nowField)?.cue,
		initialSpacer: () => new TimeMarker('1:30:00', false),
		domEventHandlers: {
			mousedown(view, line) {
				const n = view.state.doc.lineAt(line.from).number - 1;
				options.onPlayFrom?.(cues[n]?.start ?? 0);
				return true;
			}
		}
	});

	function cueOfCursor(state: EditorState): number {
		return state.doc.lineAt(state.selection.main.head).number - 1;
	}

	/** F8 and Shift+F8: move to the next or previous unsure word and say it. */
	function moveToUnsure(dir: 1 | -1) {
		return (view: EditorView): boolean => {
			const set = view.state.field(unsure);
			const head = view.state.selection.main.head;
			const all: { from: number; to: number }[] = [];
			set.between(0, view.state.doc.length, (from, to) => {
				all.push({ from, to });
			});
			if (!all.length) return false;
			let i =
				dir === 1 ? all.findIndex((r) => r.from > head) : all.findLastIndex((r) => r.to < head);
			if (i < 0) i = dir === 1 ? 0 : all.length - 1;
			const r = all[i];
			const cue = view.state.doc.lineAt(r.from).number - 1;
			const word = view.state.sliceDoc(r.from, r.to);
			view.dispatch({
				selection: EditorSelection.range(r.from, r.to),
				scrollIntoView: true,
				effects: EditorView.announce.of(
					`Unsure word ${i + 1} of ${all.length}: ${word}. Line at ${spokenTime(cues[cue]?.start ?? 0)}.`
				)
			});
			return true;
		};
	}

	const keys = keymap.of([
		{
			key: 'Enter',
			run: (view) => {
				view.dispatch({
					effects: EditorView.announce.of('Splitting a line is not part of this test.')
				});
				return true;
			}
		},
		{
			key: 'Alt-Enter',
			run: (view) => {
				const c = cues[cueOfCursor(view.state)];
				if (!c) return false;
				options.onPlayFrom?.(c.start);
				view.dispatch({ effects: EditorView.announce.of(`Playing from ${spokenTime(c.start)}.`) });
				return true;
			}
		},
		{
			key: 'Alt-t',
			run: (view) => {
				const n = cueOfCursor(view.state);
				const c = cues[n];
				if (!c) return false;
				view.dispatch({
					effects: EditorView.announce.of(
						`Line ${n + 1} of ${cues.length}, at ${spokenTime(c.start)}.`
					)
				});
				return true;
			}
		},
		{
			key: 'Mod-Space',
			run: () => {
				options.onTogglePlay?.();
				return true;
			}
		},
		{ key: 'F8', run: moveToUnsure(1) },
		{ key: 'Shift-F8', run: moveToUnsure(-1) },
		...defaultKeymap,
		...historyKeymap
	]);

	const saves = EditorView.updateListener.of((u) => {
		if (!u.docChanged || !options.onCueChanges) return;
		for (const tr of u.transactions) {
			if (tr.docChanged) options.onCueChanges(cueChangesOf(tr), tr);
		}
	});

	function findWord(view: EditorView, t: number): NowWord | null {
		const ci = cueAt(cues, t);
		const cue = cues[ci];
		if (!cue) return null;
		const wi = wordAt(cue, t);
		if (wi < 0) return null;
		const line = view.state.doc.line(ci + 1);
		const found: NowWord[] = [];
		view.state.field(words).between(line.from, line.to, (from, to, v) => {
			if (v.index !== wi) return;
			found.push({ cue: ci, from, to });
			return false;
		});
		return found[0] ?? null;
	}

	function setTime(view: EditorView, t: number, follow: boolean): boolean {
		const next = findWord(view, t);
		const prev = view.state.field(nowField);
		if (prev === next || (prev && next && prev.from === next.from && prev.to === next.to))
			return false;
		const effects: StateEffect<unknown>[] = [setNow.of(next)];
		if (follow && next)
			effects.push(EditorView.scrollIntoView(next.from, { y: 'nearest', yMargin: 80 }));
		view.dispatch({ effects });
		return true;
	}

	const theme = EditorView.theme({
		'&': {
			color: 'var(--text)',
			backgroundColor: 'var(--surface)',
			height: '100%',
			border: '1px solid var(--border-strong)',
			borderRadius: 'var(--r-m)'
		},
		'&.cm-focused': {
			outline: 'var(--ring-width) solid var(--focus)',
			outlineOffset: 'var(--ring-offset)'
		},
		'.cm-scroller': { fontFamily: 'var(--font-read)', lineHeight: '1.75' },
		'.cm-content': {
			fontSize: '1.16rem',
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
			fontFamily: 'var(--font-ui)',
			fontSize: 'var(--fs-sm)',
			lineHeight: 'calc(1.16rem * 1.75)',
			padding: '0.15rem var(--space-2) 0 var(--space-3)',
			textAlign: 'right',
			cursor: 'pointer'
		},
		'.cm-time-gutter .cm-gutterElement:hover': {
			color: 'var(--accent-ink)',
			textDecoration: 'underline'
		},
		'.cm-time-gutter .cm-now-time': { color: 'var(--text)', fontWeight: '600' },
		'.cm-unsure': {
			textDecoration: 'underline dotted var(--warn)',
			textDecorationThickness: '2px',
			textUnderlineOffset: '4px'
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

	return {
		doc: docText(cues),
		words,
		unsure,
		setTime,
		extension: [
			history(),
			keys,
			words,
			unsure,
			nowField,
			keepCueBoundaries,
			timeGutter,
			saves,
			EditorView.lineWrapping,
			EditorView.contentAttributes.of({
				'aria-label': 'Transcript',
				// Already focusable as contenteditable; said outright so axe's
				// scrollable-region check sees the scroller holds a focusable element.
				tabindex: '0',
				spellcheck: 'true',
				lang: 'en'
			}),
			theme
		]
	};
}
