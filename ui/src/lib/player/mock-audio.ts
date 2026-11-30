/**
 * A synthetic recording for browser tests, made in the page: no real
 * recording is ever in the repository. Only a build with `VITE_SS_MOCK=1`
 * includes it (see `source.ts`).
 *
 * It is a stereo 16-bit WAV, so the browser can seek in it to the sample:
 *
 * - Left: a time code. Each sample's value says when it is: it rises from
 *   0.1 to 0.9 over every {@link TIMECODE_PERIOD} seconds, then starts again.
 *   A test that hears one sample after a seek knows where playback started.
 * - Right: a short click at every whole second ({@link CLICK_SECONDS}), so
 *   the clicks are at known positions and the file is not silent.
 *
 * A project id that starts with `noaudio` gets a file that is not audio, as
 * when the core has no audio for a sermon yet.
 */
import type { AudioSource } from './source';

export const SAMPLE_RATE = 16_000;
export const LENGTH_SECONDS = 90;
export const TIMECODE_PERIOD = 8;
const LOW = 0.1;
const HIGH = 0.9;
/** How long each click lasts. */
export const CLICK_SECONDS = 0.004;

/** The time code's value at `seconds`. */
export function timecodeAt(seconds: number): number {
	const phase = (seconds % TIMECODE_PERIOD) / TIMECODE_PERIOD;
	return LOW + (HIGH - LOW) * phase;
}

/**
 * When a time-code sample `value` was made, taking the period nearest
 * `near` (the time-code repeats).
 */
export function timeOf(value: number, near: number): number {
	const within = ((value - LOW) / (HIGH - LOW)) * TIMECODE_PERIOD;
	const period = Math.round((near - within) / TIMECODE_PERIOD);
	return within + period * TIMECODE_PERIOD;
}

/** Frames made between pauses, so making the file never holds up the page. */
const SLICE = 32_000;

/** The whole synthetic recording as WAV bytes, made a slice at a time. */
export async function synthWav(seconds = LENGTH_SECONDS, rate = SAMPLE_RATE): Promise<ArrayBuffer> {
	const frames = Math.round(seconds * rate);
	const channels = 2;
	const bytes = frames * channels * 2;
	const buffer = new ArrayBuffer(44 + bytes);
	const view = new DataView(buffer);
	const text = (at: number, s: string) => {
		for (let i = 0; i < s.length; i++) view.setUint8(at + i, s.charCodeAt(i));
	};
	text(0, 'RIFF');
	view.setUint32(4, 36 + bytes, true);
	text(8, 'WAVE');
	text(12, 'fmt ');
	view.setUint32(16, 16, true);
	view.setUint16(20, 1, true); // PCM
	view.setUint16(22, channels, true);
	view.setUint32(24, rate, true);
	view.setUint32(28, rate * channels * 2, true);
	view.setUint16(32, channels * 2, true);
	view.setUint16(34, 16, true);
	text(36, 'data');
	view.setUint32(40, bytes, true);
	const samples = new Int16Array(buffer, 44, frames * channels);
	const clickFrames = Math.round(CLICK_SECONDS * rate);
	for (let from = 0; from < frames; from += SLICE) {
		const to = Math.min(frames, from + SLICE);
		for (let f = from; f < to; f++) {
			samples[f * 2] = Math.round(timecodeAt(f / rate) * 32767);
			const intoSecond = f % rate;
			samples[f * 2 + 1] =
				intoSecond < clickFrames
					? Math.round(Math.sin((intoSecond / rate) * 2 * Math.PI * 2000) * 16000)
					: 0;
		}
		await new Promise((done) => setTimeout(done, 0));
	}
	return buffer;
}

let made: Promise<{ good: string; bad: string }> | null = null;

async function make(): Promise<{ good: string; bad: string }> {
	const wav = await synthWav();
	return {
		good: URL.createObjectURL(new Blob([wav], { type: 'audio/wav' })),
		bad: URL.createObjectURL(new Blob(['not audio'], { type: 'audio/wav' }))
	};
}

/** The address of the synthetic recording for `source`. */
export async function mockUrl(source: AudioSource): Promise<string> {
	made ??= make();
	const urls = await made;
	return source.project.startsWith('noaudio') ? urls.bad : urls.good;
}
