/**
 * Activity, a sermon's page, the failure view, the details sheet and
 * Settings in a browser, against the mock core (`src/lib/activity/mock.ts`):
 * progress and minutes left, Pause and Stop, Find the recording, Try again
 * and Save a report, heard details, the settings round-trip with Save and
 * Escape, and that opening Settings hashes nothing. Axe runs on each in
 * light, dark and forced colours.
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

const LOOKS = [
	{ name: 'light', colorScheme: 'light' as const, forcedColors: 'none' as const },
	{ name: 'dark', colorScheme: 'dark' as const, forcedColors: 'none' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const }
];

/**
 * Shows the page in `look`, with no movement, so axe never measures a colour
 * part way through a change.
 */
async function show(page: Page, look: (typeof LOOKS)[number]) {
	await page.emulateMedia({
		colorScheme: look.colorScheme,
		forcedColors: look.forcedColors,
		reducedMotion: 'reduce'
	});
	await page.evaluate(
		() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
	);
}

async function open(page: Page, query = '?mockJobs=1') {
	await page.goto(`/${query}`);
	await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
}

const activityButton = (page: Page) => page.getByRole('button', { name: /^Activity/ });
const panel = (page: Page) => page.getByTestId('activity-panel');

/** The mock's sermon controls, in the page. */
function mock(page: Page) {
	return {
		progress: (id: string, percent: number, seconds: number | null, step?: string) =>
			page.evaluate(([i, p, s, t]) => window.__ssMock?.sermon.progress(i, p, s, t ?? undefined), [
				id,
				percent,
				seconds,
				step ?? null
			] as const),
		finish: (id: string) => page.evaluate((i) => window.__ssMock?.sermon.finish(i), id),
		fail: (id: string) => page.evaluate((i) => window.__ssMock?.sermon.fail(i), id),
		hashes: () => page.evaluate(() => window.__ssMock?.sermon.hashes ?? -1),
		set: (key: 'recordingPick' | 'packPick' | 'folderPick' | 'reportPick', value: string | null) =>
			page.evaluate(
				([k, v]) => {
					const control = window.__ssMock?.sermon;
					if (control) control[k] = v;
				},
				[key, value] as const
			)
	};
}

test.describe('activity', () => {
	test('the popover shows progress and minutes left, with Pause, Carry on and Stop', async ({
		page
	}) => {
		await open(page);
		const button = activityButton(page);
		await expect(button).toHaveAccessibleName('Activity: 2 recordings being processed');
		await button.click();
		await expect(button).toHaveAttribute('aria-expanded', 'true');
		const p = panel(page);
		const first = p.getByRole('listitem').filter({ hasText: 'Grace in the storm (1)' });
		const bar = first.getByRole('progressbar', { name: 'Listening to the service' });
		await expect(bar).toHaveAttribute('aria-valuetext', '42%, about 12 minutes left');
		await expect(
			p.getByRole('listitem').filter({ hasText: 'Hope for the weary (1)' })
		).toContainText('Waiting for its turn');
		for (const look of LOOKS) {
			await show(page, look);
			await axe(page, `activity, ${look.name}`);
		}
		await show(page, LOOKS[0]);

		// Progress comes in as the core sends it.
		await mock(page).progress('synthetic-00000', 64, 300);
		await expect(bar).toHaveAttribute('aria-valuetext', '64%, about 5 minutes left');

		await first.getByRole('button', { name: 'Pause' }).click();
		await expect(first).toContainText('Paused. Finished work is kept.');
		await first.getByRole('button', { name: 'Carry on' }).click();
		await expect(first.getByRole('button', { name: 'Pause' })).toBeVisible();
		await first.getByRole('button', { name: 'Stop' }).click();
		await expect(first).toBeHidden();
		await expect(button).toHaveAccessibleName('Activity: 1 recording being processed');

		// Keyboard: Escape closes and gives focus back.
		await p.getByRole('button', { name: 'Show it' }).first().focus();
		await page.keyboard.press('Escape');
		await expect(button).toHaveAttribute('aria-expanded', 'false');
		await expect(button).toBeFocused();
		await page.keyboard.press('Enter');
		await expect(p).toBeVisible();

		// Finishing is said in the live region, and the popover empties.
		await mock(page).finish('synthetic-00001');
		await expect(p).toContainText('Nothing is being processed.');
		await expect(page.getByRole('status').filter({ hasText: 'is ready' })).toHaveText(
			'“Hope for the weary (1)” is ready: Boundaries to check.'
		);
	});
});

