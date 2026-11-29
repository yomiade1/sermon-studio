/**
 * In-page measurement for the editor spike. Both pages install the same probe on
 * `window.spike`, and `spike-editor.e2e.ts` drives it through Playwright.
 *
 * Keystroke latency is measured from the keydown event's timestamp to the first task after
 * the next frame (a requestAnimationFrame callback, then a message posted from it, which
 * runs after that frame is painted). The Event Timing API is recorded beside it as a check:
 * it reports only events of 16 ms or more, so every entry is a budget miss.
 */

export interface Stats {
	/** Keydowns and composition updates seen. */
	keys: number;
	/** Keydown (or composition update) to next paint, in milliseconds, sorted. */
	latencies: number[];
	/** Event Timing entries of 16 ms or more (keydown, keypress, input, keyup). */
	slowEvents: { name: string; duration: number }[];
	/** Long tasks (over 50 ms). */
	longTasks: number[];
	/** Long animation frames: duration and blocking duration. */
	longFrames: { duration: number; blocking: number }[];
	/** Time between animation frames while recording, sorted. */
	frameGaps: number[];
	/** Highlight moves made by the 10 Hz playback while recording. */
	moves: number;
}

export interface SaveLog {
	/** Transactions (CodeMirror) or input events (fallback) that changed text. */
	transactions: number;
	/** Cue rows written in total. */
	cueRows: number;
	/** Cue rows written by the most recent change. */
	lastCues: number[];
	/** Most rows any one change wrote. */
	maxRowsPerChange: number;
}

export interface SpikeProbe {
	kind: 'codemirror' | 'fallback';
	ready: boolean;
	cues: number;
	/** Navigation start to the editor's first painted frame, ms. */
	loadMs: number;
	/** Building the document and the editor, ms (part of loadMs). */
	buildMs: number;
	saves: SaveLog;
	start(): void;
	stop(): Stats;
	/** Start the 10 Hz playback at `t` seconds. */
	play(t: number, follow: boolean): void;
	pause(): void;
	/** Put the caret at the end of cue `i` and focus the editor. */
	focusCue(i: number): Promise<void>;
	textOf(i: number): string;
	/** The cue that holds the spoken-word highlight, or -1. */
	nowCue(): number;
	/** Scroll position helpers for the scroll test. */
	scroller(): HTMLElement;
}

declare global {
	interface Window {
		spike?: SpikeProbe;
	}
}

interface AnimationFrameEntry extends PerformanceEntry {
	blockingDuration: number;
}

export function newSaveLog(): SaveLog {
	return { transactions: 0, cueRows: 0, lastCues: [], maxRowsPerChange: 0 };
}

export function recordSave(log: SaveLog, cues: number[]): void {
	log.transactions += 1;
	log.cueRows += cues.length;
	log.lastCues = cues;
	log.maxRowsPerChange = Math.max(log.maxRowsPerChange, cues.length);
}

/** A recorder for keystroke latency, long tasks, long frames and frame gaps. */
export function recorder() {
	let on = false;
	let stats: Stats = empty();
	let lastFrame = 0;
	const observers: PerformanceObserver[] = [];

	function empty(): Stats {
		return {
			keys: 0,
			latencies: [],
			slowEvents: [],
			longTasks: [],
			longFrames: [],
			frameGaps: [],
			moves: 0
		};
	}

	function onKey(e: Event) {
		if (!on) return;
		const t0 = e.timeStamp;
		stats.keys += 1;
		requestAnimationFrame(() => {
			const ch = new MessageChannel();
			ch.port1.onmessage = () => {
				stats.latencies.push(performance.now() - t0);
				ch.port1.close();
			};
			ch.port2.postMessage(0);
		});
	}
	window.addEventListener('keydown', onKey, true);
	// Input method editors send composition events, not keys.
	window.addEventListener('compositionupdate', onKey, true);

	function frame(now: number) {
		if (!on) return;
		if (lastFrame) stats.frameGaps.push(now - lastFrame);
		lastFrame = now;
		requestAnimationFrame(frame);
	}

	function observe(type: string, fn: (list: PerformanceObserverEntryList) => void, extra = {}) {
		if (!PerformanceObserver.supportedEntryTypes.includes(type)) return;
		const o = new PerformanceObserver(fn);
		o.observe({ type, buffered: false, ...extra });
		observers.push(o);
	}

	return {
		start() {
			stats = empty();
			on = true;
			lastFrame = 0;
			requestAnimationFrame(frame);
			observe('longtask', (l) => {
				for (const e of l.getEntries()) stats.longTasks.push(e.duration);
			});
			observe('long-animation-frame', (l) => {
				for (const e of l.getEntries()) {
					const f = e as AnimationFrameEntry;
					stats.longFrames.push({ duration: f.duration, blocking: f.blockingDuration });
				}
			});
			observe(
				'event',
				(l) => {
					for (const e of l.getEntries()) {
						if (/^key|^input|^beforeinput|^composition/.test(e.name))
							stats.slowEvents.push({ name: e.name, duration: e.duration });
					}
				},
				{ durationThreshold: 16 }
			);
		},
		moved() {
			if (on) stats.moves += 1;
		},
		stop(): Stats {
			on = false;
			for (const o of observers.splice(0)) {
				o.disconnect();
			}
			const out = stats;
			out.latencies.sort((a, b) => a - b);
			out.frameGaps.sort((a, b) => a - b);
			return out;
		}
	};
}

/** Resolve after the next frame has been painted. */
export function afterPaint(): Promise<void> {
	return new Promise((resolve) => {
		requestAnimationFrame(() => {
			const ch = new MessageChannel();
			ch.port1.onmessage = () => {
				ch.port1.close();
				resolve();
			};
			ch.port2.postMessage(0);
		});
	});
}

/** Apply ?theme=light|dark&contrast=more from the address, as the gallery does. */
export function applyLook(): void {
	const p = new URLSearchParams(location.search);
	const root = document.documentElement;
	const theme = p.get('theme');
	if (theme === 'light' || theme === 'dark') root.dataset.theme = theme;
	if (p.get('contrast') === 'more') root.dataset.contrast = 'more';
}
