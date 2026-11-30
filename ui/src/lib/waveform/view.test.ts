import { describe, expect, it } from 'vitest';
import { PeakCache, TILE } from './peaks';
import { makePeaks, SERVICE_MS, sliceFrom, syntheticLoader } from './synthetic';
import { clock, spoken } from './time';
import { levelFor, pan, reveal, setView, showBounds, timeToX, whole, xToTime, zoom } from './view';

const D = 90 * 60_000;

describe('the view', () => {
	it('zooms about the playhead when it is in view, else the middle', () => {
		const v = whole(D);
		expect(zoom(v, 2, 30 * 60_000, D)).toEqual({ startMs: 7.5 * 60_000, endMs: 52.5 * 60_000 });
		const narrow = { startMs: 0, endMs: 10 * 60_000 };
		expect(zoom(narrow, 2, 50 * 60_000, D)).toEqual({ startMs: 2.5 * 60_000, endMs: 7.5 * 60_000 });
		expect(zoom(v, 0.5, 0, D)).toEqual(v);
	});

	it('never goes narrower than a second or outside the recording', () => {
		expect(setView(5000, 5100, D)).toEqual({ startMs: 5000, endMs: 6000 });
		expect(setView(-50, 1000, D)).toEqual({ startMs: 0, endMs: 1050 });
		expect(setView(D - 10, D + 990, D)).toEqual({ startMs: D - 1000, endMs: D });
		expect(setView(0, 100, 500)).toEqual({ startMs: 0, endMs: 500 });
	});

	it('pans half a screen; whole service; shows the sermon with a tenth either side', () => {
		const v = { startMs: 10 * 60_000, endMs: 20 * 60_000 };
		expect(pan(v, -1, D)).toEqual({ startMs: 5 * 60_000, endMs: 15 * 60_000 });
		expect(pan(v, 1, D)).toEqual({ startMs: 15 * 60_000, endMs: 25 * 60_000 });
		expect(pan({ startMs: 0, endMs: 600 }, -1, D)).toEqual({ startMs: 0, endMs: 1000 });
		expect(whole(D)).toEqual({ startMs: 0, endMs: D });
		expect(showBounds({ startMs: 20 * 60_000, endMs: 70 * 60_000 }, D)).toEqual({
			startMs: 15 * 60_000,
			endMs: 75 * 60_000
		});
		expect(showBounds({ startMs: 1000, endMs: 3000 }, D)).toEqual({ startMs: 0, endMs: 4000 });
	});

	it('brings a time into view, centred, only when it is out of view', () => {
		const v = { startMs: 0, endMs: 60_000 };
		expect(reveal(v, 30_000, D)).toBe(v);
		expect(reveal(v, 300_000, D)).toEqual({ startMs: 270_000, endMs: 330_000 });
	});

	it('maps times to pixels and back', () => {
		const v = { startMs: 1000, endMs: 11_000 };
		expect(timeToX(6000, v, 500)).toBe(250);
		expect(xToTime(250, v, 500)).toBe(6000);
		expect(xToTime(-20, v, 500)).toBe(1000);
		expect(xToTime(900, v, 500)).toBe(11_000);
	});

	it('chooses the coarsest peak level that still gives each bar a whole bin', () => {
		expect(levelFor(whole(D), 300)).toBe(10_000);
		expect(levelFor({ startMs: 0, endMs: 10 * 60_000 }, 300)).toBe(1000);
		expect(levelFor({ startMs: 0, endMs: 60_000 }, 300)).toBe(100);
		expect(levelFor({ startMs: 0, endMs: 2000 }, 300)).toBe(10);
	});
});

