/**
 * The Phase 3 gate in a browser, against the mock core with the gate's
 * fixture (`?mockFixture=service90`, `src/lib/testing/service90.ts`): a
 * 90-minute service whose sermon has 1,500 lines.
 *
 * Item 1, the interface's half of the speed budgets (@timing): opening the
 * sermon at Transcript and at Boundaries, Find per keystroke, dragging a
 * boundary handle on the Boundaries page at 60 frames a second, no stall
 * over 50 ms while the transcript is used, and the page's memory. The
 * keystroke budget is `transcript.e2e.ts`'s timing test, on the same
 * fixture. The core's half is `src-tauri/src/phase3/budgets.rs`.
 *
 * Item 5: a walk-through from import to Publish with the keyboard only. It
 * uses no mouse, checks after every key that focus is on something
 * visible, shown as focused and named, and runs axe at each step. The
 * screen-reader walk-through is the owner's check on Windows.
 *
 * Each measurement prints a `GATE3 |` row for `tools/gate/phase3.sh`.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';

const FIXTURE = 'mockFixture=service90';
/** Sermons the mock makes: a transcript to review, and boundaries to check. */
const REVIEW = 'Light in a dark place (1)';
const REVIEW_ID = 'synthetic-00004';
const BOUNDARIES = 'Rest for the restless (1)';
const BOUNDARIES_ID = 'synthetic-00006';

function report(row: string, info?: { annotations: { type: string; description?: string }[] }) {
	console.log(`GATE3 | interface | ${row}`);
	info?.annotations.push({ type: 'measurement', description: row });
}

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

const pick = (sorted: number[], q: number) =>
	sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];

// ---------------------------------------------------------------------------
// Item 1: speed budgets on the fixture
// ---------------------------------------------------------------------------

