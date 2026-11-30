/**
 * The waveform in a browser, on the gallery page: axe in every look, a
 * legible canvas in Windows contrast themes, keys that reach the handles,
 * no sheet or palette during a drag, and the frame rate while dragging.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

const SECTION = 'section[aria-labelledby="g-wave"]';

interface Look {
	name: string;
	query: string;
	forcedColors?: 'active';
	colorScheme?: 'light' | 'dark';
}

const looks: Look[] = [
	{ name: 'light', query: '?theme=light' },
	{ name: 'dark', query: '?theme=dark' },
	{ name: 'light, higher contrast', query: '?theme=light&contrast=more' },
	{ name: 'forced colours, light', query: '', forcedColors: 'active', colorScheme: 'light' },
	{ name: 'forced colours, dark', query: '', forcedColors: 'active', colorScheme: 'dark' }
];

async function open(page: Page, look: Look = looks[0]) {
	await page.emulateMedia({
		forcedColors: look.forcedColors ?? 'none',
		colorScheme: look.colorScheme ?? 'light'
	});
	await page.setViewportSize({ width: 1200, height: 900 });
	await page.goto(`/gallery${look.query}`);
	const theme = new URLSearchParams(look.query).get('theme');
	if (theme) await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
	const section = page.locator(SECTION);
	await section.scrollIntoViewIfNeeded();
	await expect(page.getByRole('slider', { name: 'Sermon start' })).toBeVisible();
	// Let the peaks arrive and a frame be drawn.
	await page.waitForTimeout(150);
	return section;
}

const start = (page: Page) => page.getByRole('slider', { name: 'Sermon start' });
const end = (page: Page) => page.getByRole('slider', { name: 'Sermon end' });
const note = (page: Page) => page.locator('.wave-note');

for (const look of looks) {
	test(`the waveform has no axe problems: ${look.name}`, async ({ page }) => {
		await open(page, look);
		await start(page).focus();
		const result = await new AxeBuilder({ page }).include(SECTION).analyze();
		const problems = result.violations.map(
			(v) => `${v.id}: ${v.help}\n  ${v.nodes.map((n) => n.target.join(' ')).join('\n  ')}`
		);
		expect(problems, problems.join('\n')).toEqual([]);
	});
}

/** WCAG contrast of two `rgb(...)` or [r, g, b] colours. */
function contrast(a: number[], b: number[]) {
	const lum = ([r, g, bl]: number[]) => {
		const f = (c: number) => {
			const s = c / 255;
			return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
		};
		return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(bl);
	};
	const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
	return (x + 0.05) / (y + 0.05);
}

const rgb = (s: string) => (s.match(/\d+(\.\d+)?/g) ?? []).slice(0, 3).map(Number);

for (const look of looks.filter((l) => l.forcedColors)) {
	test(`forced colours are legible: ${look.name}`, async ({ page }) => {
		await open(page, look);
		// The colours actually on the canvas: background, bars, the playhead.
		const seen = await page.locator(`${SECTION} canvas`).evaluate((c: HTMLCanvasElement) => {
			const g = c.getContext('2d');
			if (!g) return null;
			const { data, width, height } = g.getImageData(0, 0, c.width, c.height);
			const at = (x: number, y: number) => {
				const i = (y * width + x) * 4;
				return [data[i], data[i + 1], data[i + 2]];
			};
			const counts = new Map<string, number>();
			const mid = Math.floor(height / 2);
			for (let x = 0; x < width; x++) {
				const key = at(x, mid).join(',');
				counts.set(key, (counts.get(key) ?? 0) + 1);
			}
			return { bg: at(1, 1), mid: [...counts.entries()] };
		});
		expect(seen).not.toBeNull();
		if (!seen) return;
		const marks = seen.mid
			.filter(([key, n]) => key !== seen.bg.join(',') && n >= 8)
			.map(([key]) => key.split(',').map(Number));
		// Bars inside and outside the section, at least.
		expect(marks.length).toBeGreaterThanOrEqual(2);
		for (const mark of marks) {
			expect(
				contrast(mark, seen.bg),
				`bar ${mark.join()} on ${seen.bg.join()}`
			).toBeGreaterThanOrEqual(3);
		}
		// The handles and their times, and the parts' names, stand out from the page.
		const styles = await page.evaluate((sel) => {
			const root = document.querySelector(sel);
			const handle = root?.querySelector('.handle.start');
			const flag = root?.querySelector('.handle.start .flag');
			const name = root?.querySelector('.part .name');
			const stage = root?.querySelector('.stage');
			if (!handle || !flag || !name || !stage) return null;
			return {
				line: getComputedStyle(handle, '::before').backgroundColor,
				flagBg: getComputedStyle(flag).backgroundColor,
				flagText: getComputedStyle(flag).color,
				name: getComputedStyle(name).color,
				page: getComputedStyle(stage).backgroundColor,
				border: getComputedStyle(name.parentElement as Element).borderLeftColor
			};
		}, SECTION);
		expect(styles).not.toBeNull();
		if (!styles) return;
		const page_ = rgb(styles.page);
		expect(contrast(rgb(styles.line), page_)).toBeGreaterThanOrEqual(3);
		expect(contrast(rgb(styles.flagText), rgb(styles.flagBg))).toBeGreaterThanOrEqual(4.5);
		expect(contrast(rgb(styles.name), page_)).toBeGreaterThanOrEqual(4.5);
		expect(contrast(rgb(styles.border), page_)).toBeGreaterThanOrEqual(3);
		await expect(page.locator(`${SECTION} .part .name`).first()).toBeVisible();
	});
}

