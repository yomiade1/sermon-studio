<!--
  Text field with a visible label. `hint` and `error` are joined to the input
  through aria-describedby; an error also sets aria-invalid and shows an icon,
  so it is never shown by colour alone. Set `hideLabel` only where the purpose
  is plain from what is around it (a search box with a search icon).
-->
<script lang="ts">
	import type { HTMLInputAttributes } from 'svelte/elements';
	import Icon from './Icon.svelte';
	import type { IconName } from './icons';

	interface Props extends Omit<HTMLInputAttributes, 'value' | 'size'> {
		label: string;
		value?: string;
		hint?: string;
		error?: string;
		icon?: IconName;
		hideLabel?: boolean;
		size?: 'md' | 'sm';
		element?: HTMLInputElement;
	}

	let {
		label,
		value = $bindable(''),
		hint,
		error,
		icon,
		hideLabel = false,
		size = 'md',
		type = 'text',
		id: givenId,
		element = $bindable(),
		class: className,
		...rest
	}: Props = $props();

	const uid = $props.id();
	const id = $derived(givenId ?? `${uid}-input`);
	const describedBy = $derived(
		[hint ? `${id}-hint` : '', error ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined
	);
</script>

<div class={['field', size, className]}>
	<label for={id} class:sr-only={hideLabel}>{label}</label>
	{#if hint}<p class="hint" id="{id}-hint">{hint}</p>{/if}
	<div class="box" class:invalid={!!error}>
		{#if icon}<Icon name={icon} size="sm" />{/if}
		<input
			bind:this={element}
			bind:value
			{id}
			{type}
			aria-describedby={describedBy}
			aria-invalid={error ? 'true' : undefined}
			{...rest}
		/>
	</div>
	{#if error}
		<p class="error" id="{id}-error"><Icon name="warn" size="sm" />{error}</p>
	{/if}
</div>

<style>
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 0;
	}
	label {
		font-weight: 600;
	}
	.hint {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-md);
	}
	.box {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--target-main);
		padding: 0 var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
		background: var(--surface);
		color: var(--muted);
	}
	.sm .box {
		min-height: var(--target-min);
		border-radius: var(--r-s);
		padding: 0 var(--space-2);
	}
	.box:focus-within {
		outline: var(--ring-width) solid var(--focus);
		outline-offset: var(--ring-offset);
	}
	.box.invalid {
		border-color: var(--danger);
		border-width: 2px;
	}
	.box:has(input:disabled) {
		background: var(--sunken);
		border-style: dashed;
		cursor: not-allowed;
	}
	input {
		flex: 1;
		min-width: 0;
		border: 0;
		padding: 0;
		background: transparent;
		color: var(--text);
		outline: 0;
		min-height: calc(var(--target-min) - 2px);
	}
	input::placeholder {
		color: var(--subtle);
	}
	.error {
		margin: 0;
		display: flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--danger);
		font-size: var(--fs-md);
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
		.box:focus-within {
			outline-color: Highlight;
		}
	}
</style>
