<!--
  Speakers: a side panel beside the transcript (1.1.1's "Speakers in this
  recording" window).

  - How many speakers? and Guess who is speaking, with Stop while it runs.
    A guess replaces the speakers and parts; Undo brings them back.
  - The speakers: Add a speaker and Rename. Names only apply to this
    recording.
  - Who is the preacher?
  - The parts table, this sermon's or the whole service's, a page at a
    time: when (a button that opens its times), speaker, talking over,
    checked, Listen (Alt+P plays the part with focus) and Remove; Add a part
    at the playhead.
  - Undo reverses the sermon's latest step.

  Every change is saved at once, as one undo step on the sermon's history.
  Mount it with the sermon's project id and cut id. `listen` plays a range
  of the service (the shared player plays the service's audio when it is
  left out); `position` says where the playhead is, in milliseconds.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Button from '../components/Button.svelte';
	import IconButton from '../components/IconButton.svelte';
	import Note from '../components/Note.svelte';
	import SegmentedControl from '../components/SegmentedControl.svelte';
	import type { SegmentOption } from '../components/types';
	import { player, spoken } from '../player/index';
	import { sameSource, type AudioSource } from '../player/source';
	import { speakers, PAGE_SIZE, type PartView, type SpeakersFlow } from './speakers.svelte';
	import { partTime, readPartTime } from './time';

	interface Props {
		project: string;
		cut: string;
		flow?: SpeakersFlow;
		/** Plays the service's audio from `startMs` to `endMs`. */
		listen?: (startMs: number, endMs: number) => void;
		/** Where the playhead is in the service, in milliseconds. */
		position?: () => number;
	}

	let { project, cut, flow = speakers, listen, position }: Props = $props();

	/** Listen plays at most this long (1.1.1 `preview_turn`). */
	const LISTEN_MS = 10_000;

	const uid = $props.id();
	let root: HTMLElement | undefined = $state();
	let heading: HTMLHeadingElement | undefined = $state();
	/** The part whose times are open, and the times being typed. */
	let timing: { id: number; start: string; end: string; problem: string | null } | null =
		$state(null);
	/** The speaker being renamed, or `new` for Add a speaker. */
	let naming: { key: string; name: string } | null = $state(null);
	/** The part Alt+P plays: the one last focused. */
	let current: number | null = $state(null);

	const SHOWING: SegmentOption[] = [
		{ value: 'sermon', label: 'This sermon' },
		{ value: 'service', label: 'Whole service' }
	];

	$effect(() => {
		void flow.load(project, cut);
	});

	const view = $derived(flow.view);
	const speakerOptions = $derived([
		{ value: '', label: 'Not known' },
		...(view?.speakers ?? []).map((s) => ({ value: s.key, label: s.name }))
	]);
	const preacherOptions = $derived([
		{ value: '', label: 'Not chosen' },
		...(view?.speakers ?? []).map((s) => ({ value: s.key, label: s.name }))
	]);
	const first = $derived(Math.min(flow.page, flow.pages - 1) * PAGE_SIZE);

	/** The element with this id in the panel. */
	function byId(id: string): HTMLElement | null {
		return root?.ownerDocument.getElementById(id) ?? null;
	}

	// Focus what the last change asked for, once the panel has drawn.
	$effect(() => {
		const target = flow.focus;
		if (!target) return;
		void tick().then(() => {
			if (flow.focus !== target) return;
			flow.focus = null;
			if (target.startsWith('part:')) {
				const id = Number(target.slice(5));
				current = id;
				byId(`${uid}-when-${id}`)?.focus();
			} else if (target.startsWith('speaker:')) {
				byId(`${uid}-rename-${target.slice(8)}`)?.focus();
			} else if (target === 'table') {
				byId(`${uid}-add-part`)?.focus();
			} else {
				heading?.focus();
			}
		});
	});

	/** "Part 3, 6 minutes, 11 seconds". */
	function partName(part: PartView, index: number): string {
		return `part ${index + 1}, ${spoken(part.startMs / 1000)}`;
	}

	function hear(part: PartView) {
		current = part.id;
		const end = Math.min(part.endMs, part.startMs + LISTEN_MS);
		if (listen) {
			listen(part.startMs, end);
			return;
		}
		const source: AudioSource = { project, kind: 'service' };
		if (!sameSource(player.source, source)) player.load(source);
		void player.playRange(part.startMs / 1000, end / 1000);
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === 'p') {
			const part = flow.parts.find((p) => p.id === current) ?? flow.shown[0];
			if (!part) return;
			e.preventDefault();
			hear(part);
		}
	}

	function save(part: PartView, patch: Partial<Omit<PartView, 'id'>>) {
		const next = { ...part, ...patch };
		return flow.change(
			{
				change: 'setPart',
				id: part.id,
				startMs: next.startMs,
				endMs: next.endMs,
				speaker: next.speaker,
				overlap: next.overlap,
				checked: next.checked
			},
			`part:${part.id}`
		);
	}

	async function openTimes(part: PartView) {
		timing = {
			id: part.id,
			start: partTime(part.startMs),
			end: partTime(part.endMs),
			problem: null
		};
		await tick();
		byId(`${uid}-start-${part.id}`)?.focus();
	}

	async function closeTimes() {
		const id = timing?.id;
		timing = null;
		await tick();
		if (id !== undefined) byId(`${uid}-when-${id}`)?.focus();
	}

	async function saveTimes(part: PartView, e: SubmitEvent) {
		e.preventDefault();
		if (!timing) return;
		const start = readPartTime(timing.start);
		const end = readPartTime(timing.end);
		if ('problem' in start || 'problem' in end) {
			timing.problem =
				'problem' in start
					? `Start: ${start.problem}`
					: `End: ${(end as { problem: string }).problem}`;
			byId(`${uid}-start-${part.id}`)?.focus();
			return;
		}
		// A time shown to the tenth and not changed keeps its exact value.
		const startMs = timing.start.trim() === partTime(part.startMs) ? part.startMs : start.ms;
		const endMs = timing.end.trim() === partTime(part.endMs) ? part.endMs : end.ms;
		if (endMs <= startMs) {
			timing.problem = 'The end must come after the start.';
			byId(`${uid}-end-${part.id}`)?.focus();
			return;
		}
		if (await save(part, { startMs, endMs })) await closeTimes();
		else if (timing) timing.problem = flow.refusal?.message ?? null;
	}

	function onEditKey(e: KeyboardEvent, close: () => void) {
		if (e.key === 'Escape') {
			e.preventDefault();
			e.stopPropagation();
			close();
		}
	}

	async function startNaming(key: string, name: string) {
		naming = { key, name };
		await tick();
		byId(`${uid}-name`)?.focus();
	}

	async function stopNaming() {
		const key = naming?.key;
		naming = null;
		await tick();
		byId(key === 'new' || !key ? `${uid}-add-speaker` : `${uid}-rename-${key}`)?.focus();
	}

	async function saveName(e: SubmitEvent) {
		e.preventDefault();
		if (!naming) return;
		const { key, name } = naming;
		const done =
			key === 'new'
				? await flow.change({ change: 'addSpeaker', name }, 'new-speaker')
				: await flow.change({ change: 'renameSpeaker', key, name }, `speaker:${key}`);
		if (!done) {
			byId(`${uid}-name`)?.focus();
			return;
		}
		const renamed = key;
		naming = null;
		if (renamed !== 'new') {
			await tick();
			byId(`${uid}-rename-${renamed}`)?.focus();
		}
	}

	function addPart() {
		const at = position?.() ?? player.position * 1000;
		const start = Number.isFinite(at) && at > 0 ? at : (view?.sermonStartMs ?? 0);
		void flow.change({ change: 'addPart', startMs: Math.round(start) }, 'table');
	}

	async function remove(part: PartView) {
		if (timing?.id === part.id) timing = null;
		await flow.change({ change: 'removePart', id: part.id }, `part:${part.id}`);
	}

	function refusedAt(at: string): string | null {
		return flow.refusal?.at === at ? flow.refusal.message : null;
	}
