// @vitest-environment jsdom
import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import type {
	FileCheck,
	Layout,
	RepairOutcome,
	SermonView_Serialize as SermonView,
	Step_Serialize as Step,
	WorkspaceView_Serialize as WorkspaceView
} from '../shell/bridge';
import FilesPanel from './FilesPanel.svelte';
import SaveIndicator from './SaveIndicator.svelte';
import Splitter from './Splitter.svelte';
import StepList from './StepList.svelte';
import {
	DEFAULT_LAYOUT,
	SAVE_WORDS,
	WorkspaceState,
	lockedReason,
	needsStateView,
	pageFor,
	pageOf,
	focusHeading,
	workspaceHref,
	writingHere,
	type WorkspaceCommands
} from './workspace.svelte';
import Writing from './Writing.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn(() => Promise.resolve()) }));
vi.mock('$app/paths', () => ({
	resolve: (route: string) => route.replace('/(app)', '') || '/'
}));

afterEach(() => vi.useRealTimers());

const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data });

const SERMON: SermonView = {
	id: 's1',
	title: 'Bread for the journey',
	details: '29 November 2026 · Preacher One',
	status: 'Boundaries to check',
	tone: 'todo',
	unfinished: false,
	failure: null
};

function steps(done: number, locked: (string | null)[]): Step[] {
	const keys: Step['key'][] = [
		'prepareAudio',
		'analyseService',
		'boundaries',
		'transcript',
		'publish'
	];
	const names = ['Prepare audio', 'Analyse the service', 'Boundaries', 'Transcript', 'Publish'];
	return keys.map((key, i) => ({
		key,
		name: names[i],
		about: `About ${names[i]}`,
		state: i < done ? 'done' : i === done ? 'current' : 'toDo',
		locked: locked[i] ?? null
	}));
}

const LOCK = 'Check the boundaries first. The transcript is written after that.';
const ANALYSED: WorkspaceView = {
	sermon: SERMON,
	steps: steps(2, [null, null, null, LOCK, LOCK]),
	next: 'boundaries',
	writing: false
};
const REVIEW: WorkspaceView = {
	sermon: { ...SERMON, status: 'Transcript to review' },
	steps: steps(3, []),
	next: 'transcript',
	writing: false
};

describe('where the workspace opens', () => {
	it('builds addresses and reads them back', () => {
		expect(workspaceHref('a b', 'boundaries')).toBe('/workspace/boundaries?id=a%20b');
		expect(workspaceHref('x', null, '12:34')).toBe('/workspace?id=x&at=12%3A34');
		expect(pageOf('/workspace/transcript')).toBe('transcript');
		expect(pageOf('/workspace/')).toBe(null);
	});

	it('opens the next step, or the Transcript at a found line when it can', () => {
		expect(pageFor(ANALYSED)).toBe('boundaries');
		expect(pageFor(ANALYSED, '12:34')).toBe('boundaries');
		expect(pageFor(REVIEW, '12:34')).toBe('transcript');
		expect(pageFor(null)).toBe(null);
		expect(lockedReason(ANALYSED, 'transcript')).toBe(LOCK);
		expect(lockedReason(REVIEW, 'publish')).toBe(null);
	});

	it('shows its own page while processing, after a failure, or before any step', () => {
		expect(needsStateView(ANALYSED, false)).toBe(false);
		expect(needsStateView(ANALYSED, true)).toBe(true);
		expect(needsStateView({ ...ANALYSED, next: null }, false)).toBe(true);
		expect(
			needsStateView(
				{
					...ANALYSED,
					sermon: {
						...SERMON,
						failure: { message: 'x', recordingMissing: true, recordingName: 'a.mp4' }
					}
				},
				false
			)
		).toBe(true);
		expect(needsStateView(null, false)).toBe(true);
	});

	it('shows the transcript being written on the Transcript step once every section is approved', async () => {
		const WRITING: WorkspaceView = {
			...ANALYSED,
			steps: steps(3, [null, null, null, null, 'The transcript is being written.']),
			next: 'transcript',
			writing: true
		};
		expect(pageFor(WRITING)).toBe('transcript');
		expect(lockedReason(WRITING, 'transcript')).toBe(null);
		expect(writingHere(WRITING, 'transcript')).toBe(true);
		expect(writingHere(WRITING, 'boundaries')).toBe(false);
		expect(writingHere(REVIEW, 'transcript')).toBe(false);
		expect(writingHere({ ...WRITING, sermon: { ...SERMON, unfinished: true } }, 'transcript')).toBe(
			false
		);

		const soFar = {
			workspaceSoFar: vi.fn(() =>
				ok({
					lines: [{ time: '0:05', spokenTime: '5 seconds', text: 'Grace and peace.' }],
					partsDone: 1
				})
			)
		};
		render(Writing, { id: 's1', job: undefined, queue: {} as never, source: soFar });
		const heading = screen.getByRole('heading', { level: 2, name: 'Transcript' });
		expect(screen.getByRole('heading', { level: 3, name: 'Transcript so far' })).toBeTruthy();
		expect(await focusHeading('transcript-heading')).toBe(true);
		expect(document.activeElement).toBe(heading);
		expect(await focusHeading('no-such-heading', 2)).toBe(false);
		await expectNoAxeViolations();
	});
});

