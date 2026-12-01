/**
 * The Transcript page in a browser, against the mock core
 * (`src/lib/transcript/mock.ts`: 1,500 made-up lines, as heavy as a
 * two-and-a-half-hour sermon): names and roles for screen readers, row-level
 * saves of every keystroke, Undo and Redo by kind, find and replace, the
 * spelling check with Add to dictionary, Corrected, As heard and Readable,
 * Earlier versions with the 1.1.1 version, every side panel open at once
 * at wide and narrow widths, the spoken word and Follow playback, the caret and scroll kept through every operation, a failed
 * save, axe in light, dark and forced colours, and keystroke-to-screen time
 * at 1,500 lines (@timing).
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

/** "Light in a dark place (1)": its transcript is ready to review. */
const REVIEW = 'synthetic-00004';
const LINES = 1500;

async function openTranscript(page: Page, query = '') {
	await page.goto(`/workspace/transcript?id=${REVIEW}${query}`);
	await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
	await expect.poll(() => page.evaluate(() => window.__ssTranscript?.lines() ?? 0)).toBe(LINES);
}

const editor = (page: Page) => page.getByRole('textbox', { name: 'Transcript', exact: true });
const text = (page: Page, i: number) => page.evaluate((n) => window.__ssTranscript?.text(n), i);
const saved = (page: Page, i: number) =>
	page.evaluate((n) => window.__ssMock?.transcript.lines()[n], i);
const saves = (page: Page) => page.evaluate(() => window.__ssMock?.transcript.edits ?? []);
const selection = (page: Page) => page.evaluate(() => window.__ssTranscript?.selection());
const scrollTop = (page: Page) => page.evaluate(() => window.__ssTranscript?.scrollTop() ?? 0);

/**
 * The scroll position once it has stopped moving. CodeMirror scrolls a moved
 * caret into view in its next measure, a frame or more later, so reading at
 * once can catch the position from before the move.
 */
async function settledScrollTop(page: Page): Promise<number> {
	let last = -1;
	let now = await scrollTop(page);
	for (let i = 0; i < 20 && now !== last; i++) {
		last = now;
		await page.evaluate(
			() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
		);
		now = await scrollTop(page);
	}
	return now;
}
const announced = (page: Page) => page.locator('.cm-announced').first();

async function caretTo(page: Page, line: number, end = true) {
	await page.evaluate(([n, e]) => window.__ssTranscript?.caretTo(n, e), [line, end] as const);
	await expect(editor(page)).toBeFocused();
}

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

const LOOKS = [
	{ name: 'light', colorScheme: 'light' as const, forcedColors: 'none' as const },
	{ name: 'dark', colorScheme: 'dark' as const, forcedColors: 'none' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const }
];

async function everyLook(page: Page, what: string) {
	for (const look of LOOKS) {
		await page.emulateMedia({
			colorScheme: look.colorScheme,
			forcedColors: look.forcedColors,
			reducedMotion: 'reduce'
		});
		await page.evaluate(
			() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
		);
		await axe(page, `${what}, ${look.name}`);
	}
	await page.emulateMedia({ colorScheme: 'light', forcedColors: 'none' });
}

