/**
 * The player, for the workspace and every Listen button: one shared
 * {@link player} store and one {@link TransportBar}.
 *
 * ```svelte
 * <script>
 *   import { player, TransportBar } from '#lib/player/index.js';
 *   player.load({ project: id, kind: 'service' }, { title });
 * </script>
 * <TransportBar />
 * ```
 */
export { default as TransportBar } from './TransportBar.svelte';
export {
	Player,
	player,
	SPEEDS,
	MIN_SPEED,
	MAX_SPEED,
	SKIP_SECONDS,
	POSITION_RATE,
	type PlayerStatus,
	type LoadOptions,
	type PlayerOptions
} from './player.svelte';
export { mediaPath, mediaUrl, MEDIA_SCHEME, type AudioSource } from './source';
export { playerAction } from './keys';
export { clock, spoken } from './format';
export type { AudioEngine, EngineEvent, EngineFactory } from './engine';
