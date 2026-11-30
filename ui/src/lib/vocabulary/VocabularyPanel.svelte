<!--
  Names and words, beside the transcript.

  - Word lists: Church names, Preachers, Bible names and Church words for
    this sermon, and Added words (Add to dictionary's list, for every
    sermon). Add a word or name; remove one (Undo in the toast); Add common
    Bible names.
  - Help the speech model recognise these words next time: the hint switch.
  - Corrections: Find, Replace with, Approved, Match capitals and Whole
    words only, saved as each is changed; Only suggest or Let me apply
    approved corrections; Show what would change; Apply approved
    corrections (it shows what will change and asks first); Undo last
    corrections.
  - Import a list… and Export this list…, in version 1.1.1's file format.

  Every control is a native button, field, check box or list box, so the
  keyboard and screen readers work as usual. Nothing here changes the
  transcript until corrections are applied, and what was heard is kept.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import type {
		CorrectionPolicy,
		CorrectionPreview,
		CorrectionView,
		EditOutcome_Serialize as EditOutcome,
		WordListKind
	} from '../bindings';
	import Button from '../components/Button.svelte';
	import IconButton from '../components/IconButton.svelte';
	import Note from '../components/Note.svelte';
	import Select from '../components/Select.svelte';
	import Switch from '../components/Switch.svelte';
	import type { SelectOption } from '../components/types';
	import { count, plural } from '../transcript/model';
	import { correctionName, vocabulary, type VocabularyFlow } from './vocabulary.svelte';

	interface Props {
		/** The open section (`cuts.key`). */
		cut: number;
		flow?: VocabularyFlow;
		/** Saves typing still on its way, before corrections change lines. */
		beforechange?: () => Promise<void>;
		/** Lines Apply or Undo changed. */
		onlines?: (outcome: EditOutcome) => void;
		/** The words the spelling check knows changed. */
		onwords?: () => void;
		/** Shows a line in the transcript. */
		onshow?: (line: number) => void;
		onclose?: () => void;
		/** Move focus to the panel's heading when it opens. */
		focusOnOpen?: boolean;
		/** What the transcript's Undo would reverse now, when the page knows it. */
		undoKind?: string | null;
	}

	let {
		cut,
		flow = vocabulary,
		beforechange,
		onlines,
		onwords,
		onshow,
		onclose,
		focusOnOpen = false,
		undoKind
	}: Props = $props();

	const uid = $props.id();
	let heading: HTMLHeadingElement | undefined = $state();
	let newTerm = $state('');
	let newFind = $state('');
	let newReplace = $state('');

	$effect(() => {
		flow.hooks = { beforeChange: beforechange, onLines: onlines, onWords: onwords };
	});

	$effect(() => {
		if (flow.cut !== cut) void flow.load(cut);
	});

	onMount(() => {
		if (focusOnOpen) heading?.focus();
	});

	const view = $derived(flow.view);
	/** Undo last corrections only while they are the latest change. */
	const canUndo = $derived(
		undoKind === undefined ? (view?.canUndo ?? false) : undoKind === 'corrections'
	);
	const shown = $derived(flow.shown);
	const listOptions: SelectOption[] = $derived(
		(view?.lists ?? []).map((l) => ({
			value: l.kind,
			label: `${l.name} (${count(l.terms.length)})`
		}))
	);
	const POLICIES: SelectOption[] = [
		{ value: 'suggest', label: 'Only suggest corrections' },
		{ value: 'approved', label: 'Let me apply approved corrections' }
	];

	async function addTerm(e: SubmitEvent) {
		e.preventDefault();
		if (!newTerm.trim()) {
			flow.refusal = 'Type a word or name to add.';
			return;
		}
		if (await flow.addTerm(newTerm)) newTerm = '';
	}

	async function removeTerm(term: string, index: number) {
		if (!(await flow.removeTerm(term))) return;
		await tick();
		const next =
			document.getElementById(`${uid}-term-${index}`) ??
			document.getElementById(`${uid}-term-${index - 1}`) ??
			document.getElementById(`${uid}-new-term`);
		next?.focus();
	}

	async function addCorrection(e: SubmitEvent) {
		e.preventDefault();
		if (!newFind) {
			flow.refusal = 'Type the words to find.';
			return;
		}
		if (await flow.addCorrection(newFind, newReplace)) {
			newFind = '';
			newReplace = '';
			document.getElementById(`${uid}-new-find`)?.focus();
		}
	}

	function commit(c: CorrectionView, key: 'find' | 'replace', value: string) {
		if (c[key] === value) return;
		void flow.setCorrection({ ...c, [key]: value });
	}

	function textKey(e: KeyboardEvent, c: CorrectionView, key: 'find' | 'replace') {
		if (e.key === 'Enter') {
			e.preventDefault();
			commit(c, key, (e.currentTarget as HTMLInputElement).value);
		}
	}

	async function removeCorrection(c: CorrectionView, index: number) {
		if (!(await flow.removeCorrection(c))) return;
		await tick();
		const next =
			document.getElementById(`${uid}-find-${index}`) ??
			document.getElementById(`${uid}-find-${index - 1}`) ??
			document.getElementById(`${uid}-new-find`);
		next?.focus();
	}

	async function startApply() {
		await flow.startApply();
		await tick();
		if (flow.confirming) document.getElementById(`${uid}-confirm`)?.focus();
	}

	async function apply() {
		await flow.apply();
		await tick();
		document.getElementById(`${uid}-undo`)?.focus();
	}

	async function cancelApply() {
		flow.cancelApply();
		await tick();
		document.getElementById(`${uid}-apply`)?.focus();
	}

	const previewLines = $derived(flow.preview?.reduce((n, c) => n + c.lines.length, 0) ?? 0);
	const confirmLines = $derived(flow.confirming?.reduce((n, c) => n + c.lines.length, 0) ?? 0);
