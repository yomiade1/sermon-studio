<!--
  The Library page: the title, the search box and the order, the Next up
  card, and the list of sermons. Select chooses several rows for one action;
  only rows that are shown are acted on. Removing a sermon gives an Undo
  toast, and Recently removed puts it back.

  Open, Continue and a found line open the sermon in the workspace at its
  next step (a found line: the Transcript at that line). The row menu also
  opens the recording's folder; the core opens it, so no path comes here.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Field from '../components/Field.svelte';
	import Note from '../components/Note.svelte';
	import Select from '../components/Select.svelte';
	import { openSermon } from '../activity/open';
	import { toast } from '../components/toasts.svelte';
	import { commands } from './bridge';
	import { importer } from '../import/import.svelte';
	import type { LibrarySort } from './bridge';
	import LibraryList from './LibraryList.svelte';
	import {
		FILTER_TITLES,
		REMOVED_ORDER,
		SORT_OPTIONS,
		describeError,
		groupsByMonth,
		type Row,
		type RowAction
	} from './library.svelte';
	import { library } from './state.svelte';

	const number = new Intl.NumberFormat('en-GB');

	const removedView = $derived(library.filter === 'removed');
	const title = $derived(FILTER_TITLES[library.filter]);
	const searching = $derived(library.shownQuery.trim() !== '');
	const summary = $derived.by(() => {
		if (!library.loaded || library.error) return '';
		const n = library.total;
		const count = `${number.format(n)} ${n === 1 ? 'sermon' : 'sermons'}`;
		return searching ? `${count} ${n === 1 ? 'matches' : 'match'}` : count;
	});
	const chosen = $derived(library.chosen);
	const showNextUp = $derived(
		library.nextUp !== null &&
			!searching &&
			!library.selecting &&
			(library.filter === 'all' || library.filter === 'needsYou')
	);

	let query = $state(library.query);
	let sort: LibrarySort = $state(library.sort);

	function open(item: Row) {
		void openSermon(item.id, item.line?.time);
	}

	function act(item: Row, action: RowAction) {
		if (action === 'open') open(item);
		else if (action === 'folder') void openFolder(item.id);
		else if (action === 'choose') library.startSelecting(item.id);
		else if (action === 'remove') void library.remove([item.id]);
		else void library.restore([item.id]);
	}

	async function openFolder(id: string) {
		const answer = await commands.projectOpenFolder(id);
		if (answer.status === 'error') toast(describeError(answer.error));
		else if (!answer.data.opened && answer.data.message) toast(answer.data.message);
	}

	function actOnChosen() {
		const ids = chosen.map((r) => r.id);
		if (removedView) void library.restore(ids);
		else void library.remove(ids);
	}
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
			placeholder="Title, preacher or words said"
			autocomplete="off"
			bind:value={query}
			oninput={() => library.search(query)}
		/>
	</div>
	<div class="tools">
		{#if removedView}
			<!-- Recently removed has one order: the sermon removed last comes first. -->
			<p class="order">{REMOVED_ORDER}</p>
		{:else}
			<Select
				label="Order"
				hideLabel
				size="sm"
				options={SORT_OPTIONS}
				bind:value={sort}
				onchange={() => void library.setSort(sort)}
			/>
		{/if}
		<Button size="sm" icon="import" onclick={() => void importer.start()}>Import</Button>
		<Button
			size="sm"
			icon="check"
			aria-pressed={library.selecting}
			onclick={() => (library.selecting ? library.stopSelecting() : library.startSelecting())}
		>
			Select
		</Button>
	</div>
</div>
<div class="under">
	<p class="summary" role="status">{summary}</p>
	{#if library.loaded && !library.error && searching && library.linesSkipped}
		<p class="hint">
			Those words are in almost every transcript, so only titles and details were searched. Add
			another word to search the transcripts too.
		</p>
	{/if}
	{#if removedView}
		<Note tone="info">
			Sermons you removed from the library. Their recordings and files are still on this computer.
			Put one back to see it in the library again.
		</Note>
	{/if}
	{#if showNextUp && library.nextUp}
		{@const next = library.nextUp}
		<section class="next" aria-labelledby="next-up-title">
			<div class="words">
				<p class="eyebrow">Next up</p>
				<h2 id="next-up-title">{next.item.title}</h2>
				<p>{next.what}</p>
			</div>
			<Button variant="primary" icon="right" onclick={() => open(next.item)}>Continue</Button>
		</section>
	{/if}
	{#if library.selecting}
		<div class="chosen" role="group" aria-label="Selected sermons">
			<p class="count" aria-live="polite">
				{chosen.length === 0 ? 'None selected' : `${number.format(chosen.length)} selected`}
			</p>
			<Button size="sm" variant="quiet" onclick={() => void library.selectAllShown()}>
				{`Select all ${number.format(library.total)} shown`}
			</Button>
			<Button
				size="sm"
				variant={removedView ? 'secondary' : 'danger'}
				icon={removedView ? 'undo' : 'x'}
				disabled={chosen.length === 0}
				onclick={actOnChosen}
			>
				{removedView ? 'Put back selected' : 'Remove selected'}
			</Button>
			<Button size="sm" variant="quiet" onclick={() => library.stopSelecting()}>Done</Button>
		</div>
	{/if}
</div>

{#if library.error}
	<div class="message">
		<Note tone="problem" title="The library could not be read.">
			{describeError(library.error)}
		</Note>
	</div>
{:else if library.loaded && library.items.length === 0}
	<div class="message empty">
		{#if searching}
			<strong>No sermons match “{library.shownQuery.trim()}”</strong>
			<p>Check the spelling, or search by preacher, passage or words said.</p>
		{:else if removedView}
			<strong>Nothing has been removed</strong>
			<p>Sermons you remove from the library wait here, so you can put them back.</p>
		{:else if library.filter === 'all'}
			<strong>Nothing here yet</strong>
			<p>Import a service to get started. Sermons you import will show here.</p>
		{:else}
			<strong>No sermons here right now</strong>
			<p>Choose All sermons to see the whole library.</p>
		{/if}
	</div>
{:else}
	<LibraryList
		items={library.items}
		label="Sermons"
		grouped={groupsByMonth(library.shownSort, library.shownFilter)}
		removed={removedView}
		selecting={library.selecting}
		selected={library.selected}
		onopen={open}
		ontoggle={(item: Row, on: boolean) => library.toggle(item.id, on)}
		onaction={act}
	/>
{/if}

<style>
	.head,
	.under,
	.message {
		width: 100%;
		max-width: calc(var(--shell-page-max) + 2 * var(--shell-gutter));
		margin-inline: auto;
		padding-inline: var(--shell-gutter);
	}
	.head {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-3);
		padding-top: var(--space-5);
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
	.tools {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	/* Select stays pressed while rows are being chosen. */
	.tools :global(.btn[aria-pressed='true']) {
		background: var(--sunken);
		border-color: var(--text);
	}
	.under {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.summary,
	.hint,
	.order {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.summary {
		padding-top: var(--space-1);
		min-height: 1.5em;
	}
	.next {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-4);
		padding: var(--space-4);
		border-radius: var(--r-l);
		background: var(--accent-soft);
		color: var(--text);
	}
	.next .words {
		flex: 1;
		min-width: 14rem;
	}
	.next p {
		margin: 0;
		color: var(--muted);
	}
	.next .eyebrow {
		font: 600 var(--fs-xs) var(--font-ui);
		letter-spacing: 0.06em;
		text-transform: uppercase;
		color: var(--accent-ink);
	}
	.next h2 {
		margin: var(--space-1) 0;
		font-size: var(--fs-lg);
		font-weight: 600;
	}
	.chosen {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface);
	}
	.chosen .count {
		margin: 0 auto 0 0;
		font-weight: 600;
	}
	.message {
		margin-block: var(--space-4);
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
	@media (forced-colors: active) {
		.next {
			border: 1px solid CanvasText;
		}
	}
</style>
