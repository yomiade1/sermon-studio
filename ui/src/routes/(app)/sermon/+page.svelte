<script lang="ts">
	// One sermon's page: `/sermon?id=…`, and `&at=12:34` when opened from a
	// line a search found. The workspace (Phase 3) will grow from here; until
	// it does, the page shows the shared player with the service's audio.
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import SermonPage from '#lib/activity/SermonPage.svelte';
	import { player, TransportBar } from '#lib/player/index.js';

	const id = $derived(page.url.searchParams.get('id') ?? '');
	const at = $derived(page.url.searchParams.get('at'));

	$effect(() => {
		if (id) player.load({ project: id, kind: 'service' });
		return () => player.clear();
	});
</script>

<svelte:head>
	<title>Sermon Studio</title>
</svelte:head>

{#key id}
	<SermonPage {id} {at} onback={() => void goto(resolve('/(app)'))} />
{/key}
<TransportBar />
