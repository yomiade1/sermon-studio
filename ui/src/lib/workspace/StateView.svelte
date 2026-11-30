<!--
  The workspace's own page, for a sermon with no step to open yet, moved
  here from the Phase 2 sermon page:

  - being processed or waiting: the processing view, with Pause and Stop,
    and Transcript so far;
  - could not be processed: the failure view;
  - stopped part way: Carry on;
  - not processed yet: Start processing.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import FailureView from '../activity/FailureView.svelte';
	import ProcessingView from '../activity/ProcessingView.svelte';
	import type { ActivityState, Job } from '../activity/activity.svelte';
	import SoFar from './SoFar.svelte';
	import type { WorkspaceView } from './workspace.svelte';

	interface Props {
		id: string;
		view: WorkspaceView;
		job: Job | undefined;
		queue: ActivityState;
	}

	let { id, view, job, queue }: Props = $props();
</script>

<div class="state-view">
	{#if job}
		<ProcessingView {job} {queue} />
		<div class="narrow">
			<SoFar {id} tick={`${job.step}:${job.percent}`} />
		</div>
	{:else if view.sermon.failure}
		<FailureView {id} failure={view.sermon.failure} {queue} />
	{:else if view.sermon.unfinished}
		<section class="state" aria-labelledby="stopped-heading">
			<h2 id="stopped-heading">Processing stopped part way</h2>
			<p>The work that was finished is kept. Carry on to finish the rest.</p>
			<div>
				<Button variant="primary" icon="play" onclick={() => void queue.start([id])}>
					Carry on
				</Button>
			</div>
			{#if queue.problem}
				<p class="problem" role="alert">{queue.problem}</p>
			{/if}
		</section>
	{:else if view.sermon.status === 'Not processed yet'}
		<section class="state" aria-labelledby="waiting-heading">
			<h2 id="waiting-heading">Not processed yet</h2>
			<p>Process the recording to find the sermon and write its transcript.</p>
			<div>
				<Button variant="primary" icon="play" onclick={() => void queue.start([id])}>
					Start processing
				</Button>
			</div>
			{#if queue.problem}
				<p class="problem" role="alert">{queue.problem}</p>
			{/if}
		</section>
	{:else}
		<section class="state" aria-labelledby="status-heading">
			<h2 id="status-heading">{view.sermon.status}</h2>
			<p>The steps open once the recording has been processed.</p>
		</section>
	{/if}
</div>

<style>
	.state-view {
		padding: 0 var(--shell-gutter) var(--space-8);
		display: flex;
		flex-direction: column;
		gap: var(--space-6);
	}
	.narrow {
		width: 100%;
		max-width: 34rem;
		margin: 0 auto;
	}
	.state {
		max-width: 34rem;
		margin: var(--space-8) auto 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.state h2 {
		margin: 0;
		font-size: var(--fs-xl);
	}
	.state p {
		margin: 0;
	}
	.problem {
		color: var(--danger);
	}
</style>
