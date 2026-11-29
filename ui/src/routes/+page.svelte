<script lang="ts">
	// A placeholder start page that proves the typed bridge works both ways: it calls the
	// `ping` command and listens for the `pingReceived` event. The app shell (P1-08)
	// replaces it.
	import { onMount } from 'svelte';
	import { isTauri } from '@tauri-apps/api/core';
	import { commands, events } from '#lib/bindings.js';

	const inApp = isTauri();
	let reply = $state('');
	let eventsSeen = $state(0);

	onMount(() => {
		if (!inApp) return;
		const unlisten = events.pingReceived.listen(() => {
			eventsSeen += 1;
		});
		return () => {
			void unlisten.then((stop) => stop());
		};
	});

	async function sendTest() {
		const result = await commands.ping('Hello from the interface');
		reply =
			result.status === 'ok'
				? `Reply ${result.data.sequence}: ${result.data.reply}`
				: `The app could not answer (${result.error.kind}).`;
	}
</script>

<main>
	<h1>Sermon Studio</h1>
	{#if inApp}
		<button type="button" onclick={sendTest}>Send a test message</button>
		<p aria-live="polite">{reply}</p>
		<p>Messages heard back: {eventsSeen}</p>
	{:else}
		<p>Open this page from the Sermon Studio app.</p>
	{/if}
</main>
