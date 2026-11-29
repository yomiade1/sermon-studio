/**
 * Editor spike (P1-07): checks and measurements for the two candidate editors.
 *
 * The checks always run (they are quick). The measurements run only when asked:
 *
 *   SPIKE_MEASURE=1 pnpm test:e2e spike-editor --workers=1
 *
 * They print a table and write test-results/spike-editor-results.json. The numbers are
 * recorded in docs/reference/EDITOR_DECISION.md.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type CDPSession, type Page } from '@playwright/test';
import { mkdirSync, writeFileSync } from 'node:fs';
import type { Stats } from './probe.js';
import { makeTranscript } from './transcript.js';

type Kind = 'codemirror' | 'fallback';
const kinds: Kind[] = ['codemirror', 'fallback'];
const MIDDLE = 750;
const starts = makeTranscript(1500).map((c) => c.start);

async function open(page: Page, kind: Kind, query = '') {
	await page.goto(`/spike-editor/${kind}${query}`);
	await page.waitForFunction(() => window.spike?.ready === true);
}

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

function editorBox(page: Page, kind: Kind) {
	return kind === 'codemirror'
		? page.getByRole('textbox', { name: 'Transcript' })
		: page.getByRole('textbox', { name: /^Line 751,/ });
}

for (const kind of kinds) {
	test.describe(kind, () => {
		test('loads 1,500 lines and has no axe problems in each look', async ({ page }) => {
			const looks = [
				{ query: '?theme=light', forced: 'none' as const, scheme: 'light' as const },
				{ query: '?theme=dark', forced: 'none' as const, scheme: 'dark' as const },
				{ query: '?theme=light&contrast=more', forced: 'none' as const, scheme: 'light' as const },
				{ query: '', forced: 'active' as const, scheme: 'dark' as const },
				{ query: '', forced: 'active' as const, scheme: 'light' as const }
			];
			for (const look of looks) {
				await page.emulateMedia({ forcedColors: look.forced, colorScheme: look.scheme });
				await open(page, kind, look.query);
				expect(await page.evaluate(() => window.spike?.cues)).toBe(1500);
				await page.evaluate(async () => {
					window.spike?.play(16.5, false);
					await window.spike?.focusCue(2);
					window.spike?.pause();
				});
				await axe(page, `${kind} ${look.query} forced=${look.forced} ${look.scheme}`);
			}
		});

		test('typing one character writes one cue row', async ({ page }) => {
			await open(page, kind);
			await page.evaluate((i) => window.spike?.focusCue(i), MIDDLE);
			await expect(editorBox(page, kind)).toBeFocused();
			const before = await page.evaluate((i) => window.spike?.textOf(i), MIDDLE);
			await page.keyboard.type('x');
			const after = await page.evaluate((i) => window.spike?.textOf(i), MIDDLE);
			expect(after).toBe(`${before}x`);
			const saves = await page.evaluate(() => window.spike?.saves);
			expect(saves?.transactions).toBe(1);
			expect(saves?.lastCues).toEqual([MIDDLE]);
		});

		test('an input method composition lands in one cue', async ({ page }) => {
			await open(page, kind);
			await page.evaluate((i) => window.spike?.focusCue(i), MIDDLE);
			const before = await page.evaluate((i) => window.spike?.textOf(i), MIDDLE);
			const cdp = await page.context().newCDPSession(page);
			for (const step of ['k', 'か', 'かん', 'かんじ']) {
				await cdp.send('Input.imeSetComposition', {
					text: step,
					selectionStart: step.length,
					selectionEnd: step.length
				});
			}
			await cdp.send('Input.insertText', { text: '漢字' });
			await expect
				.poll(() => page.evaluate((i) => window.spike?.textOf(i), MIDDLE))
				.toBe(`${before}漢字`);
			const saves = await page.evaluate(() => window.spike?.saves);
			expect(saves?.maxRowsPerChange).toBe(1);
			expect(new Set(saves?.lastCues)).toEqual(new Set([MIDDLE]));
		});

		test('the spoken word follows playback and survives an edit', async ({ page }) => {
			await open(page, kind);
			await page.evaluate(() => window.spike?.play(16.5, false));
			await expect.poll(() => page.evaluate(() => window.spike?.nowCue())).toBe(2);
			const word = page.locator(kind === 'codemirror' ? '.cm-now' : '.backdrop .now');
			await expect(word).toHaveText('lost');
			await page.evaluate(() => window.spike?.pause());
			// Type at the start of the same cue: the highlight stays on the same word.
			await page.evaluate(() => window.spike?.focusCue(2));
			await page.keyboard.press(kind === 'codemirror' ? 'Home' : 'Control+Home');
			await page.keyboard.type('Yes, ');
			await page.evaluate(() => window.spike?.play(16.6, false));
			await expect(word).toHaveText('lost');
			await page.evaluate(() => window.spike?.pause());
		});

		test('the spoken word keeps a visible mark in forced colours', async ({ page }) => {
			await page.emulateMedia({ forcedColors: 'active', colorScheme: 'dark' });
			await open(page, kind);
			await page.evaluate(() => window.spike?.play(16.5, false));
			const word = page.locator(kind === 'codemirror' ? '.cm-now' : '.backdrop .now');
			await expect(word).toHaveText('lost');
			await page.evaluate(() => window.spike?.pause());
			const bg = await word.evaluate((el) => getComputedStyle(el).backgroundColor);
			expect(bg).not.toBe('rgba(0, 0, 0, 0)');
		});
	});
}

test.describe('codemirror cue boundaries', () => {
	test('a deletion across two cues keeps both lines and writes two rows', async ({ page }) => {
		await open(page, 'codemirror');
		await page.evaluate(() => window.spike?.focusCue(10));
		// From the fourth character of cue 10 to the fourth of cue 11.
		await page.keyboard.press('Home');
		for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
		const before = await page.evaluate(() => [window.spike?.textOf(10), window.spike?.textOf(11)]);
		await page.keyboard.press('Shift+ArrowDown');
		await page.keyboard.press('Backspace');
		const after = await page.evaluate(() => [window.spike?.textOf(10), window.spike?.textOf(11)]);
		expect(after[0]).toBe(before[0]?.slice(0, 4));
		expect(before[1]?.endsWith(after[1] ?? '-')).toBe(true);
		const saves = await page.evaluate(() => window.spike?.saves);
		expect(saves?.lastCues).toEqual([10, 11]);
		// Still 1,500 lines: the last cue is still line 1,500.
		expect(await page.evaluate(() => window.spike?.textOf(1499))).toBeTruthy();
	});

	test('Backspace at the start of a cue does not join it to the one before', async ({ page }) => {
		await open(page, 'codemirror');
		await page.evaluate(() => window.spike?.focusCue(10));
		await page.keyboard.press('Home');
		const before = await page.evaluate(() => [window.spike?.textOf(9), window.spike?.textOf(10)]);
		await page.keyboard.press('Backspace');
		const after = await page.evaluate(() => [window.spike?.textOf(9), window.spike?.textOf(10)]);
		expect(after).toEqual(before);
		expect(await page.evaluate(() => window.spike?.saves.transactions)).toBe(0);
	});

	test('a pasted line break becomes a space', async ({ page }) => {
		await open(page, 'codemirror');
		await page.evaluate(() => window.spike?.focusCue(10));
		const before = await page.evaluate(() => window.spike?.textOf(10));
		await page.keyboard.insertText(' one\ntwo');
		expect(await page.evaluate(() => window.spike?.textOf(10))).toBe(`${before} one two`);
		expect(await page.evaluate(() => window.spike?.saves.lastCues)).toEqual([10]);
	});

	test('Alt+T says the line and its time; the time gutter is hidden from screen readers', async ({
		page
	}) => {
		await open(page, 'codemirror');
		await page.evaluate(() => window.spike?.focusCue(0));
		await page.keyboard.press('Alt+t');
		await expect(page.locator('.cm-announced')).toHaveText('Line 1 of 1500, at 2 seconds.');
		await expect(page.locator('.cm-gutters')).toHaveAttribute('aria-hidden', 'true');
	});
});

// ---------------------------------------------------------------------------------------
// Measurements
// ---------------------------------------------------------------------------------------

const measure = !!process.env.SPIKE_MEASURE;

function pct(sorted: number[], p: number): number {
	if (!sorted.length) return 0;
	return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
}

function summary(s: Stats) {
	const r = (n: number) => Math.round(n * 10) / 10;
	return {
		keys: s.keys,
		p50: r(pct(s.latencies, 50)),
		p95: r(pct(s.latencies, 95)),
		p99: r(pct(s.latencies, 99)),
		max: r(s.latencies.at(-1) ?? 0),
		over16: s.latencies.filter((x) => x > 16).length,
		eventTimingOver16: s.slowEvents.length,
		eventTimingMax: s.slowEvents.reduce((m, e) => Math.max(m, e.duration), 0),
		longTasks: s.longTasks.length,
		longTaskMax: r(s.longTasks.reduce((m, x) => Math.max(m, x), 0)),
		longFramesBlockingMax: r(s.longFrames.reduce((m, f) => Math.max(m, f.blocking), 0)),
		frameP95: r(pct(s.frameGaps, 95)),
		frameMax: r(s.frameGaps.at(-1) ?? 0),
		framesOver50: s.frameGaps.filter((x) => x > 50).length,
		moves: s.moves
	};
}

async function metrics(cdp: CDPSession) {
	const { metrics } = await cdp.send('Performance.getMetrics');
	return Object.fromEntries(metrics.map((m) => [m.name, m.value]));
}

const SENTENCE = 'and the lantern keeps on shining for the people who walk home late ';

/** Type like a quick typist: 120 characters at 50 ms, then 20 Backspaces. */
async function typeBurst(page: Page) {
	await page.keyboard.type(SENTENCE.repeat(2).slice(0, 120), { delay: 50 });
	for (let i = 0; i < 20; i++) {
		await page.keyboard.press('Backspace');
		await page.waitForTimeout(50);
	}
}