</script>

{#snippet changes(list: CorrectionPreview[])}
	<ul class="changes">
		{#each list as c (c.correction.id)}
			<li>
				<h4>
					{correctionName(c.correction)}
					{#if !c.correction.approved}<span class="tag">Not approved</span>{/if}
				</h4>
				<p class="hint">{plural(c.lines.length, 'line')}</p>
				<ol class="lines">
					{#each c.lines as line (line.id)}
						<li>
							<button
								type="button"
								class="time num"
								aria-label={`Show the line at ${line.time}`}
								title={`Show the line at ${line.spokenTime}`}
								onclick={() => onshow?.(line.id)}
							>
								{line.time}
							</button>
							<div class="words">
								<p><span class="label">Now</span> <del>{line.before}</del></p>
								<p><span class="label">After</span> <ins>{line.after}</ins></p>
							</div>
						</li>
					{/each}
				</ol>
			</li>
		{/each}
	</ul>
{/snippet}

<section class="panel" aria-labelledby="{uid}-heading">
	<div class="head">
		<h2 id="{uid}-heading" tabindex="-1" data-names-heading bind:this={heading}>Names and words</h2>
		{#if onclose}
			<IconButton label="Close Names and words" icon="x" size="sm" onclick={onclose} />
		{/if}
	</div>
	<p class="hint">
		Names and words help the spelling check and the speech model. Nothing here changes the
		transcript until you apply corrections, and what was heard is always kept.
	</p>

	{#if flow.problem}
		<Note tone="problem" live="polite">{flow.problem}</Note>
	{:else if !view}
		<p class="hint" role="status">Reading Names and words…</p>
	{:else}
		{#if flow.refusal}
			<Note tone="caution" live="polite">{flow.refusal}</Note>
		{/if}

		<section class="part" aria-labelledby="{uid}-lists">
			<h3 id="{uid}-lists">Word lists</h3>
			<Select
				label="List"
				size="sm"
				options={listOptions}
				value={flow.list}
				onchange={(e: Event & { currentTarget: HTMLSelectElement }) =>
					(flow.list = e.currentTarget.value as WordListKind)}
			/>
			{#if flow.list === 'added'}
				<p class="hint">
					Words you added with Add to dictionary. Every sermon’s spelling check knows them.
				</p>
			{/if}
			<form class="add" onsubmit={addTerm}>
				<label class="field">
					<span>Add to {shown?.name ?? 'the list'}</span>
					<input
						id="{uid}-new-term"
						bind:value={newTerm}
						maxlength="200"
						autocomplete="off"
						spellcheck="false"
					/>
				</label>
				<Button size="sm" variant="secondary" type="submit" disabled={flow.busy}>Add</Button>
			</form>
			{#if flow.list === 'bible'}
				<Button size="sm" variant="quiet" disabled={flow.busy} onclick={() => flow.addBibleNames()}>
					Add common Bible names
				</Button>
			{/if}
			{#if shown && shown.terms.length}
				<ul class="terms" aria-label={shown.name}>
					{#each shown.terms as term, i (term)}
						<li>
							<span class="term">{term}</span>
							<IconButton
								id="{uid}-term-{i}"
								label={`Remove ${term}`}
								icon="x"
								size="sm"
								tooltip={false}
								disabled={flow.busy}
								onclick={() => void removeTerm(term, i)}
							/>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="hint">No words in {shown?.name ?? 'this list'} yet.</p>
			{/if}
		</section>

		<div class="part">
			<Switch
				label="Help the speech model recognise these words next time"
				description="Used the next time this recording is processed. It does not change the transcript now."
				checked={view.hints}
				disabled={flow.busy}
				onchange={(on: boolean) => void flow.setHints(on)}
			/>
		</div>

		<section class="part" aria-labelledby="{uid}-corrections">
			<h3 id="{uid}-corrections">Corrections</h3>
			<p class="hint">
				A correction finds words in the transcript and replaces them, line by line, when you apply
				it.
			</p>
			<Select
				label="When corrections are approved"
				size="sm"
				options={POLICIES}
				value={view.policy}
				disabled={flow.busy}
				onchange={(e: Event & { currentTarget: HTMLSelectElement }) =>
					void flow.setPolicy(e.currentTarget.value as CorrectionPolicy)}
			/>
			{#if view.corrections.length}
				<ol class="rules" aria-label="Corrections">
					{#each view.corrections as c, i (c.id)}
						<li class="rule" aria-label={`Correction ${i + 1}: ${correctionName(c)}`}>
							<label class="field">
								<span>Find</span>
								<input
									id="{uid}-find-{i}"
									value={c.find}
									maxlength="200"
									autocomplete="off"
									spellcheck="false"
									onchange={(e) => commit(c, 'find', e.currentTarget.value)}
									onkeydown={(e) => textKey(e, c, 'find')}
								/>
							</label>
							<label class="field">
								<span>Replace with</span>
								<input
									value={c.replace}
									maxlength="200"
									autocomplete="off"
									spellcheck="false"
									onchange={(e) => commit(c, 'replace', e.currentTarget.value)}
									onkeydown={(e) => textKey(e, c, 'replace')}
								/>
							</label>
							<div class="checks">
								<label>
									<input
										type="checkbox"
										checked={c.approved}
										disabled={flow.busy}
										onchange={(e) =>
											void flow.setCorrection({ ...c, approved: e.currentTarget.checked })}
									/>
									Approved
								</label>
								<label>
									<input
										type="checkbox"
										checked={c.matchCase}
										disabled={flow.busy}
										onchange={(e) =>
											void flow.setCorrection({ ...c, matchCase: e.currentTarget.checked })}
									/>
									Match capitals
								</label>
								<label>
									<input
										type="checkbox"
										checked={c.wholeWord}
										disabled={flow.busy}
										onchange={(e) =>
											void flow.setCorrection({ ...c, wholeWord: e.currentTarget.checked })}
									/>
									Whole words only
								</label>
								<Button
									size="sm"
									variant="quiet"
									icon="x"
									disabled={flow.busy}
									aria-label={`Remove the correction ${correctionName(c)}`}
									onclick={() => void removeCorrection(c, i)}
								>
									Remove
								</Button>
							</div>
						</li>
					{/each}
				</ol>
			{:else}
				<p class="hint">No corrections yet.</p>
			{/if}

			<form class="new-rule" onsubmit={addCorrection} aria-labelledby="{uid}-new-rule">
				<h4 id="{uid}-new-rule">Add a correction</h4>
				<label class="field">
					<span>Find</span>
					<input
						id="{uid}-new-find"
						bind:value={newFind}
						maxlength="200"
						autocomplete="off"
						spellcheck="false"
					/>
				</label>
				<label class="field">
					<span>Replace with</span>
					<input bind:value={newReplace} maxlength="200" autocomplete="off" spellcheck="false" />
				</label>
				<Button size="sm" variant="secondary" type="submit" icon="plus" disabled={flow.busy}>
					Add the correction
				</Button>
			</form>

			{#if view.policy === 'suggest'}
				<p class="hint">
					To apply corrections, choose “Let me apply approved corrections” and tick Approved.
				</p>
			{:else}
				<p class="hint">
					{view.ready === 0
						? 'No approved correction matches the transcript now.'
						: `${plural(view.ready, 'approved correction')} would change the transcript.`}
				</p>
			{/if}
			<div class="buttons">
				<Button
					size="sm"
					variant="secondary"
					aria-expanded={flow.preview !== null}
					aria-controls="{uid}-preview"
					onclick={() => void flow.showPreview()}
				>
					Show what would change
				</Button>
				<Button
					id="{uid}-apply"
					size="sm"
					variant="secondary"
					disabled={flow.busy || view.policy !== 'approved' || view.ready === 0}
					onclick={() => void startApply()}
				>
					Apply approved corrections…
				</Button>
				<Button
					id="{uid}-undo"
					size="sm"
					variant="quiet"
					icon="undo"
					disabled={flow.busy || !canUndo}
					onclick={() => void flow.undo()}
				>
					Undo last corrections
				</Button>
			</div>

			{#if flow.confirming}
				<section
					id="{uid}-confirm"
					class="confirm"
					tabindex="-1"
					aria-labelledby="{uid}-confirm-heading"
				>
					<h4 id="{uid}-confirm-heading">Apply these corrections?</h4>
					<p>
						{plural(flow.confirming.length, 'correction')} will change {plural(
							confirmLines,
							'line'
						)}. This changes the corrected text. What was heard is kept, and you can undo this.
					</p>
					{@render changes(flow.confirming)}
					<div class="buttons">
						<Button size="sm" variant="primary" disabled={flow.busy} onclick={() => void apply()}>
							Apply these corrections
						</Button>
						<Button size="sm" variant="quiet" onclick={() => void cancelApply()}>Cancel</Button>
					</div>
				</section>
			{/if}

			{#if flow.preview}
				<section id="{uid}-preview" class="preview" aria-labelledby="{uid}-preview-heading">
					<h4 id="{uid}-preview-heading">What would change</h4>
					{#if flow.preview.length === 0}
						<p class="hint">Nothing would change.</p>
					{:else}
						<p class="hint">
							{plural(flow.preview.length, 'correction')} would change {plural(
								previewLines,
								'line'
							)}. Words now are struck through; words after are underlined.
						</p>
						{@render changes(flow.preview)}
					{/if}
				</section>
			{/if}
		</section>

		<section class="part" aria-labelledby="{uid}-share">
			<h3 id="{uid}-share">Share a list</h3>
			<p class="hint">
				Use the lists of another sermon or another computer. An imported list replaces this
				sermon’s, and its corrections need approving again.
			</p>
			<div class="buttons">
				<Button
					size="sm"
					variant="quiet"
					icon="import"
					disabled={flow.busy}
					onclick={() => void flow.importList()}
				>
					Import a list…
				</Button>
				<Button
					size="sm"
					variant="quiet"
					icon="send"
					disabled={flow.busy}
					onclick={() => void flow.exportList()}
				>
					Export this list…
				</Button>
			</div>
		</section>
	{/if}
	<p class="sr-only" role="status" aria-live="polite">{flow.message}</p>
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
	h4 {
		margin: 0;
		font-size: var(--fs-sm);
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.part {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.hint {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.add,
	.new-rule {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-2);
	}
	.new-rule {
		padding: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
	}
	.new-rule h4 {
		flex-basis: 100%;
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		flex: 1;
		min-width: 8rem;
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
	.terms,
	.rules,
	.changes,
	.lines {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.terms li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		padding-left: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--r-s);
		background: var(--surface);
	}
	.term {
		overflow-wrap: anywhere;
	}
	.rules {
		gap: var(--space-2);
	}
	.rule {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface);
	}
	.checks {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		font-size: var(--fs-sm);
	}
	.checks label {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--target-min);
	}
	.checks input {
		width: 1.1rem;
		height: 1.1rem;
		accent-color: var(--accent);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.confirm,
	.preview {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-2);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
		background: var(--surface);
	}
	.confirm p {
		margin: 0;
		font-size: var(--fs-sm);
	}
	.changes {
		gap: var(--space-3);
	}
	.tag {
		margin-left: var(--space-1);
		padding: 0 var(--space-1);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		font-size: var(--fs-xs);
		font-weight: 400;
		color: var(--muted);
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
	.words p {
		margin: 0;
		font-family: var(--font-read);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.label {
		font-family: var(--font-ui);
		font-size: var(--fs-xs);
		color: var(--muted);
	}
	del {
		color: var(--danger);
		text-decoration-thickness: 2px;
	}
	ins {
		color: var(--ok);
		text-decoration-thickness: 2px;
	}
	@media (forced-colors: active) {
		.checks input {
			accent-color: auto;
		}
	}
</style>
