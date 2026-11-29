/**
 * The Library list as the interface holds it: the filter, the search words,
 * the rows read so far and the counts for the sidebar.
 *
 * The first page is small so it shows at once; the rest follow in larger
 * pages, one per task, so the page stays responsive. A new filter or search
 * starts a new read and every answer to an older one is dropped. Typing in the
 * search box waits a moment before reading, so each keystroke does not start a
 * read of its own.
 */
import {
	commands,
	events,
	type LibraryCounts,
	type LibraryError,
	type LibraryFilter,
	type LibraryItem
} from './bridge';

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
	published: 'Published'
};

/** The commands the list uses; tests pass their own. */
export interface LibrarySource {
	libraryList: typeof commands.libraryList;
	libraryCount: typeof commands.libraryCount;
}

const nextTask = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

export class LibraryView {
	filter: LibraryFilter = $state('all');
	/** The words in the search box. */
	query = $state('');
	/** The words the rows were read for. */
	shownQuery = $state('');
	items: LibraryItem[] = $state.raw([]);
	/** Every page has been read. */
	complete = $state(false);
	/** The first page has arrived. */
	loaded = $state(false);
	error: LibraryError | null = $state.raw(null);
	counts: LibraryCounts | null = $state.raw(null);

	#source: LibrarySource;
	#read = 0;
	#timer: ReturnType<typeof setTimeout> | undefined;
	#sequence = 0;

	constructor(source: LibrarySource = commands) {
		this.#source = source;
	}

	/** Shows one part of the Library. */
	setFilter(filter: LibraryFilter): Promise<void> {
		this.filter = filter;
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
		const filter = this.filter;
		const query = this.query;
		const first = await this.#source.libraryList(filter, query, null, FIRST_PAGE);
		if (read !== this.#read) return;
		if (first.status === 'error') {
			this.error = first.error;
			this.loaded = true;
			return;
		}
		this.error = null;
		this.items = first.data.items;
		this.shownQuery = query;
		this.loaded = true;
		this.#seen(first.data.sequence);
		this.complete = first.data.next === null;
		this.rest = this.#readRest(read, filter, query, first.data.next);
	}

	/** Finishes when the read started by the last `reload` has every page. */
	rest: Promise<void> = Promise.resolve();

	async #readRest(
		read: number,
		filter: LibraryFilter,
		query: string,
		after: string | null
	): Promise<void> {
		let next = after;
		while (next !== null) {
			await nextTask();
			if (read !== this.#read) return;
			const page = await this.#source.libraryList(filter, query, next, NEXT_PAGE);
			if (read !== this.#read) return;
			if (page.status === 'error') {
				this.error = page.error;
				return;
			}
			this.items = this.items.concat(page.data.items);
			next = page.data.next;
			this.complete = next === null;
		}
	}

	/** Reads the sidebar counts. */
	async loadCounts(): Promise<void> {
		const result = await this.#source.libraryCount();
		if (result.status === 'ok') {
			this.counts = result.data;
			this.#seen(result.data.sequence);
		}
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
}

/** Words for a problem reading the Library. */
export function describeError(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}
