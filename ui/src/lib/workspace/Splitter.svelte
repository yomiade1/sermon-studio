<!--
  The splitter between the page and the side panel (ARIA "window splitter"
  pattern): a focusable separator whose value is the side panel's width.
  Left and Right make the panel 16 pixels wider or narrower (Shift: 64),
  Home and End go to the narrowest and widest. Dragging moves it; the width
  is saved when the drag ends, and after a key press.
-->
<script lang="ts">
	interface Props {
		/** The side panel's width in pixels. */
		value: number;
		min: number;
		max: number;
		/** The id of the panel it resizes. */
		controls: string;
		label: string;
		/** While dragging: the width to show. */
		oninput?: (width: number | null) => void;
		/** The width to keep. */
		onchange: (width: number) => void;
	}

	let { value, min, max, controls, label, oninput, onchange }: Props = $props();

	let dragging: { x: number; from: number } | null = $state(null);
	let live = $state<number | null>(null);
	const shown = $derived(live ?? value);

	function clamp(n: number): number {
		return Math.round(Math.min(max, Math.max(min, n)));
	}

	function onkeydown(e: KeyboardEvent) {
		const step = e.shiftKey ? 64 : 16;
		let next: number | undefined;
		// The panel is on the right: moving the splitter left widens it.
		if (e.key === 'ArrowLeft') next = value + step;
		else if (e.key === 'ArrowRight') next = value - step;
		else if (e.key === 'Home') next = min;
		else if (e.key === 'End') next = max;
		if (next === undefined) return;
		e.preventDefault();
		onchange(clamp(next));
	}

	function onpointerdown(e: PointerEvent) {
		if (e.button !== 0) return;
		e.preventDefault();
		(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
		dragging = { x: e.clientX, from: value };
		live = value;
	}

	function onpointermove(e: PointerEvent) {
		if (!dragging) return;
		live = clamp(dragging.from + (dragging.x - e.clientX));
		oninput?.(live);
	}

	function onpointerup() {
		if (!dragging) return;
		const width = live ?? value;
		dragging = null;
		live = null;
		oninput?.(null);
		onchange(width);
	}
</script>

<!-- A window splitter is a focusable separator that takes keys and drags. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
	class="splitter"
	class:dragging={dragging !== null}
	role="separator"
	aria-orientation="vertical"
	aria-label={label}
	aria-controls={controls}
	aria-valuenow={shown}
	aria-valuemin={min}
	aria-valuemax={max}
	aria-valuetext="{shown} pixels wide"
	tabindex="0"
	{onkeydown}
	{onpointerdown}
	{onpointermove}
	{onpointerup}
	onpointercancel={onpointerup}
></div>

<style>
	.splitter {
		width: var(--space-2);
		flex: none;
		cursor: col-resize;
		touch-action: none;
		background: transparent;
		border-inline-start: 1px solid var(--border);
		position: relative;
	}
	.splitter:hover,
	.splitter.dragging {
		background: var(--sunken);
	}
	.splitter:focus-visible {
		outline-offset: calc(-1 * var(--ring-width));
	}
	@media (forced-colors: active) {
		.splitter {
			border-inline-start-color: CanvasText;
		}
	}
</style>
