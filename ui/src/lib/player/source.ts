/**
 * Where the player's audio comes from. The interface names the audio by
 * project id and kind; the core finds the file (`src-tauri/src/protocol_media.rs`).
 * No path ever reaches the interface.
 *
 * In a browser test build (`VITE_SS_MOCK=1`, no Tauri) a synthetic recording
 * made in the page stands in (`mock-audio.ts`).
 */
import { convertFileSrc, isTauri } from '@tauri-apps/api/core';

/** The URI scheme the core serves audio on. */
export const MEDIA_SCHEME = 'ss-media';

/** Which audio of which sermon. */
export type AudioSource =
	{ project: string; kind: 'service' } | { project: string; kind: 'sermon'; cut: string };

/** The address's path, each part percent-encoded: `job_1/service`. */
export function mediaPath(source: AudioSource): string {
	const project = encodeURIComponent(source.project);
	return source.kind === 'service'
		? `${project}/service`
		: `${project}/sermon/${encodeURIComponent(source.cut)}`;
}

/** Whether two sources name the same audio. */
export function sameSource(a: AudioSource | null, b: AudioSource | null): boolean {
	return a === b || (!!a && !!b && mediaPath(a) === mediaPath(b));
}

/**
 * The address the audio element loads: `ss-media://localhost/…` on Linux,
 * `http://ss-media.localhost/…` on Windows (Tauri decides which).
 */
export async function mediaUrl(source: AudioSource): Promise<string> {
	if (import.meta.env.VITE_SS_MOCK === '1' && !isTauri()) {
		const mock = await import('./mock-audio');
		return mock.mockUrl(source);
	}
	return convertFileSrc('', MEDIA_SCHEME) + mediaPath(source);
}