describe('the peak cache', () => {
	it('draws coarse bars at once and finer ones when they come', async () => {
		let changed = 0;
		const asked: [number, number, number][] = [];
		const answer = sliceFrom(makePeaks());
		const cache = new PeakCache(
			(binMs, from, to) => {
				asked.push([binMs, from, to]);
				return Promise.resolve(answer(binMs, from, to));
			},
			() => changed++
		);
		cache.want(10_000, 0, SERVICE_MS);
		await Promise.resolve();
		await Promise.resolve();
		expect(changed).toBe(1);
		expect(asked).toEqual([[10_000, 0, TILE * 10_000]]);
		const coarse = cache.bars(10_000, 0, SERVICE_MS, 300);
		expect(coarse.every((v) => v > 0 && v <= 1)).toBe(true);

		// Zoomed in: the finer level is not here yet, so the coarse one is drawn.
		const fine = cache.bars(100, 0, 60_000, 300);
		expect(fine.every((v) => v > 0)).toBe(true);
		cache.want(100, 0, 60_000);
		cache.want(100, 0, 60_000);
		expect(asked.length).toBe(2);
		await new Promise((r) => setTimeout(r, 0));
		expect(cache.bars(100, 0, 60_000, 300)).not.toEqual(fine);
		// Already here: nothing more is asked.
		cache.want(100, 1000, 50_000);
		expect(asked.length).toBe(2);
	});

	it('asks for the level the core has after it answers with another', async () => {
		const asked: number[] = [];
		const answer = sliceFrom(makePeaks());
		const cache = new PeakCache(
			(binMs, from, to) => {
				asked.push(binMs);
				return Promise.resolve(answer(binMs, from, to));
			},
			() => {}
		);
		cache.want(10, 0, 2000);
		await new Promise((r) => setTimeout(r, 0));
		expect(cache.served(10)).toBe(100);
		// The first answer held only part of a 100 ms tile; the whole tile comes once.
		cache.want(10, 0, 2000);
		cache.want(10, 0, 2000);
		expect(asked).toEqual([10, 10]);
		await new Promise((r) => setTimeout(r, 0));
		cache.want(10, 0, 2000);
		expect(asked).toEqual([10, 10]);
		// A later stretch is asked for in the tiles of the level the core holds.
		cache.want(10, 600_000, 602_000);
		expect(asked).toEqual([10, 10, 10]);
		await new Promise((r) => setTimeout(r, 0));
		expect(cache.bars(10, 600_000, 602_000, 20).every((v) => v > 0)).toBe(true);
	});

	it('says when there are no peaks yet or they could not be read, and stops asking', async () => {
		let calls = 0;
		const none = new PeakCache(
			() => (calls++, Promise.resolve(null)),
			() => {}
		);
		none.want(100, 0, 1000);
		await new Promise((r) => setTimeout(r, 0));
		expect(none.empty).toBe(true);
		none.want(100, 0, 1000);
		expect(calls).toBe(1);

		const broken = new PeakCache(
			() => Promise.reject(new Error('The waveform could not be read.')),
			() => {}
		);
		broken.want(100, 0, 1000);
		await new Promise((r) => setTimeout(r, 0));
		expect(broken.failed).toBe('The waveform could not be read.');
		expect(broken.bars(100, 0, 1000, 10).every((v) => v === 0)).toBe(true);
	});

	it('the made-up loader answers like the core, never more than a tile', async () => {
		const s = await syntheticLoader()(100, 0, SERVICE_MS);
		expect(s?.binMs).toBe(100);
		expect(s?.values.length).toBe(TILE);
		expect(s?.totalBins).toBe(54_000);
	});
});

describe('times', () => {
	it('shows 1.1.1’s clock, with tenths when asked', () => {
		expect(clock(0)).toBe('0:00');
		expect(clock(2_320_000)).toBe('38:40');
		expect(clock(4_445_000)).toBe('1:14:05');
		expect(clock(2_320_500, true)).toBe('38:40.5');
		expect(clock(-5)).toBe('0:00');
	});

	it('speaks times in words, with tenths when there are any', () => {
		expect(spoken(0)).toBe('0 seconds');
		expect(spoken(1000)).toBe('1 second');
		expect(spoken(61_000)).toBe('1 minute 1 second');
		expect(spoken(2_320_000)).toBe('38 minutes 40 seconds');
		expect(spoken(3_605_500)).toBe('1 hour 0 minutes 5.5 seconds');
		expect(spoken(2_320_100)).toBe('38 minutes 40.1 seconds');
	});
});
