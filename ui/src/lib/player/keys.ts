/**
 * The player's keys. They work anywhere in the window, also while typing in
 * a text field or the transcript, so they are caught before the field sees
 * them:
 *
 * - Ctrl+Space: play or pause.
 * - Ctrl+Left: back 10 seconds.
 * - Ctrl+Right: forward 10 seconds.
 *
 * Ctrl+Shift+Left and Right still select by word. Nothing happens while no
 * audio is loaded.
 */
import { SKIP_SECONDS, type Player } from './player.svelte';

/** What a key press means to the player, if anything. */
export function playerAction(e: KeyboardEvent): 'toggle' | 'back' | 'forward' | null {
	if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey || e.isComposing) return null;
	if (e.code === 'Space' || e.key === ' ') return 'toggle';
	if (e.key === 'ArrowLeft') return 'back';
	if (e.key === 'ArrowRight') return 'forward';
	return null;
}

/** Listens on `target` for the player's keys, before any field. Returns the way to stop. */
export function listenForKeys(player: Player, target: Window = window): () => void {
	const onkeydown = (e: KeyboardEvent) => {
		const action = playerAction(e);
		if (!action || player.status === 'empty') return;
		e.preventDefault();
		e.stopPropagation();
		if (e.repeat && action === 'toggle') return;
		if (action === 'toggle') void player.toggle();
		else player.skip(action === 'back' ? -SKIP_SECONDS : SKIP_SECONDS);
	};
	target.addEventListener('keydown', onkeydown, { capture: true });
	return () => target.removeEventListener('keydown', onkeydown, { capture: true });
}
