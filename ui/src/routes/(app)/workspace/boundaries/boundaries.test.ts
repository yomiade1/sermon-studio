import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '#lib/components/axe.js';
import type { Section, SectionChange_Serialize as SectionChange } from '#lib/bindings.js';
import { BoundariesState, type BoundariesCommands } from './boundaries.svelte';
import CloseUp from './CloseUp.svelte';
import HeardTable from './HeardTable.svelte';
import LinePicker from './LinePicker.svelte';
import SuggestionNote from './SuggestionNote.svelte';
import { fieldTime, lengthWords, readTime } from './time';
import { edgeHints, wordsNear } from './words';

const ok = <T>(data: T) => ({ status: 'ok' as const, data });

function section(extra: Partial<Section> = {}): Section {
	return {
		id: 'cut_1',
		name: 'Main Sermon',
		startMs: 60_000,
		endMs: 540_000,
		approved: false,
		edited: false,
		lines: 0,
		hiddenLines: 0,
		textToUpdate: false,
		...extra
	};
}

function change(done: boolean, sections: Section[], message: string | null = null, ask = false) {
	return Promise.resolve(ok({ done, message, ask, sections } satisfies SectionChange));
}

type C = BoundariesCommands;

function source(sections: Section[] = [section()]) {
	return {
		boundariesOpen: vi.fn<C['boundariesOpen']>(() =>
			Promise.resolve(
				ok({
					durationMs: 600_000,
					suggestion: null,
					parts: [],
					guesses: [],
					lines: [],
					sections,
					open: 'cut_1'
				})
			)
		),
		cutSetBounds: vi.fn<C['cutSetBounds']>((_id, cut, startMs, endMs) =>
			change(true, [section({ id: cut, startMs, endMs })])
		),
		cutApprove: vi.fn<C['cutApprove']>(() => change(true, [section({ approved: true })])),
		cutAdd: vi.fn<C['cutAdd']>(() =>
			change(true, [section(), section({ id: 'cut_2', name: 'Section 2' })])
		),
		cutRename: vi.fn<C['cutRename']>((_id, _cut, name) => change(true, [section({ name })])),
		cutDelete: vi.fn<C['cutDelete']>(() => change(true, [section()]))
	};
}

describe('times', () => {
	it('shows and reads times as 1.1.1 does', () => {
		expect(fieldTime(1_512_000)).toBe('00:25:12');
		expect(fieldTime(1_512_500)).toBe('00:25:12.500');
		expect(readTime('00:25:12.500')).toEqual({ ms: 1_512_500 });
		expect(readTime('25:12')).toEqual({ ms: 1_512_000 });
		expect(readTime('90')).toEqual({ ms: 90_000 });
		expect(readTime('1:02:03,5')).toEqual({ ms: 3_723_500 });
		expect(readTime('one hour')).toEqual({ problem: 'Use numbers only, like 00:32:10.' });
		expect(readTime('00:61:00')).toEqual({ problem: 'Minutes and seconds must be under 60.' });
		expect(readTime(' ')).toEqual({ problem: 'Type a time, like 00:32:10.' });
		expect(lengthWords(48 * 60_000)).toBe('48 minutes');
		expect(lengthWords(3_723_000)).toBe('1 hour 2 minutes 3 seconds');
	});
});

describe('words near a boundary', () => {
	const lines = [
		{ startMs: 0, endMs: 4000, text: 'one two three four', words: [] },
		{ startMs: 10_000, endMs: 12_000, text: 'five six', words: [] },
		{ startMs: 100_000, endMs: 101_000, text: 'far away', words: [] }
	];
	it('without word times (1.1.1), spreads words across their line, as a guess', () => {
		const near = wordsNear(lines, 10_500);
		expect(near.before.map((w) => w.text)).toEqual(['one', 'two', 'three', 'four', 'five']);
		expect(near.after.map((w) => [w.text, w.timeMs, w.endMs])).toEqual([['six', 11_000, 12_000]]);
		expect(near.exact).toBe(false);
	});
	it('uses the true word times where recognition kept them', () => {
		const timed = [
			{
				startMs: 10_000,
				endMs: 12_000,
				text: 'five six',
				words: [
					{ startMs: 10_100, endMs: 10_300, text: 'five' },
					{ startMs: 11_600, endMs: 11_900, text: 'six' }
				]
			}
		];
		const near = wordsNear(timed, 10_500);
		expect(near.before.map((w) => [w.text, w.timeMs, w.endMs])).toEqual([['five', 10_100, 10_300]]);
		expect(near.after.map((w) => [w.text, w.timeMs, w.endMs])).toEqual([['six', 11_600, 11_900]]);
		expect(near.exact).toBe(true);
		// Mixed: one line with times, one without, is a guess.
		expect(wordsNear([lines[0], ...timed], 10_500).exact).toBe(false);
	});
	it('says what was heard just outside the section', () => {
		expect(edgeHints(lines, 10_000, 50_000)).toEqual({
			start: 'Just before: “one two three four”',
			end: 'Just after: “far away”'
		});
		expect(edgeHints([], 0, 1).start).toBe('Nothing was heard just before the start.');
	});
});

