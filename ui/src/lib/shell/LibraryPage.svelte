<!--
  The Library page: the title, the search box and the list of sermons.
  Read only in this version: opening a sermon comes with the workspace.
-->
<script lang="ts">
	import Field from '../components/Field.svelte';
	import Note from '../components/Note.svelte';
	import { toast } from '../components/toasts.svelte';
	import LibraryList from './LibraryList.svelte';
	import { FILTER_TITLES, describeError } from './library.svelte';
	import { library } from './state.svelte';

	const number = new Intl.NumberFormat('en-GB');

	const title = $derived(FILTER_TITLES[library.filter]);
	const n = $derived(library.items.length);
	const summary = $derived.by(() => {
		if (!library.loaded || library.error) return '';
		const words = n === 1 ? 'sermon' : 'sermons';
		const count = library.complete ? number.format(n) : `${number.format(n)} or more`;
		return library.shownQuery.trim() ? `${count} ${words} match` : `${count} ${words}`;
	});

	let query = $state(library.query);
</script>

<div class="head">
	<h1>{title}</h1>
	<div class="search" role="search">
		<Field
			id="library-search"
			label="Search this list"
			hideLabel
			icon="search"
			type="search"
			placeholder="Title, preacher or passage"
			autocomplete="off"
			bind:value={query}
			oninput={() => library.search(query)}
		/>
	</div>
</div>
<p class="summary" role="status">{summary}</p>

{#if library.error}
	<div class="message">
		<Note tone="problem" title="The library could not be read.">
			{describeError(library.error)}
		</Note>
	</div>
{:else if library.loaded && n === 0}
	<div class="message empty">
		{#if library.shownQuery.trim()}
			<strong>No sermons match “{library.shownQuery.trim()}”</strong>
			<p>Check the spelling, or search by preacher or passage.</p>
		{:else if library.filter === 'all'}
			<strong>Nothing here yet</strong>
			<p>Sermons you import will show here.</p>
		{:else}
			<strong>No sermons here right now</strong>
			<p>Choose All sermons to see the whole library.</p>
		{/if}
	</div>
{:else}
	<LibraryList
		items={library.items}
		label="Sermons"
		onopen={() => toast('Opening a sermon comes in the next version.')}
	/>
{/if}

<style>
	.head {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-3);
		width: 100%;
		max-width: calc(var(--shell-page-max) + 2 * var(--shell-gutter));
		margin-inline: auto;
		padding: var(--space-5) var(--shell-gutter) 0;
	}
	h1 {
		margin: 0 auto 0 0;
		font-size: var(--fs-2xl);
		font-weight: 600;
	}
	.search {
		min-width: 0;
		flex: 0 1 var(--shell-search-w);
	}
	.summary {
		width: 100%;
		max-width: calc(var(--shell-page-max) + 2 * var(--shell-gutter));
		margin: 0 auto;
		padding: var(--space-1) var(--shell-gutter) 0;
		color: var(--muted);
		font-size: var(--fs-sm);
		min-height: 1.5em;
	}
	.message {
		width: 100%;
		max-width: calc(var(--shell-page-max) + 2 * var(--shell-gutter));
		margin: var(--space-4) auto;
		padding-inline: var(--shell-gutter);
	}
	.empty {
		text-align: center;
		color: var(--muted);
	}
	.empty strong {
		color: var(--text);
	}
	.empty p {
		margin: var(--space-1) 0 0;
	}
</style>
