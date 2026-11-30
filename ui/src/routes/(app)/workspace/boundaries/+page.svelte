<!--
  The Boundaries step: where each sermon section starts and ends
  (1.1.1 `ui/cut_review.py`).

  - The suggestion, with how sure it is, its reasons, the words heard and
    other times.
  - The waveform of the whole service, coloured by part, with the section's
    handles and the playhead.
  - Close-ups of the start and the end: exact time fields with ±1 second,
    10-second Listen buttons, and the words heard around each boundary.
  - What we heard in the service, with Listen.
  - Boundary tools: choose the sermon from the service's lines, and the
    parts of the service.
  - Several sections, with names: add, rename, delete.
  - Approve and continue, which says why when it cannot. With another
    section still to check, that one is shown; once every section is
    approved, the Transcript step opens at once, with focus on its heading
    (it shows the transcript so far until the words are ready).

  Moving a boundary never throws a transcript away (1.1.1 cleared it,
  `cut_review.py:716`): the core keeps every line and, when the section is
  approved again, hides what is now outside and hears only new audio. A
  section a person corrected asks first. Everything goes through the core's
  commands; nothing here reads a file.
-->
<script lang="ts">
	import { page } from '$app/state';
	import Button from '#lib/components/Button.svelte';
	import Field from '#lib/components/Field.svelte';
	import Note from '#lib/components/Note.svelte';
	import Select from '#lib/components/Select.svelte';
	import Sheet from '#lib/components/Sheet.svelte';
	import { toast } from '#lib/components/toasts.svelte.js';
	import { player } from '#lib/player/index.js';
	import {
		clock,
		corePeaks,
		spoken,
		Waveform,
		type Bounds,
		type Section as Part
	} from '#lib/waveform/index.js';
	import { goto } from '$app/navigation';
	import { focusHeading, workspace, workspaceHref } from '#lib/workspace/workspace.svelte.js';
	import { BoundariesState } from './boundaries.svelte';
	import CloseUp from './CloseUp.svelte';
	import HeardTable from './HeardTable.svelte';
	import LinePicker from './LinePicker.svelte';
	import SuggestionNote from './SuggestionNote.svelte';
	import { fieldTime, lengthWords, readTime } from './time';
	import { edgeHints } from './words';

	const id = $derived(page.url.searchParams.get('id') ?? '');
	const ui = new BoundariesState(undefined, (s) => workspace.reportEdits(s));

	$effect(() => {
		if (id) void ui.load(id);
	});

	const data = $derived(ui.data);
	const current = $derived(ui.current);
	const startMs = $derived(current?.startMs ?? 0);
	const endMs = $derived(current?.endMs ?? 0);
	const durationMs = $derived(data?.durationMs ?? 0);
	const lines = $derived(data?.lines ?? []);
	const loadPeaks = $derived(corePeaks(id));
	const parts: Part[] = $derived(
		(data?.parts ?? []).map((p) => ({ startMs: p.startMs, endMs: p.endMs, kind: p.kind }))
	);
	const hints = $derived(edgeHints(lines, startMs, endMs));
	const positionMs = $derived(Math.round(player.position * 1000));
	const suggestion = $derived(data?.suggestion ?? null);
	const atSuggestion = $derived(
		suggestion !== null && suggestion.startMs === startMs && suggestion.endMs === endMs
	);

	let typedStart: string | null = $state(null);
	let typedEnd: string | null = $state(null);
	let typedProblem: string | null = $state(null);
	let renaming = $state(false);
	let newName = $state('');
	let renameError = $state('');

	function move(bounds: Bounds) {
		typedProblem = null;
		void ui.setBounds(bounds.startMs, bounds.endMs);
	}
	const moveStart = (ms: number) => move({ startMs: Math.round(ms), endMs });
	const moveEnd = (ms: number) => move({ startMs, endMs: Math.round(ms) });

	function listen(fromMs: number, toMs: number) {
		void player.playRange(fromMs / 1000, toMs / 1000);
	}
	function listenFrom(ms: number) {
		player.seek(ms / 1000);
		void player.play();
	}

	async function approve() {
		// A time still being typed is read first, as 1.1.1 does.
		let start = startMs;
		let end = endMs;
		for (const [edge, text, at] of [
			['start', typedStart, startMs],
			['end', typedEnd, endMs]
		] as const) {
			if (text === null || text === fieldTime(at)) continue;
			const typed = readTime(text);
			if ('problem' in typed) {
				ui.said = { tone: 'problem', text: `Check the ${edge} time. ${typed.problem}` };
				return;
			}
			if (edge === 'start') start = typed.ms;
			else end = typed.ms;
		}
		if (typedProblem) {
			ui.said = { tone: 'problem', text: typedProblem };
			return;
		}
		if (start !== startMs || end !== endMs) {
			if (!(await ui.setBounds(start, end))) return;
		}
		if (!(await ui.approve())) return;
		player.pause();
		if (!ui.allApproved) return;
		// Every section approved: on to Transcript at once. It shows the
		// transcript so far until the words are ready. The view is read
		// first, so the step is open when the page changes.
		await workspace.load(id);
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
		await goto(workspaceHref(id, 'transcript'), { reset: false });
		await focusHeading('transcript-heading');
	}

	async function addSection() {
		await ui.add();
	}

	function openRename() {
		newName = current?.name ?? '';
		renameError = '';
		renaming = true;
	}

	async function saveName(e: SubmitEvent) {
		e.preventDefault();
		if (!newName.trim()) {
			renameError = 'Type a name for the section.';
			return;
		}
		if (await ui.rename(newName)) renaming = false;
		else renameError = ui.said?.text ?? 'The name was not saved.';
	}

	async function deleteSection() {
		const gone = await ui.remove();
		if (!gone) return;
		if (gone.lines + gone.hiddenLines === 0) {
			toast(`Deleted ${gone.name}.`, {
				action: {
					label: 'Undo',
					run: () => void ui.add(gone.name, gone.startMs, gone.endMs)
				}
			});
		} else toast(`Deleted ${gone.name} and its transcript.`);
	}

	const sectionOptions = $derived(
		ui.sections.map((s) => ({
			value: s.id,
			label: `${s.name} (${clock(s.startMs)} to ${clock(s.endMs)})${s.approved ? ', approved' : ''}`
		}))
	);
