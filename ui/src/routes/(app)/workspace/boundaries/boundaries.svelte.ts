/**
 * The Boundaries page's state: what the core said about the sermon, the
 * section being checked, and the person's changes on their way to the core.
 *
 * Every change goes to the core as one command and comes back with the
 * sections as saved, so the page never guesses. Moves are sent one at a
 * time, in order; the handles show a move at once and go back if the core
 * refuses it. A section a person corrected is moved only after they say
 * yes, once per visit to the page (`ask`).
 */
import { SvelteSet } from 'svelte/reactivity';
import {
	commands,
	type Boundaries_Serialize as Boundaries,
	type LibraryError,
	type Section,
	type SectionChange_Serialize as SectionChange
} from '#lib/shell/bridge.js';

export type { Boundaries, Section };

/** The commands the page uses; tests pass their own. */
export interface BoundariesCommands {
	boundariesOpen: typeof commands.boundariesOpen;
	cutSetBounds: typeof commands.cutSetBounds;
	cutApprove: typeof commands.cutApprove;
	cutAdd: typeof commands.cutAdd;
	cutRename: typeof commands.cutRename;
	cutDelete: typeof commands.cutDelete;
}

/** A question for the person before a change that needs their yes. */
export interface Ask {
	kind: 'move' | 'delete';
	/** What the core said. */
	message: string;
	answer: (yes: boolean) => void;
}

/** A message beside the page's main action. */
export interface Said {
	tone: 'info' | 'caution' | 'done' | 'problem';
	text: string;
}

type Saved = 'saved' | 'unsaved' | 'failed';

