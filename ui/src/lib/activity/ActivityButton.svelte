<!--
  The activity button in the top bar, and its popover: each recording being
  processed or waiting, with its step, progress and time left, and Pause,
  Carry on, Stop and Show it.

  The popover is a disclosure: the button says whether it is open, and the
  panel comes right after it, so Tab reaches it. Escape closes it and puts
  focus back on the button; so does a click outside. A hidden live region
  says when a recording is ready or could not be processed, whether or not
  the popover is open.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Button from '../components/Button.svelte';
	import Icon from '../components/Icon.svelte';
	import ProgressBar from '../components/ProgressBar.svelte';
	import { activity, jobWords, timeLeft, type ActivityState, type Job } from './activity.svelte';

	interface Props {
		/** Opens a sermon's page. */
		onshow: (project: string) => void;
		/** The activity to show; the app's by default. */
		queue?: ActivityState;
	}

	let { onshow, queue = activity }: Props = $props();

	const id = $props.id();
	let open = $state(false);
	let button: HTMLButtonElement | undefined = $state();
	let wrap: HTMLDivElement | undefined = $state();

	const count = $derived(queue.count);
	const name = $derived(
		count === 0
			? 'Activity'
			: `Activity: ${count} ${count === 1 ? 'recording' : 'recordings'} being processed`
	);

	function close(focus = true) {
		open = false;
		if (focus) button?.focus();
	}

	async function toggle() {
		open = !open;
		if (open) await tick();
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'Escape' && open) {
			e.preventDefault();
			e.stopPropagation();
			close();
		}
	}

	function onpointerdown(e: PointerEvent) {
		if (open && wrap && e.target instanceof Node && !wrap.contains(e.target)) close(false);
	}

	function show(job: Job) {
		close(false);
		onshow(job.project);
	}

	const minutes = (job: Job) => (job.secondsLeft === null ? undefined : job.secondsLeft / 60);
</script>

<svelte:window {onpointerdown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="wrap" bind:this={wrap} {onkeydown}>
	<button
		bind:this={button}
		type="button"
		class="trigger"
		aria-label={name}
		aria-expanded={open}
		aria-controls="{id}-panel"
		onclick={() => void toggle()}
	>
		<Icon name="activity" />
		{#if count > 0}
			<span class="count num" aria-hidden="true">{count}</span>
		{/if}
	</button>
	<section
		id="{id}-panel"
		class="panel"
		hidden={!open}
		aria-labelledby="{id}-heading"
		data-testid="activity-panel"
	>
		<h2 id="{id}-heading">Activity</h2>
		{#if queue.jobs.length === 0}
			<p class="empty"><strong>Nothing is being processed.</strong></p>
			<p class="hint">Recordings show here while they are processed. You can keep working.</p>
		{:else}
			<ul>
				{#each queue.jobs as job (job.project)}
					<li aria-labelledby="{id}-{job.project}">
						<strong class="title" id="{id}-{job.project}">{job.title}</strong>
						{#if job.phase === 'running'}
							<ProgressBar
								label={job.step ?? 'Starting'}
								value={job.percent ?? undefined}
								minutesLeft={minutes(job)}
							/>
						{:else}
							<span class="hint">{jobWords(job)}</span>
						{/if}
						<div class="actions" role="group" aria-labelledby="{id}-{job.project}">
							<Button size="sm" variant="quiet" onclick={() => show(job)}>Show it</Button>
							{#if job.phase === 'paused'}
								<Button size="sm" icon="play" onclick={() => void queue.resume(job.project)}>
									Carry on
								</Button>
							{:else}
								<Button size="sm" icon="pause" onclick={() => void queue.pause(job.project)}>
									Pause
								</Button>
							{/if}
							<Button size="sm" variant="danger" onclick={() => void queue.stop(job.project)}>
								Stop
							</Button>
						</div>
						{#if job.phase === 'running' && timeLeft(job.secondsLeft)}
							<span class="sr-only">{timeLeft(job.secondsLeft)}</span>
						{/if}
					</li>
				{/each}
			</ul>
			<p class="hint">Pause and Stop keep the work that is finished.</p>
		{/if}
		{#if queue.problem}
			<p class="problem" role="alert">{queue.problem}</p>
		{/if}
	</section>
	<p class="sr-only" role="status">{queue.announcement}</p>
</div>

<style>
	.wrap {
		position: relative;
	}
	.trigger {
		position: relative;
		display: grid;
		place-items: center;
		width: var(--target-main);
		height: var(--target-main);
		border: 0;
		border-radius: var(--r-m);
		background: transparent;
		color: var(--muted);
		cursor: pointer;
	}
	.trigger:hover,
	.trigger[aria-expanded='true'] {
		background: var(--sunken);
		color: var(--text);
	}
	.count {
		position: absolute;
		top: 0;
		right: 0;
		min-width: 1.1rem;
		padding: 0 var(--space-1);
		border-radius: var(--r-pill);
		background: var(--accent);
		color: var(--on-accent);
		font: 600 var(--fs-xs) / 1.1rem var(--font-ui);
		text-align: center;
	}
	.panel {
		position: absolute;
		top: calc(100% + var(--space-2));
		right: 0;
		z-index: 20;
		width: min(24rem, calc(100vw - 2 * var(--shell-gutter)));
		max-height: min(30rem, calc(100vh - 6rem));
		overflow: auto;
		padding: var(--space-4);
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		background: var(--surface);
		color: var(--text);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
		box-shadow: var(--shadow-2);
	}
	.panel[hidden] {
		display: none;
	}
	h2 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	li {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding-bottom: var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	li:last-child {
		border-bottom: 0;
		padding-bottom: 0;
	}
	.title {
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.empty,
	.hint,
	.problem {
		margin: 0;
	}
	.hint {
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.problem {
		color: var(--danger);
		font-size: var(--fs-sm);
	}
	@media (forced-colors: active) {
		.count {
			border: 1px solid CanvasText;
		}
	}
</style>
