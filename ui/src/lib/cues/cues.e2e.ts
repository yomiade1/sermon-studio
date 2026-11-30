/**
 * Lines and timings in a browser, on the Transcript page against the mock
 * core (1,500 made-up lines): Enter splits the line at the cursor and Undo
 * joins it again; join, remove, retime and add from the panel with the
 * keyboard only, each one undo step; Tidy paragraphs; a wording suggestion
 * sent to Passages to check; and axe in light, dark and forced colours.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

/** "Light in a dark place (1)": its transcript is ready to review. */
const REVIEW = 'synthetic-00004';
const LINES = 1500;

const editor = (page: Page) => page.getByRole('textbox', { name: 'Transcript', exact: true });
const count = (page: Page) => page.evaluate(() => window.__ssTranscript?.lines() ?? 0);
const text = (page: Page, i: number) => page.evaluate((n) => window.__ssTranscript?.text(n), i);

async function openTranscript(page: Page, query = '') {
	await page.goto(`/workspace/transcript?id=${REVIEW}${query}`);
	await expect(editor(page)).toBeVisible();
	await expect.poll(() => count(page)).toBe(LINES);
}

async function caretTo(page: Page, line: number, end = true) {
	await page.evaluate(([n, e]) => window.__ssTranscript?.caretTo(n, e), [line, end] as const);
	await expect(editor(page)).toBeFocused();
}

/** Opens the panel from the toolbar with the keyboard. */
async function openPanel(page: Page) {
	const toggle = page.getByRole('button', { name: 'Lines and timings', exact: true });
	await toggle.focus();
	await page.keyboard.press('Enter');
	await expect(toggle).toHaveAttribute('aria-expanded', 'true');
	await expect(page.getByRole('heading', { name: 'Lines and timings', level: 2 })).toBeVisible();
}

const LOOKS = [
	{ name: 'light', colorScheme: 'light' as const, forcedColors: 'none' as const },
	{ name: 'dark', colorScheme: 'dark' as const, forcedColors: 'none' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const }
];

test('Lines and timings has no axe problems in light, dark and forced colours', async ({
	page
}) => {
	await openTranscript(page, '&mockWording=ready');
	await openPanel(page);
	await caretTo(page, 3);
	await expect(page.getByText('Line 4, from', { exact: false })).toBeVisible();
	// A refused change shows its alert too.
	const end = page.getByRole('textbox', { name: 'End' }).first();
	await end.fill('0:00');
	await page.getByRole('button', { name: 'Change times' }).click();
	await expect(
		page.getByRole('alert').filter({ hasText: 'end time must come after' })
	).toBeVisible();
	for (const look of LOOKS) {
		await page.emulateMedia({
			colorScheme: look.colorScheme,
			forcedColors: look.forcedColors,
			reducedMotion: 'reduce'
		});
		await page.evaluate(
			() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
		);
		const result = await new AxeBuilder({ page }).analyze();
		const problems = result.violations.map(
			(v) => `${v.id}: ${v.help}\n  ${v.nodes.map((n) => n.target.join(' ')).join('\n  ')}`
		);
		expect(problems, `${look.name}\n${problems.join('\n')}`).toEqual([]);
	}
	// The panel's dividers show in forced colours.
	const border = await page
		.getByRole('heading', { name: 'Add a line' })
		.locator('..')
		.evaluate((el) => getComputedStyle(el).borderTopStyle);
	expect(border).toBe('solid');
});

test('Enter splits the line at the cursor, and Undo joins it again', async ({ page }) => {
	await openTranscript(page);
	const whole = (await text(page, 5)) ?? '';
	const at = whole.indexOf(' ') + 1;
	await page.evaluate(
		([n, a]) => {
			const from = (window.__ssTranscript?.lineStart(n) ?? 0) + a;
			window.__ssTranscript?.select(from, from);
		},
		[5, at] as const
	);
	await page.keyboard.press('Enter');
	await expect.poll(() => count(page)).toBe(LINES + 1);
	expect(await text(page, 5)).toBe(whole.slice(0, at).trim());
	expect(await text(page, 6)).toBe(whole.slice(at).trim());
	// The cursor is at the start of the new line, in the text.
	await expect(editor(page)).toBeFocused();
	const sel = await page.evaluate(() => window.__ssTranscript?.selection());
	const start6 = await page.evaluate(() => window.__ssTranscript?.lineStart(6));
	expect(sel).toEqual({ anchor: start6, head: start6 });
	await expect(page.getByRole('button', { name: 'Undo line change' })).toBeEnabled();

	// Enter at the end of a line cannot split it, and says why.
	await caretTo(page, 8);
	await page.keyboard.press('Enter');
	await expect(
		page.getByRole('status').filter({ hasText: 'Put the cursor between two words' })
	).toHaveCount(1);
	expect(await count(page)).toBe(LINES + 1);

	await page.keyboard.press('Control+z');
	await expect.poll(() => count(page)).toBe(LINES);
	expect(await text(page, 5)).toBe(whole);
});

