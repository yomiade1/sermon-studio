/**
 * The recording details sheet: the seven details 1.1.1 keeps, and the
 * details Sermon Studio heard in the recording.
 *
 * A heard detail is a suggestion. "Use this detail" puts it in its field;
 * nothing is saved until Save, and only then does the core record that the
 * detail was heard and chosen. Cancel or Escape keeps what was saved.
 */
import {
	commands,
	type DetailField,
	type Details,
	type Heard,
	type LibraryError
} from '../shell/bridge';

/** The commands the sheet uses; tests pass their own. */
export interface DetailsCommands {
	detailsGet: typeof commands.detailsGet;
	detailsSet: typeof commands.detailsSet;
}

/** Each detail's name, as the 1.1.1 help centre says it. */
export const FIELD_LABELS: Record<DetailField, string> = {
	title: 'Title',
	church: 'Church',
	preacher: 'Preacher',
	serviceDate: 'Date of the service',
	passage: 'Bible passage',
	series: 'Sermon series',
	topics: 'Topics'
};

/** The order the fields are shown in. */
export const FIELDS: readonly DetailField[] = [
	'title',
	'preacher',
	'serviceDate',
	'passage',
	'series',
	'church',
	'topics'
];

export const EMPTY_DETAILS: Details = {
	title: '',
	church: '',
	preacher: '',
	serviceDate: '',
	passage: '',
	series: '',
	topics: ''
};

/** The most characters a detail may have, as 1.1.1. */
export const MAX_CHARS = 200;

function words(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

export class DetailsFlow {
	open = $state(false);
	/** The sermon whose details are shown. */
	id: string | null = $state(null);
	loading = $state(false);
	saving = $state(false);
	draft: Details = $state({ ...EMPTY_DETAILS });
	heard: Heard[] = $state.raw([]);
	/** Heard details the person chose, by id. */
	used: number[] = $state([]);
	/** What the last "Use this detail" will do, in words. */
	choice = $state('');
	/** Why the details could not be read or saved. */
	problem: string | null = $state(null);
	/** A missing date, shown at the field. */
	dateError: string | null = $state(null);

	#source: DetailsCommands;

	constructor(source: DetailsCommands = commands) {
		this.#source = source;
	}

	/** Opens the sheet for `id` and reads its details. */
	async show(id: string): Promise<void> {
		this.id = id;
		this.open = true;
		this.loading = true;
		this.problem = null;
		this.dateError = null;
		this.choice = '';
		this.used = [];
		this.heard = [];
		this.draft = { ...EMPTY_DETAILS };
		const got = await this.#source.detailsGet(id);
		if (this.id !== id) return;
		this.loading = false;
		if (got.status === 'error') {
			this.problem = `The details could not be read. ${words(got.error)}`;
			return;
		}
		this.draft = { ...got.data.details };
		this.heard = got.data.heard;
	}

	/** Puts a heard detail in its field. It is saved only with Save. */
	use(item: Heard): void {
		this.draft[item.field] = item.value;
		if (!this.used.includes(item.id)) this.used = [...this.used, item.id];
		this.choice = `${FIELD_LABELS[item.field]} will be “${item.value}” when you save.`;
	}

	/** Whether a heard detail is in its field now. */
	inUse(item: Heard): boolean {
		return this.used.includes(item.id) && this.draft[item.field] === item.value;
	}

	/** Saves. Returns whether the sheet can close. */
	async save(): Promise<boolean> {
		const id = this.id;
		if (!id || this.loading) return false;
		this.dateError = this.draft.serviceDate.trim() ? null : 'Enter the date of the service.';
		if (this.dateError) return false;
		this.saving = true;
		// Only the heard details still in their fields count as chosen.
		const chosen = this.heard.filter((h) => this.inUse(h)).map((h) => h.id);
		const saved = await this.#source.detailsSet(id, { ...this.draft }, chosen);
		this.saving = false;
		if (saved.status === 'error') {
			this.problem = `The details were not saved. ${words(saved.error)}`;
			return false;
		}
		this.problem = null;
		this.open = false;
		return true;
	}

	close(): void {
		this.open = false;
	}
}

/** The one details sheet the app shows. */
export const details = new DetailsFlow();
