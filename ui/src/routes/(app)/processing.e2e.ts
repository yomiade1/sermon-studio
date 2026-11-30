/**
 * Phase 2 gate, item 4: no interface stall over 50 ms while a recording is
 * processed. The mock core (`src/lib/shell/mock.ts`, `src/lib/activity/mock.ts`)
 * plays a job's events faster than the core sends them: `jobProgress` 20 times
 * a second, the step and minutes left changing, and `libraryChanged` once a
 * second, the most the core sends for progress (`src-tauri/src/jobs.rs`). Each
 * Library refresh reads the 1,000 rows again, as it does in the app. Meanwhile
 * a person scrolls the Library, opens the Activity popover and types a search,
 * and every long task (over 50 ms) is recorded from the first event on.
 */
import { expect, test } from '@playwright/test';

type Pumped = Window & {
	__long: number[];
	__gap: number;
	__last: number;
	__run: boolean;
	__events: number;
	__refreshes: number;
	__timers: number[];
};

test.describe('stalls while a recording is processed @timing', () => {
	// The 50 ms budget itself, at normal speed: one stall fails it.
	test.describe.configure({ retries: 0 });

	test('no task over 50 ms while progress arrives and the Library is scrolled, Activity opened and a search typed', async ({
		page
	}, info) => {
		test.slow();
		await page.goto('/?mockJobs=1');
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		await expect(page.getByRole('status').filter({ hasText: '1,000 sermons' })).toBeVisible();
		const activity = page.getByRole('button', { name: /^Activity/ });
		await expect(activity).toHaveAccessibleName('Activity: 2 recordings being processed');
		// Let start-up finish, so only processing and the person's work are measured.
		await page.evaluate(
			() => new Promise((resolve) => requestIdleCallback(resolve, { timeout: 2_000 }))
		);
		await page.waitForTimeout(300);

		// Long tasks and the gap between frames from here on, and the job's events.
		await page.evaluate(() => {
			const w = window as unknown as Pumped;
			const mock = w.__ssMock;
			if (!mock) throw new Error('no mock core');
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

			w.__events = 0;
			w.__refreshes = 0;
			let n = 0;
			const progress = window.setInterval(() => {
				n += 1;
				const step = n < 60 ? 'Preparing the audio' : 'Listening to the service';
				void mock.sermon.progress('synthetic-00000', n % 100, 5_400 - n, step, false);
				w.__events += 1;
			}, 50);
			const refresh = window.setInterval(() => {
				void mock.changed();
				w.__refreshes += 1;
			}, 1_000);
			w.__timers = [progress, refresh];
		});

		// Scroll the Library with the wheel, as a person would.
		const viewport = page.getByTestId('library-viewport');
		const box = await viewport.boundingBox();
		if (!box) throw new Error('no list');
		await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
		for (let i = 0; i < 60; i++) {
			await page.mouse.wheel(0, 600);
			await page.waitForTimeout(16);
		}

		// Open Activity and watch the progress come in, then close it.
		await activity.click();
		const panel = page.getByTestId('activity-panel');
		const bar = panel
			.getByRole('listitem')
			.filter({ hasText: 'Grace in the storm (1)' })
			.getByRole('progressbar');
		const before = await bar.getAttribute('aria-valuetext');
		await expect(bar).not.toHaveAttribute('aria-valuetext', before ?? '');
		await page.waitForTimeout(1_000);
		await page.keyboard.press('Escape');
		await expect(activity).toHaveAttribute('aria-expanded', 'false');

		// Type searches a key at a time.
		const search = page.getByRole('searchbox', { name: 'Search this list' });
		await search.pressSequentially('grace', { delay: 80 });
		await expect(page.getByRole('status').filter({ hasText: /match/ })).toBeVisible();
		await search.press('Control+a');
		await search.pressSequentially('the road', { delay: 80 });
		await expect(page.getByRole('status').filter({ hasText: /match/ })).toBeVisible();
		await search.press('Control+a');
		await search.press('Backspace');
		await expect(page.getByRole('status').filter({ hasText: '1,000 sermons' })).toBeVisible();

		// Scroll again with Activity open, then back to the top.
		await activity.click();
		await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
		for (let i = 0; i < 30; i++) {
			await page.mouse.wheel(0, 900);
			await page.waitForTimeout(16);
		}
		await page.keyboard.press('Escape');
		await viewport.evaluate((el) => (el.scrollTop = 0));
		await page.waitForTimeout(2_500);

		const { long, gap, events, refreshes } = await page.evaluate(() => {
			const w = window as unknown as Pumped;
			w.__timers.forEach((t) => window.clearInterval(t));
			w.__run = false;
			return { long: w.__long, gap: w.__gap, events: w.__events, refreshes: w.__refreshes };
		});
		const report = `${events} progress events, ${refreshes} Library refreshes; longest frame gap ${gap.toFixed(
			1
		)} ms; long tasks: ${long.length ? long.map((d) => d.toFixed(0)).join(', ') : 'none'}`;
		console.log(report);
		info.annotations.push({ type: 'measurement', description: report });
		expect(events, report).toBeGreaterThan(150);
		expect(refreshes, report).toBeGreaterThanOrEqual(7);
		expect(long, report).toEqual([]);
	});
});