test('join, remove, retime and add with the keyboard only, each one undo step', async ({
	page
}) => {
	await openTranscript(page);
	await openPanel(page);
	await caretTo(page, 10);
	const first = (await text(page, 10)) ?? '';
	const second = (await text(page, 11)) ?? '';

	// Join with next line.
	const join = page.getByRole('button', { name: 'Join with next line' });
	await join.focus();
	await page.keyboard.press('Enter');
	await expect.poll(() => count(page)).toBe(LINES - 1);
	expect(await text(page, 10)).toBe(`${first} ${second}`);
	// Focus stays in the panel, where the person acted.
	await expect(join).toBeFocused();
	const undo = page.getByRole('button', { name: 'Undo line change' });
	await undo.focus();
	await page.keyboard.press('Enter');
	await expect.poll(() => count(page)).toBe(LINES);

	// Remove the line; Undo brings it back.
	await caretTo(page, 20);
	const removed = await text(page, 20);
	const remove = page.getByRole('button', { name: 'Remove line' });
	await remove.focus();
	await page.keyboard.press('Enter');
	await expect.poll(() => count(page)).toBe(LINES - 1);
	expect(await text(page, 20)).not.toBe(removed);
	await page.getByRole('button', { name: 'Undo line change' }).click();
	await expect.poll(() => count(page)).toBe(LINES);
	expect(await text(page, 20)).toBe(removed);

	// Retime: type new times and press Enter in the field.
	await caretTo(page, 30);
	const where = page.getByText(/^Line 31, from /);
	const before = await where.textContent();
	const endField = page.getByRole('textbox', { name: 'End' }).first();
	const endNow = await endField.inputValue();
	await endField.focus();
	await page.keyboard.press('Control+a');
	await page.keyboard.type(endNow.replace(/(\d+)(\.\d+)?$/, (_m, s: string) => `${s}.5`));
	await page.keyboard.press('Enter');
	await expect(where).not.toHaveText(before ?? '');
	expect(await count(page)).toBe(LINES);

	// Add a line after line 31.
	await page.getByRole('button', { name: 'Use the time after this line' }).click();
	const words = page.getByRole('textbox', { name: 'Words' });
	await words.focus();
	await page.keyboard.type('A new line, typed by hand.');
	await page.keyboard.press('Enter');
	await expect.poll(() => count(page)).toBe(LINES + 1);
	await expect(words).toHaveValue('');
	const texts = await page.evaluate(() => window.__ssMock?.transcript.lines() ?? []);
	expect(texts).toContain('A new line, typed by hand.');
});

test('Tidy paragraphs and a wording suggestion', async ({ page }) => {
	await openTranscript(page, '&mockWording=ready');
	await openPanel(page);
	await caretTo(page, 2);
	await page.getByRole('button', { name: 'Tidy paragraphs' }).click();
	await expect(
		page.getByText('The paragraphs are made from the lines. There is nothing to tidy.')
	).toBeVisible();
	await expect(page.getByRole('button', { name: 'Undo Tidy paragraphs' })).toBeEnabled();

	const line = await text(page, 2);
	await page.getByRole('button', { name: 'Suggest tidier wording' }).click();
	await expect(
		page.getByRole('status').filter({ hasText: 'added to Passages to check' })
	).toHaveCount(1);
	expect(await page.evaluate(() => window.__ssMock?.cues.suggested)).toEqual([1002]);
	// The words did not change.
	expect(await text(page, 2)).toBe(line);
});

test('wording suggestions are off unless turned on', async ({ page }) => {
	await openTranscript(page);
	await openPanel(page);
	await expect(
		page.getByText('Suggest tidier wording is turned off.', { exact: false })
	).toBeVisible();
	await expect(page.getByRole('button', { name: 'Suggest tidier wording' })).toHaveCount(0);
});
