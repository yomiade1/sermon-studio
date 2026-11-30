/** The line the transcript editor's cursor is in, as Lines and timings needs it. */
import type { EditorState } from '@codemirror/state';
import type { LineTarget } from './cues.svelte';

/**
 * `ids` and `times` give each line's id and times by its place; the
 * editor's text gives its words. Null when the editor has no lines.
 */
export function targetOf(
	state: EditorState,
	ids: readonly number[],
	times: (index: number) => { start: number; end: number } | undefined
): LineTarget | null {
	const sel = state.selection.main;
	const line = state.doc.lineAt(sel.head);
	const index = line.number - 1;
	const id = ids[index];
	const t = times(index);
	if (id === undefined || !t) return null;
	const first = state.doc.lineAt(sel.from).number - 1;
	const last = state.doc.lineAt(sel.to).number - 1;
	return {
		id,
		index,
		start: t.start,
		end: t.end,
		text: line.text,
		at: sel.head - line.from,
		next: ids[index + 1] ?? null,
		selected: last > first ? ids.slice(first, last + 1) : []
	};
}
