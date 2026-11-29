<!--
  Editor spike, fallback: a virtualised list with one textarea for each cue. Only the rows
  near the screen exist; the focused row is always kept.
  Query string: ?theme=light|dark&contrast=more
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import type { Attachment } from 'svelte/attachments';
	import SpikeFrame from '../SpikeFrame.svelte';
	import CueRow from './CueRow.svelte';
	import {
		UNSURE_BELOW,
		cueAt,
		formatTime,
		makeTranscript,
		spokenTime,
		wordAt
	} from '../transcript.js';
	import { afterPaint, applyLook, newSaveLog, recordSave, recorder } from '../probe.js';

	const helpId = 'fb-help';
	const help =
		'One box for each caption. Up at the start and Down at the end move between lines. ' +
		'Alt+Enter plays from the line. Alt+T says the line and its time. F8 and Shift+F8 go to ' +
		'the next or previous unsure word. Ctrl+Space plays or pauses.';
	const ESTIMATE = 64;
	const OVERSCAN = 800;

	const t0 = performance.now();
	const cues = makeTranscript(1500);
	const texts = $state(cues.map((c) => c.text));
	const heights = new Float64Array(cues.length).fill(ESTIMATE);
	const saves = newSaveLog();
	const rec = recorder();

	let version = $state(0);
	let scrollTop = $state(0);
	let viewHeight = $state(800);
	let focused = $state(-1);
	let now = $state({ cue: -1, word: -1 });
	let playing = $state(false);
	let follow = $state(true);
	let announcement = $state('');
	let scroller: HTMLDivElement;
	let clock = 0;
	let timer: ReturnType<typeof setInterval> | undefined;

	const offsets = $derived.by(() => {
		void version;
		const out = new Float64Array(cues.length + 1);
		for (let i = 0; i < cues.length; i++) out[i + 1] = out[i] + heights[i];
		return out;
	});

	function indexAt(y: number): number {
		let lo = 0;
		let hi = cues.length - 1;
		while (lo < hi) {
			const mid = (lo + hi + 1) >> 1;
			if (offsets[mid] <= y) lo = mid;
			else hi = mid - 1;
		}
		return lo;
	}

	const visible = $derived.by(() => {
		const first = indexAt(Math.max(0, scrollTop - OVERSCAN));
		const last = indexAt(scrollTop + viewHeight + OVERSCAN);
		const out: number[] = [];
		if (focused >= 0 && focused < first) out.push(focused);
		for (let i = first; i <= last; i++) out.push(i);
		if (focused > last) out.push(focused);
		return out;
	});

	const status = $derived(
		focused >= 0
			? `Line ${(focused + 1).toLocaleString()} of ${cues.length.toLocaleString()} · ${formatTime(cues[focused].start)}`
			: `${cues.length.toLocaleString()} lines`
	);

	let observer: ResizeObserver | undefined;
	const measure: Attachment<HTMLElement> = (el) => {
		observer?.observe(el);
		return () => observer?.unobserve(el);
	};

	function onResize(entries: ResizeObserverEntry[]) {
		let changed = false;
		let shift = 0;
		for (const e of entries) {
			const el = e.target as HTMLElement;
			const i = Number(el.dataset.index);
			const h = e.borderBoxSize[0]?.blockSize ?? el.offsetHeight;
			if (Number.isNaN(i) || Math.abs(h - heights[i]) < 0.5) continue;
			if (offsets[i] + heights[i] <= scroller.scrollTop) shift += h - heights[i];
			heights[i] = h;
			changed = true;
		}
		if (!changed) return;
		version += 1;
		// Keep what is on screen still when rows above it turn out taller or shorter.
		if (shift) scroller.scrollTop += shift;
	}

	let scrollQueued = false;
	function onScroll() {
		if (scrollQueued) return;
		scrollQueued = true;
		requestAnimationFrame(() => {
			scrollQueued = false;
			scrollTop = scroller.scrollTop;
		});
	}

	function focusRow(i: number) {
		focused = i;
	}

	function edit(i: number, text: string) {
		texts[i] = text;
		recordSave(saves, [i]);
	}

	function say(words: string) {
		// Clear first so the same words are read again.
		announcement = '';
		void tick().then(() => (announcement = words));
	}

	async function focusCue(i: number, at: 'start' | 'end' = 'end') {
		const top = offsets[i];
		if (top < scroller.scrollTop || top + heights[i] > scroller.scrollTop + viewHeight) {
			scroller.scrollTop = top - viewHeight / 2;
			scrollTop = scroller.scrollTop;
		}
		focused = i;
		await tick();
		const el = scroller.querySelector<HTMLTextAreaElement>(`textarea[data-cue="${i}"]`);
		if (!el) return;
		el.focus({ preventScroll: true });
		const pos = at === 'end' ? el.value.length : 0;
		el.setSelectionRange(pos, pos);
	}

	function nextUnsure(from: number, dir: 1 | -1) {
		for (let k = 1; k <= cues.length; k++) {
			const i = (from + dir * k + cues.length) % cues.length;
			const w = cues[i].words.find((w) => w.probability < UNSURE_BELOW);
			if (w) {
				void focusCue(i).then(() => {
					const el = scroller.querySelector<HTMLTextAreaElement>(`textarea[data-cue="${i}"]`);
					el?.setSelectionRange(w.from, w.to);
				});
				say(
					`Unsure word: ${cues[i].text.slice(w.from, w.to)}. Line at ${spokenTime(cues[i].start)}.`
				);
				return;
			}
		}
	}

	function onkey(i: number, e: KeyboardEvent, el: HTMLTextAreaElement) {
		const caretAt = el.selectionStart === el.selectionEnd ? el.selectionStart : -1;
		if (e.key === 'ArrowUp' && caretAt === 0 && i > 0) {
			e.preventDefault();
			void focusCue(i - 1, 'end');
		} else if (e.key === 'ArrowDown' && caretAt === el.value.length && i < cues.length - 1) {
			e.preventDefault();
			void focusCue(i + 1, 'start');
		} else if (e.key === 'Enter' && e.altKey) {
			e.preventDefault();
			play(cues[i].start);
			say(`Playing from ${spokenTime(cues[i].start)}.`);
		} else if (e.key === 'Enter') {
			e.preventDefault();
			say('Splitting a line is not part of this test.');
		} else if (e.key.toLowerCase() === 't' && e.altKey) {
			e.preventDefault();
			say(`Line ${i + 1} of ${cues.length}, at ${spokenTime(cues[i].start)}.`);
		} else if (e.key === 'F8') {
			e.preventDefault();
			nextUnsure(i, e.shiftKey ? -1 : 1);
		} else if (e.key === ' ' && e.ctrlKey) {
			e.preventDefault();
			toggle();
		}
	}

	function setTime(t: number) {
		const ci = cueAt(cues, t);
		const wi = ci >= 0 ? wordAt(cues[ci], t) : -1;
		if (ci === now.cue && wi === now.word) return;
		now = { cue: ci, word: wi };
		rec.moved();
		if (follow && ci >= 0) {
			const top = offsets[ci];
			if (top < scroller.scrollTop + 40 || top + heights[ci] > scroller.scrollTop + viewHeight - 80)
				scroller.scrollTop = top - viewHeight / 3;
		}
	}

	function play(t: number) {
		clock = t;
		playing = true;
		clearInterval(timer);
		timer = setInterval(() => {
			clock += 0.1;
			setTime(clock);
		}, 100);
	}
	function pause() {
		playing = false;
		clearInterval(timer);
	}
	function toggle() {
		if (playing) pause();
		else play(clock);
	}

	onMount(() => {
		applyLook();
		observer = new ResizeObserver(onResize);
		for (const el of scroller.querySelectorAll<HTMLElement>('[data-index]')) observer.observe(el);
		viewHeight = scroller.clientHeight;
		const ro = new ResizeObserver(() => (viewHeight = scroller.clientHeight));
		ro.observe(scroller);
		const buildMs = performance.now() - t0;
		void afterPaint().then(() => {
			window.spike = {
				kind: 'fallback',
				ready: true,
				cues: cues.length,
				loadMs: performance.now(),
				buildMs,
				saves,
				start: () => rec.start(),
				stop: () => rec.stop(),
				play: (t, f) => {
					follow = f;
					play(t);
				},
				pause,
				focusCue: async (i) => {
					await focusCue(i);
					await afterPaint();
				},
				textOf: (i) => texts[i],
				nowCue: () => now.cue,
				scroller: () => scroller
			};
		});
		return () => {
			clearInterval(timer);
			observer?.disconnect();
			ro.disconnect();
			delete window.spike;
		};
	});
</script>

<SpikeFrame
	title="Editor spike: a list of line editors"
	other={{ route: '/spike-editor/codemirror', label: 'Open the CodeMirror editor' }}
	{playing}
	bind:follow
	{status}
	{helpId}
	{help}
	ontoggle={toggle}
>
	<div class="scroller" bind:this={scroller} onscroll={onScroll}>
		<div class="rows" role="list" aria-label="Transcript" style:height="{offsets[cues.length]}px">
			{#each visible as i (i)}
				<CueRow
					index={i}
					total={cues.length}
					cue={cues[i]}
					text={texts[i]}
					nowWord={now.cue === i ? now.word : -1}
					top={offsets[i]}
					{helpId}
					{measure}
					{onkey}
					onedit={edit}
					onplay={play}
					onfocusrow={focusRow}
				/>
			{/each}
		</div>
	</div>
	<div class="sr-only" aria-live="polite">{announcement}</div>
</SpikeFrame>

<style>
	.scroller {
		height: 100%;
		overflow: auto;
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
		background: var(--surface);
		padding: var(--space-4) var(--space-3);
	}
	.rows {
		position: relative;
	}
</style>