test.describe('Phase 3 gate: speed budgets on a 90-minute service with 1,500 lines @timing', () => {
	// The budgets themselves: no retries.
	test.describe.configure({ retries: 0 });

	async function library(page: Page) {
		await page.goto(`/?${FIXTURE}`);
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		await expect(page.getByRole('status').filter({ hasText: '1,000 sermons' })).toBeVisible();
	}

	/**
	 * Enter on a Library row, timed until the page is ready: at Transcript,
	 * every one of the 1,500 lines in the editor and drawn; at Boundaries,
	 * the handles on the waveform.
	 */
	async function timeOpen(page: Page, title: string, at: 'transcript' | 'boundaries') {
		await page.getByRole('button', { name: title, exact: true }).focus();
		await page.evaluate(
			([want, where]) => {
				const w = window as unknown as { __opened?: Promise<number> };
				const ready = () =>
					where === 'transcript'
						? window.__ssTranscript?.lines() === 1500 &&
							!!document.querySelector('.cm-content .cm-line')
						: !!document.querySelector('[role=slider][aria-label="Sermon start"]');
				w.__opened = new Promise((done) => {
					const started = performance.now();
					const seen = () => {
						const h1 = document.querySelector('main h1');
						if (h1?.textContent === want && ready()) done(performance.now() - started);
						else requestAnimationFrame(seen);
					};
					requestAnimationFrame(seen);
				});
			},
			[title, at] as const
		);
		await page.keyboard.press('Enter');
		const took = await page.evaluate(
			() => (window as unknown as { __opened: Promise<number> }).__opened
		);
		await page.keyboard.press('Control+1');
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		return took;
	}

	test('the sermon opens at Transcript and at Boundaries within 200 ms', async ({ page }, info) => {
		test.slow();
		await library(page);
		const transcript: number[] = [];
		const boundaries: number[] = [];
		for (let i = 0; i < 5; i++) {
			transcript.push(await timeOpen(page, REVIEW, 'transcript'));
			boundaries.push(await timeOpen(page, BOUNDARIES, 'boundaries'));
		}
		for (const [what, times] of [
			['open the sermon at Transcript (Enter to 1,500 lines drawn)', transcript],
			['open the sermon at Boundaries (Enter to the handles)', boundaries]
		] as const) {
			const sorted = [...times].sort((a, b) => a - b);
			const max = sorted.at(-1) ?? 0;
			report(
				`${what} | ${times.map((t) => t.toFixed(0)).join(', ')} ms in turn | p50 ${pick(sorted, 0.5).toFixed(1)} ms | max ${max.toFixed(1)} ms | each 200 ms | ${max < 200 ? 'pass' : 'FAIL'}`,
				info
			);
		}
		// Every open counts, the first after start-up too: it also loads the
		// page's code and the editor (on the development machine, 160 to 210 ms
		// at Transcript against about 100 ms after it).
		expect(Math.max(...transcript), `at Transcript: ${transcript.join(', ')} ms`).toBeLessThan(200);
		expect(Math.max(...boundaries), `at Boundaries: ${boundaries.join(', ')} ms`).toBeLessThan(200);
	});

	test('Find in the transcript reaches the screen within 30 ms a keystroke', async ({
		page
	}, info) => {
		await page.goto(`/workspace/transcript?id=${REVIEW_ID}&${FIXTURE}`);
		const editor = page.getByRole('textbox', { name: 'Transcript', exact: true });
		await expect(editor).toBeVisible();
		await expect.poll(() => page.evaluate(() => window.__ssTranscript?.lines() ?? 0)).toBe(1500);
		await page.evaluate(() => window.__ssTranscript?.caretTo(0, false));
		await page.keyboard.press('Control+f');
		const box = page.getByRole('textbox', { name: /^Find/ });
		await expect(box).toBeFocused();
		await page.evaluate(() => {
			const w = window as unknown as { __find: number[] };
			w.__find = [];
			window.addEventListener(
				'keydown',
				(e) => {
					const t0 = e.timeStamp;
					requestAnimationFrame(() => {
						const after = new MessageChannel();
						after.port1.onmessage = () => {
							w.__find.push(performance.now() - t0);
							after.port1.close();
						};
						after.port2.postMessage(0);
					});
				},
				true
			);
		});
		await page.keyboard.type('the shepherd', { delay: 60 });
		await expect(page.getByRole('status').filter({ hasText: /found\.$/ })).toBeVisible();
		const times = await page.evaluate(() =>
			(window as unknown as { __find: number[] }).__find.sort((a, b) => a - b)
		);
		const p95 = pick(times, 0.95);
		report(
			`Find in the transcript per keystroke (to next paint) | n ${times.length} | p50 ${pick(times, 0.5).toFixed(1)} ms | p95 ${p95.toFixed(1)} ms | max ${(times.at(-1) ?? 0).toFixed(1)} ms | p95 30 ms | ${p95 < 30 ? 'pass' : 'FAIL'}`,
			info
		);
		expect(times).toHaveLength(12);
		expect(p95).toBeLessThan(30);
	});

	test('dragging a boundary handle on the Boundaries page keeps 60 frames a second', async ({
		page
	}, info) => {
		test.slow();
		await page.setViewportSize({ width: 1280, height: 900 });
		await page.goto(`/workspace/boundaries?id=${BOUNDARIES_ID}&${FIXTURE}`);
		const start = page.getByRole('slider', { name: 'Sermon start' });
		await expect(start).toBeVisible();
		// Bring the handle to the middle of the view (the player bar is fixed at
		// the bottom and can cover a handle low on the page), then wait for the
		// page to stop moving (the peaks, the panels and the fonts can still
		// shift it), so the press lands on the handle.
		await start.evaluate((el) => el.scrollIntoView({ block: 'center', inline: 'center' }));
		let box = await start.boundingBox();
		for (let tries = 0; tries < 40; tries++) {
			await page.waitForTimeout(100);
			const again = await start.boundingBox();
			if (box && again && again.x === box.x && again.y === box.y) break;
			box = again;
		}
		if (!box) throw new Error('no start handle');
		const from = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
		const under = await page.evaluate(({ x, y }) => {
			const el = document.elementFromPoint(x, y);
			if (el?.closest('.handle.start')) return 'the start handle';
			return el
				? `${el.tagName.toLowerCase()}.${[...el.classList].join('.')} (${el.getAttribute('aria-label') ?? ''})`
				: 'nothing';
		}, from);
		expect(under, 'what is under the pointer').toBe('the start handle');
		await page.mouse.move(from.x, from.y);
		await page.evaluate(() => {
			const w = window as unknown as {
				__gaps: number[];
				__moved: number;
				__run: boolean;
				__long: number[];
			};
			const handle = document.querySelector<HTMLElement>('.handle.start');
			w.__gaps = [];
			w.__moved = 0;
			w.__run = true;
			w.__long = [];
			new PerformanceObserver((list) => {
				for (const e of list.getEntries()) w.__long.push(e.duration);
			}).observe({ type: 'longtask' });
			let last = 0;
			let was = handle?.style.transform;
			const tick = (t: number) => {
				if (last) w.__gaps.push(t - last);
				last = t;
				const now = handle?.style.transform;
				if (now !== was) w.__moved++;
				was = now;
				if (w.__run) requestAnimationFrame(tick);
			};
			requestAnimationFrame(tick);
		});
		await page.mouse.down();
		const began = Date.now();
		let i = 0;
		while (Date.now() - began < 2000) {
			await page.mouse.move(from.x + 250 * Math.sin(i / 15), from.y);
			i++;
		}
		await page.mouse.up();
		const { gaps, moved, long } = await page.evaluate(() => {
			const w = window as unknown as {
				__gaps: number[];
				__moved: number;
				__run: boolean;
				__long: number[];
			};
			w.__run = false;
			return { gaps: w.__gaps, moved: w.__moved, long: w.__long };
		});
		const sorted = [...gaps].sort((a, b) => a - b);
		const mean = gaps.reduce((a, b) => a + b, 0) / gaps.length;
		const fps = 1000 / mean;
		const p95 = pick(sorted, 0.95);
		const dropped = gaps.filter((g) => g > 1.5 * (1000 / 60)).length;
		const passed = fps >= 57 && p95 <= 20 && dropped / gaps.length <= 0.03 && long.length === 0;
		report(
			`drag a boundary handle (Boundaries page) | ${gaps.length} frames, ${i} moves | ${fps.toFixed(1)} frames a second | p95 gap ${p95.toFixed(1)} ms | longest ${(sorted.at(-1) ?? 0).toFixed(1)} ms | ${dropped} late, long tasks ${long.length} | 60 a second | ${passed ? 'pass' : 'FAIL'}`,
			info
		);
		expect(fps).toBeGreaterThanOrEqual(57);
		expect(p95).toBeLessThanOrEqual(20);
		expect(dropped / gaps.length).toBeLessThanOrEqual(0.03);
		expect(moved / Math.min(i, gaps.length)).toBeGreaterThanOrEqual(0.75);
		expect(long).toEqual([]);
	});

	test('no stall over 50 ms while the transcript is read, searched and corrected', async ({
		page
	}, info) => {
		test.slow();
		await page.goto(`/workspace/transcript?id=${REVIEW_ID}&${FIXTURE}&mockTranscriptDelay=2`);
		const editor = page.getByRole('textbox', { name: 'Transcript', exact: true });
		await expect(editor).toBeVisible();
		await expect.poll(() => page.evaluate(() => window.__ssTranscript?.lines() ?? 0)).toBe(1500);
		await page.evaluate(
			() => new Promise((resolve) => requestIdleCallback(resolve, { timeout: 2_000 }))
		);
		await page.evaluate(() => window.__ssTranscript?.caretTo(0, false));
		await page.evaluate(() => {
			const w = window as unknown as { __long: number[]; __gap: number; __run: boolean };
			w.__long = [];
			new PerformanceObserver((list) => {
				for (const e of list.getEntries()) w.__long.push(e.duration);
			}).observe({ type: 'longtask' });
			w.__gap = 0;
			w.__run = true;
			let last = performance.now();
			const tick = (t: number) => {
				w.__gap = Math.max(w.__gap, t - last);
				last = t;
				if (w.__run) requestAnimationFrame(tick);
			};
			requestAnimationFrame(tick);
		});
		// Read down a page at a time, jump to the end and back.
		for (let k = 0; k < 15; k++) await page.keyboard.press('PageDown', { delay: 40 });
		await page.keyboard.press('Control+End', { delay: 80 });
		await page.keyboard.press('Control+Home', { delay: 80 });
		// Correct a few words, and undo one.
		await page.evaluate(() => window.__ssTranscript?.caretTo(700, true));
		await page.keyboard.type(' as the farmer said', { delay: 40 });
		await page.keyboard.press('Control+z', { delay: 80 });
		// Find, and step through what it found.
		await page.keyboard.press('Control+f');
		await page.keyboard.type('the lantern', { delay: 40 });
		for (let k = 0; k < 6; k++) await page.keyboard.press('Enter', { delay: 60 });
		await page.keyboard.press('Escape', { delay: 60 });
		await page.waitForTimeout(300);
		const { long, gap } = await page.evaluate(() => {
			const w = window as unknown as { __long: number[]; __gap: number; __run: boolean };
			w.__run = false;
			return { long: w.__long, gap: w.__gap };
		});
		const passed = long.length === 0 && gap < 50;
		report(
			`no stall while using the transcript (read, jump, type, undo, find) | longest frame gap ${gap.toFixed(1)} ms | long tasks ${long.length ? long.map((d) => d.toFixed(0)).join(', ') : 'none'} | 50 ms | ${passed ? 'pass' : 'FAIL'}`,
			info
		);
		expect(long).toEqual([]);
		expect(gap).toBeLessThan(50);
	});

	test('the interface with the sermon open stays well under 400 MB', async ({ page }, info) => {
		await page.goto(`/workspace/transcript?id=${REVIEW_ID}&${FIXTURE}`);
		await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
		await expect.poll(() => page.evaluate(() => window.__ssTranscript?.lines() ?? 0)).toBe(1500);
		// Every side panel the page has, and the Boundaries page, as a person opens them.
		await page.getByRole('tab', { name: /^Boundaries/ }).press('Enter');
		await expect(page.getByRole('slider', { name: 'Sermon start' })).toBeVisible();
		await page.getByRole('tab', { name: /^Transcript/ }).press('Enter');
		await expect.poll(() => page.evaluate(() => window.__ssTranscript?.lines() ?? 0)).toBe(1500);
		const cdp = await page.context().newCDPSession(page);
		await cdp.send('Performance.enable');
		await cdp.send('HeapProfiler.collectGarbage');
		const { metrics } = await cdp.send('Performance.getMetrics');
		const metric = (name: string) => metrics.find((m) => m.name === name)?.value ?? 0;
		const heap = metric('JSHeapUsedSize') / 2 ** 20;
		const total = metric('JSHeapTotalSize') / 2 ** 20;
		const nodes = metric('Nodes');
		report(
			`page memory with the sermon open (JS heap after GC, Chromium) | used ${heap.toFixed(0)} MB | heap ${total.toFixed(0)} MB | ${nodes} DOM nodes | 400 MB for the whole app | ${total < 400 ? 'pass' : 'FAIL'}`,
			info
		);
		expect(total).toBeLessThan(400);
	});
});

