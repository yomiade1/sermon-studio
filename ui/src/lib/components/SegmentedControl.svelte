<!--
  Segmented control: pick one of a few options that change a view at once.
  Built as a radio group (ARIA Authoring Practices): one Tab stop, arrow keys
  move and choose, Home and End go to the ends.
-->
<script lang="ts">
	import Icon from './Icon.svelte';
	import type { SegmentOption } from './types';

	interface Props {
		label: string;
		options: readonly SegmentOption[];
		value?: string;
		onchange?: (value: string) => void;
	}

	let { label, options, value = $bindable(), onchange }: Props = $props();

	const buttons: HTMLButtonElement[] = $state([]);
	const current = $derived(
		Math.max(
			0,
			options.findIndex((o) => o.value === value)
		)
	);

	function choose(i: number, focus: boolean) {
		const o = options[i];
		if (!o) return;
		if (o.value !== value) {
			value = o.value;
			onchange?.(o.value);
		}
		if (focus) buttons[i]?.focus();
	}

	function onkeydown(e: KeyboardEvent, i: number) {
		const n = options.length;
		let next: number | undefined;
		if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = (i + 1) % n;
		else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = (i - 1 + n) % n;
		else if (e.key === 'Home') next = 0;
		else if (e.key === 'End') next = n - 1;
		if (next === undefined) return;
		e.preventDefault();
		choose(next, true);
	}
</script>

<div class="seg" role="radiogroup" aria-label={label}>
	{#each options as o, i (o.value)}
		<button
			bind:this={buttons[i]}
			type="button"
			role="radio"
			aria-checked={i === current}
			tabindex={i === current ? 0 : -1}
			onclick={() => choose(i, false)}
			onkeydown={(e) => onkeydown(e, i)}
		>
			{#if o.icon}<Icon name={o.icon} size="sm" />{/if}
			{o.label}
		</button>
	{/each}
</div>

<style>
	.seg {
		display: inline-flex;
		padding: 2px;
		gap: 2px;
		border-radius: var(--r-m);
		background: var(--sunken);
	}
	button {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--target-min);
		padding: 0 var(--space-3);
		border: 1px solid transparent;
		border-radius: calc(var(--r-m) - 2px);
		background: transparent;
		color: var(--muted);
		font-weight: 500;
		cursor: pointer;
	}
	button:hover {
		color: var(--text);
	}
	button[aria-checked='true'] {
		background: var(--surface);
		border-color: var(--border-strong);
		color: var(--text);
		font-weight: 600;
		box-shadow: var(--shadow-1);
	}
	@media (forced-colors: active) {
		button[aria-checked='true'] {
			forced-color-adjust: none;
			background: Highlight;
			border-color: Highlight;
			color: HighlightText;
		}
	}
</style>
