// @vitest-environment jsdom
import { EditorSelection, EditorState } from '@codemirror/state';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { CuesFlow, type CuesOutcome, type LineAction, type LineTarget } from './cues.svelte';
import { fakeCues, NOT_INCLUDED, sampleHost, TURNED_OFF } from './fake';
import LinesPanel from './LinesPanel.svelte';
import { targetOf } from './target';
import { parseTime, timeText } from './times';

function target(index: number, at = 0, selected: number[] = []): LineTarget {
	const host = sampleHost();
	const line = host.lines[index];
	return {
		id: line.id,
		index,
		start: line.start,
		end: line.end,
		text: line.text,
		at,
		next: host.lines[index + 1]?.id ?? null,
		selected
	};
}

async function opened(t: LineTarget | null = target(1), wording?: 'off' | 'missing' | 'ready') {
	const host = sampleHost();
	const core = fakeCues(host);
	if (wording) core.control.wording = wording;
	const flow = new CuesFlow(core.commands);
	const onchanged =
		vi.fn<(outcome: CuesOutcome, action: LineAction | 'tidy' | 'suggest') => void>();
	const onclose = vi.fn();
	const user = userEvent.setup();
	const rendered = render(LinesPanel, { props: { cut: 7, target: t, flow, onchanged, onclose } });
	await vi.waitFor(() => expect(flow.view).not.toBeNull());
	return { host, core, flow, onchanged, onclose, user, rendered };
}

const button = (name: string | RegExp) => screen.getByRole('button', { name });

describe('times', () => {
	it('reads and writes minutes and seconds', () => {
		expect(timeText(0)).toBe('0:00');
		expect(timeText(62_350)).toBe('1:02.35');
		expect(timeText(3_723_500)).toBe('1:02:03.5');
		expect(parseTime('1:02.35')).toBe(62_350);
		expect(parseTime(' 75.5 ')).toBe(75_500);
		expect(parseTime('1:02:03.5')).toBe(3_723_500);
		for (const bad of ['', '1:60', 'one', '1:2:3:4', '1.2.3', '-1', '1:02.1234'])
			expect(parseTime(bad), bad).toBeNull();
		for (const ms of [0, 999, 61_001, 3_600_000, 5_025_120])
			expect(parseTime(timeText(ms))).toBe(ms);
	});
});

describe('targetOf', () => {
	const state = (anchor: number, head = anchor) =>
		EditorState.create({
			doc: 'one two\nthree 😀 four\nfive',
			selection: EditorSelection.single(anchor, head)
		});
	const times = (i: number) =>
		[
			{ start: 0, end: 1 },
			{ start: 1, end: 2 },
			{ start: 2, end: 3 }
		][i];

	it('gives the line the cursor is in, the place in UTF-16 units and the next line', () => {
		const t = targetOf(state(8 + 9), [10, 11, 12], times);
		expect(t).toEqual({
			id: 11,
			index: 1,
			start: 1,
			end: 2,
			text: 'three 😀 four',
			at: 9,
			next: 12,
			selected: []
		});
		expect(targetOf(state(22), [10, 11, 12], times)?.next).toBeNull();
	});

	it('lists the lines a selection spans', () => {
		expect(targetOf(state(2, 10), [10, 11, 12], times)?.selected).toEqual([10, 11]);
		expect(targetOf(state(0), [], times)).toBeNull();
	});
});

