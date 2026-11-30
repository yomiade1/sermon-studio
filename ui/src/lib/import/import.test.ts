// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { toasts } from '../components/toasts.svelte';
import type { ImportDefaults, ImportRequest, ImportSource, LibraryError } from '../shell/bridge';
import ImportSheet from './ImportSheet.svelte';
import {
	ImportFlow,
	fieldId,
	isDate,
	localDate,
	startingDate,
	type Batch,
	type ImportCommands,
	type Item
} from './import.svelte';

const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data });

const DEFAULTS: ImportDefaults = {
	preacher: 'Preacher One',
	church: 'Example Church',
	language: 'en',
	languages: [
		{ code: 'en', name: 'English' },
		{ code: 'auto', name: 'Work it out' }
	],
	speed: 'balanced'
};

function item(id: number, name: string, extra: Partial<Item> = {}): Item {
	return {
		id,
		name,
		about: '',
		state: 'checking',
		message: '',
		title: name.replace(/\.[^.]+$/, '').replaceAll('_', ' '),
		date: /(\d{4})-(\d{2})-(\d{2})/.exec(name)?.[0] ?? null,
		modifiedMs: Date.UTC(2026, 10, 22, 12),
		...extra
	};
}

const READY = { state: 'ready' as const, about: '1.8 GB · 1 hr 28 min · video with stereo sound' };

/** A core with `names` to pick, checking each as `checked` says. */
function core(
	names: string[] | null,
	checked: (i: Item) => Partial<Item> = () => READY,
	folder: string | null = null
) {
	const calls = {
		choose: [] as ImportSource[],
		check: [] as number[],
		cancel: [] as number[],
		start: [] as ImportRequest[]
	};
	let next = 0;
	let held: Batch | null = null;
	let refuse: LibraryError | null = null;
	const source: ImportCommands = {
		importDefaults: () => ok(DEFAULTS),
		importChoose: (kind) => {
			calls.choose.push(kind);
			if (!names) return ok(null);
			held = {
				id: ++next,
				folder,
				skipped: folder ? 1 : 0,
				more: false,
				items: names.map((n, i) => item(i, n))
			};
			return ok(held);
		},
		importCheck: (id) => {
			calls.check.push(id);
			const batch = held!;
			return ok({ ...batch, items: batch.items.map((i) => ({ ...i, ...checked(i) })) });
		},
		importCancel: (id) => {
			calls.cancel.push(id);
			return Promise.resolve();
		},
		importStart: (request) => {
			calls.start.push(request);
			if (refuse) return Promise.resolve({ status: 'error' as const, error: refuse });
			return ok({
				added: request.items.map((i) => `job_${i.id}`),
				alreadyThere: 0,
				processing: request.process,
				sequence: 9
			});
		}
	};
	return {
		source,
		calls,
		refuse: (e: LibraryError) => {
			refuse = e;
		}
	};
}

afterEach(() => {
	document.body.innerHTML = '';
	toasts.clear();
});

describe('dates', () => {
	it('reads the date in the file name first, then the day the file changed', () => {
		expect(startingDate(item(0, '2026-11-29 Morning.mp4'))).toEqual(['2026-11-29', 'name']);
		const changed = new Date(2026, 10, 22, 23, 30).getTime();
		expect(startingDate(item(0, 'Morning.mp4', { modifiedMs: changed }))).toEqual([
			'2026-11-22',
			'changed'
		]);
		expect(
			startingDate(item(0, 'Morning.mp4', { modifiedMs: null }), new Date(2026, 0, 5))
		).toEqual(['2026-01-05', 'today']);
		expect(localDate(new Date(2026, 1, 3))).toBe('2026-02-03');
	});

	it('knows a real day', () => {
		expect(isDate('2024-02-29')).toBe(true);
		expect(isDate('2023-02-29')).toBe(false);
		expect(isDate('2026-13-01')).toBe(false);
		expect(isDate('29/11/2026')).toBe(false);
		expect(isDate('0026-01-01')).toBe(true);
		expect(isDate('')).toBe(false);
	});
});