// ---------------------------------------------------------------------------
// Item 5: import to Publish with the keyboard only
// ---------------------------------------------------------------------------

/** What the walk-through saw that is worth reporting. */
const seen = new Set<string>();

/** The focused element is on screen, shown as focused, and has a name. */
async function focusIsShownAndNamed(page: Page, step: string) {
	// A key that changes the page moves focus once the new page is shown.
	await expect
		.poll(
			() =>
				page.evaluate(
					() =>
						!!document.activeElement &&
						document.activeElement !== document.body &&
						document.activeElement.isConnected
				),
			{ message: `${step}: focus is lost`, timeout: 3_000 }
		)
		.toBe(true);
	const look = () =>
		page.evaluate(() => {
			const el = document.activeElement as HTMLElement | null;
			if (!el || el === document.body) return null;
			const r = el.getBoundingClientRect();
			// The ring is on the element (or drawn by its ::before or ::after),
			// on the control around it, or on the editor the text is in.
			const around: Element[] = [];
			for (let e: Element | null = el, up = 0; e && up < 3; e = e.parentElement, up++)
				around.push(e);
			const editor = el.closest('.cm-editor');
			if (editor) around.push(editor);
			const ring = around.some((e) =>
				[null, '::before', '::after'].some((part) => {
					const s = getComputedStyle(e, part);
					return (
						(s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0) || s.boxShadow !== 'none'
					);
				})
			);
			// Chromium puts a date field's focus on the part being typed (day,
			// month or year) inside it and highlights that part, and does not
			// match :focus-visible on the field: that highlight is its focus.
			const segmented = el instanceof HTMLInputElement && el.type === 'date';
			return {
				what: el.outerHTML.slice(0, 160),
				onScreen: r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight,
				focusVisible: el.matches(':focus-visible') || segmented,
				ring: ring || segmented,
				segmented
			};
		});
	// The ring can follow a frame after focus (the editor marks itself focused then).
	let focus = await look();
	for (let i = 0; i < 20 && !(focus?.onScreen && focus.focusVisible && focus.ring); i++) {
		await page.waitForTimeout(50);
		focus = await look();
	}
	if (focus?.segmented)
		seen.add(`${step}: a date field, focus shown by the browser's own highlight`);
	expect(focus, `${step}: focus is lost`).not.toBeNull();
	expect(focus?.onScreen, `${step}: focus is off screen on ${focus?.what}`).toBe(true);
	expect(focus?.focusVisible, `${step}: focus is not shown on ${focus?.what}`).toBe(true);
	expect(focus?.ring, `${step}: no focus ring on ${focus?.what}`).toBe(true);
	// The deepest element with focus within it: the focused one (a date
	// field's inner part is not in the page's tree).
	await expect(
		page.locator(':focus-within').last(),
		`${step}: focus has no name`
	).toHaveAccessibleName(/\S/);
}

