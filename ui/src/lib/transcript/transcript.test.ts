/**
 * The Transcript page's logic without a browser: find as the core finds,
 * the words for Undo and Redo, the playing line, saving row by row with at
 * most one save on its way, and the editor's line rules and word marks.
 */
import { EditorState, Transaction } from '@codemirror/state';
import { describe, expect, it, vi } from 'vitest';
import type { EditOutcome_Serialize as EditOutcome, LineEdit } from '../bindings';
import {
	fromCore,
	knownWord,
	lineChangesOf,
	lineUpdates,
	setAllSpelling,
	sortOf,
	transcriptEditor,
	type EditorLine
} from './editor';
import { countWords, findIn, lineAt, parseClock, stepLabel } from './model';
import { Saver, UNSAVED_AFTER, type SendResult } from './saving';

describe('find', () => {
	const find = (text: string, f: string, matchCase = false, wholeWord = true) =>
		findIn(text, { text: f, matchCase, wholeWord }).map(([a, b]) => text.slice(a, b));

	it('finds the text as typed, any capitals, whole words by default', () => {
		expect(find('Grace, grace and GRACE; graceful', 'grace')).toEqual(['Grace', 'grace', 'GRACE']);
		expect(find('Grace, grace and GRACE; graceful', 'grace', true)).toEqual(['grace']);
		expect(find('graceful grace', 'grace', false, false)).toEqual(['grace', 'grace']);
		expect(find('a.b a.b', 'a.b')).toEqual(['a.b', 'a.b']);
		expect(find('anything', '')).toEqual([]);
	});

	it('counts UTF-16 places past letters outside the basic plane, and folds as Python', () => {
		const text = '𝒜 café CAFÉ ſun';
		expect(findIn(text, { text: 'café', matchCase: false, wholeWord: true })).toEqual([
			[3, 7],
			[8, 12]
		]);
		expect(find('ſun sun', 'SUN')).toEqual(['ſun', 'sun']);
	});

	it('does not overlap matches', () => {
		expect(find('aaaa', 'aa', false, false)).toEqual(['aa', 'aa']);
	});
});

describe('the page’s words and numbers', () => {
	it('says what Undo and Redo do', () => {
		expect(stepLabel('Undo', 'typing')).toBe('Undo typing');
		expect(stepLabel('Redo', 'replace')).toBe('Redo Replace all');
		expect(stepLabel('Undo', 'goBack')).toBe('Undo going back to a version');
		expect(stepLabel('Undo', 'review')).toBe('Undo checking');
		expect(stepLabel('Undo', null)).toBe('Undo');
	});

	it('reads found-line times and finds the line at a time', () => {
		expect(parseClock('12:34')).toBe(754_000);
		expect(parseClock('1:02:03')).toBe(3_723_000);
		expect(parseClock('soon')).toBeNull();
		expect(lineAt([0, 1000, 5000], 999)).toBe(0);
		expect(lineAt([0, 1000, 5000], 5000)).toBe(2);
		expect(lineAt([1000], 10)).toBe(-1);
		expect(countWords(['  two words ', 'three more words', ''])).toBe(5);
	});
});

const ok = (lines: { id: number; text: string }[] = []): SendResult => ({
	status: 'ok',
	data: {
		lines: lines.map((l) => ({ ...l, words: [], misspelt: null })),
		history: { undo: 'typing', redo: null }
	}
});

function saverWith(send: (edits: LineEdit[]) => Promise<SendResult>) {
	const states: string[] = [];
	const saved: EditOutcome[] = [];
	const failed: string[] = [];
	const timers: (() => void)[] = [];
	const saver = new Saver({
		send: (_sort, edits) => send(edits),
		onSaved: (o) => saved.push(o),
		onFailed: (m) => failed.push(m),
		onState: (s) => states.push(s),
		setTimer: (fn) => timers.push(fn),
		clearTimer: () => {}
	});
	return { saver, states, saved, failed, timers };
}

describe('saving', () => {
	it('sends each change at once, one save at a time, typing in a line joining the next', async () => {
		const sent: LineEdit[][] = [];
		let release: (() => void) | null = null;
		const { saver, saved } = saverWith(
			(edits) =>
				new Promise((done) => {
					sent.push(edits.map((e) => ({ ...e })));
					release = () => done(ok());
				})
		);
		saver.push('typing', [{ id: 1, before: 'a', after: 'ab' }]);
		expect(sent).toHaveLength(1);
		// While it is on its way, more typing in the same line waits as one save.
		saver.push('typing', [{ id: 1, before: 'ab', after: 'abc' }]);
		saver.push('typing', [{ id: 1, before: 'abc', after: 'abcd' }]);
		// A paste is its own save, after them.
		saver.push('edit', [{ id: 2, before: 'x', after: 'xy' }]);
		expect(sent).toHaveLength(1);
		release!();
		await vi.waitFor(() => expect(sent).toHaveLength(2));
		expect(sent[1]).toEqual([{ id: 1, before: 'ab', after: 'abcd' }]);
		release!();
		await vi.waitFor(() => expect(sent).toHaveLength(3));
		expect(sent[2]).toEqual([{ id: 2, before: 'x', after: 'xy' }]);
		release!();
		await saver.flush();
		expect(saved).toHaveLength(3);
		expect(saver.idle).toBe(true);
	});

	it('shows Unsaved changes only when a save waits, and Changes not saved when one fails', async () => {
		let answer: (r: SendResult) => void = () => {};
		const { saver, states, failed, timers } = saverWith(
			() => new Promise((done) => (answer = done))
		);
		saver.push('typing', [{ id: 1, before: 'a', after: 'b' }]);
		expect(states).toEqual([]);
		// The wait passes with the save still on its way.
		timers.forEach((t) => t());
		expect(states).toEqual(['unsaved']);
		answer(ok());
		await saver.flush();
		expect(states).toEqual(['unsaved', 'saved']);
		saver.push('typing', [{ id: 1, before: 'b', after: 'c' }]);
		saver.push('typing', [{ id: 1, before: 'c', after: 'd' }]);
		answer({ status: 'error', error: { kind: 'unavailable', message: 'The disk is full.' } });
		await saver.flush();
		expect(failed).toEqual(['The disk is full.']);
		expect(states.at(-1)).toBe('failed');
		expect(saver.idle).toBe(true);
		expect(UNSAVED_AFTER).toBeGreaterThan(100);
	});

	it('sends nothing for a change that was undone before it went', async () => {
		const sent: LineEdit[][] = [];
		let release: () => void = () => {};
		const { saver } = saverWith(
			(edits) =>
				new Promise((done) => {
					sent.push(edits);
					release = () => done(ok());
				})
		);
		saver.push('typing', [{ id: 1, before: 'a', after: 'ab' }]);
		saver.push('typing', [{ id: 1, before: 'ab', after: 'abc' }]);
		saver.push('typing', [{ id: 1, before: 'abc', after: 'ab' }]);
		release();
		await saver.flush();
		expect(sent).toHaveLength(1);
	});
});

