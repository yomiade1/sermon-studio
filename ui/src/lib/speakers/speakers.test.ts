// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { fakeSpeakers } from './fake';
import SpeakersPanel from './SpeakersPanel.svelte';
import { SpeakersFlow } from './speakers.svelte';
import { partTime, readPartTime } from './time';

async function opened(options: { guessMs?: number; empty?: boolean; position?: number } = {}) {
	const core = fakeSpeakers({ guessMs: options.guessMs, empty: options.empty });
	const flow = new SpeakersFlow(core.commands);
	const listen = vi.fn();
	const user = userEvent.setup();
	render(SpeakersPanel, {
		project: 'job_1',
		cut: 'cut_1',
		flow,
		listen,
		position: () => options.position ?? 61_000
	});
	await screen.findByText(options.empty ? 'No parts yet' : '30 parts, 2 checked');
	return { core, flow, listen, user };
}

const rows = () => [...document.querySelectorAll<HTMLElement>('tr[data-part]')];
const status = () => document.querySelector('[role="status"][aria-live="polite"]')?.textContent;

describe('part times', () => {
	it('shows tenths and reads several forms back', () => {
		expect(partTime(371_410)).toBe('6:11.4');
		expect(partTime(3_723_000)).toBe('1:02:03.0');
		expect(readPartTime('6:11.4')).toEqual({ ms: 371_400 });
		expect(readPartTime('371,41')).toEqual({ ms: 371_410 });
		expect(readPartTime('1:02:03')).toEqual({ ms: 3_723_000 });
		expect(readPartTime('6:75')).toEqual({ problem: 'Minutes and seconds must be under 60.' });
		expect(readPartTime('soon')).toEqual({ problem: 'Use numbers only, like 6:11.4.' });
		expect(readPartTime(' ')).toEqual({ problem: 'Type a time, like 6:11.4.' });
	});
});

