/**
 * Speakers in a browser, on the gallery page at the side column's width:
 * axe in light, dark, higher contrast and Windows contrast themes (with a
 * name being typed and a part's times open), the whole panel by keyboard
 * alone, and a guess that is stopped; then beside the transcript in the
 * app, where it plays the service's audio.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

const SECTION = 'section[aria-labelledby="g-speakers"]';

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

async function open(page: Page, look: Look = looks[0], extra = '') {
	await page.emulateMedia({
		forcedColors: look.forcedColors ?? 'none',
		colorScheme: look.colorScheme ?? 'light'
	});
	await page.setViewportSize({ width: 1200, height: 900 });
	const query = look.query + (extra ? `${look.query ? '&' : '?'}${extra}` : '');
	await page.goto(`/gallery${query}`);
	const theme = new URLSearchParams(look.query).get('theme');
	if (theme) await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
	const section = page.locator(SECTION);
	await section.scrollIntoViewIfNeeded();
	await expect(section.getByText('30 parts, 2 checked', { exact: true })).toBeVisible();
	return section;
}

const rows = (page: Page) => page.locator(`${SECTION} tr[data-part]`);

async function axe(page: Page) {
	const result = await new AxeBuilder({ page }).include(SECTION).analyze();
	return result.violations.map(
		(v) => `${v.id}: ${v.help}\n  ${v.nodes.map((n) => n.target.join(' ')).join('\n  ')}`
	);
}

for (const look of looks) {
	test(`Speakers has no axe problems: ${look.name}`, async ({ page }) => {
		const section = await open(page, look);
		let problems = await axe(page);
		expect(problems, problems.join('\n')).toEqual([]);

		// A name being typed, a part's times open with a problem, the whole service.
		await section.getByRole('button', { name: 'Add a speaker' }).click();
		await expect(section.getByRole('textbox', { name: 'New speaker’s name' })).toBeFocused();
		await section.getByRole('radio', { name: 'Whole service' }).click();
		await rows(page)
			.nth(0)
			.getByRole('button', { name: /^Change the times/ })
			.click();
		await section.getByRole('textbox', { name: 'End' }).fill('0:00');
		await section.getByRole('button', { name: 'Save times' }).click();
		await expect(section.getByRole('alert')).toHaveText('The end must come after the start.');
		problems = await axe(page);
		expect(problems, problems.join('\n')).toEqual([]);
	});
}

test('the side panel never scrolls sideways at the side column’s width', async ({ page }) => {
	const section = await open(page);
	const sizes = await section
		.locator('.speakers')
		.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
	expect(sizes.scroll).toBeLessThanOrEqual(sizes.client + 1);
});

test('everything works with the keyboard alone', async ({ page }) => {
	const section = await open(page);
	// Add a speaker: Enter opens the name, Enter saves it.
	await section.getByRole('button', { name: 'Add a speaker' }).focus();
	await page.keyboard.press('Enter');
	await page.keyboard.type('Pastor Ann');
	await page.keyboard.press('Enter');
	await expect(section.getByRole('button', { name: 'Rename Pastor Ann' })).toBeFocused();

	// Choose her as the preacher.
	await section.getByRole('combobox', { name: 'Who is the preacher?' }).focus();
	await section.getByRole('combobox', { name: 'Who is the preacher?' }).selectOption('speaker_3');
	await expect(section.getByText(/0 parts · preacher/)).toBeVisible();

	// A part's speaker and Checked, by keyboard.
	const first = rows(page).nth(0);
	await first.getByRole('combobox', { name: /^Speaker of part 1/ }).focus();
	await first.getByRole('combobox', { name: /^Speaker of part 1/ }).selectOption('speaker_3');
	await expect(section.getByText(/1 part · preacher/)).toBeVisible();
	await first.getByRole('checkbox', { name: /^Checked/ }).focus();
	await page.keyboard.press('Space');
	await expect(section.getByText('30 parts, 3 checked', { exact: true })).toBeVisible();

	// Alt+P plays the part with focus.
	await page.keyboard.press('Alt+p');
	await expect(page.locator('.speakers-note')).toHaveText('Played 0:32 to 0:34.');

	// Change its times: Enter opens them, Escape closes and focus goes back.
	await first.getByRole('button', { name: /^Change the times/ }).focus();
	await page.keyboard.press('Enter');
	await expect(section.getByRole('textbox', { name: 'Start' })).toBeFocused();
	await page.keyboard.press('Escape');
	await expect(first.getByRole('button', { name: /^Change the times/ })).toBeFocused();
	await page.keyboard.press('Enter');
	await page.keyboard.press('Tab');
	await expect(section.getByRole('textbox', { name: 'End' })).toBeFocused();
	await page.keyboard.press('Control+a');
	await page.keyboard.type('0:33.5');
	await page.keyboard.press('Enter');
	await expect(first.getByText('to 0:33.5')).toBeVisible();
	await expect(first.getByRole('button', { name: /^Change the times/ })).toBeFocused();

	// Add a part at the playhead, then Undo it.
	await section.getByRole('button', { name: 'Add a part' }).focus();
	await page.keyboard.press('Enter');
	await expect(section.getByText('31 parts, 3 checked', { exact: true })).toBeVisible();
	await expect(page.locator(':focus')).toHaveAccessibleName(/^Change the times of part/);
	await section.getByRole('button', { name: 'Undo speaker change' }).focus();
	await page.keyboard.press('Enter');
	await expect(section.getByText('30 parts, 3 checked', { exact: true })).toBeVisible();
});

test('a guess shows that it is listening and can be stopped', async ({ page }) => {
	const section = await open(page, looks[0], 'guessMs=6000');
	await section.getByRole('spinbutton', { name: 'How many speakers?' }).fill('3');
	await section.getByRole('button', { name: 'Guess' }).click();
	await expect(section.locator('p.working')).toHaveText(
		'Listening… This can take a minute for a long service.'
	);
	const problems = await axe(page);
	expect(problems, problems.join('\n')).toEqual([]);
	await section.getByRole('button', { name: 'Stop' }).click();
	await expect(section.getByRole('button', { name: 'Guess' })).toBeVisible();
	await expect(section.getByText('30 parts, 2 checked', { exact: true })).toBeVisible();
	await section.getByRole('button', { name: 'Guess' }).click();
	await expect(section.getByText('60 parts, 0 checked', { exact: true })).toBeVisible({
		timeout: 10_000
	});
});

test('beside the transcript, Listen plays the service and the panel closes', async ({ page }) => {
	await page.goto('/workspace/transcript?id=synthetic-00004');
	await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
	const toggle = page.getByRole('button', { name: 'Speakers', exact: true });
	await expect(toggle).toHaveAttribute('aria-expanded', 'false');
	await toggle.click();
	const panel = page.getByRole('region', { name: 'Speakers' });
	await expect(panel).toBeVisible();
	await expect(panel.getByText('30 parts, 2 checked', { exact: true })).toBeVisible();
	await expect
		.poll(() => page.evaluate(() => window.__ssPlayer?.status), { timeout: 15_000 })
		.toBe('ready');
	await panel.getByRole('radio', { name: 'Whole service' }).click();
	await panel
		.getByRole('button', { name: /^Listen to part 2,/ })
		.first()
		.click();
	await expect.poll(() => page.evaluate(() => window.__ssPlayer?.playing)).toBe(true);
	await page.evaluate(() => window.__ssPlayer?.pause());
	const result = await new AxeBuilder({ page }).include('#transcript-side').analyze();
	expect(result.violations.map((v) => v.id)).toEqual([]);
	await toggle.click();
	await expect(panel).toHaveCount(0);
});
