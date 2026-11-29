<!--
  Switch (ARIA Authoring Practices "switch" pattern) for a setting that takes
  effect at once. A button with role="switch": Space and Enter flip it.
  The label is the button's name; the description is read after it.
-->
<script lang="ts">
	interface Props {
		label: string;
		checked?: boolean;
		description?: string;
		disabled?: boolean;
		onchange?: (checked: boolean) => void;
	}

	let {
		label,
		checked = $bindable(false),
		description,
		disabled = false,
		onchange
	}: Props = $props();

	const id = $props.id();

	function toggle() {
		if (disabled) return;
		checked = !checked;
		onchange?.(checked);
	}
</script>

<div class="switch">
	<div class="words">
		<span class="label" id="{id}-label">{label}</span>
		{#if description}<span class="desc" id="{id}-desc">{description}</span>{/if}
	</div>
	<button
		type="button"
		role="switch"
		aria-checked={checked}
		aria-labelledby="{id}-label"
		aria-describedby={description ? `${id}-desc` : undefined}
		{disabled}
		onclick={toggle}
	>
		<span class="knob"></span>
	</button>
</div>

<style>
	.switch {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--target-min);
	}
	.words {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	.label {
		font-weight: 600;
	}
	.desc {
		color: var(--muted);
		font-size: var(--fs-md);
	}
	button {
		position: relative;
		flex: none;
		/* The visible track is 42 by 24; padding makes the target 48 by 32. */
		width: 3rem;
		height: var(--target-min);
		padding: 0;
		border: 0;
		background: transparent;
		cursor: pointer;
		border-radius: var(--r-pill);
	}
	button::before {
		content: '';
		position: absolute;
		inset: 0.25rem 0.1875rem;
		border-radius: var(--r-pill);
		background: var(--border-strong);
		border: 1px solid var(--border-strong);
		transition: background-color var(--dur-fast);
	}
	.knob {
		position: absolute;
		top: calc(0.25rem + 3px);
		left: calc(0.1875rem + 3px);
		width: calc(1.5rem - 6px);
		height: calc(1.5rem - 6px);
		border-radius: 50%;
		background: var(--surface);
		transition: transform var(--dur-fast);
	}
	button[aria-checked='true']::before {
		background: var(--accent);
		border-color: var(--accent);
	}
	button[aria-checked='true'] .knob {
		transform: translateX(1.125rem);
	}
	button:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}
	button:focus-visible {
		outline-offset: 0;
	}
	@media (forced-colors: active) {
		button::before,
		.knob {
			forced-color-adjust: none;
		}
		button::before {
			background: Canvas;
			border-color: CanvasText;
		}
		.knob {
			background: CanvasText;
		}
		button[aria-checked='true']::before {
			background: Highlight;
			border-color: Highlight;
		}
		button[aria-checked='true'] .knob {
			background: HighlightText;
		}
		button:disabled::before {
			border-color: GrayText;
		}
		button:disabled .knob {
			background: GrayText;
		}
	}
</style>
