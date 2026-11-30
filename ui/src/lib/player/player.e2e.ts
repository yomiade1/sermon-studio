/**
 * The player in a browser, against the mock core, which serves a synthetic
 * recording made in the page (`mock-audio.ts`): its left channel is a time
 * code, so one sample heard after a seek says where playback really started.
 *
 * - Seeking is accurate to 20 ms, measured on the sound that comes out.
 * - A range preview stops by itself.
 * - The position is sent 30 times a second.
 * - Loading and clearing audio never stalls the page (no long tasks).
 * - The keys work while typing in a text field; the media keys work, as far
 *   as a browser test can press them.
 * - Axe passes in light, dark and forced colours.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

const SERMON = 'synthetic-00010';

const LOOKS = [
	{ name: 'light', colorScheme: 'light' as const, forcedColors: 'none' as const },
	{ name: 'dark', colorScheme: 'dark' as const, forcedColors: 'none' as const },
	{ name: 'forced colours', colorScheme: 'light' as const, forcedColors: 'active' as const }
];

async function axe(page: Page, what: string) {
	const result = await new AxeBuilder({ page }).include('section[aria-label="Player"]').analyze();
	const problems = result.violations.map(
		(v) =>
			`${v.id}: ${v.help}\n  ${v.nodes.map((n) => `${n.target.join(' ')} ${n.failureSummary ?? ''}`).join('\n  ')}`
	);
	expect(problems, `${what}\n${problems.join('\n')}`).toEqual([]);
}

/**
 * Records the media session's handlers as the page sets them, so the test
 * can press the media keys.
 */
async function recordMediaKeys(page: Page) {
	await page.addInitScript(() => {
		const w = window as unknown as {
			__mediaKeys: Record<string, MediaSessionActionHandler | null>;
		};
		w.__mediaKeys = {};
		const session = navigator.mediaSession;
		const set = session.setActionHandler.bind(session);
		session.setActionHandler = (action, handler) => {
			w.__mediaKeys[action] = handler;
			set(action, handler);
		};
	});
}

async function open(page: Page, id = SERMON) {
	await page.goto(`/workspace?id=${id}`);
	await expect(page.getByRole('region', { name: 'Player' })).toBeVisible();
}

const bar = (page: Page) => page.getByRole('region', { name: 'Player' });

/** Waits until the player has the audio and can play it. */
async function ready(page: Page) {
	await expect
		.poll(() => page.evaluate(() => window.__ssPlayer?.status), { timeout: 15_000 })
		.toBe('ready');
}

/** Presses Play with the mouse: a real gesture, so the browser lets sound start. */
async function unlock(page: Page) {
	await bar(page).getByRole('button', { name: 'Play' }).click();
	await expect(bar(page).getByRole('button', { name: 'Pause' })).toBeVisible();
	await bar(page).getByRole('button', { name: 'Pause' }).click();
	await expect(bar(page).getByRole('button', { name: 'Play' })).toBeVisible();
}

