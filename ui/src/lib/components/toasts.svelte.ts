/**
 * Toast queue. Call `toast()` from anywhere; one <Toaster /> in the app shows them.
 *
 * Toasts are for short news after something happened: "Details saved." When an
 * action can be undone, pass an Undo action rather than asking first.
 * Toasts wait while the pointer or keyboard focus is on them, so nobody has to
 * race the clock (WCAG 2.2.1).
 */

export interface ToastAction {
	label: string;
	run: () => void;
}

export interface ToastOptions {
	action?: ToastAction;
	/** How long it stays, in milliseconds. Default 6 s, or 10 s with an action. */
	duration?: number;
}

export interface ToastItem {
	id: number;
	message: string;
	action?: ToastAction;
	duration: number;
}

const MAX_SHOWN = 3;

class ToastQueue {
	items: ToastItem[] = $state([]);
	/** What the live region reads out. Changes on every toast, even a repeated one. */
	announcement = $state('');

	#next = 1;
	#timers = new Map<
		number,
		{ handle: ReturnType<typeof setTimeout> | undefined; left: number; since: number }
	>();
	#paused = false;
	#flip = false;

	show(message: string, options: ToastOptions = {}): number {
		const id = this.#next++;
		const duration = options.duration ?? (options.action ? 10_000 : 6_000);
		this.items = [...this.items, { id, message, action: options.action, duration }];
		while (this.items.length > MAX_SHOWN) this.dismiss(this.items[0].id);
		// A trailing no-break space toggles so the same words are read again.
		this.#flip = !this.#flip;
		this.announcement = message + (this.#flip ? ' ' : '');
		this.#timers.set(id, { handle: undefined, left: duration, since: 0 });
		if (!this.#paused) this.#start(id);
		return id;
	}

	dismiss(id: number): void {
		const t = this.#timers.get(id);
		if (t?.handle !== undefined) clearTimeout(t.handle);
		this.#timers.delete(id);
		this.items = this.items.filter((i) => i.id !== id);
	}

	/** Run a toast's action (Undo), then close it. */
	act(id: number): void {
		const item = this.items.find((i) => i.id === id);
		this.dismiss(id);
		item?.action?.run();
	}

	pause(): void {
		if (this.#paused) return;
		this.#paused = true;
		const now = Date.now();
		for (const t of this.#timers.values()) {
			if (t.handle !== undefined) {
				clearTimeout(t.handle);
				t.handle = undefined;
				t.left = Math.max(0, t.left - (now - t.since));
			}
		}
	}

	resume(): void {
		if (!this.#paused) return;
		this.#paused = false;
		for (const id of this.#timers.keys()) this.#start(id);
	}

	clear(): void {
		for (const id of [...this.#timers.keys()]) this.dismiss(id);
		this.announcement = '';
	}

	#start(id: number): void {
		const t = this.#timers.get(id);
		if (!t) return;
		t.since = Date.now();
		t.handle = setTimeout(() => this.dismiss(id), t.left);
	}
}

export const toasts = new ToastQueue();

export function toast(message: string, options?: ToastOptions): number {
	return toasts.show(message, options);
}
