/** Focus helpers shared by the sheet, the command palette and the menu. */

const FOCUSABLE = [
	'a[href]',
	'button:not([disabled])',
	'input:not([disabled]):not([type="hidden"])',
	'select:not([disabled])',
	'textarea:not([disabled])',
	'[tabindex]:not([tabindex="-1"])',
	'[contenteditable="true"]'
].join(',');

/** Elements inside `root` that Tab can reach, in document order. */
export function tabbable(root: Element): HTMLElement[] {
	return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
		(el) => !el.hasAttribute('inert') && !el.closest('[hidden], [inert]')
	);
}

/**
 * Keep Tab and Shift+Tab inside `root`. Call from a keydown handler.
 * Returns true when it moved focus.
 */
export function trapTab(e: KeyboardEvent, root: Element): boolean {
	if (e.key !== 'Tab') return false;
	const items = tabbable(root);
	if (items.length === 0) {
		e.preventDefault();
		return true;
	}
	const first = items[0];
	const last = items[items.length - 1];
	const active = document.activeElement;
	if (e.shiftKey && (active === first || !root.contains(active))) {
		e.preventDefault();
		last.focus();
		return true;
	}
	if (!e.shiftKey && (active === last || !root.contains(active))) {
		e.preventDefault();
		first.focus();
		return true;
	}
	return false;
}

/** The element that had focus, so it can get it back when an overlay closes. */
export function rememberFocus(): HTMLElement | null {
	const a = document.activeElement;
	return a instanceof HTMLElement && a !== document.body ? a : null;
}

export function restoreFocus(el: HTMLElement | null): void {
	if (el && el.isConnected) el.focus();
}
