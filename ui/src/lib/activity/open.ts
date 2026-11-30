/** Going to a sermon, from the Library, Activity or a search. */
import { workspace } from '../workspace/workspace.svelte';

/**
 * Opens sermon `id` in the workspace at its next step, or in the Transcript
 * at time `at` when it was found by a line of its transcript.
 */
export function openSermon(id: string, at?: string | null): Promise<void> {
	return workspace.open(id, at);
}
