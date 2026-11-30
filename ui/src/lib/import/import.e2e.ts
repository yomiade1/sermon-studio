/**
 * Import in a browser, against the mock core (`src/lib/shell/mock.ts`):
 * every way in (the sidebar button, the Library button, Ctrl+O, the command
 * palette, dropping recordings, several files, a folder) ends with a
 * titled, dated row; unsupported and damaged files get a plain message;
 * the sheet is worked from the keyboard, keeps focus inside, gives it back,
 * and has no axe problems.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

type Pick = string[] | { folder: string; files: string[] } | null;

async function open(page: Page, pick: Pick = ['2026-11-29 Sunday service.mp4']) {
	await page.goto('/?mockCount=30');
	await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	await expect(page.locator('p.summary')).toHaveText('30 sermons');
	await page.evaluate((p) => {
		window.__ssMock!.pick = p;
	}, pick);
}

const sheet = (page: Page) => page.getByRole('dialog');

/** The row for `title` in the Library list: its button and its words. */
function row(page: Page, title: string) {
	return page.getByTestId('library-viewport').locator('li.row', {
		has: page.getByRole('button', { name: title, exact: true })
	});
}

async function expectRow(page: Page, title: string, date: string) {
	const found = row(page, title);
	await expect(found).toBeVisible();
	await expect(found).toContainText(date);
	await expect(found).toContainText('Not processed yet');
}

test('the sidebar button: choose a file, check the guesses, start processing', async ({ page }) => {
	await open(page);
	const button = page
		.getByRole('navigation', { name: 'Library' })
		.getByRole('button', { name: 'Import a service' });
	await button.click();
	const dialog = sheet(page);
	await expect(dialog).toHaveAccessibleName('Import a service');
	await expect(dialog.getByRole('button', { name: 'Choose files…' })).toBeFocused();
	await axe(page, 'empty import sheet');

	await dialog.getByRole('button', { name: 'Choose files…' }).click();
	const title = dialog.getByRole('textbox', { name: 'Sermon title' });
	await expect(title).toHaveValue('2026-11-29 Sunday service');
	await expect(title).toBeFocused();
	await expect(dialog.getByLabel('Date of the service')).toHaveValue('2026-11-29');
	await expect(dialog.getByRole('textbox', { name: 'Preacher' })).toHaveValue('Preacher One');
	await expect(dialog.getByRole('textbox', { name: 'Church' })).toHaveValue('Example Church');
	await expect(dialog).toContainText('1.8 GB · 1 hr 28 min · video with stereo sound');
	await expect(dialog.getByRole('button', { name: 'Start processing' })).toBeEnabled();
	// Blue is the one action to press.
	await expect(dialog.locator('.btn.primary')).toHaveCount(1);
	await axe(page, 'one recording');

	await dialog.getByText('Recognition options').click();
	// English is the only language in the first release, so there is no choice to show.
	await expect(dialog.getByRole('combobox', { name: 'Language' })).toHaveCount(0);
	await dialog.getByRole('combobox', { name: /Speed or accuracy/ }).selectOption('faster');
	await axe(page, 'recognition options');
	await title.fill('Grace in the storm');
	await dialog.getByRole('button', { name: 'Start processing' }).click();

	await expect(dialog).toBeHidden();
	await expect(button).toBeFocused();
	await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
		'Added. It will be processed next.'
	);
	await expectRow(page, 'Grace in the storm', '29 November 2026');
	const queued = await page.evaluate(() => window.__ssMock!.queued);
	expect(queued).toEqual([{ project: 'new-1', language: 'en', speed: 'faster' }]);
});

