<!--
  Select. A styled native <select>, so Windows, Narrator and the keyboard all
  behave as people expect (arrows, type to find, Alt+Down to open).
-->
<script lang="ts">
	import type { HTMLSelectAttributes } from 'svelte/elements';
	import Icon from './Icon.svelte';
	import type { SelectOption } from './types';

	interface Props extends Omit<HTMLSelectAttributes, 'value' | 'size'> {
		label: string;
		options: readonly SelectOption[];
		value?: string;
		hint?: string;
		error?: string;
		hideLabel?: boolean;
		size?: 'md' | 'sm';
	}

	let {
		label,
		options,
		value = $bindable(),
		hint,
		error,
		hideLabel = false,
		size = 'md',
		id: givenId,
		class: className,
		...rest
	}: Props = $props();

	const uid = $props.id();
	const id = $derived(givenId ?? `${uid}-select`);
	const describedBy = $derived(
		[hint ? `${id}-hint` : '', error ? `${id}-error` : ''].filter(Boolean).join(' ') || undefined
	);
</script>

<div class={['field', size, className]}>
	<label for={id} class:sr-only={hideLabel}>{label}</label>
	{#if hint}<p class="hint" id="{id}-hint">{hint}</p>{/if}
	<div class="box">
		<select
			bind:value
			{id}
			class:invalid={!!error}
			aria-describedby={describedBy}
			aria-invalid={error ? 'true' : undefined}
			{...rest}
		>
			{#each options as o (o.value)}
				<option value={o.value} disabled={o.disabled}>{o.label}</option>
			{/each}
		</select>
		<span class="chev"><Icon name="down" size="sm" /></span>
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
		position: relative;
		display: flex;
	}
	select {
		appearance: none;
		width: 100%;
		min-height: var(--target-main);
		padding: 0 calc(var(--space-3) + var(--icon-sm) + var(--space-2)) 0 var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
		background: var(--surface);
		color: var(--text);
		cursor: pointer;
	}
	.sm select {
		min-height: var(--target-min);
		border-radius: var(--r-s);
	}
	select.invalid {
		border-color: var(--danger);
		border-width: 2px;
	}
	.chev {
		position: absolute;
		right: var(--space-3);
		top: 50%;
		transform: translateY(-50%);
		display: flex;
		pointer-events: none;
		color: var(--muted);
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
		select {
			appearance: auto;
			padding-right: var(--space-2);
		}
		.chev {
			display: none;
		}
	}
</style>
