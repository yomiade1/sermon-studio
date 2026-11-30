// @vitest-environment jsdom
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { expectNoAxeViolations } from '../components/axe';
import AppearanceSettings from './AppearanceSettings.svelte';
import Recovery from './Recovery.svelte';
import LibraryList from './LibraryList.svelte';
import RowMenu from './RowMenu.svelte';
import Sidebar from './Sidebar.svelte';
import { ROW_STATES, removedWords } from './mock';
import { appearance, applyAppearance, DEFAULT_APPEARANCE } from './appearance.svelte';
import { DEFAULT_SETTINGS } from '../settings/settings.svelte';
import type { LibraryFilter, LibrarySort, Settings } from './bridge';
import {
	FIRST_PAGE,
	LibraryView,
	groupsByMonth,
	NEXT_PAGE,
	SEARCH_WAIT,
	type LibrarySource,
	type Row
} from './library.svelte';
import { toasts } from '../components/toasts.svelte';
import { cycleRegion } from './regions';

afterEach(() => {
	clearMocks();
	vi.useRealTimers();
	toasts.clear();
});

function item(i: number): Row {
	return {
		id: `p${i}`,
		title: `Sermon ${i}`,
		details: '',
		month: 'November 2026',
		status: 'Published',
		tone: 'done',
		percent: null,
		line: null
	};
}

/**
 * A source with `total` rows that records each call and can hold answers
 * back. A search finds the first three rows; removed rows leave the list.
 */
function source(total: number) {
	const calls: {
		filter: LibraryFilter;
		query: string;
		sort: LibrarySort;
		after: string | null;
		limit: number;
	}[] = [];
	const held: (() => void)[] = [];
	const hidden = new Set<string>();
	const changes: [string, string[]][] = [];
	let hold = false;
	let sequence = 0;
	const all = () => Array.from({ length: total }, (_, k) => item(k));
	const src: LibrarySource = {
		libraryList: async (filter, query, sort, after, limit) => {
			calls.push({ filter, query, sort, after, limit });
			if (hold) await new Promise<void>((resolve) => held.push(resolve));
			const shown = all().filter((r) => (filter === 'removed') === hidden.has(r.id));
			const found = query ? shown.slice(0, 3) : shown;
			const start = after === null ? 0 : Number(after);
			const items = found.slice(start, start + limit);
			const end = start + items.length;
			const next = end < found.length ? String(end) : null;
			return {
				status: 'ok',
				data: { items, next, total: found.length, linesSkipped: false, sequence }
			};
		},
		libraryCount: () =>
			Promise.resolve({
				status: 'ok',
				data: {
					all: total - hidden.size,
					needsYou: 0,
					working: 0,
					published: total - hidden.size,
					removed: hidden.size,
					sequence
				}
			}),
		libraryNextUp: () =>
			Promise.resolve({
				status: 'ok',
				data: { item: item(0), what: 'The transcript is ready.' }
			}),
		projectRemove: (ids) => {
			changes.push(['remove', ids]);
			ids.forEach((id) => hidden.add(id));
			return Promise.resolve({ status: 'ok', data: { count: ids.length, sequence: ++sequence } });
		},
		projectRestore: (ids) => {
			changes.push(['restore', ids]);
			ids.forEach((id) => hidden.delete(id));
			return Promise.resolve({ status: 'ok', data: { count: ids.length, sequence: ++sequence } });
		}
	};
	return {
		src,
		calls,
		changes,
		hidden,
		hold: (on: boolean) => (hold = on),
		release: () => held.splice(0).forEach((r) => r())
	};
}

