/**
 * The app shell in a browser, against the mock core (`src/lib/shell/mock.ts`)
 * with a library of 1,000 sermons: start-up, the virtualised list, search, F6,
 * the command palette, appearance settings, the recovery screen, accessibility
 * with axe, and stalls while scrolling (none over 50 ms, also with the CPU
 * slowed four times).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

const viewport = (page: Page) => page.getByTestId('library-viewport');
const rows = (page: Page) => viewport(page).locator('li.row');

async function open(page: Page, query = '') {
	await page.goto(`/${query}`);
	await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	await expect(page.getByRole('status').filter({ hasText: '1,000 sermons' })).toBeVisible();
}

test.describe('start-up', () => {
	test('the shell shows the library and tells the core it is ready', async ({ page }) => {
		await open(page);
		await expect(page.getByRole('banner')).toBeVisible();
		await expect(page.getByRole('navigation', { name: 'Library' })).toBeVisible();
		await expect(page.getByRole('button', { name: /All sermons.*1,000 sermons/ })).toHaveAttribute(
			'aria-current',
			'page'
		);
		await expect(rows(page).first()).toContainText('Grace in the storm (1)');
		await expect(page.getByRole('heading', { level: 2, name: 'November 2026' })).toBeVisible();
		const calls = await page.evaluate(() =>
			(window.__ssMock?.calls ?? []).map((c) => [c.cmd, JSON.stringify(c.args)])
		);
		expect(calls).toContainEqual(['app_ready', JSON.stringify({ mark: 'firstPaint' })]);
		expect(calls).toContainEqual(['app_ready', JSON.stringify({ mark: 'libraryShown' })]);
		const ready = calls.findIndex(([cmd]) => cmd === 'app_ready');
		const firstList = calls.findIndex(([cmd]) => cmd === 'library_list');
		expect(ready, 'the window is shown before the list is read').toBeLessThan(firstList);
	});

	test('only the rows in view are in the page', async ({ page }) => {
		await open(page);
		const count = await rows(page).count();
		expect(count).toBeGreaterThan(5);
		expect(count).toBeLessThan(40);
		await viewport(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
		await expect(rows(page).last()).toContainText('(84)');
		expect(await rows(page).count()).toBeLessThan(40);
	});
});

test.describe('library', () => {
	test('search narrows the list and says when nothing matches', async ({ page }) => {
		await open(page);
		const search = page.getByRole('searchbox', { name: 'Search this list' });
		await search.fill('emmaus');
		await expect(page.getByRole('status').filter({ hasText: /sermons match/ })).toHaveText(
			'83 sermons match'
		);
		for (const title of await rows(page).locator('h3').allTextContents()) {
			expect(title).toContain('Emmaus');
		}
		await search.fill('zzzz');
		await expect(page.getByText('No sermons match “zzzz”')).toBeVisible();
		await search.fill('');
		await expect(page.getByRole('status').filter({ hasText: '1,000 sermons' })).toBeVisible();
	});

	test('typing quickly reads the list once, for the last words', async ({ page }) => {
		await open(page, '?mockDelay=30');
		const before = await page.evaluate(() => window.__ssMock?.calls.length ?? 0);
		await page.getByRole('searchbox', { name: 'Search this list' }).pressSequentially('grace', {
			delay: 20
		});
		await expect(page.getByRole('status').filter({ hasText: /match/ })).toBeVisible();
		const searches = await page.evaluate(
			(from) =>
				(window.__ssMock?.calls ?? [])
					.slice(from)
					// First pages only: the rest of the list may still be arriving.
					.filter((c) => c.cmd === 'library_list' && (c.args as { after: unknown }).after === null)
					.map((c) => (c.args as { query: string }).query),
			before
		);
		expect(new Set(searches)).toEqual(new Set(['grace']));
	});

	test('a sidebar filter shows only its sermons', async ({ page }) => {
		await open(page);
		await page.getByRole('button', { name: /^Published/ }).click();
		await expect(page.getByRole('heading', { level: 1, name: 'Published' })).toBeVisible();
		await expect(page.getByRole('status').filter({ hasText: '500 sermons' })).toBeVisible();
		for (const status of await rows(page).locator('.status').allTextContents()) {
			expect(status.trim()).toBe('Published');
		}
	});

	test('arrow keys move along the list and keep the row in view', async ({ page }) => {
		await open(page);
		await rows(page).first().locator('h3 button').focus();
		for (let i = 0; i < 30; i++) await page.keyboard.press('ArrowDown');
		await expect(page.locator(':focus')).toHaveText('Rest for the restless (3)');
		await page.keyboard.press('Control+End');
		await expect(page.locator(':focus')).toHaveText('Bread for the journey (84)');
		await page.keyboard.press('Control+Home');
		await expect(page.locator(':focus')).toHaveText('Grace in the storm (1)');
	});

	test('a library open in another window is explained', async ({ page }) => {
		// The mock answers as the core does when another copy holds the library lock.
		await page.goto('/?mockError=inUse');
		await expect(page.getByText('The library could not be read.')).toBeVisible();
		await expect(
			page.getByText('This library is open in another Sermon Studio window. Close that one first.')
		).toBeVisible();
		await axe(page, 'library in use');
	});
});

test.describe('keyboard', () => {
	test('F6 moves between the top bar, the sidebar and the page', async ({ page }) => {
		await open(page);
		await page.keyboard.press('F6');
		await expect(page.getByRole('button', { name: 'Search sermons and commands' })).toBeFocused();
		await page.keyboard.press('F6');
		// The sidebar's first control.
		await expect(
			page
				.getByRole('navigation', { name: 'Library' })
				.getByRole('button', { name: 'Import a service' })
		).toBeFocused();
		await page.keyboard.press('F6');
		await expect(page.getByRole('searchbox', { name: 'Search this list' })).toBeFocused();
		await page.keyboard.press('F6');
		await expect(page.getByRole('button', { name: 'Search sermons and commands' })).toBeFocused();
		await page.keyboard.press('Shift+F6');
		await expect(page.getByRole('searchbox', { name: 'Search this list' })).toBeFocused();
	});

	test('the command palette runs a command and gives focus back', async ({ page }) => {
		await open(page);
		await page.keyboard.press('Control+k');
		const box = page.getByRole('combobox', { name: 'Search sermons and commands' });
		await expect(box).toBeFocused();
		await axe(page, 'palette open');
		await box.fill('published');
		await page.keyboard.press('Enter');
		await expect(page.getByRole('heading', { level: 1, name: 'Published' })).toBeVisible();
		await expect(box).toBeHidden();

		await page.keyboard.press('Control+k');
		await expect(box).toBeFocused();
		await box.fill('dark');
		await page.keyboard.press('Enter');
		await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
	});
});

test.describe('appearance', () => {
	test('each setting shows as a preview and is kept on Save', async ({ page }) => {
		await open(page);
		await page.getByRole('button', { name: 'Settings' }).first().click();
		const sheet = page.getByRole('dialog', { name: 'Settings' });
		await expect(sheet).toBeVisible();
		await axe(page, 'settings open');

		const html = page.locator('html');
		await sheet.getByRole('radio', { name: 'Dark' }).click();
		await expect(html).toHaveAttribute('data-theme', 'dark');
		await sheet.getByRole('radio', { name: 'Extra large' }).click();
		await expect(html).toHaveAttribute('data-text-size', 'extra-large');
		await sheet.getByRole('switch', { name: 'Higher contrast' }).click();
		await expect(html).toHaveAttribute('data-contrast', 'more');
		await sheet.getByRole('switch', { name: 'Reduce motion' }).click();
		await expect(html).toHaveAttribute('data-motion', 'less');
		const size = await html.evaluate((el) => getComputedStyle(el).fontSize);
		expect(size).toBe('20.8px');
		await axe(page, 'dark, extra large, higher contrast');
		await sheet.getByRole('button', { name: 'Save' }).click();
		await expect(sheet).toBeHidden();

		await page.reload();
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		await expect(html).toHaveAttribute('data-theme', 'dark');
		await expect(html).toHaveAttribute('data-text-size', 'extra-large');
		await expect(html).toHaveAttribute('data-contrast', 'more');
		await expect(html).toHaveAttribute('data-motion', 'less');

		await page.getByRole('button', { name: 'Settings' }).first().click();
		await sheet.getByRole('radio', { name: 'Auto' }).click();
		await expect(html).not.toHaveAttribute('data-theme');
		await sheet.getByRole('radio', { name: 'Standard' }).click();
		await expect(html).not.toHaveAttribute('data-text-size');
		// Escape cancels: the saved look comes back.
		await page.keyboard.press('Escape');
		await expect(sheet).toBeHidden();
		await expect(html).toHaveAttribute('data-theme', 'dark');
		await expect(html).toHaveAttribute('data-text-size', 'extra-large');
	});
});

test.describe('recovery', () => {
	test('a problem in the core shows the recovery screen', async ({ page }) => {
		await open(page);
		await page.evaluate(() => window.__ssMock?.fail());
		const heading = page.getByRole('heading', { level: 1, name: 'Something went wrong' });
		await expect(heading).toBeFocused();
		await axe(page, 'recovery screen');
		await page.getByRole('button', { name: 'Reload the window' }).click();
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	});

	test('a problem in the interface is logged without the words on screen', async ({ page }) => {
		await open(page);
		await page.evaluate(() => {
			setTimeout(() => {
				throw new TypeError('Grace in the storm (1) broke');
			});
		});
		await expect(page.getByRole('heading', { name: 'Something went wrong' })).toBeVisible();
		const problems = await page.evaluate(() => window.__ssMock?.problems ?? []);
		expect(problems).toHaveLength(1);
		expect(problems[0].kind).toBe('TypeError');
		expect(JSON.stringify(problems)).not.toContain('Grace');
	});
});

const looks = [
	{ name: 'light', colorScheme: 'light' as const },
	{ name: 'dark from Windows', colorScheme: 'dark' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const },
	{ name: 'forced colours, dark', colorScheme: 'dark' as const, forcedColors: 'active' as const }
];

for (const look of looks) {
	test(`no axe problems: ${look.name}`, async ({ page }) => {
		await page.emulateMedia({
			colorScheme: look.colorScheme,
			forcedColors: look.forcedColors ?? 'none'
		});
		await open(page);
		await axe(page, look.name);
		await viewport(page).evaluate((el) => (el.scrollTop = 20_000));
		await axe(page, `${look.name}, scrolled`);
	});
}

test('narrow window: the sidebar is a drawer', async ({ page }) => {
	await page.setViewportSize({ width: 400, height: 700 });
	await open(page);
	await expect(page.getByRole('navigation', { name: 'Library' })).toBeHidden();
	await page.getByRole('button', { name: 'Open the sidebar' }).click();
	await expect(page.getByRole('navigation', { name: 'Library' })).toBeVisible();
	await axe(page, 'drawer open');
	await page.keyboard.press('Escape');
	await expect(page.getByRole('navigation', { name: 'Library' })).toBeHidden();
	const overflow = await page.evaluate(
		() => document.documentElement.scrollWidth > document.documentElement.clientWidth
	);
	expect(overflow, 'no sideways scrolling at 400 px').toBe(false);
});

test.describe('stalls while scrolling @timing', () => {
	test.describe.configure({ mode: 'serial' });

	for (const rate of [1, 4]) {
		test.describe(`CPU ${rate}×`, () => {
			// At normal speed this is the 50 ms budget itself, so it never runs again:
			// one stall fails it. The 4× run is a stress check beyond the budget's
			// mid-range laptop; there a shared runner sometimes shows one unattributed
			// task just over 50 ms even on a page doing nothing, so it may run again.
			test.describe.configure({ retries: rate === 1 ? 0 : 2 });
			test(`no task over 50 ms while scrolling 1,000 rows, CPU slowed ${rate}×`, async ({
				page
			}, info) => {
				test.slow();
				await open(page);
				// Let start-up finish (the last pages of the list arrive just before the
				// count shows), so only scrolling is measured.
				await page.evaluate(
					() => new Promise((resolve) => requestIdleCallback(resolve, { timeout: 2_000 }))
				);
				await page.waitForTimeout(300);
				const cdp = await page.context().newCDPSession(page);
				await cdp.send('Emulation.setCPUThrottlingRate', { rate });

				// Wheel down the whole list, as a person would, then jump about with
				// the scroll bar, recording long tasks and the gap between frames from
				// the first scroll on.
				const box = await viewport(page).boundingBox();
				if (!box) throw new Error('no list');
				await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
				await page.evaluate(() => {
					const w = window as unknown as {
						__gap: number;
						__last: number;
						__run: boolean;
						__long: number[];
					};
					w.__long = [];
					new PerformanceObserver((list) => {
						for (const e of list.getEntries()) w.__long.push(e.duration);
					}).observe({ type: 'longtask' });
					w.__gap = 0;
					w.__last = performance.now();
					w.__run = true;
					const tick = (t: number) => {
						w.__gap = Math.max(w.__gap, t - w.__last);
						w.__last = t;
						if (w.__run) requestAnimationFrame(tick);
					};
					requestAnimationFrame(tick);
				});
				const total = await viewport(page).evaluate((el) => el.scrollHeight);
				for (let y = 0; y < total; y += 800) {
					await page.mouse.wheel(0, 800);
					await page.waitForTimeout(16);
				}
				for (const to of [0.5, 0.1, 0.9, 0.3, 0.7, 0, 1]) {
					await viewport(page).evaluate((el, f) => (el.scrollTop = f * el.scrollHeight), to);
					await page.waitForTimeout(50);
				}
				await page.waitForTimeout(200);
				const { long, gap } = await page.evaluate(() => {
					const w = window as unknown as { __long: number[]; __gap: number; __run: boolean };
					w.__run = false;
					return { long: w.__long, gap: w.__gap };
				});
				await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 });
				const report = `CPU ${rate}×: longest frame gap ${gap.toFixed(1)} ms; long tasks: ${
					long.length ? long.map((d) => d.toFixed(0)).join(', ') : 'none'
				}`;
				console.log(report);
				info.annotations.push({ type: 'measurement', description: report });
				expect(long, report).toEqual([]);
				await expect(rows(page).last()).toContainText('(84)');
			});
		});
	}
});