function words(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

export class BoundariesState {
	id = $state('');
	data: Boundaries | null = $state.raw(null);
	sections: Section[] = $state.raw([]);
	/** The section being checked. */
	currentId = $state('');
	/** Why the page could not be read. */
	problem: string | null = $state(null);
	/** What happened to the last change or approval. */
	said: Said | null = $state(null);
	/** A question waiting for the person. */
	ask: Ask | null = $state(null);
	/** Changes on their way. */
	busy = $state(0);

	readonly current: Section | null = $derived(
		this.sections.find((s) => s.id === this.currentId) ?? this.sections[0] ?? null
	);

	#source: BoundariesCommands;
	#report: (state: Saved) => void;
	#chain: Promise<unknown> = Promise.resolve();
	#confirmed = new SvelteSet<string>();
	#read = 0;

	constructor(source: BoundariesCommands = commands, report: (state: Saved) => void = () => {}) {
		this.#source = source;
		this.#report = report;
	}

	/** Reads sermon `id`'s boundaries. */
	async load(id: string): Promise<void> {
		const mine = ++this.#read;
		if (id !== this.id) {
			this.id = id;
			this.data = null;
			this.sections = [];
			this.said = null;
			this.#confirmed.clear();
		}
		const answer = await this.#source.boundariesOpen(id);
		if (mine !== this.#read) return;
		if (answer.status === 'error') {
			this.problem = words(answer.error);
			return;
		}
		this.problem = null;
		this.data = answer.data;
		this.sections = answer.data.sections;
		if (!this.sections.some((s) => s.id === this.currentId)) this.currentId = answer.data.open;
	}

	/** Shows section `id`. */
	choose(id: string): void {
		this.currentId = id;
		this.said = null;
	}

	/** Runs `work` after every change before it, so changes reach the core in order. */
	#queue<T>(work: () => Promise<T>): Promise<T> {
		this.busy += 1;
		this.#report('unsaved');
		const next = this.#chain.then(work, work);
		this.#chain = next.catch(() => undefined);
		return next.finally(() => {
			this.busy -= 1;
		});
	}

	/** Takes the core's answer: the sections as saved, and why not, if not. */
	#take(answer: SectionChange): boolean {
		this.sections = answer.sections;
		if (!answer.done && answer.message) this.said = { tone: 'problem', text: answer.message };
		this.#report('saved');
		return answer.done;
	}

	#failed(error: LibraryError): false {
		this.said = { tone: 'problem', text: words(error) };
		this.#report('failed');
		return false;
	}

	/** Asks the person; resolves with their answer. */
	#askFirst(kind: Ask['kind'], message: string): Promise<boolean> {
		return new Promise((resolve) => {
			this.ask = {
				kind,
				message,
				answer: (yes) => {
					this.ask = null;
					resolve(yes);
				}
			};
		});
	}

	/**
	 * Moves the current section to `startMs`..`endMs`. Shows the move at
	 * once; puts it back if the core refuses or the person says no.
	 * Resolves with whether it was saved.
	 */
	setBounds(startMs: number, endMs: number): Promise<boolean> {
		const section = this.current;
		if (!section) return Promise.resolve(false);
		const id = section.id;
		const start = Math.round(startMs);
		const end = Math.round(endMs);
		this.sections = this.sections.map((s) =>
			s.id === id ? { ...s, startMs: start, endMs: end, approved: false } : s
		);
		this.said = null;
		return this.#queue(async () => {
			const send = (confirmed: boolean) =>
				this.#source.cutSetBounds(this.id, id, start, end, confirmed);
			let answer = await send(this.#confirmed.has(id));
			if (answer.status === 'error') return this.#failed(answer.error);
			if (answer.data.ask) {
				this.sections = answer.data.sections;
				const yes = await this.#askFirst('move', answer.data.message ?? '');
				if (!yes) {
					this.#report('saved');
					return false;
				}
				this.#confirmed.add(id);
				answer = await send(true);
				if (answer.status === 'error') return this.#failed(answer.error);
			}
			return this.#take(answer.data);
		});
	}

	/** Every section is approved: the page goes on to Transcript. */
	get allApproved(): boolean {
		return this.sections.length > 0 && this.sections.every((s) => s.approved);
	}

	/**
	 * Approves the current section. Resolves with whether it was approved;
	 * when not, `said` says why. With another section still to check, that
	 * one is shown next; otherwise the page goes on to Transcript.
	 */
	approve(): Promise<boolean> {
		const section = this.current;
		if (!section) {
			this.said = { tone: 'problem', text: 'There is no section to approve.' };
			return Promise.resolve(false);
		}
		return this.#queue(async () => {
			const answer = await this.#source.cutApprove(this.id, section.id);
			if (answer.status === 'error') return this.#failed(answer.error);
			const done = this.#take(answer.data);
			if (done) {
				const next = this.sections.find((s) => !s.approved);
				this.said = {
					tone: 'done',
					text: next
						? `${section.name} is approved. Its transcript is being written. Now check ${next.name}.`
						: `${section.name} is approved. Opening the transcript.`
				};
				if (next) this.currentId = next.id;
			}
			return done;
		});
	}

	/** Adds a section; with `name` and times, puts one back (Undo). */
	add(name: string | null = null, startMs: number | null = null, endMs: number | null = null) {
		return this.#queue(async () => {
			const before = this.sections.map((s) => s.id);
			const answer = await this.#source.cutAdd(this.id, name, startMs, endMs);
			if (answer.status === 'error') return this.#failed(answer.error);
			const done = this.#take(answer.data);
			const added = this.sections.find((s) => !before.includes(s.id));
			if (added) {
				this.currentId = added.id;
				this.said = null;
			}
			return done;
		});
	}

	/** Renames the current section. */
	rename(name: string): Promise<boolean> {
		const section = this.current;
		if (!section) return Promise.resolve(false);
		return this.#queue(async () => {
			const answer = await this.#source.cutRename(this.id, section.id, name);
			if (answer.status === 'error') return this.#failed(answer.error);
			const done = this.#take(answer.data);
			if (done) this.said = null;
			return done;
		});
	}

	/**
	 * Deletes the current section. One with a transcript asks first.
	 * Resolves with the section deleted, or null.
	 */
	remove(): Promise<Section | null> {
		const section = this.current;
		if (!section) return Promise.resolve(null);
		return this.#queue(async () => {
			let answer = await this.#source.cutDelete(this.id, section.id, false);
			if (answer.status === 'error') return this.#failed(answer.error) || null;
			if (answer.data.ask) {
				const yes = await this.#askFirst('delete', answer.data.message ?? '');
				if (!yes) {
					this.#report('saved');
					return null;
				}
				answer = await this.#source.cutDelete(this.id, section.id, true);
				if (answer.status === 'error') return this.#failed(answer.error) || null;
			}
			if (!this.#take(answer.data)) return null;
			this.currentId = this.sections[0]?.id ?? '';
			this.said = null;
			return section;
		});
	}
}
