<!--
  A step's page until the package that builds it lands: its name as the
  page's heading and a note saying what it will do.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Note from '../components/Note.svelte';
	import { PAGE_NAMES, type Page } from './workspace.svelte';

	interface Props {
		page: Page;
		children: Snippet;
	}

	let { page, children }: Props = $props();
</script>

<section class="step" aria-labelledby="step-heading">
	<h2 id="step-heading">{PAGE_NAMES[page]}</h2>
	<Note tone="info">{@render children()}</Note>
</section>

<style>
	.step {
		max-width: 44rem;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	h2 {
		margin: 0;
		font-size: var(--fs-xl);
	}
</style>