test.describe('reading with a screen reader', () => {
	test('the editor, its lines, times and unsure words have names', async ({ page }) => {
		await openTranscript(page);
		const box = editor(page);
		await expect(box).toHaveAttribute('aria-multiline', 'true');
		await expect(box).toHaveAccessibleDescription(/Alt\+T says the line and its time/);
		// The times in the margin are buttons (for the pointer; CodeMirror hides its margin).
		const first = page.locator('.cm-time-gutter button', { hasText: /^0:02$/ });
		await expect(first).toHaveAttribute('aria-label', 'Play from 0:02');
		await expect(first).toHaveAttribute('tabindex', '-1');
		await expect(page.getByRole('radiogroup', { name: 'Version of the text' })).toBeVisible();
		await expect(page.getByRole('radio', { name: 'Corrected' })).toBeChecked();

		// Alt+T says the line and its time.
		await caretTo(page, 1, false);
		await page.keyboard.press('Alt+t');
		await expect(announced(page)).toHaveText('Line 2 of 1,500, at 8 seconds.');
		await expect(page.getByText('Line 2 of 1,500 · 0:08')).toBeVisible();

		// F8 selects and says the next unsure word, its line and time.
		await caretTo(page, 0, false);
		await page.keyboard.press('F8');
		await expect(announced(page)).toHaveText(
			/^Unsure word 1 of 1,1\d\d: \S+\. Line \d+, at \d+ seconds\.$/
		);
		const sel = await selection(page);
		expect(sel && sel.head - sel.anchor).toBeGreaterThan(0);
		await expect(page.locator('.cm-unsure').first()).toBeVisible();
	});

	test('Readable has the whole text on the page, with paragraph times', async ({ page }) => {
		await openTranscript(page);
		await page.getByRole('radio', { name: 'Readable' }).click();
		const readable = page.getByRole('region', { name: 'Readable transcript' });
		await expect(readable.getByRole('button', { name: 'Play from 0:02' })).toBeVisible();
		// Not only the part on the screen: every paragraph is there for Say all.
		const paragraphs = await readable.locator('p.text').count();
		expect(paragraphs).toBeGreaterThan(150);
		await expect(readable.locator('p.text').last()).toContainText(/\w/);
	});
});

test.describe('saving', () => {
	test('every keystroke is saved, one line at a time', async ({ page }) => {
		await openTranscript(page);
		await caretTo(page, 750);
		const before = await text(page, 750);
		await page.keyboard.type(' amen', { delay: 30 });
		await expect.poll(() => saved(page, 750)).toBe(`${before} amen`);
		const all = await saves(page);
		// Sent as typed: one save each, unless typing outran a save on its way.
		expect(all.length).toBeGreaterThanOrEqual(3);
		for (const s of all) {
			expect(s.sort).toBe('typing');
			expect(s.edits).toHaveLength(1);
		}
		await expect(page.getByRole('status').filter({ hasText: 'Saved locally' })).toBeVisible();
		// The text around it is untouched.
		expect(await saved(page, 749)).toBe(await text(page, 749));
	});

	test('a cut across lines keeps the lines and saves each one', async ({ page }) => {
		await openTranscript(page);
		const from = await page.evaluate(() => (window.__ssTranscript?.lineStart(10) ?? 0) + 5);
		const to = await page.evaluate(() => (window.__ssTranscript?.lineStart(12) ?? 0) + 4);
		await page.evaluate(([a, b]) => window.__ssTranscript?.select(a, b), [from, to] as const);
		await page.keyboard.press('Delete');
		await expect.poll(async () => (await saves(page)).length).toBe(1);
		const [s] = await saves(page);
		expect(s.sort).toBe('edit');
		expect(s.edits.map((e) => e.id)).toEqual([1010, 1011, 1012]);
		expect(await page.evaluate(() => window.__ssTranscript?.lines())).toBe(LINES);
		expect(await text(page, 11)).toBe('');
		// Enter with words selected never adds a line (at the cursor it splits the line).
		await page.evaluate(([a]) => window.__ssTranscript?.select(a - 3, a), [from] as const);
		await page.keyboard.press('Enter');
		await expect(announced(page)).toHaveText(
			'Each line stays one line. A line break is not added.'
		);
		expect(await page.evaluate(() => window.__ssTranscript?.lines())).toBe(LINES);
	});

	test('a failed save says so, reads the transcript again and keeps the place', async ({
		page
	}) => {
		await openTranscript(page);
		await caretTo(page, 20);
		await page.evaluate(() => {
			if (window.__ssMock) window.__ssMock.transcript.fail = true;
		});
		await page.keyboard.type('x');
		await expect(page.getByText(/could not be saved/).first()).toBeVisible();
		await expect(page.getByRole('status').filter({ hasText: 'Changes not saved' })).toBeVisible();
		// Read again: the line is as saved, and the caret is still in it.
		await expect.poll(() => text(page, 20)).toBe(await saved(page, 20));
		await page.keyboard.type('y');
		await expect(page.getByRole('status').filter({ hasText: 'Saved locally' })).toBeVisible();
		expect(await saved(page, 20)).toMatch(/y$/);
	});
});