function fakeSource(view: WorkspaceView = ANALYSED) {
	const saved: Layout[] = [];
	const source: WorkspaceCommands = {
		workspaceOpen: vi.fn(() => ok(view)),
		layoutGet: vi.fn(() => ok({ ...DEFAULT_LAYOUT, sideWidth: 400 })),
		layoutSet: vi.fn((layout: Layout) => {
			saved.push(layout);
			return ok(null);
		})
	};
	return { source, saved };
}

describe('the workspace state', () => {
	it('has one save state, with failure and processing first', () => {
		const ws = new WorkspaceState(fakeSource().source);
		expect(ws.saveState(false)).toBe('saved');
		ws.reportEdits('unsaved');
		expect(ws.saveState(false)).toBe('unsaved');
		expect(ws.saveState(true)).toBe('processing');
		ws.reportEdits('failed');
		expect(ws.saveState(true)).toBe('failed');
		expect(Object.values(SAVE_WORDS)).toEqual([
			'Saved locally',
			'Unsaved changes',
			'Processing…',
			'Changes not saved'
		]);
	});

	it('reads a sermon once and starts clean for another', async () => {
		const { source } = fakeSource();
		const ws = new WorkspaceState(source);
		expect(await ws.load('s1')).toEqual(ANALYSED);
		ws.reportEdits('unsaved');
		await ws.load('s2');
		expect(ws.edits).toBe('saved');
		expect(source.workspaceOpen).toHaveBeenCalledTimes(2);
	});

	it('saves a run of layout changes once, kept within the panel limits', async () => {
		vi.useFakeTimers();
		const { source, saved } = fakeSource();
		const ws = new WorkspaceState(source);
		await ws.loadLayout();
		await ws.loadLayout();
		expect(source.layoutGet).toHaveBeenCalledTimes(1);
		expect(ws.layout.sideWidth).toBe(400);
		ws.setLayout({ sideWidth: 9_999 });
		ws.setLayout({ filesOpen: true });
		expect(saved).toEqual([]);
		vi.advanceTimersByTime(400);
		expect(saved).toEqual([{ ...DEFAULT_LAYOUT, sideWidth: 640, filesOpen: true }]);
		ws.setLayout({ sideWidth: 10 });
		ws.flushLayout();
		expect(saved.at(-1)?.sideWidth).toBe(240);
		ws.checkFiles();
		expect(ws.checkRequests).toBe(1);
		expect(ws.layout.sideOpen && ws.layout.filesOpen).toBe(true);
	});
});

describe('StepList', () => {
	it('says each step’s state in words, why a step is locked, and opens open ones', async () => {
		const onopen = vi.fn();
		render(StepList, { steps: ANALYSED.steps, current: 'boundaries', onopen });
		const list = screen.getByRole('list', { name: 'Steps' });
		const items = within(list).getAllByRole('listitem');
		expect(items.map((i) => i.textContent?.replace(/\s+/g, ' ').trim())).toEqual([
			'Prepare audio Done About Prepare audio',
			'Analyse the service Done About Analyse the service',
			'3 Boundaries Next About Boundaries',
			`4 Transcript To do, locked ${LOCK}`,
			`5 Publish To do, locked ${LOCK}`
		]);
		expect(items[2].getAttribute('aria-current')).toBe('step');
		// Locked steps are not buttons; the open one is the current page.
		expect(
			within(list)
				.getAllByRole('button')
				.map((b) => b.textContent?.trim())
		).toEqual(['Boundaries']);
		const button = within(list).getByRole('button', { name: 'Boundaries' });
		expect(button.getAttribute('aria-current')).toBe('page');
		await userEvent.setup().click(button);
		expect(onopen).toHaveBeenCalledWith('boundaries');
		await expectNoAxeViolations();
	});
});

describe('SaveIndicator', () => {
	it('is a status in words', async () => {
		const { rerender } = render(SaveIndicator, { state: 'saved' });
		expect(screen.getByRole('status').textContent).toContain('Saved locally');
		await rerender({ state: 'failed' });
		expect(screen.getByRole('status').textContent).toContain('Changes not saved');
		await expectNoAxeViolations();
	});
});