test.describe('a sermon being processed', () => {
	test('its page shows the steps and progress, and Pause and Stop work there', async ({ page }) => {
		await open(page);
		await activityButton(page).click();
		await panel(page)
			.getByRole('listitem')
			.filter({ hasText: 'Grace in the storm (1)' })
			.getByRole('button', { name: 'Show it' })
			.click();
		await expect(
			page.getByRole('heading', { level: 1, name: 'Grace in the storm (1)' })
		).toBeFocused();
		await expect(page.getByRole('main', { name: 'Sermon' })).toBeVisible();
		const steps = page.getByRole('list').filter({ hasText: 'Preparing the audio' });
		await expect(steps.locator('[aria-current="step"]')).toContainText('Listening to the service');
		await expect(page.getByRole('progressbar')).toHaveAttribute(
			'aria-valuetext',
			'42%, about 12 minutes left'
		);
		for (const look of LOOKS) {
			await show(page, look);
			await axe(page, `processing view, ${look.name}`);
		}
		await show(page, LOOKS[0]);

		await mock(page).progress('synthetic-00000', 10, 30, 'Finding the sermon');
		await expect(steps.locator('[aria-current="step"]')).toContainText('Finding the sermon');
		await expect(page.getByRole('progressbar')).toHaveAttribute(
			'aria-valuetext',
			'10%, less than a minute left'
		);
		const main = page.getByRole('main');
		await main.getByRole('button', { name: 'Pause' }).click();
		await expect(main.getByRole('button', { name: 'Carry on' })).toBeVisible();
		await main.getByRole('button', { name: 'Stop' }).click();
		await expect(main.getByRole('heading', { name: 'Processing stopped part way' })).toBeVisible();
		await main.getByRole('button', { name: 'Carry on' }).click();
		await expect(main.getByRole('heading', { name: 'Working on this recording' })).toBeVisible();

		await mock(page).finish('synthetic-00000');
		// Finished: the workspace moves on to the next step.
		await expect(main.getByRole('tab', { name: /Boundaries/ })).toHaveAttribute(
			'aria-selected',
			'true'
		);
		await expect(main.getByRole('heading', { level: 2, name: 'Boundaries' })).toBeVisible();
		await page.getByRole('button', { name: 'Back to the library' }).click();
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	});
});

test.describe('a sermon that could not be processed', () => {
	test('Find the recording takes only the same one; Try again and Save a report work', async ({
		page
	}) => {
		await open(page, '');
		// The ninth sermon "Needs retry" (`mock.ts` STAGES).
		await page.getByRole('button', { name: 'Faith that waits (1)', exact: true }).click();
		const main = page.getByRole('main');
		await expect(main).toContainText('We could not find the recording');
		await expect(main).toContainText('Sunday service.mp4');
		for (const look of LOOKS) {
			await show(page, look);
			await axe(page, `failure view, ${look.name}`);
		}
		await show(page, LOOKS[0]);
		// The one main action.
		await expect(main.locator('.btn.primary')).toHaveCount(1);

		const m = mock(page);
		await m.set('recordingPick', 'other.mp4');
		await main.getByRole('button', { name: 'Find the recording' }).click();
		await expect(main.getByRole('alert')).toContainText('That is a different recording.');

		await main.getByRole('button', { name: 'Save a report for support' }).click();
		await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
			'It has no titles, names or transcript words in it.'
		);
		expect(await page.evaluate(() => window.__ssMock?.sermon.reports)).toEqual([
			'sermon-studio-report.json'
		]);

		await m.set('recordingPick', '2026-09-27 Sunday service.mp4');
		await main.getByRole('button', { name: 'Find the recording' }).click();
		await expect(main.getByRole('heading', { name: 'Working on this recording' })).toBeVisible();

		await m.fail('synthetic-00008');
		await expect(main).toContainText('We could not find the recording');
		await main.getByRole('button', { name: 'Try again' }).click();
		await expect(main.getByRole('heading', { name: 'Working on this recording' })).toBeVisible();
	});
});

