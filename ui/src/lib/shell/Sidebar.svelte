<!--
  The sidebar: Import a service, the Library filters with their counts
  (Recently removed last),
  the privacy note,
  Settings and Help. One of the F6 regions. Under 820 px wide it is a drawer
  that the top bar's menu button opens.
-->
<script lang="ts">
	import Icon from '../components/Icon.svelte';
	import type { IconName } from '../components/icons';
	import type { LibraryCounts, LibraryFilter } from './bridge';
	import { FILTER_TITLES } from './library.svelte';

	interface Props {
		filter: LibraryFilter;
		counts: LibraryCounts | null;
		open: boolean;
		onfilter: (filter: LibraryFilter) => void;
		onimport?: () => void;
		onsettings: () => void;
		onhelp: () => void;
		onclose: () => void;
	}

	let { filter, counts, open, onfilter, onimport, onsettings, onhelp, onclose }: Props = $props();

	const FILTERS: { id: LibraryFilter; icon: IconName; count: keyof LibraryCounts }[] = [
		{ id: 'all', icon: 'library', count: 'all' },
		{ id: 'needsYou', icon: 'todo', count: 'needsYou' },
		{ id: 'working', icon: 'activity', count: 'working' },
		{ id: 'published', icon: 'done', count: 'published' },
		{ id: 'removed', icon: 'undo', count: 'removed' }
	];

	const number = new Intl.NumberFormat('en-GB');
</script>

<nav class="side" class:open data-region tabindex="-1" aria-label="Library">
	{#if onimport}
		<button type="button" class="nav import" onclick={onimport}>
			<Icon name="import" />
			<span class="t">Import a service</span>
		</button>
	{/if}
	<h2 class="heading">Library</h2>
	<ul>
		{#each FILTERS as f (f.id)}
			{@const n = counts ? counts[f.count] : null}
			<li>
				<button
					type="button"
					class="nav"
					aria-current={filter === f.id ? 'page' : undefined}
					onclick={() => onfilter(f.id)}
				>
					<Icon name={f.icon} />
					<span class="t">{FILTER_TITLES[f.id]}</span>
					{#if n !== null}
						<span class="count num" aria-hidden="true">{number.format(n)}</span>
						<span class="sr-only">{`, ${number.format(n)} ${n === 1 ? 'sermon' : 'sermons'}`}</span>
					{/if}
				</button>
			</li>
		{/each}
	</ul>
	<div class="foot">
		<p class="private">
			<Icon name="lock" size="sm" />
			<span>Everything stays on this computer. Nothing is uploaded.</span>
		</p>
		<button type="button" class="nav" onclick={onsettings}>
			<Icon name="settings" />
			<span class="t">Settings</span>
		</button>
		<button type="button" class="nav" onclick={onhelp}>
			<Icon name="help" />
			<span class="t">Help and shortcuts</span>
		</button>
	</div>
</nav>
{#if open}
	<button type="button" class="scrim" aria-label="Close the sidebar" onclick={onclose}></button>
{/if}

<style>
	.side {
		grid-area: side;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-height: 0;
		overflow: auto;
		padding: var(--space-3) var(--space-2) var(--space-3) var(--shell-gutter);
		background: var(--sidebar);
		border-right: 1px solid var(--border);
	}
	.side:focus-visible {
		outline-offset: calc(-1 * var(--ring-width));
	}
	.heading {
		margin: 0;
		padding: var(--space-3) var(--space-2) var(--space-1);
		font: 600 var(--fs-xs) var(--font-ui);
		letter-spacing: 0.06em;
		text-transform: uppercase;
		color: var(--muted);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.nav {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		width: 100%;
		min-height: var(--target-main);
		padding: 0 var(--space-2);
		border: 0;
		border-radius: var(--r-s);
		background: transparent;
		color: var(--text);
		text-align: left;
		font-weight: 500;
		cursor: pointer;
	}
	.nav:hover {
		background: var(--sunken);
	}
	.import {
		margin-bottom: var(--space-1);
		border: 1px solid var(--border-strong);
		background: var(--surface);
		font-weight: 600;
	}
	.nav[aria-current='page'] {
		background: var(--surface);
		box-shadow: var(--shadow-1);
		font-weight: 600;
	}
	.t {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.count {
		margin-left: auto;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.foot {
		margin-top: auto;
		padding-top: var(--space-3);
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.private {
		display: flex;
		gap: var(--space-2);
		margin: 0 0 var(--space-1);
		padding: var(--space-2);
		border-radius: var(--r-m);
		background: var(--surface-2);
		color: var(--muted);
		font-size: var(--fs-sm);
		line-height: 1.35;
	}
	.scrim {
		display: none;
	}
	@media (forced-colors: active) {
		.nav[aria-current='page'] {
			outline: 2px solid Highlight;
			outline-offset: -2px;
		}
	}
	@media (max-width: 820px) {
		.side {
			position: fixed;
			z-index: 20;
			inset: var(--shell-top-h) auto 0 0;
			width: var(--shell-side-w);
			display: none;
			box-shadow: var(--shadow-2);
		}
		.side.open {
			display: flex;
		}
		.scrim {
			display: block;
			position: fixed;
			z-index: 10;
			inset: var(--shell-top-h) 0 0 0;
			border: 0;
			background: var(--scrim);
		}
	}
</style>
