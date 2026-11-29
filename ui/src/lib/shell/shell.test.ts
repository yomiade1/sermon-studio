// @vitest-environment jsdom
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { expectNoAxeViolations } from '../components/axe';
import AppearanceSettings from './AppearanceSettings.svelte';
import Recovery from './Recovery.svelte';
import Sidebar from './Sidebar.svelte';
import { appearance, applyAppearance, DEFAULT_APPEARANCE } from './appearance.svelte';
import type { LibraryFilter, LibraryItem, Settings } from './bridge';
import {
	FIRST_PAGE,
	LibraryView,
	NEXT_PAGE,
	SEARCH_WAIT,
	type LibrarySource
} from './library.svelte';
import { cycleRegion } from './regions';

afterEach(() => {
	clearMocks();
	vi.useRealTimers();
});

function item(i: number): LibraryItem {
	return {
		id: `p${i}`,
		title: `Sermon ${i}`,
		details: '',
		month: 'November 2026',
		status: 'Published',
		tone: 'done'
	};
}

/** A source with `total` rows that records each call and can hold answers back. */
function source(total: number) {
	const calls: { filter: LibraryFilter; query: string; after: string | null; limit: number }[] = [];
	const held: (() => void)[] = [];
	let hold = false;
	const src: LibrarySource = {
		libraryList: async (filter, query, after, limit) => {
			calls.push({ filter, query, after, limit });
			if (hold) await new Promise<void>((resolve) => held.push(resolve));
			const start = after === null ? 0 : Number(after.slice(1)) + 1;
			const n = query ? Math.min(3, total) : total;
			const items = Array.from({ length: Math.max(0, Math.min(limit, n - start)) }, (_, k) =>
				item(start + k)
			);
			const next = start + items.length < n ? items[items.length - 1].id : null;
			return { status: 'ok', data: { items, next, sequence: 0 } };
		},
		libraryCount: () =>
			Promise.resolve({
				status: 'ok',
				data: { all: total, needsYou: 0, working: 0, published: total, sequence: 0 }
			})
	};
	return {
		src,
		calls,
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
		const view = new LibraryView({
			libraryList: () => Promise.resolve({ status: 'error', error: { kind: 'inUse' } }),
			libraryCount: () => Promise.resolve({ status: 'error', error: { kind: 'inUse' } })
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

	it('saves a change and shows it at once', async () => {
		const saved: Settings[] = [];
		mockIPC((cmd, args) => {
			if (cmd === 'settings_set') {
				const s = (args as { settings: Settings }).settings;
				saved.push(s);
				return s;
			}
			throw new Error(cmd);
		});
		const user = userEvent.setup();
		const { container } = render(AppearanceSettings);
		await expectNoAxeViolations(container);
		await user.click(screen.getByRole('radio', { name: 'Large' }));
		expect(document.documentElement.dataset.textSize).toBe('large');
		await user.click(screen.getByRole('switch', { name: 'Higher contrast' }));
		expect(document.documentElement.dataset.contrast).toBe('more');
		await vi.waitFor(() => expect(saved).toHaveLength(2));
		expect(saved[1].appearance).toEqual({
			...DEFAULT_APPEARANCE,
			textSize: 'large',
			higherContrast: true
		});
		applyAppearance(DEFAULT_APPEARANCE);
		appearance.current = { ...DEFAULT_APPEARANCE };
	});

	it('says when a change could not be saved', async () => {
		// eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
		mockIPC(() => Promise.reject({ kind: 'unavailable', message: 'No disk.' }));
		const user = userEvent.setup();
		render(AppearanceSettings);
		await user.click(screen.getByRole('radio', { name: 'Dark' }));
		expect(
			await screen.findByText('That change shows now, but it could not be saved.')
		).toBeTruthy();
		applyAppearance(DEFAULT_APPEARANCE);
		appearance.current = { ...DEFAULT_APPEARANCE };
		appearance.problem = null;
	});
});

describe('the sidebar', () => {
	it('names each filter with its count and marks the one shown', async () => {
		const onfilter = vi.fn();
		const { container } = render(Sidebar, {
			filter: 'needsYou',
			counts: { all: 1000, needsYou: 300, working: 100, published: 1, sequence: 0 },
			open: false,
			onfilter,
			onsettings: () => {},
			onhelp: () => {},
			onclose: () => {}
		});
		const current = screen.getByRole('button', { name: /Needs you.*300 sermons/ });
		expect(current.getAttribute('aria-current')).toBe('page');
		expect(screen.getByRole('button', { name: /Published.*1 sermon$/ })).toBeTruthy();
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
