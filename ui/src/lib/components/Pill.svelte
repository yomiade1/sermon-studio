<!--
  Pill: a short status beside a sermon. Always a word and an icon, never colour alone.
  `todo` (needs you), `done`, `problem`, or `neutral` (working, waiting).
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import type { IconName } from './icons';

	type PillTone = 'todo' | 'done' | 'problem' | 'neutral';

	interface Props {
		tone?: PillTone;
		/** Defaults to an icon that matches the tone. */
		icon?: IconName;
		children: Snippet;
	}

	const defaultIcon: Record<PillTone, IconName> = {
		todo: 'todo',
		done: 'done',
		problem: 'warn',
		neutral: 'activity'
	};

	let { tone = 'neutral', icon, children }: Props = $props();
</script>

<span class={['pill', tone]}>
	<Icon name={icon ?? defaultIcon[tone]} size="sm" />
	{@render children()}
</span>

<style>
	.pill {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		padding: 0.2rem 0.6rem 0.2rem 0.45rem;
		border-radius: var(--r-pill);
		font-size: var(--fs-sm);
		font-weight: 600;
		white-space: nowrap;
		background: var(--sunken);
		color: var(--muted);
	}
	.todo {
		background: var(--accent-soft);
		color: var(--accent-ink);
	}
	.done {
		background: var(--ok-soft);
		color: var(--ok);
	}
	.problem {
		background: var(--danger-soft);
		color: var(--danger);
	}
	@media (forced-colors: active) {
		.pill {
			border: 1px solid CanvasText;
		}
	}
</style>
