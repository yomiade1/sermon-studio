<!--
  Passages to check: a side panel beside the transcript (1.1.1's inspector).

  - The progress meter: "3 of 9 checked".
  - Each passage: what kind it is and when it was said, its words, why it is
    listed, and Listen, Keep and Change (Use the suggestion for wording).
    A Bible reference says Matches (the same book as the service passage)
    or Check. A checked passage can be checked again.
  - One at a time, with Previous and Next, or all together.
  - Undo reverses the sermon's latest step.
  - Bible references: every reference in the sermon; choosing one goes to it.

  Mount it with the sermon's project id and cut id. `listen` plays a range
  (the shared player plays the sermon's audio when it is left out), and
  `onshow` lets the transcript show a line.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Button from '../components/Button.svelte';
	import Icon from '../components/Icon.svelte';
	import Note from '../components/Note.svelte';
	import Pill from '../components/Pill.svelte';
	import Switch from '../components/Switch.svelte';
	import { clock, player, spoken } from '../player/index';
	import { sameSource, type AudioSource } from '../player/source';
	import { passages, type Passage, type PassagesFlow } from './passages.svelte';

	interface Props {
		project: string;
		cut: string;
		flow?: PassagesFlow;
		/** Plays the sermon's audio from `startMs` to `endMs`. */
		listen?: (startMs: number, endMs: number) => void;
		/** Shows line `line` (from 0) in the transcript. */
		onshow?: (line: number, startMs: number) => void;
	}

	let { project, cut, flow = passages, listen, onshow }: Props = $props();

	const uid = $props.id();
	let root: HTMLElement | undefined = $state();
	let heading: HTMLHeadingElement | undefined = $state();
	let referencesOpen = $state(false);
	let listenedError = $state(false);

	$effect(() => {
		void flow.load(project, cut);
	});

	// Focus what the last action asked for, once the list has drawn.
	$effect(() => {
		const target = flow.focus;
		if (!target) return;
		void tick().then(() => {
			if (flow.focus !== target) return;
			flow.focus = null;
			if (target === 'heading') {
				heading?.focus();
				return;
			}
			const card = [...(root?.querySelectorAll<HTMLElement>('[data-passage]') ?? [])].find(
				(el) => el.dataset.passage === target
			);
			(card ?? heading)?.focus();
		});
	});

	/** The element with this id in the panel. */
	function byId(id: string): HTMLElement | null {
		return root?.ownerDocument.getElementById(id) ?? null;
	}

	const view = $derived(flow.view);
	const shown = $derived(flow.shown);
	const percent = $derived(view && view.total ? (view.done / view.total) * 100 : 0);

	function sermonAudio(): AudioSource {
		return { project, kind: 'sermon', cut };
	}

	function hear(item: Passage) {
		onshow?.(item.line, item.startMs);
		if (listen) {
			listen(item.startMs, item.endMs);
			return;
		}
		const source = sermonAudio();
		if (!sameSource(player.source, source)) player.load(source);
		const start = item.startMs / 1000;
		const length = Math.max(0.5, Math.min(15, (item.endMs - item.startMs) / 1000));
		void player.playRange(start, start + length);
	}

	function goTo(line: number, startMs: number) {
		if (onshow) {
			onshow(line, startMs);
			return;
		}
		const source = sermonAudio();
		if (!sameSource(player.source, source)) player.load(source);
		player.seek(startMs / 1000);
	}

	async function edit(item: Passage) {
		flow.change(item);
		listenedError = false;
		await tick();
		byId(`${uid}-edit-${item.id}`)?.focus();
	}

	async function save(item: Passage, e: SubmitEvent) {
		e.preventDefault();
		if (item.kind === 'wordingSuggestion' && !flow.listened) {
			listenedError = true;
			byId(`${uid}-edit-${item.id}`)?.focus();
			return;
		}
		listenedError = false;
		await flow.save(item);
	}

	function onEditKey(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.preventDefault();
			e.stopPropagation();
			flow.cancel();
		}
	}

	/** "Bible reference at 0:04", read as "… at 4 seconds". */
	function spokenWhere(item: Passage): string {
		return `${item.kindName} at ${spoken(item.startMs / 1000)}`;
	}
</script>

<section class="passages" aria-labelledby="{uid}-title" bind:this={root}>
	<header class="head">
		<h2 id="{uid}-title" tabindex="-1" bind:this={heading}>Passages to check</h2>
		<p class="hint">Hard-to-hear lines, Bible references and wording suggestions.</p>
		{#if view}
			<div class="meter">
				<div class="meter-line">
					<span class="meter-label" id="{uid}-meter">Passages checked</span>
					<span class="num">{view.summary}</span>
				</div>
				<div
					class="bar"
					role="progressbar"
					aria-labelledby="{uid}-meter"
					aria-valuemin={0}
					aria-valuemax={Math.max(1, view.total)}
					aria-valuenow={view.done}
					aria-valuetext={view.summary}
				>
					<i style:width="{percent}%"></i>
				</div>
			</div>
			<div class="tools">
				<Switch
					label="One at a time"
					checked={flow.oneByOne}
					onchange={(on: boolean) => flow.setOneByOne(on)}
				/>
				<Button
					variant="quiet"
					size="sm"
					icon="undo"
					disabled={!view.undo || flow.busy}
					onclick={() => flow.undo()}
				>
					{view.undo ?? 'Undo'}
				</Button>
			</div>
		{/if}
	</header>

	<p class="sr-only" role="status" aria-live="polite">{flow.message}</p>

	{#if flow.loading && !view}
		<p class="hint" role="status">Reading the passages…</p>
	{:else if flow.problem}
		<Note tone="problem" title="The passages could not be shown.">{flow.problem}</Note>
	{:else if view}
		{#if flow.oneByOne && view.total > 0}
			<nav class="pager" aria-label="One passage at a time">
				<Button size="sm" icon="left" disabled={flow.position <= 1} onclick={() => flow.step(-1)}>
					Previous
				</Button>
				<span class="num">Passage {flow.position} of {view.total}</span>
				<Button
					size="sm"
					icon="right"
					disabled={flow.position >= view.total}
					onclick={() => flow.step(1)}
				>
					Next
				</Button>
			</nav>
		{/if}

		{#if view.total === 0}
			<p class="hint">No hard-to-hear lines, Bible references or wording suggestions were found.</p>
		{:else}
			<ul class="list">
				{#each shown as item (item.id)}
					{@const editing = flow.editing === item.id}
					{@const wording = item.kind === 'wordingSuggestion'}
					<li>
						<article
							class={['card', item.resolved && 'done', editing && 'editing']}
							data-passage={item.id}
							tabindex="-1"
							aria-labelledby="{uid}-k-{item.id} {uid}-s-{item.id}"
							aria-describedby="{uid}-q-{item.id}"
						>
							<div class="kind">
								<Icon
									name={item.kind === 'bibleReference'
										? 'book'
										: item.kind === 'hardToHear'
											? 'volume'
											: 'list'}
									size="sm"
								/>
								<span id="{uid}-k-{item.id}">
									{item.kindName}<span class="sr-only">, {item.label},</span>
									<span class="sr-only">at {spoken(item.startMs / 1000)}</span>
								</span>
								<span class="num when" aria-hidden="true">{clock(item.startMs / 1000)}</span>
								<span class="state" id="{uid}-s-{item.id}">
									{#if item.resolved}
										<Pill tone="done">Checked</Pill>
									{:else if item.matches === true}
										<Pill tone="neutral" icon="check">Matches</Pill>
									{:else if item.matches === false}
										<Pill tone="todo">Check</Pill>
									{:else}
										<span class="sr-only">Not checked yet</span>
									{/if}
								</span>
							</div>
							<div id="{uid}-q-{item.id}">
								<q class="quote">{item.text}</q>
								{#if item.suggestion}
									<p class="suggested">Suggested: <q>{item.suggestion}</q></p>
								{/if}
								<p class="why">{item.why}</p>
							</div>

							{#if flow.refusal?.id === item.id}
								<Note tone="problem" live="polite">{flow.refusal.message}</Note>
							{/if}

							{#if editing}
								<form class="edit" onsubmit={(e) => save(item, e)}>
									{#if wording}
										<label class="tick">
											<input
												id="{uid}-edit-{item.id}"
												type="checkbox"
												bind:checked={flow.listened}
												onkeydown={onEditKey}
												aria-invalid={listenedError ? 'true' : undefined}
												aria-describedby={listenedError ? `${uid}-need-${item.id}` : undefined}
											/>
											I listened, and the new wording keeps the meaning
										</label>
										{#if listenedError}
											<p class="need" id="{uid}-need-{item.id}">
												<Icon name="warn" size="sm" />Listen to the line, then tick the box.
											</p>
										{/if}
									{:else}
										<label class="field" for="{uid}-edit-{item.id}">Corrected words</label>
										<input
											class="input"
											id="{uid}-edit-{item.id}"
											type="text"
											autocomplete="off"
											spellcheck="true"
											bind:value={flow.draft}
											onkeydown={onEditKey}
										/>
									{/if}
									<div class="btns">
										<Button type="submit" variant="primary" size="sm" disabled={flow.busy}>
											{wording ? 'Use this wording' : 'Save change'}
										</Button>
										<Button size="sm" onclick={() => hear(item)} icon="play">Listen</Button>
										<Button variant="quiet" size="sm" onclick={() => flow.cancel()}>Cancel</Button>
									</div>
								</form>
							{:else if item.resolved}
								<div class="btns">
									<Button
										size="sm"
										icon="play"
										aria-label="Listen: {spokenWhere(item)}"
										onclick={() => hear(item)}
									>
										Listen
									</Button>
									<Button
										variant="quiet"
										size="sm"
										disabled={flow.busy}
										aria-label="Check again: {spokenWhere(item)}"
										onclick={() => flow.reopen(item)}
									>
										Check again
									</Button>
								</div>
							{:else}
								<div class="btns">
									<Button
										size="sm"
										icon="play"
										aria-label="Listen: {spokenWhere(item)}"
										onclick={() => hear(item)}
									>
										Listen
									</Button>
									{#if wording && item.blocked.length === 0}
										<Button
											size="sm"
											disabled={flow.busy}
											aria-label="Use the suggestion: {spokenWhere(item)}"
											onclick={() => edit(item)}
										>
											Use the suggestion
										</Button>
									{/if}
									<Button
										size="sm"
										disabled={flow.busy}
										aria-label="{wording
											? 'Keep the current wording'
											: 'Keep as heard'}: {spokenWhere(item)}"
										onclick={() => flow.keep(item)}
									>
										Keep
									</Button>
									{#if !wording}
										<Button
											variant="quiet"
											size="sm"
											disabled={flow.busy}
											aria-label="Change the words: {spokenWhere(item)}"
											onclick={() => edit(item)}
										>
											Change
										</Button>
									{/if}
								</div>
							{/if}
						</article>
					</li>
				{/each}
			</ul>
			{#if view.done === view.total}
				<Note tone="done" title="Every passage is checked.">You can publish now.</Note>
			{/if}
		{/if}

		<div class="refs">
			<button
				type="button"
				class="disclosure"
				aria-expanded={referencesOpen}
				aria-controls="{uid}-refs"
				onclick={() => (referencesOpen = !referencesOpen)}
			>
				<Icon name={referencesOpen ? 'down' : 'right'} size="sm" />
				Bible references
				<span class="num count">({view.references.length})</span>
			</button>
			<div id="{uid}-refs" hidden={!referencesOpen}>
				{#if view.references.length === 0}
					<p class="hint">No Bible references found.</p>
				{:else}
					<ul class="ref-list" aria-label="Bible references found in the transcript">
						{#each view.references as ref, i (i)}
							<li>
								<button type="button" class="ref" onclick={() => goTo(ref.line, ref.startMs)}>
									<span class="ref-label">{ref.label}</span>
									<span class={['tag', ref.matches ? 'matches' : 'check']}>
										<Icon name={ref.matches ? 'check' : 'todo'} size="sm" />
										{ref.matches ? 'Matches' : 'Check'}
									</span>
									<span class="num when" aria-hidden="true">{clock(ref.startMs / 1000)}</span>
									<span class="sr-only">at {spoken(ref.startMs / 1000)}</span>
								</button>
							</li>
						{/each}
					</ul>
				{/if}
				<p class="hint">
					Found in speech. “Matches” means the same book as the service passage{view.servicePassage
						? ` (${view.servicePassage})`
						: ''}. Check each reference against your Bible translation.
				</p>
			</div>
		</div>
	{/if}
</section>

<style>
	.passages {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.head {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	h2 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	h2:focus {
		outline: none;
	}
	h2:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	.hint,
	.why {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.meter {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--fs-sm);
	}
	.meter-line {
		display: flex;
		justify-content: space-between;
		gap: var(--space-2);
		color: var(--muted);
	}
	.meter-label {
		color: var(--text);
		font-weight: 600;
	}
	.bar {
		height: 0.375rem;
		border-radius: var(--r-pill);
		background: var(--sunken);
		overflow: hidden;
	}
	.bar i {
		display: block;
		height: 100%;
		background: var(--ok);
		border-radius: var(--r-pill);
		transition: width var(--dur-fast);
	}
	.tools,
	.pager {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.pager {
		font-size: var(--fs-sm);
	}
	.list,
	.ref-list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.card {
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		padding: var(--space-3);
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		background: var(--surface);
	}
	/* Focus moves here after Keep, so it always shows. */
	.card:focus {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	.card.done {
		background: var(--surface-2);
	}
	.card.editing {
		border-color: var(--border-strong);
	}
	.kind {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--fs-sm);
		font-weight: 600;
		color: var(--muted);
		flex-wrap: wrap;
	}
	.when {
		font-weight: 400;
	}
	.state {
		margin-left: auto;
	}
	.quote,
	.suggested q {
		font-family: var(--font-read);
		font-size: var(--fs-md);
		line-height: 1.45;
		color: var(--text);
	}
	.quote {
		display: block;
	}
	.suggested {
		margin: var(--space-1) 0 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.btns {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1);
	}
	.edit {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.field {
		font-size: var(--fs-sm);
		font-weight: 600;
	}
	.input {
		min-height: var(--target-main);
		padding: 0 var(--space-2);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		width: 100%;
	}
	.tick {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
		font-size: var(--fs-sm);
	}
	.tick input {
		width: var(--icon-md);
		height: var(--icon-md);
		margin: 0;
		flex: none;
	}
	.need {
		margin: 0;
		display: flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--fs-sm);
		color: var(--danger);
	}
	.refs {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.disclosure,
	.ref {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--target-min);
		padding: 0 var(--space-2);
		border: 1px solid transparent;
		border-radius: var(--r-s);
		background: none;
		color: var(--text);
		font: inherit;
		cursor: pointer;
		text-align: left;
		width: 100%;
	}
	.disclosure {
		font-weight: 600;
	}
	.disclosure:hover,
	.ref:hover {
		background: var(--sunken);
	}
	.count {
		color: var(--muted);
		font-weight: 400;
	}
	.ref-label {
		flex: 1;
	}
	.tag {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--fs-sm);
		font-weight: 600;
	}
	.tag.matches {
		color: var(--ok);
	}
	.tag.check {
		color: var(--warn);
	}
	@media (forced-colors: active) {
		.bar {
			border: 1px solid CanvasText;
		}
		.bar i {
			forced-color-adjust: none;
			background: Highlight;
		}
		.card {
			border-color: CanvasText;
		}
	}
</style>