describe('the Library list', () => {
	it('shows a small first page, then reads the rest in large pages', async () => {
		const s = source(1_000);
		const view = new LibraryView(s.src);
		await view.reload();
		expect(view.items).toHaveLength(FIRST_PAGE);
		expect(view.complete).toBe(false);
		await view.rest;
		expect(view.items).toHaveLength(1_000);
		expect(view.complete).toBe(true);
		expect(s.calls.map((c) => c.limit)).toEqual([FIRST_PAGE, NEXT_PAGE, NEXT_PAGE]);
		expect(new Set(view.items.map((i) => i.id)).size).toBe(1_000);
	});

	it('waits for typing to pause, then searches once for the last words', async () => {
		vi.useFakeTimers();
		const s = source(100);
		const view = new LibraryView(s.src);
		for (const q of ['g', 'gr', 'gra', 'grac', 'grace']) {
			view.search(q);
			await vi.advanceTimersByTimeAsync(SEARCH_WAIT / 3);
		}
		expect(s.calls).toHaveLength(0);
		await vi.advanceTimersByTimeAsync(SEARCH_WAIT);
		expect(s.calls.map((c) => c.query)).toEqual(['grace']);
		expect(view.shownQuery).toBe('grace');
	});

	it('reads again in the order chosen', async () => {
		const s = source(10);
		const view = new LibraryView(s.src);
		await view.reload();
		await view.setSort('title');
		expect(s.calls.map((c) => c.sort)).toEqual(['newest', 'title']);
		expect(view.shownSort).toBe('title');
		expect(view.total).toBe(10);
	});

	it('removes only the chosen rows that are shown, and Undo puts them back', async () => {
		const s = source(10);
		const view = new LibraryView(s.src);
		await view.reload();
		view.startSelecting('p1');
		view.toggle('p2');
		view.toggle('p7');
		// A search hides p7: it stays chosen, but is not acted on.
		view.query = 'sermon';
		await view.reload();
		expect(view.chosen.map((r) => r.id)).toEqual(['p1', 'p2']);
		await view.remove([...view.selected]);
		expect(s.changes).toEqual([['remove', ['p1', 'p2']]]);
		expect(view.selected.has('p7')).toBe(true);
		const removed = toasts.items.at(-1);
		expect(removed?.message).toBe('Removed 2 sermons. Their recordings and files are kept.');
		expect(removed?.action?.label).toBe('Undo');
		await view.loadCounts();
		expect(view.counts?.removed).toBe(2);

		toasts.act(removed?.id ?? 0);
		await vi.waitFor(() => expect(s.changes).toHaveLength(2));
		expect(s.changes[1]).toEqual(['restore', ['p1', 'p2']]);
		await vi.waitFor(() =>
			expect(toasts.items.at(-1)?.message).toBe('2 sermons are back in the library.')
		);
	});

	it('names one removed sermon, and puts back from Recently removed', async () => {
		const s = source(5);
		const view = new LibraryView(s.src);
		await view.reload();
		await view.remove(['p3']);
		expect(toasts.items.at(-1)?.message).toBe(
			'Removed “Sermon 3”. The recording and its files are kept.'
		);
		await view.setFilter('removed');
		expect(view.items.map((r) => r.id)).toEqual(['p3']);
		await view.restore(['p3']);
		expect(s.changes.at(-1)).toEqual(['restore', ['p3']]);
		expect(toasts.items.at(-1)?.message).toBe('Put “Sermon 3” back in the library.');
		expect(view.items).toEqual([]);
	});

	it('lists Recently removed without month headings, whatever the order', async () => {
		const s = source(5);
		const view = new LibraryView(s.src);
		await view.reload();
		expect(groupsByMonth(view.shownSort, view.shownFilter)).toBe(true);
		await view.setFilter('removed');
		expect(view.shownFilter).toBe('removed');
		for (const sort of ['newest', 'oldest', 'changed', 'title'] as const) {
			expect(groupsByMonth(sort, 'removed')).toBe(false);
		}
		expect(groupsByMonth('changed')).toBe(false);
	});

	it('says how long ago a sermon was removed, as the core does', () => {
		const HOUR = 3_600_000;
		const DAY = 24 * HOUR;
		const now = 1_800_000_000_000;
		const said = (ago: number) => removedWords(now - ago, now);
		expect(said(0)).toBe('Removed just now');
		expect(said(-5)).toBe('Removed just now');
		expect(said(HOUR)).toBe('Removed 1 hour ago');
		expect(said(23 * HOUR)).toBe('Removed 23 hours ago');
		expect(said(DAY)).toBe('Removed 1 day ago');
		expect(said(3 * DAY + HOUR)).toBe('Removed 3 days ago');
		expect(said(14 * DAY)).toBe('Removed 2 weeks ago');
		expect(said(60 * DAY)).toBe('Removed 2 months ago');
		expect(said(800 * DAY)).toBe('Removed 2 years ago');
	});

	it('chooses every row shown once all pages are in', async () => {
		const s = source(700);
		const view = new LibraryView(s.src);
		await view.reload();
		view.startSelecting();
		await view.selectAllShown();
		expect(view.chosen).toHaveLength(700);
		await view.setFilter('published');
		expect(view.selecting).toBe(false);
		expect(view.selected.size).toBe(0);
	});

	it('reads the Next up card with the counts', async () => {
		const view = new LibraryView(source(3).src);
		await view.loadCounts();
		expect(view.nextUp?.item.id).toBe('p0');
	});

	it('drops the answer to a read that a newer one replaced', async () => {
		const s = source(100);
		const view = new LibraryView(s.src);
		s.hold(true);
		view.query = 'old';
		const first = view.reload();
		s.hold(false);
		view.query = 'new';
		await view.reload();
		s.release();
		await first;
		expect(view.shownQuery).toBe('new');
		expect(view.items).toHaveLength(3);
	});

	it('shows the error the core sends', async () => {
		const inUse = () =>
			Promise.resolve({ status: 'error' as const, error: { kind: 'inUse' as const } });
		const view = new LibraryView({
			libraryList: inUse,
			libraryCount: inUse,
			libraryNextUp: inUse,
			projectRemove: inUse,
			projectRestore: inUse
		});
		await view.reload();
		expect(view.error).toEqual({ kind: 'inUse' });
		expect(view.loaded).toBe(true);
	});
});

