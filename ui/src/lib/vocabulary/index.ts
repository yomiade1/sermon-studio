/**
 * Names and words: a self-contained side panel for the Transcript page.
 *
 * ```svelte
 * <script>
 *   import { VocabularyPanel } from '#lib/vocabulary/index.js';
 * </script>
 * <VocabularyPanel cut={data.cut} onlines={(o) => apply(o)} onwords={() => recheck()} />
 * ```
 */
export { default as VocabularyPanel } from './VocabularyPanel.svelte';
export {
	VocabularyFlow,
	correctionName,
	vocabulary,
	vocabularyRequests,
	type VocabularyHooks
} from './vocabulary.svelte';
export {
	BIBLE_NAMES,
	VOCABULARY_SAMPLE,
	corrected,
	fakeVocabulary,
	sampleLines,
	type VocabularyCommands,
	type VocabularyLines
} from './fake';