describe('BoundariesState', () => {
	it('sends moves in order and keeps what the core saved', async () => {
		const s = source();
		const reports: string[] = [];
		const state = new BoundariesState(s, (r) => reports.push(r));
		await state.load('s1');
		expect(state.current?.id).toBe('cut_1');
		const first = state.setBounds(61_000, 540_000);
		expect(state.current?.startMs).toBe(61_000);
		const second = state.setBounds(60_000, 540_000);
		expect(await first).toBe(true);
		expect(await second).toBe(true);
		expect(s.cutSetBounds.mock.calls.map((c) => c[2])).toEqual([61_000, 60_000]);
		expect(state.current?.startMs).toBe(60_000);
		expect(reports.at(-1)).toBe('saved');
	});

	it('asks before moving a corrected section, once, and puts it back on no', async () => {
		const s = source([section({ edited: true })]);
		s.cutSetBounds.mockImplementation((_id, _cut, startMs, endMs, confirmed) =>
			confirmed
				? change(true, [section({ edited: true, startMs, endMs })])
				: change(false, [section({ edited: true })], 'You corrected it.', true)
		);
		const state = new BoundariesState(s);
		await state.load('s1');
		const no = state.setBounds(61_000, 540_000);
		await vi.waitFor(() => expect(state.ask?.kind).toBe('move'));
		state.ask?.answer(false);
		expect(await no).toBe(false);
		expect(state.current?.startMs).toBe(60_000);

		const yes = state.setBounds(61_000, 540_000);
		await vi.waitFor(() => expect(state.ask).not.toBeNull());
		state.ask?.answer(true);
		expect(await yes).toBe(true);
		expect(state.current?.startMs).toBe(61_000);
		// Not asked again on this visit.
		await state.setBounds(60_000, 540_000);
		expect(state.ask).toBeNull();
		expect(s.cutSetBounds.mock.calls.at(-1)?.[4]).toBe(true);
	});

	it('says why when approval cannot proceed', async () => {
		const s = source();
		s.cutApprove.mockReturnValueOnce(
			change(false, [section()], 'This recording is being processed.')
		);
		const state = new BoundariesState(s);
		await state.load('s1');
		expect(await state.approve()).toBe(false);
		expect(state.allApproved).toBe(false);
		expect(state.said).toEqual({ tone: 'problem', text: 'This recording is being processed.' });
		expect(await state.approve()).toBe(true);
		expect(state.said?.tone).toBe('done');
		expect(state.current?.approved).toBe(true);
		// The only section: the page goes on to Transcript.
		expect(state.allApproved).toBe(true);
	});

	it('with another section to check, approving shows it next and stays', async () => {
		const two = [section(), section({ id: 'cut_2', name: 'Section 2' })];
		const s = source(two);
		s.cutApprove.mockReturnValueOnce(change(true, [section({ approved: true }), two[1]]));
		const state = new BoundariesState(s);
		await state.load('s1');
		expect(await state.approve()).toBe(true);
		expect(state.allApproved).toBe(false);
		expect(state.current?.id).toBe('cut_2');
		expect(state.said?.text).toBe(
			'Main Sermon is approved. Its transcript is being written. Now check Section 2.'
		);
	});

	it('a refused move goes back to what the core has', async () => {
		const s = source();
		s.cutSetBounds.mockReturnValueOnce(
			change(false, [section()], 'The end must be before the recording ends.')
		);
		const state = new BoundariesState(s);
		await state.load('s1');
		expect(await state.setBounds(60_000, 700_000)).toBe(false);
		expect(state.current?.endMs).toBe(540_000);
		expect(state.said?.text).toBe('The end must be before the recording ends.');
	});

	it('adds, renames and deletes sections', async () => {
		const s = source();
		const state = new BoundariesState(s);
		await state.load('s1');
		await state.add();
		expect(state.current?.id).toBe('cut_2');
		await state.rename('Evening');
		expect(s.cutRename).toHaveBeenCalledWith('s1', 'cut_2', 'Evening');
		const gone = await state.remove();
		expect(gone?.id).toBe('cut_1');
		expect(state.current?.id).toBe('cut_1');
	});
});