describe('appearance', () => {
	it('puts each choice on the page root', () => {
		const root = document.createElement('html');
		applyAppearance(
			{ theme: 'dark', textSize: 'extraLarge', higherContrast: true, reducedMotion: true },
			root
		);
		expect(root.dataset).toMatchObject({
			theme: 'dark',
			textSize: 'extra-large',
			contrast: 'more',
			motion: 'less'
		});
		applyAppearance(DEFAULT_APPEARANCE, root);
		expect(root.getAttributeNames()).toEqual([]);
	});

	it('shows the choices it is given and reports each change', async () => {
		const changes: [string, unknown][] = [];
		const user = userEvent.setup();
		const { container } = render(AppearanceSettings, {
			value: { ...DEFAULT_APPEARANCE, theme: 'dark' },
			onchange: (key: string, value: unknown) => changes.push([key, value])
		});
		await expectNoAxeViolations(container);
		expect(screen.getByRole('radio', { name: 'Dark' }).getAttribute('aria-checked')).toBe('true');
		await user.click(screen.getByRole('radio', { name: 'Large' }));
		await user.click(screen.getByRole('switch', { name: 'Higher contrast' }));
		expect(changes).toEqual([
			['textSize', 'large'],
			['higherContrast', true]
		]);
	});

	it('switching light and dark saves at once, keeping the other settings', async () => {
		const saved: Settings[] = [];
		const all: Settings = {
			appearance: { ...DEFAULT_APPEARANCE },
			recognition: { speed: 'faster', device: 'processor', threads: 2 },
			files: { outputFolder: 'D:\\Sermons' }
		};
		mockIPC((cmd, args) => {
			if (cmd === 'settings_get') return all;
			if (cmd === 'settings_set') {
				const s = (args as { settings: Settings }).settings;
				saved.push(s);
				return s;
			}
			throw new Error(cmd);
		});
		await appearance.load();
		await appearance.set('theme', 'dark');
		expect(document.documentElement.dataset.theme).toBe('dark');
		expect(saved).toEqual([{ ...all, appearance: { ...DEFAULT_APPEARANCE, theme: 'dark' } }]);
		applyAppearance(DEFAULT_APPEARANCE);
		appearance.current = { ...DEFAULT_APPEARANCE };
	});

	it('says when a change could not be saved', async () => {
		mockIPC((cmd) => {
			if (cmd === 'settings_get') return { ...DEFAULT_SETTINGS };
			// eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
			return Promise.reject({ kind: 'unavailable', message: 'No disk.' });
		});
		await appearance.load();
		await appearance.set('theme', 'dark');
		expect(appearance.problem).toBe('That change shows now, but it could not be saved.');
		applyAppearance(DEFAULT_APPEARANCE);
		appearance.current = { ...DEFAULT_APPEARANCE };
		appearance.problem = null;
	});
});

/** The row states in the parity checklist (Recordings), as the core words them. */
const CHECKLIST_STATES = [
	'Not processed yet',
	'Preparing the audio · 12%',
	'Listening to the service · 42%',
	'Finding the sermon · 85%',
	'Saving the sermon audio · 30%',
	'Writing the transcript · 64%',
	'Creating files · 90%',
	'Boundaries to check',
	'Transcript to review',
	'Published',
	'Needs retry',
	'Paused',
	'Stopped',
	'Ready to carry on'
];

