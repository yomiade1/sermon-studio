/**
 * Peaks the waveform has fetched, by level, and the loudest value under each
 * bar.
 *
 * The core answers `peaks_get` with at most `TILE` bins, so the cache asks in
 * tiles of that many bins and remembers which it has. A level the core does
 * not hold is answered with another (finer levels than the file holds come
 * back at 100 ms); the cache remembers that and asks for that level next time.
 * While a tile is on its way, bars are drawn from a coarser level already
 * here, so zooming never shows a blank.
 */
import type { PeakSlice } from '../bindings';

export type { PeakSlice };

/** Fetches peaks: the bins of about `binMs` covering `fromMs` to `toMs`, or null when there are none yet. */
export type PeakLoader = (binMs: number, fromMs: number, toMs: number) => Promise<PeakSlice | null>;

/** Bins per request: the core's cap. */
export const TILE = 4096;

const UNKNOWN = -1;

interface Level {
	binMs: number;
	/** 0 to 255, or -1 where not fetched yet. */
	values: Int16Array;
	/** Tiles asked for (pending or here). */
	asked: Set<number>;
}

export class PeakCache {
	#load: PeakLoader;
	#levels = new Map<number, Level>();
	/** Level asked for → level the core answered with. */
	#served = new Map<number, number>();
	#pending = new Set<string>();
	#onchange: () => void;
	/** Set once the core says there are no peaks yet. */
	empty = false;
	/** Set when the core could not read the peaks. */
	failed: string | null = null;

	constructor(load: PeakLoader, onchange: () => void) {
		this.#load = load;
		this.#onchange = onchange;
	}

	/** The level actually used for `binMs`. */
	served(binMs: number): number {
		return this.#served.get(binMs) ?? binMs;
	}

	/** Fetch whatever of `fromMs`..`toMs` at `binMs` is not here yet. */
	want(binMs: number, fromMs: number, toMs: number): void {
		// Nothing to fetch until the page asks again (`retry`).
		if (this.empty || this.failed) return;
		const level = this.served(binMs);
		const tileMs = TILE * level;
		const first = Math.max(0, Math.floor(fromMs / tileMs));
		const last = Math.max(first, Math.floor(Math.max(fromMs, toMs - 1) / tileMs));
		const have = this.#levels.get(level);
		const total = have ? Math.ceil(have.values.length / TILE) : Infinity;
		for (let tile = first; tile <= last && tile < total; tile++) {
			if (have?.asked.has(tile)) continue;
			const key = `${binMs}:${tile}`;
			if (this.#pending.has(key)) continue;
			this.#pending.add(key);
			have?.asked.add(tile);
			void this.#fetch(binMs, tile * tileMs, (tile + 1) * tileMs, key);
		}
	}

	async #fetch(binMs: number, fromMs: number, toMs: number, key: string) {
		let slice: PeakSlice | null;
		try {
			slice = await this.#load(binMs, fromMs, toMs);
		} catch (error) {
			this.#pending.delete(key);
			this.failed =
				error instanceof Error && error.message ? error.message : 'The waveform could not be read.';
			this.#onchange();
			return;
		}
		this.#pending.delete(key);
		if (!slice) {
			this.empty = true;
			this.#onchange();
			return;
		}
		this.empty = false;
		this.failed = null;
		this.#served.set(binMs, slice.binMs);
		this.put(slice);
		this.#onchange();
	}

	/** Keep a slice the core sent. */
	put(slice: PeakSlice): void {
		let level = this.#levels.get(slice.binMs);
		if (!level || level.values.length !== slice.totalBins) {
			level = {
				binMs: slice.binMs,
				values: new Int16Array(slice.totalBins).fill(UNKNOWN),
				asked: new Set()
			};
			this.#levels.set(slice.binMs, level);
		}
		const end = Math.min(level.values.length, slice.firstBin + slice.values.length);
		for (let i = slice.firstBin; i < end; i++) level.values[i] = slice.values[i - slice.firstBin];
		// A tile counts as here only when the slice covers all of it.
		const total = level.values.length;
		for (let t = Math.ceil(slice.firstBin / TILE); t * TILE < end; t++) {
			if (Math.min(total, (t + 1) * TILE) <= end) level.asked.add(t);
		}
	}

	/** Ask the core again: after it had no peaks, or could not read them. */
	retry(): void {
		this.empty = false;
		this.failed = null;
		for (const level of this.#levels.values()) {
			level.asked.clear();
			for (let t = 0; t * TILE < level.values.length; t++) {
				const slice = level.values.subarray(t * TILE, (t + 1) * TILE);
				if (!slice.includes(UNKNOWN)) level.asked.add(t);
			}
		}
		this.#onchange();
	}

	/**
	 * The loudest value (0 to 1) of each of `bars` equal stretches from
	 * `fromMs` to `toMs`, at `binMs` or, where that is not here yet, the
	 * nearest coarser level that is. Bars past the end of the recording are 0.
	 */
	bars(
		binMs: number,
		fromMs: number,
		toMs: number,
		bars: number,
		out?: Float32Array
	): Float32Array {
		const result = out && out.length === bars ? out.fill(0) : new Float32Array(bars);
		const levels = [...this.#levels.values()]
			.filter((l) => l.binMs >= this.served(binMs))
			.sort((a, b) => a.binMs - b.binMs);
		if (!levels.length) return result;
		const per = (toMs - fromMs) / Math.max(1, bars);
		for (let b = 0; b < bars; b++) {
			const a = fromMs + b * per;
			const z = a + per;
			for (const level of levels) {
				const v = peakIn(level, a, z);
				if (v !== UNKNOWN) {
					result[b] = v / 255;
					break;
				}
			}
		}
		return result;
	}
}

/** The loudest bin overlapping `a`..`z` ms, or UNKNOWN if any is missing. */
function peakIn(level: Level, a: number, z: number): number {
	const n = level.values.length;
	const first = Math.floor(a / level.binMs);
	if (first >= n || z <= 0) return 0;
	const last = Math.min(n - 1, Math.max(first, Math.ceil(z / level.binMs) - 1));
	let top = 0;
	for (let i = Math.max(0, first); i <= last; i++) {
		const v = level.values[i];
		if (v === UNKNOWN) return UNKNOWN;
		if (v > top) top = v;
	}
	return top;
}
