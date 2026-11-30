<!--
  The Library list, virtualised: only the rows in view (and a few either side)
  are in the page, so 1,000 sermons cost the same as 20. When `grouped`, rows
  sit under month headings, as in 1.1.1: a heading goes above a row whenever
  its month differs from the row before.

  Every row and heading has a fixed height (shell.css): a row with a found
  transcript line is taller, so where each one goes is still worked out, not
  measured. Up and Down move between rows, Ctrl+Home and Ctrl+End go to the
  first and last, and Tab still works as in any list.

  Each row has a menu (Open, Choose, Remove from the library; Put back in the
  library in Recently removed). While choosing, each row has a tick box.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import List from '../components/List.svelte';
	import ListRow from '../components/ListRow.svelte';
	import Pill from '../components/Pill.svelte';
	import type { MenuItem } from '../components/types';
	import RowMenu from './RowMenu.svelte';
	import { describeLine, type Row, type RowAction } from './library.svelte';

	interface Props {
		items: readonly Row[];
		/** Names the list for screen readers. */
		label: string;
		/** Put rows under month headings. */
		grouped?: boolean;
		/** The rows are in Recently removed: their menu puts them back. */
		removed?: boolean;
		/** Show a tick box on each row. */
		selecting?: boolean;
		selected?: ReadonlySet<string>;
		onopen?: (item: Row) => void;
		ontoggle?: (item: Row, on: boolean) => void;
		onaction?: (item: Row, action: RowAction) => void;
	}

	let {
		items,
		label,
		grouped = true,
		removed = false,
		selecting = false,
		selected = new Set<string>(),
		onopen,
		ontoggle,
		onaction
	}: Props = $props();

	function menuFor(item: Row): MenuItem[] {
		if (removed) {
			return [
				{ id: 'restore', label: 'Put back in the library', icon: 'undo' },
				{ id: 'choose', label: 'Select several', icon: 'check' }
			];
		}
		return [
			{
				id: 'open',
				label: item.line ? `Open at ${item.line.time}` : 'Open',
				icon: 'right'
			},
			{ id: 'folder', label: 'Open the recording’s folder', icon: 'folder' },
			{ id: 'choose', label: 'Select several', icon: 'check' },
			{ id: 'remove', label: 'Remove from the library', icon: 'x', danger: true, separator: true }
		];
	}

	/** Rows drawn beyond each edge of the view. */
	const OVERSCAN = 4;

	type Entry = { kind: 'month'; month: string; at: number } | { kind: 'row'; row: number };

	let viewport: HTMLDivElement | undefined = $state();
	let rowProbe: HTMLDivElement | undefined = $state();
	let lineProbe: HTMLDivElement | undefined = $state();
	let monthProbe: HTMLDivElement | undefined = $state();
	let rowH = $state(68);
	let lineH = $state(100);
	let monthH = $state(40);
	let scrollTop = $state(0);
	let viewH = $state(600);

	/** Headings and rows in order. */
	const entries: Entry[] = $derived.by(() => {
		const out: Entry[] = [];
		let month: string | null = null;
		items.forEach((item, row) => {
			if (grouped && item.month !== month) {
				month = item.month;
				out.push({ kind: 'month', month, at: out.length });
			}
			out.push({ kind: 'row', row });
		});
		return out;
	});

	/** Where each entry starts, in pixels, with the total height at the end. */
	const offsets: Float64Array = $derived.by(() => {
		const out = new Float64Array(entries.length + 1);
		let y = 0;
		entries.forEach((e, i) => {
			out[i] = y;
			y += e.kind === 'month' ? monthH : items[e.row].line ? lineH : rowH;
		});
		out[entries.length] = y;
		return out;
	});

	/** Index of the entry at `y`. */
	function entryAt(y: number): number {
		let lo = 0;
		let hi = entries.length - 1;
		while (lo < hi) {
			const mid = (lo + hi + 1) >> 1;
			if (offsets[mid] <= y) lo = mid;
			else hi = mid - 1;
		}
		return Math.max(0, lo);
	}

	/** Entry index of each row. */
	const rowEntry: Int32Array = $derived.by(() => {
		const out = new Int32Array(items.length);
		entries.forEach((e, i) => {
			if (e.kind === 'row') out[e.row] = i;
		});
		return out;
	});

	const range = $derived.by(() => {
		if (entries.length === 0) return { start: 0, end: 0 };
		const start = Math.max(0, entryAt(scrollTop) - OVERSCAN);
		const end = Math.min(entries.length, entryAt(scrollTop + viewH) + OVERSCAN + 1);
		return { start, end };
	});

	/**
	 * How many rows can be drawn at once. Keys repeat every `pool` rows: as the
	 * list scrolls, a row coming into view takes the key of the one leaving, so
	 * its elements are reused, not made again. Drawn rows are consecutive and
	 * never more than `pool`, so keys stay unique. (Headings work the same way;
	 * there is never more than one heading per row, plus one.)
	 */
	const pool = $derived(Math.ceil(viewH / rowH) + 2 * OVERSCAN + 2);

	interface Shown {
		key: string;
		entry: Entry;
	}

	/** Month headings before each entry, to number the headings for their keys. */
	const monthIndex: Int32Array = $derived.by(() => {
		const out = new Int32Array(entries.length);
		let m = -1;
		entries.forEach((e, i) => {
			if (e.kind === 'month') m++;
			out[i] = m;
		});
		return out;
	});

	/** The entries to draw, with their keys. */
	const shown: Shown[] = $derived.by(() => {
		const out: Shown[] = [];
		for (let i = range.start; i < range.end; i++) {
			const e = entries[i];
			const key = e.kind === 'month' ? `m${monthIndex[i] % (pool + 1)}` : `r${e.row % pool}`;
			out.push({ key, entry: e });
		}
		return out;
	});

	/** The month of the first row drawn when its heading is above the view. */
	const monthAbove: string | null = $derived.by(() => {
		const first = entries[range.start];
		return grouped && first?.kind === 'row' ? items[first.row].month : null;
	});

	const total = $derived(offsets[entries.length] ?? 0);
	const top = $derived(offsets[range.start] ?? 0);

	let frame = 0;
	function onscroll() {
		if (frame) return;
		frame = requestAnimationFrame(() => {
			frame = 0;
			if (viewport) scrollTop = viewport.scrollTop;
		});
	}

	$effect(() => {
		const v = viewport;
		const r = rowProbe;
		const l = lineProbe;
		const m = monthProbe;
		if (!v || !r || !l || !m) return;
		const measure = () => {
			viewH = v.clientHeight || viewH;
			rowH = r.offsetHeight || rowH;
			lineH = l.offsetHeight || lineH;
			monthH = m.offsetHeight || monthH;
		};
		measure();
		// The heights follow the text size, so measure again when it changes.
		const observer = new ResizeObserver(measure);
		observer.observe(v);
		observer.observe(r);
		observer.observe(l);
		observer.observe(m);
		return () => observer.disconnect();
	});

	/** The row whose button has focus, kept while the list scrolls. */
	let focusedRow: number | null = null;

	/** The row an element belongs to. */
	function rowOf(el: EventTarget | null): number | null {
		const marker =
			el instanceof Element
				? el.closest('li')?.querySelector<HTMLElement>('[data-row]')
				: undefined;
		return marker ? Number(marker.dataset.row) : null;
	}

	function buttonFor(row: number): HTMLButtonElement | null {
		return (
			viewport
				?.querySelector<HTMLElement>(`[data-row="${row}"]`)
				?.closest('li')
				?.querySelector<HTMLButtonElement>('button') ?? null
		);
	}

	/** The sermon whose row the pointer or focus is on: its menu is made. */
	let engaged: string | null = $state(null);

	function engage(row: number | null) {
		const id = row === null ? null : (items[row]?.id ?? null);
		if (id !== null && id !== engaged) engaged = id;
	}

	function onfocusin(e: FocusEvent) {
		const row = rowOf(e.target);
		if (row !== null) focusedRow = row;
		engage(row);
	}

	function onpointerover(e: PointerEvent) {
		engage(rowOf(e.target));
	}

	function onfocusout(e: FocusEvent) {
		if (!(e.relatedTarget instanceof Node) || !viewport?.contains(e.relatedTarget)) {
			focusedRow = null;
		}
	}

	// Rows are reused as the list scrolls, so after each change put focus back
	// on the row that had it, or on the list itself while that row is away.
	$effect(() => {
		void shown;
		const v = viewport;
		if (focusedRow === null || !v || !v.contains(document.activeElement)) return;
		const button = buttonFor(focusedRow);
		if (button && button !== document.activeElement) button.focus({ preventScroll: true });
		else if (!button && document.activeElement !== v) v.focus({ preventScroll: true });
	});

	/** Scrolls so row `row` is in view, draws it and focuses its button. */
	async function focusRow(row: number) {
		if (!viewport || items.length === 0) return;
		const target = Math.max(0, Math.min(items.length - 1, row));
		const y = offsets[rowEntry[target]];
		const h = offsets[rowEntry[target] + 1] - y;
		if (y < viewport.scrollTop) viewport.scrollTop = y;
		else if (y + h > viewport.scrollTop + viewH) viewport.scrollTop = y + h - viewH;
		scrollTop = viewport.scrollTop;
		focusedRow = target;
		await tick();
		buttonFor(target)?.focus();
	}

	function onkeydown(e: KeyboardEvent) {
		const row = rowOf(e.target) ?? (e.target === viewport ? focusedRow : null);
		if (row === null) return;
		const page = Math.max(1, Math.floor(viewH / rowH) - 1);
		const to =
			e.key === 'ArrowDown'
				? row + 1
				: e.key === 'ArrowUp'
					? row - 1
					: e.key === 'PageDown'
						? row + page
						: e.key === 'PageUp'
							? row - page
							: e.key === 'Home' && e.ctrlKey
								? 0
								: e.key === 'End' && e.ctrlKey
									? items.length - 1
									: null;
		if (to === null) return;
		e.preventDefault();
		void focusRow(to);
	}
