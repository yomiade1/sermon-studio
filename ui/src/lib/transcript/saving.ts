/**
 * Saving the transcript row by row, as the person types.
 *
 * Every change of the text is sent to the core at once: there is no wait
 * for typing to pause. At most one save is on its way at a time, so the
 * core always gets them in order; changes made meanwhile wait in the next
 * batch, typing in the same line joining one save. The core commits each
 * save before it answers, so if the app is killed, at most the save on its
 * way is lost: about one keystroke.
 *
 * The save state shown is "Unsaved changes" only while a save has waited
 * longer than {@link UNSAVED_AFTER} milliseconds, so the toolbar (read out
 * politely) does not flicker with every keystroke.
 */
import type { EditOutcome_Serialize as EditOutcome, EditSort, LineEdit } from '../bindings';

export const UNSAVED_AFTER = 400;

export type SaveState = 'saved' | 'unsaved' | 'failed';

export type SendResult =
	| { status: 'ok'; data: EditOutcome }
	| { status: 'error'; error: { message?: string; kind?: string } };

export interface SaverOptions {
	send: (sort: EditSort, edits: LineEdit[]) => Promise<SendResult>;
	/** A save was committed. */
	onSaved: (outcome: EditOutcome) => void;
	/** A save was refused or failed: everything waiting is dropped. */
	onFailed: (message: string) => void;
	onState: (state: SaveState) => void;
	/** For tests. */
	setTimer?: (fn: () => void, ms: number) => unknown;
	clearTimer?: (handle: unknown) => void;
}

interface Batch {
	sort: EditSort;
	/** Line id to its edit, in the order first changed. */
	edits: Map<number, LineEdit>;
}

export class Saver {
	#options: SaverOptions;
	#batches: Batch[] = [];
	#busy = false;
	#state: SaveState = 'saved';
	#timer: unknown = null;
	#idle: (() => void)[] = [];
	/** Saves sent, for tests and the page's numbers. */
	sent = 0;

	constructor(options: SaverOptions) {
		this.#options = options;
	}

	/** Whether nothing is waiting or on its way. */
	get idle(): boolean {
		return !this.#busy && this.#batches.length === 0;
	}

	/**
	 * Queues a change of one or more lines, as shown before and after. Typing
	 * in the same one line as the waiting batch joins it; anything else is a
	 * batch of its own.
	 */
	push(sort: EditSort, edits: LineEdit[]): void {
		if (edits.length === 0) return;
		const last = this.#batches.at(-1);
		const joins =
			sort === 'typing' &&
			edits.length === 1 &&
			last?.sort === 'typing' &&
			last.edits.size === 1 &&
			last.edits.has(edits[0].id);
		if (joins && last) {
			const waiting = last.edits.get(edits[0].id);
			if (waiting) waiting.after = edits[0].after;
		} else {
			this.#batches.push({
				sort,
				edits: new Map(edits.map((e) => [e.id, { ...e }]))
			});
		}
		this.#watch();
		void this.#pump();
	}

	/** Waits until everything queued has been saved (or failed). */
	flush(): Promise<void> {
		if (this.idle) return Promise.resolve();
		return new Promise((done) => this.#idle.push(done));
	}

	async #pump(): Promise<void> {
		if (this.#busy) return;
		const batch = this.#batches.shift();
		if (!batch) {
			this.#settle();
			return;
		}
		this.#busy = true;
		const edits = [...batch.edits.values()].filter((e) => e.before !== e.after);
		let result: SendResult;
		if (edits.length === 0) {
			this.#busy = false;
			void this.#pump();
			return;
		}
		try {
			this.sent += 1;
			result = await this.#options.send(batch.sort, edits);
		} catch (error) {
			result = { status: 'error', error: { message: String(error) } };
		}
		this.#busy = false;
		if (result.status === 'ok') {
			this.#options.onSaved(result.data);
			void this.#pump();
		} else {
			this.#batches = [];
			this.#setState('failed');
			this.#stopTimer();
			this.#options.onFailed(result.error.message ?? 'The change could not be saved.');
			this.#wake();
		}
	}

	#watch(): void {
		if (this.#timer !== null || this.#state === 'unsaved') return;
		const set = this.#options.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
		this.#timer = set(() => {
			this.#timer = null;
			if (!this.idle) this.#setState('unsaved');
		}, UNSAVED_AFTER);
	}

	#stopTimer(): void {
		if (this.#timer === null) return;
		const clear =
			this.#options.clearTimer ?? ((h) => clearTimeout(h as ReturnType<typeof setTimeout>));
		clear(this.#timer);
		this.#timer = null;
	}

	#settle(): void {
		this.#stopTimer();
		this.#setState('saved');
		this.#wake();
	}

	#wake(): void {
		const waiting = this.#idle;
		this.#idle = [];
		for (const done of waiting) done();
	}

	#setState(state: SaveState): void {
		if (state === this.#state) return;
		this.#state = state;
		this.#options.onState(state);
	}
}
