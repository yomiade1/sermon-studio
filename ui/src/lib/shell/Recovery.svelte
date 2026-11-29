<!--
  The recovery screen: shown instead of the app when the core or the interface
  hits a problem it did not expect. Saved work is in the library, so reloading
  the window is safe.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Icon from '../components/Icon.svelte';

	interface Props {
		onreload: () => void;
	}

	let { onreload }: Props = $props();

	let heading: HTMLHeadingElement | undefined = $state();

	$effect(() => {
		heading?.focus();
	});
</script>

<main class="recovery" aria-labelledby="recovery-title">
	<div class="card" role="alert">
		<span class="icon"><Icon name="warn" /></span>
		<h1 id="recovery-title" tabindex="-1" bind:this={heading}>Something went wrong</h1>
		<p>
			Sermon Studio hit a problem it did not expect. Your saved work is safe. Reload the window to
			carry on.
		</p>
		<p class="hint">
			A note about the problem was added to the log. It does not include your sermons.
		</p>
		<div class="actions">
			<Button variant="primary" icon="undo" onclick={onreload}>Reload the window</Button>
		</div>
	</div>
</main>

<style>
	.recovery {
		height: 100%;
		display: grid;
		place-items: center;
		padding: var(--shell-gutter);
		background: var(--bg);
	}
	.card {
		max-width: var(--shell-cmd-max);
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-6);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
		background: var(--surface);
	}
	.icon {
		color: var(--danger);
	}
	h1 {
		margin: 0;
		font-size: var(--fs-xl);
	}
	p {
		margin: 0;
	}
	.hint {
		color: var(--muted);
		font-size: var(--fs-sm);
	}
</style>
