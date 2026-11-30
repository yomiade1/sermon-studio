/**
 * The Library page in a browser, against the mock core (`src/lib/shell/mock.ts`)
 * with 1,000 sermons: every row state, Next up, the order, transcript search
 * with a found line, the row menu, removing with Undo, Recently removed,
 * selecting several rows, and axe on each of them. The @timing test measures
 * each search keystroke from the read to the list on screen.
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

const viewport = (page: Page) => page.getByTestId('library-viewport');
const rows = (page: Page) => viewport(page).locator('li.row');
const rowButton = (page: Page, title: string) =>
	viewport(page).getByRole('button', { name: title, exact: true });
const summary = (page: Page) => page.locator('p.summary');
const search = (page: Page) => page.getByRole('searchbox', { name: 'Search this list' });
const sidebarCount = (page: Page, name: string) =>
	page.getByRole('navigation', { name: 'Library' }).getByRole('button', { name: new RegExp(name) });

async function open(page: Page, query = '') {
	await page.goto(`/${query}`);
	await expect(page.getByRole('heading', { level: 1, name: 'All sermons' })).toBeVisible();
	await expect(summary(page)).toHaveText('1,000 sermons');
}

/** The row states in the parity checklist (Recordings). */
const STATES = [
	'Not processed yet',
	'Preparing the audio · 12%',
	'Listening to the service · 42%',
	'Finding the sermon · 85%',
	'Saving the sermon audio · 30%',
	'Writing the transcript · 64%',
	'Creating files · 90%',
	'Boundaries to check',
	'Transcript to review',
	'Published',
	'Needs retry',
	'Paused',
	'Stopped',
	'Ready to carry on'
];

test('every row state is shown, and said with the title', async ({ page }) => {
	await page.setViewportSize({ width: 1280, height: 1800 });
	await open(page, '?mockStates=1');
	const titles = await rows(page).locator('h3 button').allTextContents();
	for (const [i, state] of STATES.entries()) {
		const button = rowButton(page, titles[i]);
		await expect(button).toHaveAccessibleDescription(new RegExp(`${escape(state)}$`));
		await expect(rows(page).nth(i).locator('.status')).toHaveText(state);
	}
	await axe(page, 'every row state');
});