test.describe('undo and redo', () => {
	test('say what they undo, and keep the caret and the page where they were', async ({ page }) => {
		await openTranscript(page);
		// The toolbar's Undo (Passages to check has its own, on the same history).
		const undo = page.locator('button[aria-keyshortcuts="Control+Z"]');
		await expect(undo).toHaveAccessibleName('Undo');
		await expect(undo).toBeDisabled();
		await caretTo(page, 400);
		const before = await text(page, 400);
		await page.keyboard.type(' indeed');
		await expect.poll(() => saved(page, 400)).toBe(`${before} indeed`);
		await expect(page.getByRole('button', { name: 'Undo typing' })).toBeEnabled();
		const place = await selection(page);
		const top = await settledScrollTop(page);

		await page.keyboard.press('Control+z');
		await expect.poll(() => saved(page, 400)).toBe(before);
		expect(await text(page, 400)).toBe(before);
		await expect(page.getByRole('button', { name: 'Redo typing' })).toBeEnabled();
		await expect(editor(page)).toBeFocused();
		expect(await scrollTop(page)).toBe(top);
		expect((await selection(page))?.head).toBe((place?.head ?? 0) - ' indeed'.length);

		await page.keyboard.press('Control+y');
		await expect.poll(() => text(page, 400)).toBe(`${before} indeed`);
		await page.keyboard.press('Control+z');
		await page.keyboard.press('Control+Shift+Z');
		await expect.poll(() => saved(page, 400)).toBe(`${before} indeed`);
		expect(await scrollTop(page)).toBe(top);
	});
});

test.describe('find and replace', () => {
	test('Ctrl+F finds with Match capitals and Whole words only, and Replace all is one step', async ({
		page
	}) => {
		await openTranscript(page);
		await caretTo(page, 0, false);
		await page.keyboard.press('Control+f');
		const find = page.getByRole('textbox', { name: 'Find', exact: true });
		await expect(find).toBeFocused();
		await expect(page.getByRole('checkbox', { name: 'Whole words only' })).toBeChecked();
		await expect(page.getByRole('checkbox', { name: 'Match capitals' })).not.toBeChecked();
		await find.fill('shepherd');
		const counted = page.getByRole('search').getByRole('status');
		await expect(counted).toHaveText(/^1 of \d+ found\.$/);
		const all = Number((await counted.textContent())?.match(/of ([\d,]+)/)?.[1].replace(',', ''));
		await find.fill('Shepherd');
		await page.getByRole('checkbox', { name: 'Match capitals' }).check();
		await expect(counted).toHaveText('Not found.');
		await page.getByRole('checkbox', { name: 'Match capitals' }).uncheck();
		await find.fill('shep');
		await expect(counted).toHaveText('Not found.');
		await page.getByRole('checkbox', { name: 'Whole words only' }).uncheck();
		await expect(counted).toHaveText(new RegExp(`of ${all.toLocaleString('en')} found`));
		await page.getByRole('checkbox', { name: 'Whole words only' }).check();

		await find.fill('shepherd');
		await find.press('Enter');
		await expect(counted).toHaveText(/^2 of/);
		await expect(page.locator('.cm-match-current')).toHaveText('shepherd');
		await page.getByRole('textbox', { name: 'Replace with' }).fill('pastor');
		await page.getByRole('button', { name: 'Replace all' }).click();
		await expect(page.getByText(/^Replaced [\d,]+ times in [\d,]+ lines\.\s?$/)).toBeAttached();
		await expect(counted).toHaveText('Not found.');
		const lines = await page.evaluate(() => window.__ssMock?.transcript.lines() ?? []);
		expect(lines.filter((l) => /\bshepherd\b/.test(l))).toHaveLength(0);
		expect(lines.filter((l) => /\bpastor\b/.test(l)).length).toBeGreaterThan(10);
		await expect(page.getByRole('button', { name: 'Undo Replace all' })).toBeEnabled();
		await everyLook(page, 'find and replace');
		await page.getByRole('button', { name: 'Undo Replace all' }).click();
		await expect
			.poll(async () =>
				(await page.evaluate(() => window.__ssMock?.transcript.lines() ?? [])).some((l) =>
					/\bpastor\b/.test(l)
				)
			)
			.toBe(false);
		await find.press('Escape');
		await expect(page.getByRole('search')).toHaveCount(0);
		await expect(editor(page)).toBeFocused();
	});
});

