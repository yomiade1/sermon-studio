<!--
  The import sheet: one sheet for every way in (the Import button, Ctrl+O,
  the command palette, recordings dropped on the window, several files, a
  folder).

  Empty, it offers Choose files and Choose a folder; the core opens the
  Windows picker. With recordings, it lists each one as the core checks it,
  with a plain message for one that cannot be added, and asks for the
  details: the title and date for each (guessed from the file name), and
  the preacher and church (remembered from last time). Recognition options
  sit behind a disclosure. Start processing is the one main action; Add
  without processing leaves the sermons waiting.

  Focus moves into the sheet when it opens, stays there, and goes back to
  whatever opened it when it closes (Sheet). When recordings arrive, focus
  moves to the first title.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Button from '../components/Button.svelte';
	import Field from '../components/Field.svelte';
	import Icon from '../components/Icon.svelte';
	import Note from '../components/Note.svelte';
	import Select from '../components/Select.svelte';
	import Sheet from '../components/Sheet.svelte';
	import { toast } from '../components/toasts.svelte';
	import type { ImportDone } from '../shell/bridge';
	import { SPEEDS, fieldId, importer, usable, type ImportFlow, type Item } from './import.svelte';

	interface Props {
		/** The import to show; the app's own by default. */
		flow?: ImportFlow;
	}

	let { flow = importer }: Props = $props();

	const number = new Intl.NumberFormat('en-GB');
	const plural = (n: number, one: string, many = `${one}s`) =>
		`${number.format(n)} ${n === 1 ? one : many}`;

	const several = $derived(flow.items.length > 1);
	const single = $derived(!several && flow.candidates.length === 1 ? flow.candidates[0] : null);
	const ready = $derived(flow.chosen.length);
	const title = $derived(
		flow.batch && flow.items.length > 1 ? 'Import recordings' : 'Import a service'
	);
	const languages = $derived(
		(flow.defaults?.languages ?? [{ code: 'en', name: 'English' }]).map((l) => ({
			value: l.code,
			label: l.name
		}))
	);

	/** What the status line says about the recordings. */
	const status = $derived.by(() => {
		const batch = flow.batch;
		if (!batch) return '';
		const total = flow.items.length;
		if (total === 0) {
			return batch.folder
				? `There are no recordings in “${batch.folder}”.`
				: 'There are no recordings to add.';
		}
		const parts: string[] = [];
		if (batch.folder) parts.push(`Found ${plural(total, 'recording')} in “${batch.folder}”.`);
		if (flow.checking && flow.checkedCount < total) {
			parts.push(`Checking ${number.format(flow.checkedCount + 1)} of ${number.format(total)}…`);
		} else if (ready === 0) {
			parts.push('None of these can be added.');
		} else if (total > 1) {
			parts.push(`${plural(ready, 'recording')} ready to add.`);
		}
		if (batch.skipped > 0)
			parts.push(
				`${plural(batch.skipped, 'other file')} ${batch.skipped === 1 ? 'was' : 'were'} left out.`
			);
		if (batch.more) parts.push('Only the first 100 recordings are shown.');
		return parts.join(' ');
	});

	/** Where the guesses came from, in a sentence. */
	const guessed = $derived.by(() => {
		const from = flow.candidates.map((i) => flow.dateFrom[i.id]);
		const bits: string[] = [];
		if (from.length && from.every((f) => f === 'name'))
			bits.push('We read the date from the file name.');
		else if (from.some((f) => f === 'name'))
			bits.push('We read the dates from the file names where we could.');
		const remembered = flow.defaults && (flow.defaults.preacher || flow.defaults.church);
		if (remembered) bits.push('The preacher and church are the ones you gave last time.');
		bits.push('The recording itself is never changed.');
		return bits.join(' ');
	});

	function dateHint(item: Item): string | undefined {
		const from = flow.dateFrom[item.id];
		if (from === 'name') return 'From the file name.';
		if (from === 'changed')
			return 'The file name has no date, so this is the day the file was last changed.';
		if (from === 'today') return 'The file name has no date. Check this is the right day.';
		return undefined;
	}

	// When recordings arrive, move focus to the first title, so it is not
	// left on a button that has gone.
	let shownBatch = 0;
	$effect(() => {
		const id = flow.batch?.id ?? 0;
		const first = flow.candidates[0];
		if (!flow.open || id === 0 || id === shownBatch) return;
		shownBatch = id;
		void tick().then(() => {
			const target = first
				? document.getElementById(fieldId('title', first.id))
				: document.getElementById('import-status');
			target?.focus();
		});
	});

	function told(done: ImportDone, process: boolean): string {
		const n = done.added.length;
		let words =
			n === 0
				? 'Nothing was added.'
				: process
					? n === 1
						? 'Added. It will be processed next. You can keep working.'
						: `${plural(n, 'sermon')} added. They will be processed one at a time. You can keep working.`
					: n === 1
						? 'Added. Start processing when you are ready.'
						: `${plural(n, 'sermon')} added. Start processing when you are ready.`;
		if (done.alreadyThere > 0)
			words += ` ${plural(done.alreadyThere, 'recording')} ${done.alreadyThere === 1 ? 'was' : 'were'} in the library already.`;
		return words;
	}

	async function finish(process: boolean) {
		const done = await flow.finish(process);
		if (done) {
			toast(told(done, process));
			return;
		}
		const first = Object.keys(flow.problems)[0];
		await tick();
		if (first) document.getElementById(first)?.focus();
		else if (flow.problem) document.getElementById('import-problem')?.focus();
	}
