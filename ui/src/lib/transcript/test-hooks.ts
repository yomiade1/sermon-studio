/**
 * What the Transcript page shows browser tests, as `window.__ssTranscript`:
 * where the caret and the page are, and a way to put the caret on a line.
 * The page sets it only in a build with `VITE_SS_MOCK=1`.
 */
export interface TranscriptTestHooks {
	selection: () => { anchor: number; head: number } | null;
	scrollTop: () => number;
	text: (line: number) => string;
	lines: () => number;
	caretTo: (line: number, end: boolean) => void;
	select: (from: number, to: number) => void;
	lineStart: (line: number) => number;
}

declare global {
	interface Window {
		__ssTranscript?: TranscriptTestHooks;
	}
}
