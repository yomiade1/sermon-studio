/**
 * The one player: what is loaded, where it is, and how it plays. The
 * transport bar, the waveform, the transcript and every Listen button share
 * it, so there is only ever one sound and one position.
 *
 * Times are in seconds, as the media element counts them.
 *
 * - `load(source)` and `clear()` start and stop loading without waiting.
 * - `play()`, `pause()`, `toggle()`, `seek(s)`, `skip(±s)`; speed from 0.75×
 *   to 2×; volume and mute.
 * - `playRange(start, end)`: a preview that stops by itself at `end`.
 * - `onPosition(fn)`: the position about 30 times a second while playing,
 *   and after each seek. It only reads the audio's clock: no layout.
 *
 * The keys (Ctrl+Space, Ctrl+Left, Ctrl+Right) and the media keys are wired
 * by `keys.ts` and `media-session.ts`, which the transport bar turns on.
 */
import { untrack } from 'svelte';
import { mediaEngine, type AudioEngine, type EngineEvent, type EngineFactory } from './engine';
import { mediaUrl, sameSource, type AudioSource } from './source';

/** The speeds offered, slowest first. */
export const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2] as const;
export const MIN_SPEED = 0.75;
export const MAX_SPEED = 2;
/** How far Back and Forward go. */
export const SKIP_SECONDS = 10;
/** Position updates per second while playing. */
export const POSITION_RATE = 30;

export type PlayerStatus = 'empty' | 'loading' | 'ready' | 'missing';

export interface LoadOptions {
	/** What the media keys' overlay shows: the sermon's title. */
	title?: string;
	/** Where to start, in seconds. */
	at?: number;
}

/** A clock that calls back once per frame; tests give their own. */
export interface FrameClock {
	request(fn: (now: number) => void): number;
	cancel(id: number): void;
}

const browserClock: FrameClock = {
	request: (fn) => requestAnimationFrame(fn),
	cancel: (id) => cancelAnimationFrame(id)
};

/** A timer for the end of a preview; tests give their own. */
export interface Timer {
	set(fn: () => void, ms: number): number;
	clear(id: number): void;
}

const browserTimer: Timer = {
	set: (fn, ms) => window.setTimeout(fn, ms),
	clear: (id) => window.clearTimeout(id)
};

export interface PlayerOptions {
	engine?: EngineFactory;
	clock?: FrameClock;
	timer?: Timer;
	/** Turns a source into an address; tests give their own. */
	url?: (source: AudioSource) => Promise<string>;
}

function clamp(value: number, low: number, high: number): number {
	return Math.min(high, Math.max(low, value));
}

export class Player {
	/** The audio loaded, or `null`. */
	source: AudioSource | null = $state.raw(null);
	title = $state('');
	status: PlayerStatus = $state('empty');
	playing = $state(false);
	/** Seconds from the start. */
	position = $state(0);
	/** Seconds, or 0 while not known. */
	duration = $state(0);
	rate = $state(1);
	volume = $state(1);
	muted = $state(false);
	/** Counts the times the position jumped (seeks), for things that follow it. */
	jumps = $state(0);
	/** The range a preview is playing, until it stops. */
	preview: { start: number; end: number } | null = $state.raw(null);

	#options: Required<PlayerOptions>;
	#engine: AudioEngine | null = null;
	#listeners: ((seconds: number) => void)[] = [];
	#frame: number | null = null;
	#lastSent = -Infinity;
	#previewTimer: number | null = null;
	#loads = 0;
	#wanted: number | null = null;