async function press(page: Page, key: string, step: string) {
	await page.keyboard.press(key);
	await focusIsShownAndNamed(page, `${step} (${key})`);
}

/** Tab (or Shift+Tab) until `target` has focus, checking focus at every stop. */
async function tabTo(page: Page, target: Locator, step: string, back = false) {
	for (let i = 0; i < 80; i++) {
		if (await target.evaluate((el) => el === document.activeElement).catch(() => false)) return;
		await press(page, back ? 'Shift+Tab' : 'Tab', step);
	}
	throw new Error(`${step}: Tab never reached the target`);
}

test('Phase 3 gate: import to Publish with the keyboard only', async ({ page }) => {
	test.setTimeout(120_000);
	// Any mouse use fails the test.
	await page.addInitScript(() => {
		const w = window as unknown as { __pointer: string[] };
		w.__pointer = [];
		for (const type of ['mousedown', 'click', 'pointerdown', 'wheel'])
			window.addEventListener(
				type,
				(e) => {
					if ((e as MouseEvent).detail > 0 || type !== 'click') w.__pointer.push(type);
				},
				true
			);
	});
	await page.goto('/?mockCount=30');
	await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	await page.evaluate(() => {
		window.__ssMock!.pick = ['2026-11-29 Sunday service.mp4'];
	});
	await axe(page, 'Library');

	// Into the page from the keyboard, then import a recording: Ctrl+O,
	// choose the file, start processing.
	await press(page, 'Tab', 'into the page');
	await press(page, 'Control+o', 'import');
	const sheet = page.getByRole('dialog');
	await expect(sheet).toHaveAccessibleName('Import a service');
	await expect(sheet.getByRole('button', { name: 'Choose files…' })).toBeFocused();
	await axe(page, 'import sheet');
	await press(page, 'Enter', 'choose the file');
	const title = sheet.getByRole('textbox', { name: 'Sermon title' });
	await expect(title).toBeFocused();
	await expect(title).toHaveValue('2026-11-29 Sunday service');
	await axe(page, 'import sheet with the recording');
	await tabTo(page, sheet.getByRole('button', { name: 'Start processing' }), 'import');
	await press(page, 'Enter', 'start processing');
	await expect(sheet).toBeHidden();
	await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
		'Added. It will be processed next.'
	);

	// Processing, as the core reports it, until the boundaries are ready to check.
	const id = await page.evaluate(() => window.__ssMock!.queued[0].project);
	for (const [percent, step] of [
		[10, 'Preparing the audio'],
		[50, 'Listening to the service'],
		[90, 'Finding the sermon']
	] as const)
		await page.evaluate(([i, p, s]) => window.__ssMock!.sermon.progress(i, p, 600, s), [
			id,
			percent,
			step
		] as const);
	await page.evaluate((i) => window.__ssMock!.sermon.finish(i), id);
	const row = page.getByRole('button', { name: '2026-11-29 Sunday service', exact: true });
	await expect(page.getByTestId('library-viewport').locator('li.row', { has: row })).toContainText(
		'Boundaries to check'
	);
	await axe(page, 'Library, the recording processed');

	// Open it: the workspace at Boundaries.
	await tabTo(page, row, 'find the recording');
	await press(page, 'Enter', 'open the recording');
	await expect(page).toHaveURL(/\/workspace\/boundaries\?/);
	await expect(
		page.getByRole('heading', { level: 1, name: '2026-11-29 Sunday service' })
	).toBeFocused();
	const start = page.getByRole('slider', { name: 'Sermon start' });
	await expect(start).toBeVisible();
	await axe(page, 'Boundaries');

	// Nudge the start a second later, then approve.
	await tabTo(page, start, 'reach the start handle');
	await press(page, 'ArrowRight', 'nudge the start');
	await expect(
		page.getByRole('textbox', { name: 'Start time, in hours, minutes and seconds' })
	).toHaveValue('00:26:01');
	await axe(page, 'Boundaries, nudged');
	await tabTo(page, page.getByRole('button', { name: 'Approve and continue' }), 'reach Approve');
	await press(page, 'Enter', 'approve');

	// On Transcript, with focus on its heading.
	await expect(page).toHaveURL(/\/workspace\/transcript\?/);
	await expect(page.locator('#transcript-heading')).toBeFocused();
	const editor = page.getByRole('textbox', { name: 'Transcript', exact: true });
	await expect(editor).toBeVisible();
	await axe(page, 'Transcript');

	// Correct a word: the first word of the first line.
	await tabTo(page, editor, 'reach the transcript');
	await press(page, 'Control+Home', 'first line');
	await press(page, 'Control+Shift+ArrowRight', 'select the first word');
	const first = (await page.evaluate(() => window.__ssMock!.transcript.lines()[0])) ?? '';
	const word = first.split(' ')[0];
	await page.keyboard.type('Then');
	await focusIsShownAndNamed(page, 'typed the correction');
	await expect
		.poll(() => page.evaluate(() => window.__ssMock!.transcript.lines()[0]))
		.toBe(`Then${first.slice(word.length)}`);
	await axe(page, 'Transcript, a word corrected');

	// Keep a passage in Passages to check.
	const keep = page.getByRole('button', { name: /^Keep as heard/ }).first();
	await tabTo(page, keep, 'reach Passages to check');
	const progress = page.getByText(/^\d+ of \d+ checked$/).first();
	const before = (await progress.textContent()) ?? '';
	await press(page, 'Enter', 'keep a passage');
	await expect(progress).not.toHaveText(before);
	await expect(progress).toHaveText(/^1 of \d+ checked$/);
	await axe(page, 'Transcript, a passage kept');

	// On to Publish.
	await tabTo(
		page,
		page.getByRole('button', { name: 'Continue to Publish' }),
		'reach Continue to Publish',
		true
	);
	await press(page, 'Enter', 'continue to Publish');
	await expect(page).toHaveURL(/\/workspace\/publish\?/);
	await expect(page.getByRole('tab', { name: /^Publish/ })).toHaveAttribute(
		'aria-selected',
		'true'
	);
	await axe(page, 'Publish');

	for (const note of seen) console.log(`GATE3 | keyboard | note | ${note}`);
	const pointer = await page.evaluate(
		() => (window as unknown as { __pointer: string[] }).__pointer
	);
	expect(pointer, 'the mouse was used').toEqual([]);
});
