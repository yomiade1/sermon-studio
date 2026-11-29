<!--
  Menu button and menu (ARIA Authoring Practices "menu button" pattern).
  Enter, Space or Down opens it on the first item; Up opens it on the last.
  Up and Down move (and wrap), Home and End go to the ends, typing a letter jumps
  to the next item that starts with it. Enter or Space chooses. Escape closes it
  and puts focus back on the button; Tab closes it and moves on.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Icon from './Icon.svelte';
	import IconButton from './IconButton.svelte';
	import type { IconName } from './icons';
	import type { MenuItem } from './types';

	interface Props {
		/** The button's name, such as "More actions for Grace in the storm". */
		label: string;
		items: readonly MenuItem[];
		onselect: (id: string) => void;
		icon?: IconName;
		size?: 'md' | 'sm';
		align?: 'start' | 'end';
		open?: boolean;
	}

	let {
		label,
		items,
		onselect,
		icon = 'more',
		size = 'md',
		align = 'end',
		open = $bindable(false)
	}: Props = $props();

	const id = $props.id();
	let trigger: HTMLButtonElement | undefined = $state();
	let wrap: HTMLDivElement | undefined = $state();
	const itemEls: HTMLButtonElement[] = $state([]);
	let active = $state(-1);

	const enabled = $derived(items.map((it, i) => (it.disabled ? -1 : i)).filter((i) => i >= 0));

	function focusItem(i: number) {
		active = i;
		itemEls[i]?.focus();
	}

	async function openAt(where: 'first' | 'last') {
		open = true;
		const i = where === 'first' ? enabled[0] : enabled[enabled.length - 1];
		// The menu renders on the next tick; focus once it exists.
		await tick();
		if (i !== undefined) focusItem(i);
	}

	function close(returnFocus: boolean) {
		open = false;
		active = -1;
		if (returnFocus) trigger?.focus();
	}

	function step(dir: 1 | -1) {
		if (enabled.length === 0) return;
		const pos = enabled.indexOf(active);
		const next = pos < 0 ? 0 : (pos + dir + enabled.length) % enabled.length;
		focusItem(enabled[next]);
	}

	function onTriggerKey(e: KeyboardEvent) {
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			void openAt('first');
		} else if (e.key === 'ArrowUp') {
			e.preventDefault();
			void openAt('last');
		}
	}

	function onTriggerClick() {
		// Enter, Space, a pointer and a screen reader's own click all land here.
		if (open) close(false);
		else void openAt('first');
	}

	function choose(item: MenuItem) {
		if (item.disabled) return;
		close(true);
		onselect(item.id);
	}

	function onMenuKey(e: KeyboardEvent) {
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			step(1);
		} else if (e.key === 'ArrowUp') {
			e.preventDefault();
			step(-1);
		} else if (e.key === 'Home') {
			e.preventDefault();
			if (enabled.length) focusItem(enabled[0]);
		} else if (e.key === 'End') {
			e.preventDefault();
			if (enabled.length) focusItem(enabled[enabled.length - 1]);
		} else if (e.key === 'Escape') {
			// Stop here so a sheet around the menu stays open.
			e.preventDefault();
			e.stopPropagation();
			close(true);
		} else if (e.key === 'Tab') {
			close(false);
		} else if (e.key.length === 1 && /\S/.test(e.key) && !e.ctrlKey && !e.altKey && !e.metaKey) {
			const k = e.key.toLowerCase();
			const pos = enabled.indexOf(active);
			const order = [...enabled.slice(pos + 1), ...enabled.slice(0, pos + 1)];
			const hit = order.find((i) => items[i]?.label.toLowerCase().startsWith(k));
			if (hit !== undefined) focusItem(hit);
		}
	}

	function onWindowPointer(e: PointerEvent) {
		if (open && wrap && e.target instanceof Node && !wrap.contains(e.target)) close(false);
	}
</script>

<svelte:window onpointerdown={onWindowPointer} />

<div class="wrap" bind:this={wrap}>
	<IconButton
		bind:element={trigger}
		{label}
		{icon}
		{size}
		tooltip={false}
		aria-haspopup="menu"
		aria-expanded={open}
		aria-controls={open ? `${id}-menu` : undefined}
		onkeydown={onTriggerKey}
		onclick={onTriggerClick}
	/>
	{#if open}
		<div
			class={['menu', align]}
			role="menu"
			id="{id}-menu"
			aria-label={label}
			tabindex="-1"
			onkeydown={onMenuKey}
		>
			{#each items as item, i (item.id)}
				{#if item.separator}<div class="sep" role="separator"></div>{/if}
				<button
					bind:this={itemEls[i]}
					type="button"
					role="menuitem"
					tabindex="-1"
					class:danger={item.danger}
					aria-disabled={item.disabled ? 'true' : undefined}
					onclick={() => choose(item)}
					onpointermove={() => {
						if (!item.disabled && active !== i) focusItem(i);
					}}
				>
					{#if item.icon}<Icon name={item.icon} size="sm" />{/if}
					{item.label}
				</button>
			{/each}
		</div>
	{/if}
</div>

<style>
	.wrap {
		position: relative;
		display: inline-flex;
	}
	.menu {
		position: absolute;
		top: calc(100% + var(--space-1));
		z-index: 30;
		min-width: 13rem;
		padding: var(--space-1);
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		box-shadow: var(--shadow-2);
		display: flex;
		flex-direction: column;
	}
	.end {
		right: 0;
	}
	.start {
		left: 0;
	}
	button {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		width: 100%;
		min-height: var(--target-min);
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--r-s);
		background: transparent;
		color: var(--text);
		text-align: left;
		white-space: nowrap;
		cursor: pointer;
	}
	button:hover,
	button:focus {
		background: var(--sunken);
	}
	button:focus-visible {
		outline-offset: -2px;
	}
	.danger {
		color: var(--danger);
	}
	button[aria-disabled='true'] {
		opacity: 0.5;
		cursor: not-allowed;
	}
	.sep {
		border-top: 1px solid var(--border);
		margin: var(--space-1) 0;
	}
	@media (forced-colors: active) {
		.menu {
			border-color: CanvasText;
		}
		button:focus {
			outline: 2px solid Highlight;
		}
	}
</style>
