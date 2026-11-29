<!--
  A list of ListRow items on a card surface. Name it with `label`, such as the
  month heading it sits under.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		label: string;
		children: Snippet;
	}

	let { label, children }: Props = $props();
</script>

<ul class="list" aria-label={label}>
	{@render children()}
</ul>

<style>
	.list {
		margin: 0;
		padding: 0;
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
		overflow: hidden;
	}
	.list:has(:global([role='menu'])) {
		overflow: visible;
	}
</style>
