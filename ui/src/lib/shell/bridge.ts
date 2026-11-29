/**
 * The shell's way to the core: the generated commands and events, and whether
 * there is a core to talk to.
 *
 * In the app the core is Tauri. In a browser test build (`VITE_SS_MOCK=1`) a
 * mock core from `mock.ts` answers instead; it is left out of every other build.
 */
import { isTauri } from '@tauri-apps/api/core';

export { commands, events } from '../bindings';
export type * from '../bindings';

let mocked = false;

/** Install the mock core in a browser test build. Does nothing otherwise. */
export async function connect(): Promise<void> {
	if (import.meta.env.VITE_SS_MOCK === '1' && !isTauri() && !mocked) {
		const mock = await import('./mock');
		mock.install();
		mocked = true;
	}
}

/** Whether a core answers: the app, or the mock in a test build. */
export function connected(): boolean {
	return isTauri() || mocked;
}
