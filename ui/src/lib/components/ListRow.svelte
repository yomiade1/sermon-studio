<!--
  List row, as in the library. Put rows inside <List>.
  The title is the row's button: its name is the title and the details line is
  read after it. The whole row is clickable, but it is a single Tab stop, and
  controls in `actions` (such as a Menu) stay their own Tab stops.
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
		/** A status, such as a Pill or ProgressBar. */
		status?: Snippet;
		/** Controls on the right, such as a Menu. */
		actions?: Snippet;
	}

	let { title, meta, current = false, onopen, leading, status, actions }: Props = $props();

	const id = $props.id();
</script>

<li class="row" class:current>
	{#if leading}<div class="lead" aria-hidden="true">{@render leading()}</div>{/if}
	<div class="words">
		<h3>
			<button
				type="button"
				class="open"
				aria-describedby={meta ? `${id}-meta` : undefined}
				aria-current={current ? 'true' : undefined}
				onclick={() => onopen?.()}
			>
				{title}
			</button>
		</h3>
		{#if meta}<p class="meta" id="{id}-meta">{meta}</p>{/if}
	</div>
	{#if status}<div class="status">{@render status()}</div>{/if}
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
	.actions {
		position: relative;
		z-index: 1;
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