describe('ImportFlow', () => {
	it('guesses the title and date and remembers the preacher and church', async () => {
		const { source, calls } = core(['Service_2026-10-25_final.mp4']);
		const flow = new ImportFlow(source);
		await flow.start();
		expect(flow.open).toBe(true);
		expect(flow.batch).toBeNull();
		await flow.choose('files');
		expect(calls.check).toEqual([1]);
		expect(flow.titles[0]).toBe('Service 2026-10-25 final');
		expect(flow.dates[0]).toBe('2026-10-25');
		expect(flow.preacher).toBe('Preacher One');
		expect(flow.church).toBe('Example Church');
		expect(flow.chosen.map((i) => i.id)).toEqual([0]);
		flow.passage = ' Romans 8:12-17 ';
		expect(flow.request(true)).toEqual({
			batch: 1,
			items: [
				{
					id: 0,
					title: 'Service 2026-10-25 final',
					serviceDate: '2026-10-25',
					passage: 'Romans 8:12-17'
				}
			],
			preacher: 'Preacher One',
			church: 'Example Church',
			recognition: { language: 'en', speed: 'balanced' },
			process: true
		});
	});

	it('keeps only recordings that can be added, and the ones not left out', async () => {
		const { source } = core(['a.mp4', 'notes.txt', 'b.mp4', 'c.wav'], (i) =>
			i.name.endsWith('.txt') ? { state: 'unsupported', message: 'Not a recording.' } : READY
		);
		const flow = new ImportFlow(source);
		await flow.start();
		await flow.choose('files');
		flow.leaveOut(2, true);
		expect(flow.chosen.map((i) => i.name)).toEqual(['a.mp4', 'c.wav']);
		flow.passage = 'Psalm 23';
		// With several, each gets its own title and date, and no shared passage.
		expect(flow.request(false)?.items.map((i) => [i.id, i.passage])).toEqual([
			[0, ''],
			[3, '']
		]);
		flow.leaveOut(2, false);
		expect(flow.chosen).toHaveLength(3);
	});

	it('refuses a missing title or date before asking the core', async () => {
		const { source, calls } = core(['a.mp4']);
		const flow = new ImportFlow(source);
		await flow.start();
		await flow.choose('files');
		flow.titles[0] = '  ';
		flow.dates[0] = '';
		expect(await flow.finish(true)).toBeNull();
		expect(flow.problems).toEqual({
			[fieldId('title', 0)]: 'Enter the sermon title',
			[fieldId('date', 0)]: 'Enter the date of the service'
		});
		flow.titles[0] = 'A title';
		flow.dates[0] = '2026-02-30';
		await flow.finish(true);
		expect(flow.problems[fieldId('date', 0)]).toMatch(/real date/);
		expect(calls.start).toEqual([]);
		flow.dates[0] = '2026-02-28';
		const done = await flow.finish(false);
		expect(done?.added).toEqual(['job_0']);
		expect(flow.open).toBe(false);
		expect(calls.start[0].process).toBe(false);
	});

	it('says what the core refused, and stays open', async () => {
		const { source, refuse } = core(['a.mp4']);
		const flow = new ImportFlow(source);
		await flow.start();
		await flow.choose('files');
		refuse({ kind: 'unavailable', message: 'Sermon Studio could not save to its library.' });
		expect(await flow.finish(true)).toBeNull();
		expect(flow.problem).toBe('Sermon Studio could not save to its library.');
		expect(flow.open).toBe(true);
	});

	it('takes dropped recordings and progress for them, and drops stale answers', async () => {
		const { source, calls } = core(['x.mp4']);
		const flow = new ImportFlow(source);
		const dropped: Batch = {
			id: 7,
			folder: 'Services',
			skipped: 0,
			more: false,
			items: [item(0, 'one.mp4'), item(1, 'two.mp4')]
		};
		// The core answers the check for batch 7 with its own items.
		source.importCheck = (id) => {
			calls.check.push(id);
			return ok({ ...dropped, items: dropped.items.map((i) => ({ ...i, ...READY })) });
		};
		const offered = flow.offer(dropped);
		flow.progress(7, { ...dropped.items[0], ...READY });
		flow.progress(99, { ...dropped.items[1], state: 'damaged' });
		expect(flow.items[0].state).toBe('ready');
		expect(flow.items[1].state).toBe('checking');
		await offered;
		expect(flow.open).toBe(true);
		expect(calls.check).toEqual([7]);
		expect(flow.chosen).toHaveLength(2);
		flow.close();
		expect(calls.cancel).toEqual([7]);
		expect(flow.open).toBe(false);
	});

	it('does nothing when the picker is cancelled', async () => {
		const { source, calls } = core(null);
		const flow = new ImportFlow(source);
		await flow.start();
		await flow.choose('folder');
		expect(calls.choose).toEqual(['folder']);
		expect(flow.batch).toBeNull();
		expect(calls.check).toEqual([]);
	});
});

