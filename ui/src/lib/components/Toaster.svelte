<!--
  Shows the toast queue. Put one in the app shell.
  A hidden polite live region reads each message once. The toasts themselves
  are in a "Messages" region so keyboard users can reach Undo with Tab (or F6
  once the shell cycles regions). Escape closes the toast that has focus.
  Focus goes back where it came from when a focused toast closes.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import IconButton from './IconButton.svelte';
	import { toasts } from './toasts.svelte';

	let region: HTMLElement | undefined = $state();
	let returnTo: HTMLElement | null = null;

	function onfocusin(e: FocusEvent) {
		const from = e.relatedTarget;
		if (from instanceof HTMLElement && region && !region.contains(from)) returnTo = from;
		toasts.pause();
	}

	function onfocusout(e: FocusEvent) {
		const to = e.relatedTarget;
		if (!(to instanceof Node) || !region?.contains(to)) toasts.resume();
	}

	async function close(id: number, run: boolean) {
		const hadFocus = !!region && region.contains(document.activeElement);
		if (run) toasts.act(id);
		else toasts.dismiss(id);
		if (!hadFocus) return;
		await tick();
		const next = region?.querySelector<HTMLElement>('button');
		if (next) next.focus();
		else {
			returnTo?.focus();
			returnTo = null;
			toasts.resume();
		}
	}

	function onkeydown(e: KeyboardEvent, id: number) {
		if (e.key === 'Escape') {
			e.preventDefault();
			void close(id, false);
		}
	}
</script>

<div class="sr-only" aria-live="polite" aria-atomic="true">{toasts.announcement}</div>

<section
	class="toasts"
	aria-label="Messages"
	bind:this={region}
	{onfocusin}
	{onfocusout}
	onpointerenter={() => toasts.pause()}
	onpointerleave={() => {
		if (!region?.contains(document.activeElement)) toasts.resume();
	}}
>
	{#each toasts.items as t (t.id)}
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="toast" onkeydown={(e) => onkeydown(e, t.id)}>
			<p>{t.message}</p>
			{#if t.action}
				<button type="button" class="act" onclick={() => close(t.id, true)}>
					{t.action.label}
				</button>
			{/if}
			<IconButton
				label="Close message"
				icon="x"
				size="sm"
				tooltip={false}
				class="x"
				onclick={() => close(t.id, false)}
			/>
		</div>
	{/each}
</section>

<style>
	.toasts {
		position: fixed;
		left: 50%;
		transform: translateX(-50%);
		bottom: calc(4.6rem + env(safe-area-inset-bottom, 0px));
		z-index: 40;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		align-items: center;
		width: max-content;
		max-width: calc(100vw - 2rem);
	}
	.toast {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-1) var(--space-1) var(--space-1) var(--space-4);
		border-radius: var(--r-m);
		background: var(--inverse);
		color: var(--on-inverse);
		box-shadow: var(--shadow-2);
		max-width: 100%;
	}
	p {
		margin: 0;
		padding: var(--space-2) 0;
	}
	.act {
		min-height: var(--target-min);
		border: 0;
		background: transparent;
		color: inherit;
		font-weight: 700;
		text-decoration: underline;
		text-underline-offset: 3px;
		padding: 0 var(--space-2);
		border-radius: var(--r-s);
		cursor: pointer;
	}
	.toast :global(:focus-visible) {
		outline-color: var(--focus-inverse);
	}
	.toast :global(.x) {
		color: inherit;
	}
	.toast :global(.x:hover) {
		background: transparent;
		text-decoration: underline;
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
		.toast {
			forced-color-adjust: none;
			background: Canvas;
			color: CanvasText;
			border: 1px solid CanvasText;
		}
		.toast :global(:focus-visible) {
			outline-color: Highlight;
		}
	}
</style>
