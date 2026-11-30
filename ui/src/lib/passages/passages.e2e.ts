/**
 * Passages to check in a browser, on the gallery page: axe in light, dark,
 * higher contrast and Windows contrast themes (with Change open and the
 * Bible references shown), focus on the next passage after Keep with the
 * keyboard, and the progress meter legible in forced colours.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

const SECTION = 'section[aria-labelledby="g-passages"]';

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
	await expect(section.getByText('0 of 5 checked', { exact: true })).toBeVisible();
	return section;
}

const cards = (page: Page) => page.locator(`${SECTION} [data-passage]`);

async function axe(page: Page) {
	const result = await new AxeBuilder({ page }).include(SECTION).analyze();
	return result.violations.map(
		(v) => `${v.id}: ${v.help}\n  ${v.nodes.map((n) => n.target.join(' ')).join('\n  ')}`
	);
}

for (const look of looks) {
	test(`Passages to check has no axe problems: ${look.name}`, async ({ page }) => {
		const section = await open(page, look);
		// A checked passage, the references shown and Change open.
		await cards(page)
			.nth(0)
			.getByRole('button', { name: /^Keep as heard/ })
			.click();
		await expect(section.getByText('1 of 5 checked', { exact: true })).toBeVisible();
		await section.getByRole('button', { name: /^Bible references/ }).click();
		await cards(page)
			.nth(1)
			.getByRole('button', { name: /^Change the words/ })
			.click();
		await expect(section.getByRole('textbox', { name: 'Corrected words' })).toBeFocused();
		const problems = await axe(page);
		expect(problems, problems.join('\n')).toEqual([]);

		// And a suggestion being used, with the listening confirmation missed.
		await section.getByRole('button', { name: 'Cancel' }).click();
		await cards(page)
			.nth(3)
			.getByRole('button', { name: /^Use the suggestion/ })
			.click();
		await section.getByRole('button', { name: 'Use this wording' }).click();
		await expect(section.getByText('Listen to the line, then tick the box.')).toBeVisible();
		const again = await axe(page);
		expect(again, again.join('\n')).toEqual([]);
	});
}

test('focus stays on the next passage after Keep, with the keyboard only', async ({ page }) => {
	const section = await open(page);
	const keep = cards(page)
		.nth(0)
		.getByRole('button', { name: /^Keep as heard/ });
	await keep.focus();
	await page.keyboard.press('Enter');
	await expect(section.getByText('1 of 5 checked', { exact: true })).toBeVisible();
	await expect(cards(page).nth(1)).toBeFocused();
	await expect(cards(page).nth(1)).toHaveAttribute('data-passage', 'p-hard-1');
	// Tab reaches the next passage's buttons: Listen, then Keep.
	await page.keyboard.press('Tab');
	await expect(page.locator(':focus')).toHaveAttribute('aria-label', /^Listen/);
	await page.keyboard.press('Tab');
	await expect(page.locator(':focus')).toHaveAttribute('aria-label', /^Keep as heard/);
	await page.keyboard.press('Enter');
	await expect(section.getByText('2 of 5 checked', { exact: true })).toBeVisible();
	await expect(cards(page).nth(2)).toBeFocused();
	// The checked passages' rows stay where they were, updated in place.
	await expect(cards(page).nth(0).getByText('Checked')).toBeVisible();
	await expect(cards(page).nth(1).getByText('Checked')).toBeVisible();
	// Undo reverses the latest step.
	await section.getByRole('button', { name: 'Undo checking' }).click();
	await expect(section.getByText('1 of 5 checked', { exact: true })).toBeVisible();
});

test('one at a time, Keep moves to the next passage to check', async ({ page }) => {
	const section = await open(page);
	await section.getByRole('switch', { name: 'One at a time' }).click();
	await expect(cards(page)).toHaveCount(1);
	await expect(section.getByText('Passage 1 of 5')).toBeVisible();
	await cards(page)
		.nth(0)
		.getByRole('button', { name: /^Keep as heard/ })
		.click();
	await expect(section.getByText('Passage 2 of 5')).toBeVisible();
	await expect(cards(page).nth(0)).toBeFocused();
});

for (const look of looks.filter((l) => l.forcedColors)) {
	test(`the meter shows in forced colours: ${look.name}`, async ({ page }) => {
		const section = await open(page, look);
		await cards(page)
			.nth(0)
			.getByRole('button', { name: /^Keep as heard/ })
			.click();
		await expect(section.getByText('1 of 5 checked', { exact: true })).toBeVisible();
		const bar = section.getByRole('progressbar', { name: 'Passages checked' });
		const [border, fill] = await bar.evaluate((el) => {
			const fillEl = el.querySelector('i');
			return [
				getComputedStyle(el).borderTopStyle,
				fillEl ? getComputedStyle(fillEl).backgroundColor : ''
			];
		});
		expect(border).toBe('solid');
		expect(fill).not.toBe('rgba(0, 0, 0, 0)');
	});
}
