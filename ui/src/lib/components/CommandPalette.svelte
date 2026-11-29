<!--
  Command palette (Ctrl+K in the shell). A modal dialog holding a combobox with
  a list of results (ARIA Authoring Practices "combobox" with a listbox popup).
  Focus stays in the search box; Up and Down move through the results, which
  the screen reader follows through aria-activedescendant; Enter runs the one
  chosen; Escape closes and focus goes back where it was.
-->
<script lang="ts">
	import Icon from './Icon.svelte';
	import { rememberFocus, restoreFocus, trapTab } from './focus';
	import type { Command } from './types';

	interface Props {
		open?: boolean;
		commands: readonly Command[];
		onrun: (id: string) => void;
		label?: string;
		placeholder?: string;
	}

	let {
		open = $bindable(false),
		commands,
		onrun,
		label = 'Search sermons and commands',
		placeholder = 'Search sermons and commands'
	}: Props = $props();

	const id = $props.id();
	let dialog: HTMLDialogElement | undefined = $state();
	let input: HTMLInputElement | undefined = $state();
	let query = $state('');
	let active = $state(0);
	let returnTo: HTMLElement | null = null;
	let shown = false;

	const results = $derived.by(() => {
		const words = query.toLowerCase().split(/\s+/).filter(Boolean);
		if (words.length === 0) return commands;
		return commands.filter((c) => {
			const hay = [c.label, ...(c.keywords ?? [])].join(' ').toLowerCase();
			return words.every((w) => hay.includes(w));
		});
	});

	const activeId = $derived(results[active] ? `${id}-opt-${results[active].id}` : undefined);

	$effect(() => {
		// Keep the chosen row in range as the list changes.
		if (active >= results.length) active = Math.max(0, results.length - 1);
	});

	$effect(() => {
		const d = dialog;
		if (!d) return;
		if (open && !shown) {
			shown = true;
			returnTo = rememberFocus();
			query = '';
			active = 0;
			if (typeof d.showModal === 'function') {
				if (!d.open) d.showModal();
			} else d.setAttribute('open', '');
			input?.focus();
		} else if (!open && shown) {
			shown = false;
			if (typeof d.close === 'function') {
				if (d.open) d.close();
			} else d.removeAttribute('open');
			restoreFocus(returnTo);
			returnTo = null;
		}
	});

	function run(i: number) {
		const c = results[i];
		if (!c) return;
		open = false;
		onrun(c.id);
	}

	function move(to: number) {
		if (results.length === 0) return;
		active = (to + results.length) % results.length;
		document
			.getElementById(`${id}-opt-${results[active].id}`)
			?.scrollIntoView({ block: 'nearest' });
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			move(active + 1);
		} else if (e.key === 'ArrowUp') {
			e.preventDefault();
			move(active - 1);
		} else if (e.key === 'Enter') {
			e.preventDefault();
			run(active);
		} else if (e.key === 'Escape') {
			e.preventDefault();
			if (query) query = '';
			else open = false;
		} else if (dialog) {
			trapTab(e, dialog);
		}
	}
</script>

<dialog
	bind:this={dialog}
	class="palette"
	aria-label={label}
	oncancel={(e) => {
		e.preventDefault();
		if (query) query = '';
		else open = false;
	}}
	onclose={() => (open = false)}
>
	{#if open}
		<div class="search">
			<Icon name="search" />
			<input
				bind:this={input}
				bind:value={query}
				type="text"
				role="combobox"
				aria-label={label}
				aria-expanded="true"
				aria-controls="{id}-list"
				aria-autocomplete="list"
				aria-activedescendant={activeId}
				autocomplete="off"
				spellcheck="false"
				{placeholder}
				{onkeydown}
				oninput={() => (active = 0)}
			/>
		</div>
		<ul id="{id}-list" role="listbox" aria-label="Results">
			{#each results as c, i (c.id)}
				<!-- The keyboard path is the search box (aria-activedescendant); a click is for the pointer. -->
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<li
					id="{id}-opt-{c.id}"
					role="option"
					aria-selected={i === active}
					onclick={() => run(i)}
					onpointermove={() => (active = i)}
				>
					{#if c.icon}<Icon name={c.icon} size="sm" />{/if}
					<span>{c.label}</span>
					{#if c.hint}<small>{c.hint}</small>{/if}
				</li>
			{/each}
		</ul>
		<p class="status" class:none={results.length === 0} role="status">
			{#if results.length === 0}Nothing matches “{query}”. Try fewer words.{:else}<span
					class="sr-only"
				>
					{results.length}
					{results.length === 1 ? 'result' : 'results'}
				</span>{/if}
		</p>
	{/if}
</dialog>

<style>
	dialog {
		border: 0;
		padding: 0;
		border-radius: var(--r-l);
		background: var(--surface);
		color: var(--text);
		box-shadow: var(--shadow-2);
		width: min(36rem, calc(100vw - 2rem));
		margin-top: 12vh;
	}
	dialog::backdrop {
		background: var(--scrim);
	}
	.search {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: 0 var(--space-4);
		border-bottom: 1px solid var(--border);
		color: var(--muted);
	}
	.search:focus-within {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: calc(-1 * var(--ring-width));
		border-radius: var(--r-l) var(--r-l) 0 0;
	}
	input {
		flex: 1;
		min-width: 0;
		height: 3.1rem;
		border: 0;
		padding: 0;
		background: transparent;
		color: var(--text);
		outline: 0;
		font-size: var(--fs-lg);
	}
	input::placeholder {
		color: var(--subtle);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: var(--space-1);
		max-height: 20rem;
		overflow: auto;
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--target-min);
		padding: var(--space-2) var(--space-3);
		border-radius: var(--r-s);
		cursor: pointer;
	}
	li[aria-selected='true'] {
		background: var(--accent-soft);
		color: var(--accent-ink);
		box-shadow: inset 3px 0 0 var(--accent);
	}
	small {
		margin-left: auto;
		color: var(--subtle);
		font-size: var(--fs-sm);
	}
	li[aria-selected='true'] small {
		color: var(--accent-ink);
	}
	.status {
		margin: 0;
		padding: 0 var(--space-4);
		color: var(--muted);
	}
	.status.none {
		padding-bottom: var(--space-3);
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	@media (forced-colors: active) {
		dialog {
			border: 1px solid CanvasText;
		}
		li[aria-selected='true'] {
			forced-color-adjust: none;
			background: Highlight;
			color: HighlightText;
			box-shadow: none;
		}
		li[aria-selected='true'] small {
			color: HighlightText;
		}
	}
</style>
