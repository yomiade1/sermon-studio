/**
 * The Boundaries page in a browser, against the mock core
 * (`boundaries/mock.ts`): the suggestion, the waveform, the close-ups, What
 * we heard and the boundary tools; ±1 second and typed times; Approve, and
 * the reason when it cannot; several sections; a corrected section asks
 * before it moves, and nudging it 1 second and back leaves its transcript
 * identical; all by keyboard; axe in light, dark and forced colours.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

/** A sermon whose boundaries are to check, and one with an edited transcript. */
const TO_CHECK = 'synthetic-00006';
const REVIEWED = 'synthetic-00004';

const LOOKS = [
	{ name: 'light', colorScheme: 'light' as const, forcedColors: 'none' as const },
	{ name: 'dark', colorScheme: 'dark' as const, forcedColors: 'none' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const }
];

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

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

async function open(page: Page, id = TO_CHECK, extra = '') {
	await page.goto(`/workspace/boundaries?id=${id}${extra}`);
	await expect(page.getByRole('heading', { level: 2, name: 'Boundaries' })).toBeVisible();
	await expect(page.getByRole('slider', { name: 'Sermon start' })).toBeVisible();
}

/** Back to Boundaries by its step tab, keeping the mock core's state. */
async function backToBoundaries(page: Page) {
	await page.getByRole('tab', { name: /^Boundaries/ }).click();
	await expect(page.getByRole('slider', { name: 'Sermon start' })).toBeVisible();
}

/** After the last Approve: the Transcript step, with focus on its heading. */
async function onTranscript(page: Page) {
	await expect(page).toHaveURL(/\/workspace\/transcript\?/);
	await expect(page.locator('#transcript-heading')).toBeFocused();
}

/** Records every range the player is asked to play, in seconds. */
async function recordRanges(page: Page) {
	await page.evaluate(() => {
		const w = window as unknown as { __ranges: [number, number][] };
		w.__ranges = [];
		const player = window.__ssPlayer;
		if (!player) return;
		const play = player.playRange.bind(player);
		player.playRange = (start: number, end: number) => {
			w.__ranges.push([start, end]);
			return play(start, end);
		};
	});
}

const ranges = (page: Page) =>
	page.evaluate(() => (window as unknown as { __ranges: [number, number][] }).__ranges);

const field = (page: Page, edge: 'Start' | 'End') =>
	page.getByRole('textbox', { name: `${edge} time, in hours, minutes and seconds` });
const approveButton = (page: Page) => page.getByRole('button', { name: 'Approve and continue' });

/** Lines of a section as the mock core holds them. */
async function transcript(page: Page, id: string, cut = 'cut_1') {
	return page.evaluate(([i, c]) => window.__ssMock?.boundaries.transcript(i, c), [id, cut]);
}

test('the page shows the suggestion, the sound, the close-ups and what was heard', async ({
	page
}) => {
	// Axe reads every one of the service's 675 lines, three times.
	test.slow();
	await open(page);
	await expect(page.getByText('Suggested by analysis. How sure we are: high.')).toBeVisible();
	await expect(field(page, 'Start')).toHaveValue('00:26:00');
	await expect(field(page, 'End')).toHaveValue('01:14:00');
	await expect(page.getByRole('slider', { name: 'Sermon start' })).toHaveAttribute(
		'aria-valuetext',
		'26 minutes 0 seconds from the start of the recording'
	);
	await expect(page.getByText(/Sermon length\s*48:00/)).toBeVisible();
	const heard = page.getByRole('table', { name: /What we heard/ });
	await expect(heard.getByRole('row')).toHaveCount(9);
	await expect(heard.getByRole('row', { name: /Preaching Suggested sermon/ })).toBeVisible();
	// Words around the start, as buttons that move it.
	await expect(
		page.getByRole('group', { name: 'Words heard around the start' }).getByRole('button')
	).not.toHaveCount(0);
	await page.getByText('Why these times were suggested').click();
	await page.getByText('Boundary tools').click();
	await expect(
		page.getByRole('listbox', { name: 'Lines from the whole-service transcript' })
	).toBeVisible();
	await everyLook(page, 'Boundaries page');
});

