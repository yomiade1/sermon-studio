/**
 * Names and words beside the transcript, in a browser against the mock
 * core (the Transcript page's 1,500 made-up lines): opened from the toolbar
 * and from the command palette, axe in light, dark and forced colours,
 * and the whole flow with the keyboard only: add a word, add a correction,
 * approve it, allow approved corrections, see what would change, apply it
 * (one step of the transcript's Undo, no time moved), and undo it.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

/** "Light in a dark place (1)": its transcript is ready to review. */
const REVIEW = 'synthetic-00004';

async function openTranscript(page: Page) {
	await page.goto(`/workspace/transcript?id=${REVIEW}`);
	await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
	await expect.poll(() => page.evaluate(() => window.__ssTranscript?.lines() ?? 0)).toBe(1500);
}

const panel = (page: Page) => page.getByRole('region', { name: 'Names and words' });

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

test('opens beside the transcript from the toolbar and the palette, with no axe problems', async ({
	page
}) => {
	await openTranscript(page);
	const button = page.getByRole('button', { name: 'Names and words', exact: true });
	await expect(button).toHaveAttribute('aria-expanded', 'false');
	await button.click();
	await expect(button).toHaveAttribute('aria-expanded', 'true');
	const side = panel(page);
	await expect(side.getByRole('combobox', { name: 'List' })).toBeVisible();
	// It sits beside the text, not in a window.
	await expect(page.getByRole('dialog')).toHaveCount(0);
	const [text, beside] = await Promise.all([
		page.getByRole('textbox', { name: 'Transcript', exact: true }).boundingBox(),
		side.boundingBox()
	]);
	expect(beside!.x).toBeGreaterThan(text!.x + text!.width - 1);
	await everyLook(page, 'Names and words open');

	await side.getByRole('button', { name: 'Close Names and words' }).click();
	await expect(side).toHaveCount(0);
	await page.keyboard.press('Control+k');
	await page.getByRole('combobox', { name: 'Search sermons and commands' }).fill('names and words');
	await page.keyboard.press('Enter');
	await expect(side.getByRole('heading', { name: 'Names and words', level: 2 })).toBeFocused();
});

test('the keyboard alone adds words and corrections, applies them and undoes them', async ({
	page
}) => {
	await openTranscript(page);
	const before = await page.evaluate(() => window.__ssMock?.transcript.lines() ?? []);
	const target = before.findIndex((l) => / the shepherd /.test(l));
	expect(target).toBeGreaterThanOrEqual(0);
	const affected = before.filter((l) => /\bshepherd\b/i.test(l)).length;

	await page.getByRole('button', { name: 'Names and words', exact: true }).focus();
	await page.keyboard.press('Enter');
	const side = panel(page);

	// A word, typed and added with Enter.
	await side.getByRole('textbox', { name: 'Add to Church names' }).focus();
	await page.keyboard.type('Grace Chapel');
	await page.keyboard.press('Enter');
	await expect(side.getByRole('list', { name: 'Church names' })).toContainText('Grace Chapel');

	// A correction, typed in the two fields and added with Enter.
	const form = side.getByRole('form', { name: 'Add a correction' });
	await form.getByRole('textbox', { name: 'Find' }).focus();
	await page.keyboard.type('shepherd');
	await page.keyboard.press('Tab');
	await page.keyboard.type('Good Shepherd');
	await page.keyboard.press('Enter');
	const rule = side.getByRole('listitem', { name: /^Correction 1/ });
	await expect(rule).toBeVisible();

	// Approved with Space; the policy chosen with the arrow keys.
	await rule.getByRole('checkbox', { name: 'Approved' }).focus();
	await page.keyboard.press('Space');
	await expect(rule.getByRole('checkbox', { name: 'Approved' })).toBeChecked();
	const policy = side.getByRole('combobox', { name: 'When corrections are approved' });
	await policy.focus();
	await page.keyboard.press('ArrowDown');
	await expect(policy).toHaveValue('approved');
	await expect(side.getByText('1 approved correction would change the transcript.')).toBeVisible();

	// Show what would change.
	await side.getByRole('button', { name: 'Show what would change' }).focus();
	await page.keyboard.press('Enter');
	const preview = side.getByRole('region', { name: 'What would change' });
	await expect(preview).toContainText(`would change ${affected} lines`);
	await everyLook(page, 'what would change');

	// Apply asks first, then changes the corrected words only.
	await side.getByRole('button', { name: 'Apply approved corrections…' }).focus();
	await page.keyboard.press('Enter');
	const confirm = side.getByRole('region', { name: 'Apply these corrections?' });
	await expect(confirm).toBeFocused();
	await everyLook(page, 'asking before applying');
	await confirm.getByRole('button', { name: 'Apply these corrections' }).focus();
	await page.keyboard.press('Enter');
	await expect(side.getByRole('button', { name: 'Undo last corrections' })).toBeFocused();
	await expect
		.poll(() => page.evaluate((n) => window.__ssMock?.transcript.lines()[n], target))
		.toContain('the Good Shepherd');
	await expect
		.poll(() => page.evaluate((n) => window.__ssTranscript?.text(n), target))
		.toContain('the Good Shepherd');
	// One step of the transcript's own Undo.
	await expect(page.getByRole('button', { name: 'Undo corrections', exact: true })).toBeEnabled();

	await page.keyboard.press('Enter');
	await expect
		.poll(() => page.evaluate((n) => window.__ssTranscript?.text(n), target))
		.toBe(before[target]);
	expect(await page.evaluate(() => window.__ssMock?.transcript.lines())).toEqual(before);
	await expect(side.getByRole('button', { name: 'Undo last corrections' })).toBeDisabled();
});

test('a word added to the dictionary is in Added words', async ({ page }) => {
	await openTranscript(page);
	await page.evaluate(() => window.__ssTranscript?.caretTo(0, false));
	await page.keyboard.press('F7');
	const bar = page.getByRole('region', { name: 'Check the spelling of recieve' });
	await bar.getByRole('button', { name: 'Add to dictionary' }).click();
	await page.getByRole('button', { name: 'Names and words', exact: true }).click();
	const side = panel(page);
	await side.getByRole('combobox', { name: 'List' }).selectOption('added');
	await expect(side.getByRole('list', { name: 'Added words' })).toContainText('recieve');
	await expect(side.getByRole('combobox', { name: 'List' })).toContainText('Church names (0)');
});
