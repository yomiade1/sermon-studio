<!--
  Earlier versions, beside the transcript: name the transcript as it is now
  (Save this version), and for each version saved here or kept by version
  1.1.1, Compare (the lines that differ, word by word), Go back to it, and
  Delete it. Going back is one edit, so Undo, or the toast's Undo, reverses
  it. Deleting never changes the text, and the toast's Undo brings the
  version back; one 1.1.1 kept is only hidden, its files never changed.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import type { LineDiffView, VersionItem } from '../bindings';
	import Button from '../components/Button.svelte';
	import IconButton from '../components/IconButton.svelte';
	import Note from '../components/Note.svelte';
	import { count } from './model';

	interface Props {
		versions: VersionItem[] | null;
		/** The version being compared and its lines, or null. */
		compared: { id: string; lines: LineDiffView[] | null } | null;
		problem: string | null;
		busy: boolean;
		readOnly?: boolean;
		onsave: (name: string) => Promise<boolean>;
		oncompare: (id: string) => void;
		ongoback: (id: string) => void;
		/** Delete a version (Undo brings it back). Resolves with whether it was deleted. */
		ondelete: (id: string) => Promise<boolean>;
		onshow: (line: number) => void;
		onclose: () => void;
	}

	let {
		versions,
		compared,
		problem,
		busy,
		readOnly = false,
		onsave,
		oncompare,
		ongoback,
		ondelete,
		onshow,
		onclose
	}: Props = $props();

	let name = $state('');

	function when(ms: number | null | undefined): string {
		if (ms === null || ms === undefined) return 'Kept by version 1.1.1';
		const d = new Date(ms);
		return d.toLocaleString('en-GB', {
			day: 'numeric',
			month: 'long',
			year: 'numeric',
			hour: '2-digit',
			minute: '2-digit'
		});
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (await onsave(name)) name = '';
	}

	let heading: HTMLHeadingElement | undefined = $state();

	/** Deletes a version; its buttons go, so focus goes to the panel's heading. */
	async function remove(id: string) {
		if (!(await ondelete(id))) return;
		await tick();
		heading?.focus();
	}

	const comparedName = $derived(versions?.find((v) => v.id === compared?.id)?.name ?? '');
</script>

<section class="panel" aria-labelledby="versions-heading">
	<div class="head">
		<h2 id="versions-heading" tabindex="-1" bind:this={heading}>Earlier versions</h2>
		<IconButton label="Close earlier versions" icon="x" size="sm" onclick={onclose} />
	</div>
	{#if !readOnly}
		<form class="save" onsubmit={save}>
			<label class="field">
				<span>Name this version</span>
				<input bind:value={name} maxlength="200" autocomplete="off" />
			</label>
			<Button size="sm" variant="secondary" type="submit" disabled={busy || !name.trim()}>
				Save this version
			</Button>
		</form>
	{/if}
	{#if problem}
		<Note tone="problem" live="polite">{problem}</Note>
	{/if}
	{#if versions === null}
		<p class="hint" role="status">Reading the versions…</p>
	{:else if versions.length === 0}
		<p class="hint">No versions yet. Save one before a big change, so you can go back to it.</p>
	{:else}
		{#if !readOnly && versions.some((v) => v.old)}
			<p class="hint">
				Deleting a version kept by version 1.1.1 only hides it here. Its files are not changed.
			</p>
		{/if}
		<ul class="list">
			{#each [...versions].reverse() as v (v.id)}
				<li class="version" class:open={compared?.id === v.id}>
					<p class="name">{v.name}</p>
					<p class="when">
						{when(v.savedAt)}{#if v.old && v.savedAt != null}, kept by version 1.1.1{/if}
					</p>
					<div class="buttons">
						<Button
							size="sm"
							variant="secondary"
							aria-expanded={compared?.id === v.id}
							aria-controls="version-diff"
							aria-label={`Compare “${v.name}” with now`}
							onclick={() => oncompare(v.id)}
						>
							Compare
						</Button>
						{#if !readOnly}
							<Button
								size="sm"
								variant="quiet"
								disabled={busy}
								aria-label={`Go back to “${v.name}”`}
								onclick={() => ongoback(v.id)}
							>
								Go back
							</Button>
							<Button
								size="sm"
								variant="quiet"
								disabled={busy}
								aria-label={`Delete “${v.name}”`}
								onclick={() => void remove(v.id)}
							>
								Delete
							</Button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	{/if}
	{#if compared}
		<section id="version-diff" class="diff" aria-label={`What changed since “${comparedName}”`}>
			<h3>What changed since “{comparedName}”</h3>
			{#if compared.lines === null}
				<p class="hint" role="status">Comparing…</p>
			{:else if compared.lines.length === 0}
				<p class="hint" role="status">No differences. The transcript reads the same.</p>
			{:else}
				<p class="hint" role="status">
					{compared.lines.length === 1
						? '1 line differs.'
						: `${count(compared.lines.length)} lines differ.`}
					Removed words are struck through; added words are underlined.
				</p>
				<ol class="lines">
					{#each compared.lines as line (line.id)}
						<li>
							<button
								type="button"
								class="time num"
								aria-label={`Show the line at ${line.time}`}
								onclick={() => onshow(line.id)}
							>
								{line.time}
							</button>
							<p class="words">
								{#each line.pieces as piece, i (i)}
									{#if piece.side === 'removed'}
										<del><span class="sr-only">Removed:&nbsp;</span>{piece.text}</del>
									{:else if piece.side === 'added'}
										<ins><span class="sr-only">Added:&nbsp;</span>{piece.text}</ins>
									{:else}
										<span>{piece.text}</span>
									{/if}
								{/each}
								{#if line.timesChanged}<span class="hint">(times differ too)</span>{/if}
							</p>
						</li>
					{/each}
				</ol>
			{/if}
		</section>
	{/if}
</section>

<style>
	.panel {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-3);
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	h2 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	h3 {
		margin: 0;
		font-size: var(--fs-md);
	}
	.save {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-2);
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		flex: 1;
		min-width: 10rem;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.field input {
		height: var(--target-min);
		padding: 0 var(--space-2);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		font-size: var(--fs-base);
	}
	.hint {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.list,
	.lines {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.version {
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface);
	}
	.version.open {
		border-color: var(--border-strong);
	}
	.name {
		margin: 0;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.when {
		margin: 0 0 var(--space-2);
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.diff {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.lines li {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr);
		gap: var(--space-2);
		align-items: start;
	}
	.time {
		min-height: var(--target-min);
		padding: 0 var(--space-1);
		border: none;
		border-radius: var(--r-s);
		background: transparent;
		color: var(--accent-ink);
		font: inherit;
		font-size: var(--fs-sm);
		cursor: pointer;
		text-decoration: underline;
	}
	.words {
		margin: 0;
		padding-top: var(--space-1);
		font-family: var(--font-read);
		line-height: 1.6;
	}
	del {
		color: var(--danger);
		text-decoration-thickness: 2px;
	}
	ins {
		color: var(--ok);
		text-decoration-thickness: 2px;
	}
</style>
