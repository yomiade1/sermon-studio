<!--
  Note: a message in the page, next to what it is about. Tones: info, caution,
  done, problem. Each has its own icon and a hidden word for screen readers, so
  the tone is never shown by colour alone.
  Set `live` when the note appears because of something the person just did,
  so it is announced: "polite" for most, "assertive" only for a problem that
  stops the work.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import type { IconName } from './icons';
	import type { Tone } from './types';

	interface Props {
		tone?: Tone;
		title?: string;
		live?: 'polite' | 'assertive';
		children?: Snippet;
		actions?: Snippet;
	}

	let { tone = 'info', title, live, children, actions }: Props = $props();

	const meta: Record<Tone, { icon: IconName; word: string }> = {
		info: { icon: 'info', word: 'Note' },
		caution: { icon: 'warn', word: 'Caution' },
		done: { icon: 'done', word: 'Done' },
		problem: { icon: 'warn', word: 'Problem' }
	};
</script>

<div
	class={['note', tone]}
	role={live === 'assertive' ? 'alert' : live === 'polite' ? 'status' : undefined}
>
	<Icon name={meta[tone].icon} />
	<div class="body">
		<p>
			<span class="sr-only">{meta[tone].word}: </span>
			{#if title}<strong>{title}</strong>{/if}
			{#if children}{@render children()}{/if}
		</p>
		{#if actions}<div class="actions">{@render actions()}</div>{/if}
	</div>
</div>

<style>
	.note {
		display: flex;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		border-radius: var(--r-m);
		background: var(--accent-soft);
		color: var(--text);
	}
	.note > :global(svg) {
		margin-top: 0.1rem;
		color: var(--accent-ink);
	}
	.caution {
		background: var(--warn-soft);
	}
	.caution > :global(svg) {
		color: var(--warn);
	}
	.done {
		background: var(--ok-soft);
	}
	.done > :global(svg) {
		color: var(--ok);
	}
	.problem {
		background: var(--danger-soft);
	}
	.problem > :global(svg) {
		color: var(--danger);
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	p {
		margin: 0;
	}
	strong {
		font-weight: 600;
		margin-right: var(--space-1);
	}
	.actions {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	@media (forced-colors: active) {
		.note {
			border: 1px solid CanvasText;
		}
	}
</style>
