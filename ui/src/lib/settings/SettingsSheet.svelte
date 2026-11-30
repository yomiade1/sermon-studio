<!--
  Settings: recognition (speed, with where it runs and threads behind a
  disclosure), files (where new recordings' folders go), appearance, and this
  computer (the audio and video tool, the speech model and the processor).

  Changes apply on Save. Cancel or Escape leaves everything as it was saved;
  the look, which shows as a preview while choosing, goes back too. Opening
  the sheet only looks at the files; "Check the files" hashes them.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Button from '../components/Button.svelte';
	import Note from '../components/Note.svelte';
	import Pill from '../components/Pill.svelte';
	import SegmentedControl from '../components/SegmentedControl.svelte';
	import Select from '../components/Select.svelte';
	import Sheet from '../components/Sheet.svelte';
	import type { SegmentOption, SelectOption } from '../components/types';
	import { toast } from '../components/toasts.svelte';
	import AppearanceSettings from '../shell/AppearanceSettings.svelte';
	import type { DeviceChoice, PartStatus, Speed } from '../shell/bridge';
	import { READINESS, settings, type SettingsFlow } from './settings.svelte';

	interface Props {
		open?: boolean;
		flow?: SettingsFlow;
	}

	let { open = $bindable(false), flow = settings }: Props = $props();

	const id = $props.id();
	let savedOnClose = false;

	const SPEEDS: SegmentOption[] = [
		{ value: 'faster', label: 'Faster' },
		{ value: 'balanced', label: 'Balanced' },
		{ value: 'mostAccurate', label: 'Most accurate' }
	];
	const SPEED_HINTS: Record<Speed, string> = {
		faster: 'Takes about half as long. A few more words may be heard wrong.',
		balanced: 'A good mix of speed and accuracy. Best for most services.',
		mostAccurate: 'Takes longer. Use it for hard-to-hear recordings.'
	};
	const DEVICES: SelectOption[] = [
		{ value: 'auto', label: 'Auto (graphics card when it can be used)' },
		{ value: 'processor', label: 'Processor only' },
		{ value: 'graphicsCard', label: 'Graphics card' }
	];

	const most = $derived(flow.status?.mostThreads ?? 1);
	const threadOptions = $derived<SelectOption[]>([
		{ value: '0', label: `As many as suit this computer (${most})` },
		...Array.from({ length: most }, (_, i) => ({ value: String(i + 1), label: String(i + 1) }))
	]);
	const threads = $derived(String(Math.min(flow.draft.recognition.threads, most)));
	const outputShown = $derived(
		flow.draft.files.outputFolder || flow.status?.usualOutputFolder || 'The usual folder'
	);

	$effect(() => {
		if (open) {
			savedOnClose = false;
			void flow.load();
		}
	});

	function onclose() {
		if (!savedOnClose) flow.cancel();
	}

	async function save() {
		if (await flow.save()) {
			savedOnClose = true;
			open = false;
			toast('Settings saved.');
		}
	}

	/** The value of the select an event came from. */
	const selected = (e: Event) => (e.currentTarget as HTMLSelectElement).value;

	function cancel() {
		open = false;
	}

	async function check() {
		await flow.check();
	}
</script>

{#snippet part(title: string, status: PartStatus, extra?: Snippet)}
	<div class="part">
		<div class="line">
			<span class="label">{title}</span>
			<Pill tone={READINESS[status.readiness].tone}>{READINESS[status.readiness].word}</Pill>
		</div>
		<p class="hint">{status.words}</p>
		{@render extra?.()}
	</div>
{/snippet}

<Sheet bind:open title="Settings" {onclose}>
	{#if flow.problem}
		<Note tone="problem" live="assertive">{flow.problem}</Note>
	{/if}

	<section class="set" aria-labelledby="{id}-recognition">
		<h3 id="{id}-recognition">Recognition</h3>
		<div class="line">
			<span class="label" aria-hidden="true">Speed or accuracy</span>
			<SegmentedControl
				label="Speed or accuracy"
				options={SPEEDS}
				value={flow.draft.recognition.speed}
				onchange={(v) => (flow.draft.recognition.speed = v as Speed)}
			/>
		</div>
		<p class="hint">
			{SPEED_HINTS[flow.draft.recognition.speed]} A recording keeps the speed it was imported with.
		</p>
		<details class="more">
			<summary>More recognition choices</summary>
			<div class="more-body">
				<Select
					label="Where recognition runs"
					options={DEVICES}
					value={flow.draft.recognition.device}
					hint="If the graphics card cannot be used, the processor is used instead."
					onchange={(e: Event) => (flow.draft.recognition.device = selected(e) as DeviceChoice)}
				/>
				<Select
					label="Processor threads"
					options={threadOptions}
					value={threads}
					hint="Fewer threads leave more of the computer free while a recording is processed."
					onchange={(e: Event) => (flow.draft.recognition.threads = Number(selected(e)))}
				/>
			</div>
		</details>
	</section>

	<section class="set" aria-labelledby="{id}-files">
		<h3 id="{id}-files">Files</h3>
		<div class="line">
			<div class="words">
				<span class="label" id="{id}-output">Save files in</span>
				<p class="hint path" id="{id}-path">{outputShown}</p>
			</div>
			<div class="buttons">
				<Button
					size="sm"
					icon="folder"
					aria-describedby="{id}-output {id}-path"
					onclick={() => void flow.chooseOutput()}
				>
					Change…
				</Button>
				{#if flow.draft.files.outputFolder}
					<Button size="sm" variant="quiet" onclick={() => flow.useUsualOutput()}>
						Use the usual folder
					</Button>
				{/if}
			</div>
		</div>
		<p class="hint">
			Each new recording gets a folder here. Recordings already added stay where they are.
		</p>
	</section>

	<AppearanceSettings
		value={flow.draft.appearance}
		onchange={(key, value) => flow.setAppearance(key, value)}
	/>

	<section class="set" aria-labelledby="{id}-computer">
		<h3 id="{id}-computer">This computer</h3>
		<p class="hint">
			Sermon Studio works without the internet. These must be ready to process recordings.
		</p>
		{#if flow.status}
			{@render part('Audio and video tool (FFmpeg)', flow.status.ffmpeg)}
			{#snippet modelActions()}
				<div class="buttons">
					<Button
						size="sm"
						icon="import"
						disabled={flow.importing}
						onclick={() => void flow.importPack()}
					>
						Import a model pack…
					</Button>
				</div>
				{#if flow.pack}
					<p class={['result', flow.pack.installed ? 'ok' : 'bad']} role="status">
						{flow.pack.message}
					</p>
				{/if}
			{/snippet}
			{@render part('Speech recognition model', flow.status.model, modelActions)}
			{@render part('Processor', flow.status.processor)}
			<div class="buttons">
				<Button size="sm" icon="check" disabled={flow.checking} onclick={() => void check()}>
					{flow.checking ? 'Checking the files…' : 'Check the files'}
				</Button>
			</div>
			<p class="hint">
				Checking reads every file to make sure it has not changed. It takes a few seconds. The files
				are also checked each time they are used.
			</p>
		{:else}
			<p class="hint" role="status">Looking at this computer…</p>
		{/if}
	</section>

	{#snippet footer()}
		<Button onclick={cancel}>Cancel</Button>
		<Button variant="primary" disabled={flow.saving || !flow.loaded} onclick={() => void save()}>
			Save
		</Button>
	{/snippet}
</Sheet>

<style>
	.set {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	h3 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.label {
		font-weight: 600;
	}
	.words {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 0;
	}
	.hint,
	.result {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.path {
		overflow-wrap: anywhere;
		font-family: var(--font-mono);
	}
	.buttons {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.more {
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	.more summary {
		font-weight: 600;
		cursor: pointer;
		min-height: var(--target-min);
		display: flex;
		align-items: center;
	}
	.more-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding-top: var(--space-2);
	}
	.part {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
	}
	.result.ok {
		color: var(--ok);
	}
	.result.bad {
		color: var(--danger);
	}
</style>
