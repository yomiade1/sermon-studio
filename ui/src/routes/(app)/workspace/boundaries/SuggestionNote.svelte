<!--
  The suggestion (1.1.1's "Suggested by analysis" note and its evidence
  card): where the sermon seems to be, how sure Sermon Studio is, the first
  reasons, and behind a disclosure every reason, the words heard and the
  other times, each a button that moves the start or end there.
-->
<script lang="ts">
	import Button from '#lib/components/Button.svelte';
	import Note from '#lib/components/Note.svelte';
	import type { Suggestion } from '#lib/bindings.js';
	import { clock } from '#lib/waveform/index.js';

	interface Props {
		suggestion: Suggestion | null;
		/** Moves the start (or end) to `ms`. */
		onstart: (ms: number) => void;
		onend: (ms: number) => void;
		/** Uses the suggested start and end. */
		onuse: () => void;
		/** The section is at the suggested times. */
		using: boolean;
	}

	let { suggestion, onstart, onend, onuse, using }: Props = $props();

	const first = $derived(
		(suggestion?.reasons ?? [])
			.slice(0, 2)
			.map((r) => r.replace(/\.+$/, '') + '.')
			.join(' ')
	);
	const lower = (s: string) => s.charAt(0).toLowerCase() + s.slice(1);
</script>

{#if suggestion}
	<Note title="Suggested by analysis. How sure we are: {lower(suggestion.sureWords)}.">
		We think the sermon runs from <span class="num">{clock(suggestion.startMs)}</span> to
		<span class="num">{clock(suggestion.endMs)}</span>. {first} Drag the handles or type a time to change
		it.
		{#snippet actions()}
			{#if !using}
				<Button size="sm" onclick={onuse}>Use the suggested times</Button>
			{/if}
		{/snippet}
	</Note>
	<details class="why">
		<summary>Why these times were suggested</summary>
		<div class="body">
			{#if suggestion.reasons.length}
				<ul>
					{#each suggestion.reasons as reason, i (i)}
						<li>{reason}</li>
					{/each}
				</ul>
			{/if}
			{#if suggestion.heard.length}
				<h3>Words heard in the service</h3>
				<ul>
					{#each suggestion.heard as cue, i (i)}
						<li>
							<span class="num">{clock(cue.timeMs)}</span>
							{cue.label}: “{cue.text}”
						</li>
					{/each}
				</ul>
			{/if}
			{#if suggestion.otherStarts.length || suggestion.otherEnds.length}
				<h3>Other suggested times</h3>
				<div class="others">
					{#each suggestion.otherStarts as alt, i (i)}
						<Button size="sm" onclick={() => onstart(alt.timeMs)}>
							Start at {lower(alt.label)} ({clock(alt.timeMs)})
						</Button>
					{/each}
					{#each suggestion.otherEnds as alt, i (i)}
						<Button size="sm" onclick={() => onend(alt.timeMs)}>
							End at {lower(alt.label)} ({clock(alt.timeMs)})
						</Button>
					{/each}
				</div>
			{/if}
		</div>
	</details>
{:else}
	<Note tone="caution" title="Choose the start and end.">
		Sermon Studio could not suggest where the sermon is. Use the waveform, the transcript lines or
		the time fields.
	</Note>
{/if}

<style>
	.why {
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface);
		padding: 0 var(--space-4);
	}
	summary {
		padding-block: var(--space-2);
		font-weight: 600;
		cursor: pointer;
	}
	.body {
		padding-bottom: var(--space-3);
	}
	h3 {
		margin: var(--space-3) 0 var(--space-1);
		font-size: var(--fs-md);
	}
	ul {
		margin: 0;
		padding-left: var(--space-5);
		color: var(--muted);
	}
	.others {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
