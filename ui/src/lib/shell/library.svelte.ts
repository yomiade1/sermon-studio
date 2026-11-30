/**
 * The Library list as the interface holds it: the filter, the search words,
 * the order, the rows read so far, the counts for the sidebar, the Next up
 * card and the rows chosen for an action.
 *
 * The first page is small so it shows at once; the rest follow in larger
 * pages, one per task, so the page stays responsive. A new filter, search or
 * order starts a new read and every answer to an older one is dropped. Typing
 * in the search box waits a moment before reading, so each keystroke does not
 * start a read of its own.
 *
 * Actions apply only to rows that are shown: a row chosen before a search
 * that hides it is not removed (1.1.1 acted on hidden rows too).
 */
import { SvelteSet } from 'svelte/reactivity';
import { toast } from '../components/toasts.svelte';
import {
	commands,
	events,
	type LibraryCounts,
	type LibraryError,
	type LibraryFilter,
	type LibraryItem_Serialize,
	type LibraryLine,
	type LibrarySort,
	type NextUp_Serialize
} from './bridge';

/** A row as the core sends it. */
export type Row = LibraryItem_Serialize;
/** What a row's menu can do. */
export type RowAction = 'open' | 'folder' | 'choose' | 'remove' | 'restore';
export type NextUp = NextUp_Serialize;

/** Rows in the first page: enough to fill a tall window. */
export const FIRST_PAGE = 60;
/** Rows in each page after the first. */
export const NEXT_PAGE = 500;
/** How long typing must pause before the list is searched, in milliseconds. */
export const SEARCH_WAIT = 150;

export const FILTER_TITLES: Record<LibraryFilter, string> = {
	all: 'All sermons',
	needsYou: 'Needs you',
	working: 'Working',
	published: 'Published',
	removed: 'Recently removed'
};

export const SORT_OPTIONS: readonly { value: LibrarySort; label: string }[] = [
	{ value: 'newest', label: 'Newest first' },
	{ value: 'oldest', label: 'Oldest first' },
	{ value: 'changed', label: 'Recently changed' },
	{ value: 'title', label: 'Title, A to Z' }
];

/**
 * Whether rows sit under month headings: in the date orders, except in
 * Recently removed, which is always most recently removed first.
 */
export function groupsByMonth(sort: LibrarySort, filter: LibraryFilter = 'all'): boolean {
	return filter !== 'removed' && (sort === 'newest' || sort === 'oldest');
}

/** What Recently removed says in place of the order. */
export const REMOVED_ORDER = 'Most recently removed first';

/** The commands the list uses; tests pass their own. */
export interface LibrarySource {
	libraryList: typeof commands.libraryList;
	libraryCount: typeof commands.libraryCount;
	libraryNextUp: typeof commands.libraryNextUp;
	projectRemove: typeof commands.projectRemove;
	projectRestore: typeof commands.projectRestore;
}

const nextTask = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** "“Grace in the storm”" for one sermon, "3 sermons" for more. */
function naming(rows: readonly Row[]): string {
	return rows.length === 1 ? `“${rows[0].title}”` : `${rows.length} sermons`;
}

export class LibraryView {
	filter: LibraryFilter = $state('all');
	/** The words in the search box. */
	query = $state('');
	/** The words the rows were read for. */
	shownQuery = $state('');
	sort: LibrarySort = $state('newest');
	/** The order the rows were read in. */
	shownSort: LibrarySort = $state('newest');
	/** The part of the Library the rows were read for. */
	shownFilter: LibraryFilter = $state('all');
	items: Row[] = $state.raw([]);
	/** How many rows the whole list has. */
	total = $state(0);
	/** The words are in nearly every transcript, so only titles and details were searched. */
	linesSkipped = $state(false);
	/** Every page has been read. */
	complete = $state(false);
	/** The first page has arrived. */
	loaded = $state(false);
	error: LibraryError | null = $state.raw(null);
	counts: LibraryCounts | null = $state.raw(null);
	nextUp: NextUp | null = $state.raw(null);
	/** Choosing rows for an action, with tick boxes. */
	selecting = $state(false);
	/** Ids of the rows chosen. Only those still shown are acted on. */
	readonly selected = new SvelteSet<string>();

	#source: LibrarySource;
	#read = 0;
	#timer: ReturnType<typeof setTimeout> | undefined;
	#sequence = 0;

	constructor(source: LibrarySource = commands) {
		this.#source = source;
	}

	/** The chosen rows that are shown now, in list order. */
	get chosen(): Row[] {
		if (this.selected.size === 0) return [];
		return this.items.filter((i) => this.selected.has(i.id));
	}

	/** Shows one part of the Library. Leaves choosing rows. */
	setFilter(filter: LibraryFilter): Promise<void> {
		this.filter = filter;
		this.stopSelecting();
		return this.reload();
	}

	setSort(sort: LibrarySort): Promise<void> {
		this.sort = sort;
		return this.reload();
	}