function escape(text: string): string {
	return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

test.describe('next up', () => {
	test('offers the sermon to carry on with, and goes when it does not fit', async ({ page }) => {
		await open(page);
		const next = page.getByRole('region', { name: 'Light in a dark place (1)' });
		await expect(next.getByText('Next up')).toBeVisible();
		await expect(next).toContainText('The transcript is ready.');
		// The one main action on the page.
		await expect(page.locator('main .btn.primary')).toHaveCount(1);
		await next.getByRole('button', { name: 'Continue' }).click();
		await expect(
			page.getByRole('heading', { level: 1, name: 'Light in a dark place (1)' })
		).toBeFocused();
		await page.getByRole('button', { name: 'Back to the library' }).click();
		await page.getByRole('button', { name: /^Published/ }).click();
		await expect(next).toBeHidden();
		await page.getByRole('button', { name: /^All sermons/ }).click();
		await expect(next).toBeVisible();
		await search(page).fill('grace');
		await expect(next).toBeHidden();
	});
});

test.describe('order', () => {
	test('each order reads the list again; only date orders have month headings', async ({
		page
	}) => {
		await open(page);
		const order = page.getByRole('combobox', { name: 'Order' });
		await expect(order).toHaveValue('newest');
		await expect(page.getByRole('heading', { level: 2, name: 'November 2026' })).toBeVisible();

		await order.selectOption({ label: 'Title, A to Z' });
		await expect(rows(page).first().locator('h3')).toHaveText('A house built on rock (1)');
		await expect(viewport(page).locator('li.month')).toHaveCount(0);

		await order.selectOption({ label: 'Oldest first' });
		await expect(rows(page).first().locator('h3')).toHaveText('Bread for the journey (84)');
		await expect(viewport(page).locator('li.month').first()).toBeVisible();

		await order.selectOption({ label: 'Newest first' });
		await expect(rows(page).first().locator('h3')).toHaveText('Grace in the storm (1)');
	});
});

test.describe('search', () => {
	test('finds words said in the transcript and opens at that line', async ({ page }) => {
		await open(page);
		await search(page).fill('zareph');
		await expect(summary(page)).toHaveText('40 sermons match');
		const first = rows(page).first();
		await expect(first.locator('.line')).toContainText('12:34');
		await expect(first.locator('mark')).toHaveText('Zarephath');
		const title = (await first.locator('h3').textContent()) ?? '';
		const button = rowButton(page, title);
		await expect(button).toHaveAccessibleDescription(
			/Found in the transcript at 12 minutes 34 seconds: She gave all she had at Zarephath/
		);
		await axe(page, 'transcript search');

		await first.getByRole('button', { name: `More actions for ${title}` }).click();
		await expect(page.getByRole('menuitem', { name: 'Open at 12:34' })).toBeVisible();
		await page.keyboard.press('Escape');
		await button.click();
		await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible();
		// The workspace opens it in the Transcript, at that line.
		await expect(page.getByRole('tab', { name: /^Transcript/ })).toHaveAttribute(
			'aria-selected',
			'true'
		);
		// The caret is on the line said at that time (the editor's status line).
		await expect(page.getByText(/^Line [\d,]+ of 1,500 · 12:[23]\d$/)).toBeVisible();
	});

	test('says when the words are in nearly every transcript', async ({ page }) => {
		await open(page);
		await search(page).fill('the');
		await expect(summary(page)).toHaveText(/sermons match$/);
		await expect(page.getByText(/Those words are in almost every transcript/)).toBeVisible();
		await search(page).fill('the zarephath');
		await expect(summary(page)).toHaveText('40 sermons match');
		await expect(page.getByText(/Those words are in almost every transcript/)).toBeHidden();
	});
});

test.describe('removing', () => {
	test('a row menu removes a sermon, and Undo puts it back', async ({ page }) => {
		await open(page);
		const title = 'Hope for the weary (1)';
		const menu = viewport(page).getByRole('button', { name: `More actions for ${title}` });
		await menu.focus();
		await page.keyboard.press('Enter');
		await expect(page.getByRole('menuitem', { name: 'Open', exact: true })).toBeFocused();
		await axe(page, 'row menu open');
		await page.keyboard.press('End');
		await expect(page.getByRole('menuitem', { name: 'Remove from the library' })).toBeFocused();
		await page.keyboard.press('Enter');

		const messages = page.getByRole('region', { name: 'Messages' });
		await expect(messages).toContainText(
			`Removed “${title}”. The recording and its files are kept.`
		);
		await expect(summary(page)).toHaveText('999 sermons');
		await expect(rowButton(page, title)).toHaveCount(0);
		await expect(sidebarCount(page, 'Recently removed')).toHaveAccessibleName(
			/Recently removed.*1 sermon$/
		);

		await messages.getByRole('button', { name: 'Undo' }).click();
		await expect(messages).toContainText(`“${title}” is back in the library.`);
		await expect(summary(page)).toHaveText('1,000 sermons');
		await expect(rowButton(page, title)).toBeVisible();
		await expect(sidebarCount(page, 'Recently removed')).toHaveAccessibleName(
			/Recently removed.*0 sermons$/
		);
	});

	test('several chosen rows are removed, but only those shown', async ({ page }) => {
		await open(page);
		await page.getByRole('button', { name: 'Select', exact: true }).click();
		await expect(page.getByRole('button', { name: 'Select', exact: true })).toHaveAttribute(
			'aria-pressed',
			'true'
		);
		const group = page.getByRole('group', { name: 'Selected sermons' });
		await expect(group).toContainText('None selected');
		for (const title of [
			'Grace in the storm (1)',
			'Hope for the weary (1)',
			'The patient father (1)'
		]) {
			await page.getByRole('checkbox', { name: `Choose ${title}` }).check();
		}
		await expect(group).toContainText('3 selected');
		await axe(page, 'selecting');

		// A search hides two of them: only the one still shown is acted on.
		await search(page).fill('storm');
		await expect(summary(page)).toHaveText(/match$/);
		await expect(group).toContainText('1 selected');
		await group.getByRole('button', { name: 'Remove selected' }).click();
		await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
			'Removed “Grace in the storm (1)”. The recording and its files are kept.'
		);
		await search(page).fill('');
		await expect(summary(page)).toHaveText('999 sermons');
		await expect(group).toContainText('2 selected');
		await group.getByRole('button', { name: 'Remove selected' }).click();
		await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
			'Removed 2 sermons. Their recordings and files are kept.'
		);
		await expect(summary(page)).toHaveText('997 sermons');

		// Recently removed lists them, and puts them back.
		await page.getByRole('button', { name: /^Recently removed/ }).click();
		await expect(page.getByRole('heading', { level: 1, name: 'Recently removed' })).toBeVisible();
		await expect(summary(page)).toHaveText('3 sermons');
		await expect(
			page.getByText(/Their recordings and files are still on this computer/)
		).toBeVisible();
		// The sermon removed last comes first, with no month headings, and
		// each row says when it was removed.
		await expect(page.getByText('Most recently removed first')).toBeVisible();
		await expect(page.getByRole('combobox', { name: 'Order' })).toHaveCount(0);
		await expect(viewport(page).locator('li.month')).toHaveCount(0);
		const removedTitles = await rows(page).locator('h3 button').allTextContents();
		expect(removedTitles.at(-1)).toBe('Grace in the storm (1)');
		await expect(rows(page).first()).toContainText('Removed just now');
		await axe(page, 'recently removed');
		await page.getByRole('button', { name: 'Select', exact: true }).click();
		await group.getByRole('button', { name: 'Select all 3 shown' }).click();
		await expect(group).toContainText('3 selected');
		await group.getByRole('button', { name: 'Put back selected' }).click();
		await expect(page.getByRole('region', { name: 'Messages' })).toContainText(
			'Put 3 sermons back in the library.'
		);
		await expect(page.getByText('Nothing has been removed')).toBeVisible();
		await axe(page, 'nothing removed');
	});
});