test('Ctrl+O, then Add without processing', async ({ page }) => {
	await open(page, ['Evening_service.wav']);
	await page.keyboard.press('Control+o');
	const dialog = sheet(page);
	await expect(dialog).toBeVisible();
	await page.keyboard.press('Enter');
	await expect(dialog.getByRole('textbox', { name: 'Sermon title' })).toHaveValue(
		'Evening service'
	);
	// No date in the name: the day the file was last changed.
	await expect(dialog.getByLabel('Date of the service')).toHaveValue('2026-11-22');
	await expect(dialog).toContainText('the day the file was last changed');
	await dialog.getByRole('button', { name: 'Add without processing' }).click();
	await expect(dialog).toBeHidden();
	await expectRow(page, 'Evening service', '22 November 2026');
	expect(await page.evaluate(() => window.__ssMock!.queued)).toEqual([]);
});

test('the Library button and the command palette open the same sheet', async ({ page }) => {
	await open(page);
	await page.getByRole('main').getByRole('button', { name: 'Import', exact: true }).click();
	await expect(sheet(page)).toHaveAccessibleName('Import a service');
	await page.keyboard.press('Escape');
	await expect(sheet(page)).toBeHidden();
	await expect(
		page.getByRole('main').getByRole('button', { name: 'Import', exact: true })
	).toBeFocused();

	await page.keyboard.press('Control+k');
	await page.getByRole('combobox', { name: 'Search sermons and commands' }).fill('import');
	await page.keyboard.press('Enter');
	const dialog = sheet(page);
	await expect(dialog).toHaveAccessibleName('Import a service');
	await dialog.getByRole('button', { name: 'Choose files…' }).click();
	await dialog.getByRole('button', { name: 'Start processing' }).click();
	await expectRow(page, '2026-11-29 Sunday service', '29 November 2026');
});

test('dropping recordings opens the sheet with them', async ({ page }) => {
	await open(page);
	await page.evaluate(() => window.__ssMock!.dragging(true));
	await expect(page.getByText('Drop the recordings to import them')).toBeVisible();
	await page.evaluate(() => window.__ssMock!.dragging(false));
	await expect(page.getByText('Drop the recordings to import them')).toBeHidden();

	await page.evaluate(() => window.__ssMock!.drop(['Service_20261025_final.mp4']));
	const dialog = sheet(page);
	const title = dialog.getByRole('textbox', { name: 'Sermon title' });
	await expect(title).toHaveValue('Service 20261025 final');
	await expect(title).toBeFocused();
	await expect(dialog.getByLabel('Date of the service')).toHaveValue('2026-10-25');
	await expect(dialog.getByRole('button', { name: 'Start processing' })).toBeEnabled();
	await dialog.getByRole('button', { name: 'Start processing' }).click();
	await expectRow(page, 'Service 20261025 final', '25 October 2026');
});

test('several files: each gets a title and date, and one can be left out', async ({ page }) => {
	await open(page, [
		'2026-11-01 Morning.mp4',
		'2026-11-08 Morning.mp3',
		'2026-11-15 Morning.flac',
		'copy of Grace.mp4'
	]);
	await page.keyboard.press('Control+o');
	const dialog = sheet(page);
	await dialog.getByRole('button', { name: 'Choose files…' }).click();
	await expect(dialog).toHaveAccessibleName('Import recordings');
	await expect(dialog.getByRole('status')).toHaveText('3 recordings ready to add.');
	await expect(dialog).toContainText('This recording is already in your library');
	await expect(dialog.getByRole('textbox', { name: 'Sermon title' })).toHaveCount(3);
	await axe(page, 'several recordings');
	await dialog.getByRole('button', { name: 'Leave out 2026-11-08 Morning.mp3' }).click();
	await expect(dialog.getByRole('status')).toHaveText('2 recordings ready to add.');
	await dialog.getByRole('button', { name: 'Start processing' }).click();
	await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
		'2 sermons added. They will be processed one at a time.'
	);
	await expectRow(page, '2026-11-01 Morning', '1 November 2026');
	await expectRow(page, '2026-11-15 Morning', '15 November 2026');
	await expect(row(page, '2026-11-08 Morning')).toHaveCount(0);
});

