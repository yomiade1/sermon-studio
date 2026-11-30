<!--
  The waveform: the sound of the whole service, coloured by part, with the
  section's start and end handles and the playhead.

  - The bars are drawn on a canvas from the core's peaks, at the level that
    suits the zoom (`view.ts`, `peaks.ts`, `render.ts`).
  - The waveform itself is a slider for the playhead; the two handles are
    sliders for the start and the end. Their keys are 1.1.1's (`keys.ts`).
  - Dragging a handle, the playhead or a Shift-drag range changes only what
    is drawn until the pointer is let go; then the change is committed once.
    Keys are held back during a drag, so nothing can open on top (`drag.svelte.ts`).
  - Parts of the service are shown with their names above the bars, in a
    legend, and as a list for screen readers.

  The page owns the truth: `startMs` and `endMs` are bindable and
  `onboundschange` says when they were committed; `positionMs` comes from the
  player and `onseek` asks it to move.
-->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import Button from '../components/Button.svelte';
	import {
		clampBound,
		clampBounds,
		MIN_LENGTH_MS,
		type Bounds,
		type BoundsChange,
		type Edge
	} from './bounds';
	import { holdKeys } from './drag.svelte';
	import { keyAction, type Target } from './keys';
	import { PeakCache, type PeakLoader } from './peaks';
	import { readColours, WaveRenderer } from './render';
	import { KIND_NAMES, KIND_TOKENS, KINDS, sectionName, type Section } from './sections';
	import { clock, spoken } from './time';
	import {
		levelFor,
		pan,
		reveal,
		showBounds,
		timeToX,
		whole,
		xToTime,
		zoom,
		type View
	} from './view';

	interface Props {
		/** The length of the recording. */
		durationMs: number;
		/** Fetches peaks; for a sermon, `corePeaks(id)`. */
		loadPeaks: PeakLoader;
		/** The section's start; committed changes are written back. */
		startMs?: number;
		/** The section's end; committed changes are written back. */
		endMs?: number;
		/** Where the player is. */
		positionMs?: number;
		/** Parts of the service, best guesses. */
		sections?: Section[];
		/** The shown stretch of the service. */
		view?: View;
		/** The shortest the section may be. */
		minLengthMs?: number;
		/** The waveform's name. */
		label?: string;
		startLabel?: string;
		endLabel?: string;
		/** The button that shows the section. */
		showLabel?: string;
		/** The person asked to play from `ms`. */
		onseek?: (ms: number) => void;
		/** The start or end was committed. */
		onboundschange?: (bounds: Bounds, how: BoundsChange) => void;
		/** A drag began or ended. */
		ondragchange?: (dragging: boolean) => void;
	}

	let {
		durationMs,
		loadPeaks,
		startMs = $bindable(0),
		endMs = $bindable(0),
		positionMs = 0,
		sections = [],
		view = $bindable(),
		minLengthMs = MIN_LENGTH_MS,
		label = 'Waveform',
		startLabel = 'Sermon start',
		endLabel = 'Sermon end',
		showLabel = 'Show the sermon',
		onseek,
		onboundschange,
		ondragchange
	}: Props = $props();

	const uid = $props.id();

	type Drag =
		| { kind: Edge; ms: number; grab: number }
		| { kind: 'scrub'; ms: number }
		| { kind: 'range'; from: number; to: number };

	let stage: HTMLDivElement | undefined = $state();
	let canvas: HTMLCanvasElement | undefined = $state();
	let probe: HTMLSpanElement | undefined = $state();
	let surface: HTMLDivElement | undefined = $state();
	const handles: Record<Edge, HTMLDivElement | undefined> = $state({
		start: undefined,
		end: undefined
	});

	let width = $state(0);
	let height = $state(0);
	let peaksVersion = $state(0);
	let coloursVersion = $state(0);
	let drag = $state<Drag | null>(null);
	// The player's position, until the person seeks again.
	let shownPosition = $derived(positionMs);
	let renderer: WaveRenderer | null = null;
	let values: Float32Array | undefined;
	let frameRequest = 0;
	let release: (() => void) | null = null;
	let stageLeft = 0;

	const cache = $derived(new PeakCache(loadPeaks, () => peaksVersion++));
	const shown: View = $derived(view ?? whole(durationMs));

	// A new recording starts on the whole service.
	let lastDuration = untrack(() => durationMs);
	$effect.pre(() => {
		if (durationMs !== lastDuration || !view) {
			lastDuration = durationMs;
			view = whole(durationMs);
		}
	});

	const shownStart = $derived(drag?.kind === 'start' ? drag.ms : startMs);
	const shownEnd = $derived(drag?.kind === 'end' ? drag.ms : endMs);
	const shownPlay = $derived(drag?.kind === 'scrub' ? drag.ms : shownPosition);
	const keyState = $derived({
		startMs,
		endMs,
		positionMs: shownPosition,
		durationMs,
		minLengthMs
	});

	const x = (ms: number) => timeToX(ms, shown, width);

	function setShown(next: View) {
		view = next;
	}

	// ---- Drawing ----------------------------------------------------------

	function frame() {
		const xPlay = x(shownPlay);
		return {
			xStart: x(shownStart),
			xEnd: x(shownEnd),
			xPlay: xPlay >= -4 && xPlay <= width + 4 ? xPlay : null,
			selection: drag?.kind === 'range' ? ([x(drag.from), x(drag.to)] as [number, number]) : null
		};
	}

	function schedule() {
		if (frameRequest || typeof requestAnimationFrame === 'undefined') return;
		frameRequest = requestAnimationFrame(() => {
			frameRequest = 0;
			renderer?.compose(frame());
		});
	}

	// The bars: when the view, the size, the peaks or the colours change.
	$effect(() => {
		void peaksVersion;
		void coloursVersion;
		const v = shown;
		const r = renderer;
		const c = cache;
		if (!r) return;
		r.resize(width, height, typeof devicePixelRatio === 'number' ? devicePixelRatio : 1);
		if (!r.ready) return;
		const level = levelFor(v, r.bars);
		c.want(level, v.startMs, v.endMs);
		values = c.bars(level, v.startMs, v.endMs, r.bars, values);
		r.drawBars(values);
		schedule();
	});

	// A frame: when anything drawn on top of the bars moves.
	$effect(() => {
		void [shownStart, shownEnd, shownPlay, shown.startMs, shown.endMs, width, height];
		if (drag?.kind === 'range') void [drag.from, drag.to];
		schedule();
	});

	function refreshColours() {
		if (!renderer || !probe) return;
		renderer.colours = readColours(probe);
		coloursVersion++;
	}

	onMount(() => {
		if (!canvas || !stage) return;
		renderer = new WaveRenderer(canvas);
		refreshColours();
		const measure = () => {
			if (!stage) return;
			width = stage.clientWidth;
			height = stage.clientHeight;
		};
		measure();
		const sizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
		sizes?.observe(stage);
		// Light, dark, higher contrast and Windows contrast themes.
		const themes = new MutationObserver(refreshColours);
		themes.observe(document.documentElement, {
			attributes: true,
			attributeFilter: ['data-theme', 'data-contrast', 'class', 'style']
		});
		const queries = [
			'(prefers-color-scheme: dark)',
			'(forced-colors: active)',
			'(prefers-contrast: more)'
		].map((q) => window.matchMedia(q));
		for (const q of queries) q.addEventListener('change', refreshColours);
		return () => {
			sizes?.disconnect();
			themes.disconnect();
			for (const q of queries) q.removeEventListener('change', refreshColours);
			if (frameRequest) cancelAnimationFrame(frameRequest);
			endDrag();
		};
	});

	// ---- Changes ----------------------------------------------------------

	function commit(bounds: Bounds, how: BoundsChange) {
		const next = clampBounds(bounds, durationMs, minLengthMs);
		if (next.startMs === startMs && next.endMs === endMs) return;
		startMs = next.startMs;
		endMs = next.endMs;
		onboundschange?.(next, how);
	}

	function moveEdge(edge: Edge, ms: number, how: BoundsChange) {
		const value = clampBound(edge, ms, { startMs, endMs }, durationMs, minLengthMs);
		commit(edge === 'start' ? { startMs: value, endMs } : { startMs, endMs: value }, how);
	}

	function seek(ms: number) {
		const to = Math.round(Math.max(0, Math.min(ms, durationMs)));
		shownPosition = to;
		onseek?.(to);
	}

	function onkey(target: Target, e: KeyboardEvent) {
		const action = keyAction(target, e, keyState);
		if (!action) return;
		e.preventDefault();
		e.stopPropagation();
		switch (action.kind) {
			case 'bound':
				moveEdge(action.edge, action.ms, 'key');
				// The moved handle stays in view, as in 1.1.1.
				if (action.edge === target) setShown(reveal(shown, action.ms, durationMs));
				break;
			case 'seek':
				seek(action.ms);
				setShown(reveal(shown, action.ms, durationMs));
				break;
			case 'zoom':
				setShown(zoom(shown, action.factor, shownPosition, durationMs));
				break;
			case 'pan':
				setShown(pan(shown, action.direction, durationMs));
				break;
		}
	}

	// ---- The view ---------------------------------------------------------

	export function zoomIn() {
		setShown(zoom(shown, 2, shownPosition, durationMs));
	}
	export function zoomOut() {
		setShown(zoom(shown, 0.5, shownPosition, durationMs));
	}
	export function earlier() {
		setShown(pan(shown, -1, durationMs));
	}
	export function later() {
		setShown(pan(shown, 1, durationMs));
	}
	export function wholeService() {
		setShown(whole(durationMs));
	}
	export function showSection() {
		setShown(showBounds({ startMs, endMs }, durationMs));
	}
	/** Moves focus to a handle, bringing it into view. */
	export function focusHandle(edge: Edge) {
		handles[edge]?.focus();
	}

	// ---- Dragging ---------------------------------------------------------

	function cancelDrag() {
		drag = null;
		endDrag();
	}

	function endDrag() {
		if (!release) return;
		release();
		release = null;
		ondragchange?.(false);
	}

	function beginDrag(el: HTMLElement, e: PointerEvent, next: Drag) {
		el.setPointerCapture?.(e.pointerId);
		stageLeft = stage?.getBoundingClientRect().left ?? 0;
		drag = next;
		release?.();
		release = holdKeys(cancelDrag);
		ondragchange?.(true);
	}

	function timeAt(clientX: number) {
		return xToTime(clientX - stageLeft, shown, width);
	}

	function handleDown(edge: Edge, e: PointerEvent) {
		if (e.button !== 0 || drag) return;
		e.preventDefault();
		e.stopPropagation();
		const el = e.currentTarget as HTMLElement;
		el.focus({ preventScroll: true });
		const value = edge === 'start' ? startMs : endMs;
		const left = stage?.getBoundingClientRect().left ?? 0;
		beginDrag(el, e, { kind: edge, ms: value, grab: e.clientX - left - x(value) });
	}

	function surfaceDown(e: PointerEvent) {
		if (e.button !== 0 || drag) return;
		e.preventDefault();
		surface?.focus({ preventScroll: true });
		const left = stage?.getBoundingClientRect().left ?? 0;
		const ms = xToTime(e.clientX - left, shown, width);
		beginDrag(
			e.currentTarget as HTMLElement,
			e,
			e.shiftKey ? { kind: 'range', from: ms, to: ms } : { kind: 'scrub', ms }
		);
	}

	function pointerMove(e: PointerEvent) {
		const d = drag;
		if (!d) return;
		if (d.kind === 'scrub') d.ms = Math.round(timeAt(e.clientX));
		else if (d.kind === 'range') d.to = Math.round(timeAt(e.clientX));
		else
			d.ms = clampBound(
				d.kind,
				timeAt(e.clientX - d.grab),
				{ startMs, endMs },
				durationMs,
				minLengthMs
			);
	}

	function pointerUp() {
		const d = drag;
		if (!d) return;
		drag = null;
		endDrag();
		if (d.kind === 'scrub') seek(d.ms);
		else if (d.kind === 'range') {
			const [a, b] = d.from <= d.to ? [d.from, d.to] : [d.to, d.from];
			if (b - a >= minLengthMs) commit({ startMs: a, endMs: b }, 'range');
			else seek(d.from);
		} else moveEdge(d.kind, d.ms, 'drag');
	}

	// ---- Words ------------------------------------------------------------

	const sec = (ms: number) => Math.round(ms / 100) / 10;
	const tenths = (ms: number) => clock(ms, Math.round(ms) % 1000 >= 100);
	const flagText = (edge: Edge, ms: number) =>
		`${edge === 'start' ? 'Start' : 'End'} ${tenths(ms)}`;

	const visibleSections = $derived(
		sections
			.filter((s) => s.endMs > shown.startMs && s.startMs < shown.endMs)
			.map((s) => {
				const left = Math.max(0, x(s.startMs));
				const right = Math.min(width, x(s.endMs));
				return { s, left, width: Math.max(0, right - left) };
			})
	);
	const kindsShown = $derived(KINDS.filter((k) => sections.some((s) => s.kind === k)));
	const partWords = (s: Section) => {
		const name = sectionName(s);
		const kind = KIND_NAMES[s.kind];
		return `${name}${name === kind ? '' : ` (${kind})`}: ${spoken(s.startMs)} to ${spoken(s.endMs)}`;
	};
	const inSection = (s: Section) => s.endMs > shownStart && s.startMs < shownEnd;
