<script lang="ts">
	// The app's pages sit inside the shell. The component gallery and the editor
	// spike live outside this group, so they keep their own layout.
	import '#lib/tokens/tokens.css';
	import '#lib/tokens/base.css';
	import '#lib/shell/shell.css';
	import Shell from '#lib/shell/Shell.svelte';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();
</script>

<Shell>{@render children()}</Shell>
