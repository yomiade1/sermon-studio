/**
 * An import as the interface holds it: the recordings the core is checking,
 * the details the person gives them, and the two endings.
 *
 * Every way in leads here. The Import button, Ctrl+O and the command
 * palette open the sheet empty, to choose files or a folder; the core opens
 * the Windows picker. Recordings dropped on the window arrive from the core
 * as an `importOffered` event with the recordings already listed. Either
 * way the core then checks each one (`importCheck`), reporting each with
 * `importProgress`, and the sheet fills in as they come.
 *
 * The interface never sees a path: only file names, and what the core
 * found.
 */
import { SvelteSet } from 'svelte/reactivity';
import {
	commands,
	events,
	type ImportBatch_Serialize,
	type ImportDefaults,
	type ImportDone,
	type ImportItem_Serialize,
	type ImportRequest,
	type ImportSource,
	type LibraryError,
	type Speed
} from '../shell/bridge';
import { isDate, startingDate, type DateFrom } from './dates';

export type Batch = ImportBatch_Serialize;
export type Item = ImportItem_Serialize;
export { isDate, localDate, startingDate, type DateFrom } from './dates';

/** The commands an import uses; tests pass their own. */
export interface ImportCommands {
	importDefaults: typeof commands.importDefaults;
	importChoose: typeof commands.importChoose;
	importCheck: typeof commands.importCheck;
	importCancel: typeof commands.importCancel;
	importStart: typeof commands.importStart;
}

export const SPEEDS: readonly { value: Speed; label: string }[] = [
	{ value: 'faster', label: 'Faster' },
	{ value: 'balanced', label: 'Balanced' },
	{ value: 'mostAccurate', label: 'Most accurate' }
];

/** What the person can do with a recording, by what the core found. */
export function usable(item: Item): boolean {
	return item.state === 'ready';
}

