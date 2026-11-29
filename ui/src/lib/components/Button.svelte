<!--
  Button. One `primary` per view: it is the only filled blue button.
  `secondary` is the default; `quiet` has no border; `danger` is for removing things.
  Size `md` is 38 px tall (main actions); `sm` is 32 px.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { HTMLButtonAttributes } from 'svelte/elements';
	import Icon from './Icon.svelte';
	import type { IconName } from './icons';

	interface Props extends HTMLButtonAttributes {
		variant?: 'primary' | 'secondary' | 'quiet' | 'danger';
		size?: 'md' | 'sm';
		icon?: IconName;
		children: Snippet;
		element?: HTMLButtonElement;
	}

	let {
		variant = 'secondary',
		size = 'md',
		icon,
		type = 'button',
		children,
		element = $bindable(),
		class: className,
		...rest
	}: Props = $props();
</script>

<button bind:this={element} {type} class={['btn', variant, size, className]} {...rest}>
	{#if icon}<Icon name={icon} size={size === 'sm' ? 'sm' : 'md'} />{/if}
	{@render children()}
</button>

<style>
	.btn {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: var(--space-2);
		min-height: var(--target-main);
		min-width: var(--target-main);
		padding: 0 var(--space-4);
		border-radius: var(--r-m);
		border: 1px solid var(--border-strong);
		background: var(--surface);
		color: var(--text);
		font-weight: 600;
		white-space: nowrap;
		cursor: pointer;
		transition:
			background-color var(--dur-fast),
			border-color var(--dur-fast);
	}
	.btn:hover:not(:disabled) {
		background: var(--sunken);
	}
	.primary {
		background: var(--accent);
		border-color: var(--accent);
		color: var(--on-accent);
	}
	.primary:hover:not(:disabled) {
		background: var(--accent-hover);
		border-color: var(--accent-hover);
	}
	.quiet {
		border-color: transparent;
		background: transparent;
		font-weight: 500;
	}
	.danger {
		color: var(--danger);
	}
	.sm {
		min-height: var(--target-min);
		min-width: var(--target-min);
		padding: 0 var(--space-3);
		font-size: var(--fs-md);
		border-radius: var(--r-s);
	}
	.btn:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}
	@media (forced-colors: active) {
		/* Keep the main action recognisable in Windows contrast themes. */
		.primary {
			forced-color-adjust: none;
			background: var(--accent);
			border-color: var(--accent);
			color: var(--on-accent);
		}
		.primary:disabled {
			background: Canvas;
			border-color: GrayText;
			color: GrayText;
			opacity: 1;
		}
		.quiet {
			border-color: transparent;
		}
	}
</style>
