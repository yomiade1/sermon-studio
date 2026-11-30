<!--
  Transcript so far: the lines recognised while the recording is processed,
  newest last, as 1.1.1's preview showed them. Read again when the job moves
  on (`tick` changes), at most once every `wait` milliseconds, off the
  interface thread in the core. It stays at the newest line unless the
  person has scrolled up to read. Each new part is not read aloud: the
  count of lines is a quiet status, and the list can be read at will.
-->
<script lang="ts">
	import { tick as settle } from 'svelte';
	import { commands, type SoFar } from '../shell/bridge';

	interface Props {
		id: string;
		/** Changes whenever the job reports progress. */
		tick: unknown;
		/** Least time between reads. */
		wait?: number;
		source?: Pick<typeof commands, 'workspaceSoFar'>;
	}

	let { id, tick, wait = 2_000, source = commands }: Props = $props();

	let so = $state.raw<SoFar | null>(null);
	let box: HTMLOListElement | undefined = $state();
	let last = 0;
	let timer: ReturnType<typeof setTimeout> | null = null;
	let reading = false;

	async function read() {
		if (reading) return;
		reading = true;
		last = performance.now();
		const answer = await source.workspaceSoFar(id);
		reading = false;
		if (answer.status !== 'ok') return;
		const following = !box || box.scrollTop + box.clientHeight >= box.scrollHeight - 8;
		so = answer.data;
		if (following) {
			await settle();
			if (box) box.scrollTop = box.scrollHeight;
		}
	}

	function soon() {
		if (timer !== null) return;
		const due = Math.max(0, last + wait - performance.now());
		timer = setTimeout(() => {
			timer = null;
			void read();
		}, due);
	}

	$effect(() => {
		void tick;
		void id;
		soon();
	});

	$effect(() => () => {
		if (timer !== null) clearTimeout(timer);
	});

	const count = $derived(so?.lines.length ?? 0);
</script>

<section class="so-far" aria-labelledby="so-far-heading">
	<h3 id="so-far-heading">Transcript so far</h3>
	<p class="hint" role="status">
		{#if count === 0}
			The words show here as each part of the service is heard.
		{:else}
			{count}
			{count === 1 ? 'line' : 'lines'} so far. This is a preview: the last line may still change.
		{/if}
	</p>
	{#if count > 0}
		<!-- The list scrolls, so it takes focus to be scrolled by keyboard. -->
		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<ol class="lines" bind:this={box} tabindex="0" aria-label="Lines heard so far">
			{#each so?.lines ?? [] as line, i (i)}
				<li>
					<span class="time num" aria-hidden="true">{line.time}</span>
					<span class="sr-only">{line.spokenTime}:</span>
					<span>{line.text}</span>
				</li>
			{/each}
		</ol>
	{/if}
</section>

<style>
	.so-far {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	h3 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	.hint {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.lines {
		list-style: none;
		margin: 0;
		padding: var(--space-3);
		max-height: 16rem;
		overflow: auto;
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface);
		font-family: var(--font-read);
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.lines:focus-visible {
		outline-offset: var(--ring-offset);
	}
	li {
		display: grid;
		grid-template-columns: 4rem 1fr;
		gap: var(--space-2);
	}
	.time {
		color: var(--muted);
		font-family: var(--font-ui);
		font-size: var(--fs-sm);
	}
</style>