/** The words for a core error. */
export function describe(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

/** The id of a field in the sheet: `import-title-3`, `import-preacher`. */
export function fieldId(name: string, item?: number): string {
	return item === undefined ? `import-${name}` : `import-${name}-${item}`;
}

/** A field's problem, keyed by the field's id. */
export type Problems = Record<string, string>;

const MAX_CHARS = 200;

export class ImportFlow {
	/** The sheet is open. */
	open = $state(false);
	/** The recordings, once chosen or dropped. */
	batch: Batch | null = $state(null);
	items: Item[] = $state([]);
	/** The core is reading the recordings. */
	checking = $state(false);
	/** The Windows picker is open. */
	choosing = $state(false);
	/** Adding is under way. */
	adding = $state(false);
	/** A problem from the core, for the note at the top of the sheet. */
	problem = $state('');
	/** Something is being dragged over the window. */
	dragging = $state(false);

	defaults: ImportDefaults | null = $state(null);
	preacher = $state('');
	church = $state('');
	passage = $state('');
	language = $state('en');
	speed: Speed = $state('balanced');
	titles: Record<number, string> = $state({});
	dates: Record<number, string> = $state({});
	dateFrom: Record<number, DateFrom> = $state({});
	/** Recordings the person left out of this import. */
	left = new SvelteSet<number>();
	/** Field problems after Start was pressed. */
	problems: Problems = $state({});

	#source: ImportCommands;
	/** The batch every answer must belong to; older answers are dropped. */
	#current = 0;

	constructor(source: ImportCommands = commands) {
		this.#source = source;
	}

	/** Recordings that are checked, ready and not left out. */
	get chosen(): Item[] {
		return this.items.filter((i) => usable(i) && !this.left.has(i.id));
	}

	/** Recordings that may be added: ready, or still being checked. */
	get candidates(): Item[] {
		return this.items.filter((i) => (usable(i) || i.state === 'checking') && !this.left.has(i.id));
	}

	/** Recordings still to show: everything not left out. */
	get shown(): Item[] {
		return this.items.filter((i) => !this.left.has(i.id));
	}

	get checkedCount(): number {
		return this.items.filter((i) => i.state !== 'checking').length;
	}

	/** Opens the sheet with no recordings yet: the person chooses them. */
	async start(): Promise<void> {
		if (this.open) return;
		this.#reset();
		this.open = true;
		await this.#loadDefaults();
	}

	/** Opens the sheet for recordings the core already holds (a drop). */
	async offer(batch: Batch): Promise<void> {
		if (this.open && this.batch && this.batch.id !== batch.id) this.#drop();
		if (!this.open) {
			this.#reset();
			this.open = true;
		}
		const defaults = this.#loadDefaults();
		this.#take(batch);
		await defaults;
		await this.#check(batch.id);
	}

	/** Asks the core for the Windows picker, then checks what was chosen. */
	async choose(kind: ImportSource): Promise<void> {
		if (this.choosing) return;
		this.choosing = true;
		this.problem = '';
		try {
			const result = await this.#source.importChoose(kind);
			if (result.status === 'error') {
				this.problem = describe(result.error);
				return;
			}
			if (!result.data) return;
			this.#drop();
			this.#take(result.data);
		} finally {
			this.choosing = false;
		}
		if (this.batch) await this.#check(this.batch.id);
	}

	/** An `importProgress` event: one recording is checked. */
	progress(batch: number, item: Item): void {
		if (batch !== this.#current) return;
		this.items = this.items.map((i) => (i.id === item.id ? item : i));
	}

	/** Leaves a recording out, or puts it back in. */
	leaveOut(id: number, out: boolean): void {
		if (out) this.left.add(id);
		else this.left.delete(id);
	}

	/** Checks the details; returns the field problems, empty when all is well. */
	validate(): Problems {
		const problems: Problems = {};
		for (const item of this.chosen) {
			const title = (this.titles[item.id] ?? '').trim();
			const date = (this.dates[item.id] ?? '').trim();
			if (!title) problems[fieldId('title', item.id)] = 'Enter the sermon title';
			else if ([...title].length > MAX_CHARS)
				problems[fieldId('title', item.id)] = 'The title must be 200 characters or fewer';
			if (!date) problems[fieldId('date', item.id)] = 'Enter the date of the service';
			else if (!isDate(date))
				problems[fieldId('date', item.id)] = 'Enter a real date, for example 29 November 2026';
		}
		for (const [key, value] of [
			['preacher', this.preacher],
			['church', this.church],
			['passage', this.passage]
		] as const) {
			if ([...value.trim()].length > MAX_CHARS)
				problems[fieldId(key)] = 'This must be 200 characters or fewer';
		}
		return problems;
	}

	/** What to send for the chosen recordings. */
	request(process: boolean): ImportRequest | null {
		if (!this.batch) return null;
		const single = this.chosen.length === 1;
		return {
			batch: this.batch.id,
			items: this.chosen.map((i) => ({
				id: i.id,
				title: (this.titles[i.id] ?? '').trim(),
				serviceDate: (this.dates[i.id] ?? '').trim(),
				passage: single ? this.passage.trim() : ''
			})),
			preacher: this.preacher.trim(),
			church: this.church.trim(),
			recognition: { language: this.language, speed: this.speed },
			process
		};
	}

	/**
	 * Adds the chosen recordings. Returns what was added, or `null` when the
	 * details need fixing or the core refused (`problems` or `problem` say
	 * why).
	 */
	async finish(process: boolean): Promise<ImportDone | null> {
		if (this.adding || this.checking) return null;
		this.problems = this.validate();
		if (Object.keys(this.problems).length > 0) return null;
		const request = this.request(process);
		if (!request || request.items.length === 0) {
			this.problem = 'Choose at least one recording that can be added.';
			return null;
		}
		this.adding = true;
		this.problem = '';
		try {
			const result = await this.#source.importStart(request);
			if (result.status === 'error') {
				this.problem = describe(result.error);
				return null;
			}
			this.#current = 0;
			this.batch = null;
			this.open = false;
			return result.data;
		} finally {
			this.adding = false;
		}
	}

	/** Closes the sheet; nothing is added. */
	close(): void {
		this.#drop();
		this.open = false;
	}

	#reset(): void {
		// Read the remembered details again: the last import may have changed them.
		this.defaults = null;
		this.preacher = '';
		this.church = '';
		this.batch = null;
		this.items = [];
		this.titles = {};
		this.dates = {};
		this.dateFrom = {};
		this.left.clear();
		this.problems = {};
		this.problem = '';
		this.passage = '';
		this.checking = false;
		this.#current = 0;
	}

	/** Lets the core forget the current batch. */
	#drop(): void {
		const id = this.batch?.id;
		this.#current = 0;
		this.batch = null;
		this.items = [];
		this.left.clear();
		this.problems = {};
		this.checking = false;
		if (id !== undefined) void this.#source.importCancel(id).catch(() => {});
	}

	#take(batch: Batch): void {
		this.batch = batch;
		this.#current = batch.id;
		this.items = batch.items;
		const titles: Record<number, string> = {};
		const dates: Record<number, string> = {};
		const from: Record<number, DateFrom> = {};
		for (const item of batch.items) {
			titles[item.id] = item.title;
			[dates[item.id], from[item.id]] = startingDate(item);
		}
		this.titles = titles;
		this.dates = dates;
		this.dateFrom = from;
		this.problems = {};
	}

	async #check(id: number): Promise<void> {
		this.checking = true;
		try {
			const result = await this.#source.importCheck(id);
			if (id !== this.#current) return;
			if (result.status === 'error') {
				this.problem = describe(result.error);
				return;
			}
			this.items = result.data.items;
		} finally {
			if (id === this.#current) this.checking = false;
		}
	}

	async #loadDefaults(): Promise<void> {
		if (this.defaults) return;
		const result = await this.#source.importDefaults();
		if (result.status === 'error') return;
		this.defaults = result.data;
		this.preacher ||= result.data.preacher;
		this.church ||= result.data.church;
		this.language = result.data.language;
		this.speed = result.data.speed;
	}
}

/** The one import the app has. */
export const importer = new ImportFlow();

/**
 * Follows the core's import events: recordings dropped on the window open
 * the sheet, each checked recording updates it, and a drag over the window
 * shows where to drop. Returns a function that stops.
 */
export async function followImports(flow: ImportFlow = importer): Promise<() => void> {
	const stops = await Promise.all([
		events.importOffered.listen((e) => void flow.offer(e.payload.batch)),
		events.importProgress.listen((e) => flow.progress(e.payload.batch, e.payload.item)),
		events.importDragging.listen((e) => {
			flow.dragging = e.payload.over;
		})
	]);
	return () => stops.forEach((stop) => stop());
}
