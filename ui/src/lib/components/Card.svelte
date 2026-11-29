<!--
  Card: a group of related content on a surface with a hairline border.
  With a title it becomes a named region (a <section> labelled by its heading),
  so screen-reader users can find it. Choose the heading level that fits the page.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		title?: string;
		level?: 2 | 3 | 4;
		/** Buttons on the right of the heading. */
		actions?: Snippet;
		children: Snippet;
	}

	let { title, level = 2, actions, children }: Props = $props();

	const id = $props.id();
</script>

{#if title}
	<section class="card" aria-labelledby="{id}-title">
		<div class="head">
			<svelte:element this={`h${level}`} id="{id}-title">{title}</svelte:element>
			{#if actions}<div class="actions">{@render actions()}</div>{/if}
		</div>
		{@render children()}
	</section>
{:else}
	<div class="card">{@render children()}</div>
{/if}

<style>
	.card {
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
		padding: var(--space-4) var(--space-5);
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		color: var(--text);
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.head > :global(:is(h2, h3, h4)) {
		margin: 0 auto 0 0;
		font: 600 var(--fs-base) var(--font-ui);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
	}
</style>
