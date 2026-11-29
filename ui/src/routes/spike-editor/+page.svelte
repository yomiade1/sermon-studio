<!--
  Editor spike (P1-07) start page. Removed at the end of Phase 1 with the rest of this folder.
  The decision is in docs/reference/EDITOR_DECISION.md.
-->
<script lang="ts">
	import '#lib/tokens/tokens.css';
	import '#lib/tokens/base.css';
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { applyLook } from './probe.js';

	onMount(applyLook);
</script>

<svelte:head><title>Editor spike</title></svelte:head>

<main>
	<h1>Editor spike</h1>
	<p>Two ways to edit a 1,500-line transcript, measured side by side.</p>
	<ul>
		<li>
			<a href={resolve('/spike-editor/codemirror')}>
				One CodeMirror editor for the whole transcript
			</a>
		</li>
		<li>
			<a href={resolve('/spike-editor/fallback')}>A list of line editors, one for each caption</a>
		</li>
	</ul>
</main>

<style>
	main {
		max-width: 44rem;
		margin: var(--space-8) auto;
		padding: 0 var(--space-4);
	}
	a {
		color: var(--accent-ink);
	}
</style>
