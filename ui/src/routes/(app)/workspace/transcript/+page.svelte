<script lang="ts">
	// The Transcript step. P3-05 builds the editor here
	// (`transcript/editor/`); `at` is the time a search found a line at.
	import { page } from '$app/state';
	import StepPage from '#lib/workspace/StepPage.svelte';

	const at = $derived(page.url.searchParams.get('at'));
</script>

<StepPage page="transcript">
	Read and correct the text. This page comes in the next version.
	{#if at}It will open at {at}, where the words you searched for were said.{/if}
</StepPage>
