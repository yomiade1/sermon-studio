/**
 * The sound side of the player: an audio element that streams the file in
 * range requests (never decoding the whole service into memory), routed
 * through Web Audio for volume, and later for level meters.
 *
 * The element is never put in the page, so nothing it does causes layout.
 * The Web Audio graph is made on the first Play, inside the key press or
 * click that asked for it, as the browser's autoplay rules want.
 *
 * Tests use their own engine with the same shape.
 */

/** What happened in the engine. The player reads its state after each. */
export type EngineEvent =
	'loading' | 'ready' | 'duration' | 'error' | 'play' | 'pause' | 'ended' | 'seeked' | 'waiting';

export interface AudioEngine {
	/** Start loading `url`, or with `null` let go of the audio. */
	load(url: string | null): void;
	play(): Promise<void>;
	pause(): void;
	readonly paused: boolean;
	/** The position, in seconds. Setting it seeks. */
	time: number;
	/** The length in seconds, or 0 while it is not known. */
	readonly duration: number;
	rate: number;
	/** 0 to 1. */
	volume: number;
	/** The sound on its way out, once Play has made the graph. */
	readonly output: AudioNode | null;
	destroy(): void;
}

export type EngineFactory = (onevent: (event: EngineEvent) => void) => AudioEngine;

const EVENTS: [string, EngineEvent][] = [
	['loadstart', 'loading'],
	['loadedmetadata', 'duration'],
	['durationchange', 'duration'],
	['canplay', 'ready'],
	['play', 'play'],
	['pause', 'pause'],
	['ended', 'ended'],
	['seeked', 'seeked'],
	['waiting', 'waiting'],
	['error', 'error']
];

/** The engine for the app and browser tests. */
export const mediaEngine: EngineFactory = (onevent) => {
	const audio = new Audio();
	// The app's audio comes from the ss-media protocol, another origin; Web
	// Audio only hears it when it is fetched with CORS.
	audio.crossOrigin = 'anonymous';
	audio.preload = 'metadata';
	audio.preservesPitch = true;
	let loaded = false;
	let context: AudioContext | null = null;
	let gain: GainNode | null = null;
	let volume = 1;

	const handlers = EVENTS.map(([name, event]) => {
		const handler = () => {
			// Letting go of the audio fires an error with no source; that is not one.
			if (event === 'error' && !loaded) return;
			onevent(event);
		};
		audio.addEventListener(name, handler);
		return [name, handler] as const;
	});

	/** Builds the graph on first use; keeps the element's own volume if it cannot. */
	function graph(): void {
		if (context || typeof AudioContext === 'undefined') return;
		try {
			context = new AudioContext({ latencyHint: 'playback' });
			const source = context.createMediaElementSource(audio);
			gain = context.createGain();
			gain.gain.value = volume;
			source.connect(gain).connect(context.destination);
			audio.volume = 1;
		} catch {
			context = null;
			gain = null;
			audio.volume = volume;
		}
	}

	return {
		load(url) {
			loaded = url !== null;
			if (url === null) {
				audio.pause();
				audio.removeAttribute('src');
			} else {
				audio.src = url;
			}
			// Starts loading the new file, or stops any download of the old one.
			audio.load();
		},
		async play() {
			graph();
			if (context?.state === 'suspended') await context.resume();
			await audio.play();
		},
		pause() {
			audio.pause();
		},
		get paused() {
			return audio.paused;
		},
		get time() {
			return audio.currentTime;
		},
		set time(seconds) {
			audio.currentTime = seconds;
		},
		get duration() {
			return Number.isFinite(audio.duration) ? audio.duration : 0;
		},
		get rate() {
			return audio.playbackRate;
		},
		set rate(rate) {
			audio.playbackRate = rate;
			audio.defaultPlaybackRate = rate;
		},
		get volume() {
			return volume;
		},
		set volume(value) {
			volume = value;
			if (gain && context) gain.gain.setValueAtTime(value, context.currentTime);
			else audio.volume = value;
		},
		get output() {
			return gain;
		},
		destroy() {
			for (const [name, handler] of handlers) audio.removeEventListener(name, handler);
			loaded = false;
			audio.pause();
			audio.removeAttribute('src');
			audio.load();
			void context?.close();
			context = null;
			gain = null;
		}
	};
};
