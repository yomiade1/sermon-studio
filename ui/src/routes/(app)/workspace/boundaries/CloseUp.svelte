<!--
  A close look at one boundary (1.1.1's start and end close-ups):

  - the exact time, in a field, with buttons to move it 1 second earlier
    or later;
  - two 10-second Listen buttons, either side of the boundary;
  - the sound 40 seconds either side, with the boundary in the middle:
    click to move it there (a pointer convenience, as in 1.1.1; the field,
    the buttons and the words do the same by keyboard);
  - the words heard around it, each a button that moves the boundary to
    where that word starts and plays exactly that word. The times are
    recognition's own; a service version 1.1.1 recognised kept none, so
    there they are spread evenly across each line and called a guess;
  - what was said just outside the section.

  The page owns the times; this asks it to move them (`onmove`).
-->
<script lang="ts">
	import Button from '#lib/components/Button.svelte';
	import { clock, type PeakLoader } from '#lib/waveform/index.js';
	import type { ServiceLine } from '#lib/bindings.js';
	import { fieldTime, readTime } from './time';
	import { wordsNear, type NearWord } from './words';

	interface Props {
		edge: 'start' | 'end';
		/** The section's start and end, from the start of the recording. */
		startMs: number;
		endMs: number;
		durationMs: number;
		lines: readonly ServiceLine[];
		loadPeaks: PeakLoader;
		/** What was said just outside the section. */
		hint: string;
		/** Move this edge to `ms`. */
		onmove: (ms: number) => void;
		/** Play `fromMs` to `toMs` and stop. */
		onlisten: (fromMs: number, toMs: number) => void;
		/** The typed time could not be read, or reads again. */
		onproblem?: (problem: string | null) => void;
		/** What the person has typed in the field and not used yet, or null. */
		typed?: string | null;
	}

	let {
		edge,
		startMs,
		endMs,
		durationMs,
		lines,
		loadPeaks,
		hint,
		onmove,
		onlisten,
		onproblem,
		typed = $bindable(null)
	}: Props = $props();

	const uid = $props.id();
	const SPAN = 40_000;
	const at = $derived(edge === 'start' ? startMs : endMs);
	const name = $derived(edge === 'start' ? 'Start' : 'End');
	const lower = $derived(edge === 'start' ? 'start' : 'end');

	// The field shows the time until the person types; then their text,
	// until they leave the field or press Enter.
	let problem: string | null = $state(null);
	const shown = $derived(typed ?? fieldTime(at));

	function commitTyped() {
		if (typed === null) return;
		const text = typed;
		if (text === fieldTime(at)) {
			typed = null;
			return;
		}
		const read = readTime(text);
		if ('problem' in read) {
			problem = read.problem;
			onproblem?.(`Check the ${lower} time. ${read.problem}`);
			return;
		}
		typed = null;
		problem = null;
		onproblem?.(null);
		onmove(read.ms);
	}

	const near = $derived(wordsNear(lines, at));

	function wordName(w: NearWord): string {
		const time = clock(w.timeMs, true);
		return w.exact
			? `${w.text}, at ${time}: move the ${lower} here and hear the word`
			: `${w.text}, at about ${time}: move the ${lower} here and hear it`;
	}

	/** Moves the boundary to where the word starts, and plays exactly that word. */
	function pickWord(w: NearWord) {
		onmove(w.timeMs);
		if (w.endMs > w.timeMs) onlisten(w.timeMs, w.endMs);
	}

	// ---- The sound around it ---------------------------------------------

	let canvas: HTMLCanvasElement | undefined = $state();
	let width = $state(0);
	let values: number[] = $state.raw([]);
	let firstMs = $state(0);
	const BIN = 100;

	$effect(() => {
		const from = Math.max(0, at - SPAN);
		const to = Math.min(durationMs, at + SPAN);
		let gone = false;
		loadPeaks(BIN, from, to)
			.then((slice) => {
				if (gone || !slice) return;
				values = slice.values;
				firstMs = slice.firstBin * slice.binMs;
			})
			.catch(() => {
				if (!gone) values = [];
			});
		return () => {
			gone = true;
		};
	});

	$effect(() => {
		const g = canvas?.getContext('2d');
		if (!canvas || !g || !width) return;
		const height = canvas.clientHeight || 64;
		const ratio = Math.min(2, window.devicePixelRatio || 1);
		canvas.width = Math.round(width * ratio);
		canvas.height = Math.round(height * ratio);
		g.setTransform(ratio, 0, 0, ratio, 0, 0);
		g.clearRect(0, 0, width, height);
		const style = getComputedStyle(canvas);
		const wave = style.getPropertyValue('--wave').trim() || 'GrayText';
		const inside = style.getPropertyValue('--wave-in').trim() || 'CanvasText';
		const mark = style.getPropertyValue('--text').trim() || 'CanvasText';
		const mid = height / 2;
		for (let x = 2; x < width - 2; x += 4) {
			const t = at - SPAN + (x / width) * 2 * SPAN;
			if (t < 0 || t > durationMs) continue;
			const i = Math.floor((t - firstMs) / BIN);
			const v = values[i] ?? 0;
			const bar = Math.max(2, (v / 255) * (height - 12));
			g.fillStyle = t >= startMs && t <= endMs ? inside : wave;
			g.fillRect(x - 1, mid - bar / 2, 2, bar);
		}
		g.fillStyle = mark;
		g.fillRect(width / 2 - 1.5, 2, 3, height - 4);
	});

	function pick(e: MouseEvent) {
		const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
		const t = at - SPAN + ((e.clientX - box.left) / Math.max(1, box.width)) * 2 * SPAN;
		onmove(Math.round(Math.max(0, Math.min(durationMs, t))));
	}

	const listens = $derived(
		edge === 'start'
			? [
					{
						label: '10 s before',
						name: 'Play 10 seconds before the start',
						tip: 'Check nothing from the sermon is cut off',
						from: Math.max(0, startMs - 10_000),
						to: startMs
					},
					{
						label: 'First 10 s',
						name: 'Play the first 10 seconds of the sermon',
						tip: 'Check the sermon starts here',
						from: startMs,
						to: Math.min(endMs, startMs + 10_000)
					}
				]
			: [
					{
						label: 'Last 10 s',
						name: 'Play the last 10 seconds of the sermon',
						tip: 'Check the sermon ends here',
						from: Math.max(startMs, endMs - 10_000),
						to: endMs
					},
					{
						label: '10 s after',
						name: 'Play 10 seconds after the end',
						tip: 'Check nothing from the sermon comes after this',
						from: endMs,
						to: Math.min(durationMs, endMs + 10_000)
					}
				]
	);
</script>

<section class="closeup" aria-labelledby="{uid}-title">
	<div class="head">
		<h3 id="{uid}-title">{name}</h3>
		<div class="stepper">
			<Button
				size="sm"
				aria-label="{name}: 1 second earlier"
				onclick={() => onmove(Math.max(0, at - 1000))}
			>
				−1 s
			</Button>
			<label class="field">
				<span class="sr-only">{name} time, in hours, minutes and seconds</span>
				<input
					class="num"
					inputmode="decimal"
					autocomplete="off"
					spellcheck="false"
					value={shown}
					aria-invalid={problem ? 'true' : undefined}
					aria-describedby={problem ? `${uid}-problem` : `${uid}-format`}
					oninput={(e) => (typed = e.currentTarget.value)}
					onblur={commitTyped}
					onkeydown={(e) => {
						if (e.key === 'Enter') {
							e.preventDefault();
							commitTyped();
						} else if (e.key === 'Escape' && typed !== null) {
							e.preventDefault();
							typed = null;
							problem = null;
							onproblem?.(null);
						}
					}}
				/>
			</label>
			<Button
				size="sm"
				aria-label="{name}: 1 second later"
				onclick={() => onmove(Math.min(durationMs, at + 1000))}
			>
				+1 s
			</Button>
		</div>
	</div>
	<p class="sr-only" id="{uid}-format">For example 00:25:12. Press Enter to use it.</p>
	{#if problem}
		<p class="problem" id="{uid}-problem">{problem}</p>
	{/if}

	<div class="listen" role="group" aria-label="Listen around the {lower}">
		{#each listens as l (l.label)}
			<Button
				size="sm"
				variant="quiet"
				icon="play"
				aria-label={l.name}
				title={l.tip}
				disabled={!(l.to > l.from)}
				onclick={() => onlisten(l.from, l.to)}
			>
				{l.label}
			</Button>
		{/each}
	</div>

	<div class="sound" bind:clientWidth={width}>
		<!-- Pointer only: the field, the buttons and the words do this by keyboard. -->
		<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
		<div class="pick" title="Click to move the {lower} here" onclick={pick}>
			<canvas bind:this={canvas} aria-hidden="true"></canvas>
		</div>
		<span class="edge left num" aria-hidden="true">−40 s</span>
		<span class="edge right num" aria-hidden="true">+40 s</span>
	</div>

	{#if near.before.length || near.after.length}
		<div class="words" role="group" aria-label="Words heard around the {lower}">
			{#each near.before as w (w.key)}
				<button
					type="button"
					class:out={edge === 'start'}
					aria-label={wordName(w)}
					onclick={() => pickWord(w)}
				>
					{w.text}
				</button>
			{/each}
			<span class="cut" role="img" aria-label="The sermon {lower}s here"></span>
			{#each near.after as w (w.key)}
				<button
					type="button"
					class:out={edge === 'end'}
					aria-label={wordName(w)}
					onclick={() => pickWord(w)}
				>
					{w.text}
				</button>
			{/each}
		</div>
		<p class="hint">
			{#if near.exact}
				Select a word to move the {lower} to where it starts. You hear the word as you select it.
			{:else}
				Select a word to move the {lower} to where it seems to start. Version 1.1.1 kept no word times,
				so these times are a guess. Listen to check.
			{/if}
		</p>
	{:else}
		<p class="hint">No words were heard within 40 seconds of the {lower}.</p>
	{/if}
	<p class="hint">{hint}</p>
</section>

<style>
	.closeup {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
		background: var(--surface);
		min-width: 0;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	h3 {
		margin: 0 auto 0 0;
		font-size: var(--fs-lg);
	}
	.stepper {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.field input {
		width: 8.5rem;
		min-height: var(--target-min);
		padding: 0 var(--space-2);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		background: var(--surface);
		color: var(--text);
		font: inherit;
		text-align: center;
	}
	.field input[aria-invalid='true'] {
		border-color: var(--danger);
	}
	.problem {
		margin: 0;
		color: var(--danger);
		font-size: var(--fs-sm);
	}
	.listen {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.sound {
		position: relative;
		height: 4.5rem;
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface-2);
	}
	.pick {
		position: absolute;
		inset: 0;
		cursor: pointer;
	}
	canvas {
		width: 100%;
		height: 100%;
		display: block;
	}
	.edge {
		position: absolute;
		bottom: var(--space-1);
		font-size: var(--fs-xs);
		color: var(--muted);
		pointer-events: none;
	}
	.left {
		left: var(--space-2);
	}
	.right {
		right: var(--space-2);
	}
	.words {
		margin: 0;
		font: 400 var(--fs-lg) / 1.9 var(--font-read);
		overflow-wrap: anywhere;
	}
	.words button {
		min-height: var(--target-min);
		padding: 0 var(--space-1);
		border: 0;
		border-radius: var(--r-s);
		background: transparent;
		color: var(--text);
		font: inherit;
		cursor: pointer;
	}
	.words button:hover {
		background: var(--sunken);
	}
	.words button.out {
		color: var(--muted);
	}
	.cut {
		display: inline-block;
		width: 3px;
		height: 1.2em;
		margin: 0 var(--space-1);
		vertical-align: -0.2em;
		border-radius: 2px;
		background: var(--text);
	}
	.hint {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	@media (forced-colors: active) {
		.cut {
			background: CanvasText;
		}
	}
</style>
