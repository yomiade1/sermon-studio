<!--
  Tabs with step ticks (ARIA Authoring Practices "tabs" pattern, automatic
  activation). One Tab stop for the row; Left and Right move and open; Home and
  End go to the ends. A step that cannot be opened yet stays reachable so people
  can find it; pressing it calls `onlocked` so the page can say why.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import type { TabItem } from './types';

	interface Props {
		label: string;
		tabs: readonly TabItem[];
		selected?: string;
		onchange?: (id: string) => void;
		onlocked?: (id: string) => void;
		/** The open tab's content. Receives the selected tab's id. */
		panel: Snippet<[string]>;
	}

	let { label, tabs, selected = $bindable(), onchange, onlocked, panel }: Props = $props();

	const uid = $props.id();
	const elements: HTMLButtonElement[] = $state([]);
	const current = $derived.by(() => {
		const i = tabs.findIndex((t) => t.id === selected);
		return i >= 0
			? i
			: Math.max(
					0,
					tabs.findIndex((t) => !t.disabled)
				);
	});

	function activate(i: number) {
		const t = tabs[i];
		if (!t) return;
		if (t.disabled) {
			onlocked?.(t.id);
			return;
		}
		if (t.id !== selected) {
			selected = t.id;
			onchange?.(t.id);
		}
	}

	function onkeydown(e: KeyboardEvent, i: number) {
		const n = tabs.length;
		let next: number | undefined;
		if (e.key === 'ArrowRight') next = (i + 1) % n;
		else if (e.key === 'ArrowLeft') next = (i - 1 + n) % n;
		else if (e.key === 'Home') next = 0;
		else if (e.key === 'End') next = n - 1;
		if (next === undefined) return;
		e.preventDefault();
		elements[next]?.focus();
		if (!tabs[next]?.disabled) activate(next);
	}
</script>

<div class="tabs" role="tablist" aria-label={label}>
	{#each tabs as t, i (t.id)}
		<button
			bind:this={elements[i]}
			type="button"
			role="tab"
			id="{uid}-tab-{t.id}"
			aria-selected={i === current}
			aria-controls="{uid}-panel"
			aria-disabled={t.disabled ? 'true' : undefined}
			tabindex={i === current ? 0 : -1}
			class:done={t.done}
			onclick={() => activate(i)}
			onkeydown={(e) => onkeydown(e, i)}
		>
			{#if t.step !== undefined}
				<span class="step" aria-hidden="true">
					{#if t.done}<Icon name="check" size="sm" />{:else}{t.step}{/if}
				</span>
			{/if}
			<span>{t.label}</span>
			{#if t.done}<span class="sr-only">, done</span>{/if}
			{#if t.disabled}<Icon name="lock" size="sm" />{/if}
		</button>
	{/each}
</div>
<div
	class="panel"
	role="tabpanel"
	id="{uid}-panel"
	aria-labelledby="{uid}-tab-{tabs[current]?.id}"
	tabindex="0"
>
	{#key tabs[current]?.id}{@render panel(tabs[current]?.id ?? '')}{/key}
</div>

<style>
	.tabs {
		display: flex;
		gap: var(--space-1);
		align-items: flex-end;
		overflow-x: auto;
		border-bottom: 1px solid var(--border);
	}
	button {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--target-main);
		padding: var(--space-2) var(--space-3);
		border: 0;
		border-bottom: 3px solid transparent;
		background: transparent;
		color: var(--muted);
		font-weight: 500;
		white-space: nowrap;
		cursor: pointer;
	}
	button:hover {
		color: var(--text);
	}
	button:focus-visible {
		outline-offset: -2px;
	}
	.step {
		width: 1.35rem;
		height: 1.35rem;
		border-radius: 50%;
		display: grid;
		place-items: center;
		font: 700 var(--fs-xs) var(--font-ui);
		border: 1.5px solid var(--border-strong);
	}
	button[aria-selected='true'] {
		color: var(--text);
		font-weight: 600;
		border-bottom-color: var(--accent);
	}
	button[aria-selected='true'] .step {
		border-color: var(--accent);
		background: var(--accent);
		color: var(--on-accent);
	}
	.done .step,
	button[aria-selected='true'].done .step {
		border-color: var(--ok);
		background: var(--ok);
		color: var(--surface);
	}
	button[aria-disabled='true'] {
		opacity: 0.6;
		cursor: not-allowed;
	}
	.panel {
		padding-top: var(--space-4);
	}
	.panel:focus-visible {
		outline-offset: 0;
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	@media (forced-colors: active) {
		button[aria-selected='true'] {
			border-bottom-color: Highlight;
		}
		.step {
			forced-color-adjust: none;
			border-color: CanvasText;
			color: CanvasText;
			background: Canvas;
		}
		button[aria-selected='true'] .step,
		.done .step {
			background: Highlight;
			border-color: Highlight;
			color: HighlightText;
		}
	}
</style>
