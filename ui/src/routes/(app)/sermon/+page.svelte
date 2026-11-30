<script lang="ts">
	// One sermon's page: `/sermon?id=…`, and `&at=12:34` when opened from a
	// line a search found. The workspace (Phase 3) will grow from here.
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import SermonPage from '#lib/activity/SermonPage.svelte';

	const id = $derived(page.url.searchParams.get('id') ?? '');
	const at = $derived(page.url.searchParams.get('at'));
</script>

<svelte:head>
	<title>Sermon Studio</title>
</svelte:head>

{#key id}
	<SermonPage {id} {at} onback={() => void goto(resolve('/(app)'))} />
{/key}
