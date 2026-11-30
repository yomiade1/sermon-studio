<!--
  Lines and timings: a side panel beside the transcript (1.1.1's "Edit
  lines and timings", "Tidy paragraphs" and "Suggest tidier wording").

  - This line: the line the cursor is in, its start and end times (Change
    times), Join with the next line (or the selected lines), Split at the
    cursor (Enter in the text does the same) and Remove.
  - Add a line: its start, end and words.
  - Readable paragraphs: Tidy paragraphs, when 1.1.1 kept paragraphs shaped
    by hand.
  - Suggest tidier wording: an optional test feature. The suggestion goes to
    Passages to check; it changes nothing until a person listens and uses
    it there.

  Every change is one undo step. `target` is the line the cursor is in;
  `onchanged` lets the Transcript page read the lines again.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Field from '../components/Field.svelte';
	import IconButton from '../components/IconButton.svelte';
	import Note from '../components/Note.svelte';
	import {
		cues,
		type CuesFlow,
		type CuesOutcome,
		type LineAction,
		type LineTarget
	} from './cues.svelte';
	import { parseTime, timeText } from './times';

	interface Props {
		/** The sermon (`cuts.key`). */
		cut: number;
		target: LineTarget | null;
		flow?: CuesFlow;
		onchanged?: (outcome: CuesOutcome, action: LineAction | 'tidy' | 'suggest') => void;
		onclose?: () => void;
	}

	let { cut, target, flow = cues, onchanged, onclose }: Props = $props();

	const uid = $props.id();

	$effect(() => {
		void flow.load(cut);
	});

	// The times of the line the cursor is in, kept as typed until it moves.
	let start = $state('');
	let end = $state('');
	let startError = $state('');
	let endError = $state('');
	let shownFor = -1;
	$effect(() => {
		const t = target;
		const key = t ? t.id * 1e9 + t.start * 7 + t.end : -1;
		if (key === shownFor) return;
		shownFor = key;
		start = t ? timeText(t.start) : '';
		end = t ? timeText(t.end) : '';
		startError = '';
		endError = '';
	});

	// A new line.
	let addStart = $state('');
	let addEnd = $state('');
	let addText = $state('');
	let addErrors = $state({ start: '', end: '', text: '' });

	const view = $derived(flow.view);
	const many = $derived((target?.selected.length ?? 0) > 1);
	const canSplit = $derived(!!target && target.at > 0 && target.at < target.text.length && !many);
	const busy = $derived(flow.busy || flow.suggesting);

	const TIME_HINT = 'Minutes and seconds, such as 1:02.5';

	function time(text: string): { ms: number | null; error: string } {
		const ms = parseTime(text);
		return { ms, error: ms === null ? 'Type a time such as 1:02.5.' : '' };
	}

	async function send(action: LineAction) {
		const done = await flow.act(action);
		if (done) onchanged?.(done, action);
		return done;
	}

	async function retime(e: SubmitEvent) {
		e.preventDefault();
		if (!target) return;
		const a = time(start);
		const b = time(end);
		startError = a.error;
		endError = b.error;
		if (a.ms === null || b.ms === null) {
			document.getElementById(a.ms === null ? `${uid}-start` : `${uid}-end`)?.focus();
			return;
		}
		await send({ kind: 'retime', line: target.id, startMs: a.ms, endMs: b.ms });
	}

	function join() {
		if (!target) return;
		const lines = many ? target.selected : target.next !== null ? [target.id, target.next] : [];
		void send({ kind: 'join', lines });
	}

	function split() {
		if (target) void send({ kind: 'split', line: target.id, at: target.at });
	}

	function remove() {
		if (target) void send({ kind: 'remove', lines: many ? target.selected : [target.id] });
	}

	async function add(e: SubmitEvent) {
		e.preventDefault();
		const a = time(addStart);
		const b = time(addEnd);
		addErrors = {
			start: a.error,
			end: b.error,
			text: addText.trim() ? '' : 'Type the words for the new line.'
		};
		const first = addErrors.start
			? `${uid}-add-start`
			: addErrors.end
				? `${uid}-add-end`
				: addErrors.text
					? `${uid}-add-text`
					: null;
		if (first || a.ms === null || b.ms === null) {
			if (first) document.getElementById(first)?.focus();
			return;
		}
		const done = await send({ kind: 'add', startMs: a.ms, endMs: b.ms, text: addText });
		if (done) {
			addStart = '';
			addEnd = '';
			addText = '';
		}
	}

	async function tidy() {
		const done = await flow.tidy();
		if (done) onchanged?.(done, 'tidy');
	}

	async function suggest() {
		if (!target) return;
		const done = await flow.suggest(target.id);
		if (done) onchanged?.(done, 'suggest');
	}

	/** Fills in the new line's times: after the line the cursor is in. */
	function fromCursor() {
		if (!target) return;
		addStart = timeText(target.end);
		addEnd = timeText(Math.min(view?.length ?? target.end + 2000, target.end + 2000));
	}
</script>

<section class="panel" aria-labelledby="{uid}-title">
	<div class="head">
		<h2 id="{uid}-title">Lines and timings</h2>
		{#if onclose}
			<IconButton label="Close lines and timings" icon="x" size="sm" onclick={onclose} />
		{/if}
	</div>
	<p class="hint">Each change is one step. Undo reverses it.</p>

	{#if flow.problem}
		<Note tone="problem" title="Not available">{flow.problem}</Note>
	{/if}
	{#if flow.refusal}
		<Note tone="problem" title="Nothing was changed" live="assertive">{flow.refusal}</Note>
	{/if}

	<section class="part" aria-labelledby="{uid}-line">
		<h3 id="{uid}-line">This line</h3>
		{#if target}
			<p class="where num">
				Line {target.index + 1}, from {timeText(target.start)} to {timeText(target.end)}
			</p>
			<p class="quote">{target.text || '(no words)'}</p>
			<form class="times" onsubmit={retime} aria-label="Times of line {target.index + 1}">
				<Field
					id="{uid}-start"
					label="Start"
					size="sm"
					bind:value={start}
					error={startError}
					autocomplete="off"
					inputmode="decimal"
				/>
				<Field
					id="{uid}-end"
					label="End"
					size="sm"
					bind:value={end}
					error={endError}
					autocomplete="off"
					inputmode="decimal"
				/>
				<p class="hint wide">{TIME_HINT}</p>
				<Button size="sm" type="submit" disabled={busy}>Change times</Button>
			</form>
			<div class="btns">
				<Button size="sm" onclick={join} disabled={busy || (!many && target.next === null)}>
					{many ? `Join ${target.selected.length} selected lines` : 'Join with next line'}
				</Button>
				<Button
					size="sm"
					onclick={split}
					disabled={busy || !canSplit}
					aria-describedby="{uid}-split-hint"
				>
					Split at the cursor
				</Button>
				<Button size="sm" onclick={remove} disabled={busy}>
					{many ? `Remove ${target.selected.length} selected lines` : 'Remove line'}
				</Button>
			</div>
			<p class="hint" id="{uid}-split-hint">
				Put the cursor between two words, then split. Enter in the text does the same.
			</p>
		{:else}
			<p class="hint">Put the cursor in a line of the transcript.</p>
		{/if}
	</section>

	<section class="part" aria-labelledby="{uid}-add">
		<h3 id="{uid}-add">Add a line</h3>
		<form class="add" onsubmit={add} novalidate>
			<div class="pair">
				<Field
					id="{uid}-add-start"
					label="Start"
					size="sm"
					bind:value={addStart}
					error={addErrors.start}
					autocomplete="off"
					inputmode="decimal"
				/>
				<Field
					id="{uid}-add-end"
					label="End"
					size="sm"
					bind:value={addEnd}
					error={addErrors.end}
					autocomplete="off"
					inputmode="decimal"
				/>
			</div>
			<Field
				id="{uid}-add-text"
				label="Words"
				size="sm"
				bind:value={addText}
				error={addErrors.text}
				autocomplete="off"
			/>
			<p class="hint">
				{TIME_HINT}. The line goes in order of its start time{view
					? `, between 0:00 and ${timeText(view.length)}`
					: ''}.
			</p>
			<div class="btns">
				<Button size="sm" variant="quiet" onclick={fromCursor} disabled={!target}>
					Use the time after this line
				</Button>
				<Button size="sm" type="submit" disabled={busy}>Add line</Button>
			</div>
		</form>
	</section>

	<section class="part" aria-labelledby="{uid}-tidy">
		<h3 id="{uid}-tidy">Readable paragraphs</h3>
		{#if view?.canTidy}
			<p class="hint">
				These paragraphs were shaped by hand in version 1.1.1. Tidy paragraphs makes them again from
				the lines. The words do not change, and the old text stays in Earlier versions.
			</p>
			<div class="btns">
				<Button size="sm" onclick={() => void tidy()} disabled={busy}>Tidy paragraphs</Button>
			</div>
		{:else if view}
			<p class="hint">The paragraphs are made from the lines. There is nothing to tidy.</p>
		{/if}
	</section>

	<section class="part" aria-labelledby="{uid}-wording">
		<h3 id="{uid}-wording">Suggest tidier wording</h3>
		{#if view?.wording.state === 'ready'}
			<p class="hint">
				A helper on this computer suggests tidier wording for this line. It goes to Passages to
				check. Nothing changes until you listen and use it there.
			</p>
			<div class="btns">
				{#if flow.suggesting}
					<p class="working" role="status">Making a suggestion…</p>
					<Button size="sm" onclick={() => void flow.stop()}>Stop</Button>
				{:else}
					<Button size="sm" onclick={() => void suggest()} disabled={busy || !target}>
						Suggest tidier wording
					</Button>
				{/if}
			</div>
		{:else if view?.wording.state === 'unavailable'}
			<p class="hint">{view.wording.message}</p>
		{/if}
	</section>

	<p class="sr-only" role="status" aria-live="polite">{flow.message}</p>
</section>

<style>
	.panel {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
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
	.part {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	.hint,
	.where,
	.working {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.quote {
		margin: 0;
		font-family: var(--font-read);
		font-size: var(--fs-md);
		line-height: 1.45;
		color: var(--text);
		overflow-wrap: anywhere;
	}
	.times,
	.pair {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-2);
		align-items: end;
	}
	.times .wide {
		grid-column: 1 / -1;
	}
	.add {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.btns {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
	}
	@media (forced-colors: active) {
		.part {
			border-top-color: CanvasText;
		}
	}
</style>
