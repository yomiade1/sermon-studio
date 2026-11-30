<!--
  A sermon's page when its recording could not be processed: what went
  wrong, and Find the recording (when it is missing), Try again, and Save a
  report for support. The core opens the pickers; this page never sees a
  folder. Finished work is kept whatever happens.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Note from '../components/Note.svelte';
	import { toast } from '../components/toasts.svelte';
	import { commands, type Failure } from '../shell/bridge';
	import { problemWords, type ActivityState, type FailureCommands } from './activity.svelte';

	interface Props {
		id: string;
		failure: Failure;
		queue: ActivityState;
		source?: FailureCommands;
	}

	let { id, failure, queue, source = commands }: Props = $props();

	let busy = $state(false);
	/** What the last action did, in words. */
	let result: { tone: 'done' | 'problem'; text: string } | null = $state(null);

	async function find() {
		busy = true;
		const outcome = await source.projectFindRecording(id);
		busy = false;
		if (outcome.status === 'error') {
			result = { tone: 'problem', text: problemWords(outcome.error) };
		} else if (outcome.data) {
			result = { tone: outcome.data.found ? 'done' : 'problem', text: outcome.data.message };
		}
	}

	async function retry() {
		if (await queue.start([id])) toast('Trying again from where it stopped.');
	}

	async function report() {
		busy = true;
		const saved = await source.projectSaveReport(id);
		busy = false;
		if (saved.status === 'error') {
			result = { tone: 'problem', text: problemWords(saved.error) };
		} else if (saved.data) {
			result = null;
			toast(
				`The report “${saved.data.fileName}” is saved. It has no titles, names or transcript words in it.`
			);
		}
	}
</script>

<section class="state" aria-labelledby="failure-heading">
	<h2 id="failure-heading" class="sr-only">Processing stopped</h2>
	<Note
		tone="problem"
		title={failure.recordingMissing
			? 'We could not find the recording'
			: 'This recording could not be processed'}
	>
		<p>{failure.message}</p>
		{#if failure.recordingMissing}
			<p>
				It was called <span class="name">{failure.recordingName}</span>. The drive may be unplugged,
				or the file may have moved.
			</p>
		{/if}
		<p>Your finished work is safe.</p>
	</Note>
	<div class="actions">
		{#if failure.recordingMissing}
			<Button variant="primary" icon="folder" disabled={busy} onclick={() => void find()}>
				Find the recording
			</Button>
			<Button disabled={busy} onclick={() => void retry()}>Try again</Button>
		{:else}
			<Button variant="primary" disabled={busy} onclick={() => void retry()}>Try again</Button>
		{/if}
		<Button variant="quiet" icon="file" disabled={busy} onclick={() => void report()}>
			Save a report for support
		</Button>
	</div>
	{#if result}
		<p class={['result', result.tone]} role={result.tone === 'problem' ? 'alert' : 'status'}>
			{result.text}
		</p>
	{/if}
	{#if queue.problem}
		<p class="result problem" role="alert">{queue.problem}</p>
	{/if}
</section>

<style>
	.state {
		max-width: 34rem;
		margin: var(--space-8) auto;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.state :global(p) {
		margin: 0;
	}
	.name {
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.result.problem {
		color: var(--danger);
	}
	.result.done {
		color: var(--ok);
	}
</style>