	/** The search box changed: read again once typing pauses. */
	search(query: string): void {
		this.query = query;
		clearTimeout(this.#timer);
		this.#timer = setTimeout(() => void this.reload(), SEARCH_WAIT);
	}

	/**
	 * Reads the list from the start, dropping any read still running. Returns
	 * once the first page is in; the rest follow (see `rest`).
	 */
	async reload(): Promise<void> {
		clearTimeout(this.#timer);
		const read = ++this.#read;
		const { filter, query, sort } = this;
		const first = await this.#source.libraryList(filter, query, sort, null, FIRST_PAGE);
		if (read !== this.#read) return;
		if (first.status === 'error') {
			this.error = first.error;
			this.loaded = true;
			return;
		}
		this.error = null;
		this.items = first.data.items;
		this.total = first.data.total;
		this.linesSkipped = first.data.linesSkipped;
		this.shownQuery = query;
		this.shownSort = sort;
		this.shownFilter = filter;
		this.loaded = true;
		this.#seen(first.data.sequence);
		this.complete = first.data.next === null;
		this.rest = this.#readRest(read, filter, query, sort, first.data.next);
	}

	/** Finishes when the read started by the last `reload` has every page. */
	rest: Promise<void> = Promise.resolve();

	async #readRest(
		read: number,
		filter: LibraryFilter,
		query: string,
		sort: LibrarySort,
		after: string | null
	): Promise<void> {
		let next = after;
		while (next !== null) {
			await nextTask();
			if (read !== this.#read) return;
			const page = await this.#source.libraryList(filter, query, sort, next, NEXT_PAGE);
			if (read !== this.#read) return;
			if (page.status === 'error') {
				this.error = page.error;
				return;
			}
			this.items = this.items.concat(page.data.items);
			this.total = page.data.total;
			next = page.data.next;
			this.complete = next === null;
		}
	}

	/** Reads the sidebar counts and the Next up card. */
	async loadCounts(): Promise<void> {
		const [counts, next] = await Promise.all([
			this.#source.libraryCount(),
			this.#source.libraryNextUp()
		]);
		if (counts.status === 'ok') {
			this.counts = counts.data;
			this.#seen(counts.data.sequence);
		}
		if (next.status === 'ok') this.nextUp = next.data;
	}

	/** Reads again whenever the core says the Library changed. */
	async follow(): Promise<() => void> {
		return events.libraryChanged.listen((e) => {
			if (e.payload.sequence > this.#sequence) {
				this.#sequence = e.payload.sequence;
				void this.reload();
				void this.loadCounts();
			}
		});
	}

	#seen(sequence: number) {
		if (sequence > this.#sequence) this.#sequence = sequence;
	}

	// Choosing rows -------------------------------------------------------

	startSelecting(id?: string): void {
		this.selecting = true;
		if (id) this.selected.add(id);
	}

	stopSelecting(): void {
		this.selecting = false;
		this.selected.clear();
	}

	toggle(id: string, on = !this.selected.has(id)): void {
		if (on) this.selected.add(id);
		else this.selected.delete(id);
	}

	/** Chooses every row shown, once they have all been read. */
	async selectAllShown(): Promise<void> {
		await this.rest;
		for (const item of this.items) this.selected.add(item.id);
	}

	// Removing and putting back ---------------------------------------------

	/**
	 * Removes the rows with these ids that are shown, with an Undo toast.
	 * Nothing on disk is deleted.
	 */
	async remove(ids: readonly string[]): Promise<void> {
		const rows = this.#shown(ids);
		if (rows.length === 0) return;
		const done = await this.#source.projectRemove(rows.map((r) => r.id));
		if (done.status === 'error') {
			toast(`Nothing was removed. ${describeError(done.error)}`);
			return;
		}
		for (const r of rows) this.selected.delete(r.id);
		await this.#changed(done.data.sequence);
		const kept =
			rows.length === 1
				? 'The recording and its files are kept.'
				: 'Their recordings and files are kept.';
		toast(`Removed ${naming(rows)}. ${kept}`, {
			action: { label: 'Undo', run: () => void this.#putBack(rows, true) }
		});
	}

	/** Puts the rows with these ids that are shown back in the Library, with an Undo toast. */
	async restore(ids: readonly string[]): Promise<void> {
		const rows = this.#shown(ids);
		if (rows.length === 0) return;
		await this.#putBack(rows, false);
	}

	async #putBack(rows: readonly Row[], undoing: boolean): Promise<void> {
		const done = await this.#source.projectRestore(rows.map((r) => r.id));
		if (done.status === 'error') {
			toast(`Nothing was put back. ${describeError(done.error)}`);
			return;
		}
		for (const r of rows) this.selected.delete(r.id);
		await this.#changed(done.data.sequence);
		const one = rows.length === 1;
		if (undoing) {
			toast(`${naming(rows)} ${one ? 'is' : 'are'} back in the library.`);
			return;
		}
		toast(`Put ${naming(rows)} back in the library.`, {
			action: {
				label: 'Undo',
				run: () =>
					void this.#source.projectRemove(rows.map((r) => r.id)).then((r) => {
						if (r.status === 'ok') void this.#changed(r.data.sequence);
					})
			}
		});
	}

	/** The rows with these ids that are shown now. */
	#shown(ids: readonly string[]): Row[] {
		// A lookup for this call only, not state the page draws.
		// eslint-disable-next-line svelte/prefer-svelte-reactivity
		const wanted = new Set(ids);
		return this.items.filter((i) => wanted.has(i.id));
	}

	/** After a change of our own: read again now, not when the event comes. */
	async #changed(sequence: number): Promise<void> {
		this.#seen(sequence);
		await Promise.all([this.reload(), this.loadCounts()]);
	}
}

/** Words for a problem reading the Library. */
export function describeError(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

/** What a found line says to a screen reader, after the row's title. */
export function describeLine(line: LibraryLine): string {
	return `Found in the transcript at ${line.spokenTime}: ${line.parts.map((p) => p.text).join('')}`;
}
