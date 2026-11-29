<!--
  A row's "More actions" menu, made only when it may be used. A full Menu in
  every drawn row made scrolling the list slow, so a row shows a plain button
  with the same name and look (no components inside, so it costs almost
  nothing to draw) until the pointer or focus reaches the row (`live`), or the
  button itself is used; then the real Menu takes its place, with focus on it
  if the plain button had it.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Menu from '../components/Menu.svelte';
	import { icons } from '../components/icons';
	import type { MenuItem } from '../components/types';

	interface Props {
		/** The row's id: a row drawn again for another sermon starts plain. */
		id: string;
		label: string;
		/** The menu's items, worked out when the menu is made. */
		items: () => MenuItem[];
		onselect: (id: string) => void;
		/** The pointer or focus is on the row: make the real menu now. */
		live?: boolean;
	}

	let { id, label, items, onselect, live = false }: Props = $props();

	let wokenFor: string | null = $state(null);
	let open = $state(false);
	let wrap: HTMLSpanElement | undefined = $state();
	const real = $derived(live || wokenFor === id);

	/** Makes the real menu, then gives it focus or opens it. */
	async function wake(then: 'focus' | 'open') {
		wokenFor = id;
		await tick();
		const trigger = wrap?.querySelector<HTMLButtonElement>('button[aria-haspopup="menu"]');
		trigger?.focus();
		// The Menu opens on a click, with focus on its first item.
		if (then === 'open') trigger?.click();
	}
</script>

<span class="wrap" bind:this={wrap}>
	{#if real}
		<Menu {label} items={items()} {onselect} size="sm" bind:open />
	{:else}
		<button
			type="button"
			class="plain"
			aria-label={label}
			aria-haspopup="menu"
			aria-expanded="false"
			onfocus={() => void wake('focus')}
			onpointerdown={(e) => {
				e.preventDefault();
				void wake('open');
			}}
			onclick={() => void wake('open')}
		>
			<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d={icons.more} /></svg>
		</button>
	{/if}
</span>

<style>
	.wrap {
		display: inline-flex;
	}
	/* The same look as IconButton, quiet and small. */
	.plain {
		display: inline-grid;
		place-items: center;
		width: var(--target-min);
		height: var(--target-min);
		padding: 0;
		border: 1px solid transparent;
		border-radius: var(--r-s);
		background: transparent;
		color: var(--text);
		cursor: pointer;
	}
	.plain:hover {
		background: var(--sunken);
	}
	@media (forced-colors: active) {
		.plain {
			color: ButtonText;
		}
	}
	svg {
		width: var(--icon-sm);
		height: var(--icon-sm);
		fill: none;
		stroke: currentColor;
		stroke-width: 2.6;
		stroke-linecap: round;
	}
</style>
