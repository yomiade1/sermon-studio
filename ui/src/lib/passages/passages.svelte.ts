/**
 * Passages to check: the lines Sermon Studio is unsure about, beside the
 * transcript. Hard-to-hear lines, Bible references (Matches or Check) and
 * wording suggestions, each with Listen, Keep and Change (or Use the
 * suggestion); a progress meter; one at a time or all together; and every
 * Bible reference in the sermon.
 *
 * Every action goes to the core, which saves it as one undo step (Undo
 * reverses it) and answers with the list as it now is. Rows are keyed by
 * their id, so they update in place; after Keep, focus moves to the next
 * passage still to check.
 */
import { commands, type PassageError } from '../shell/bridge';
import type {
	PassageAction_Deserialize as PassageAction,
	Passage_Serialize as Passage,
	PassagesView_Serialize as PassagesView
} from '../bindings';
import type { PassagesCommands } from './fake';

export type { Passage, PassagesView, PassagesCommands };

function words(error: PassageError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

export class PassagesFlow {
	project = $state('');
	cut = $state('');
	view: PassagesView | null = $state.raw(null);
	loading = $state(false);
	/** Why the list could not be read. */
	problem: string | null = $state(null);
	/** Why the last action on an item was not done; shown at the item. */
	refusal: { id: string; message: string } | null = $state(null);
	/** What the last action did, for the live region. */
	message = $state('');
	busy = $state(false);
	/** The item whose words are being changed, or whose suggestion is being used. */
	editing: string | null = $state(null);
	/** The corrected words being typed. */
	draft = $state('');
	/** "I listened, and the new wording keeps the meaning". */
	listened = $state(false);
	/** Show one passage at a time. */
	oneByOne = $state(false);
	/** The passage shown one at a time. */
	currentId: string | null = $state(null);
	/**
	 * The item to focus once the list has drawn: an id, `heading` for the
	 * panel's heading, or null. The panel focuses it and clears it.
	 */
	focus: string | null = $state(null);

	#source: PassagesCommands;

	constructor(source: PassagesCommands = commands) {
		this.#source = source;
	}

	get items(): Passage[] {
		return this.view?.items ?? [];
	}

	/** The passage shown one at a time: the current one, else the first still to check. */
	get current(): Passage | null {
		const items = this.items;
		return (
			items.find((i) => i.id === this.currentId) ??
			items.find((i) => !i.resolved) ??
			items[0] ??
			null
		);
	}

	/** Where the current passage is, from 1. */
	get position(): number {
		const current = this.current;
		return current ? this.items.indexOf(current) + 1 : 0;
	}

	/** The items to draw: all, or the current one. */
	get shown(): Passage[] {
		if (!this.oneByOne) return this.items;
		const current = this.current;
		return current ? [current] : [];
	}

	/** Reads the passages of sermon `cut` of recording `project`. */
	async load(project: string, cut: string): Promise<void> {
		this.project = project;
		this.cut = cut;
		this.loading = true;
		this.problem = null;
		this.refusal = null;
		this.editing = null;
		const got = await this.#source.passagesGet(project, cut);
		if (this.project !== project || this.cut !== cut) return;
		this.loading = false;
		if (got.status === 'error') {
			this.problem = `The passages could not be read. ${words(got.error)}`;
			return;
		}
		this.view = got.data;
	}

	/** The next passage to check after the one at `index`, in the new list. */
	#next(index: number, acted: string, items: Passage[]): string | null {
		const later = items.slice(index).find((i) => !i.resolved && i.id !== acted);
		const any = items.find((i) => !i.resolved && i.id !== acted);
		const same = items[Math.min(index, items.length - 1)];
		return (later ?? any ?? same)?.id ?? null;
	}

	/**
	 * Sends `action` for `item` and puts the answer in place. `then` says
	 * where focus goes: the next passage to check, or this one again.
	 */
	async #act(item: Passage | null, action: PassageAction, then: 'next' | 'same'): Promise<boolean> {
		if (this.busy) return false;
		this.busy = true;
		this.refusal = null;
		const index = item ? this.items.findIndex((i) => i.id === item.id) : -1;
		const got = await this.#source.passagesAct(this.project, this.cut, action);
		this.busy = false;
		if (got.status === 'error') {
			const message = words(got.error);
			if (item) this.refusal = { id: item.id, message };
			this.message = message;
			return false;
		}
		this.view = got.data.view;
		this.message = got.data.message;
		this.editing = null;
		const items = got.data.view.items;
		let target: string | null;
		if (!item) target = null;
		else if (then === 'same' && items.some((i) => i.id === item.id)) target = item.id;
		else target = this.#next(Math.max(0, index), item.id, items);
		if (this.oneByOne && target) this.currentId = target;
		this.focus = target ?? 'heading';
		return true;
	}

	/** Keep the words as heard, or turn a wording suggestion down. */
	keep(item: Passage): Promise<boolean> {
		return this.#act(item, { action: 'keep', id: item.id }, 'next');
	}

	/** Opens Change (the corrected words) or Use the suggestion for `item`. */
	change(item: Passage): void {
		this.refusal = null;
		this.editing = item.id;
		this.draft = item.text;
		this.listened = false;
	}

	/** Closes Change without saving, and goes back to the item. */
	cancel(): void {
		const id = this.editing;
		this.editing = null;
		this.refusal = null;
		this.focus = id;
	}

	/** Saves the corrected words, or uses the suggestion. */
	save(item: Passage): Promise<boolean> {
		const wording = item.kind === 'wordingSuggestion';
		return this.#act(
			item,
			{
				action: 'change',
				id: item.id,
				text: wording ? null : this.draft,
				listened: wording && this.listened
			},
			'next'
		);
	}

	/** Marks a checked item to check again. */
	reopen(item: Passage): Promise<boolean> {
		return this.#act(item, { action: 'reopen', id: item.id }, 'same');
	}

	/** Marks line `line` as hard to hear. */
	flag(line: number): Promise<boolean> {
		return this.#act(null, { action: 'flag', line }, 'same');
	}

	/** Undoes the sermon's latest step. Focus stays where it is. */
	async undo(): Promise<void> {
		if (this.busy) return;
		this.busy = true;
		const got = await this.#source.passagesUndo(this.project, this.cut);
		this.busy = false;
		this.refusal = null;
		if (got.status === 'error') {
			this.message = words(got.error);
			return;
		}
		this.view = got.data.view;
		this.message = got.data.message;
		this.editing = null;
	}

	/** One at a time: the passage before or after the current one. */
	step(by: -1 | 1): void {
		const items = this.items;
		const at = this.position - 1;
		const next = items[at + by];
		if (!next) return;
		this.currentId = next.id;
		this.editing = null;
		this.focus = next.id;
	}

	/** Shows all passages, or one at a time from the first still to check. */
	setOneByOne(on: boolean): void {
		this.oneByOne = on;
		this.editing = null;
		if (on) {
			this.currentId = this.current?.id ?? null;
			this.focus = this.currentId;
		}
	}
}

/** The app's one Passages to check. */
export const passages = new PassagesFlow();
