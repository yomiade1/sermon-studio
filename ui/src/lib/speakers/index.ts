/**
 * Speakers: a self-contained side panel for the Transcript page.
 *
 * ```svelte
 * <script>
 *   import { SpeakersPanel } from '#lib/speakers/index.js';
 * </script>
 * <SpeakersPanel project={id} cut="cut_1" />
 * ```
 */
export { default as SpeakersPanel } from './SpeakersPanel.svelte';
export {
	SpeakersFlow,
	speakers,
	PAGE_SIZE,
	type PartView,
	type SpeakersView
} from './speakers.svelte';
export { fakeSpeakers, SAMPLE_DURATION_MS, type SpeakersCommands } from './fake';
export { partTime, readPartTime } from './time';
