/**
 * Deleting a saved version in Earlier versions, against the mock core
 * (`src/lib/transcript/mock.ts`): by keyboard, with Undo in the toast; the
 * transcript never changes; a version 1.1.1 kept is only hidden and comes
 * back the same way; axe in light, dark and forced colours.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

/** "Light in a dark place (1)": its transcript is ready to review. */
const REVIEW = 'synthetic-00004';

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
		const result = await new AxeBuilder({ page }).analyze();
		const problems = result.violations.map(
			(v) =>
				`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
		);
		expect(problems, `${what}, ${look.name}\n${problems.join('\n')}`).toEqual([]);
	}
	await page.emulateMedia({ colorScheme: 'light', forcedColors: 'none' });
}

async function openVersions(page: Page) {
	await page.goto(`/workspace/transcript?id=${REVIEW}`);
	await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
	await page.getByRole('button', { name: 'Earlier versions' }).click();
	const panel = page.getByRole('region', { name: 'Earlier versions' });
	await expect(panel.getByText('Checked once')).toBeVisible();
	return panel;
}

const savedLines = (page: Page) => page.evaluate(() => window.__ssMock?.transcript.lines() ?? []);
const messages = (page: Page) => page.getByRole('region', { name: 'Messages' });

test('a saved version is deleted by keyboard and Undo brings it back; the text never changes', async ({
	page
}) => {
	const panel = await openVersions(page);
	await panel.getByRole('textbox', { name: 'Name this version' }).fill('Before the big change');
	await panel.getByRole('button', { name: 'Save this version' }).click();
	await expect(panel.getByText('Before the big change')).toBeVisible();
	const before = await savedLines(page);

	await panel.getByRole('button', { name: 'Delete “Before the big change”' }).focus();
	await page.keyboard.press('Enter');
	await expect(panel.getByText('Before the big change')).toHaveCount(0);
	await expect(panel.getByRole('heading', { name: 'Earlier versions' })).toBeFocused();
	await expect(
		messages(page).getByText(
			'Deleted the version “Before the big change”. The transcript has not changed.'
		)
	).toBeVisible();
	expect(await savedLines(page)).toEqual(before);
	await everyLook(page, 'a version deleted');

	await messages(page).getByRole('button', { name: 'Undo' }).click();
	await expect(panel.getByText('Before the big change')).toBeVisible();
	await panel.getByRole('button', { name: 'Compare “Before the big change” with now' }).click();
	await expect(
		page
			.getByRole('region', { name: 'What changed since “Before the big change”' })
			.getByText('No differences. The transcript reads the same.')
	).toBeVisible();
	expect(await savedLines(page)).toEqual(before);
});

test('deleting a version 1.1.1 kept only hides it, and Undo shows it again', async ({ page }) => {
	const panel = await openVersions(page);
	await expect(panel.getByText(/only hides it here\. Its files are not changed\./)).toBeVisible();
	await panel.getByRole('button', { name: 'Delete “Checked once”' }).click();
	await expect(panel.getByText('Checked once')).toHaveCount(0);
	await expect(
		messages(page).getByText(
			'Deleted “Checked once” from this list. Version 1.1.1’s files are not changed.'
		)
	).toBeVisible();
	await messages(page).getByRole('button', { name: 'Undo' }).click();
	await expect(panel.getByText('Checked once')).toBeVisible();
	await expect(
		panel.getByRole('button', { name: 'Compare “Checked once” with now' })
	).toBeVisible();
});
