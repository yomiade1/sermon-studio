<!--
  A sermon's page while its recording is processed: the steps, how far the
  current one has got and the time left, and Pause (or Carry on) and Stop.
  The step and its progress are a progress bar with the words in its
  value text, so a screen reader hears the same as the screen shows.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Icon from '../components/Icon.svelte';
	import ProgressBar from '../components/ProgressBar.svelte';
	import { FIRST_RUN_STEPS, jobWords, type ActivityState, type Job } from './activity.svelte';

	interface Props {
		job: Job;
		queue: ActivityState;
	}

	let { job, queue }: Props = $props();

	/** The steps to list: a first run's three, or the one that is running. */
	const steps = $derived.by((): readonly string[] => {
		const step = job.step;
		if (step === null || (FIRST_RUN_STEPS as readonly string[]).includes(step))
			return FIRST_RUN_STEPS;
		return [step];
	});
	const current = $derived(job.step === null ? -1 : steps.indexOf(job.step));
	const minutes = $derived(job.secondsLeft === null ? undefined : job.secondsLeft / 60);
</script>

<section class="state" aria-labelledby="processing-heading">
	<h2 id="processing-heading">Working on this recording</h2>
	<p class="hint">
		You can keep using Sermon Studio, or close it. Processing picks up where it stopped.
	</p>
	<div class="card">
		<ol class="steps">
			{#each steps as step, i (step)}
				{@const done = current > i}
				{@const now = current === i}
				<li class={{ done, now }} aria-current={now ? 'step' : undefined}>
					<span class="mark" aria-hidden="true">
						{#if done}<Icon name="check" size="sm" />{/if}
					</span>
					<span>{step}</span>
					<span class="sr-only">{done ? '(done)' : now ? '(working now)' : '(to do)'}</span>
				</li>
			{/each}
		</ol>
		{#if job.phase === 'running'}
			<ProgressBar
				label={job.step ?? 'Starting'}
				value={job.percent ?? undefined}
				minutesLeft={minutes}
			/>
		{:else}
			<p class="phase" role="status">{jobWords(job)}</p>
		{/if}
	</div>
	<div class="actions">
		{#if job.phase === 'paused'}
			<Button icon="play" onclick={() => void queue.resume(job.project)}>Carry on</Button>
		{:else}
			<Button icon="pause" onclick={() => void queue.pause(job.project)}>Pause</Button>
		{/if}
		<Button variant="danger" onclick={() => void queue.stop(job.project)}>Stop</Button>
	</div>
	<p class="hint">Pause and Stop keep the work that is finished. You can carry on at any time.</p>
	{#if queue.problem}
		<p class="problem" role="alert">{queue.problem}</p>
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
	h2 {
		margin: 0;
		font-size: var(--fs-xl);
	}
	.hint,
	.phase,
	.problem {
		margin: 0;
	}
	.hint {
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.problem {
		color: var(--danger);
	}
	.card {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		padding: var(--space-4);
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
	}
	.steps {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.steps li {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		color: var(--muted);
	}
	.steps li.done {
		color: var(--text);
	}
	.steps li.now {
		color: var(--text);
		font-weight: 600;
	}
	.mark {
		display: grid;
		place-items: center;
		flex: none;
		width: 1.4rem;
		height: 1.4rem;
		border-radius: var(--r-pill);
		border: 1.5px solid var(--border-strong);
	}
	.done .mark {
		background: var(--ok);
		border-color: var(--ok);
		color: var(--surface);
	}
	.now .mark {
		border-color: var(--accent);
		border-width: 3px;
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
</style>
