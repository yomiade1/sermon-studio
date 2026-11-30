<!--
  The top bar: the app's name, the search and command field (Ctrl+K),
  activity, help and settings. One of the F6 regions.
-->
<script lang="ts">
	import ActivityButton from '../activity/ActivityButton.svelte';
	import Icon from '../components/Icon.svelte';
	import IconButton from '../components/IconButton.svelte';

	interface Props {
		onpalette: () => void;
		onhelp: () => void;
		onsettings: () => void;
		onmenu: () => void;
		/** Opens a sermon's page, from Activity. */
		onshow: (project: string) => void;
	}

	let { onpalette, onhelp, onsettings, onmenu, onshow }: Props = $props();
</script>

<header class="top" data-region tabindex="-1" aria-label="Top bar">
	<span class="menu"><IconButton label="Open the sidebar" icon="menu" onclick={onmenu} /></span>
	<div class="brand">
		<span class="mark" aria-hidden="true"><Icon name="wave" size="sm" /></span>
		<span class="name">Sermon Studio</span>
	</div>
	<button type="button" class="cmd" onclick={onpalette} aria-keyshortcuts="Control+K">
		<Icon name="search" size="sm" />
		<span class="words">Search sermons and commands</span>
		<kbd>Ctrl K</kbd>
	</button>
	<div class="actions">
		<ActivityButton {onshow} />
		<IconButton label="Help and keyboard shortcuts" icon="help" onclick={onhelp} />
		<IconButton label="Settings" icon="settings" onclick={onsettings} />
	</div>
</header>

<style>
	.top {
		grid-area: top;
		display: flex;
		align-items: center;
		gap: var(--space-3);
		height: var(--shell-top-h);
		padding-inline: var(--shell-gutter);
		background: var(--surface);
		border-bottom: 1px solid var(--border);
	}
	.top:focus-visible {
		outline-offset: calc(-1 * var(--ring-width));
	}
	.brand {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
		width: calc(var(--shell-side-w) - var(--shell-gutter) - var(--space-3));
		font: 600 var(--fs-base) var(--font-display);
	}
	.mark {
		display: grid;
		place-items: center;
		width: var(--target-min);
		height: var(--target-min);
		border-radius: var(--r-s);
		background: var(--accent);
		color: var(--on-accent);
	}
	.cmd {
		flex: 1;
		min-width: 0;
		max-width: var(--shell-cmd-max);
		margin-inline: auto;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--target-min);
		padding: 0 var(--space-3);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-m);
		background: var(--surface-2);
		color: var(--muted);
		text-align: left;
		cursor: pointer;
	}
	.cmd:hover {
		background: var(--sunken);
	}
	.words {
		flex: 1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	kbd {
		font: 500 var(--fs-xs) var(--font-ui);
		padding: 0 var(--space-1);
		border: 1px solid var(--border-strong);
		border-radius: var(--r-s);
		color: var(--muted);
		background: var(--surface);
	}
	.actions {
		display: flex;
		gap: var(--space-1);
		margin-left: auto;
	}
	.menu {
		display: none;
	}
	@media (max-width: 820px) {
		.menu {
			display: block;
		}
		.brand {
			width: auto;
		}
		.name,
		kbd {
			display: none;
		}
	}
</style>