</script>

<!-- Alt+P anywhere in the panel plays the part last focused. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="speakers" aria-labelledby="{uid}-title" bind:this={root} {onkeydown}>
	<header class="head">
		<h2 id="{uid}-title" tabindex="-1" bind:this={heading}>Speakers</h2>
		<p class="hint">
			Mark who is speaking, and choose the preacher. Names only apply to this recording. No voice
			prints are stored.
		</p>
		{#if view}
			<div class="tools">
				<span class="num summary">{view.summary}</span>
				<Button
					variant="quiet"
					size="sm"
					icon="undo"
					disabled={!view.undo || flow.busy || flow.guessing}
					onclick={() => flow.undo()}
				>
					{view.undo ?? 'Undo'}
				</Button>
			</div>
		{/if}
	</header>

	<p class="sr-only" role="status" aria-live="polite">{flow.message}</p>

	{#if flow.loading && !view}
		<p class="hint" role="status">Reading the speakers…</p>
	{:else if flow.problem}
		<Note tone="problem" title="The speakers could not be shown.">{flow.problem}</Note>
	{:else if view}
		<form
			class="guess"
			aria-labelledby="{uid}-guess-title"
			onsubmit={(e) => {
				e.preventDefault();
				void flow.guess();
			}}
		>
			<h3 id="{uid}-guess-title">Guess who is speaking</h3>
			<div class="row">
				<label class="count" for="{uid}-count">How many speakers?</label>
				<input
					id="{uid}-count"
					class="input num small"
					type="number"
					min="1"
					max="12"
					step="1"
					bind:value={flow.count}
					disabled={flow.guessing}
					aria-describedby="{uid}-guess-hint"
				/>
				{#if flow.guessing}
					<Button size="sm" variant="quiet" icon="x" onclick={() => flow.stop()}>Stop</Button>
				{:else}
					<Button type="submit" size="sm" disabled={flow.busy}>Guess</Button>
				{/if}
			</div>
			{#if flow.guessing}
				<p class="working" role="status">Listening… This can take a minute for a long service.</p>
			{/if}
			<p class="hint" id="{uid}-guess-hint">
				Guesses can be wrong, especially when people speak over each other or music is playing.
				Listen before you rely on them.{view.parts.length
					? ' Guessing again replaces the speakers and parts; Undo brings them back.'
					: ''}
			</p>
			{#if refusedAt('guess')}
				<Note tone="problem" live="polite">{refusedAt('guess')}</Note>
			{/if}
		</form>

		<div class="people" aria-labelledby="{uid}-people-title" role="group">
			<h3 id="{uid}-people-title">People speaking</h3>
			{#if view.speakers.length === 0}
				<p class="hint">No speakers yet. Add one, or guess.</p>
			{:else}
				<ul class="names">
					{#each view.speakers as person (person.key)}
						<li>
							{#if naming?.key === person.key}
								<form class="name-form" onsubmit={saveName}>
									<label for="{uid}-name">New name for {person.name}</label>
									<input
										id="{uid}-name"
										class="input"
										type="text"
										autocomplete="off"
										maxlength="200"
										bind:value={naming.name}
										onkeydown={(e) => onEditKey(e, () => void stopNaming())}
									/>
									<div class="btns">
										<Button type="submit" size="sm" disabled={flow.busy}>Save name</Button>
										<Button variant="quiet" size="sm" onclick={() => void stopNaming()}>
											Cancel
										</Button>
									</div>
									{#if refusedAt(`speaker:${person.key}`)}
										<Note tone="problem" live="polite">{refusedAt(`speaker:${person.key}`)}</Note>
									{/if}
								</form>
							{:else}
								<span class="who">
									<span class="person">{person.name}</span>
									<span class="num count-parts">
										{person.parts === 1 ? '1 part' : `${person.parts} parts`}{view.preacher ===
										person.key
											? ' · preacher'
											: ''}
									</span>
								</span>
								<Button
									id="{uid}-rename-{person.key}"
									variant="quiet"
									size="sm"
									aria-label="Rename {person.name}"
									disabled={flow.busy || flow.guessing}
									onclick={() => void startNaming(person.key, person.name)}
								>
									Rename
								</Button>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
			{#if naming?.key === 'new'}
				<form class="name-form" onsubmit={saveName}>
					<label for="{uid}-name">New speaker’s name</label>
					<input
						id="{uid}-name"
						class="input"
						type="text"
						autocomplete="off"
						maxlength="200"
						bind:value={naming.name}
						onkeydown={(e) => onEditKey(e, () => void stopNaming())}
					/>
					<div class="btns">
						<Button type="submit" size="sm" disabled={flow.busy}>Add</Button>
						<Button variant="quiet" size="sm" onclick={() => void stopNaming()}>Cancel</Button>
					</div>
					{#if refusedAt('new-speaker')}
						<Note tone="problem" live="polite">{refusedAt('new-speaker')}</Note>
					{/if}
				</form>
			{:else}
				<Button
					id="{uid}-add-speaker"
					size="sm"
					icon="plus"
					disabled={flow.busy || flow.guessing}
					onclick={() => void startNaming('new', '')}
				>
					Add a speaker
				</Button>
			{/if}

			<div class="preacher">
				<label for="{uid}-preacher">Who is the preacher?</label>
				<select
					id="{uid}-preacher"
					class="input"
					value={view.preacher}
					disabled={flow.busy || flow.guessing}
					onchange={(e) =>
						void flow.change({ change: 'choosePreacher', key: e.currentTarget.value }, 'preacher')}
				>
					{#each preacherOptions as o (o.value)}
						<option value={o.value}>{o.label}</option>
					{/each}
				</select>
				{#if refusedAt('preacher')}
					<Note tone="problem" live="polite">{refusedAt('preacher')}</Note>
				{/if}
			</div>
		</div>

		<div class="parts" aria-labelledby="{uid}-parts-title" role="group">
			<h3 id="{uid}-parts-title">Parts</h3>
			<SegmentedControl
				label="Show parts"
				options={SHOWING}
				value={flow.showing}
				onchange={(v: string) => flow.setShowing(v === 'service' ? 'service' : 'sermon')}
			/>
			<div class="btns">
				<Button
					id="{uid}-add-part"
					size="sm"
					icon="plus"
					disabled={flow.busy || flow.guessing}
					onclick={addPart}
				>
					Add a part
				</Button>
			</div>
			{#if refusedAt('table')}
				<Note tone="problem" live="polite">{refusedAt('table')}</Note>
			{/if}
			{#if flow.parts.length === 0}
				<p class="hint">
					{flow.showing === 'sermon'
						? 'No parts in this sermon. Show the whole service, add a part, or guess.'
						: 'No parts yet. Add a part, or guess.'}
				</p>
			{:else}
				<p class="hint" id="{uid}-keys">Alt+P plays the part you are on.</p>
				<table class="table" aria-labelledby="{uid}-parts-title" aria-describedby="{uid}-keys">
					<colgroup>
						<col class="c-when" />
						<col />
						<col class="c-tick" />
						<col class="c-tick" />
						<col class="c-acts" />
					</colgroup>
					<thead>
						<tr>
							<th scope="col">When</th>
							<th scope="col">Speaker</th>
							<th scope="col">Talking over</th>
							<th scope="col">Checked</th>
							<th scope="col"><span class="sr-only">Actions</span></th>
						</tr>
					</thead>
					<tbody>
						{#each flow.shown as part, i (part.id)}
							{@const index = first + i}
							{@const name = partName(part, index)}
							<tr
								class={['part', current === part.id && 'current']}
								data-part={part.id}
								onfocusin={() => (current = part.id)}
							>
								<th scope="row">
									<button
										type="button"
										class="when num"
										id="{uid}-when-{part.id}"
										aria-expanded={timing?.id === part.id}
										onclick={() =>
											timing?.id === part.id ? void closeTimes() : void openTimes(part)}
									>
										<span class="sr-only">Change the times of part {index + 1}:</span>
										<span>{partTime(part.startMs)}</span>
										<span class="to">to {partTime(part.endMs)}</span>
									</button>
								</th>
								<td>
									<select
										class="input small"
										aria-label="Speaker of {name}"
										value={part.speaker}
										disabled={flow.busy || flow.guessing}
										onchange={(e) => void save(part, { speaker: e.currentTarget.value })}
									>
										{#each speakerOptions as o (o.value)}
											<option value={o.value}>{o.label}</option>
										{/each}
									</select>
								</td>
								<td class="tick">
									<label class="box">
										<input
											type="checkbox"
											aria-label="Talking over: {name}"
											checked={part.overlap}
											disabled={flow.busy || flow.guessing}
											onchange={(e) => void save(part, { overlap: e.currentTarget.checked })}
										/>
									</label>
								</td>
								<td class="tick">
									<label class="box">
										<input
											type="checkbox"
											aria-label="Checked: {name}"
											checked={part.checked}
											disabled={flow.busy || flow.guessing}
											onchange={(e) => void save(part, { checked: e.currentTarget.checked })}
										/>
									</label>
								</td>
								<td class="acts">
									<IconButton
										icon="play"
										size="sm"
										label="Listen to {name}"
										aria-keyshortcuts="Alt+P"
										onclick={() => hear(part)}
									/>
									<IconButton
										icon="x"
										size="sm"
										label="Remove {name}"
										disabled={flow.busy || flow.guessing}
										onclick={() => void remove(part)}
									/>
								</td>
							</tr>
							{#if timing?.id === part.id}
								<tr class="times">
									<td colspan="5">
										<form class="time-form" onsubmit={(e) => saveTimes(part, e)}>
											<div class="pair">
												<label>
													<span>Start</span>
													<input
														id="{uid}-start-{part.id}"
														class="input num small"
														type="text"
														inputmode="decimal"
														autocomplete="off"
														bind:value={timing.start}
														onkeydown={(e) => onEditKey(e, () => void closeTimes())}
													/>
												</label>
												<label>
													<span>End</span>
													<input
														id="{uid}-end-{part.id}"
														class="input num small"
														type="text"
														inputmode="decimal"
														autocomplete="off"
														bind:value={timing.end}
														onkeydown={(e) => onEditKey(e, () => void closeTimes())}
													/>
												</label>
											</div>
											{#if timing.problem}
												<p class="need" role="alert">{timing.problem}</p>
											{/if}
											<div class="btns">
												<Button type="submit" size="sm" disabled={flow.busy}>Save times</Button>
												<Button variant="quiet" size="sm" onclick={() => void closeTimes()}>
													Cancel
												</Button>
											</div>
										</form>
									</td>
								</tr>
							{:else if refusedAt(`part:${part.id}`)}
								<tr class="times">
									<td colspan="5">
										<Note tone="problem" live="polite">{refusedAt(`part:${part.id}`)}</Note>
									</td>
								</tr>
							{/if}
						{/each}
					</tbody>
				</table>
				{#if flow.pages > 1}
					<nav class="pager" aria-label="Pages of parts">
						<Button
							size="sm"
							icon="left"
							disabled={flow.page <= 0}
							onclick={() => flow.goToPage(flow.page - 1)}
						>
							Previous
						</Button>
						<span class="num">
							Parts {first + 1} to {Math.min(first + PAGE_SIZE, flow.parts.length)} of {flow.parts
								.length}
						</span>
						<Button
							size="sm"
							icon="right"
							disabled={flow.page >= flow.pages - 1}
							onclick={() => flow.goToPage(flow.page + 1)}
						>
							Next
						</Button>
					</nav>
				{/if}
			{/if}
		</div>
		<p class="hint">
			Talking over: more than one person speaks in the part. Checked: you listened and the speaker
			is right.
		</p>
	{/if}
</section>

<style>
	.speakers {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
	}
	.head,
	.guess,
	.people,
	.parts,
	.preacher,
	.name-form,
	.time-form {
		display: flex;
		flex-direction: column;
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
	h2:focus {
		outline: none;
	}
	h2:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	.hint,
	.working {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.working {
		color: var(--text);
	}
	.tools,
	.row,
	.pager,
	.btns {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.tools {
		justify-content: space-between;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.pager {
		justify-content: space-between;
		font-size: var(--fs-sm);
	}
	label,
	.count {
		font-size: var(--fs-sm);
		font-weight: 600;
	}
	.input {
		min-height: var(--target-min);
		padding: 0 var(--space-2);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		font-size: var(--fs-sm);
		width: 100%;
		min-width: 0;
	}
	.input.small {
		width: auto;
		max-width: 100%;
	}
	input.small[type='number'] {
		width: 4.5rem;
	}
	.input:disabled {
		color: var(--subtle);
		background: var(--sunken);
	}
	.names {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.names li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		padding: var(--space-1) var(--space-2);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
	}
	.names li:has(.name-form) {
		display: block;
	}
	.who {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	.person {
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.count-parts,
	.summary {
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.table {
		width: 100%;
		table-layout: fixed;
		border-collapse: collapse;
		font-size: var(--fs-sm);
	}
	.c-when {
		width: 5rem;
	}
	.c-tick {
		width: 3.5rem;
	}
	.c-acts {
		width: 4.75rem;
	}
	.table select {
		width: 100%;
	}
	.table th,
	.table td {
		padding: var(--space-1) 2px;
		border-bottom: 1px solid var(--border);
		text-align: left;
		vertical-align: middle;
	}
	thead th {
		font-size: var(--fs-xs);
		font-weight: 600;
		color: var(--muted);
	}
	tr.current {
		background: var(--surface-2);
	}
	.when {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		min-height: var(--target-min);
		padding: 0 var(--space-1);
		border: 1px solid transparent;
		border-radius: var(--r-s);
		background: none;
		color: var(--accent-ink);
		font: inherit;
		font-weight: 400;
		cursor: pointer;
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.when:hover {
		background: var(--accent-soft);
	}
	.when:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: calc(-1 * var(--ring-width));
	}
	.to {
		color: var(--muted);
		text-decoration: none;
	}
	.tick {
		text-align: center;
	}
	/* The whole 32 px square is the target, not the bare checkbox. */
	.tick .box {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--target-min);
		height: var(--target-min);
		cursor: pointer;
	}
	.tick input {
		width: var(--icon-md);
		height: var(--icon-md);
		margin: 0;
	}
	.acts {
		white-space: nowrap;
	}
	.pair {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.pair label {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.pair input {
		width: 7rem;
	}
	.need {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--danger);
	}
	@media (forced-colors: active) {
		tr.current {
			outline: 1px solid CanvasText;
		}
		.when {
			color: LinkText;
		}
	}
</style>
