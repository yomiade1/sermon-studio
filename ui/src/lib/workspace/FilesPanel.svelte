<!--
  Check this recording's files: the core checks the working audio and the
  waveform against what was saved about them, and says whether the original
  is where it was. Repair makes the working files again from the original,
  as processing does, and leaves the transcript and every correction as
  they are. The panel never sees a folder or file path.

  `requests` counts up when a menu or the command palette asks for a check;
  each new value runs one and moves focus to the result.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Icon from '../components/Icon.svelte';
	import type { IconName } from '../components/icons';
	import { commands, type FileCheck, type FileState } from '../shell/bridge';
	import { describeError } from '../shell/library.svelte';

	interface Props {
		id: string;
		requests: number;
		source?: Pick<typeof commands, 'workspaceCheckFiles' | 'workspaceRepairFiles'>;
	}

	let { id, requests, source = commands }: Props = $props();

	let busy: 'checking' | 'repairing' | null = $state(null);
	let check = $state.raw<FileCheck | null>(null);
	let message: string | null = $state(null);
	let result: HTMLElement | undefined = $state();
	/** The last request answered; null until the panel has seen the first. */
	let handled: number | null = null;

	const MARKS: Record<FileState, { icon: IconName; words: string; tone: string }> = {
		good: { icon: 'check', words: 'Good', tone: 'ok' },
		missing: { icon: 'warn', words: 'Missing', tone: 'bad' },
		changed: { icon: 'warn', words: 'Changed', tone: 'bad' },
		notMade: { icon: 'info', words: 'Not made yet', tone: 'quiet' }
	};

	async function run(focus: boolean) {
		busy = 'checking';
		message = null;
		const answer = await source.workspaceCheckFiles(id);
		busy = null;
		if (answer.status === 'ok') check = answer.data;
		else message = describeError(answer.error);
		if (focus) result?.focus();
	}

	async function repair() {
		busy = 'repairing';
		const answer = await source.workspaceRepairFiles(id);
		busy = null;
		message = answer.status === 'ok' ? answer.data.message : describeError(answer.error);
		if (answer.status === 'ok' && answer.data.started) check = null;
	}

	$effect(() => {
		const asked = requests;
		if (handled === null) handled = asked;
		else if (asked !== handled) {
			handled = asked;
			void run(true);
		}
	});
</script>

<div class="files">
	<p class="hint">
		Check that the working copy of the audio and the waveform are as they were saved. Your
		corrections are never changed.
	</p>
	<div>
		<Button size="sm" icon="check" disabled={busy !== null} onclick={() => void run(true)}>
			{busy === 'checking' ? 'Checking the files…' : 'Check the files'}
		</Button>
	</div>
	<div
		class="result"
		role="group"
		bind:this={result}
		tabindex="-1"
		aria-label="What the check found"
	>
		{#if check}
			<ul class="list">
				{#each check.files as f (f.file)}
					{@const mark = MARKS[f.state]}
					<li>
						<span class="mark {mark.tone}"><Icon name={mark.icon} size="sm" /></span>
						<span class="name">{f.name}</span>
						<span class="state {mark.tone}">{mark.words}</span>
						<span class="words">{f.words}</span>
					</li>
				{/each}
			</ul>
		{/if}
		<p class="summary" role="status">{message ?? check?.summary ?? ''}</p>
		{#if check?.canRepair}
			<div>
				<Button size="sm" icon="undo" disabled={busy !== null} onclick={() => void repair()}>
					{busy === 'repairing' ? 'Starting the repair…' : 'Repair the files'}
				</Button>
			</div>
		{/if}
	</div>
</div>

<style>
	.files {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.hint,
	.summary {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.summary:empty {
		display: none;
	}
	.result {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.result:focus-visible {
		outline-offset: var(--ring-offset);
	}
	.list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	li {
		display: grid;
		grid-template-columns: auto 1fr auto;
		gap: 0 var(--space-2);
		align-items: center;
	}
	.name {
		font-weight: 600;
	}
	.words {
		grid-column: 2 / -1;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.state {
		font-size: var(--fs-sm);
		font-weight: 600;
	}
	.ok {
		color: var(--ok);
	}
	.bad {
		color: var(--danger);
	}
	.quiet {
		color: var(--muted);
	}
</style>