</script>

<!-- Leaving the window ends a drag without a change. -->
<svelte:window onblur={() => drag && cancelDrag()} />

<div class="waveform" role="group" aria-label={label}>
	<div class="tools" role="group" aria-label="Waveform tools">
		<Button size="sm" onclick={zoomIn}>Zoom in</Button>
		<Button size="sm" onclick={zoomOut}>Zoom out</Button>
		<Button size="sm" onclick={earlier}>Earlier</Button>
		<Button size="sm" onclick={later}>Later</Button>
		<Button size="sm" onclick={wholeService}>Whole service</Button>
		<Button size="sm" onclick={showSection}>{showLabel}</Button>
	</div>

	{#if sections.length}
		<div class="band" aria-hidden="true">
			{#each visibleSections as part (part.s.startMs)}
				<div
					class="part"
					class:out={!inSection(part.s)}
					style:left="{part.left}px"
					style:width="{part.width}px"
					style:--part={`var(${KIND_TOKENS[part.s.kind]})`}
					title="{sectionName(part.s)}: {clock(part.s.startMs)} to {clock(part.s.endMs)}"
				>
					<span class="stripe"></span>
					<span class="name">{sectionName(part.s)}</span>
				</div>
			{/each}
		</div>
	{/if}

	<div class="stage" bind:this={stage} class:dragging={drag !== null}>
		<canvas bind:this={canvas} aria-hidden="true"></canvas>
		<span class="probe" bind:this={probe} aria-hidden="true"></span>
		<div
			class="surface"
			bind:this={surface}
			role="slider"
			tabindex="0"
			aria-label="Playhead"
			aria-valuemin={0}
			aria-valuemax={sec(durationMs)}
			aria-valuenow={sec(shownPosition)}
			aria-valuetext={spoken(shownPosition)}
			aria-describedby="{uid}-surface-keys"
			onkeydown={(e) => onkey('playhead', e)}
			onpointerdown={surfaceDown}
			onpointermove={pointerMove}
			onpointerup={pointerUp}
			onpointercancel={cancelDrag}
			onlostpointercapture={cancelDrag}
		></div>
		{#each ['start', 'end'] as const as edge (edge)}
			{@const value = edge === 'start' ? shownStart : shownEnd}
			{@const committed = edge === 'start' ? startMs : endMs}
			<div
				class="handle {edge}"
				bind:this={handles[edge]}
				style:transform="translateX({x(value)}px)"
				role="slider"
				tabindex="0"
				aria-label={edge === 'start' ? startLabel : endLabel}
				aria-valuemin={edge === 'start' ? 0 : sec(Math.min(durationMs, startMs + minLengthMs))}
				aria-valuemax={edge === 'start' ? sec(Math.max(0, endMs - minLengthMs)) : sec(durationMs)}
				aria-valuenow={sec(committed)}
				aria-valuetext="{spoken(committed)} from the start of the recording"
				aria-describedby="{uid}-handle-keys"
				onkeydown={(e) => onkey(edge, e)}
				onpointerdown={(e) => handleDown(edge, e)}
				onpointermove={pointerMove}
				onpointerup={pointerUp}
				onpointercancel={cancelDrag}
				onlostpointercapture={cancelDrag}
				onfocus={() => setShown(reveal(shown, committed, durationMs))}
			>
				<span class="flag num" aria-hidden="true">{flagText(edge, value)}</span>
			</div>
		{/each}
		{#if cache.failed || cache.empty}
			<p class="state" role="status">
				{cache.failed ?? 'The waveform is not ready yet.'}
			</p>
		{/if}
	</div>

	<div class="below">
		{#if kindsShown.length}
			<ul class="legend" aria-hidden="true">
				{#each kindsShown as kind (kind)}
					<li><i style:background={`var(${KIND_TOKENS[kind]})`}></i>{KIND_NAMES[kind]}</li>
				{/each}
			</ul>
		{/if}
		<p class="showing num" aria-live="polite">
			Showing {clock(shown.startMs)} to {clock(shown.endMs)}
		</p>
	</div>
	<p class="hint">
		Drag a handle, or select it and use the arrow keys: 1 second, Shift for 10 seconds, Alt for a
		tenth. I and O put the start and end at the playhead.
	</p>

	<p class="sr-only" id="{uid}-surface-keys">
		Arrow keys move the playhead 1 second, Shift 10 seconds, Alt a tenth. Home and End go to the
		start and end of the recording. I puts the start at the playhead, O puts the end there. Plus and
		minus zoom. Page Up and Page Down show earlier or later.
	</p>
	<p class="sr-only" id="{uid}-handle-keys">
		Arrow keys move 1 second, Shift 10 seconds, Alt a tenth. Page Up and Page Down move 10 seconds.
		Home and End go to the start and end of the recording.
	</p>
	{#if sections.length}
		<ul class="sr-only" aria-label="Parts of the service, best guesses">
			{#each sections as s (s.startMs)}
				<li>{partWords(s)}</li>
			{/each}
		</ul>
	{/if}
</div>

<style>
	.waveform {
		/* Canvas colours, read by render.ts. Tokens only. */
		--wf-bg: var(--surface-2);
		--wf-bar: var(--wave);
		--wf-bar-in: var(--wave-in);
		--wf-in-bg: var(--accent-soft);
		--wf-playhead: var(--now);
		--wf-playhead-edge: var(--on-now);
		--wf-selection: var(--accent);
		--wf-height: calc(var(--space-8) * 4);
		--wf-handle: calc(var(--target-main) + var(--space-2));
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.band {
		position: relative;
		height: calc(var(--space-5) + var(--space-1));
		overflow: clip;
	}
	.part {
		position: absolute;
		top: 0;
		bottom: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		padding: 0 1px;
		min-width: 0;
	}
	.stripe {
		display: block;
		height: var(--space-2);
		border-radius: var(--r-s);
		background: var(--part);
	}
	.part.out .stripe {
		opacity: 0.45;
	}
	.name {
		font-size: var(--fs-xs);
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
		line-height: 1.1;
	}
	.stage {
		position: relative;
		height: var(--wf-height);
		border-radius: var(--r-m);
		border: 1px solid var(--border);
		background: var(--surface-2);
		overflow: clip;
		touch-action: none;
		user-select: none;
	}
	canvas {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		border-radius: inherit;
	}
	.probe {
		position: absolute;
		width: 0;
		height: 0;
		overflow: hidden;
		forced-color-adjust: none;
	}
	.surface {
		position: absolute;
		inset: 0;
		cursor: pointer;
		border-radius: inherit;
	}
	.surface:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: calc(-1 * var(--ring-width));
	}
	.handle {
		position: absolute;
		top: 0;
		bottom: 0;
		left: calc(var(--wf-handle) / -2);
		width: var(--wf-handle);
		cursor: ew-resize;
		touch-action: none;
		will-change: transform;
		forced-color-adjust: none;
	}
	.handle::before {
		content: '';
		position: absolute;
		left: 50%;
		top: 0;
		bottom: 0;
		width: 3px;
		margin-left: -1.5px;
		background: var(--text);
		border-radius: 2px;
	}
	.handle:focus-visible {
		outline: none;
	}
	.handle:focus-visible::before {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	.handle:focus-visible,
	.handle:hover {
		z-index: 1;
	}
	.flag {
		position: absolute;
		bottom: var(--space-1);
		padding: 0 var(--space-2);
		border-radius: var(--r-s);
		background: var(--text);
		color: var(--surface);
		font-size: var(--fs-xs);
		font-weight: 600;
		line-height: 1.6;
		white-space: nowrap;
	}
	.handle.start .flag {
		left: 50%;
	}
	.handle.end .flag {
		right: 50%;
	}
	.handle.end .flag {
		top: var(--space-1);
		bottom: auto;
	}
	.state {
		position: absolute;
		inset: auto var(--space-3) var(--space-3);
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
		pointer-events: none;
	}
	.below {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-1) var(--space-4);
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-4);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.legend i {
		display: inline-block;
		width: var(--space-3);
		height: var(--space-3);
		border-radius: 3px;
		margin-right: var(--space-1);
		vertical-align: -1px;
	}
	.showing {
		margin: 0 0 0 auto;
	}
	.hint {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	@media (forced-colors: active) {
		.waveform {
			--wf-bg: Canvas;
			--wf-bar: GrayText;
			--wf-bar-in: CanvasText;
			--wf-in-bg: Canvas;
			--wf-playhead: Highlight;
			--wf-playhead-edge: Canvas;
			--wf-selection: Highlight;
		}
		/* Colour is gone, so each part is marked by a line and its name. */
		.part {
			border-left: 1px solid CanvasText;
		}
		.stripe {
			display: none;
		}
		/* Without colour the legend says nothing the names above do not. */
		.legend {
			display: none;
		}
	}
</style>
