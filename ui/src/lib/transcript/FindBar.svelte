<!--
  Find and replace in the transcript (Ctrl+F): the words to find, what to
  write instead, Match capitals and Whole words only (1.1.1's choices and
  defaults), how many were found, Previous and Next (Enter and Shift+Enter
  in the field), Replace, Replace all, and Close (Escape). Focus stays in
  the bar while the editor shows the current match.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import IconButton from '../components/IconButton.svelte';
	import { count } from './model';

	interface Props {
		find: string;
		replace: string;
		matchCase: boolean;
		wholeWord: boolean;
		/** Matches found, and the current one (0-based), or -1. */
		found: number;
		current: number;
		busy?: boolean;
		readOnly?: boolean;
		onsearch: () => void;
		onmove: (dir: 1 | -1) => void;
		onreplace: () => void;
		onreplaceall: () => void;
		onclose: () => void;
		findInput?: HTMLInputElement;
	}

	let {
		find = $bindable(),
		replace = $bindable(),
		matchCase = $bindable(),
		wholeWord = $bindable(),
		found,
		current,
		busy = false,
		readOnly = false,
		onsearch,
		onmove,
		onreplace,
		onreplaceall,
		onclose,
		findInput = $bindable()
	}: Props = $props();

	const summary = $derived(
		!find
			? 'Type the words to find.'
			: found === 0
				? 'Not found.'
				: current >= 0
					? `${count(current + 1)} of ${count(found)} found.`
					: `${count(found)} found.`
	);

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.preventDefault();
			onclose();
		} else if (e.key === 'Enter' && e.currentTarget === findInput) {
			e.preventDefault();
			onmove(e.shiftKey ? -1 : 1);
		}
	}
</script>

<div class="find" role="search" aria-label="Find and replace">
	<div class="fields">
		<label class="field">
			<span class="label">Find</span>
			<input
				bind:this={findInput}
				bind:value={find}
				type="text"
				autocomplete="off"
				spellcheck="false"
				oninput={onsearch}
				{onkeydown}
			/>
		</label>
		{#if !readOnly}
			<label class="field">
				<span class="label">Replace with</span>
				<input bind:value={replace} type="text" autocomplete="off" spellcheck="false" {onkeydown} />
			</label>
		{/if}
	</div>
	<div class="options">
		<label class="check">
			<input type="checkbox" bind:checked={matchCase} onchange={onsearch} {onkeydown} />
			Match capitals
		</label>
		<label class="check">
			<input type="checkbox" bind:checked={wholeWord} onchange={onsearch} {onkeydown} />
			Whole words only
		</label>
		<p class="count num" role="status">{summary}</p>
	</div>
	<div class="actions">
		<Button size="sm" variant="secondary" disabled={found === 0} onclick={() => onmove(-1)}>
			Previous
		</Button>
		<Button size="sm" variant="secondary" disabled={found === 0} onclick={() => onmove(1)}>
			Next
		</Button>
		{#if !readOnly}
			<Button
				size="sm"
				variant="secondary"
				disabled={found === 0 || current < 0 || busy}
				onclick={onreplace}
			>
				Replace
			</Button>
			<Button size="sm" variant="secondary" disabled={found === 0 || busy} onclick={onreplaceall}>
				Replace all
			</Button>
		{/if}
		<IconButton label="Close find" icon="x" size="sm" onclick={onclose} />
	</div>
</div>

<style>
	.find {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-2) var(--space-4);
		padding: var(--space-2) var(--space-3);
		background: var(--surface-2);
		border-bottom: 1px solid var(--border);
	}
	.fields,
	.options,
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.field input {
		height: var(--target-min);
		width: 12rem;
		padding: 0 var(--space-2);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		font-size: var(--fs-base);
	}
	.check {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--target-min);
		font-size: var(--fs-sm);
	}
	.check input {
		width: 1.1rem;
		height: 1.1rem;
		accent-color: var(--accent);
	}
	.count {
		margin: 0;
		min-width: 8rem;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
</style>
