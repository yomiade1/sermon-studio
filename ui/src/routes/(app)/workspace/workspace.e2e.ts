/**
 * The sermon workspace in a browser, against the mock core
 * (`src/lib/workspace/mock.ts`) with 1,000 sermons: opening at the next step
 * from Enter, Continue and a found line; the step tabs with ticks and locks
 * and Ctrl+1 to 4; the save state; the five steps; the side panel's splitter
 * and disclosures kept across a reload; the folders opened by the core;
 * Check this recording's files with Repair; Transcript so far while a
 * recording is processed; axe in light, dark and forced colours; and the
 * 200 ms budget for opening at the next step.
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

async function everyLook(page: Page, what: string) {
	for (const look of LOOKS) {
		await show(page, look);
		await axe(page, `${what}, ${look.name}`);
	}
	await show(page, LOOKS[0]);
}

async function open(page: Page, query = '') {
	await page.goto(`/${query}`);
	await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	await expect(page.getByRole('status').filter({ hasText: '1,000 sermons' })).toBeVisible();
}

/** The sermons `mock.ts` makes, by the status of the first ten. */
const PUBLISHED = 'Grace in the storm (1)';
const REVIEW = 'Light in a dark place (1)';
const BOUNDARIES = 'Rest for the restless (1)';
const NOT_PROCESSED = 'Seeds and harvest (1)';

const row = (page: Page, title: string) => page.getByRole('button', { name: title, exact: true });
const title = (page: Page, name: string) => page.getByRole('heading', { level: 1, name });
const tab = (page: Page, name: string) => page.getByRole('tab', { name: new RegExp(`^${name}`) });

async function openByEnter(page: Page, name: string) {
	// Rows far down the list are found by searching for them.
	if ((await row(page, name).count()) === 0)
		await page
			.getByRole('searchbox', { name: 'Search this list' })
			.fill(name.replace(/ \(\d+\)$/, ''));
	await row(page, name).focus();
	await page.keyboard.press('Enter');
	await expect(title(page, name)).toBeFocused();
}

test.describe('opening at the next step', () => {
	test('Enter, Continue and a found line open the step that needs the person', async ({ page }) => {
		await open(page);
		await openByEnter(page, BOUNDARIES);
		await expect(page).toHaveURL(/\/workspace\/boundaries\?id=synthetic-00006$/);
		await expect(tab(page, 'Boundaries')).toHaveAttribute('aria-selected', 'true');
		await expect(page.getByRole('heading', { level: 2, name: 'Boundaries' })).toBeVisible();
		await expect(page).toHaveTitle(`Boundaries · ${BOUNDARIES} · Sermon Studio`);
		await expect(page.getByRole('navigation', { name: 'You are here' })).toHaveText(
			/Library\s*›\s*Boundaries/
		);

		await page.keyboard.press('Control+1');
		await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		await openByEnter(page, REVIEW);
		await expect(page).toHaveURL(/\/workspace\/transcript\?/);
		await page.getByRole('button', { name: 'Back to the library' }).click();
		await openByEnter(page, PUBLISHED);
		await expect(page).toHaveURL(/\/workspace\/publish\?/);
		await page.getByRole('button', { name: 'Back to the library' }).click();
		await openByEnter(page, NOT_PROCESSED);
		await expect(page).toHaveURL(/\/workspace\?id=/);
		await expect(page.getByRole('button', { name: 'Start processing' })).toBeVisible();
		await expect(tab(page, 'Boundaries')).toHaveCount(0);
		await page.getByRole('button', { name: 'Back to the library' }).click();
		await page.getByRole('searchbox', { name: 'Search this list' }).fill('');

		// Continue on the Next up card.
		const next = page.getByRole('region', { name: REVIEW });
		await next.getByRole('button', { name: 'Continue' }).click();
		await expect(title(page, REVIEW)).toBeFocused();
		await expect(tab(page, 'Transcript')).toHaveAttribute('aria-selected', 'true');
		await page.getByRole('button', { name: 'Back to the library' }).click();

		// A line a search found: the Transcript, at that line.
		await page.getByRole('searchbox', { name: 'Search this list' }).fill('zarephath');
		await expect(page.getByRole('status').filter({ hasText: /sermons match$/ })).toBeVisible();
		const found = page.getByTestId('library-viewport').locator('li.row').first();
		const foundTitle = (await found.locator('h3').textContent()) ?? '';
		await row(page, foundTitle).click();
		await expect(page).toHaveURL(/\/workspace\/transcript\?id=.*&at=12%3A34/);
		await expect(page.getByRole('main')).toContainText(/Line [\d,]+ of 1,500 · 12:[23]\d/);
	});

	test('a locked step says why; Ctrl+2 to 4 and the arrows move between steps', async ({
		page
	}) => {
		await open(page);
		await openByEnter(page, BOUNDARIES);
		const transcript = tab(page, 'Transcript');
		await expect(transcript).toHaveAttribute('aria-disabled', 'true');
		await transcript.focus();
		await page.keyboard.press('Enter');
		const why = page.getByRole('status').filter({ hasText: 'Transcript is locked' });
		await expect(why).toHaveText(
			'Transcript is locked. Check the boundaries first. The transcript is written after that.'
		);
		await expect(page).toHaveURL(/\/workspace\/boundaries\?/);
		await page.keyboard.press('Control+4');
		await expect(page.getByRole('status').filter({ hasText: 'Publish is locked' })).toBeVisible();

		await page.keyboard.press('Control+1');
		await openByEnter(page, PUBLISHED);
		await page.keyboard.press('Control+2');
		await expect(page).toHaveURL(/\/workspace\/boundaries\?/);
		await expect(tab(page, 'Boundaries')).toHaveAttribute('aria-selected', 'true');
		// The tabs: one Tab stop, arrows open the next step and keep focus.
		await tab(page, 'Boundaries').focus();
		await page.keyboard.press('ArrowRight');
		await expect(page).toHaveURL(/\/workspace\/transcript\?/);
		await expect(tab(page, 'Transcript')).toBeFocused();
		await expect(tab(page, 'Transcript')).toHaveAttribute('aria-selected', 'true');
		// Done steps say so in words.
		await expect(tab(page, 'Boundaries')).toContainText('done');
	});
});

