<!--
  Settings → Appearance: theme, text size, higher contrast and reduced motion.
  Each change shows at once and is saved in the library.
-->
<script lang="ts">
	import Note from '../components/Note.svelte';
	import SegmentedControl from '../components/SegmentedControl.svelte';
	import Switch from '../components/Switch.svelte';
	import type { SegmentOption } from '../components/types';
	import type { TextSize, Theme } from './bridge';
	import { appearance } from './appearance.svelte';

	const THEMES: SegmentOption[] = [
		{ value: 'auto', label: 'Auto' },
		{ value: 'light', label: 'Light' },
		{ value: 'dark', label: 'Dark' }
	];
	const SIZES: SegmentOption[] = [
		{ value: 'standard', label: 'Standard' },
		{ value: 'large', label: 'Large' },
		{ value: 'extraLarge', label: 'Extra large' }
	];
</script>

<section class="set" aria-labelledby="appearance-heading">
	<h3 id="appearance-heading">Appearance</h3>
	<div class="line">
		<span class="label">Theme</span>
		<SegmentedControl
			label="Theme"
			options={THEMES}
			value={appearance.current.theme}
			onchange={(v) => void appearance.set('theme', v as Theme)}
		/>
	</div>
	<p class="hint">Auto follows the Windows setting.</p>
	<div class="line">
		<span class="label">Text size</span>
		<SegmentedControl
			label="Text size"
			options={SIZES}
			value={appearance.current.textSize}
			onchange={(v) => void appearance.set('textSize', v as TextSize)}
		/>
	</div>
	<p class="hint">This is on top of the text size you chose in Windows.</p>
	<Switch
		label="Higher contrast"
		description="Darker secondary text and stronger borders."
		checked={appearance.current.higherContrast}
		onchange={(on: boolean) => void appearance.set('higherContrast', on)}
	/>
	<Switch
		label="Reduce motion"
		description="Nothing on screen fades or moves."
		checked={appearance.current.reducedMotion}
		onchange={(on: boolean) => void appearance.set('reducedMotion', on)}
	/>
	{#if appearance.problem}
		<Note tone="caution" live="polite">{appearance.problem}</Note>
	{/if}
</section>

<style>
	.set {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	h3 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.label {
		font-weight: 600;
	}
	.hint {
		margin: calc(-1 * var(--space-2)) 0 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
</style>