test.describe('spelling', () => {
	test('F7 goes to a word to check; a suggestion changes it; Add to dictionary feeds Names and words', async ({
		page
	}) => {
		await openTranscript(page);
		await expect(page.getByText('38 spellings to check')).toBeVisible();
		await expect(page.locator('.cm-misspelt').first()).toHaveText('recieve');
		await caretTo(page, 0, false);
		await page.keyboard.press('F7');
		const bar = page.getByRole('region', { name: 'Check the spelling of recieve' });
		await expect(bar).toBeVisible();
		await expect(bar.getByRole('button', { name: 'receive' })).toBeFocused();
		await everyLook(page, 'the spelling bar');
		await bar.getByRole('button', { name: 'receive' }).click();
		await expect.poll(() => saved(page, 3)).toContain('will receive');
		await expect(editor(page)).toBeFocused();
		await expect(page.getByText('37 spellings to check')).toBeVisible();
		const edits = await saves(page);
		expect(edits.at(-1)?.sort).toBe('edit');

		await page.keyboard.press('F7');
		await expect(bar.getByRole('button', { name: 'receive' })).toBeFocused();
		await bar.getByRole('button', { name: 'Add to dictionary' }).click();
		await expect(
			page
				.getByText('“recieve” was added to Added words in Names and words.', { exact: false })
				.first()
		).toBeVisible();
		expect(await page.evaluate(() => window.__ssMock?.transcript.added)).toEqual(['recieve']);
		await expect(page.getByText('0 spellings to check')).toBeVisible();
		await expect(page.locator('.cm-misspelt')).toHaveCount(0);
		await expect(editor(page)).toBeFocused();
	});
});

test.describe('views', () => {
	test('As heard is read only and keeps the words first heard; switching keeps the place', async ({
		page
	}) => {
		await openTranscript(page);
		await caretTo(page, 300);
		const before = await text(page, 300);
		await page.keyboard.type(' truly');
		await expect.poll(() => saved(page, 300)).toBe(`${before} truly`);
		const place = await selection(page);
		const top = await settledScrollTop(page);

		await page.getByRole('radio', { name: 'As heard' }).click();
		const heard = page.getByRole('textbox', { name: 'Transcript as heard, read only' });
		await expect(heard).toBeVisible();
		await expect(heard).toHaveAttribute('aria-readonly', 'true');
		await expect(page.getByText('They cannot be changed.')).toBeVisible();
		await everyLook(page, 'as heard');

		await page.getByRole('radio', { name: 'Readable' }).click();
		await expect(page.getByRole('region', { name: 'Readable transcript' })).toBeVisible();
		await everyLook(page, 'readable');

		await page.getByRole('radio', { name: 'Corrected' }).click();
		await expect(editor(page)).toBeVisible();
		await expect.poll(() => scrollTop(page)).toBe(top);
		expect(await selection(page)).toEqual(place);
		// The heard words never changed.
		await page.getByRole('radio', { name: 'As heard' }).click();
		await expect(heard).not.toContainText(`${before} truly`);
	});

	test('a found line opens at its time; the place is kept when coming back', async ({ page }) => {
		await openTranscript(page, '&at=10:00');
		await expect(page.getByText(/^Line (\d+) of 1,500 · (9:5\d|10:00)$/)).toBeVisible();
		await caretTo(page, 900);
		const place = await selection(page);
		const top = await settledScrollTop(page);
		await page.getByRole('tab', { name: /^Boundaries/ }).click();
		await expect(page).toHaveURL(/\/workspace\/boundaries/);
		await page.getByRole('tab', { name: /^Transcript/ }).click();
		await expect(editor(page)).toBeVisible();
		await expect.poll(() => selection(page)).toEqual(place);
		await expect.poll(() => scrollTop(page)).toBe(top);
		expect(
			await page.evaluate(() => window.__ssMock?.transcript.closed ?? 0)
		).toBeGreaterThanOrEqual(1);
	});
});

