<!--
  Choose the sermon from the transcript (1.1.1's "Choose the sermon from
  the transcript"): the whole service's lines in a list. Select the first
  and last lines of the sermon; everything between them is included.

  An APG multi-select listbox with one Tab stop: Up and Down move, Home and
  End go to the ends, Shift with them selects a range, Space selects the
  line, Shift+Space or Shift+click extends to it, Enter listens from it.
  "Use the selected lines" sets the section's start and end.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Button from '#lib/components/Button.svelte';
	import type { ServiceLine } from '#lib/bindings.js';
	import { clock } from '#lib/waveform/index.js';

	interface Props {
		lines: readonly ServiceLine[];
		/** Use these bounds. */
		onuse: (startMs: number, endMs: number) => void;
		/** Play from `ms`. */
		onlisten: (ms: number) => void;
	}

	let { lines, onuse, onlisten }: Props = $props();

	const uid = $props.id();
	let active = $state(0);
	/** The selected range, as line indexes, or null. */
	let anchor: number | null = $state(null);
	let to: number | null = $state(null);
	let list: HTMLUListElement | undefined = $state();

	const range = $derived(
		anchor === null || to === null
			? null
			: { first: Math.min(anchor, to), last: Math.max(anchor, to) }
	);
	const selected = (i: number) => range !== null && i >= range.first && i <= range.last;

	async function moveTo(i: number, extend: boolean) {
		const next = Math.max(0, Math.min(lines.length - 1, i));
		active = next;
		if (extend) {
			anchor ??= next;
			to = next;
		}
		await tick();
		list?.querySelector(`#${CSS.escape(`${uid}-${next}`)}`)?.scrollIntoView({ block: 'nearest' });
	}

	function choose(i: number, extend: boolean) {
		if (extend && anchor !== null) to = i;
		else {
			anchor = i;
			to = i;
		}
		active = i;
	}

	function onkeydown(e: KeyboardEvent) {
		const page = 10;
		const moves: Record<string, number> = {
			ArrowDown: active + 1,
			ArrowUp: active - 1,
			PageDown: active + page,
			PageUp: active - page,
			Home: 0,
			End: lines.length - 1
		};
		if (e.key in moves) {
			e.preventDefault();
			void moveTo(moves[e.key], e.shiftKey);
		} else if (e.key === ' ') {
			e.preventDefault();
			choose(active, e.shiftKey);
		} else if (e.key === 'Enter') {
			e.preventDefault();
			const line = lines[active];
			if (line) onlisten(line.startMs);
		} else if (e.key === 'Escape' && range) {
			e.preventDefault();
			anchor = null;
			to = null;
		}
	}

	function use() {
		if (!range) return;
		onuse(lines[range.first].startMs, lines[range.last].endMs);
	}

	const summary = $derived(
		range
			? `${range.last - range.first + 1} ${range.last === range.first ? 'line' : 'lines'} selected, from ${clock(lines[range.first].startMs)} to ${clock(lines[range.last].endMs)}.`
			: 'No lines selected.'
	);
</script>

{#if lines.length}
	<p class="help" id="{uid}-help">
		Select the first and last lines of the sermon: press Space on one, then Shift+Space on the
		other, or hold Shift with the arrow keys. Everything between them is included. Enter listens
		from a line. Times are close, not exact, so listen before you approve.
	</p>
	<ul
		bind:this={list}
		class="lines"
		role="listbox"
		tabindex="0"
		aria-label="Lines from the whole-service transcript"
		aria-multiselectable="true"
		aria-describedby="{uid}-help"
		aria-activedescendant="{uid}-{active}"
		{onkeydown}
	>
		{#each lines as line, i (i)}
			<!-- svelte-ignore a11y_click_events_have_key_events -->
			<li
				id="{uid}-{i}"
				role="option"
				aria-selected={selected(i)}
				class:active={i === active}
				onclick={(e) => choose(i, e.shiftKey)}
				ondblclick={() => onlisten(line.startMs)}
			>
				<span class="time num">{clock(line.startMs)}</span>
				<span class="text">{line.text}</span>
			</li>
		{/each}
	</ul>
	<div class="row">
		<p class="summary" role="status">{summary}</p>
		<Button size="sm" disabled={!range} onclick={use}>Use the selected lines</Button>
	</div>
{:else}
	<p class="help">There is no whole-service transcript yet. Use the waveform or type the times.</p>
{/if}

<style>
	.help {
		margin: 0 0 var(--space-2);
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.lines {
		margin: 0;
		padding: var(--space-1);
		list-style: none;
		max-height: 16rem;
		overflow-y: auto;
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
		background: var(--surface);
	}
	.lines:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	li {
		display: flex;
		gap: var(--space-3);
		padding: var(--space-1) var(--space-2);
		border-radius: var(--r-s);
		cursor: pointer;
	}
	li[aria-selected='true'] {
		background: var(--accent-soft);
		color: var(--accent-ink);
	}
	li.active {
		box-shadow: inset 0 0 0 2px var(--border-strong);
	}
	.lines:focus-visible li.active {
		box-shadow: inset 0 0 0 2px var(--focus);
	}
	.time {
		flex: none;
		width: 4.5rem;
		color: var(--muted);
	}
	li[aria-selected='true'] .time {
		color: inherit;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
		margin-top: var(--space-2);
	}
	.summary {
		flex: 1;
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	@media (forced-colors: active) {
		li[aria-selected='true'] {
			background: Highlight;
			color: HighlightText;
			forced-color-adjust: none;
		}
		li.active {
			outline: 2px solid CanvasText;
			outline-offset: -2px;
		}
	}
</style>
