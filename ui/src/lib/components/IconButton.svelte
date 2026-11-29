<!--
  Icon button. `label` is required: it is the button's name and also shows as a
  tooltip on hover and focus. Square, 38 px (`md`) or 32 px (`sm`).
-->
<script lang="ts">
	import type { HTMLButtonAttributes } from 'svelte/elements';
	import Icon from './Icon.svelte';
	import Tooltip from './Tooltip.svelte';
	import type { IconName } from './icons';

	interface Props extends Omit<HTMLButtonAttributes, 'children'> {
		label: string;
		icon: IconName;
		variant?: 'quiet' | 'secondary';
		size?: 'md' | 'sm';
		tooltip?: boolean;
		element?: HTMLButtonElement;
	}

	let {
		label,
		icon,
		variant = 'quiet',
		size = 'md',
		tooltip = true,
		type = 'button',
		element = $bindable(),
		class: className,
		...rest
	}: Props = $props();
</script>

{#snippet button()}
	<button
		bind:this={element}
		{type}
		aria-label={label}
		class={['ib', variant, size, className]}
		{...rest}
	>
		<Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} />
	</button>
{/snippet}

{#if tooltip}
	<Tooltip text={label} labelOnly placement="bottom">
		{#snippet children()}{@render button()}{/snippet}
	</Tooltip>
{:else}
	{@render button()}
{/if}

<style>
	.ib {
		display: inline-grid;
		place-items: center;
		width: var(--target-main);
		height: var(--target-main);
		padding: 0;
		border-radius: var(--r-m);
		border: 1px solid var(--border-strong);
		background: var(--surface);
		color: var(--text);
		cursor: pointer;
		transition: background-color var(--dur-fast);
	}
	.ib:hover:not(:disabled) {
		background: var(--sunken);
	}
	.quiet {
		border-color: transparent;
		background: transparent;
	}
	.sm {
		width: var(--target-min);
		height: var(--target-min);
		border-radius: var(--r-s);
	}
	.ib:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}
	.ib[aria-expanded='true'],
	.ib[aria-pressed='true'] {
		background: var(--sunken);
	}
</style>
