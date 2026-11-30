<!--
  Readable: the transcript as paragraphs, made by the core from the lines as
  they are now (it is never stored twice). The whole text is on the page at
  once, not only the part on the screen, so a screen reader's browse mode
  and Say all reach all of it. Each paragraph's time is a button that plays
  from it. To change the words, use Corrected.
-->
<script lang="ts">
	import type { ParagraphView } from '../bindings';
	import { clockMs } from './model';

	interface Props {
		paragraphs: ParagraphView[] | null;
		/** The paragraph being said, or -1. */
		playing: number;
		onplay: (ms: number) => void;
	}

	let { paragraphs, playing, onplay }: Props = $props();
</script>

<section class="readable" aria-label="Readable transcript">
	{#if paragraphs === null}
		<p class="hint" role="status">Making the paragraphs…</p>
	{:else if paragraphs.length === 0}
		<p class="hint">There are no words yet.</p>
	{:else}
		{#each paragraphs as p, i (p.first)}
			<div class="para" id={`para-${i}`} class:now={i === playing}>
				<button
					type="button"
					class="time num"
					aria-label={`Play from ${clockMs(p.start)}`}
					onclick={() => onplay(p.start)}
				>
					{clockMs(p.start)}
				</button>
				<p class="text">{p.text}</p>
			</div>
		{/each}
	{/if}
</section>

<style>
	.readable {
		max-width: 48rem;
		padding: var(--space-4) var(--space-3);
		background: var(--surface);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
	}
	.para {
		display: grid;
		grid-template-columns: 4.2rem minmax(0, 1fr);
		gap: var(--space-2);
		padding: var(--space-1) 0;
	}
	.time {
		align-self: start;
		min-height: var(--target-min);
		padding: 0 var(--space-1);
		border: none;
		border-radius: var(--r-s);
		background: transparent;
		color: var(--subtle);
		font: inherit;
		font-size: var(--fs-sm);
		text-align: right;
		cursor: pointer;
	}
	.time:hover {
		color: var(--accent-ink);
		text-decoration: underline;
	}
	.now .time {
		color: var(--text);
		font-weight: 600;
	}
	.text {
		margin: 0;
		font: 400 calc(var(--fs-lg) * 1.2) / 1.75 var(--font-read);
	}
	.hint {
		margin: 0;
		color: var(--muted);
	}
</style>