</script>

<Sheet bind:open={flow.open} {title} onclose={() => flow.close()}>
	{#if flow.problem}
		<div id="import-problem" tabindex="-1">
			<Note tone="problem" live="assertive">{flow.problem}</Note>
		</div>
	{/if}

	{#if !flow.batch}
		<p class="lede">
			Choose a video or audio file of the whole service. Sermon Studio works from a copy. Your
			original file is never changed, moved or deleted.
		</p>
		<div class="choose">
			<Icon name="import" />
			<p class="what">Drag recordings onto the window, or choose them</p>
			<p class="hint">MP4, MOV, MKV, MP3, M4A, WAV or FLAC. Long recordings are fine.</p>
			<div class="buttons">
				<Button icon="file" disabled={flow.choosing} onclick={() => void flow.choose('files')}>
					Choose files…
				</Button>
				<Button icon="folder" disabled={flow.choosing} onclick={() => void flow.choose('folder')}>
					Choose a folder…
				</Button>
			</div>
		</div>
	{:else}
		<p class="status" id="import-status" role="status" tabindex="-1">{status}</p>
		{#if flow.items.length > 0}
			<ul class="files" aria-label="Recordings">
				{#each flow.items as item (item.id)}
					{@const out = flow.left.has(item.id)}
					{@const bad = item.state !== 'checking' && !usable(item)}
					<li class="file" class:out class:bad>
						<div class="head">
							<Icon name={bad ? 'warn' : 'file'} />
							<div class="what">
								<strong class="name">{item.name}</strong>
								<span class="hint num">
									{#if out}
										Left out of this import
									{:else if item.state === 'checking'}
										Checking…
									{:else}
										{item.about}
									{/if}
								</span>
							</div>
							{#if several && !bad}
								<Button
									size="sm"
									variant="quiet"
									icon={out ? 'undo' : 'x'}
									aria-label={out ? `Put back ${item.name}` : `Leave out ${item.name}`}
									onclick={() => flow.leaveOut(item.id, !out)}
								>
									{out ? 'Put back' : 'Leave out'}
								</Button>
							{:else if !several}
								<Button
									size="sm"
									disabled={flow.choosing}
									aria-label={`Change ${item.name}`}
									onclick={() => void flow.choose('files')}
								>
									Change
								</Button>
							{/if}
						</div>
						{#if bad}
							<p class="why">
								<span class="sr-only">Cannot be added.</span>
								{item.message}
							</p>
						{:else if several && !out}
							<div class="grid2">
								<Field
									id={fieldId('title', item.id)}
									label="Sermon title"
									bind:value={flow.titles[item.id]}
									error={flow.problems[fieldId('title', item.id)]}
									maxlength={200}
									autocomplete="off"
								/>
								<Field
									id={fieldId('date', item.id)}
									label="Date of the service"
									type="date"
									bind:value={flow.dates[item.id]}
									hint={dateHint(item)}
									error={flow.problems[fieldId('date', item.id)]}
								/>
							</div>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}

		{#if single}
			<Field
				id={fieldId('title', single.id)}
				label="Sermon title"
				bind:value={flow.titles[single.id]}
				error={flow.problems[fieldId('title', single.id)]}
				maxlength={200}
				autocomplete="off"
			/>
			<div class="grid2">
				<Field
					id={fieldId('preacher')}
					label="Preacher"
					bind:value={flow.preacher}
					error={flow.problems[fieldId('preacher')]}
					maxlength={200}
					autocomplete="off"
				/>
				<Field
					id={fieldId('date', single.id)}
					label="Date of the service"
					type="date"
					bind:value={flow.dates[single.id]}
					hint={dateHint(single)}
					error={flow.problems[fieldId('date', single.id)]}
				/>
			</div>
			<div class="grid2">
				<Field
					id={fieldId('church')}
					label="Church"
					bind:value={flow.church}
					error={flow.problems[fieldId('church')]}
					maxlength={200}
					autocomplete="off"
				/>
				<Field
					id={fieldId('passage')}
					label="Bible passage"
					placeholder="For example, Romans 8:12–17"
					bind:value={flow.passage}
					error={flow.problems[fieldId('passage')]}
					maxlength={200}
					autocomplete="off"
				/>
			</div>
		{:else if flow.candidates.length > 1}
			<div class="grid2">
				<Field
					id={fieldId('preacher')}
					label="Preacher"
					hint="For every recording here."
					bind:value={flow.preacher}
					error={flow.problems[fieldId('preacher')]}
					maxlength={200}
					autocomplete="off"
				/>
				<Field
					id={fieldId('church')}
					label="Church"
					hint="For every recording here."
					bind:value={flow.church}
					error={flow.problems[fieldId('church')]}
					maxlength={200}
					autocomplete="off"
				/>
			</div>
		{/if}

		{#if flow.candidates.length > 0}
			<p class="hint">{guessed} You can change the details later.</p>
			<details class="options">
				<summary>Recognition options</summary>
				<div class="grid2">
					{#if languages.length > 1}
						<Select label="Language" options={languages} bind:value={flow.language} />
					{/if}
					<Select
						label="Speed or accuracy"
						options={SPEEDS}
						bind:value={flow.speed}
						hint="Most accurate takes longer."
					/>
				</div>
			</details>
		{/if}
	{/if}

	{#snippet footer()}
		<Button variant="quiet" onclick={() => flow.close()}>Cancel</Button>
		{#if flow.batch}
			<Button
				disabled={ready === 0 || flow.checking || flow.adding}
				onclick={() => void finish(false)}
			>
				Add without processing
			</Button>
			<Button
				variant="primary"
				disabled={ready === 0 || flow.checking || flow.adding}
				onclick={() => void finish(true)}
			>
				Start processing
			</Button>
		{/if}
	{/snippet}
</Sheet>

<style>
	.lede,
	.status,
	.hint,
	.why {
		margin: 0;
	}
	.hint {
		color: var(--muted);
		font-size: var(--fs-md);
	}
	.status {
		font-weight: 600;
	}
	.status:focus-visible,
	#import-problem:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	.choose {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-5) var(--space-4);
		border: 1.5px dashed var(--border-strong);
		border-radius: var(--r-l);
		text-align: center;
		color: var(--muted);
	}
	.choose .what {
		margin: 0;
		color: var(--text);
		font-weight: 600;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: var(--space-2);
		padding-top: var(--space-2);
	}
	.files {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.file {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface-2);
	}
	.file.bad {
		border-color: var(--danger);
		background: var(--danger-soft);
	}
	.file.out .name {
		color: var(--muted);
		text-decoration: line-through;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.what {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.name {
		overflow-wrap: anywhere;
	}
	.why {
		color: var(--text);
	}
	.grid2 {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
		gap: var(--space-3);
	}
	.options {
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	.options summary {
		cursor: pointer;
		font-weight: 600;
		min-height: var(--target-min);
		display: flex;
		align-items: center;
	}
	.options summary:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
		border-radius: var(--r-s);
	}
	.options[open] summary {
		margin-bottom: var(--space-3);
	}
	@media (forced-colors: active) {
		.file.bad {
			border: 2px solid CanvasText;
		}
	}
</style>