const looks = [
	{ name: 'dark from Windows', colorScheme: 'dark' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const }
];

for (const look of looks) {
	test(`no axe problems with found lines and tick boxes: ${look.name}`, async ({ page }) => {
		await page.emulateMedia({
			colorScheme: look.colorScheme,
			forcedColors: look.forcedColors ?? 'none'
		});
		await open(page, '?mockStates=1');
		await axe(page, `${look.name}, every state`);
		await search(page).fill('zarephath');
		await expect(summary(page)).toHaveText('40 sermons match');
		await page.getByRole('button', { name: 'Select', exact: true }).click();
		await axe(page, `${look.name}, found lines while selecting`);
	});
}

test.describe('search speed @timing', () => {
	test('each keystroke shows its rows within 30 ms of the read', async ({ page }, info) => {
		await open(page);
		await page.evaluate(
			() => new Promise((resolve) => requestIdleCallback(resolve, { timeout: 2_000 }))
		);
		// From the moment the list asks the core (after the pause for typing) to
		// the frame that shows the new summary.
		await page.evaluate(() => {
			const w = window as unknown as { __marks: number[] };
			w.__marks = [];
			const el = document.querySelector('p.summary');
			if (!el) throw new Error('no summary');
			new MutationObserver(() => {
				requestAnimationFrame(() => w.__marks.push(performance.now()));
			}).observe(el, { childList: true, characterData: true, subtree: true });
		});
		const took: number[] = [];
		// Each search gives a different count from the one before, so the summary
		// changes every time and marks the frame its rows are on screen.
		for (const text of [
			'grace',
			'zareph',
			'emmaus',
			'preacher two',
			'storm',
			'zzzz',
			'living',
			'the'
		]) {
			const before = await page.evaluate(() => window.__ssMock?.calls.length ?? 0);
			await search(page).fill(text);
			await expect(summary(page)).toHaveText(/match$|^No /);
			await page.waitForTimeout(250);
			const ms = await page.evaluate((from) => {
				const w = window as unknown as { __marks: number[] };
				const call = (window.__ssMock?.calls ?? [])
					.slice(from)
					.find((c) => c.cmd === 'library_list' && (c.args as { after: unknown }).after === null);
				if (!call) return null;
				const shown = w.__marks.find((t) => t >= call.at);
				return shown === undefined ? null : shown - call.at;
			}, before);
			if (ms !== null) took.push(ms);
		}
		const report = `search to screen per keystroke: ${took.map((t) => t.toFixed(1)).join(', ')} ms`;
		console.log(report);
		info.annotations.push({ type: 'measurement', description: report });
		expect(took.length).toBeGreaterThan(5);
		for (const t of took) expect(t, report).toBeLessThan(30);
	});
});