test('the handles take the keys in a real browser; Alt and arrows do not go back a page', async ({
	page
}) => {
	await page.goto('/gallery?theme=dark');
	await open(page);
	const url = page.url();
	await start(page).focus();
	await page.keyboard.press('Alt+ArrowLeft');
	await expect(note(page)).toHaveText('Moved by key: 26:39.9 to 1:14:05.0.');
	await page.keyboard.press('Shift+ArrowRight');
	await expect(note(page)).toHaveText('Moved by key: 26:49.9 to 1:14:05.0.');
	await expect(start(page)).toHaveAttribute(
		'aria-valuetext',
		'26 minutes 49.9 seconds from the start of the recording'
	);
	expect(page.url()).toBe(url);
	await end(page).focus();
	await page.keyboard.press('Home');
	await expect(note(page)).toHaveText('Moved by key: 26:49.9 to 26:50.9.');
	await page.keyboard.press('+');
	await expect(page.locator(`${SECTION} .showing`)).toHaveText(/Showing 7:30 to 52:30/);
});

/** The middle of a handle's line, on screen. */
async function grip(page: Page, edge: 'start' | 'end') {
	const box = await (edge === 'start' ? start(page) : end(page)).boundingBox();
	if (!box) throw new Error(`no ${edge} handle`);
	return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

test('no sheet or palette can open during a drag; the drag commits once on release', async ({
	page
}) => {
	await open(page);
	const from = await grip(page, 'start');
	await page.mouse.move(from.x, from.y);
	await page.mouse.down();
	await page.mouse.move(from.x + 40, from.y, { steps: 4 });
	await expect(note(page)).toHaveText('Nothing moved yet.');
	// The gallery opens its command palette on Ctrl+K; a sheet opens from a button.
	await page.keyboard.press('Control+k');
	await page.keyboard.press('Enter');
	await page.keyboard.press('F1');
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await page.mouse.move(from.x + 80, from.y, { steps: 4 });
	await page.mouse.up();
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(note(page)).toHaveText(/^Moved by drag: /);
	// Once the drag is over, the palette opens again.
	await page.keyboard.press('Control+k');
	await expect(page.getByRole('dialog')).toHaveCount(1);
});

test('Escape during a drag puts the handle back', async ({ page }) => {
	await open(page);
	const from = await grip(page, 'end');
	await page.mouse.move(from.x, from.y);
	await page.mouse.down();
	await page.mouse.move(from.x - 120, from.y, { steps: 4 });
	await expect(end(page)).toContainText('End 1:0');
	await page.keyboard.press('Escape');
	await expect(end(page)).toContainText('End 1:14:05');
	await page.mouse.up();
	await expect(note(page)).toHaveText('Nothing moved yet.');
});

test('60 frames a second while dragging a handle @timing', async ({ page }, info) => {
	test.slow();
	await open(page);
	const from = await grip(page, 'start');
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
	// Back and forth across 600 px for two seconds, as fast as the pointer
	// events come: several moves a frame.
	const began = Date.now();
	let i = 0;
	while (Date.now() - began < 2000) {
		await page.mouse.move(from.x + 300 * Math.sin(i / 15), from.y);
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
	const p95 = sorted[Math.floor(sorted.length * 0.95)];
	const dropped = gaps.filter((g) => g > 1.5 * (1000 / 60)).length;
	const report = `${i} pointer moves, ${gaps.length} frames: ${(1000 / mean).toFixed(1)} frames a second, 95th percentile gap ${p95.toFixed(1)} ms, longest ${sorted[sorted.length - 1].toFixed(1)} ms, ${dropped} frames late, handle moved in ${moved} frames; long tasks: ${long.length ? long.map((d) => d.toFixed(0)).join(', ') : 'none'}`;
	console.log(report);
	info.annotations.push({ type: 'measurement', description: report });
	expect(1000 / mean, report).toBeGreaterThanOrEqual(57);
	expect(p95, report).toBeLessThanOrEqual(20);
	expect(dropped / gaps.length, report).toBeLessThanOrEqual(0.03);
	// The handle follows the pointer: it moved in most frames that had a move to show
	// (the test sends about one move a frame; a few land on the same pixel).
	expect(moved / Math.min(i, gaps.length), report).toBeGreaterThanOrEqual(0.75);
	expect(long, report).toEqual([]);
	await expect(note(page)).toHaveText(/^Moved by drag: /);
});