test('a folder: its recordings, with other files left out', async ({ page }) => {
	await open(page, {
		folder: 'Sunday services',
		files: ['2026-11-22 Morning.mp4', 'notes.txt', '2026-11-29 Morning.mp4']
	});
	await page.keyboard.press('Control+o');
	const dialog = sheet(page);
	await dialog.getByRole('button', { name: 'Choose a folder…' }).click();
	await expect(dialog.getByRole('status')).toHaveText(
		'Found 2 recordings in “Sunday services”. 2 recordings ready to add. 1 other file was left out.'
	);
	await dialog.getByRole('button', { name: 'Add without processing' }).click();
	await expectRow(page, '2026-11-22 Morning', '22 November 2026');
	await expectRow(page, '2026-11-29 Morning', '29 November 2026');
});

test('unsupported and damaged files get a plain message', async ({ page }) => {
	await open(page, ['notes.txt', 'damaged service.mp4', 'silent.wav', 'good.mp3']);
	await page.keyboard.press('Control+o');
	const dialog = sheet(page);
	await dialog.getByRole('button', { name: 'Choose files…' }).click();
	const items = dialog.getByRole('list', { name: 'Recordings' }).getByRole('listitem');
	await expect(items.nth(0)).toContainText(
		'Sermon Studio cannot read this kind of file. Use an MP4, MOV, MKV, MP3, M4A, WAV or FLAC file.'
	);
	await expect(items.nth(1)).toContainText(
		'Sermon Studio could not read this recording. It may be damaged.'
	);
	await expect(items.nth(2)).toContainText('This recording has no sound in it.');
	await expect(items.nth(3).getByRole('textbox', { name: 'Sermon title' })).toHaveValue('good');
	await axe(page, 'files that cannot be added');

	// Only damaged files: nothing can be added.
	await page.keyboard.press('Escape');
	await page.evaluate(() => window.__ssMock!.drop(['damaged.mp4']));
	await expect(sheet(page).getByRole('status')).toHaveText('None of these can be added.');
	await expect(sheet(page).getByRole('button', { name: 'Start processing' })).toBeDisabled();
	const cancelled = await page.evaluate(() => window.__ssMock!.cancelled.length);
	expect(cancelled).toBe(1);
});

test('the sheet keeps focus inside and gives it back', async ({ page }) => {
	await open(page);
	const opener = page.getByRole('main').getByRole('button', { name: 'Import', exact: true });
	await opener.focus();
	await page.keyboard.press('Enter');
	const dialog = sheet(page);
	await page.keyboard.press('Enter');
	await expect(dialog.getByRole('textbox', { name: 'Sermon title' })).toBeFocused();
	for (let i = 0; i < 20; i++) {
		await page.keyboard.press('Tab');
		const inside = await dialog.evaluate((d) => d.contains(document.activeElement));
		expect(inside, `Tab ${i + 1} left the sheet`).toBe(true);
	}
	for (let i = 0; i < 5; i++) {
		await page.keyboard.press('Shift+Tab');
		expect(await dialog.evaluate((d) => d.contains(document.activeElement))).toBe(true);
	}
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(opener).toBeFocused();
	await expect(page.locator('p.summary')).toHaveText('30 sermons');
});

test('no axe problems in dark mode with a problem and a field error', async ({ page }) => {
	await page.emulateMedia({ colorScheme: 'dark' });
	await open(page, ['notes.txt', '2026-11-29 Morning.mp4']);
	await page.keyboard.press('Control+o');
	const dialog = sheet(page);
	await dialog.getByRole('button', { name: 'Choose files…' }).click();
	// Both files have a title box until the check says notes.txt is not a
	// recording; wait for that, or the box to fill is ambiguous.
	await expect(dialog).toContainText('cannot read this kind of file');
	const title = dialog.getByRole('textbox', { name: 'Sermon title' });
	await title.fill('');
	await dialog.getByRole('button', { name: 'Start processing' }).click();
	await expect(title).toBeFocused();
	await expect(dialog).toContainText('Enter the sermon title');
	await axe(page, 'dark, with problems');
});
