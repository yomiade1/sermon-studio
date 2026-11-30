/**
 * Names and words, beside the transcript (1.1.1's "Names and words"
 * dialog, as a side panel): the sermon's word lists and the library's Added
 * words, Add common Bible names, the speech-model hint, the corrections
 * table and its policy, Show what would change, Apply approved corrections
 * and Undo last corrections, and importing and exporting a list.
 *
 * Every change goes to the core at once and saves only its own row; the
 * core answers with the whole view, which replaces the old one. Removing a
 * word or a correction and importing a list each offer Undo in a toast.
 * Applying corrections shows what will change first and asks; it changes
 * the corrected words only, as one step of the transcript's Undo.
 */
import { commands, type LibraryError } from '../shell/bridge';
import type {
	CorrectionPolicy,
	CorrectionPreview,
	CorrectionView,
	EditOutcome_Serialize as EditOutcome,
	VocabularyView,
	WordListKind
} from '../bindings';
import { toast } from '../components/toasts.svelte';
import { plural } from '../transcript/model';
import type { VocabularyCommands } from './fake';

export type { VocabularyCommands };

function words(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

/** What the panel tells the Transcript page. */
export interface VocabularyHooks {
	/** Saves typing still on its way, before corrections change lines. */
	beforeChange?: () => Promise<void>;
	/** Lines Apply or Undo changed, and the undo history. */
	onLines?: (outcome: EditOutcome) => void;
	/** The words the spelling check knows changed. */
	onWords?: () => void;
}

/** A correction's words for people: "Habakuk → Habakkuk". */
export function correctionName(c: Pick<CorrectionView, 'find' | 'replace'>): string {
	return `${c.find} → ${c.replace || '(nothing)'}`;
}

export class VocabularyFlow {
	cut: number | null = $state(null);
	view: VocabularyView | null = $state.raw(null);
	/** Why Names and words could not be read. */
	problem: string | null = $state(null);
	/** Why the last change was not made, shown in the panel. */
	refusal: string | null = $state(null);
	/** What the last change did, for the live region. */
	message = $state('');
	busy = $state(false);
	/** The list being shown. */
	list: WordListKind = $state('church');
	/** Show what would change: null when closed, else each correction's lines. */
	preview: CorrectionPreview[] | null = $state.raw(null);
	/** Apply approved corrections is asking first: what it will change. */
	confirming: CorrectionPreview[] | null = $state.raw(null);
	hooks: VocabularyHooks = {};

	#source: VocabularyCommands;
	#read = 0;

	constructor(source: VocabularyCommands = commands) {
		this.#source = source;
	}

	/** The list shown and its terms. */
	get shown() {
		return this.view?.lists.find((l) => l.kind === this.list) ?? null;
	}

	/** Reads Names and words for the sermon whose section `cut` is open. */
	async load(cut: number): Promise<void> {
		const mine = ++this.#read;
		if (this.cut !== cut) {
			this.view = null;
			this.preview = null;
			this.confirming = null;
		}
		this.cut = cut;
		this.problem = null;
		const got = await this.#source.vocabularyGet(cut);
		if (mine !== this.#read) return;
		if (got.status === 'error') {
			this.problem = `Names and words could not be read. ${words(got.error)}`;
			return;
		}
		this.view = got.data;
	}

	/** Runs one change; the answer replaces the view. Returns whether it was made. */
	async #change(
		run: (cut: number) => ReturnType<VocabularyCommands['vocabularyGet']>,
		done: string,
		options: { words?: boolean } = {}
	): Promise<boolean> {
		if (this.cut === null || this.busy) return false;
		this.busy = true;
		this.refusal = null;
		const got = await run(this.cut);
		this.busy = false;
		if (got.status === 'error') {
			this.refusal = words(got.error);
			this.message = this.refusal;
			return false;
		}
		this.view = got.data;
		this.message = done;
		if (this.preview) void this.showPreview(true);
		if (options.words) this.hooks.onWords?.();
		return true;
	}

	/** Adds `term` to the list shown. */
	addTerm(term: string): Promise<boolean> {
		const list = this.list;
		const name = this.shown?.name ?? 'the list';
		return this.#change(
			(cut) => this.#source.vocabularyAddTerm(cut, list, term),
			`Added “${term.trim()}” to ${name}.`,
			{ words: true }
		);
	}

	/** Takes `term` out of the list shown, with Undo in a toast. */
	async removeTerm(term: string): Promise<boolean> {
		const list = this.list;
		const name = this.shown?.name ?? 'the list';
		const done = await this.#change(
			(cut) => this.#source.vocabularyRemoveTerm(cut, list, term),
			`Removed “${term}” from ${name}.`,
			{ words: true }
		);
		if (done)
			toast(`Removed “${term}” from ${name}.`, {
				action: {
					label: 'Undo',
					run: () =>
						void this.#change(
							(cut) => this.#source.vocabularyAddTerm(cut, list, term),
							`Put “${term}” back in ${name}.`,
							{ words: true }
						)
				}
			});
		return done;
	}

	/** Add common Bible names, to Bible names. */
	async addBibleNames(): Promise<boolean> {
		const before = this.view?.lists.find((l) => l.kind === 'bible')?.terms.length ?? 0;
		const done = await this.#change(
			(cut) => this.#source.vocabularyAddBibleNames(cut),
			'Added the common Bible names.',
			{ words: true }
		);
		if (done) {
			const after = this.view?.lists.find((l) => l.kind === 'bible')?.terms.length ?? 0;
			this.message =
				after === before
					? 'Bible names already has the common Bible names.'
					: `Added ${plural(after - before, 'common Bible name')} to Bible names.`;
		}
		return done;
	}

	/** Switches the speech-model hint. */
	setHints(on: boolean): Promise<boolean> {
		return this.#change(
			(cut) => this.#source.vocabularySetOptions(cut, on, null),
			on
				? 'The speech model will be helped with these words next time.'
				: 'The speech model will not be given these words.'
		);
	}

	/** Only suggest corrections, or let the person apply the approved ones. */
	setPolicy(policy: CorrectionPolicy): Promise<boolean> {
		return this.#change(
			(cut) => this.#source.vocabularySetOptions(cut, null, policy),
			policy === 'approved'
				? 'Approved corrections can be applied.'
				: 'Corrections are only suggested.'
		);
	}

	/** Adds a correction (not approved yet). */
	addCorrection(find: string, replace: string): Promise<boolean> {
		const c: CorrectionView = {
			id: '',
			find,
			replace,
			approved: false,
			matchCase: false,
			wholeWord: true
		};
		return this.#change(
			(cut) => this.#source.vocabularySetCorrection(cut, c),
			`Added the correction ${correctionName(c)}.`
		);
	}

	/** Changes one correction, in its place. */
	setCorrection(c: CorrectionView): Promise<boolean> {
		return this.#change(
			(cut) => this.#source.vocabularySetCorrection(cut, c),
			`Saved the correction ${correctionName(c)}.`
		);
	}

	/** Removes a correction, with Undo in a toast. */
	async removeCorrection(c: CorrectionView): Promise<boolean> {
		const done = await this.#change(
			(cut) => this.#source.vocabularyRemoveCorrection(cut, c.id),
			`Removed the correction ${correctionName(c)}.`
		);
		if (done)
			toast(`Removed the correction ${correctionName(c)}.`, {
				action: {
					label: 'Undo',
					run: () =>
						void this.#change(
							(cut) => this.#source.vocabularySetCorrection(cut, c),
							`Put back the correction ${correctionName(c)}.`
						)
				}
			});
		return done;
	}

	/** Show what would change (or keeps it up to date): every correction that matches. */
	async showPreview(keepOpen = false): Promise<void> {
		if (this.cut === null) return;
		if (this.preview && !keepOpen) {
			this.preview = null;
			return;
		}
		await this.hooks.beforeChange?.();
		const got = await this.#source.vocabularyPreview(this.cut, false);
		if (got.status === 'error') {
			this.refusal = words(got.error);
			return;
		}
		this.preview = got.data;
		if (!keepOpen) {
			const lines = got.data.reduce((n, c) => n + c.lines.length, 0);
			this.message =
				got.data.length === 0
					? 'Nothing would change.'
					: `${plural(got.data.length, 'correction')} would change ${plural(lines, 'line')}.`;
		}
	}

	/** Apply approved corrections, first step: what it will change, to ask. */
	async startApply(): Promise<void> {
		if (this.cut === null || this.busy) return;
		this.refusal = null;
		await this.hooks.beforeChange?.();
		const got = await this.#source.vocabularyPreview(this.cut, true);
		if (got.status === 'error') {
			this.refusal = words(got.error);
			return;
		}
		if (got.data.length === 0) {
			this.message = 'There are no corrections to apply. Approve the corrections you want first.';
			this.refusal = this.message;
			return;
		}
		this.confirming = got.data;
	}

	cancelApply(): void {
		this.confirming = null;
	}

	/** Applies the approved corrections: one step the transcript's Undo also reverses. */
	async apply(): Promise<boolean> {
		if (this.cut === null || this.busy) return false;
		this.busy = true;
		this.refusal = null;
		await this.hooks.beforeChange?.();
		const got = await this.#source.vocabularyApply(this.cut);
		this.busy = false;
		this.confirming = null;
		if (got.status === 'error') {
			this.refusal = words(got.error);
			this.message = this.refusal;
			return false;
		}
		this.view = got.data.view;
		const n = got.data.outcome.lines.length;
		this.message =
			n === 0
				? 'Nothing was changed.'
				: `Applied the approved corrections. ${plural(n, 'line')} changed.`;
		this.hooks.onLines?.(got.data.outcome);
		if (this.preview) await this.showPreview(true);
		return true;
	}

	/** Undo last corrections, while they are the latest change. */
	async undo(): Promise<boolean> {
		if (this.cut === null || this.busy) return false;
		this.busy = true;
		this.refusal = null;
		await this.hooks.beforeChange?.();
		const got = await this.#source.vocabularyUndo(this.cut);
		this.busy = false;
		if (got.status === 'error') {
			this.refusal = words(got.error);
			this.message = this.refusal;
			return false;
		}
		this.view = got.data.view;
		this.message = `Undid the last corrections. ${plural(got.data.outcome.lines.length, 'line')} changed back.`;
		this.hooks.onLines?.(got.data.outcome);
		if (this.preview) await this.showPreview(true);
		return true;
	}

	/** Import a list…: replaces this sermon's Names and words, with Undo in a toast. */
	async importList(): Promise<boolean> {
		if (this.cut === null || this.busy) return false;
		this.busy = true;
		this.refusal = null;
		const got = await this.#source.vocabularyImport(this.cut);
		this.busy = false;
		if (got.status === 'error') {
			this.refusal = `The list was not imported. ${words(got.error)}`;
			this.message = this.refusal;
			return false;
		}
		if (!got.data) return false;
		this.view = got.data.view;
		this.preview = null;
		this.hooks.onWords?.();
		const said = `Imported ${got.data.fileName}. Approve its corrections again before applying them.`;
		this.message = said;
		toast(said, {
			action: {
				label: 'Undo',
				run: () =>
					void this.#change(
						(cut) => this.#source.vocabularyUndoImport(cut),
						'Names and words are back as they were before the import.',
						{ words: true }
					)
			}
		});
		return true;
	}

	/** Export this list…: the core asks where. */
	async exportList(): Promise<boolean> {
		if (this.cut === null || this.busy) return false;
		this.busy = true;
		this.refusal = null;
		const got = await this.#source.vocabularyExport(this.cut);
		this.busy = false;
		if (got.status === 'error') {
			this.refusal = `The list was not exported. ${words(got.error)}`;
			this.message = this.refusal;
			return false;
		}
		if (!got.data) return false;
		this.message = `Saved the list as ${got.data}.`;
		toast(this.message);
		return true;
	}
}

/** The app's one Names and words panel. */
export const vocabulary = new VocabularyFlow();

/** Asks the Transcript page to open Names and words (the command palette). */
class PanelRequests {
	/** Asked, and not opened yet. */
	pending = $state(false);

	open(): void {
		this.pending = true;
	}

	/** Whether it was asked; the asking is then done. */
	take(): boolean {
		const asked = this.pending;
		this.pending = false;
		return asked;
	}
}

export const vocabularyRequests = new PanelRequests();
