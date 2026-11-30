// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { toasts } from '../components/toasts.svelte';
import type { JobList_Serialize as JobList, SermonView_Serialize } from '../shell/bridge';
import ActivityButton from './ActivityButton.svelte';
import FailureView from './FailureView.svelte';
import ProcessingView from './ProcessingView.svelte';
import {
	ActivityState,
	jobWords,
	timeLeft,
	type ActivityCommands,
	type FailureCommands,
	type Job
} from './activity.svelte';

afterEach(() => {
	clearMocks();
	toasts.clear();
});

const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data });

function view(id: string): SermonView_Serialize {
	return {
		id,
		title: `Sermon ${id}`,
		details: '',
		status: 'Not processed yet',
		tone: 'neutral',
		unfinished: false,
		failure: null
	};
}

/** A core whose queue holds `list`; it records each control. */
function core(list: JobList) {
	const calls: string[] = [];
	let held = list;
	const answer = (cmd: string, id: string) => {
		calls.push(`${cmd} ${id}`);
		return ok(held);
	};
	const source: ActivityCommands = {
		jobList: () => {
			calls.push('list');
			return ok(held);
		},
		jobStart: (ids) => answer('start', ids.join(',')),
		jobPause: (id) => answer('pause', id),
		jobResume: (id) => answer('resume', id),
		jobCancel: (id) => answer('cancel', id),
		projectView: (id) => ok(view(id))
	};
	return { source, calls, set: (l: JobList) => (held = l) };
}

const running = (project: string, percent = 42): JobList['jobs'][number] => ({
	project,
	phase: 'running',
	step: 'Listening to the service',
	percent,
	secondsLeft: 720
});

describe('words', () => {
	it('says the time left in minutes, and hours for long ones', () => {
		expect(timeLeft(null)).toBeNull();
		expect(timeLeft(30)).toBe('Less than a minute left');
		expect(timeLeft(60)).toBe('About 1 minute left');
		expect(timeLeft(720)).toBe('About 12 minutes left');
		expect(timeLeft(7_500)).toBe('About 2 hr 5 min left');
	});

	it('says what each phase is doing', () => {
		const job: Job = {
			project: 'a',
			title: 'A',
			phase: 'running',
			step: 'Listening to the service',
			percent: 42,
			secondsLeft: null,
			message: null
		};
		expect(jobWords(job)).toBe('Listening to the service · 42%');
		expect(jobWords({ ...job, phase: 'waiting' })).toBe('Waiting for its turn');
		expect(jobWords({ ...job, phase: 'paused' })).toBe('Paused. Finished work is kept.');
		expect(jobWords({ ...job, phase: 'retrying', message: 'The file was busy.' })).toBe(
			'Trying again soon. The file was busy.'
		);
	});
});

describe('following the core', () => {
	it('takes the queue, then each event in order, and reads again after a gap', async () => {
		mockIPC(() => null, { shouldMockEvents: true });
		const c = core({ jobs: [running('a'), { ...running('b'), phase: 'waiting' }], sequence: 5 });
		const state = new ActivityState(c.source);
		const stop = await state.follow();
		expect(state.jobs.map((j) => [j.title, j.phase])).toEqual([
			['Sermon a', 'running'],
			['Sermon b', 'waiting']
		]);

		await emit('job-progress', {
			sequence: 6,
			project: 'a',
			step: 'Finding the sermon',
			percent: 90,
			secondsLeft: 30
		});
		expect(state.job('a')).toMatchObject({ step: 'Finding the sermon', percent: 90 });
		// An old event is dropped.
		await emit('job-progress', {
			sequence: 4,
			project: 'a',
			step: 'Preparing the audio',
			percent: 1,
			secondsLeft: null
		});
		expect(state.job('a')?.percent).toBe(90);

		await emit('job-finished', { sequence: 7, project: 'a', status: 'Boundaries to check' });
		expect(state.job('a')).toBeUndefined();
		expect(state.announcement).toBe('“Sermon a” is ready: Boundaries to check.');

		// A gap: the queue is read again.
		c.set({ jobs: [running('b', 10)], sequence: 10 });
		const reads = c.calls.filter((x) => x === 'list').length;
		await emit('job-changed', { sequence: 9, project: 'b', phase: 'running', message: null });
		await vi.waitFor(() => expect(c.calls.filter((x) => x === 'list').length).toBe(reads + 1));
		await vi.waitFor(() => expect(state.job('b')?.percent).toBe(10));

		await emit('job-failed', { sequence: 11, project: 'b', message: 'No sound.' });
		expect(state.count).toBe(0);
		expect(state.announcement).toBe('“Sermon b” could not be processed. No sound.');
		stop();
	});

	it('says when a control is refused', async () => {
		const c = core({ jobs: [], sequence: 0 });
		const state = new ActivityState({
			...c.source,
			jobPause: () =>
				Promise.resolve({
					status: 'error' as const,
					error: { kind: 'unavailable' as const, message: 'It is not being processed.' }
				})
		});
		expect(await state.pause('a')).toBe(false);
		expect(state.problem).toBe('Processing was not paused. It is not being processed.');
		expect(await state.stop('a')).toBe(true);
		expect(state.problem).toBeNull();
	});
});

async function loaded(list: JobList) {
	mockIPC(() => null, { shouldMockEvents: true });
	const c = core(list);
	const state = new ActivityState(c.source);
	const stop = await state.follow();
	return { ...c, state, stop };
}