const LINES: EditorLine[] = [
	{
		start: 0,
		text: 'Grace and peace',
		words: [
			{ from: 0, to: 5, start: 0, play: 0, unsure: false },
			{ from: 6, to: 9, start: 300, play: 300, unsure: false },
			{ from: 10, to: 15, start: 600, play: 600, unsure: true }
		]
	},
	{ start: 2000, text: 'to you all', words: [] },
	{ start: 4000, text: 'Amen recieve', words: [] }
];

function stateWith() {
	const ed = transcriptEditor({ lines: LINES, readOnly: false, label: 'Transcript', hooks: {} });
	return { ed, state: EditorState.create({ doc: ed.doc, extensions: ed.extension }) };
}

describe('the editor', () => {
	it('keeps one document line for each line: breaks become spaces, deletions stay in lines', () => {
		const { state } = stateWith();
		const typed = state.update({ changes: { from: 5, insert: '\nnew' }, userEvent: 'input.type' });
		expect(typed.state.doc.lines).toBe(3);
		expect(typed.state.doc.line(1).text).toBe('Grace new and peace');
		// Deleting from inside line 1 to inside line 3 empties line 2 and keeps both breaks.
		const cut = state.update({ changes: { from: 6, to: 30 }, userEvent: 'delete.cut' });
		expect(cut.state.doc.lines).toBe(3);
		const changes = lineChangesOf(cut);
		expect(changes.map((c) => c.index)).toEqual([0, 1, 2]);
		expect(changes[1]).toEqual({ index: 1, before: 'to you all', after: '' });
		expect(sortOf(cut, changes.length)).toBe('edit');
		// Backspace at the start of a line does nothing.
		const joined = state.update({ changes: { from: 15, to: 16 }, userEvent: 'delete.backward' });
		expect(joined.state.doc.toString()).toBe(state.doc.toString());
	});

	it('calls typing in one line typing, and a paste an edit', () => {
		const { state } = stateWith();
		const typed = state.update({ changes: { from: 0, insert: 'x' }, userEvent: 'input.type' });
		expect(sortOf(typed, lineChangesOf(typed).length)).toBe('typing');
		const pasted = state.update({ changes: { from: 0, insert: 'x' }, userEvent: 'input.paste' });
		expect(sortOf(pasted, 1)).toBe('edit');
		const core = state.update({
			changes: { from: 0, to: 5, insert: 'Mercy' },
			annotations: [fromCore.of(true), Transaction.addToHistory.of(false)]
		});
		expect(core.annotation(fromCore)).toBe(true);
	});

	it('maps word marks through typing and takes the core’s words for a line', () => {
		const { ed, state } = stateWith();
		const typed = state.update({ changes: { from: 0, insert: 'Oh ' } }).state;
		const marks: [number, number, number | null][] = [];
		typed.field(ed.words).between(0, typed.doc.line(1).to, (a, b, m) => {
			marks.push([a, b, m.start]);
		});
		expect(marks).toEqual([
			[3, 8, 0],
			[9, 12, 300],
			[13, 18, 600]
		]);
		expect(typed.field(ed.unsure).size).toBe(1);
		const updated = typed.update({
			effects: lineUpdates(typed, [
				{
					index: 0,
					text: 'Oh Grace and peace',
					words: [{ from: 0, to: 2, start: null, play: 0, unsure: false }],
					misspelt: [{ from: 0, to: 2 }]
				},
				// A line that changed since is left as it is.
				{ index: 1, text: 'not this', words: [], misspelt: [] }
			])
		}).state;
		expect(updated.field(ed.words).size).toBe(1);
		expect(updated.field(ed.unsure).size).toBe(0);
		expect(updated.field(ed.misspelt).size).toBe(1);
	});

	it('marks misspelt words, and drops a word added to the dictionary everywhere', () => {
		const { ed, state } = stateWith();
		const marked = state.update({
			effects: setAllSpelling.of([
				{ index: 2, spans: [{ from: 5, to: 12 }] },
				{ index: 0, spans: [{ from: 0, to: 5 }] }
			])
		}).state;
		expect(marked.field(ed.misspelt).size).toBe(2);
		expect(ed.wordAt(marked, 7)?.mark.start).toBe(300);
		const known = marked.update({ effects: knownWord.of('RECIEVE') }).state;
		expect(known.field(ed.misspelt).size).toBe(1);
	});
});
