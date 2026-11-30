<!--
  The keyboard shortcuts this version has, for the Help sheet.
-->
<script lang="ts">
	const KEYS: [string[], string][] = [
		[['Ctrl', 'K'], 'Search sermons and commands'],
		[['Ctrl', 'O'], 'Import a service'],
		[['Ctrl', '1'], 'Go to the library'],
		[['Ctrl', '2'], 'Boundaries, when a sermon is open'],
		[['Ctrl', '3'], 'Transcript, when a sermon is open'],
		[['Ctrl', '4'], 'Publish, when a sermon is open'],
		[['F6'], 'Move between the top bar, the sidebar, the page and the player'],
		[['Shift', 'F6'], 'Move back the other way'],
		[['Ctrl', 'Space'], 'Play or pause the recording, even while typing'],
		[['Ctrl', '←'], 'Go back 10 seconds in the recording'],
		[['Ctrl', '→'], 'Go forward 10 seconds in the recording'],
		[['↑', '↓'], 'Move up and down the list of sermons'],
		[['Ctrl', 'Home'], 'Go to the first sermon in the list'],
		[['Ctrl', 'End'], 'Go to the last sermon in the list'],
		[['Esc'], 'Close a window or menu']
	];
</script>

<dl class="keys">
	{#each KEYS as [keys, what] (what)}
		<dt>
			{#each keys as k, i (k)}{#if i > 0}<span class="plus">+</span>{/if}<kbd>{k}</kbd>{/each}
		</dt>
		<dd>{what}</dd>
	{/each}
</dl>

<style>
	.keys {
		display: grid;
		grid-template-columns: auto 1fr;
		gap: var(--space-2) var(--space-4);
		align-items: center;
		margin: 0;
	}
	dt {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	dd {
		margin: 0;
	}
	.plus {
		color: var(--muted);
	}
	kbd {
		font: 500 var(--fs-sm) var(--font-ui);
		padding: 0 var(--space-1);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		background: var(--surface);
	}
</style>
