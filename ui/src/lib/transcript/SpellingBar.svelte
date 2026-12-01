<!--
  Spelling, for the word at the caret that the spelling check does not
  know: what to write instead (each a button that changes the word), and
  Add to dictionary, which puts the word in Added words, the library's own
  list in Names and words, so it is never marked again in any sermon. F7 and Shift+F7 in the
  transcript go to the next or previous word and bring focus here; Escape
  goes back to the word.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';

	interface Props {
		word: string;
		/** Null while they are being found. */
		suggestions: string[] | null;
		/** How many words in the transcript are still marked. */
		left: number;
		onuse: (word: string) => void;
		onadd: () => void;
		onback: () => void;
	}

	let { word, suggestions, left, onuse, onadd, onback }: Props = $props();

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.preventDefault();
			onback();
		}
	}
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="spell" aria-labelledby="spell-heading" {onkeydown}>
	<h3 id="spell-heading" class="heading">
		Check the spelling of <q>{word}</q>
	</h3>
	<div class="choices">
		{#if suggestions === null}
			<span class="hint">Finding other spellings…</span>
		{:else if suggestions.length === 0}
			<span class="hint">No other spelling found.</span>
		{:else}
			<span class="hint" id="spell-use">Change to:</span>
			{#each suggestions as s (s)}
				<Button size="sm" variant="secondary" aria-describedby="spell-use" onclick={() => onuse(s)}>
					{s}
				</Button>
			{/each}
		{/if}
		<Button size="sm" variant="quiet" icon="plus" onclick={onadd}>Add to dictionary</Button>
		<Button size="sm" variant="quiet" onclick={onback}>Back to the word</Button>
	</div>
	<p class="left num">
		{left === 1 ? '1 word to check' : `${left.toLocaleString('en')} words to check`}. F7 goes to the
		next.
	</p>
</section>

<style>
	.spell {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		padding: var(--space-2) var(--space-3);
		background: var(--surface-2);
		border-bottom: 1px solid var(--border);
	}
	.heading {
		margin: 0;
		font-size: var(--fs-sm);
		font-weight: 600;
	}
	q {
		font-family: var(--font-read);
		font-size: var(--fs-base);
	}
	.choices {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.hint,
	.left {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
</style>
