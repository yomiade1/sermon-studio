<!--
  Settings → Appearance: theme, text size, higher contrast and reduced motion.
  The settings sheet holds the choices and shows each as a preview; they are
  kept when the person selects Save.
-->
<script lang="ts">
	import SegmentedControl from '../components/SegmentedControl.svelte';
	import Switch from '../components/Switch.svelte';
	import type { SegmentOption } from '../components/types';
	import type { Appearance, TextSize, Theme } from './bridge';

	interface Props {
		value: Appearance;
		onchange: <K extends keyof Appearance>(key: K, value: Appearance[K]) => void;
	}

	let { value, onchange }: Props = $props();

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
			value={value.theme}
			onchange={(v) => onchange('theme', v as Theme)}
		/>
	</div>
	<p class="hint">Auto follows the Windows setting.</p>
	<div class="line">
		<span class="label">Text size</span>
		<SegmentedControl
			label="Text size"
			options={SIZES}
			value={value.textSize}
			onchange={(v) => onchange('textSize', v as TextSize)}
		/>
	</div>
	<p class="hint">This is on top of the text size you chose in Windows.</p>
	<Switch
		label="Higher contrast"
		description="Darker secondary text and stronger borders."
		checked={value.higherContrast}
		onchange={(on: boolean) => onchange('higherContrast', on)}
	/>
	<Switch
		label="Reduce motion"
		description="Nothing on screen fades or moves."
		checked={value.reducedMotion}
		onchange={(on: boolean) => onchange('reducedMotion', on)}
	/>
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
