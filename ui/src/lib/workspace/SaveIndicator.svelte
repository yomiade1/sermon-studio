<!--
  The workspace's one save state, in words with an icon, never colour
  alone: Saved locally, Unsaved changes, Processing… or Changes not saved
  (1.1.1's four). A change is read out politely.
-->
<script lang="ts">
	import Icon from '../components/Icon.svelte';
	import type { IconName } from '../components/icons';
	import { SAVE_WORDS, type SaveState } from './workspace.svelte';

	interface Props {
		state: SaveState;
	}

	let { state }: Props = $props();

	const ICONS: Record<SaveState, IconName> = {
		saved: 'check',
		unsaved: 'info',
		processing: 'activity',
		failed: 'warn'
	};
</script>

<p class="save {state}" role="status">
	<Icon name={ICONS[state]} size="sm" />
	<span>{SAVE_WORDS[state]}</span>
</p>

<style>
	.save {
		margin: 0;
		display: flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--fs-sm);
		color: var(--muted);
		white-space: nowrap;
	}
	.failed {
		color: var(--danger);
		font-weight: 600;
	}
</style>
