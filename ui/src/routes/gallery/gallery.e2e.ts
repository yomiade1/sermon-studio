import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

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
	{ name: 'dark, higher contrast', query: '?theme=dark&contrast=more' },
	{ name: 'dark from Windows', query: '', colorScheme: 'dark' },
	{ name: 'forced colours, light', query: '', forcedColors: 'active', colorScheme: 'light' },
	{ name: 'forced colours, dark', query: '', forcedColors: 'active', colorScheme: 'dark' }
];

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

/** Wait until the gallery has put the theme from the query string on <html>. */
async function themeApplied(page: Page, query: string) {
	const p = new URLSearchParams(query);
	const html = page.locator('html');
	const theme = p.get('theme');
	if (theme) await expect(html).toHaveAttribute('data-theme', theme);
	if (p.get('contrast')) await expect(html).toHaveAttribute('data-contrast', 'more');
}

for (const look of looks) {
	test.describe(look.name, () => {
		test.beforeEach(async ({ page }) => {
			await page.emulateMedia({
				forcedColors: look.forcedColors ?? 'none',
				colorScheme: look.colorScheme ?? 'light'
			});
			await page.goto(`/gallery${look.query}`);
			await expect(
				page.getByRole('heading', { level: 1, name: 'Component gallery' })
			).toBeVisible();
			await themeApplied(page, look.query);
		});

		test('the gallery has no axe problems', async ({ page }) => {
			await axe(page, 'gallery');
		});

		test('the sheet, menu, palette and toast have no axe problems when open', async ({ page }) => {
			await page.getByRole('button', { name: 'Open a sheet' }).click();
			await expect(page.getByRole('dialog', { name: 'Sermon details' })).toBeVisible();
			await expect(page.getByRole('textbox', { name: 'Title' }).last()).toBeFocused();
			await axe(page, 'sheet open');
			await page.keyboard.press('Escape');
			await expect(page.getByRole('button', { name: 'Open a sheet' })).toBeFocused();

			await page.getByRole('button', { name: 'Tools' }).click();
			await expect(page.getByRole('menu', { name: 'Tools' })).toBeVisible();
			await axe(page, 'menu open');
			await page.keyboard.press('Escape');

			await page.getByRole('button', { name: 'Show a toast with Undo' }).click();
			await expect(
				page.getByRole('region', { name: 'Messages' }).getByRole('button', { name: 'Undo' })
			).toBeVisible();
			await axe(page, 'toast shown');

			await page.keyboard.press('Control+k');
			await expect(
				page.getByRole('combobox', { name: 'Search sermons and commands' })
			).toBeFocused();
			await page.keyboard.press('ArrowDown');
			await axe(page, 'palette open');
		});
	});
}

test('dark and light really differ, and forced colours use system colours', async ({ page }) => {
	await page.goto('/gallery?theme=light');
	await themeApplied(page, '?theme=light');
	const lightBg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
	await page.goto('/gallery?theme=dark');
	await themeApplied(page, '?theme=dark');
	const darkBg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
	expect(lightBg).toBe('rgb(244, 245, 248)');
	expect(darkBg).toBe('rgb(15, 17, 21)');

	await page.emulateMedia({ forcedColors: 'active' });
	await page.goto('/gallery');
	const token = await page.evaluate(() =>
		getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()
	);
	expect(token).toBe('Highlight');
});

test('reduced motion turns off transitions', async ({ page }) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto('/gallery?theme=light');
	const d = await page
		.getByRole('button', { name: 'Create the files' })
		.evaluate((el) => getComputedStyle(el).transitionDuration);
	expect(d.split(',').every((s) => Number.parseFloat(s) === 0)).toBe(true);
});

test('targets are at least 32 px, main actions at least 38 px', async ({ page }) => {
	await page.goto('/gallery?theme=light');
	const main = await page.getByRole('button', { name: 'Create the files' }).boundingBox();
	expect(main?.height).toBeGreaterThanOrEqual(38);
	const sizes = await page.evaluate(() =>
		Array.from(
			document.querySelectorAll(
				'main button, main [role="switch"], header button, main select, main input'
			)
		)
			.filter((el) => (el as HTMLElement).offsetParent !== null && !el.closest('.open'))
			.map((el) => {
				// A text field's target is its whole box, not the bare input inside it.
				const r = (el.closest('.box') ?? el).getBoundingClientRect();
				return {
					name: el.getAttribute('aria-label') ?? el.textContent?.trim() ?? el.tagName,
					h: r.height,
					w: r.width
				};
			})
	);
	const small = sizes.filter((s) => s.h < 32 || s.w < 32);
	expect(small).toEqual([]);
});

test('keyboard: Ctrl K opens the palette, Enter runs a command, focus comes back', async ({
	page
}) => {
	await page.goto('/gallery?theme=light');
	const opener = page.getByRole('button', { name: 'Open the command palette (Ctrl K)' });
	await opener.focus();
	await page.keyboard.press('Control+k');
	await page.keyboard.type('shortcuts');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('dialog')).toHaveCount(0);
	await expect(opener).toBeFocused();
	await expect(page.getByRole('region', { name: 'Messages' })).toContainText('Ran “help”.');
});
