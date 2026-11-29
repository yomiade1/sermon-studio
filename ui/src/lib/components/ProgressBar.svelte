<!--
  Progress bar with a visible label and, when known, the minutes left.
  role="progressbar" with the same words in aria-valuetext, so a screen reader
  hears "40 percent, about 12 minutes left" rather than a bare number.
  Leave `value` out while the length of the work is not known yet.
-->
<script lang="ts">
	interface Props {
		label: string;
		/** 0 to 100. Leave out for "working, time not known yet". */
		value?: number;
		minutesLeft?: number;
	}

	let { label, value, minutesLeft }: Props = $props();

	const id = $props.id();
	const pct = $derived(
		value === undefined ? undefined : Math.round(Math.min(100, Math.max(0, value)))
	);

	function left(m: number): string {
		if (m < 1) return 'less than a minute left';
		const r = Math.round(m);
		return `about ${r} ${r === 1 ? 'minute' : 'minutes'} left`;
	}

	const text = $derived(
		[pct === undefined ? 'Working' : `${pct}%`, minutesLeft === undefined ? '' : left(minutesLeft)]
			.filter(Boolean)
			.join(', ')
	);
</script>

<div class="prog">
	<div class="line">
		<span class="label" id="{id}-label">{label}</span>
		<span class="num">{text}</span>
	</div>
	<div
		class="bar"
		role="progressbar"
		aria-labelledby="{id}-label"
		aria-valuemin={pct === undefined ? undefined : 0}
		aria-valuemax={pct === undefined ? undefined : 100}
		aria-valuenow={pct}
		aria-valuetext={text}
	>
		<i class:unknown={pct === undefined} style:width={pct === undefined ? undefined : `${pct}%`}
		></i>
	</div>
</div>

<style>
	.prog {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--fs-sm);
		color: var(--muted);
		min-width: 0;
	}
	.line {
		display: flex;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.label {
		color: var(--text);
		font-weight: 600;
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	.bar {
		height: 0.375rem;
		border-radius: var(--r-pill);
		background: var(--sunken);
		overflow: hidden;
	}
	i {
		display: block;
		height: 100%;
		background: var(--accent);
		border-radius: var(--r-pill);
		transition: width 400ms;
	}
	.unknown {
		width: 30%;
		animation: slide 1.4s linear infinite;
	}
	@keyframes slide {
		from {
			transform: translateX(-100%);
		}
		to {
			transform: translateX(340%);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.unknown {
			width: 100%;
			opacity: 0.4;
		}
	}
	:global(:root[data-motion='less']) .unknown {
		width: 100%;
		opacity: 0.4;
	}
	@media (forced-colors: active) {
		.bar {
			border: 1px solid CanvasText;
		}
		i {
			forced-color-adjust: none;
			background: Highlight;
		}
	}
</style>