describe('Lines and timings', () => {
	it('shows the line the cursor is in, with its times, and has no axe problems', async () => {
		await opened();
		expect(screen.getByRole('heading', { name: 'Lines and timings', level: 2 })).toBeTruthy();
		expect(screen.getByText('Line 2, from 0:04 to 0:08')).toBeTruthy();
		expect(screen.getByText('Where you go, I will go.')).toBeTruthy();
		expect((screen.getAllByLabelText('Start')[0] as HTMLInputElement).value).toBe('0:04');
		expect((screen.getAllByLabelText('End')[0] as HTMLInputElement).value).toBe('0:08');
		expect(screen.getByText(TURNED_OFF)).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('changes the times, and refuses times it cannot read without sending them', async () => {
		const { user, core, onchanged, host, flow } = await opened();
		const start = screen.getAllByLabelText('Start')[0];
		await user.clear(start);
		await user.type(start, 'soon');
		await user.click(button('Change times'));
		expect(screen.getByText('Type a time such as 1:02.5.')).toBeTruthy();
		expect(start.getAttribute('aria-invalid')).toBe('true');
		expect(document.activeElement).toBe(start);
		expect(core.control.actions).toEqual([]);
		await user.clear(start);
		// Enter in a field sends the form.
		await user.type(start, '0:04.5{Enter}');
		await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
		expect(core.control.actions).toEqual([
			{ kind: 'retime', line: 2, startMs: 4_500, endMs: 8_000 }
		]);
		expect(host.lines[1].start).toBe(4_500);
		expect(flow.message).toBe("Changed the line's times.");
		expect(onchanged.mock.calls[0][0].history.undo).toBe('lines');
	});

	it('says why a change was refused, and changes nothing', async () => {
		const { user, host } = await opened();
		const end = screen.getAllByLabelText('End')[0];
		await user.clear(end);
		await user.type(end, '0:03');
		await user.click(button('Change times'));
		const alert = await screen.findByRole('alert');
		expect(alert.textContent).toContain('The end time must come after the start time.');
		expect(host.lines[1].end).toBe(8_000);
		await expectNoAxeViolations();
	});

	it('joins with the next line, or the lines selected', async () => {
		const { user, host } = await opened();
		await user.click(button('Join with next line'));
		await vi.waitFor(() => expect(host.lines).toHaveLength(3));
		expect(host.lines[1].text).toBe(
			'Where you go, I will go. Faithfulness shows up day after day.'
		);
		expect(host.lines[1]).toMatchObject({ start: 4_000, end: 12_000 });

		const many = await opened(target(0, 0, [1, 2, 3]));
		await many.user.click(screen.getAllByRole('button', { name: 'Join 3 selected lines' })[0]);
		await vi.waitFor(() => expect(many.host.lines).toHaveLength(2));
	});

	it('cannot join the last line with a next one', async () => {
		await opened(target(3));
		expect((button('Join with next line') as HTMLButtonElement).disabled).toBe(true);
	});

	it('splits at the cursor only between words', async () => {
		const at = 'Where you go,'.length;
		const { user, host, onchanged } = await opened(target(1, at));
		await user.click(button('Split at the cursor'));
		await vi.waitFor(() => expect(host.lines).toHaveLength(5));
		expect(host.lines.slice(1, 3).map((l) => l.text)).toEqual(['Where you go,', 'I will go.']);
		expect(onchanged.mock.calls[0][0].line).toBe(host.lines[2].id);
	});

	it('cannot split at either end of the line', async () => {
		await opened(target(1, 0));
		expect((button('Split at the cursor') as HTMLButtonElement).disabled).toBe(true);
	});

	it('removes a line, and says Undo brings it back', async () => {
		const { user, host, flow } = await opened();
		await user.click(button('Remove line'));
		await vi.waitFor(() => expect(host.lines).toHaveLength(3));
		expect(flow.message).toBe('Removed 1 line. Undo brings it back.');
		expect(host.history().undo).toBe('lines');
	});

	it('adds a line, with each missing part named and focused first', async () => {
		const { user, host, core } = await opened();
		await user.click(button('Add line'));
		expect(screen.getAllByText('Type a time such as 1:02.5.')).toHaveLength(2);
		expect(screen.getByText('Type the words for the new line.')).toBeTruthy();
		expect(document.activeElement?.id).toMatch(/-add-start$/);
		expect(core.control.actions).toEqual([]);
		await user.click(button('Use the time after this line'));
		await user.type(screen.getByLabelText('Words'), 'Let us pray.');
		await user.click(button('Add line'));
		await vi.waitFor(() => expect(host.lines).toHaveLength(5));
		// After the last line that starts at or before it, as the core places it.
		expect(host.lines[3]).toMatchObject({ start: 8_000, end: 10_000, text: 'Let us pray.' });
		expect(screen.getByLabelText<HTMLInputElement>('Words').value).toBe('');
	});

	it('tidies hand-shaped paragraphs once', async () => {
		const { user, onchanged } = await opened();
		expect(screen.getByText(/shaped by hand in version 1\.1\.1/)).toBeTruthy();
		await user.click(button('Tidy paragraphs'));
		await screen.findByText('The paragraphs are made from the lines. There is nothing to tidy.');
		expect(onchanged.mock.calls[0][1]).toBe('tidy');
		expect(onchanged.mock.calls[0][0].history.undo).toBe('tidy');
	});

	it('says why wording suggestions are not available', async () => {
		await opened(target(1), 'missing');
		expect(screen.getByText(NOT_INCLUDED)).toBeTruthy();
		expect(screen.queryByRole('button', { name: 'Suggest tidier wording' })).toBeNull();
	});

	it('asks for a wording suggestion, which goes to Passages to check, and can be stopped', async () => {
		const { user, core, flow, onchanged, host } = await opened(target(3), 'ready');
		await user.click(button('Suggest tidier wording'));
		await vi.waitFor(() => expect(onchanged).toHaveBeenCalledTimes(1));
		expect(core.control.suggested).toEqual([4]);
		expect(onchanged.mock.calls[0][1]).toBe('suggest');
		expect(flow.message).toMatch(/added to Passages to check/);
		// No words changed.
		expect(host.lines[3].text).toBe('So we gonna keep showing up.');

		core.control.suggestDelay = 5_000;
		await user.click(button('Suggest tidier wording'));
		expect(await screen.findByText('Making a suggestion…')).toBeTruthy();
		await expectNoAxeViolations();
		await user.click(button('Stop'));
		const alert = await screen.findByRole('alert');
		expect(alert.textContent).toContain('Stopped. No suggestion was made.');
		expect(core.control.suggested).toEqual([4]);
	});

	it('asks for the cursor when no line is chosen, and closes', async () => {
		const { user, onclose } = await opened(null);
		expect(screen.getByText('Put the cursor in a line of the transcript.')).toBeTruthy();
		await user.click(button('Close lines and timings'));
		expect(onclose).toHaveBeenCalled();
	});

	it('is used with the keyboard alone', async () => {
		const { user, host } = await opened(target(0));
		// From the close button, Tab reaches the times and the line buttons in order.
		button('Close lines and timings').focus();
		await user.tab();
		expect(document.activeElement).toBe(screen.getAllByLabelText('Start')[0]);
		await user.tab();
		expect(document.activeElement).toBe(screen.getAllByLabelText('End')[0]);
		await user.tab();
		expect(document.activeElement).toBe(button('Change times'));
		await user.tab();
		expect(document.activeElement).toBe(button('Join with next line'));
		await user.keyboard('{Enter}');
		await vi.waitFor(() => expect(host.lines).toHaveLength(3));
	});
});
