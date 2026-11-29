<!--
  Shared frame for the two editor spike pages: title, play button, follow switch,
  the line-and-time status, and the keyboard help the editor points to.
-->
<script lang="ts">
	import '#lib/tokens/tokens.css';
	import '#lib/tokens/base.css';
	import type { Snippet } from 'svelte';
	import { resolve } from '$app/paths';
	import { Button, Switch } from '#lib/components/index.js';

	interface Props {
		title: string;
		other: { route: '/spike-editor/codemirror' | '/spike-editor/fallback'; label: string };
		playing: boolean;
		follow: boolean;
		status: string;
		helpId: string;
		help: string;
		ontoggle: () => void;
		children: Snippet;
	}

	let {
		title,
		other,
		playing,
		follow = $bindable(),
		status,
		helpId,
		help,
		ontoggle,
		children
	}: Props = $props();
</script>

<svelte:head><title>{title}</title></svelte:head>

<div class="frame">
	<header>
		<h1>{title}</h1>
		<p class="note">
			A test page with 1,500 made-up lines. It is removed at the end of Phase 1.
			<a href={resolve(other.route)}>{other.label}</a>
		</p>
		<div class="bar">
			<Button variant="primary" onclick={ontoggle}>
				{playing ? 'Pause' : 'Play'}
			</Button>
			<Switch label="Follow the spoken word" bind:checked={follow} />
			<p class="status num">{status}</p>
		</div>
		<p class="help" id={helpId}>{help}</p>
	</header>
	<main>
		{@render children()}
	</main>
</div>

<style>
	.frame {
		height: 100vh;
		display: flex;
		flex-direction: column;
	}
	header {
		padding: var(--space-3) var(--space-6) var(--space-2);
		border-bottom: 1px solid var(--border);
		background: var(--surface);
	}
	h1 {
		font-size: var(--fs-xl);
		margin: 0;
	}
	.note,
	.help {
		margin: var(--space-1) 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.note a {
		color: var(--accent-ink);
	}
	.bar {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-4);
		margin-top: var(--space-2);
	}
	.status {
		margin: 0 0 0 auto;
		color: var(--muted);
	}
	main {
		flex: 1;
		min-height: 0;
		padding: var(--space-4) var(--space-6);
	}
</style>
