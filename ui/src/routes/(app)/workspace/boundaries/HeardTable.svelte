<!--
  What we heard in the service (1.1.1 `_render_heard`): one row per run of
  the same kind of activity, best guesses, with a way to listen. Preaching
  that overlaps the section is marked "Suggested sermon" in words.
-->
<script lang="ts">
	import Button from '#lib/components/Button.svelte';
	import type { Part } from '#lib/bindings.js';
	import { clock, KIND_NAMES, spoken } from '#lib/waveform/index.js';
	import { lengthWords } from './time';

	interface Props {
		parts: readonly Part[];
		startMs: number;
		endMs: number;
		/** Play from `ms`. */
		onlisten: (ms: number) => void;
	}

	let { parts, startMs, endMs, onlisten }: Props = $props();

	const TOKENS: Record<Part['kind'], string> = {
		music: '--s-music',
		scripture: '--s-scripture',
		prayer: '--s-prayer',
		preaching: '--s-preach',
		other: '--s-other'
	};
	const suggested = (p: Part) => p.kind === 'preaching' && p.startMs < endMs && p.endMs > startMs;
</script>

{#if parts.length}
	<div class="scroll">
		<table>
			<caption class="sr-only">What we heard in the service, best guesses</caption>
			<thead>
				<tr>
					<th scope="col">Part</th>
					<th scope="col">From</th>
					<th scope="col">To</th>
					<th scope="col">Length</th>
					<th scope="col"><span class="sr-only">Listen</span></th>
				</tr>
			</thead>
			<tbody>
				{#each parts as part (part.startMs)}
					<tr class:in={part.startMs < endMs && part.endMs > startMs}>
						<th scope="row">
							<i style:background={`var(${TOKENS[part.kind]})`} aria-hidden="true"></i>
							{KIND_NAMES[part.kind]}
							{#if suggested(part)}<span class="tag">Suggested sermon</span>{/if}
						</th>
						<td class="num">{clock(part.startMs)}</td>
						<td class="num">{clock(part.endMs)}</td>
						<td>{lengthWords(part.endMs - part.startMs)}</td>
						<td>
							<Button
								size="sm"
								variant="quiet"
								icon="play"
								aria-label="Listen from {spoken(part.startMs)}: {KIND_NAMES[part.kind]}"
								onclick={() => onlisten(part.startMs)}
							>
								Listen
							</Button>
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{:else}
	<p class="empty">Nothing was heard in the service yet. Use the waveform to find the sermon.</p>
{/if}

<style>
	.scroll {
		overflow-x: auto;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-size: var(--fs-md);
	}
	thead th {
		font: 600 var(--fs-xs) var(--font-ui);
		letter-spacing: 0.05em;
		text-transform: uppercase;
		color: var(--muted);
		text-align: left;
		padding: var(--space-1) var(--space-2);
	}
	tbody th,
	td {
		padding: var(--space-1) var(--space-2);
		border-top: 1px solid var(--border);
		text-align: left;
		font-weight: 400;
		white-space: nowrap;
	}
	tr.in th,
	tr.in td {
		background: var(--accent-soft);
	}
	i {
		display: inline-block;
		width: 0.7rem;
		height: 0.7rem;
		margin-right: var(--space-1);
		border-radius: 3px;
		vertical-align: -1px;
	}
	.tag {
		margin-left: var(--space-2);
		padding: 0 var(--space-2);
		border: 1px solid var(--accent-ink);
		border-radius: var(--r-pill);
		color: var(--accent-ink);
		font-size: var(--fs-xs);
	}
	.empty {
		margin: 0;
		color: var(--muted);
	}
	@media (forced-colors: active) {
		i {
			forced-color-adjust: none;
			border: 1px solid CanvasText;
		}
	}
</style>