/** Renders the sheet open, with an opener button that had focus. */
async function sheet(names: string[] | null, checked?: (i: Item) => Partial<Item>) {
	const c = core(names, checked);
	const flow = new ImportFlow(c.source);
	const opener = document.createElement('button');
	opener.textContent = 'Import';
	document.body.append(opener);
	opener.focus();
	const view = render(ImportSheet, { flow });
	await flow.start();
	await tick();
	return { ...c, flow, opener, view };
}

describe('ImportSheet', () => {
	it('offers the picker when opened empty, and is named with no axe problems', async () => {
		const { view, calls } = await sheet(['a.mp4']);
		const dialog = screen.getByRole('dialog', { name: 'Import a service' });
		expect(document.activeElement).toBe(
			within(dialog).getByRole('button', { name: 'Choose files…' })
		);
		expect(within(dialog).queryByRole('button', { name: 'Start processing' })).toBeNull();
		await expectNoAxeViolations(view.container);
		await userEvent.click(within(dialog).getByRole('button', { name: 'Choose a folder…' }));
		expect(calls.choose).toEqual(['folder']);
	});

	it('fills in the guesses for one recording and starts processing', async () => {
		const user = userEvent.setup();
		const { view, calls, flow } = await sheet(['2026-11-29 Sunday_service.mp4']);
		await user.click(screen.getByRole('button', { name: 'Choose files…' }));
		await tick();
		await tick();
		const title = screen.getByRole('textbox', { name: 'Sermon title' });
		expect(title).toHaveProperty('value', '2026-11-29 Sunday service');
		expect(document.activeElement).toBe(title);
		expect(screen.getByLabelText('Date of the service')).toHaveProperty('value', '2026-11-29');
		expect(screen.getByRole('textbox', { name: 'Preacher' })).toHaveProperty(
			'value',
			'Preacher One'
		);
		expect(screen.getByRole('textbox', { name: 'Church' })).toHaveProperty(
			'value',
			'Example Church'
		);
		expect(screen.getByText(/1\.8 GB · 1 hr 28 min/)).toBeTruthy();
		expect(screen.getByText(/We read the date from the file name/)).toBeTruthy();
		await expectNoAxeViolations(view.container);

		// Recognition options are behind a disclosure.
		await user.click(screen.getByText('Recognition options'));
		await user.selectOptions(screen.getByRole('combobox', { name: 'Language' }), 'auto');
		await user.selectOptions(
			screen.getByRole('combobox', { name: /Speed or accuracy/ }),
			'mostAccurate'
		);

		await user.clear(title);
		await user.type(title, 'Grace in the storm');
		await user.click(screen.getByRole('button', { name: 'Start processing' }));
		expect(calls.start).toHaveLength(1);
		expect(calls.start[0]).toMatchObject({
			process: true,
			recognition: { language: 'auto', speed: 'mostAccurate' },
			items: [{ id: 0, title: 'Grace in the storm', serviceDate: '2026-11-29' }]
		});
		expect(flow.open).toBe(false);
		expect(toasts.items[0]?.message).toBe(
			'Added. It will be processed next. You can keep working.'
		);
	});

	it('shows a plain message for files that cannot be added', async () => {
		const user = userEvent.setup();
		const { view } = await sheet(['notes.txt', 'broken.mp4', 'good.mp3'], (i) =>
			i.name === 'notes.txt'
				? {
						state: 'unsupported',
						message:
							'Sermon Studio cannot read this kind of file. Use an MP4, MOV, MKV, MP3, M4A, WAV or FLAC file.'
					}
				: i.name === 'broken.mp4'
					? {
							state: 'damaged',
							message: 'Sermon Studio could not read this recording. It may be damaged.'
						}
					: READY
		);
		await user.click(screen.getByRole('button', { name: 'Choose files…' }));
		await tick();
		expect(screen.getByRole('dialog', { name: 'Import recordings' })).toBeTruthy();
		const list = screen.getByRole('list', { name: 'Recordings' });
		const rows = within(list).getAllByRole('listitem');
		expect(rows[0].textContent).toContain('Cannot be added.');
		expect(rows[0].textContent).toContain('Sermon Studio cannot read this kind of file.');
		expect(rows[1].textContent).toContain('It may be damaged.');
		expect(within(rows[2]).getByRole('textbox', { name: 'Sermon title' })).toBeTruthy();
		expect(screen.getByRole('status').textContent).toContain('1 recording ready to add.');
		await expectNoAxeViolations(view.container);
	});

	it('gives each of several recordings a title and date, and can leave one out', async () => {
		const user = userEvent.setup();
		const { calls } = await sheet(['2026-11-01 A.mp4', '2026-11-08 B.mp4']);
		await user.click(screen.getByRole('button', { name: 'Choose files…' }));
		await tick();
		expect(screen.getAllByRole('textbox', { name: 'Sermon title' })).toHaveLength(2);
		await user.click(screen.getByRole('button', { name: 'Leave out 2026-11-01 A.mp4' }));
		expect(screen.getByRole('button', { name: 'Put back 2026-11-01 A.mp4' })).toBe(
			document.activeElement
		);
		await user.click(screen.getByRole('button', { name: 'Add without processing' }));
		expect(calls.start[0].process).toBe(false);
		expect(calls.start[0].items.map((i) => i.id)).toEqual([1]);
		expect(toasts.items[0]?.message).toBe('Added. Start processing when you are ready.');
	});

	it('moves to the first problem when the details are not right', async () => {
		const user = userEvent.setup();
		const { calls } = await sheet(['a.mp4']);
		await user.click(screen.getByRole('button', { name: 'Choose files…' }));
		await tick();
		const title = screen.getByRole('textbox', { name: 'Sermon title' });
		await user.clear(title);
		await user.click(screen.getByRole('button', { name: 'Start processing' }));
		await tick();
		expect(calls.start).toEqual([]);
		expect(title.getAttribute('aria-invalid')).toBe('true');
		expect(document.activeElement).toBe(title);
		expect(screen.getByText('Enter the sermon title')).toBeTruthy();
	});

	it('closes with Escape, adds nothing and gives focus back', async () => {
		const user = userEvent.setup();
		const { calls, opener, flow } = await sheet(['a.mp4']);
		await user.click(screen.getByRole('button', { name: 'Choose files…' }));
		await tick();
		await user.keyboard('{Escape}');
		await tick();
		expect(flow.open).toBe(false);
		expect(calls.cancel).toEqual([1]);
		expect(calls.start).toEqual([]);
		expect(document.activeElement).toBe(opener);
	});

	it('is worked from the keyboard alone', async () => {
		const user = userEvent.setup();
		const { calls } = await sheet(['2026-11-29 Morning.wav']);
		// Focus starts on Choose files…; Enter opens the picker.
		await user.keyboard('{Enter}');
		await tick();
		await tick();
		expect(document.activeElement).toBe(screen.getByRole('textbox', { name: 'Sermon title' }));
		// Tab through to Start processing and press it.
		let guard = 0;
		while (
			document.activeElement !== screen.getByRole('button', { name: 'Start processing' }) &&
			guard++ < 30
		) {
			await user.tab();
		}
		await user.keyboard('{Enter}');
		expect(calls.start).toHaveLength(1);
	});
});
