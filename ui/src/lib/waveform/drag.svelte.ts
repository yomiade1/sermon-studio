/**
 * While a handle or the playhead is being dragged, nothing else happens.
 *
 * 1.1.1 could open a message box in the middle of a drag (`ui/cut_review.py`
 * `_set_bounds`). Here a drag only changes what is drawn and commits on
 * release, and while it lasts every key is held back before anything else
 * sees it, so no shortcut (Ctrl+K, Ctrl+O, F1 and the rest) can open a sheet
 * or a palette. Escape is the one key that works: it puts the handle back.
 *
 * `dragging.active` says whether a drag is on, for any code that is about to
 * open a sheet by itself.
 */

let active = $state(false);

/** Whether a waveform drag is on. */
export const dragging = {
	get active(): boolean {
		return active;
	}
};

/**
 * Starts holding keys back; `cancel` runs on Escape. Returns the function
 * that ends the drag.
 */
export function holdKeys(cancel: () => void): () => void {
	const onKey = (e: KeyboardEvent) => {
		e.preventDefault();
		e.stopImmediatePropagation();
		if (e.type === 'keydown' && e.key === 'Escape') cancel();
	};
	const onMenu = (e: Event) => {
		e.preventDefault();
		e.stopImmediatePropagation();
	};
	active = true;
	window.addEventListener('keydown', onKey, true);
	window.addEventListener('keyup', onKey, true);
	window.addEventListener('contextmenu', onMenu, true);
	let ended = false;
	return () => {
		if (ended) return;
		ended = true;
		active = false;
		window.removeEventListener('keydown', onKey, true);
		window.removeEventListener('keyup', onKey, true);
		window.removeEventListener('contextmenu', onMenu, true);
	};
}
