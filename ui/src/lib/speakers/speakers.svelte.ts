/**
 * Speakers: who is speaking in the recording, beside the transcript (1.1.1
 * "Check who is speaking"). How many speakers and Guess; the speakers with
 * Add and Rename; the parts table with Add a part, Remove, Listen (Alt+P)
 * and each part's times, speaker, talking over and checked; and who the
 * preacher is.
 *
 * Every change goes to the core, which saves it at once as one undo step on
 * the sermon's history (the transcript's Undo reverses it too) and answers
 * with the speakers as they now are.
 */
import { commands } from '../shell/bridge';
import type { SpeakersCommands } from './fake';
import type { PartView, SpeakerChange, SpeakerError, SpeakersView } from './types';

export type { PartView, SpeakersView, SpeakersCommands };

/** Parts shown at once in the table. */
export const PAGE_SIZE = 20;

function words(error: SpeakerError): string {
	switch (error.kind) {
		case 'inUse':
			return 'This library is open in another Sermon Studio window. Close that one first.';
		case 'stopped':
			return 'The guess was stopped. Nothing was changed.';
		default:
			return error.message;
	}
}

/** Which parts the table shows. */
export type Showing = 'sermon' | 'service';

export class SpeakersFlow {
	project = $state('');
	cut = $state('');
	view: SpeakersView | null = $state.raw(null);
	loading = $state(false);
	/** Why the speakers could not be read. */
	problem: string | null = $state(null);
	/** Why the last change was not made, and where. */
	refusal: { at: string; message: string } | null = $state(null);
	/** What the last change did, for the live region. */
	message = $state('');
	busy = $state(false);
	/** A guess is running. */
	guessing = $state(false);
	/** How many speakers to guess. */
	count = $state(2);
	/** The parts of this sermon only, or of the whole service. */
	showing: Showing = $state('sermon');
	/** The page of the table, from 0. */
	page = $state(0);
	/**
	 * What to focus once the panel has drawn: a part's id (`part:3`), a
	 * speaker's key (`speaker:speaker_1`), or `heading`. The panel clears it.
	 */
	focus: string | null = $state(null);

	#source: SpeakersCommands;

	constructor(source: SpeakersCommands = commands) {
		this.#source = source;
	}

	/** The parts the table can show, in time order. */
	get parts(): PartView[] {
		const view = this.view;
		if (!view) return [];
		if (this.showing === 'service') return view.parts;
		return view.parts.filter((p) => p.endMs > view.sermonStartMs && p.startMs < view.sermonEndMs);
	}

	get pages(): number {
		return Math.max(1, Math.ceil(this.parts.length / PAGE_SIZE));
	}

	/** The parts on the page shown. */
	get shown(): PartView[] {
		const page = Math.min(this.page, this.pages - 1);
		return this.parts.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE);
	}

	/** Reads the speakers of sermon `cut` of recording `project`. */
	async load(project: string, cut: string): Promise<void> {
		const same = this.project === project && this.cut === cut;
		this.project = project;
		this.cut = cut;
		this.loading = true;
		this.problem = null;
		this.refusal = null;
		if (!same) this.page = 0;
		const got = await this.#source.speakersGet(project, cut);
		if (this.project !== project || this.cut !== cut) return;
		this.loading = false;
		if (got.status === 'error') {
			this.problem = `The speakers could not be read. ${words(got.error)}`;
			return;
		}
		this.view = got.data;
		if (!same && this.view.parts.length && !this.parts.length) this.showing = 'service';
	}

	/** Shows this sermon's parts or the whole service's, from the first page. */
	setShowing(showing: Showing): void {
		this.showing = showing;
		this.page = 0;
	}

	/** Moves to page `page` of the table. */
	goToPage(page: number): void {
		this.page = Math.max(0, Math.min(page, this.pages - 1));
	}

	/** Brings part `id` onto the page shown, showing the whole service if it must. */
	#reveal(id: number): void {
		let at = this.parts.findIndex((p) => p.id === id);
		if (at < 0 && this.showing === 'sermon') {
			this.showing = 'service';
			at = this.parts.findIndex((p) => p.id === id);
		}
		if (at >= 0) this.page = Math.floor(at / PAGE_SIZE);
	}

	/**
	 * Sends `change`; `at` names where a refusal is shown (`part:3`,
	 * `speaker:speaker_1`, `new-speaker`, `preacher`, `table`).
	 */
	async change(change: SpeakerChange, at: string): Promise<boolean> {
		if (this.busy || this.guessing) return false;
		this.busy = true;
		this.refusal = null;
		const got = await this.#source.speakersChange(this.project, this.cut, change);
		this.busy = false;
		if (got.status === 'error') {
			const message = words(got.error);
			this.refusal = { at, message };
			this.message = message;
			return false;
		}
		this.view = got.data.view;
		this.message = got.data.message;
		const focus = got.data.focus;
		if (change.change === 'addPart' && focus !== null) {
			this.#reveal(Number(focus));
			this.focus = `part:${focus}`;
		} else if (change.change === 'addSpeaker' && focus !== null) {
			this.focus = `speaker:${focus}`;
		} else if (change.change === 'removePart') {
			this.goToPage(this.page);
			this.focus = 'table';
		}
		return true;
	}

	/** Undoes the sermon's latest step. */
	async undo(): Promise<void> {
		if (this.busy || this.guessing) return;
		this.busy = true;
		const got = await this.#source.speakersUndo(this.project, this.cut);
		this.busy = false;
		this.refusal = null;
		if (got.status === 'error') {
			this.message = words(got.error);
			return;
		}
		this.view = got.data.view;
		this.message = got.data.message;
		this.goToPage(this.page);
	}

	/** Guesses who is speaking with `count` speakers, replacing every speaker and part. */
	async guess(): Promise<void> {
		if (this.busy || this.guessing) return;
		this.guessing = true;
		this.refusal = null;
		this.message = 'Listening… This can take a minute for a long service.';
		const got = await this.#source.speakersGuess(this.project, this.cut, this.count);
		this.guessing = false;
		if (got.status === 'error') {
			const message = words(got.error);
			this.message = message;
			if (got.error.kind !== 'stopped') this.refusal = { at: 'guess', message };
			return;
		}
		this.view = got.data.view;
		this.message = got.data.message;
		this.page = 0;
		this.showing = this.parts.length || !got.data.view.parts.length ? this.showing : 'service';
	}

	/** Stops the guess; nothing changes. */
	async stop(): Promise<void> {
		this.message = 'Stopping…';
		await this.#source.speakersGuessStop();
	}
}

/** The app's one Speakers panel. */
export const speakers = new SpeakersFlow();
