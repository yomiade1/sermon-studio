/**
 * Lines and timings: a self-contained side panel for the Transcript page,
 * with Edit lines and timings, Tidy paragraphs and Suggest tidier wording.
 *
 * ```svelte
 * <script>
 *   import { LinesPanel } from '#lib/cues/index.js';
 * </script>
 * <LinesPanel cut={data.cut} target={line} onchanged={(outcome) => reload(outcome)} />
 * ```
 */
export { default as LinesPanel } from './LinesPanel.svelte';
export {
	CuesFlow,
	cues,
	type CuesCommands,
	type CuesOutcome,
	type CuesView,
	type LineAction,
	type LineTarget
} from './cues.svelte';
export { fakeCues, sampleHost, type CuesFakeControl, type CuesHost, type HostLine } from './fake';
export { targetOf } from './target';
export { parseTime, timeText } from './times';
