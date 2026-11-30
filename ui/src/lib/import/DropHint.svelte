<!--
  What the window shows while recordings are dragged over it. Dropping them
  opens the import sheet. Only for the pointer: the sheet's own buttons do
  the same from the keyboard, so this is hidden from screen readers.
-->
<script lang="ts">
	import Icon from '../components/Icon.svelte';

	interface Props {
		shown: boolean;
	}

	let { shown }: Props = $props();
</script>

{#if shown}
	<div class="drop" aria-hidden="true">
		<div class="card">
			<Icon name="import" />
			<strong>Drop the recordings to import them</strong>
			<span>MP4, MOV, MKV, MP3, M4A, WAV or FLAC, or a folder of them.</span>
		</div>
	</div>
{/if}

<style>
	.drop {
		position: fixed;
		inset: 0;
		z-index: 50;
		display: grid;
		place-items: center;
		padding: var(--space-6);
		background: var(--scrim);
		pointer-events: none;
	}
	.card {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-6) var(--space-8);
		border: 2px dashed var(--accent);
		border-radius: var(--r-l);
		background: var(--surface);
		color: var(--text);
		text-align: center;
		box-shadow: var(--shadow-2);
	}
	.card span {
		color: var(--muted);
	}
	@media (forced-colors: active) {
		.card {
			border-color: CanvasText;
		}
	}
</style>