function stateRow(i: number): Row {
	const [status, tone, percent] = ROW_STATES[i];
	return { ...item(i), status, tone, percent };
}

/** The ids each row button's description points at, as text. */
function described(button: HTMLElement): string[] {
	return (button.getAttribute('aria-describedby') ?? '')
		.split(' ')
		.map((id) => document.getElementById(id)?.textContent?.trim() ?? '');
}

describe('the Library rows', () => {
	// jsdom has no ResizeObserver; the list only uses it to measure again.
	beforeAll(() => {
		vi.stubGlobal(
			'ResizeObserver',
			class {
				observe() {}
				disconnect() {}
			}
		);
	});
	afterAll(() => vi.unstubAllGlobals());

	it('cover every row state in the checklist', () => {
		expect(ROW_STATES.map(([status]) => status)).toEqual(CHECKLIST_STATES);
	});

	it('say each row state with the title, and pass axe', async () => {
		// jsdom has no layout, so the list draws the rows that fit its default height.
		const items = [0, 1, 2, 3, 4, 5, 6].map(stateRow);
		const { container } = render(LibraryList, { items, label: 'Sermons', grouped: false });
		for (const row of items) {
			const button = screen.getByRole('button', { name: row.title });
			expect(described(button)).toContain(row.status);
		}
		await expectNoAxeViolations(container);
		const later = [7, 8, 9, 10, 11, 12, 13].map(stateRow);
		const second = render(LibraryList, { items: later, label: 'More sermons', grouped: false });
		for (const row of later) {
			const button = second.getAllByRole('button', { name: row.title })[0];
			expect(described(button)).toContain(row.status);
		}
		await expectNoAxeViolations(second.container);
	});

	it('read a found line with its time in words, and open at it', async () => {
		const onopen = vi.fn();
		const found: Row = {
			...item(1),
			line: {
				cue: '42',
				cut: 'cut-1',
				time: '12:34',
				spokenTime: '12 minutes 34 seconds',
				parts: [
					{ text: 'She gave all at ', marked: false },
					{ text: 'Zarephath', marked: true },
					{ text: '.', marked: false }
				]
			}
		};
		const { container } = render(LibraryList, { items: [found], label: 'Sermons', onopen });
		const button = screen.getByRole('button', { name: 'Sermon 1' });
		// The description holds the words for screen readers; the clock time and
		// the marks are only drawn (aria-hidden), so they are not read twice.
		const detail = described(button).find((t) => t.startsWith('Found'));
		expect(
			detail?.startsWith(
				'Found in the transcript at 12 minutes 34 seconds: She gave all at Zarephath.'
			)
		).toBe(true);
		const mark = container.querySelector('mark');
		expect(mark?.textContent).toBe('Zarephath');
		expect(mark?.closest('[aria-hidden="true"]')).toBeTruthy();
		await userEvent.setup().click(button);
		expect(onopen).toHaveBeenCalledWith(found);
		await expectNoAxeViolations(container);
	});

	it('offer a menu for each row, and tick boxes while selecting', async () => {
		const user = userEvent.setup();
		const onaction = vi.fn();
		const ontoggle = vi.fn();
		const items = [item(1), item(2)];
		const { container, rerender } = render(LibraryList, {
			items,
			label: 'Sermons',
			onaction,
			ontoggle
		});
		// The real menu is made when the pointer reaches the row.
		const more = () => screen.getByRole('button', { name: 'More actions for Sermon 2' });
		expect(more().hasAttribute('aria-controls')).toBe(false);
		await user.hover(more());
		await user.click(more());
		const remove = screen.getByRole('menuitem', { name: 'Remove from the library' });
		await expectNoAxeViolations(container);
		await user.click(remove);
		expect(onaction).toHaveBeenCalledWith(items[1], 'remove');

		await rerender({ selecting: true, selected: new Set(['p1']) });
		const tick = screen.getByRole('checkbox', { name: 'Choose Sermon 1' });
		expect((tick as HTMLInputElement).checked).toBe(true);
		await user.click(screen.getByRole('checkbox', { name: 'Choose Sermon 2' }));
		expect(ontoggle).toHaveBeenCalledWith(items[1], true);
		await expectNoAxeViolations(container);

		await rerender({ removed: true, selecting: false });
		await user.hover(screen.getByRole('button', { name: 'More actions for Sermon 1' }));
		await user.click(screen.getByRole('button', { name: 'More actions for Sermon 1' }));
		await user.click(screen.getByRole('menuitem', { name: 'Put back in the library' }));
		expect(onaction).toHaveBeenCalledWith(items[0], 'restore');
	});
});

