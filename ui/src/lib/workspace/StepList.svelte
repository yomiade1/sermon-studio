<!--
  1.1.1's five steps for one sermon: Prepare audio and Analyse the service
  (processing does these), then Boundaries, Transcript and Publish. Each says
  in words whether it is done, the current step, or still to do, with a tick
  for done; a step that cannot be opened yet says why. The three pages are
  links to them; the open page is marked as the current page.
-->
<script lang="ts">
	import Icon from '../components/Icon.svelte';
	import type { Step_Serialize as Step } from '../shell/bridge';
	import type { Page } from './workspace.svelte';

	interface Props {
		steps: readonly Step[];
		/** The page open now, if any. */
		current: Page | null;
		/** Goes to a page that can be opened. */
		onopen: (page: Page) => void;
	}

	let { steps, current, onopen }: Props = $props();

	const STATE_WORDS = { done: 'Done', current: 'Next', toDo: 'To do' } as const;

	function isPage(key: Step['key']): key is Page {
		return key === 'boundaries' || key === 'transcript' || key === 'publish';
	}
</script>

<ol class="steps" aria-label="Steps">
	{#each steps as step, i (step.key)}
		<li class={step.state} aria-current={step.state === 'current' ? 'step' : undefined}>
			<span class="mark" aria-hidden="true">
				{#if step.state === 'done'}<Icon name="check" size="sm" />{:else}{i + 1}{/if}
			</span>
			<div class="text">
				{#if isPage(step.key) && step.locked === null}
					{@const page = step.key}
					<button
						type="button"
						class="name"
						aria-current={current === page ? 'page' : undefined}
						onclick={() => onopen(page)}
					>
						{step.name}
					</button>
				{:else}
					<span class="name">{step.name}</span>
				{/if}
				<span class="state">
					{STATE_WORDS[step.state]}{#if step.locked}<span class="sr-only">, locked</span>{/if}
				</span>
				<span class="about">{step.locked ?? step.about}</span>
			</div>
			{#if step.locked}<span class="lock"><Icon name="lock" size="sm" /></span>{/if}
		</li>
	{/each}
</ol>

<style>
	.steps {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	li {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
	}
	.mark {
		flex: none;
		width: 1.5rem;
		height: 1.5rem;
		border-radius: 50%;
		display: grid;
		place-items: center;
		font: 700 var(--fs-xs) var(--font-ui);
		border: 1.5px solid var(--border-strong);
		color: var(--muted);
	}
	.done .mark {
		border-color: var(--ok);
		background: var(--ok);
		color: var(--surface);
	}
	.current .mark {
		border-color: var(--accent);
		color: var(--accent-ink);
	}
	.text {
		flex: 1;
		min-width: 0;
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 0 var(--space-2);
	}
	.name {
		font-weight: 600;
		color: var(--text);
		justify-self: start;
	}
	button.name {
		min-height: var(--target-min);
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		font-weight: 600;
		color: var(--accent-ink);
		text-decoration: underline;
		text-underline-offset: 0.2em;
		cursor: pointer;
	}
	button.name[aria-current='page'] {
		text-decoration: none;
		color: var(--text);
	}
	.state {
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.about {
		grid-column: 1 / -1;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.lock {
		color: var(--muted);
	}
	@media (forced-colors: active) {
		.mark {
			forced-color-adjust: none;
			border-color: CanvasText;
			color: CanvasText;
			background: Canvas;
		}
		.done .mark {
			background: Highlight;
			border-color: Highlight;
			color: HighlightText;
		}
		button.name {
			color: LinkText;
		}
	}
</style>