async function record<T>(page: Page, work: () => Promise<T>) {
	await page.evaluate(() => window.spike?.start());
	await work();
	await page.waitForTimeout(300);
	const s = await page.evaluate(() => window.spike?.stop());
	if (!s) throw new Error('No probe on the page');
	return summary(s);
}

type Row = Record<string, string | number>;
const results: Row[] = [];

test.describe('measurements', () => {
	test.skip(!measure, 'Set SPIKE_MEASURE=1 to run the measurements');
	test.describe.configure({ mode: 'serial', timeout: 300_000 });

	test('baseline: a bare textarea', async ({ page }) => {
		// The floor of the method: a frame is 16.7 ms, so a keystroke waits for the next one.
		// The probe keeps a requestAnimationFrame loop running to count frame gaps (as playback
		// will in the app), which lines keystrokes up with frames; the baseline does the same.
		for (const rate of [1, 4]) {
			const cdp = await page.context().newCDPSession(page);
			await cdp.send('Emulation.setCPUThrottlingRate', { rate });
			await page.goto('/spike-editor');
			await page.evaluate(() => {
				document.body.innerHTML = '<label>Baseline <textarea id="b"></textarea></label>';
				const lat: number[] = [];
				(window as unknown as { lat: number[] }).lat = lat;
				const loop = () => requestAnimationFrame(loop);
				loop();
				window.addEventListener(
					'keydown',
					(e) => {
						const t0 = e.timeStamp;
						requestAnimationFrame(() => {
							const ch = new MessageChannel();
							ch.port1.onmessage = () => lat.push(performance.now() - t0);
							ch.port2.postMessage(0);
						});
					},
					true
				);
			});
			await page.locator('#b').focus();
			await typeBurst(page);
			await page.waitForTimeout(300);
			const lat = await page.evaluate(() =>
				(window as unknown as { lat: number[] }).lat.sort((a, b) => a - b)
			);
			results.push({
				editor: 'baseline textarea',
				cpu: `${rate}x slower`,
				scenario: 'typing',
				p50: Math.round(pct(lat, 50) * 10) / 10,
				p95: Math.round(pct(lat, 95) * 10) / 10,
				max: Math.round((lat.at(-1) ?? 0) * 10) / 10
			});
			await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 });
		}
	});

	for (const kind of kinds) {
		for (const rate of [1, 4]) {
			test(`${kind} at ${rate}x slower CPU`, async ({ page }) => {
				const cdp = await page.context().newCDPSession(page);
				await cdp.send('Performance.enable');
				await cdp.send('Emulation.setCPUThrottlingRate', { rate });
				const base = { editor: kind, cpu: `${rate}x slower` };

				// Load: navigation start to the first painted frame with the editor in it.
				const loads: number[] = [];
				const builds: number[] = [];
				for (let i = 0; i < 3; i++) {
					await open(page, kind);
					loads.push((await page.evaluate(() => window.spike?.loadMs)) ?? 0);
					builds.push((await page.evaluate(() => window.spike?.buildMs)) ?? 0);
				}
				await cdp.send('HeapProfiler.collectGarbage');
				const m0 = await metrics(cdp);
				results.push({
					...base,
					scenario: 'load',
					loadMedianMs: Math.round(loads.sort((a, b) => a - b)[1]),
					buildMedianMs: Math.round(builds.sort((a, b) => a - b)[1]),
					jsHeapMB: Math.round((m0.JSHeapUsedSize / 1048576) * 10) / 10,
					domNodes: m0.Nodes,
					elements: await page.evaluate(() => document.getElementsByTagName('*').length)
				});

				// Typing in the middle of the transcript.
				await page.evaluate((i) => window.spike?.focusCue(i), MIDDLE);
				const before = await metrics(cdp);
				const typing = await record(page, () => typeBurst(page));
				const after = await metrics(cdp);
				const per = (k: string) =>
					Math.round(((after[k] - before[k]) * 1000 * 100) / typing.keys) / 100;
				results.push({
					...base,
					scenario: 'typing',
					...typing,
					scriptMsPerKey: per('ScriptDuration'),
					layoutMsPerKey: per('LayoutDuration'),
					styleMsPerKey: per('RecalcStyleDuration')
				});

				// Typing while the spoken word moves at 10 Hz, without and with follow.
				for (const follow of [false, true]) {
					await page.evaluate((i) => window.spike?.focusCue(i), MIDDLE + 10);
					await page.evaluate(([t, f]) => window.spike?.play(t, f), [
						starts[MIDDLE + 8],
						follow
					] as [number, boolean]);
					const s = await record(page, () => typeBurst(page));
					await page.evaluate(() => window.spike?.pause());
					results.push({
						...base,
						scenario: `typing + 10 Hz highlight${follow ? ' + follow' : ''}`,
						...s
					});
				}

				// Scrolling: wheel through a stretch, then jumps like dragging the scroll bar.
				await page.evaluate(() => window.spike?.scroller().scrollTo(0, 0));
				const box = await page.evaluate(() => {
					const r = window.spike?.scroller().getBoundingClientRect();
					return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : { x: 400, y: 400 };
				});
				await page.mouse.move(box.x, box.y);
				const wheel = await record(page, async () => {
					for (let i = 0; i < 120; i++) {
						await page.mouse.wheel(0, 300);
						await page.waitForTimeout(16);
					}
				});
				results.push({ ...base, scenario: 'scroll (wheel)', ...wheel });
				const jumps = await record(page, async () => {
					for (let i = 1; i <= 20; i++) {
						await page.evaluate(
							(f) => {
								const el = window.spike?.scroller();
								if (el) el.scrollTop = (el.scrollHeight - el.clientHeight) * f;
							},
							((i * 7919) % 20) / 20
						);
						await page.waitForTimeout(100);
					}
				});
				results.push({ ...base, scenario: 'scroll (jumps)', ...jumps });

				// Input method: a composition of four steps, then commit, five times.
				await page.evaluate((i) => window.spike?.focusCue(i), MIDDLE);
				const ime = await record(page, async () => {
					for (let k = 0; k < 5; k++) {
						for (const step of ['k', 'か', 'かん', 'かんじ']) {
							await cdp.send('Input.imeSetComposition', {
								text: step,
								selectionStart: step.length,
								selectionEnd: step.length
							});
							await page.waitForTimeout(50);
						}
						await cdp.send('Input.insertText', { text: '漢字' });
						await page.waitForTimeout(50);
					}
				});
				results.push({ ...base, scenario: 'input method', ...ime });

				await cdp.send('HeapProfiler.collectGarbage');
				const m1 = await metrics(cdp);
				results.push({
					...base,
					scenario: 'after the session',
					jsHeapMB: Math.round((m1.JSHeapUsedSize / 1048576) * 10) / 10,
					domNodes: m1.Nodes
				});
				await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 });
			});
		}
	}

	test('accessibility tree: how much of the transcript a screen reader can reach', async ({
		page
	}) => {
		for (const kind of kinds) {
			await open(page, kind);
			const cdp = await page.context().newCDPSession(page);
			const { nodes } = await cdp.send('Accessibility.getFullAXTree');
			const texts = nodes
				.filter((n) => n.role?.value === 'StaticText' && !n.ignored)
				.map((n) => String(n.name?.value ?? ''));
			const linesInTree = await page.evaluate(
				(k) =>
					k === 'codemirror'
						? document.querySelectorAll('.cm-line').length
						: document.querySelectorAll('textarea[data-cue]').length,
				kind
			);
			const roles = nodes
				.filter(
					(n) => !n.ignored && ['textbox', 'list', 'listitem'].includes(String(n.role?.value))
				)
				.map((n) => `${n.role?.value}:${n.name?.value ?? ''}`);
			results.push({
				editor: kind,
				cpu: '1x',
				scenario: 'accessibility tree',
				linesInTree,
				staticTextNodes: texts.length,
				textboxes: roles.filter((r) => r.startsWith('textbox')).length,
				firstRoles: roles.slice(0, 4).join(' | ')
			});
		}
	});

	test.afterAll(() => {
		if (!results.length) return;
		console.table(results);
		mkdirSync('test-results', { recursive: true });
		writeFileSync('test-results/spike-editor-results.json', JSON.stringify(results, null, 2));
	});
});