describe('a row menu before it is made', () => {
	it('keeps focus when reached by Tab, and opens on Enter', async () => {
		const user = userEvent.setup();
		const onselect = vi.fn();
		const { container } = render(RowMenu, {
			id: 'p1',
			label: 'More actions for Sermon 1',
			items: () => [{ id: 'open', label: 'Open' }],
			onselect
		});
		await user.tab();
		await vi.waitFor(() =>
			expect(document.activeElement?.getAttribute('aria-label')).toBe('More actions for Sermon 1')
		);
		await user.keyboard('{Enter}');
		await vi.waitFor(() =>
			expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Open' }))
		);
		await user.keyboard('{Enter}');
		expect(onselect).toHaveBeenCalledWith('open');
		await expectNoAxeViolations(container);
	});

	it('opens on the first press of a pointer', async () => {
		const user = userEvent.setup();
		render(RowMenu, {
			id: 'p1',
			label: 'More actions for Sermon 1',
			items: () => [{ id: 'open', label: 'Open' }],
			onselect: () => {}
		});
		await user.pointer({
			keys: '[MouseLeft>]',
			target: screen.getByRole('button', { name: 'More actions for Sermon 1' })
		});
		await vi.waitFor(() => expect(screen.getByRole('menuitem', { name: 'Open' })).toBeTruthy());
	});
});

describe('the sidebar', () => {
	it('names each filter with its count and marks the one shown', async () => {
		const onfilter = vi.fn();
		const { container } = render(Sidebar, {
			filter: 'needsYou',
			counts: { all: 1000, needsYou: 300, working: 100, published: 1, removed: 2, sequence: 0 },
			open: false,
			onfilter,
			onsettings: () => {},
			onhelp: () => {},
			onclose: () => {}
		});
		const current = screen.getByRole('button', { name: /Needs you.*300 sermons/ });
		expect(current.getAttribute('aria-current')).toBe('page');
		expect(screen.getByRole('button', { name: /Published.*1 sermon$/ })).toBeTruthy();
		expect(screen.getByRole('button', { name: /Recently removed.*2 sermons/ })).toBeTruthy();
		await userEvent.setup().click(screen.getByRole('button', { name: /All sermons/ }));
		expect(onfilter).toHaveBeenCalledWith('all');
		await expectNoAxeViolations(container);
	});
});

describe('the recovery screen', () => {
	it('takes focus and offers a reload', async () => {
		const onreload = vi.fn();
		const { container } = render(Recovery, { onreload });
		const heading = screen.getByRole('heading', { level: 1, name: 'Something went wrong' });
		await vi.waitFor(() => expect(document.activeElement).toBe(heading));
		await userEvent.setup().click(screen.getByRole('button', { name: 'Reload the window' }));
		expect(onreload).toHaveBeenCalled();
		await expectNoAxeViolations(container);
	});
});

describe('F6', () => {
	it('moves through the regions and back', () => {
		document.body.innerHTML = `
			<header data-region tabindex="-1"><button id="b">search</button></header>
			<nav data-region tabindex="-1"><button id="c">All sermons</button></nav>
			<main data-region tabindex="-1"></main>`;
		const order = [cycleRegion(), cycleRegion(), cycleRegion(), cycleRegion()].map(
			(r) => r?.tagName
		);
		expect(order).toEqual(['HEADER', 'NAV', 'MAIN', 'HEADER']);
		expect(cycleRegion(true)?.tagName).toBe('MAIN');
		// A region with no control takes focus itself.
		expect(document.activeElement?.tagName).toBe('MAIN');
		document.body.innerHTML = '';
	});
});

describe('shell files use tokens, not colours', () => {
	const sources = import.meta.glob<string>(
		['./*.svelte', './*.css', '../../routes/(app)/*.svelte'],
		{
			query: '?raw',
			import: 'default',
			eager: true
		}
	);

	it('finds the files', () => {
		expect(Object.keys(sources).length).toBeGreaterThan(8);
	});

	it.each(Object.entries(sources))('%s has no colour literals', (_file, src) => {
		expect(src).not.toMatch(/#[0-9a-fA-F]{3,8}\b(?![\w-])/);
		expect(src).not.toMatch(/\b(rgb|rgba|hsl|hsla|oklch)\(/);
	});
});