describe('the activity button', () => {
	it('opens a popover with each recording, its progress and its controls', async () => {
		const { state, calls, stop } = await loaded({
			jobs: [running('a'), { ...running('b'), phase: 'paused' }],
			sequence: 1
		});
		const onshow = vi.fn();
		const user = userEvent.setup();
		const { container } = render(ActivityButton, { onshow, queue: state });
		const button = screen.getByRole('button', {
			name: 'Activity: 2 recordings being processed'
		});
		expect(button.getAttribute('aria-expanded')).toBe('false');
		await user.click(button);
		expect(button.getAttribute('aria-expanded')).toBe('true');
		const panel = screen.getByRole('region', { name: 'Activity' });
		await expectNoAxeViolations(container);

		const bar = within(panel).getByRole('progressbar', { name: 'Listening to the service' });
		expect(bar.getAttribute('aria-valuenow')).toBe('42');
		expect(bar.getAttribute('aria-valuetext')).toBe('42%, about 12 minutes left');

		const first = within(panel).getByRole('group', { name: 'Sermon a' });
		await user.click(within(first).getByRole('button', { name: 'Pause' }));
		const second = within(panel).getByRole('group', { name: 'Sermon b' });
		await user.click(within(second).getByRole('button', { name: 'Carry on' }));
		await user.click(within(second).getByRole('button', { name: 'Stop' }));
		expect(calls.filter((c) => c !== 'list')).toEqual(['pause a', 'resume b', 'cancel b']);

		// Escape closes and gives focus back.
		within(first).getByRole('button', { name: 'Show it' }).focus();
		await user.keyboard('{Escape}');
		expect(button.getAttribute('aria-expanded')).toBe('false');
		expect(document.activeElement).toBe(button);

		await user.click(button);
		await user.click(within(first).getByRole('button', { name: 'Show it' }));
		expect(onshow).toHaveBeenCalledWith('a');
		expect(button.getAttribute('aria-expanded')).toBe('false');
		stop();
	});

	it('says when nothing is being processed', async () => {
		const { state, stop } = await loaded({ jobs: [], sequence: 0 });
		const user = userEvent.setup();
		const { container } = render(ActivityButton, { onshow: () => {}, queue: state });
		await user.click(screen.getByRole('button', { name: 'Activity' }));
		expect(screen.getByText('Nothing is being processed.')).toBeTruthy();
		await expectNoAxeViolations(container);
		stop();
	});
});

describe('a sermon being processed', () => {
	it('lists the steps, the progress and Pause and Stop', async () => {
		const { state, calls, stop } = await loaded({ jobs: [running('a')], sequence: 1 });
		const user = userEvent.setup();
		const job = state.job('a');
		if (!job) throw new Error('no job');
		const { container } = render(ProcessingView, { job, queue: state });
		await expectNoAxeViolations(container);
		const steps = screen
			.getAllByRole('listitem')
			.map((li) => li.textContent?.replace(/\s+/g, ' ').trim());
		expect(steps).toEqual([
			'Preparing the audio (done)',
			'Listening to the service (working now)',
			'Finding the sermon (to do)'
		]);
		expect(screen.getByRole('progressbar').getAttribute('aria-valuetext')).toBe(
			'42%, about 12 minutes left'
		);
		await user.click(screen.getByRole('button', { name: 'Pause' }));
		await user.click(screen.getByRole('button', { name: 'Stop' }));
		expect(calls.filter((c) => c !== 'list')).toEqual(['pause a', 'cancel a']);
		stop();
	});
});

describe('a sermon that could not be processed', () => {
	function failing(found: boolean | null) {
		const calls: string[] = [];
		const source: FailureCommands = {
			projectFindRecording: (id) => {
				calls.push(`find ${id}`);
				return ok(
					found === null
						? null
						: {
								found,
								message: found
									? 'Found the recording. Processing carries on from where it stopped.'
									: 'That is a different recording. Choose the recording this sermon was made from.'
							}
				);
			},
			projectSaveReport: (id) => {
				calls.push(`report ${id}`);
				return ok({ fileName: 'sermon-studio-report.json' });
			}
		};
		return { source, calls };
	}

	it('offers Find the recording when it is missing, and says what happened', async () => {
		const c = core({ jobs: [], sequence: 0 });
		const state = new ActivityState(c.source);
		const { source, calls } = failing(false);
		const user = userEvent.setup();
		const { container } = render(FailureView, {
			id: 'a',
			failure: {
				message: 'Sermon Studio cannot find the recording.',
				recordingMissing: true,
				recordingName: '2026-10-25 Harvest.mp4'
			},
			queue: state,
			source
		});
		await expectNoAxeViolations(container);
		expect(screen.getByText('We could not find the recording')).toBeTruthy();
		expect(screen.getByText('2026-10-25 Harvest.mp4')).toBeTruthy();
		const find = screen.getByRole('button', { name: 'Find the recording' });
		expect(find.classList.contains('primary')).toBe(true);
		await user.click(find);
		expect((await screen.findByRole('alert')).textContent).toContain(
			'That is a different recording.'
		);

		await user.click(screen.getByRole('button', { name: 'Save a report for support' }));
		await vi.waitFor(() =>
			expect(toasts.items.map((t) => t.message)).toContain(
				'The report “sermon-studio-report.json” is saved. It has no titles, names or transcript words in it.'
			)
		);
		await user.click(screen.getByRole('button', { name: 'Try again' }));
		expect(calls).toEqual(['find a', 'report a']);
		expect(c.calls).toContain('start a');
	});

	it('makes Try again the main action when the recording is there', () => {
		const c = core({ jobs: [], sequence: 0 });
		const { source } = failing(null);
		render(FailureView, {
			id: 'a',
			failure: { message: 'No sound.', recordingMissing: false, recordingName: 'a.mp4' },
			queue: new ActivityState(c.source),
			source
		});
		expect(screen.queryByRole('button', { name: 'Find the recording' })).toBeNull();
		expect(screen.getByRole('button', { name: 'Try again' }).classList.contains('primary')).toBe(
			true
		);
	});
});
