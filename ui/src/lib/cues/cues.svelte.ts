/**
 * Lines and timings, beside the transcript: join, split, add, remove and
 * retime lines; Tidy paragraphs; and Suggest tidier wording for a line.
 *
 * Every change goes to the core, which saves it as one undo step on the
 * sermon's one history and answers with what it did. The Transcript page
 * then reads the lines again (lines may have come or gone). A wording
 * suggestion only ever goes to Passages to check.
 */
import { commands } from '../shell/bridge';
import { describeError } from '../shell/library.svelte';
import type {
	CuesOutcome_Serialize as CuesOutcome,
	CuesView,
	LibraryError,
	LineAction
} from '../bindings';

export type { CuesOutcome, CuesView, LineAction };

/** The line the cursor is in. */
export interface LineTarget {
	/** Its id. */
	id: number;
	/** Where it is, from 0. */
	index: number;
	start: number;
	end: number;
	text: string;
	/** The cursor's place in the line, in UTF-16 code units. */
	at: number;
	/** The next line's id, if any. */
	next: number | null;
	/** The lines the selection spans, when it spans more than one. */
	selected: number[];
}

type Answer<T> = Promise<{ status: 'ok'; data: T } | { status: 'error'; error: LibraryError }>;

/** The commands the panel uses; the fake and the app give the same. */
export interface CuesCommands {
	cuesView: (cut: number) => Answer<CuesView>;
	cuesAct: (cut: number, action: LineAction) => Answer<CuesOutcome>;
	cuesTidy: (cut: number) => Answer<CuesOutcome>;
	cuesSuggest: (cut: number, line: number) => Answer<CuesOutcome>;
	cuesSuggestStop: () => Promise<void>;
}

export class CuesFlow {
	cut = $state(-1);
	view: CuesView | null = $state.raw(null);
	/** Why the panel could not be read. */
	problem: string | null = $state(null);
	/** Why the last change was refused; nothing changed. */
	refusal: string | null = $state(null);
	/** What the last change did, for the live region. */
	message = $state('');
	busy = $state(false);
	/** A wording suggestion is being made. */
	suggesting = $state(false);

	/** Runs before each change: the Transcript page saves what is being typed. */
	flush: (() => Promise<unknown>) | null = null;

	#source: CuesCommands;

	constructor(source: CuesCommands = commands) {
		this.#source = source;
	}

	/** Reads the panel's view of sermon `cut` (`cuts.key`). */
	async load(cut: number): Promise<void> {
		this.cut = cut;
		this.problem = null;
		const got = await this.#source.cuesView(cut);
		if (this.cut !== cut) return;
		if (got.status === 'error') {
			this.problem = `Lines and timings could not be read. ${describeError(got.error)}`;
			return;
		}
		this.view = got.data;
	}

	#done(outcome: CuesOutcome): CuesOutcome {
		this.view = outcome.view;
		this.refusal = null;
		this.say(outcome.message);
		return outcome;
	}

	/** Puts words in the live region; the same words twice are read again. */
	say(words: string) {
		this.message = this.message === words ? `${words} ` : words;
	}

	async #run(send: () => Answer<CuesOutcome>): Promise<CuesOutcome | null> {
		if (this.busy) return null;
		this.busy = true;
		await this.flush?.();
		const got = await send();
		this.busy = false;
		if (got.status === 'error') {
			this.refusal = describeError(got.error);
			this.say(this.refusal);
			return null;
		}
		return this.#done(got.data);
	}

	/**
	 * Join, split, add, remove or retime, in sermon `cut` (the panel's
	 * unless given). Answers what it did, or null when refused.
	 */
	act(action: LineAction, cut = this.cut): Promise<CuesOutcome | null> {
		return this.#run(() => this.#source.cuesAct(cut, action));
	}

	/** Tidy paragraphs. */
	tidy(): Promise<CuesOutcome | null> {
		return this.#run(() => this.#source.cuesTidy(this.cut));
	}

	/** Asks for tidier wording for line `line` (its id). */
	async suggest(line: number): Promise<CuesOutcome | null> {
		if (this.suggesting) return null;
		this.suggesting = true;
		this.refusal = null;
		await this.flush?.();
		this.say('Making a wording suggestion. This can take a few minutes.');
		const got = await this.#source.cuesSuggest(this.cut, line);
		this.suggesting = false;
		if (got.status === 'error') {
			this.refusal = describeError(got.error);
			this.say(this.refusal);
			return null;
		}
		return this.#done(got.data);
	}

	/** Stops the suggestion being made. */
	async stop(): Promise<void> {
		await this.#source.cuesSuggestStop();
	}

	clear() {
		this.refusal = null;
	}
}

/** The app's one Lines and timings panel. */
export const cues = new CuesFlow();
