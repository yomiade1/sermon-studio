<!--
  The Transcript step while the transcript is being written: the boundaries
  are approved, and the words are not ready yet. It shows how far the job
  has got (with Pause and Stop) when it is running, and Transcript so far.
  The workspace puts the Transcript page in its place as soon as the words
  are ready.

  Its heading has the Transcript page's id, so focus can go to "the
  Transcript heading" whichever of the two is shown.
-->
<script lang="ts">
	import ProcessingView from '../activity/ProcessingView.svelte';
	import type { ActivityState, Job } from '../activity/activity.svelte';
	import type { commands } from '../shell/bridge';
	import SoFar from './SoFar.svelte';

	interface Props {
		id: string;
		job: Job | undefined;
		queue: ActivityState;
		/** Where Transcript so far reads from; tests pass their own. */
		source?: Pick<typeof commands, 'workspaceSoFar'>;
	}

	let { id, job, queue, source }: Props = $props();
</script>

<section class="writing" aria-labelledby="transcript-heading">
	<h2 id="transcript-heading" tabindex="-1">Transcript</h2>
	<p class="lead" role="status">
		The boundaries are approved. The transcript is being written, and opens here when it is ready.
	</p>
	{#if job}
		<ProcessingView {job} {queue} />
	{/if}
	<div class="narrow">
		<SoFar {id} tick={job ? `${job.step}:${job.percent}` : 'waiting'} {source} />
	</div>
</section>

<style>
	.writing {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		padding-bottom: var(--space-8);
	}
	h2 {
		margin: 0;
		font-size: var(--fs-xl);
	}
	.lead {
		margin: 0;
		color: var(--muted);
	}
	.narrow {
		width: 100%;
		max-width: 34rem;
	}
</style>
