/**
 * F6 and Shift+F6 move between the parts of the window: the top bar, the
 * sidebar, the page and the player, as in Windows apps.
 *
 * Each part is marked with `data-region`. Focus goes to the part's first
 * control, or to the part itself (it has tabindex="-1") when it has none.
 */
import { tabbable } from '../components/focus';

export const REGION_ATTR = 'data-region';

/** Whether `el` is on screen (always true where the browser cannot tell). */
function visible(el: HTMLElement): boolean {
	return typeof el.checkVisibility !== 'function' || el.checkVisibility();
}

/** The parts that can take focus now, in page order. */
export function regions(root: ParentNode = document): HTMLElement[] {
	return Array.from(root.querySelectorAll<HTMLElement>(`[${REGION_ATTR}]`)).filter(
		(el) => !el.closest('[hidden], [inert]') && visible(el)
	);
}

/** Moves focus to the next part (or the previous one with `back`). Returns it. */
export function cycleRegion(back = false, root: ParentNode = document): HTMLElement | null {
	const all = regions(root);
	if (all.length === 0) return null;
	const active = document.activeElement;
	// The innermost part: the player sits inside the page.
	const at = all.findLastIndex((r) => active instanceof Node && r.contains(active));
	const next =
		at === -1 ? (back ? all.length - 1 : 0) : (at + (back ? -1 : 1) + all.length) % all.length;
	const region = all[next];
	const target = tabbable(region).find(visible);
	(target ?? region).focus();
	return region;
}

/** A keydown handler for the window: F6 and Shift+F6. */
export function onRegionKey(e: KeyboardEvent): void {
	if (e.key !== 'F6' || e.ctrlKey || e.altKey || e.metaKey) return;
	// A dialog keeps focus inside it.
	if (document.querySelector('dialog[open]')) return;
	e.preventDefault();
	cycleRegion(e.shiftKey);
}