describe('Splitter', () => {
	it('is a named separator moved by keys, within its limits', async () => {
		const side = document.createElement('div');
		side.id = 'side';
		document.body.append(side);
		const onchange = vi.fn();
		render(Splitter, {
			value: 320,
			min: 240,
			max: 640,
			controls: 'side',
			label: 'Resize the panel',
			onchange
		});
		const splitter = screen.getByRole('separator', { name: 'Resize the panel' });
		expect(splitter.getAttribute('aria-valuenow')).toBe('320');
		expect(splitter.getAttribute('aria-valuetext')).toBe('320 pixels wide');
		splitter.focus();
		const user = userEvent.setup();
		await user.keyboard('{ArrowLeft}');
		expect(onchange).toHaveBeenLastCalledWith(336);
		await user.keyboard('{Shift>}{ArrowRight}{/Shift}');
		expect(onchange).toHaveBeenLastCalledWith(256);
		await user.keyboard('{Home}');
		expect(onchange).toHaveBeenLastCalledWith(240);
		await user.keyboard('{End}');
		expect(onchange).toHaveBeenLastCalledWith(640);
		await expectNoAxeViolations();
		side.remove();
	});

	it('shows the width while dragging and keeps it on release', async () => {
		const onchange = vi.fn();
		const oninput = vi.fn();
		render(Splitter, {
			value: 320,
			min: 240,
			max: 640,
			controls: 'side',
			label: 'Resize the panel',
			oninput,
			onchange
		});
		const splitter = screen.getByRole('separator');
		splitter.setPointerCapture = () => {};
		await fireEvent.pointerDown(splitter, { button: 0, clientX: 500, pointerId: 1 });
		await fireEvent.pointerMove(splitter, { clientX: 400, pointerId: 1 });
		expect(oninput).toHaveBeenLastCalledWith(420);
		expect(onchange).not.toHaveBeenCalled();
		await fireEvent.pointerUp(splitter, { pointerId: 1 });
		expect(onchange).toHaveBeenCalledWith(420);
		expect(oninput).toHaveBeenLastCalledWith(null);
	});
});

describe('FilesPanel', () => {
	const MISSING: FileCheck = {
		files: [
			{ file: 'original', name: 'Original recording', state: 'good', words: 'Found.' },
			{
				file: 'workingAudio',
				name: 'Working audio',
				state: 'missing',
				words: 'Missing. Repair makes it again from the original.'
			},
			{ file: 'waveform', name: 'Waveform', state: 'good', words: 'Matches what was saved.' }
		],
		needsRepair: true,
		canRepair: true,
		summary: 'Some files need repair.'
	};

	it('checks when asked, says what it found in words, and repairs', async () => {
		const source = {
			workspaceCheckFiles: vi.fn(() => ok(MISSING)),
			workspaceRepairFiles: vi.fn(() =>
				ok({ started: true, message: 'Repairing.' } satisfies RepairOutcome)
			)
		};
		const { rerender } = render(FilesPanel, { id: 's1', requests: 0, source });
		expect(source.workspaceCheckFiles).not.toHaveBeenCalled();
		await rerender({ id: 's1', requests: 1, source });
		const found = await screen.findByRole('group', { name: 'What the check found' });
		await vi.waitFor(() => expect(within(found).getAllByRole('listitem')).toHaveLength(3));
		expect(document.activeElement).toBe(found);
		const audio = within(found).getAllByRole('listitem')[1];
		expect(audio.textContent).toContain('Missing');
		expect(within(found).getByRole('status').textContent).toBe('Some files need repair.');
		await expectNoAxeViolations();

		await userEvent.setup().click(screen.getByRole('button', { name: 'Repair the files' }));
		expect(source.workspaceRepairFiles).toHaveBeenCalledWith('s1');
		await vi.waitFor(() =>
			expect(within(found).getByRole('status').textContent).toBe('Repairing.')
		);
		expect(within(found).queryAllByRole('listitem')).toHaveLength(0);
	});
});

describe('workspace components use tokens, not colours', () => {
	const sources = import.meta.glob<string>(
		['./*.svelte', '../../routes/\\(app\\)/workspace/**/*.svelte'],
		{
			query: '?raw',
			import: 'default',
			eager: true
		}
	);

	it('finds them', () => {
		expect(Object.keys(sources).length).toBeGreaterThan(8);
	});

	it.each(Object.entries(sources))('%s has no colour literals', (_file, src) => {
		expect(src).not.toMatch(/#[0-9a-fA-F]{3,8}\b(?![\w-])/);
		expect(src).not.toMatch(/\b(rgb|rgba|hsl|hsla|oklch)\(/);
	});
});