test('±1 second, typed times, words and other suggested times move the boundaries', async ({
	page
}) => {
	await open(page);
	await page.getByRole('button', { name: 'Start: 1 second later' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:26:01');
	await page.getByRole('button', { name: 'Start: 1 second earlier' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:26:00');

	await field(page, 'End').fill('1:10:00');
	await field(page, 'End').press('Enter');
	await expect(field(page, 'End')).toHaveValue('01:10:00');
	await expect(page.getByRole('slider', { name: 'Sermon end' })).toHaveAttribute(
		'aria-valuenow',
		String(70 * 60)
	);

	await page.getByText('Why these times were suggested').click();
	await page.getByRole('button', { name: 'Start at bible reading (22:00)' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:22:00');

	const word = page
		.getByRole('group', { name: 'Words heard around the start' })
		.getByRole('button')
		.first();
	const label = (await word.getAttribute('aria-label')) ?? '';
	const at = /at (\d+):(\d\d)\.(\d)/.exec(label);
	expect(at).not.toBeNull();
	await word.click();
	await expect(field(page, 'Start')).not.toHaveValue('00:22:00');
});

test('close-up words have their true times: selecting one moves the boundary there and plays exactly that word', async ({
	page
}) => {
	await open(page);
	await recordRanges(page);
	const words = page.getByRole('group', { name: 'Words heard around the start' });
	const start = page.getByRole('region', { name: 'Start' });
	await expect(start.getByText(/You hear the word as you select it\./)).toBeVisible();
	await expect(start.getByText(/guess/)).toHaveCount(0);
	// The line at 26:00 begins 0.4 s in: "And" from 26:00.400 to 26:00.730.
	const and = words.getByRole('button', {
		name: 'And, at 26:00.4: move the start here and hear the word'
	});
	await and.focus();
	await page.keyboard.press('Enter');
	await expect(field(page, 'Start')).toHaveValue('00:26:00.400');
	expect(await ranges(page)).toEqual([[1560.4, 1560.73]]);
});

test('a service 1.1.1 recognised has no word times: the close-ups spread them and say it is a guess', async ({
	page
}) => {
	await open(page, TO_CHECK, '&mockOldWords=1');
	await recordRanges(page);
	const start = page.getByRole('region', { name: 'Start' });
	await expect(start.getByText(/Version 1\.1\.1 kept no word times/)).toBeVisible();
	const word = start
		.getByRole('group', { name: 'Words heard around the start' })
		.getByRole('button', { name: 'And, at about 26:00.0: move the start here and hear it' });
	await word.click();
	await expect(field(page, 'Start')).toHaveValue('00:26:00');
	// Evenly spread: 9 words over the line's 7 seconds.
	expect(await ranges(page)).toEqual([[1560, 1560.778]]);
});

test('choosing lines from the service transcript sets the start and end, by keyboard', async ({
	page
}) => {
	await open(page);
	await page.getByText('Boundary tools').click();
	const list = page.getByRole('listbox', { name: 'Lines from the whole-service transcript' });
	await list.focus();
	// Line 3 (0:24) to line 6 (0:48, ending 0:55).
	for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowDown');
	await page.keyboard.press('Space');
	for (let i = 0; i < 3; i++) await page.keyboard.press('Shift+ArrowDown');
	await expect(list.getByRole('option', { selected: true })).toHaveCount(4);
	await expect(page.getByText('4 lines selected, from 0:24 to 0:55.')).toBeVisible();
	await page.getByRole('button', { name: 'Use the selected lines' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:00:24');
	await expect(field(page, 'End')).toHaveValue('00:00:55');
});

test('approve shows a reason when it cannot proceed, and approves when it can', async ({
	page
}) => {
	await open(page);
	// A time that cannot be read.
	await field(page, 'End').fill('one hour');
	await approveButton(page).click();
	await expect(page.getByRole('alert')).toHaveText(
		/Check the end time\. Use numbers only, like 00:32:10\./
	);
	await field(page, 'End').press('Escape');

	// The core refuses.
	await page.evaluate(() => {
		if (window.__ssMock)
			window.__ssMock.boundaries.refuseApprove =
				'This recording is being processed. Approve the boundaries when it has finished.';
	});
	await approveButton(page).click();
	await expect(page.getByRole('alert')).toHaveText(
		/This recording is being processed\. Approve the boundaries when it has finished\./
	);
	await page.evaluate(() => {
		if (window.__ssMock) window.__ssMock.boundaries.refuseApprove = null;
	});

	// Times out of range, by the core's rule.
	await field(page, 'End').fill('2:00:00');
	await field(page, 'End').press('Enter');
	await expect(page.getByRole('alert')).toHaveText(/The end must be before the recording ends\./);
	await expect(field(page, 'End')).toHaveValue('01:14:00');

	// Approved: on to Transcript at once, which shows the transcript so far
	// while the words are written, then the transcript itself.
	await page.evaluate(() => {
		if (window.__ssMock) window.__ssMock.boundaries.holdWriting = true;
	});
	await approveButton(page).click();
	await onTranscript(page);
	const approved = await page.evaluate(() => window.__ssMock?.boundaries.approved);
	expect(approved).toEqual([`${TO_CHECK}/cut_1`]);
	await expect(page.getByRole('tab', { name: /^Transcript/ })).toHaveAttribute(
		'aria-selected',
		'true'
	);
	await expect(page.getByText(/The transcript is being written, and opens here/)).toBeVisible();
	await expect(page.getByRole('heading', { name: 'Transcript so far' })).toBeVisible();
	await everyLook(page, 'Transcript being written');

	await page.evaluate((id) => window.__ssMock?.boundaries.finishWriting(id), TO_CHECK);
	await expect(page.getByRole('heading', { name: 'Transcript so far' })).toHaveCount(0);
	await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
	await expect(page.locator('#transcript-heading')).toBeFocused();

	// Back on Boundaries, it says so.
	await backToBoundaries(page);
	await expect(page.getByText('These boundaries are approved.')).toBeVisible();
	await expect(approveButton(page)).toHaveCount(0);
});

test('with words ready, Approve opens the transcript at once', async ({ page }) => {
	await open(page);
	await approveButton(page).focus();
	await page.keyboard.press('Enter');
	await onTranscript(page);
	await expect(page.getByText(/The transcript is being written, and opens here/)).toHaveCount(0);
	await expect(page.getByRole('textbox', { name: 'Transcript', exact: true })).toBeVisible();
});

test('several sections: add, choose, rename, delete with Undo', async ({ page }) => {
	await open(page);
	await page.getByRole('button', { name: 'Add another section' }).click();
	const choose = page.getByRole('combobox', { name: 'Section' });
	await expect(choose).toHaveValue('cut_2');
	await expect(field(page, 'Start')).toHaveValue('00:00:00');

	await page.getByRole('button', { name: 'Rename' }).click();
	const dialog = page.getByRole('dialog', { name: 'Rename the section' });
	await dialog.getByRole('textbox', { name: 'Section name' }).fill('Evening sermon');
	await dialog.getByRole('textbox', { name: 'Section name' }).press('Enter');
	await expect(dialog).toBeHidden();
	await expect(choose.getByRole('option', { name: /^Evening sermon/ })).toHaveCount(1);

	await choose.selectOption('cut_1');
	await expect(field(page, 'Start')).toHaveValue('00:26:00');
	await choose.selectOption('cut_2');
	await page.getByRole('button', { name: 'Delete' }).click();
	await expect(choose).toHaveCount(0);
	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(page.getByRole('combobox', { name: 'Section' })).toBeVisible();
	await expect(
		page.getByRole('combobox', { name: 'Section' }).getByRole('option', { name: /^Evening/ })
	).toHaveCount(1);
});

test('a corrected section asks first; nudging 1 second and back leaves its transcript identical', async ({
	page
}) => {
	await open(page, REVIEWED);
	await expect(page.getByText('You corrected this section’s transcript.')).toBeVisible();
	const before = await transcript(page, REVIEWED);
	expect(before?.shown.length).toBeGreaterThan(300);
	expect(before?.shown[0].text).toContain('friends');

	// Keep it where it is: nothing moves.
	await page.getByRole('button', { name: 'Start: 1 second later' }).click();
	let ask = page.getByRole('dialog', { name: 'Move a corrected section?' });
	await expect(ask).toContainText('every correction is kept');
	await ask.getByRole('button', { name: 'Keep it where it is' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:26:00');

	// Move it, approve: the first line is hidden, not lost.
	await page.getByRole('button', { name: 'Start: 1 second later' }).click();
	ask = page.getByRole('dialog', { name: 'Move a corrected section?' });
	await ask.getByRole('button', { name: 'Move it' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:26:01');
	await expect(page.getByText(/made for other times/)).toBeVisible();
	await approveButton(page).click();
	await onTranscript(page);
	// Every line kept, the same rows, a second earlier from the new start.
	const moved = await transcript(page, REVIEWED);
	expect(moved?.hidden).toEqual([]);
	expect(moved?.shown).toEqual(
		before?.shown.map((l) => ({ ...l, startMs: l.startMs - 1000, endMs: l.endMs - 1000 }))
	);

	// And back, by keyboard. A new visit to the page asks again.
	await backToBoundaries(page);
	await expect(page.getByText('These boundaries are approved.')).toBeVisible();
	await page.getByRole('button', { name: 'Start: 1 second earlier' }).focus();
	await page.keyboard.press('Enter');
	ask = page.getByRole('dialog', { name: 'Move a corrected section?' });
	await ask.getByRole('button', { name: 'Move it' }).click();
	await expect(field(page, 'Start')).toHaveValue('00:26:00');
	await approveButton(page).focus();
	await page.keyboard.press('Enter');
	await onTranscript(page);
	expect(await transcript(page, REVIEWED)).toEqual(before);

	// Four seconds later: the corrected first line is hidden, not lost; and
	// back, it is shown again as it was.
	await backToBoundaries(page);
	await field(page, 'Start').fill('00:26:04');
	await field(page, 'Start').press('Enter');
	await page
		.getByRole('dialog', { name: 'Move a corrected section?' })
		.getByRole('button', { name: 'Move it' })
		.click();
	await approveButton(page).click();
	await onTranscript(page);
	expect((await transcript(page, REVIEWED))?.hidden).toEqual([before?.shown[0].id]);
	await backToBoundaries(page);
	await field(page, 'Start').fill('00:26:00');
	await field(page, 'Start').press('Enter');
	await page
		.getByRole('dialog', { name: 'Move a corrected section?' })
		.getByRole('button', { name: 'Move it' })
		.click();
	await approveButton(page).click();
	await onTranscript(page);
	expect(await transcript(page, REVIEWED)).toEqual(before);
});

test('the handles move by keyboard and the change is saved', async ({ page }) => {
	await open(page);
	const start = page.getByRole('slider', { name: 'Sermon start' });
	await start.focus();
	await page.keyboard.press('ArrowRight');
	await expect(field(page, 'Start')).toHaveValue('00:26:01');
	await page.keyboard.press('ArrowLeft');
	await expect(field(page, 'Start')).toHaveValue('00:26:00');
	const calls = await page.evaluate(
		() => window.__ssMock?.calls.filter((c) => c.cmd === 'cut_set_bounds').length
	);
	expect(calls).toBe(2);
});
