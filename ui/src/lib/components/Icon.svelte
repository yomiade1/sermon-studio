<!--
  A decorative line icon. Always hidden from screen readers: the control or
  text beside it carries the meaning.
-->
<script lang="ts">
	import { icons, type IconName } from './icons';

	interface Props {
		name: IconName;
		size?: 'md' | 'sm';
	}

	let { name, size = 'md' }: Props = $props();
</script>

<svg class="icon {size}" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
	<path d={icons[name]} stroke-width={name === 'more' ? 2.6 : undefined} />
</svg>

<style>
	.icon {
		flex: none;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.75;
		stroke-linecap: round;
		stroke-linejoin: round;
		width: var(--icon-md);
		height: var(--icon-md);
	}
	.sm {
		width: var(--icon-sm);
		height: var(--icon-sm);
	}
</style>
