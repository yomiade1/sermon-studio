<!--
  A sermon's page, until the workspace comes (Phase 3): the heading with
  Back, the title, the details line, the status and Details, then whichever
  fits:

  - being processed or waiting: the processing view, with Pause and Stop;
  - could not be processed: the failure view;
  - stopped part way: Carry on;
  - otherwise a note that the steps (Boundaries, Transcript, Publish) come
    in the next version.

  It reads the sermon again when the core says the Library changed, and
  follows the processing through Activity.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import Button from '../components/Button.svelte';
	import IconButton from '../components/IconButton.svelte';
	import Note from '../components/Note.svelte';
	import Pill from '../components/Pill.svelte';
	import { details } from '../details/details.svelte';
	import { commands, events, type SermonView_Serialize } from '../shell/bridge';
	import { describeError } from '../shell/library.svelte';
	import { activity, type ActivityState } from './activity.svelte';
	import FailureView from './FailureView.svelte';
	import ProcessingView from './ProcessingView.svelte';

	interface Props {
		id: string;
		/** The transcript time the sermon was opened at, from a search. */
		at?: string | null;
		onback: () => void;
		queue?: ActivityState;
	}

	let { id, at = null, onback, queue = activity }: Props = $props();

	let view: SermonView_Serialize | null = $state.raw(null);
	let problem: string | null = $state(null);
	let heading: HTMLHeadingElement | undefined = $state();
	let read = 0;

	const job = $derived(queue.job(id));

	async function load() {
		const mine = ++read;
		const result = await commands.projectView(id);
		if (mine !== read) return;
		if (result.status === 'ok') {
			view = result.data;
			problem = null;
		} else {
			problem = describeError(result.error);
		}
	}

	$effect(() => {
		void id;
		view = null;
		void load().then(() => heading?.focus());
	});

	onMount(() => {
		let stop: (() => void) | undefined;
		void events.libraryChanged.listen(() => void load()).then((s) => (stop = s));
		return () => stop?.();
	});
</script>

<div class="page">
	<header class="head">
		<IconButton label="Back to the library" icon="left" onclick={onback} />
		<div class="grow">
			<h1 bind:this={heading} tabindex="-1">{view?.title ?? 'Sermon'}</h1>
			{#if view?.details}
				<p class="meta num">{view.details}</p>
			{/if}
		</div>
		{#if view && !job}
			<Pill tone={view.tone}>{view.status}</Pill>
		{/if}
		<Button size="sm" disabled={!view} onclick={() => void details.show(id)}>Details</Button>
	</header>

	<div class="body">
		{#if problem}
			<Note tone="problem">{problem}</Note>
		{:else if !view}
			<p class="hint" role="status">Opening the sermon…</p>
		{:else if job}
			<ProcessingView {job} {queue} />
		{:else if view.failure}
			<FailureView {id} failure={view.failure} {queue} />
		{:else if view.unfinished}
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
		{:else if view.status === 'Not processed yet'}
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
			<section class="state" aria-labelledby="next-heading">
				<h2 id="next-heading">{view.status}</h2>
				<Note tone="info">
					Boundaries, Transcript and Publish open here in the next version.
					{#if at}This sermon will open at {at} in the transcript.{/if}
				</Note>
			</section>
		{/if}
	</div>
</div>

<style>
	.page {
		display: flex;
		flex-direction: column;
		min-height: 0;
		flex: 1;
		overflow: auto;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-4) var(--shell-gutter);
		background: var(--surface);
		border-bottom: 1px solid var(--border);
		flex-wrap: wrap;
	}
	.grow {
		flex: 1;
		min-width: 12rem;
	}
	h1 {
		margin: 0;
		font: 600 var(--fs-xl) var(--font-display);
		overflow-wrap: anywhere;
	}
	h1:focus-visible {
		outline-offset: var(--ring-offset);
	}
	.meta {
		margin: var(--space-1) 0 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.body {
		padding: 0 var(--shell-gutter) var(--space-8);
	}
	.state {
		max-width: 34rem;
		margin: var(--space-8) auto;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.state h2 {
		margin: 0;
		font-size: var(--fs-xl);
	}
	.state p,
	.hint {
		margin: 0;
	}
	.hint {
		color: var(--muted);
		margin-top: var(--space-6);
	}
	.problem {
		color: var(--danger);
	}
</style>
