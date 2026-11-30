<!--
  List row, as in the library. Put rows inside <List>.
  The title is the row's button: its name is the title, and the details line,
  any `detail` and the status are read after it. The whole row is clickable,
  but it is a single Tab stop, and controls in `select` (a tick box) and
  `actions` (such as a Menu) stay their own Tab stops.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		title: string;
		meta?: string;
		/** The row stands for what is open now. */
		current?: boolean;
		onopen?: () => void;
		/** Something before the title, such as a date plate. Decorative. */
		leading?: Snippet;
		/** More about the row under the details, such as a found line. Read after the details. */
		detail?: Snippet;
		/** A status, such as a Pill or ProgressBar. Read after the details. */
		status?: Snippet;
		/** A control before the title, such as a tick box to choose the row. */
		select?: Snippet;
		/** Controls on the right, such as a Menu. */
		actions?: Snippet;
	}

	let {
		title,
		meta,
		current = false,
		onopen,
		leading,
		detail,
		status,
		select,
		actions
	}: Props = $props();

	const id = $props.id();
	const describedBy = $derived(
		[meta ? `${id}-meta` : '', detail ? `${id}-detail` : '', status ? `${id}-status` : '']
			.filter(Boolean)
			.join(' ') || undefined
	);
</script>

<li class="row" class:current class:selectable={!!select}>
	{#if select}<div class="select">{@render select()}</div>{/if}
	{#if leading}<div class="lead" aria-hidden="true">{@render leading()}</div>{/if}
	<div class="words">
		<h3>
			<button
				type="button"
				class="open"
				aria-describedby={describedBy}
				aria-current={current ? 'true' : undefined}
				onclick={() => onopen?.()}
			>
				{title}
			</button>
		</h3>
		{#if meta}<p class="meta" id="{id}-meta">{meta}</p>{/if}
		{#if detail}<div class="detail" id="{id}-detail">{@render detail()}</div>{/if}
	</div>
	{#if status}<div class="status" id="{id}-status">{@render status()}</div>{/if}
	{#if actions}<div class="actions">{@render actions()}</div>{/if}
</li>

<style>
	.row {
		position: relative;
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto auto;
		align-items: center;
		gap: var(--space-3) var(--space-4);
		min-height: 3.5rem;
		padding: var(--space-3) var(--space-2) var(--space-3) var(--space-4);
		border-top: 1px solid var(--border);
		list-style: none;
	}
	.row:first-child {
		border-top: 0;
	}
	.row:hover {
		background: var(--surface-2);
	}
	.row.current {
		background: var(--accent-soft);
	}
	.row:not(:has(.lead)) {
		grid-template-columns: minmax(0, 1fr) auto auto;
	}
	.row.selectable {
		grid-template-columns: auto auto minmax(0, 1fr) auto auto;
	}
	.row.selectable:not(:has(.lead)) {
		grid-template-columns: auto minmax(0, 1fr) auto auto;
	}
	.detail {
		margin-top: var(--space-1);
		min-width: 0;
	}
	.words {
		min-width: 0;
	}
	h3 {
		margin: 0;
		font: 600 var(--fs-base) var(--font-ui);
	}
	.open {
		display: block;
		max-width: 100%;
		min-height: var(--target-min);
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text);
		font: inherit;
		text-align: left;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		cursor: pointer;
	}
	/* Make the whole row the target without nesting controls inside a button. */
	.open::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.open:focus-visible {
		outline: 0;
	}
	.open:focus-visible::after {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: -3px;
		border-radius: var(--r-s);
	}
	.meta {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-md);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.status,
	.actions,
	.select {
		position: relative;
		z-index: 1;
	}
	.select {
		display: flex;
		align-items: center;
	}
	@media (max-width: 820px) {
		.row {
			grid-template-columns: auto minmax(0, 1fr) auto;
			row-gap: var(--space-1);
		}
		.status {
			grid-column: 2 / 3;
			grid-row: 2;
		}
		.actions {
			grid-row: 1 / 3;
			grid-column: 3;
		}
		.row.selectable,
		.row.selectable:not(:has(.lead)) {
			grid-template-columns: auto minmax(0, 1fr) auto;
		}
		.row.selectable .select {
			grid-row: 1 / 3;
		}
		.row.selectable .status {
			grid-column: 2 / 3;
		}
		.row.selectable .lead {
			display: none;
		}
	}
	@media (forced-colors: active) {
		.open:focus-visible::after {
			outline-color: Highlight;
		}
		.row.current {
			outline: 2px solid Highlight;
			outline-offset: -2px;
		}
	}
</style>
