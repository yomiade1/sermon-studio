/**
 * Passages to check: a self-contained side panel for the Transcript page.
 *
 * ```svelte
 * <script>
 *   import { PassagesPanel } from '#lib/passages/index.js';
 * </script>
 * <PassagesPanel project={id} cut="cut_1" onshow={(line) => editor.show(line)} />
 * ```
 */
export { default as PassagesPanel } from './PassagesPanel.svelte';
export { PassagesFlow, passages, type Passage, type PassagesView } from './passages.svelte';
export { fakePassages, SAMPLE_LINES, type PassagesCommands } from './fake';