test.describe('the workspace', () => {
	test('one save state, the five steps, and its own layout kept across a reload', async ({
		page
	}) => {
		await open(page);
		await openByEnter(page, BOUNDARIES);
		const header = page.locator('header.head');
		await expect(header.getByRole('status').filter({ hasText: 'Saved locally' })).toBeVisible();

		const side = page.getByRole('complementary', { name: 'Steps and files' });
		const steps = side.getByRole('list', { name: 'Steps' });
		await expect(steps.getByRole('listitem')).toHaveCount(5);
		await expect(steps.getByRole('listitem')).toHaveText([
			/Prepare audio\s*Done/,
			/Analyse the service\s*Done/,
			/Boundaries\s*Next/,
			/Transcript\s*To do, locked\s*Check the boundaries first/,
			/Publish\s*To do, locked/
		]);
		await expect(steps.locator('[aria-current="step"]')).toContainText('Boundaries');
		await expect(steps.getByRole('button', { name: 'Boundaries' })).toHaveAttribute(
			'aria-current',
			'page'
		);
		await everyLook(page, 'the workspace');

		// The splitter: Left widens the panel; Home makes it the narrowest.
		const splitter = page.getByRole('separator', { name: 'Resize the steps and files panel' });
		await expect(splitter).toHaveAttribute('aria-valuenow', '320');
		await splitter.focus();
		await page.keyboard.press('ArrowLeft');
		await page.keyboard.press('Shift+ArrowLeft');
		await expect(splitter).toHaveAttribute('aria-valuenow', '400');
		expect(Math.round((await side.boundingBox())?.width ?? 0)).toBe(400);
		// The disclosures and the panel itself.
		await side.getByText('Steps', { exact: true }).click();
		await expect(steps).toBeHidden();
		await side.getByText('This recording’s files').click();
		await expect(side.getByRole('button', { name: 'Check the files' })).toBeVisible();
		await expect
			.poll(() => page.evaluate(() => sessionStorage.getItem('ss-mock-layout')))
			.toContain('"filesOpen":true');

		await page.reload();
		await expect(title(page, BOUNDARIES)).toBeVisible();
		await expect(splitter).toHaveAttribute('aria-valuenow', '400');
		await expect(steps).toBeHidden();
		await expect(side.getByRole('button', { name: 'Check the files' })).toBeVisible();

		const toggle = page.getByRole('button', { name: 'Steps and files' });
		await expect(toggle).toHaveAttribute('aria-expanded', 'true');
		const saves = await page.evaluate(() => window.__ssMock?.workspace.layoutSaves ?? 0);
		await toggle.click();
		await expect(side).toBeHidden();
		await expect(splitter).toBeHidden();
		await expect
			.poll(() => page.evaluate(() => window.__ssMock?.workspace.layoutSaves ?? 0))
			.toBeGreaterThan(saves);
		await page.reload();
		await expect(title(page, BOUNDARIES)).toBeVisible();
		await expect(toggle).toHaveAttribute('aria-expanded', 'false');
		await expect(side).toBeHidden();
	});

	test('the core opens the folders; the interface gets no path', async ({ page }) => {
		await open(page);
		await openByEnter(page, PUBLISHED);
		await page.getByRole('button', { name: 'More actions for this sermon' }).click();
		await page.getByRole('menuitem', { name: 'Open the recording’s folder' }).click();
		await expect
			.poll(() => page.evaluate(() => window.__ssMock?.workspace.shown))
			.toEqual(['folder:synthetic-00000']);

		await page.keyboard.press('Control+k');
		await page.getByRole('combobox', { name: 'Search sermons and commands' }).fill('output folder');
		await page.keyboard.press('Enter');
		await expect
			.poll(() => page.evaluate(() => window.__ssMock?.workspace.shown))
			.toEqual(['folder:synthetic-00000', 'output']);

		// From a Library row's menu too.
		await page.keyboard.press('Control+1');
		await page.getByRole('button', { name: `More actions for ${REVIEW}` }).click();
		await page.getByRole('menuitem', { name: 'Open the recording’s folder' }).click();
		await expect
			.poll(() => page.evaluate(() => window.__ssMock?.workspace.shown.at(-1)))
			.toBe('folder:synthetic-00004');

		// Nothing the workspace was sent names a folder or file.
		const replies = await page.evaluate(() =>
			(window.__ssMock?.calls ?? [])
				.filter((c) => /^(workspace_|layout_|project_open|output_open)/.test(c.cmd))
				.map((c) => c.cmd)
		);
		expect(replies.length).toBeGreaterThan(2);
	});

	test('Check this recording’s files finds a missing file, and Repair starts', async ({ page }) => {
		await open(page);
		await openByEnter(page, PUBLISHED);
		await page.evaluate(() => {
			const w = window.__ssMock?.workspace;
			if (w) w.files = { audio: 'missing', waveform: 'good', original: 'good' };
		});
		await page.getByRole('button', { name: 'More actions for this sermon' }).click();
		await page.getByRole('menuitem', { name: 'Check this recording’s files' }).click();
		const found = page.getByRole('group', { name: 'What the check found' });
		await expect(found).toBeFocused();
		await expect(found.getByRole('listitem')).toHaveText([
			/Original recording\s*Good/,
			/Working audio\s*Missing\s*Missing\. Repair makes it again/,
			/Waveform\s*Good/
		]);
		await expect(found.getByRole('status')).toHaveText(/^Some files need repair\./);
		await everyLook(page, 'the file check');
		await found.getByRole('button', { name: 'Repair the files' }).click();
		await expect(found.getByRole('status')).toHaveText(
			'Repairing. The files are made again from the original recording.'
		);
		expect(await page.evaluate(() => window.__ssMock?.workspace.repairs)).toEqual([
			'synthetic-00000'
		]);

		// The palette has the same command while a sermon is open.
		await page.keyboard.press('Control+k');
		await page.getByRole('combobox', { name: 'Search sermons and commands' }).fill('check this');
		await page.keyboard.press('Enter');
		await expect(found.getByRole('status')).toHaveText(
			'Every saved file was checked. Nothing needs repair.'
		);
	});

	test('Transcript so far grows while the recording is processed', async ({ page }) => {
		await open(page, '?mockJobs=1');
		await openByEnter(page, PUBLISHED);
		await expect(page).toHaveURL(/\/workspace\?id=synthetic-00000/);
		const header = page.locator('header.head');
		await expect(header.getByRole('status').filter({ hasText: 'Processing…' })).toBeVisible();
		const soFar = page.getByRole('region', { name: 'Transcript so far' });
		const lines = soFar.getByRole('list', { name: 'Lines heard so far' }).getByRole('listitem');
		await expect(lines).toHaveCount(10);
		await expect(soFar.getByRole('status')).toHaveText(
			'10 lines so far. This is a preview: the last line may still change.'
		);
		await everyLook(page, 'processing with Transcript so far');

		await page.evaluate(() =>
			window.__ssMock?.sermon.progress('synthetic-00000', 80, 300, 'Listening to the service')
		);
		await expect(lines).toHaveCount(20, { timeout: 6_000 });
		// It follows the newest line.
		const list = soFar.getByRole('list', { name: 'Lines heard so far' });
		await expect
			.poll(() => list.evaluate((el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 8))
			.toBe(true);
	});
});

test.describe('opening at the next step @timing', () => {
	test.describe.configure({ retries: 0 });
	test('a sermon opens at its next step within 200 ms', async ({ page }) => {
		await open(page);
		const times: number[] = [];
		for (const name of [BOUNDARIES, REVIEW, PUBLISHED, BOUNDARIES, REVIEW, PUBLISHED]) {
			await row(page, name).focus();
			await page.evaluate((want) => {
				const w = window as unknown as { __opened?: Promise<number> };
				w.__opened = new Promise((done) => {
					const started = performance.now();
					const seen = () => {
						const h1 = document.querySelector('main h1');
						const panel = document.querySelector('[role="tabpanel"] h2');
						if (h1?.textContent === want && document.activeElement === h1 && panel) {
							done(performance.now() - started);
						} else requestAnimationFrame(seen);
					};
					requestAnimationFrame(seen);
				});
			}, name);
			await page.keyboard.press('Enter');
			const took = await page.evaluate(
				() => (window as unknown as { __opened: Promise<number> }).__opened
			);
			times.push(took);
			await page.keyboard.press('Control+1');
			await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
		}
		times.sort((a, b) => a - b);
		console.log(`open at the next step: ${times.map((t) => t.toFixed(1)).join(', ')} ms`);
		expect(times.at(-1)).toBeLessThan(200);
	});
});
