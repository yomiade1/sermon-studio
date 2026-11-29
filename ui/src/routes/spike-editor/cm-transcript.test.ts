import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { cueChangesOf, cueStructure, transcript } from './cm-transcript.js';
import { makeTranscript, cueAt, wordAt } from './transcript.js';

const cues = makeTranscript(20);

function setup() {
	const tx = transcript({ cues });
	return { tx, state: EditorState.create({ doc: tx.doc, extensions: tx.extension }) };
}

describe('synthetic transcript', () => {
	it('is repeatable and in time order', () => {
		expect(makeTranscript(20)).toEqual(cues);
		for (let i = 1; i < cues.length; i++) expect(cues[i].start).toBeGreaterThan(cues[i - 1].end);
		expect(makeTranscript(1500)).toHaveLength(1500);
	});

	it('finds the cue and word at a time', () => {
		const c = cues[3];
		expect(cueAt(cues, c.words[2].start + 0.01)).toBe(3);
		expect(wordAt(c, c.words[2].start + 0.01)).toBe(2);
		expect(cueAt(cues, 0)).toBe(-1);
	});
});

describe('row-level changes', () => {
	it('typing in one cue changes one row', () => {
		const { state } = setup();
		const line = state.doc.line(6);
		const tr = state.update({ changes: { from: line.to, insert: '!' }, userEvent: 'input.type' });
		expect(cueChangesOf(tr)).toEqual([{ cue: 5, before: cues[5].text, after: `${cues[5].text}!` }]);
	});

	it('a deletion across cues keeps the line breaks and changes each row it touched', () => {
		const { state } = setup();
		const a = state.doc.line(3);
		const b = state.doc.line(5);
		const tr = state.update({ changes: { from: a.from + 2, to: b.from + 3 }, userEvent: 'delete' });
		expect(tr.state.doc.lines).toBe(20);
		expect(cueChangesOf(tr).map((c) => c.cue)).toEqual([2, 3, 4]);
		expect(tr.state.doc.line(3).text).toBe(cues[2].text.slice(0, 2));
		expect(tr.state.doc.line(4).text).toBe('');
		expect(tr.state.doc.line(5).text).toBe(cues[4].text.slice(3));
	});

	it('a typed or pasted line break becomes a space', () => {
		const { state } = setup();
		const line = state.doc.line(2);
		const tr = state.update({
			changes: { from: line.to, insert: ' a\nb' },
			userEvent: 'input.paste'
		});
		expect(tr.state.doc.lines).toBe(20);
		expect(tr.state.doc.line(2).text).toBe(`${cues[1].text} a b`);
	});

	it('deleting only the break between cues does nothing', () => {
		const { state } = setup();
		const line = state.doc.line(4);
		const tr = state.update({
			changes: { from: line.from - 1, to: line.from },
			userEvent: 'delete'
		});
		expect(tr.docChanged).toBe(false);
	});

	it('a deliberate split passes the filter', () => {
		const { state } = setup();
		const line = state.doc.line(4);
		const tr = state.update({
			changes: { from: line.from + 5, insert: '\n' },
			annotations: cueStructure.of(true)
		});
		expect(tr.state.doc.lines).toBe(21);
	});

	it('word marks follow an edit before them', () => {
		const { tx, state } = setup();
		const line = state.doc.line(3);
		const tr = state.update({ changes: { from: line.from, insert: 'Yes, ' } });
		const found: string[] = [];
		tr.state.field(tx.words).between(line.from, line.from + 200, (from, to, v) => {
			if (v.cue === 2 && v.index === 0) found.push(tr.state.sliceDoc(from, to));
		});
		expect(found).toEqual([cues[2].text.split(' ')[0]]);
	});
});