test.describe('the player', () => {
	test('is on the sermon page with every control, and passes axe in each look', async ({
		page
	}) => {
		await open(page);
		await ready(page);
		for (const name of ['Back 10 seconds', 'Play', 'Forward 10 seconds', 'Mute']) {
			await expect(bar(page).getByRole('button', { name })).toBeEnabled();
		}
		await expect(bar(page).getByRole('slider', { name: 'Position' })).toHaveAttribute(
			'aria-valuetext',
			'0 seconds of 1 minute, 30 seconds'
		);
		await expect(bar(page).getByRole('combobox', { name: 'Speed' })).toHaveValue('1');
		await expect(bar(page).getByRole('slider', { name: 'Volume' })).toBeVisible();
		for (const look of LOOKS) {
			await page.emulateMedia({
				colorScheme: look.colorScheme,
				forcedColors: look.forcedColors,
				reducedMotion: 'reduce'
			});
			await axe(page, look.name);
		}
	});

	test('says when a sermon has no audio yet, and passes axe', async ({ page }) => {
		await open(page, 'noaudio-1');
		await expect(bar(page).getByRole('status')).toHaveText(
			'The audio for this sermon is not ready yet.'
		);
		await expect(bar(page).getByRole('button', { name: 'Play' })).toBeDisabled();
		await axe(page, 'no audio');
	});

	test('seeks to within 20 ms of the time asked, as heard', async ({ page }) => {
		await open(page);
		await ready(page);
		await unlock(page);
		const targets = [1.234, 7.5, 12.345, 33.017, 59.99, 84.4];
		const heard = await page.evaluate(async (targets) => {
			const player = window.__ssPlayer;
			if (!player) throw new Error('no player');
			const output = player.output;
			if (!output) throw new Error('no Web Audio graph');
			const context = output.context as AudioContext;
			// Listens to the sound leaving the player and keeps the first 50 ms
			// after the silence: where the sound starts is where playback started.
			const tap = context.createScriptProcessor(256, 2, 2);
			const keep = Math.round(context.sampleRate * 0.05);
			let armed = false;
			let heard: number[] = [];
			tap.onaudioprocess = (e) => {
				if (!armed || heard.length >= keep) return;
				for (const v of e.inputBuffer.getChannelData(0)) {
					if (heard.length === 0 && Math.abs(v) < 1e-4) continue;
					if (heard.length < keep) heard.push(v);
				}
			};
			output.connect(tap);
			tap.connect(context.destination);
			const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
			const results: { target: number; samples: number[] }[] = [];
			for (const target of targets) {
				player.pause();
				await wait(150);
				player.seek(target);
				await wait(150);
				heard = [];
				armed = true;
				await player.play();
				const started = performance.now();
				while (heard.length < keep && performance.now() - started < 3000) await wait(10);
				armed = false;
				player.pause();
				results.push({ target, samples: heard });
			}
			tap.disconnect();
			return { results, rate: context.sampleRate };
		}, targets);
		// The time code (mock-audio.ts): 0.1 to 0.9 over every 8 seconds. Each
		// sample j after the start says the start was at its time less j
		// samples; the median skips the resampler's first few samples.
		const timeOf = (value: number, near: number) => {
			const within = ((value - 0.1) / 0.8) * 8;
			return within + Math.round((near - within) / 8) * 8;
		};
		const errors = heard.results.map(({ target, samples }) => {
			const starts = samples
				.map((v, j) => timeOf(v, target) - j / heard.rate)
				.slice(Math.round(heard.rate * 0.005))
				.sort((a, b) => a - b);
			const start = starts[Math.floor(starts.length / 2)] ?? Number.NaN;
			return { target, errorMs: (start - target) * 1000 };
		});
		console.log(
			`Seek accuracy (heard start − asked): ${errors.map((e) => `${e.target} s → ${e.errorMs.toFixed(2)} ms`).join('; ')}`
		);
		for (const e of errors) expect(Math.abs(e.errorMs), `seek to ${e.target}`).toBeLessThan(20);
	});

	test('a range preview stops by itself at its end', async ({ page }) => {
		await open(page);
		await ready(page);
		await unlock(page);
		const result = await page.evaluate(async () => {
			const player = window.__ssPlayer;
			if (!player) throw new Error('no player');
			await player.playRange(20, 21.5);
			const started = performance.now();
			while (player.preview && performance.now() - started < 5000) {
				await new Promise((done) => setTimeout(done, 5));
			}
			await new Promise((done) => setTimeout(done, 300));
			return { playing: player.playing, position: player.position, preview: player.preview };
		});
		console.log(`Preview 20–21.5 s stopped at ${result.position.toFixed(3)} s`);
		expect(result.playing).toBe(false);
		expect(result.preview).toBeNull();
		expect(result.position).toBeGreaterThanOrEqual(21.5 - 0.005);
		expect(result.position).toBeLessThan(21.5 + 0.05);
	});

	test('sends the position 30 times a second while playing', async ({ page }) => {
		await open(page);
		await ready(page);
		await unlock(page);
		const count = await page.evaluate(async () => {
			const player = window.__ssPlayer;
			if (!player) throw new Error('no player');
			player.seek(10);
			await player.play();
			await new Promise((done) => setTimeout(done, 300));
			let n = 0;
			const stop = player.onPosition(() => n++);
			await new Promise((done) => setTimeout(done, 2000));
			stop();
			player.pause();
			return n;
		});
		console.log(`Position events in 2 s: ${count}`);
		expect(count).toBeGreaterThanOrEqual(54);
		expect(count).toBeLessThanOrEqual(64);
	});

	test('loading and clearing audio never stalls the page', async ({ page }) => {
		await open(page);
		await ready(page);
		const { long, gap } = await page.evaluate(async () => {
			const player = window.__ssPlayer;
			if (!player) throw new Error('no player');
			const long: number[] = [];
			new PerformanceObserver((list) => {
				for (const e of list.getEntries()) long.push(e.duration);
			}).observe({ type: 'longtask' });
			let gap = 0;
			let last = performance.now();
			let run = true;
			const tick = (t: number) => {
				gap = Math.max(gap, t - last);
				last = t;
				if (run) requestAnimationFrame(tick);
			};
			requestAnimationFrame(tick);
			const until = async (ok: () => boolean) => {
				const started = performance.now();
				while (!ok() && performance.now() - started < 5000) {
					await new Promise((done) => setTimeout(done, 5));
				}
			};
			for (let i = 0; i < 10; i++) {
				player.clear();
				await new Promise((done) => setTimeout(done, 20));
				player.load({ project: `synthetic-0000${i}`, kind: 'service' });
				await until(() => player.status === 'ready');
				player.seek(30 + i);
				await new Promise((done) => setTimeout(done, 20));
			}
			player.clear();
			await new Promise((done) => setTimeout(done, 200));
			run = false;
			return { long, gap };
		});
		console.log(
			`Load and clear ×10: longest frame gap ${gap.toFixed(1)} ms; long tasks: ${long.length ? long.map((d) => d.toFixed(0)).join(', ') : 'none'}`
		);
		expect(long).toEqual([]);
		expect(gap).toBeLessThan(100);
	});

	test('Ctrl+Space, Ctrl+Left and Ctrl+Right work while typing in a text field', async ({
		page
	}) => {
		await open(page);
		await ready(page);
		// A text field in the details sheet, where Listen will play heard details.
		await page.getByRole('button', { name: 'Details', exact: true }).click();
		const field = page.getByRole('textbox', { name: 'Title' });
		await field.click();
		await page.keyboard.press('End');
		await page.keyboard.type(' x');
		const typed = await field.inputValue();
		const playing = () => page.evaluate(() => window.__ssPlayer?.playing);
		await page.keyboard.press('Control+Space');
		await expect.poll(playing).toBe(true);
		await page.keyboard.press('Control+Space');
		await expect.poll(playing).toBe(false);
		const at = await page.evaluate(() => window.__ssPlayer?.position ?? -1);
		await page.keyboard.press('Control+ArrowRight');
		await page.keyboard.press('Control+ArrowRight');
		await page.keyboard.press('Control+ArrowLeft');
		await expect
			.poll(() => page.evaluate(() => window.__ssPlayer?.position ?? -1))
			.toBeCloseTo(at + 10, 1);
		// The field kept its text and its focus.
		await expect(field).toBeFocused();
		await expect(field).toHaveValue(typed);
	});

	test('the media keys play, pause, skip and seek', async ({ page }) => {
		await recordMediaKeys(page);
		await open(page);
		await ready(page);
		await unlock(page);
		const press = (action: string, details: Record<string, number> = {}) =>
			page.evaluate(
				([a, d]) => {
					const keys = (
						window as unknown as { __mediaKeys: Record<string, MediaSessionActionHandler | null> }
					).__mediaKeys;
					keys[a]?.({ action: a as MediaSessionAction, ...d });
				},
				[action, details] as const
			);
		const position = () => page.evaluate(() => window.__ssPlayer?.position ?? -1);
		const state = () => page.evaluate(() => navigator.mediaSession.playbackState);

		await press('play');
		await expect(bar(page).getByRole('button', { name: 'Pause' })).toBeVisible();
		await expect.poll(state).toBe('playing');
		await press('pause');
		await expect(bar(page).getByRole('button', { name: 'Play' })).toBeVisible();
		await expect.poll(state).toBe('paused');
		await press('seekto', { seekTime: 40 });
		await expect.poll(position).toBeCloseTo(40, 2);
		await press('seekforward');
		await expect.poll(position).toBeCloseTo(50, 2);
		await press('seekbackward');
		await press('previoustrack');
		await expect.poll(position).toBeCloseTo(30, 2);
		await press('nexttrack');
		await expect.poll(position).toBeCloseTo(40, 2);
		expect(await page.evaluate(() => navigator.mediaSession.metadata?.title)).toBeTruthy();
	});

	test('F6 reaches the player', async ({ page }) => {
		await open(page);
		await ready(page);
		await bar(page).getByRole('button', { name: 'Play' }).focus();
		await page.keyboard.press('F6');
		await expect(bar(page).getByRole('button', { name: 'Play' })).not.toBeFocused();
		for (let i = 0; i < 4; i++) {
			if (
				await bar(page)
					.getByRole('button', { name: 'Back 10 seconds' })
					.evaluate((el) => el === document.activeElement)
			)
				break;
			await page.keyboard.press('F6');
		}
		await expect(bar(page).getByRole('button', { name: 'Back 10 seconds' })).toBeFocused();
	});
});
