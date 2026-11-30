<!--
  The one transport bar: Back 10 seconds, Play or Pause, Forward 10 seconds,
  the time, the position slider, Speed and Volume. It sits at the bottom of
  the sermon workspace and never moves.

  While it is on screen it also owns the player's keys (Ctrl+Space,
  Ctrl+Left, Ctrl+Right, even in a text field) and the media keys. F6
  reaches it as a part of the window.

  It only writes to the page as the position changes; it never reads layout.
-->
<script lang="ts">
	import Icon from '../components/Icon.svelte';
	import IconButton from '../components/IconButton.svelte';
	import Select from '../components/Select.svelte';
	import { clock, speed, spoken } from './format';
	import { listenForKeys } from './keys';
	import { connectMediaKeys, describeToSession } from './media-session';
	import { player as shared, SKIP_SECONDS, SPEEDS, type Player } from './player.svelte';

	interface Props {
		player?: Player;
		/** The bar's name, for F6 and screen readers. */
		label?: string;
	}

	let { player = shared, label = 'Player' }: Props = $props();

	const uid = $props.id();
	const usable = $derived(player.status === 'ready' || player.status === 'loading');
	const ready = $derived(player.status === 'ready');
	const speeds = SPEEDS.map((s) => ({ value: String(s), label: speed(s) }));

	/** While the slider is held, it shows where the pointer is, not the audio. */
	let held: number | null = $state(null);
	const shown = $derived(held ?? player.position);
	const whole = $derived(Math.floor(shown));
	const valueText = $derived(`${spoken(whole)} of ${spoken(player.duration)}`);
	const volumeShown = $derived(player.muted ? 0 : Math.round(player.volume * 100));

	const message = $derived(
		player.status === 'loading'
			? 'Loading the audio…'
			: player.status === 'missing'
				? 'The audio for this sermon is not ready yet.'
				: ''
	);

	$effect(() => listenForKeys(player));
	$effect(() => connectMediaKeys(player));
	$effect(() => {
		// Only when something but the steady march of the position changes:
		// the overlay moves its own clock from the rate.
		void player.playing;
		void player.status;
		void player.title;
		void player.duration;
		void player.rate;
		void player.jumps;
		describeToSession(player);
	});

	function scrub(e: Event & { currentTarget: HTMLInputElement }) {
		const value = Number(e.currentTarget.value);
		if (held !== null) held = value;
		player.seek(value);
	}

	function release() {
		held = null;
	}
</script>

<section class="transport" aria-label={label} data-region tabindex="-1">
	<IconButton
		label="Back {SKIP_SECONDS} seconds"
		icon="back"
		class="skip"
		disabled={!ready}
		aria-keyshortcuts="Control+ArrowLeft"
		onclick={() => player.skip(-SKIP_SECONDS)}
	/>
	<button
		type="button"
		class="play"
		aria-label={player.playing ? 'Pause' : 'Play'}
		aria-keyshortcuts="Control+Space"
		disabled={!usable}
		onclick={() => void player.toggle()}
	>
		<Icon name={player.playing ? 'pause' : 'play'} />
	</button>
	<IconButton
		label="Forward {SKIP_SECONDS} seconds"
		icon="forward"
		class="skip"
		disabled={!ready}
		aria-keyshortcuts="Control+ArrowRight"
		onclick={() => player.skip(SKIP_SECONDS)}
	/>

	<p class="time num" aria-hidden="true">
		<span>{clock(shown)}</span><span class="of"> / {clock(player.duration)}</span>
	</p>

	<div class="scrub">
		<label class="sr-only" for="{uid}-position">Position</label>
		<input
			id="{uid}-position"
			type="range"
			min="0"
			max={player.duration || 1}
			step="1"
			value={shown}
			disabled={!ready}
			aria-valuetext={valueText}
			oninput={scrub}
			onpointerdown={() => (held = player.position)}
			onpointerup={release}
			onpointercancel={release}
			onblur={release}
		/>
		{#if message}
			<p class="message" class:problem={player.status === 'missing'}>{message}</p>
		{/if}
	</div>

	<Select
		label="Speed"
		hideLabel
		size="sm"
		class="speed"
		options={speeds}
		value={String(player.rate)}
		disabled={!usable}
		onchange={(e: Event & { currentTarget: HTMLSelectElement }) =>
			player.setRate(Number(e.currentTarget.value))}
	/>

	<div class="volume">
		<IconButton
			label="Mute"
			icon={player.muted || player.volume === 0 ? 'muted' : 'volume'}
			size="sm"
			aria-pressed={player.muted}
			onclick={() => player.setMuted(!player.muted)}
		/>
		<label class="sr-only" for="{uid}-volume">Volume</label>
		<input
			id="{uid}-volume"
			type="range"
			min="0"
			max="100"
			step="5"
			value={volumeShown}
			aria-valuetext="{volumeShown}%"
			oninput={(e) => player.setVolume(Number(e.currentTarget.value) / 100)}
		/>
	</div>

	<p class="sr-only" role="status">{message}</p>
</section>

<style>
	.transport {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding: var(--space-2) var(--shell-gutter, var(--space-4));
		background: var(--surface);
		border-top: 1px solid var(--border);
	}
	.transport:focus-visible {
		outline-offset: calc(-1 * var(--ring-width));
	}
	.play {
		display: grid;
		place-items: center;
		flex: none;
		width: var(--target-main);
		height: var(--target-main);
		padding: 0;
		border-radius: var(--r-pill);
		/* Neutral, not blue: the page's main action stays the one blue button. */
		border: 1px solid var(--text);
		background: var(--text);
		color: var(--surface);
		cursor: pointer;
	}
	.play:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}
	.time {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-sm);
		white-space: nowrap;
	}
	.scrub {
		flex: 1 1 8rem;
		min-width: 6rem;
		display: flex;
		flex-direction: column;
		justify-content: center;
	}
	input[type='range'] {
		width: 100%;
		min-height: var(--target-min);
		margin: 0;
		/* Amber is "you are here": the place in the recording. */
		accent-color: var(--now);
	}
	.volume input[type='range'] {
		width: 6rem;
		accent-color: var(--text);
	}
	.volume {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.message {
		margin: 0;
		font-size: var(--fs-xs);
		color: var(--muted);
	}
	.message.problem {
		color: var(--danger);
	}
	@media (forced-colors: active) {
		.play {
			border-color: ButtonText;
		}
	}
	@media (max-width: 40rem) {
		.of {
			display: none;
		}
	}
</style>
