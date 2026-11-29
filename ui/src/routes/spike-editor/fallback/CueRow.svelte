<!--
  One cue in the fallback editor: a time button and a plain textarea. The word marks are
  drawn on a backdrop behind the transparent textarea, in the same font and wrap, because a
  textarea cannot style parts of its text.
-->
<script lang="ts">
	import type { Attachment } from 'svelte/attachments';
	import { UNSURE_BELOW, formatTime, spokenTime, type Cue } from '../transcript.js';

	interface Props {
		index: number;
		total: number;
		cue: Cue;
		text: string;
		/** Index of the spoken word in the original cue, or -1. */
		nowWord: number;
		top: number;
		helpId: string;
		measure: Attachment<HTMLElement>;
		onedit: (index: number, text: string) => void;
		onkey: (index: number, e: KeyboardEvent, el: HTMLTextAreaElement) => void;
		onplay: (seconds: number) => void;
		onfocusrow: (index: number) => void;
	}

	let {
		index,
		total,
		cue,
		text,
		nowWord,
		top,
		helpId,
		measure,
		onedit,
		onkey,
		onplay,
		onfocusrow
	}: Props = $props();

	/**
	 * Line the current words up with the recognised ones: matching words at the start and at
	 * the end keep their timing; words in a changed middle lose it.
	 */
	const segments = $derived.by(() => {
		const tokens = [...text.matchAll(/\S+/g)].map((m) => ({
			from: m.index,
			to: m.index + m[0].length,
			word: m[0]
		}));
		const original = cue.words.map((w) => cue.text.slice(w.from, w.to));
		const source: number[] = tokens.map(() => -1);
		let a = 0;
		while (a < tokens.length && a < original.length && tokens[a].word === original[a]) {
			source[a] = a;
			a++;
		}
		let b = 0;
		while (
			b < tokens.length - a &&
			b < original.length - a &&
			tokens[tokens.length - 1 - b].word === original[original.length - 1 - b]
		) {
			source[tokens.length - 1 - b] = original.length - 1 - b;
			b++;
		}
		const out: { text: string; cls: string }[] = [];
		let pos = 0;
		tokens.forEach((t, k) => {
			if (t.from > pos) out.push({ text: text.slice(pos, t.from), cls: '' });
			const src = source[k];
			const w = src >= 0 ? cue.words[src] : undefined;
			const cls = [
				w && w.probability < UNSURE_BELOW ? 'unsure' : '',
				src >= 0 && src === nowWord ? 'now' : ''
			]
				.join(' ')
				.trim();
			out.push({ text: t.word, cls });
			pos = t.to;
		});
		if (pos < text.length) out.push({ text: text.slice(pos), cls: '' });
		return out;
	});
</script>

<div
	class="row"
	class:now-row={nowWord >= 0}
	role="listitem"
	aria-posinset={index + 1}
	aria-setsize={total}
	style:top="{top}px"
	data-index={index}
	{@attach measure}
>
	<button type="button" class="time num" tabindex="-1" onclick={() => onplay(cue.start)}>
		<span class="sr-only">Play from </span>{formatTime(cue.start)}
	</button>
	<div class="stack">
		<div class="backdrop" aria-hidden="true">
			{#each segments as s, k (k)}<span class={s.cls}>{s.text}</span>{/each}&#8203;
		</div>
		<textarea
			data-cue={index}
			rows="1"
			spellcheck="true"
			lang="en"
			aria-label="Line {index + 1}, at {spokenTime(cue.start)}"
			aria-describedby={helpId}
			value={text}
			oninput={(e) => onedit(index, e.currentTarget.value)}
			onkeydown={(e) => onkey(index, e, e.currentTarget)}
			onfocus={() => onfocusrow(index)}></textarea>
	</div>
</div>

<style>
	.row {
		position: absolute;
		left: 0;
		right: 0;
		display: grid;
		grid-template-columns: 4.2rem minmax(0, 44rem);
		gap: var(--space-2);
		padding: 0.15rem 0;
	}
	.time {
		border: 0;
		background: transparent;
		color: var(--subtle);
		font-size: var(--fs-sm);
		padding: 0.45rem var(--space-2) 0 0;
		text-align: right;
		align-self: start;
		cursor: pointer;
		border-radius: var(--r-s);
	}
	.time:hover {
		color: var(--accent-ink);
		text-decoration: underline;
	}
	.now-row .time {
		color: var(--text);
		font-weight: 600;
	}
	.stack {
		display: grid;
	}
	.backdrop,
	textarea {
		grid-area: 1 / 1;
		font: 400 1.16rem / 1.75 var(--font-read);
		padding: 0 var(--space-2);
		margin: 0;
		border: 1px solid transparent;
		border-radius: var(--r-s);
		white-space: pre-wrap;
		overflow-wrap: break-word;
		word-break: normal;
		letter-spacing: normal;
	}
	.backdrop {
		color: transparent;
		pointer-events: none;
		forced-color-adjust: none;
	}
	textarea {
		field-sizing: content;
		resize: none;
		overflow: hidden;
		width: 100%;
		background: transparent;
		color: var(--text);
		caret-color: var(--text);
		forced-color-adjust: none;
	}
	textarea:focus {
		outline: none;
		border-color: var(--border-strong);
	}
	textarea:focus-visible {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: 0;
	}
	.unsure {
		text-decoration: underline dotted var(--warn);
		text-decoration-thickness: 2px;
		text-underline-offset: 4px;
	}
	.now {
		background: var(--now-soft);
		box-shadow: 0 0 0 2px var(--now-soft);
		border-radius: 3px;
	}
</style>
