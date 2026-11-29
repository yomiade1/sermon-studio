<!--
  Tooltip (ARIA Authoring Practices "tooltip" pattern).
  Shows on hover after a short wait and at once on keyboard focus. Escape hides it
  without moving focus. The pointer can move onto the tooltip without it closing.

  The trigger is rendered by the `children` snippet, which receives the id to put
  in `aria-describedby`. With `labelOnly`, the text repeats the trigger's own name
  (as for an icon button), so it is not announced twice.

  Usage:
    <Tooltip text="Opens in a side panel">
      {#snippet children(describedby)}
        <button aria-describedby={describedby}>Speakers</button>
      {/snippet}
    </Tooltip>
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		text: string;
		labelOnly?: boolean;
		placement?: 'top' | 'bottom';
		/** Wait before showing on hover, in milliseconds. */
		delay?: number;
		children: Snippet<[string | undefined]>;
	}

	let { text, labelOnly = false, placement = 'top', delay = 400, children }: Props = $props();

	const id = $props.id();
	let open = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	function clear() {
		if (timer !== undefined) clearTimeout(timer);
		timer = undefined;
	}
	function show(now: boolean) {
		clear();
		if (now) open = true;
		else timer = setTimeout(() => (open = true), delay);
	}
	function hide() {
		clear();
		open = false;
	}
	function onKey(e: KeyboardEvent) {
		if (open && e.key === 'Escape') hide();
	}
	function onFocusIn(e: FocusEvent) {
		const t = e.target;
		// Only keyboard focus shows it straight away; a click already shows it on hover.
		if (t instanceof HTMLElement && t.matches(':focus-visible')) show(true);
		else show(false);
	}

	$effect(() => clear);
</script>

<svelte:window onkeydown={onKey} />

<span
	class="wrap"
	role="presentation"
	onpointerenter={() => show(false)}
	onpointerleave={hide}
	onfocusin={onFocusIn}
	onfocusout={hide}
>
	{@render children(labelOnly ? undefined : `${id}-tip`)}
	<span
		id="{id}-tip"
		role={labelOnly ? undefined : 'tooltip'}
		aria-hidden={labelOnly ? 'true' : undefined}
		class={['tip', placement]}
		class:open
		data-open={open}
	>
		{text}
	</span>
</span>

<style>
	.wrap {
		position: relative;
		display: inline-flex;
	}
	.tip {
		display: none;
		position: absolute;
		left: 50%;
		transform: translateX(-50%);
		z-index: 50;
		width: max-content;
		max-width: 18rem;
		padding: var(--space-1) var(--space-2);
		border-radius: var(--r-s);
		background: var(--inverse);
		color: var(--on-inverse);
		font-size: var(--fs-sm);
		font-weight: 500;
		line-height: 1.35;
		white-space: normal;
		pointer-events: auto;
	}
	.top {
		bottom: calc(100% + var(--space-1));
	}
	.bottom {
		top: calc(100% + var(--space-1));
	}
	.open {
		display: block;
	}
	@media (forced-colors: active) {
		.tip {
			forced-color-adjust: none;
			background: Canvas;
			color: CanvasText;
			border: 1px solid CanvasText;
		}
	}
</style>