</script>

<div class="probes" aria-hidden="true">
	<div class="probe-row" bind:this={rowProbe}></div>
	<div class="probe-line" bind:this={lineProbe}></div>
	<div class="probe-month" bind:this={monthProbe}></div>
</div>
<!-- The rows inside are the keyboard path; this only adds arrow keys between them. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
	class="viewport"
	bind:this={viewport}
	{onscroll}
	{onkeydown}
	{onfocusin}
	{onfocusout}
	{onpointerover}
	role="group"
	aria-label={label}
	tabindex="-1"
	data-testid="library-viewport"
>
	{#if !grouped}
		<!-- With no month headings, the row titles still sit under a heading. -->
		<h2 class="offscreen">{label}</h2>
	{/if}
	<div class="track" style:height="{total + 2}px">
		<div class="window" style:transform="translateY({top}px)">
			<List {label}>
				{#if monthAbove}
					<!-- The heading of the first rows is above the view; screen readers still get it. -->
					<li class="offscreen"><h2>{monthAbove}</h2></li>
				{/if}
				{#each shown as s (s.key)}
					{#if s.entry.kind === 'month'}
						<li class="month"><h2>{s.entry.month}</h2></li>
					{:else}
						{@const row = s.entry.row}
						{@const item = items[row]}
						{@const line = item.line}
						{@const chosen = selected.has(item.id)}
						{#snippet lineDetail()}
							{#if line}
								<p class="line">
									<span class="sr-only">{describeLine(line)}</span>
									<span aria-hidden="true">
										<span class="at num">{line.time}</span>
										{#each line.parts as part, i (i)}{#if part.marked}<mark>
													{part.text}
												</mark>{:else}{part.text}{/if}{/each}
									</span>
								</p>
							{/if}
						{/snippet}
						{#snippet tick()}
							<label class="tick" class:on={chosen}>
								<input
									type="checkbox"
									checked={chosen}
									onchange={(e) => ontoggle?.(item, e.currentTarget.checked)}
								/>
								<span class="sr-only">Choose {item.title}</span>
							</label>
						{/snippet}
						<ListRow
							title={item.title}
							meta={item.details}
							onopen={() => onopen?.(item)}
							detail={line ? lineDetail : undefined}
							select={selecting ? tick : undefined}
						>
							{#snippet status()}
								<span hidden data-row={row}></span>
								<Pill tone={item.tone}>{item.status}</Pill>
							{/snippet}
							{#snippet actions()}
								<RowMenu
									id={item.id}
									live={engaged === item.id}
									label="More actions for {item.title}"
									items={() => menuFor(item)}
									onselect={(id) => onaction?.(item, id as RowAction)}
								/>
							{/snippet}
						</ListRow>
					{/if}
				{/each}
			</List>
		</div>
	</div>
</div>

<style>
	.viewport {
		flex: 1;
		min-height: 0;
		overflow: auto;
		overscroll-behavior: contain;
		padding-inline: var(--shell-gutter);
		padding-block: var(--space-3) var(--space-8);
		contain: strict;
	}
	.viewport:focus-visible {
		outline-offset: calc(-1 * var(--ring-width));
	}
	.track {
		position: relative;
		max-width: var(--shell-page-max);
		margin-inline: auto;
	}
	.window {
		position: absolute;
		inset: 0 0 auto 0;
		will-change: transform;
	}
	.month,
	.probe-month {
		box-sizing: border-box;
		height: var(--shell-month-h);
	}
	.month {
		display: flex;
		align-items: flex-end;
		padding: 0 var(--space-4) var(--space-2);
		list-style: none;
		background: var(--surface-2);
		border-top: 1px solid var(--border);
	}
	.month:first-child {
		border-top: 0;
	}
	h2 {
		margin: 0;
		font: 600 var(--fs-sm) / 1.2 var(--font-ui);
		letter-spacing: 0.05em;
		text-transform: uppercase;
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.offscreen {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
		list-style: none;
	}
	.probe-row {
		height: var(--shell-row-h);
	}
	.probe-line {
		height: var(--shell-row-line-h);
	}
	.probes {
		position: absolute;
		visibility: hidden;
		pointer-events: none;
		inset: 0 auto auto 0;
		width: 1px;
	}
	/* Fixed row heights let the list place rows without measuring them, and
	   a row's new words never make the browser lay out the rest of the list. */
	.window :global(li.row),
	.month {
		contain: layout style;
	}
	.window :global(li.row) {
		box-sizing: border-box;
		height: var(--shell-row-h);
		min-height: 0;
	}
	.window :global(li.row:has(.line)) {
		height: var(--shell-row-line-h);
	}
	/* An open menu sits above the rows after it. */
	.window :global(li.row:has([role='menu'])) {
		z-index: 2;
	}
	.line {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.at {
		font-weight: 600;
		color: var(--text);
		margin-right: var(--space-1);
	}
	mark {
		background: var(--accent-soft);
		color: var(--accent-ink);
		font-weight: 600;
		border-radius: var(--r-s);
		padding: 0 0.1em;
	}
	.tick {
		display: grid;
		place-items: center;
		width: var(--target-min);
		height: var(--target-min);
		cursor: pointer;
	}
	.tick input {
		width: 1.1rem;
		height: 1.1rem;
		margin: 0;
		accent-color: var(--accent);
		cursor: pointer;
	}
	@media (forced-colors: active) {
		mark {
			background: Mark;
			color: MarkText;
		}
	}
</style>