test.describe('earlier versions', () => {
	test('1.1.1 versions are listed; save, compare and go back, which Undo reverses', async ({
		page
	}) => {
		await openTranscript(page);
		await page.getByRole('button', { name: 'Earlier versions' }).click();
		const panel = page.getByRole('region', { name: 'Earlier versions' });
		await expect(panel.getByText('Checked once')).toBeVisible();
		await expect(panel.getByText('Readable text shaped in version 1.1.1')).toBeVisible();
		await expect(panel.getByText(/kept by version 1\.1\.1/).first()).toBeVisible();

		await caretTo(page, 5);
		const before = await text(page, 5);
		await page.keyboard.type(' again');
		await expect.poll(() => saved(page, 5)).toBe(`${before} again`);

		await panel.getByRole('button', { name: 'Compare “Checked once” with now' }).click();
		const diff = page.getByRole('region', { name: 'What changed since “Checked once”' });
		await expect(diff.getByText('1 line differs.')).toBeVisible();
		await expect(diff.locator('ins')).toHaveText(/^Added:\s*again$/);
		await everyLook(page, 'earlier versions');

		await panel.getByRole('textbox', { name: 'Name this version' }).fill('After the first pass');
		await panel.getByRole('button', { name: 'Save this version' }).click();
		await expect(panel.getByText('After the first pass')).toBeVisible();

		await panel.getByRole('button', { name: 'Go back to “Checked once”' }).click();
		await expect(
			page
				.getByRole('region', { name: 'Messages' })
				.getByText('Went back to “Checked once”. 1 line changed.')
		).toBeVisible();
		await expect.poll(() => saved(page, 5)).toBe(before);
		await expect(page.getByRole('button', { name: 'Undo going back to a version' })).toBeEnabled();
		await page.getByRole('button', { name: 'Undo going back to a version' }).click();
		await expect.poll(() => saved(page, 5)).toBe(`${before} again`);
		expect(await text(page, 5)).toBe(`${before} again`);
	});
});

test.describe('passages to check', () => {
	test('sit beside the transcript; Listen shows the line and plays it', async ({ page }) => {
		await openTranscript(page);
		const panel = page.getByRole('region', { name: 'Passages to check' });
		await expect(panel).toBeVisible();
		await expect(page.getByRole('button', { name: 'Passages to check' })).toHaveAttribute(
			'aria-expanded',
			'true'
		);
		await expect
			.poll(() => page.evaluate(() => window.__ssPlayer?.status), { timeout: 15_000 })
			.toBe('ready');
		const listen = panel.getByRole('button', { name: /^Listen: / }).first();
		await listen.click();
		await expect
			.poll(async () => {
				const s = await selection(page);
				return s ? s.head - s.anchor : 0;
			})
			.toBeGreaterThan(0);
		await expect.poll(() => page.evaluate(() => window.__ssPlayer?.playing)).toBe(true);
		await page.evaluate(() => window.__ssPlayer?.pause());
		await everyLook(page, 'passages beside the transcript');
		await page.getByRole('button', { name: 'Passages to check' }).click();
		await expect(panel).toHaveCount(0);
	});
});