describe('components', () => {
	beforeEach(() => {
		vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
		// jsdom has no layout: `bind:clientWidth` needs a ResizeObserver.
		vi.stubGlobal(
			'ResizeObserver',
			class {
				observe() {}
				unobserve() {}
				disconnect() {}
			}
		);
	});
	afterEach(() => {
		vi.restoreAllMocks();
		vi.unstubAllGlobals();
	});

	it('the close-up moves by ±1 second, by typed time and by word, by keyboard', async () => {
		const onmove = vi.fn();
		const onlisten = vi.fn();
		render(CloseUp, {
			edge: 'start',
			startMs: 60_000,
			endMs: 540_000,
			durationMs: 600_000,
			lines: [{ startMs: 58_000, endMs: 62_000, text: 'turn to Ruth', words: [] }],
			loadPeaks: () => Promise.resolve(null),
			hint: 'Just before: “x”',
			onmove,
			onlisten
		});
		const user = userEvent.setup();
		await user.click(screen.getByRole('button', { name: 'Start: 1 second later' }));
		expect(onmove).toHaveBeenLastCalledWith(61_000);
		const box = screen.getByRole('textbox', { name: /Start time/ });
		await user.clear(box);
		await user.type(box, '00:01:05{Enter}');
		expect(onmove).toHaveBeenLastCalledWith(65_000);
		await user.clear(box);
		await user.type(box, 'soon{Enter}');
		expect(box.getAttribute('aria-invalid')).toBe('true');
		const words = screen.getByRole('group', { name: 'Words heard around the start' });
		await user.click(within(words).getByRole('button', { name: /^Ruth, at about/ }));
		expect(onmove).toHaveBeenLastCalledWith(60_667);
		expect(onlisten).toHaveBeenLastCalledWith(60_667, 62_000);
		expect(screen.getByText(/these times are a guess/)).toBeTruthy();
		await user.click(screen.getByRole('button', { name: 'Play 10 seconds before the start' }));
		expect(onlisten).toHaveBeenCalledWith(50_000, 60_000);
		await expectNoAxeViolations();
	});

	it('a close-up with true word times plays exactly the word chosen', async () => {
		const onmove = vi.fn();
		const onlisten = vi.fn();
		render(CloseUp, {
			edge: 'end',
			startMs: 0,
			endMs: 60_000,
			durationMs: 600_000,
			lines: [
				{
					startMs: 58_000,
					endMs: 62_000,
					text: 'turn to Ruth',
					words: [
						{ startMs: 58_200, endMs: 58_500, text: 'turn' },
						{ startMs: 58_600, endMs: 58_700, text: 'to' },
						{ startMs: 61_100, endMs: 61_800, text: 'Ruth' }
					]
				}
			],
			loadPeaks: () => Promise.resolve(null),
			hint: 'Just after: “x”',
			onmove,
			onlisten
		});
		const words = screen.getByRole('group', { name: 'Words heard around the end' });
		within(words)
			.getByRole('button', { name: /^Ruth, at .*hear the word$/ })
			.focus();
		await userEvent.setup().keyboard('{Enter}');
		expect(onmove).toHaveBeenLastCalledWith(61_100);
		expect(onlisten).toHaveBeenLastCalledWith(61_100, 61_800);
		expect(screen.queryByText(/guess/)).toBeNull();
		expect(screen.getByText(/You hear the word as you select it\./)).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('the line picker selects a range by keyboard', async () => {
		const onuse = vi.fn();
		const onlisten = vi.fn();
		render(LinePicker, {
			lines: [0, 1, 2, 3].map((i) => ({
				startMs: i * 8000,
				endMs: i * 8000 + 7000,
				text: `L${i}`,
				words: []
			})),
			onuse,
			onlisten
		});
		const user = userEvent.setup();
		screen.getByRole('listbox').focus();
		await user.keyboard('{ArrowDown} {Shift>}{ArrowDown}{ArrowDown}{/Shift}{Enter}');
		expect(screen.getAllByRole('option', { selected: true })).toHaveLength(3);
		expect(onlisten).toHaveBeenCalledWith(24_000);
		await user.click(screen.getByRole('button', { name: 'Use the selected lines' }));
		expect(onuse).toHaveBeenCalledWith(8000, 31_000);
		await expectNoAxeViolations();
	});

	it('the suggestion and what we heard are named and listenable', async () => {
		const onlisten = vi.fn();
		render(SuggestionNote, {
			suggestion: {
				startMs: 60_000,
				endMs: 540_000,
				sure: 'medium',
				sureWords: 'Medium',
				reasons: ['A passage was announced'],
				heard: [],
				otherStarts: [{ timeMs: 30_000, label: 'Reading', text: 'Ruth 1.' }],
				otherEnds: []
			},
			using: true,
			onstart: vi.fn(),
			onend: vi.fn(),
			onuse: vi.fn()
		});
		expect(screen.getByText('Suggested by analysis. How sure we are: medium.')).toBeTruthy();
		render(HeardTable, {
			parts: [{ startMs: 0, endMs: 600_000, kind: 'preaching' }],
			startMs: 60_000,
			endMs: 540_000,
			onlisten
		});
		expect(screen.getByText('Suggested sermon')).toBeTruthy();
		await userEvent.setup().click(screen.getByRole('button', { name: /^Listen from 0 seconds/ }));
		expect(onlisten).toHaveBeenCalledWith(0);
		await expectNoAxeViolations();
	});
});