// Axe over the whole table is slow on a busy computer.
describe('Speakers', { timeout: 20_000 }, () => {
	it('shows the speakers, the preacher and this sermon’s parts, with no axe problems', async () => {
		await opened();
		expect(screen.getByRole('heading', { name: 'Speakers', level: 2 })).toBeTruthy();
		const people = screen.getByRole('group', { name: 'People speaking' });
		expect(within(people).getByText('Speaker 1', { selector: '.person' })).toBeTruthy();
		expect(within(people).getByText('Speaker 2', { selector: '.person' })).toBeTruthy();
		const preacher = screen.getByRole('combobox', { name: 'Who is the preacher?' });
		expect((preacher as HTMLSelectElement).value).toBe('');
		// This sermon (0:30 to 1:30): parts 9 to 23 of the service.
		expect(rows()).toHaveLength(15);
		expect(
			within(rows()[0]).getByRole('button', {
				name: 'Change the times of part 1: 0:32.0 to 0:34.0'
			})
		).toBeTruthy();
		expect(screen.getByRole('table', { name: 'Parts' })).toBeTruthy();
		expect(screen.getByRole('columnheader', { name: 'Talking over' })).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('shows the whole service a page at a time', async () => {
		const { user } = await opened();
		await user.click(screen.getByRole('radio', { name: 'Whole service' }));
		expect(rows()).toHaveLength(20);
		expect(screen.getByText('Parts 1 to 20 of 30')).toBeTruthy();
		await user.click(screen.getByRole('button', { name: 'Next' }));
		expect(rows()).toHaveLength(10);
		expect(screen.getByText('Parts 21 to 30 of 30')).toBeTruthy();
		expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Next' }).disabled).toBe(true);
	});

	it('adds and renames a speaker, and Escape closes the name without saving', async () => {
		const { user, core } = await opened();
		await user.click(screen.getByRole('button', { name: 'Add a speaker' }));
		const name = screen.getByRole('textbox', { name: 'New speaker’s name' });
		expect(document.activeElement).toBe(name);
		await user.keyboard('{Escape}');
		expect(screen.queryByRole('textbox', { name: 'New speaker’s name' })).toBeNull();
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Add a speaker' }));
		await user.keyboard('{Enter}');
		// An empty name is refused, in words, where it was typed.
		await user.keyboard('{Enter}');
		expect(await screen.findAllByText('Type the speaker’s name.')).toHaveLength(2);
		await user.type(
			screen.getByRole('textbox', { name: 'New speaker’s name' }),
			'Pastor Ann{Enter}'
		);
		await screen.findByText('Pastor Ann', { selector: '.person' });
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Rename Pastor Ann' }));
		expect(status()).toBe('Speaker added.');
		await user.keyboard('{Enter}');
		const rename = screen.getByRole('textbox', { name: 'New name for Pastor Ann' });
		await user.clear(rename);
		await user.type(rename, 'Pastor Ann Lee{Enter}');
		await screen.findByText('Pastor Ann Lee', { selector: '.person' });
		expect(document.activeElement).toBe(
			screen.getByRole('button', { name: 'Rename Pastor Ann Lee' })
		);
		expect(core.calls.filter((c) => c.cmd === 'speakers_change')).toHaveLength(3);
		await expectNoAxeViolations();
	});

	it('chooses the preacher and a part’s speaker, saving each at once', async () => {
		const { user, core } = await opened();
		await user.selectOptions(
			screen.getByRole('combobox', { name: 'Who is the preacher?' }),
			'speaker_2'
		);
		await screen.findByText(/· preacher/);
		expect(status()).toBe('Speaker 2 is the preacher.');
		const select = within(rows()[0]).getByRole('combobox', { name: /^Speaker of part 1/ });
		await user.selectOptions(select, 'speaker_1');
		expect(status()).toBe('Part saved: Speaker 1.');
		const checked = within(rows()[0]).getByRole('checkbox', { name: /^Checked: part 1/ });
		await user.click(checked);
		await screen.findByText('30 parts, 3 checked');
		expect(core.calls.at(-1)?.change).toMatchObject({
			change: 'setPart',
			speaker: 'speaker_1',
			checked: true
		});
		// Undo reverses the latest step only.
		await user.click(screen.getByRole('button', { name: 'Undo speaker change' }));
		await screen.findByText('30 parts, 2 checked');
		expect(status()).toBe('Undone: speaker change.');
	});

	it('changes a part’s times, refusing an end before the start', async () => {
		const { user } = await opened();
		const when = within(rows()[0]).getByRole('button', { name: /^Change the times of part 1/ });
		await user.click(when);
		const start = screen.getByRole('textbox', { name: 'Start' });
		const end = screen.getByRole('textbox', { name: 'End' });
		expect(document.activeElement).toBe(start);
		expect((start as HTMLInputElement).value).toBe('0:32.0');
		await user.clear(end);
		await user.type(end, '0:31{Enter}');
		expect(await screen.findByRole('alert')).toHaveProperty(
			'textContent',
			'The end must come after the start.'
		);
		await user.clear(end);
		await user.type(end, '0:35.5{Enter}');
		await screen.findByText('to 0:35.5');
		expect(document.activeElement?.id).toMatch(/-when-8$/);
		// Escape closes the times without saving.
		await user.keyboard('{Enter}');
		await user.type(screen.getByRole('textbox', { name: 'Start' }), '9');
		await user.keyboard('{Escape}');
		expect(screen.queryByRole('textbox', { name: 'Start' })).toBeNull();
		expect(screen.getByText('to 0:35.5')).toBeTruthy();
	});

	it('adds a part at the playhead and removes one, keeping focus in the table', async () => {
		const { user, core } = await opened();
		await user.click(screen.getByRole('button', { name: 'Add a part' }));
		await screen.findByText('31 parts, 2 checked');
		expect(core.calls.at(-1)?.change).toEqual({ change: 'addPart', startMs: 61_000 });
		expect(document.activeElement?.id).toMatch(/-when-30$/);
		expect(status()).toBe('Part added. Set its times and speaker.');
		const row = rows().find((r) => r.dataset.part === '30');
		expect(row).toBeTruthy();
		await user.click(within(row as HTMLElement).getByRole('button', { name: /^Remove part/ }));
		await screen.findByText('30 parts, 2 checked');
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Add a part' }));
	});

	it('Listen plays at most 10 seconds of a part, and Alt+P plays the part with focus', async () => {
		const { user, listen } = await opened();
		await user.click(within(rows()[1]).getByRole('button', { name: /^Listen to part 2/ }));
		expect(listen).toHaveBeenLastCalledWith(36_000, 38_000);
		within(rows()[3])
			.getByRole('checkbox', { name: /^Talking over/ })
			.focus();
		await user.keyboard('{Alt>}p{/Alt}');
		expect(listen).toHaveBeenLastCalledWith(44_000, 46_000);
		expect(
			within(rows()[3])
				.getByRole('button', { name: /^Listen/ })
				.getAttribute('aria-keyshortcuts')
		).toBe('Alt+P');
	});

	it('guesses with the number of speakers asked for, and can be stopped', async () => {
		const { user, core } = await opened({ guessMs: 200 });
		const count = screen.getByRole('spinbutton', { name: 'How many speakers?' });
		await user.clear(count);
		await user.type(count, '3');
		await user.click(screen.getByRole('button', { name: 'Guess' }));
		expect(await screen.findByText(/^Listening…/, { selector: 'p.working' })).toBeTruthy();
		await user.click(screen.getByRole('button', { name: 'Stop' }));
		await screen.findByText('The guess was stopped. Nothing was changed.');
		expect(screen.getByText('30 parts, 2 checked')).toBeTruthy();
		await user.click(screen.getByRole('button', { name: 'Guess' }));
		await screen.findByText('60 parts, 0 checked', {}, { timeout: 2_000 });
		expect(core.calls.filter((c) => c.cmd === 'speakers_guess').map((c) => c.count)).toEqual([
			3, 3
		]);
		expect(status()).toMatch(/^Guesses are ready: 3 speakers/);
		const people = screen.getByRole('group', { name: 'People speaking' });
		expect(within(people).getByText('Speaker 3', { selector: '.person' })).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('starts empty with words for what to do, and works by keyboard alone', async () => {
		const { user } = await opened({ empty: true });
		expect(screen.getByText('No speakers yet. Add one, or guess.')).toBeTruthy();
		expect(
			screen.getByText('No parts in this sermon. Show the whole service, add a part, or guess.')
		).toBeTruthy();
		screen.getByRole('button', { name: 'Add a part' }).focus();
		await user.keyboard('{Enter}');
		await screen.findByText('1 part, 0 checked');
		// The new part's times button has focus; Tab reaches its speaker.
		await user.tab();
		expect(document.activeElement?.getAttribute('aria-label')).toMatch(/^Speaker of part 1/);
		await expectNoAxeViolations();
	});
});