test.describe('recording details', () => {
	test('details heard in the recording are used only when chosen and saved', async ({ page }) => {
		await open(page, '');
		await page.getByRole('button', { name: 'Grace in the storm (1)', exact: true }).click();
		await page.getByRole('button', { name: 'Details' }).click();
		const sheet = page.getByRole('dialog', { name: 'Recording details' });
		await expect(sheet.getByRole('textbox', { name: 'Title' })).toHaveValue(
			'Grace in the storm (1)'
		);
		for (const look of LOOKS) {
			await show(page, look);
			await axe(page, `details sheet, ${look.name}`);
		}
		await show(page, LOOKS[0]);

		const heard = sheet.getByRole('listitem').filter({ hasText: 'Bible passage: John 6:35' });
		await expect(heard).toContainText('Said at 12:40');
		await heard.getByRole('button', { name: 'Use this detail' }).click();
		await expect(sheet.getByRole('textbox', { name: 'Bible passage' })).toHaveValue('John 6:35');
		// Keyboard only from here.
		await sheet.getByRole('textbox', { name: 'Sermon series' }).focus();
		await page.keyboard.type('Bread of life');
		await sheet.getByRole('button', { name: 'Save' }).focus();
		await page.keyboard.press('Enter');
		await expect(sheet).toBeHidden();
		const saved = await page.evaluate(() => window.__ssMock?.sermon.saved ?? []);
		expect(saved).toHaveLength(1);
		expect(saved[0].used).toEqual([1]);
		expect(saved[0].details).toMatchObject({ passage: 'John 6:35', series: 'Bread of life' });

		// Escape leaves the details as they were saved.
		await page.getByRole('button', { name: 'Details' }).click();
		await sheet.getByRole('textbox', { name: 'Topics' }).fill('grace');
		await page.keyboard.press('Escape');
		await expect(sheet).toBeHidden();
		expect(await page.evaluate(() => window.__ssMock?.sermon.saved.length)).toBe(1);
	});
});

test.describe('settings', () => {
	test('opening hashes nothing; every setting round-trips on Save; Escape cancels', async ({
		page
	}) => {
		await open(page, '');
		const m = mock(page);
		await page.getByRole('button', { name: 'Settings' }).first().click();
		const sheet = page.getByRole('dialog', { name: 'Settings' });
		await expect(sheet.getByText('The speech model is not installed yet.')).toBeVisible();
		await page.keyboard.press('Escape');
		await page.getByRole('button', { name: 'Settings' }).first().click();
		await expect(sheet.getByText('The speech model is not installed yet.')).toBeVisible();
		expect(await m.hashes(), 'opening Settings hashed files').toBe(0);

		for (const look of LOOKS) {
			await show(page, look);
			await axe(page, `settings, ${look.name}`);
		}
		await show(page, LOOKS[0]);

		// Recognition: speed, then the advanced choices behind the disclosure.
		await sheet.getByRole('radio', { name: 'Most accurate' }).click();
		await sheet.getByText('More recognition choices').click();
		await sheet.getByRole('combobox', { name: 'Where recognition runs' }).selectOption('processor');
		await sheet.getByRole('combobox', { name: 'Processor threads' }).selectOption('2');
		await axe(page, 'settings, advanced choices open');
		// Files: the core opens the folder picker.
		await sheet.getByRole('button', { name: /^Change/ }).click();
		await expect(sheet.getByText('D:\\Church\\Sermons')).toBeVisible();
		// Nothing is saved yet.
		const sets = () =>
			page.evaluate(
				() => window.__ssMock?.calls.filter((c) => c.cmd === 'settings_set').length ?? 0
			);
		expect(await sets()).toBe(0);
		await sheet.getByRole('button', { name: 'Save' }).click();
		await expect(sheet).toBeHidden();
		expect(await sets()).toBe(1);

		await page.reload();
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		await page.getByRole('button', { name: 'Settings' }).first().click();
		await expect(sheet.getByRole('radio', { name: 'Most accurate' })).toHaveAttribute(
			'aria-checked',
			'true'
		);
		await sheet.getByText('More recognition choices').click();
		await expect(sheet.getByRole('combobox', { name: 'Where recognition runs' })).toHaveValue(
			'processor'
		);
		await expect(sheet.getByRole('combobox', { name: 'Processor threads' })).toHaveValue('2');
		await expect(sheet.getByText('D:\\Church\\Sermons')).toBeVisible();

		// Escape cancels.
		await sheet.getByRole('radio', { name: 'Faster' }).click();
		await page.keyboard.press('Escape');
		await expect(sheet).toBeHidden();
		await page.getByRole('button', { name: 'Settings' }).first().click();
		await expect(sheet.getByRole('radio', { name: 'Most accurate' })).toHaveAttribute(
			'aria-checked',
			'true'
		);

		// Check the files hashes, on request only.
		await sheet.getByRole('button', { name: 'Check the files' }).click();
		await expect(
			sheet.getByText('The audio and video tool is installed, and its files are unchanged.')
		).toBeVisible();
		expect(await m.hashes()).toBe(2);

		// A model pack is refused until the publisher key exists.
		await m.set('packPick', 'speech.ssmodel');
		await sheet.getByRole('button', { name: 'Import a model pack…' }).click();
		await expect(
			sheet.getByText('The model pack is not signed by Sermon Studio, so it cannot be trusted.')
		).toBeVisible();
	});
});
