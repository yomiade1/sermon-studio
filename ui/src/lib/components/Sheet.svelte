<!--
  Sheet: a modal dialog for a short task that stands on its own (import,
  details, settings). ARIA Authoring Practices "dialog (modal)" pattern:
  focus moves in when it opens, Tab and Shift+Tab stay inside, Escape closes it,
  and focus goes back to whatever opened it.
  Uses the native <dialog> and showModal() so the rest of the page is inert.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import IconButton from './IconButton.svelte';
	import { rememberFocus, restoreFocus, tabbable, trapTab } from './focus';

	interface Props {
		open?: boolean;
		title: string;
		description?: string;
		/** Called after the sheet closes, however it was closed. */
		onclose?: () => void;
		/** Buttons along the bottom. Put the main action last. */
		footer?: Snippet;
		children: Snippet;
	}

	let { open = $bindable(false), title, description, onclose, footer, children }: Props = $props();

	const id = $props.id();
	let dialog: HTMLDialogElement | undefined = $state();
	let body: HTMLDivElement | undefined = $state();
	let returnTo: HTMLElement | null = null;
	let shown = false;

	$effect(() => {
		const d = dialog;
		if (!d) return;
		if (open && !shown) {
			shown = true;
			returnTo = rememberFocus();
			if (typeof d.showModal === 'function') {
				if (!d.open) d.showModal();
			} else {
				d.setAttribute('open', '');
			}
			// Focus the first control in the body, else the first in the sheet.
			const target = (body && tabbable(body)[0]) ?? tabbable(d)[0];
			target?.focus();
		} else if (!open && shown) {
			shown = false;
			if (typeof d.close === 'function') {
				if (d.open) d.close();
			} else {
				d.removeAttribute('open');
			}
			restoreFocus(returnTo);
			returnTo = null;
			onclose?.();
		}
	});

	function close() {
		open = false;
	}

	function onkeydown(e: KeyboardEvent) {
		if (!dialog) return;
		if (e.key === 'Escape' && !e.defaultPrevented) {
			e.preventDefault();
			close();
			return;
		}
		trapTab(e, dialog);
	}

	function oncancel(e: Event) {
		// The browser's own Escape handling: keep our state in charge.
		e.preventDefault();
		close();
	}
</script>

<dialog
	bind:this={dialog}
	aria-labelledby="{id}-title"
	aria-describedby={description ? `${id}-desc` : undefined}
	{onkeydown}
	{oncancel}
	onclose={() => (open = false)}
>
	{#if open}
		<div class="sheet">
			<header>
				<h2 id="{id}-title">{title}</h2>
				<IconButton label="Close" icon="x" onclick={close} tooltip={false} />
			</header>
			<div class="body" bind:this={body}>
				{#if description}<p class="desc" id="{id}-desc">{description}</p>{/if}
				{@render children()}
			</div>
			{#if footer}<footer>{@render footer()}</footer>{/if}
		</div>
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
		width: min(34rem, calc(100vw - 2rem));
		max-height: calc(100% - 2rem);
	}
	dialog::backdrop {
		background: var(--scrim);
	}
	.sheet {
		display: flex;
		flex-direction: column;
		max-height: calc(100vh - 2rem);
	}
	header {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-4) var(--space-4) var(--space-2) var(--space-5);
	}
	h2 {
		margin: 0 auto 0 0;
		font-size: var(--fs-xl);
		font-weight: 600;
	}
	.body {
		padding: var(--space-1) var(--space-5) var(--space-4);
		overflow: auto;
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.desc {
		margin: 0;
		color: var(--muted);
	}
	footer {
		display: flex;
		justify-content: flex-end;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-5);
		border-top: 1px solid var(--border);
	}
	@media (forced-colors: active) {
		dialog {
			border: 1px solid CanvasText;
		}
	}
</style>