test.describe('the side column', () => {
	const TOOLS = ['Speakers', 'Names and words', 'Lines and timings'];

	async function openAll(page: Page) {
		await openTranscript(page);
		for (const name of TOOLS) {
			const toggle = page.getByRole('button', { name, exact: true });
			await toggle.click();
			await expect(toggle).toHaveAttribute('aria-expanded', 'true');
		}
		const side = page.getByRole('complementary', { name: 'Transcript tools' });
		// Every open panel, stacked in toolbar order, with Passages to check last.
		const headings = side.getByRole('heading', { level: 2 });
		await expect(headings).toHaveText([...TOOLS, 'Passages to check']);
		return side;
	}

	/** True when the page scrolls sideways. */
	const sideways = (page: Page) =>
		page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth + 1);

	test('holds Speakers, Names and words, Lines and timings and Passages to check together', async ({
		page
	}) => {
		await page.setViewportSize({ width: 1280, height: 900 });
		const side = await openAll(page);
		await caretTo(page, 3);
		await expect(side.getByText('Line 4, from', { exact: false })).toBeVisible();
		// Beside the transcript, scrolling on its own.
		const main = await page.locator('.tx .main').boundingBox();
		const box = await side.boundingBox();
		expect(box && main && box.x >= main.x + main.width).toBe(true);
		expect(await sideways(page)).toBe(false);
		await everyLook(page, 'Speakers, Names and words and Lines and timings beside the transcript');
		// Each closes on its own; the others stay.
		await page.getByRole('button', { name: 'Names and words', exact: true }).click();
		await expect(side.getByRole('heading', { level: 2 })).toHaveText([
			'Speakers',
			'Lines and timings',
			'Passages to check'
		]);
	});

	for (const width of [900, 400]) {
		test(`stacks below the transcript at ${width} pixels wide`, async ({ page }) => {
			await page.setViewportSize({ width, height: 800 });
			const side = await openAll(page);
			const main = await page.locator('.tx .main').boundingBox();
			const box = await side.boundingBox();
			expect(box && main && box.y >= main.y + main.height).toBe(true);
			expect(box && box.width <= width).toBe(true);
			expect(await sideways(page)).toBe(false);
			await axe(page, `the side column at ${width} pixels`);
		});
	}
});

test.describe('playing', () => {
	test('the spoken word is highlighted; times and words play from where they are', async ({
		page
	}) => {
		await openTranscript(page);
		await expect
			.poll(() => page.evaluate(() => window.__ssPlayer?.status), { timeout: 15_000 })
			.toBe('ready');
		await page.evaluate(() => window.__ssPlayer?.seek(9.5));
		const now = page.locator('.cm-now');
		await expect(now).toHaveCount(1);
		await expect(page.locator('.cm-now-time button')).toHaveText('0:08');

		await page.locator('.cm-time-gutter button', { hasText: '0:15' }).click();
		await expect
			.poll(() => page.evaluate(() => window.__ssPlayer?.position ?? 0))
			.toBeGreaterThanOrEqual(15);
		await page.evaluate(() => window.__ssPlayer?.pause());

		// Alt and click a word: plays from it, the caret does not move.
		const word = page.locator('.cm-line').nth(3).getByText('road');
		await word.click({ modifiers: ['Alt'] });
		const position = await page.evaluate(() => window.__ssPlayer?.position ?? 0);
		expect(position).toBeGreaterThan(22);
		expect(position).toBeLessThan(27);
		await page.evaluate(() => window.__ssPlayer?.pause());
		await expect(page.getByRole('switch', { name: 'Follow playback' })).toHaveAttribute(
			'aria-checked',
			'true'
		);
		await everyLook(page, 'corrected, playing');
	});
});