</script>

<section class="boundaries" aria-labelledby="step-heading">
	<h2 id="step-heading">Boundaries</h2>

	{#if ui.problem && !data}
		<Note tone="problem">{ui.problem}</Note>
	{:else if !data || !current}
		<p class="hint" role="status">Reading the boundaries…</p>
	{:else}
		<p class="lead">
			Check where the sermon starts and ends. Listen to both points and move them if you need to.
			Nothing is cut from the recording.
		</p>

		<div class="sections" role="group" aria-label="Sections">
			{#if ui.sections.length > 1}
				<Select
					label="Section"
					size="sm"
					options={sectionOptions}
					value={current.id}
					onchange={(e: Event & { currentTarget: HTMLSelectElement }) =>
						ui.choose(e.currentTarget.value)}
				/>
			{:else}
				<p class="one">Section: <strong>{current.name}</strong></p>
			{/if}
			<div class="section-tools">
				<Button size="sm" icon="plus" onclick={addSection}>Add another section</Button>
				<Button size="sm" variant="quiet" onclick={openRename}>Rename</Button>
				{#if ui.sections.length > 1}
					<Button size="sm" variant="quiet" icon="x" onclick={deleteSection}>Delete</Button>
				{/if}
			</div>
		</div>

		<SuggestionNote
			{suggestion}
			using={atSuggestion}
			onstart={moveStart}
			onend={moveEnd}
			onuse={() => suggestion && move({ startMs: suggestion.startMs, endMs: suggestion.endMs })}
		/>

		{#if current.edited}
			<Note title="You corrected this section’s transcript.">
				Moving its start or end keeps every correction. Lines outside the new times are hidden, not
				deleted.
			</Note>
		{/if}
		{#if current.textToUpdate}
			<Note>
				This section’s transcript was made for other times. When you approve, every line is kept:
				lines outside the new times are hidden, and only new audio is listened to.
			</Note>
		{/if}

		<div class="card">
			<Waveform
				{durationMs}
				{loadPeaks}
				startMs={current.startMs}
				endMs={current.endMs}
				{positionMs}
				sections={parts}
				onseek={(ms: number) => player.seek(ms / 1000)}
				onboundschange={(b: Bounds) => move(b)}
			/>
		</div>

		<div class="two">
			<CloseUp
				bind:typed={typedStart}
				edge="start"
				{startMs}
				{endMs}
				{durationMs}
				{lines}
				{loadPeaks}
				hint={hints.start}
				onmove={moveStart}
				onlisten={listen}
				onproblem={(p: string | null) => (typedProblem = p)}
			/>
			<CloseUp
				bind:typed={typedEnd}
				edge="end"
				{startMs}
				{endMs}
				{durationMs}
				{lines}
				{loadPeaks}
				hint={hints.end}
				onmove={moveEnd}
				onlisten={listen}
				onproblem={(p: string | null) => (typedProblem = p)}
			/>
		</div>

		<details class="card" open>
			<summary>What we heard in the service</summary>
			<p class="hint">
				Best guesses from the words recognised in the service. They can be wrong; listen to check.
			</p>
			<HeardTable parts={data.parts} {startMs} {endMs} onlisten={listenFrom} />
		</details>

		<details class="card">
			<summary>Boundary tools</summary>
			<h3>Choose the sermon from the transcript</h3>
			<LinePicker
				{lines}
				onuse={(a: number, b: number) => move({ startMs: a, endMs: b })}
				onlisten={listenFrom}
			/>
			<h3>Parts of the service (best guess)</h3>
			<p class="hint">
				What seems to happen in each 30 seconds of the service. Guesses can overlap and can be
				wrong. Nothing here changes your sermon.
			</p>
			{#if data.guesses.length}
				<ul class="guesses">
					{#each data.guesses as g (g.startMs)}
						<li>
							<span class="num">{clock(g.startMs)} to {clock(g.endMs)}</span>:
							{g.labels || 'nothing heard'}{#if g.evidence.length}. {g.evidence.join(' ')}{/if}
							{#if g.couldBe}It could also be: {g.couldBe}.{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</details>
	{/if}
</section>

{#if data && current}
	<div class="actions">
		{#if ui.said}
			<Note tone={ui.said.tone} live={ui.said.tone === 'problem' ? 'assertive' : 'polite'}>
				{ui.said.text}
			</Note>
		{/if}
		<div class="bar">
			<p class="length">
				Sermon length <strong class="num">{clock(endMs - startMs)}</strong>
				<span class="sr-only">({lengthWords(endMs - startMs)})</span>
				of a <span class="num">{clock(durationMs)}</span> service. From
				<span class="num">{clock(startMs)}</span>
				<span class="sr-only">({spoken(startMs)})</span>
				to <span class="num">{clock(endMs)}</span>.
			</p>
			{#if current.approved}
				<p class="approved" role="status">These boundaries are approved.</p>
			{:else}
				<p class="help">Listen to both points before you approve.</p>
				<Button variant="primary" onclick={approve}>Approve and continue</Button>
			{/if}
		</div>
	</div>
{/if}

{#if ui.ask}
	{@const ask = ui.ask}
	<Sheet
		open={true}
		title={ask.kind === 'move' ? 'Move a corrected section?' : 'Delete this section?'}
		onclose={() => ui.ask === ask && ask.answer(false)}
	>
		<p>{ask.message}</p>
		{#snippet footer()}
			<Button onclick={() => ask.answer(false)}>
				{ask.kind === 'move' ? 'Keep it where it is' : 'Keep the section'}
			</Button>
			<Button variant={ask.kind === 'move' ? 'primary' : 'danger'} onclick={() => ask.answer(true)}>
				{ask.kind === 'move' ? 'Move it' : 'Delete the section'}
			</Button>
		{/snippet}
	</Sheet>
{/if}

<Sheet bind:open={renaming} title="Rename the section">
	<form id="rename-form" onsubmit={saveName}>
		<Field
			label="Section name"
			bind:value={newName}
			error={renameError || undefined}
			maxlength={200}
		/>
	</form>
	{#snippet footer()}
		<Button onclick={() => (renaming = false)}>Cancel</Button>
		<Button variant="primary" type="submit" form="rename-form">Save the name</Button>
	{/snippet}
</Sheet>

<style>
	.boundaries {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		max-width: 72rem;
	}
	h2 {
		margin: 0;
		font-size: var(--fs-xl);
	}
	h3 {
		margin: var(--space-3) 0 var(--space-2);
		font-size: var(--fs-md);
	}
	.lead,
	.hint {
		margin: 0;
		color: var(--muted);
	}
	.hint {
		font-size: var(--fs-sm);
	}
	.sections {
		display: flex;
		align-items: flex-end;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.one {
		margin: 0;
		align-self: center;
	}
	.section-tools {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.card {
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
		background: var(--surface);
		min-width: 0;
	}
	summary {
		padding-block: var(--space-1);
		font-weight: 600;
		cursor: pointer;
	}
	details[open] > summary {
		margin-bottom: var(--space-2);
	}
	.two {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 19rem), 1fr));
		gap: var(--space-4);
	}
	.guesses {
		margin: 0;
		padding-left: var(--space-5);
		max-height: 16rem;
		overflow-y: auto;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.actions {
		position: sticky;
		bottom: 0;
		z-index: 1;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin-top: var(--space-4);
		padding: var(--space-3) 0;
		background: var(--surface);
		border-top: 1px solid var(--border);
	}
	.bar {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.length {
		flex: 1;
		min-width: 12rem;
		margin: 0;
	}
	.help,
	.approved {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
</style>