	constructor(options: PlayerOptions = {}) {
		this.#options = {
			engine: options.engine ?? mediaEngine,
			clock: options.clock ?? browserClock,
			timer: options.timer ?? browserTimer,
			url: options.url ?? mediaUrl
		};
	}

	// The public actions read and write the player's state without making
	// the effect that calls them depend on it, so an effect can call them.

	/**
	 * Load `source`. Returns at once; `status` follows. Loading the same
	 * source again only moves to `at`.
	 */
	load(source: AudioSource, options: LoadOptions = {}): void {
		untrack(() => this.#load(source, options));
	}

	/** Let go of the audio. */
	clear(): void {
		untrack(() => this.#clear());
	}

	/** Play from the position. Ends any preview's stop. */
	play(): Promise<void> {
		return untrack(() => this.#play());
	}

	pause(): void {
		untrack(() => this.#pause());
	}

	/** Move to `seconds`, kept inside the audio. Ends a preview. */
	seek(seconds: number): void {
		untrack(() => this.#seekUser(seconds));
	}

	/** Back (negative) or forward by `seconds`. */
	skip(seconds: number): void {
		untrack(() => this.#skip(seconds));
	}

	/** Between 0.75x and 2x. */
	setRate(rate: number): void {
		untrack(() => this.#setRate(rate));
	}

	/** Between 0 and 1. */
	setVolume(volume: number): void {
		untrack(() => this.#setVolume(volume));
	}

	setMuted(muted: boolean): void {
		untrack(() => this.#setMuted(muted));
	}

	/**
	 * Play `start` to `end` and stop there by itself, as Listen does. A seek
	 * or Play in the meantime ends the preview and playing carries on.
	 */
	playRange(start: number, end: number): Promise<void> {
		return untrack(() => this.#playRange(start, end));
	}

	/** The engine, made on first use so nothing is built before it is needed. */
	get #audio(): AudioEngine {
		this.#engine ??= this.#options.engine((event) => this.#onEngine(event));
		return this.#engine;
	}

	/** The sound on its way out, once playing has started; for meters and tests. */
	get output(): AudioNode | null {
		return this.#engine?.output ?? null;
	}

	#load(source: AudioSource, options: LoadOptions): void {
		if (options.title !== undefined) this.title = options.title;
		if (sameSource(this.source, source) && this.status !== 'missing') {
			if (options.at !== undefined) this.#seekUser(options.at);
			return;
		}
		this.#stopPreview();
		this.#stopClock();
		this.source = source;
		this.status = 'loading';
		this.playing = false;
		this.position = options.at ?? 0;
		this.duration = 0;
		this.#wanted = options.at ?? null;
		const mine = ++this.#loads;
		void this.#options.url(source).then(
			(url) => {
				if (mine !== this.#loads) return;
				const audio = this.#audio;
				audio.load(url);
				audio.rate = this.rate;
				audio.volume = this.muted ? 0 : this.volume;
			},
			() => {
				if (mine === this.#loads) this.status = 'missing';
			}
		);
	}

	#clear(): void {
		++this.#loads;
		this.#stopPreview();
		this.#stopClock();
		this.#engine?.load(null);
		this.source = null;
		this.title = '';
		this.status = 'empty';
		this.playing = false;
		this.position = 0;
		this.duration = 0;
		this.#wanted = null;
		this.#send(0);
	}

	async #play(): Promise<void> {
		this.#stopPreview();
		await this.#start();
	}

	async #start(): Promise<void> {
		if (!this.#engine || this.status === 'empty' || this.status === 'missing') return;
		if (this.duration > 0 && this.position >= this.duration - 0.05) this.#seek(0);
		try {
			await this.#engine.play();
		} catch {
			// Refused (no audio yet, or the browser said no); the state follows the engine.
			this.playing = !this.#engine.paused;
		}
	}

	#pause(): void {
		this.#stopPreview();
		this.#engine?.pause();
	}

	/** Pause if playing, otherwise play. */
	toggle(): Promise<void> {
		if (untrack(() => this.playing)) {
			this.pause();
			return Promise.resolve();
		}
		return this.play();
	}

	#seekUser(seconds: number): void {
		this.#stopPreview();
		this.#seek(seconds);
	}

	#seek(seconds: number): void {
		const end = this.duration > 0 ? this.duration : Infinity;
		const to = clamp(Number.isFinite(seconds) ? seconds : 0, 0, end);
		this.position = to;
		this.jumps++;
		if (this.#engine && this.status !== 'loading') this.#engine.time = to;
		else this.#wanted = to;
		this.#send(to);
	}

	#skip(seconds: number): void {
		this.#seekUser(this.#now() + seconds);
	}

	#setRate(rate: number): void {
		this.rate = clamp(Number.isFinite(rate) ? rate : 1, MIN_SPEED, MAX_SPEED);
		if (this.#engine) this.#engine.rate = this.rate;
		this.#schedulePreviewEnd();
	}

	#setVolume(volume: number): void {
		this.volume = clamp(Number.isFinite(volume) ? volume : 1, 0, 1);
		if (this.volume > 0) this.muted = false;
		if (this.#engine) this.#engine.volume = this.muted ? 0 : this.volume;
	}

	#setMuted(muted: boolean): void {
		this.muted = muted;
		if (this.#engine) this.#engine.volume = muted ? 0 : this.volume;
	}

	async #playRange(start: number, end: number): Promise<void> {
		if (!(end > start)) return;
		this.#stopPreview();
		this.#seek(start);
		this.preview = { start: this.position, end };
		this.#schedulePreviewEnd();
		await this.#start();
	}

	/**
	 * Call `fn` with the position about 30 times a second while playing, and
	 * after every seek. Returns the way to stop. `fn` must not read layout.
	 */
	onPosition(fn: (seconds: number) => void): () => void {
		this.#listeners.push(fn);
		return () => {
			this.#listeners = this.#listeners.filter((f) => f !== fn);
		};
	}

	/** Let go of everything; for tests and closing the app. */
	destroy(): void {
		this.clear();
		this.#engine?.destroy();
		this.#engine = null;
		this.#listeners = [];
	}

	#now(): number {
		return this.#engine && this.status === 'ready' ? this.#engine.time : this.position;
	}

	#send(seconds: number): void {
		for (const fn of this.#listeners) fn(seconds);
	}

	#onEngine(event: EngineEvent): void {
		const audio = this.#engine;
		if (!audio || !this.source) return;
		switch (event) {
			case 'loading':
				this.status = 'loading';
				break;
			case 'duration':
				this.duration = audio.duration;
				this.#applyWanted();
				break;
			case 'ready':
				this.status = 'ready';
				this.duration = audio.duration;
				this.#applyWanted();
				break;
			case 'error':
				this.status = 'missing';
				this.playing = false;
				this.#stopClock();
				break;
			case 'play':
				this.playing = true;
				this.#startClock();
				break;
			case 'pause':
			case 'ended':
				this.playing = false;
				this.#stopClock();
				this.position = audio.time;
				this.#send(this.position);
				if (event === 'ended') this.#stopPreview();
				break;
			case 'seeked':
				this.position = audio.time;
				this.#schedulePreviewEnd();
				break;
			case 'waiting':
				break;
		}
	}

	/** A seek asked for before the audio could take it. */
	#applyWanted(): void {
		const audio = this.#engine;
		if (this.#wanted === null || !audio || audio.duration <= 0) return;
		const to = clamp(this.#wanted, 0, audio.duration);
		this.#wanted = null;
		audio.time = to;
		this.position = to;
	}

	#startClock(): void {
		if (this.#frame !== null) return;
		const { clock } = this.#options;
		const interval = 1000 / POSITION_RATE;
		const tick = (now: number) => {
			this.#frame = clock.request(tick);
			// A frame or two early is fine: at 60 frames a second, every other one.
			if (now - this.#lastSent < interval - 4) return;
			this.#lastSent = now;
			const audio = this.#engine;
			if (!audio) return;
			const seconds = audio.time;
			this.position = seconds;
			this.#send(seconds);
			const preview = this.preview;
			if (preview && seconds >= preview.end) this.#endPreview();
		};
		this.#frame = clock.request(tick);
	}

	#stopClock(): void {
		if (this.#frame === null) return;
		this.#options.clock.cancel(this.#frame);
		this.#frame = null;
	}

	/** Sets the timer for the preview's end from where playback is now. */
	#schedulePreviewEnd(): void {
		const preview = this.preview;
		if (this.#previewTimer !== null) this.#options.timer.clear(this.#previewTimer);
		this.#previewTimer = null;
		if (!preview) return;
		const left = Math.max(0, (preview.end - this.#now()) / this.rate) * 1000;
		this.#previewTimer = this.#options.timer.set(() => {
			this.#previewTimer = null;
			const audio = this.#engine;
			// The timer can fire a little early; wait for the rest.
			if (audio && this.preview && audio.time < this.preview.end - 0.002 && !audio.paused) {
				this.#schedulePreviewEnd();
				return;
			}
			this.#endPreview();
		}, left);
	}

	#endPreview(): void {
		if (!this.preview) return;
		this.#engine?.pause();
		this.#stopPreview();
	}

	#stopPreview(): void {
		if (this.#previewTimer !== null) this.#options.timer.clear(this.#previewTimer);
		this.#previewTimer = null;
		this.preview = null;
	}
}

/** The app's one player. */
export const player = new Player();

declare global {
	interface Window {
		/** The player, in a browser test build only. */
		__ssPlayer?: Player;
	}
}

if (import.meta.env.VITE_SS_MOCK === '1' && typeof window !== 'undefined') {
	window.__ssPlayer = player;
}