test('@timing keystroke to screen at 1,500 lines', async ({ page }) => {
	test.setTimeout(60_000);
	// The mock answers a save in a later task, as the app's core does: a save
	// is never waited for while the key is handled. On the Phase 3 gate's
	// fixture: the same 1,500 lines, in the sermon of a 90-minute service.
	await openTranscript(page, '&mockTranscriptDelay=2&mockFixture=service90');
	// A bare text box in the same page gives the method's floor: each keystroke
	// waits for the next frame, about 16.7 ms apart.
	await page.evaluate(() => {
		const floor = document.createElement('textarea');
		floor.id = 'floor';
		floor.setAttribute('aria-label', 'Floor');
		document.body.append(floor);
		const w = window as unknown as {
			__keys: { work: number[]; paint: number[]; on: boolean };
		};
		w.__keys = { work: [], paint: [], on: false };
		window.addEventListener(
			'keydown',
			(e) => {
				if (!w.__keys.on) return;
				const t0 = e.timeStamp;
				// After the key's own task: the editor has handled it and saved it.
				const work = new MessageChannel();
				work.port1.onmessage = () => {
					w.__keys.work.push(performance.now() - t0);
					work.port1.close();
				};
				work.port2.postMessage(0);
				// After the next frame is painted.
				requestAnimationFrame(() => {
					const paint = new MessageChannel();
					paint.port1.onmessage = () => {
						w.__keys.paint.push(performance.now() - t0);
						paint.port1.close();
					};
					paint.port2.postMessage(0);
				});
			},
			true
		);
	});
	const measure = async (focus: () => Promise<void>) => {
		await focus();
		await page.evaluate(() => {
			const w = window as unknown as { __keys: { work: number[]; paint: number[]; on: boolean } };
			w.__keys = { work: [], paint: [], on: true };
		});
		await page.keyboard.type('and the farmer waits for the rain to come again ', { delay: 50 });
		for (let i = 0; i < 10; i++) await page.keyboard.press('Backspace', { delay: 50 });
		await page.waitForTimeout(200);
		return page.evaluate(() => {
			const w = window as unknown as { __keys: { work: number[]; paint: number[]; on: boolean } };
			w.__keys.on = false;
			const sorted = (a: number[]) => [...a].sort((x, y) => x - y);
			const pick = (a: number[], q: number) => a[Math.min(a.length - 1, Math.floor(q * a.length))];
			const work = sorted(w.__keys.work);
			const paint = sorted(w.__keys.paint);
			return {
				keys: work.length,
				work50: pick(work, 0.5),
				work95: pick(work, 0.95),
				workMax: work.at(-1) ?? 0,
				paint50: pick(paint, 0.5),
				paint95: pick(paint, 0.95),
				paintMax: paint.at(-1) ?? 0
			};
		});
	};
	const floor = await measure(() => page.locator('#floor').focus());
	const transcript = await measure(() => caretTo(page, 750));
	const sent = await page.evaluate(() => window.__ssMock?.transcript.edits.length ?? 0);
	console.log(
		`keystroke at 1,500 lines (ms): work p50 ${transcript.work50.toFixed(1)} p95 ${transcript.work95.toFixed(1)} max ${transcript.workMax.toFixed(1)}; ` +
			`to next paint p50 ${transcript.paint50.toFixed(1)} p95 ${transcript.paint95.toFixed(1)} max ${transcript.paintMax.toFixed(1)}; ` +
			`bare text box p50 ${floor.paint50.toFixed(1)} p95 ${floor.paint95.toFixed(1)}; saves ${sent} for ${transcript.keys} keys`
	);
	expect(transcript.keys).toBe(58);
	// The editor's own work for a keystroke, saving included, is well inside a frame.
	expect(transcript.work95).toBeLessThan(16);
	// On screen within the budget, and no keystroke near a stall.
	expect(transcript.paint95).toBeLessThan(16);
	expect(transcript.paintMax).toBeLessThan(50);
	expect(sent).toBeGreaterThan(40);
});
