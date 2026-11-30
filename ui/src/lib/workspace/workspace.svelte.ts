/**
 * The sermon workspace's state: the open sermon's view (its heading, the
 * five steps and the page to open it at), the one save state, the layout the
 * person left (side panel width and open panels, kept by the core), and the
 * requests the command palette and menus send to the workspace's panels.
 *
 * Opening a sermon reads its view once (`workspaceOpen`) and goes straight to
 * its next step: Boundaries, Transcript or Publish, or the workspace's own
 * page while the recording is being processed. A line a search found opens
 * the Transcript at that time when the Transcript can be opened.
 */
import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import {
	commands,
	type Layout,
	type LibraryError,
	type Page,
	type WorkspaceView_Serialize as WorkspaceView
} from '../shell/bridge';

export type { Page, WorkspaceView };

/** The pages' names, in step order. */
export const PAGES: readonly Page[] = ['boundaries', 'transcript', 'publish'];

export const PAGE_NAMES: Record<Page, string> = {
	boundaries: 'Boundaries',
	transcript: 'Transcript',
	publish: 'Publish'
};

/** The one save state the toolbar shows (1.1.1's four). */
export type SaveState = 'saved' | 'unsaved' | 'processing' | 'failed';

export const SAVE_WORDS: Record<SaveState, string> = {
	saved: 'Saved locally',
	unsaved: 'Unsaved changes',
	processing: 'Processing…',
	failed: 'Changes not saved'
};

/** The address of sermon `id`'s `page` (or the workspace's own page), at `at`. */
export function workspaceHref(id: string, page?: Page | null, at?: string | null): string {
	const query = `id=${encodeURIComponent(id)}${at ? `&at=${encodeURIComponent(at)}` : ''}`;
	const path =
		page === 'boundaries'
			? resolve('/(app)/workspace/boundaries')
			: page === 'transcript'
				? resolve('/(app)/workspace/transcript')
				: page === 'publish'
					? resolve('/(app)/workspace/publish')
					: resolve('/(app)/workspace');
	return `${path}?${query}`;
}

/** The page an address shows, or null for the workspace's own page. */
export function pageOf(pathname: string): Page | null {
	const last = pathname.replace(/\/+$/, '').split('/').pop() ?? '';
	return (PAGES as readonly string[]).includes(last) ? (last as Page) : null;
}

/** Why `page` cannot be opened yet, or null when it can. */
export function lockedReason(view: WorkspaceView | null, page: Page): string | null {
	const step = view?.steps.find((s) => s.key === page);
	return step ? step.locked : 'Process the recording first.';
}

/** Whether the step for `page` is done. */
export function pageDone(view: WorkspaceView | null, page: Page): boolean {
	return view?.steps.find((s) => s.key === page)?.state === 'done';
}

/**
 * The page to open: the Transcript at a found line's time when it can be
 * opened, otherwise the next step.
 */
export function pageFor(view: WorkspaceView | null, at?: string | null): Page | null {
	if (!view) return null;
	if (at && lockedReason(view, 'transcript') === null) return 'transcript';
	return view.next;
}

/**
 * Whether the Transcript step shows the transcript being written (every
 * section approved, the words not ready) in place of the Transcript page.
 */
export function writingHere(view: WorkspaceView | null, page: Page | null): boolean {
	return (
		page === 'transcript' &&
		view !== null &&
		view.writing &&
		view.sermon.failure === null &&
		!view.sermon.unfinished
	);
}

/**
 * Moves focus to the heading with id `id` once it is on the page (a few
 * frames at most), making it focusable if it is not. Resolves with whether
 * it was found.
 */
export async function focusHeading(id: string, frames = 30): Promise<boolean> {
	for (let i = 0; i < frames; i++) {
		const heading = document.getElementById(id);
		if (heading) {
			if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1');
			heading.focus();
			return true;
		}
		await new Promise((done) => requestAnimationFrame(done));
	}
	return false;
}

/** Whether the workspace shows its own page (processing, failed, not processed) instead of a step. */
export function needsStateView(view: WorkspaceView | null, processing: boolean): boolean {
	if (!view) return true;
	return (
		processing ||
		view.sermon.failure !== null ||
		view.sermon.unfinished ||
		view.sermon.status === 'Not processed yet' ||
		view.next === null
	);
}

function words(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

/** The commands the workspace uses; tests pass their own. */
export interface WorkspaceCommands {
	workspaceOpen: typeof commands.workspaceOpen;
	layoutGet: typeof commands.layoutGet;
	layoutSet: typeof commands.layoutSet;
}

export const DEFAULT_LAYOUT: Layout = {
	sideWidth: 320,
	sideOpen: true,
	stepsOpen: true,
	filesOpen: false
};

/** The side panel's narrowest and widest, as the core keeps them. */
export const SIDE_MIN = 240;
export const SIDE_MAX = 640;

/** How long the layout waits for more changes before it is saved. */
const LAYOUT_SAVE_WAIT = 300;

export class WorkspaceState {
	/** The open sermon's id. */
	id: string | null = $state(null);
	view: WorkspaceView | null = $state.raw(null);
	/** Why the sermon could not be read, in words. */
	problem: string | null = $state(null);
	/** What the page's own edits say: pages report it (`reportEdits`). */
	edits: 'saved' | 'unsaved' | 'failed' = $state('saved');
	/** The layout as the person left it. */
	layout: Layout = $state({ ...DEFAULT_LAYOUT });
	/** Asks the Files panel to check the files; counts up each time. */
	checkRequests = $state(0);

	#source: WorkspaceCommands;
	#read = 0;
	#layoutLoaded = false;
	#saveTimer: ReturnType<typeof setTimeout> | null = null;

	constructor(source: WorkspaceCommands = commands) {
		this.#source = source;
	}

	/** Reads sermon `id`'s view. Returns it, or null when it could not be read. */
	async load(id: string): Promise<WorkspaceView | null> {
		const mine = ++this.#read;
		if (this.id !== id) {
			this.id = id;
			this.view = null;
			this.edits = 'saved';
		}
		const result = await this.#source.workspaceOpen(id);
		if (mine !== this.#read) return this.view;
		if (result.status === 'ok') {
			this.view = result.data;
			this.problem = null;
			return result.data;
		}
		this.problem = words(result.error);
		return null;
	}

	/**
	 * Opens sermon `id` at its next step, or at `at` in the Transcript (from
	 * a line a search found). One read, then one page change.
	 */
	async open(id: string, at?: string | null): Promise<void> {
		const view = await this.load(id);
		// The workspace moves focus to the sermon's title itself.
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
		await goto(workspaceHref(id, pageFor(view, at), at), { reset: false });
	}

	/** The save state the toolbar shows. */
	saveState(processing: boolean): SaveState {
		if (this.edits === 'failed') return 'failed';
		if (processing) return 'processing';
		return this.edits === 'unsaved' ? 'unsaved' : 'saved';
	}

	/** A page says whether its edits are saved. */
	reportEdits(state: 'saved' | 'unsaved' | 'failed'): void {
		this.edits = state;
	}

	/** Reads the layout the person left, once. */
	async loadLayout(): Promise<void> {
		if (this.#layoutLoaded) return;
		const result = await this.#source.layoutGet();
		if (result.status === 'ok') {
			this.layout = result.data;
			this.#layoutLoaded = true;
		}
	}

	/** Changes the layout and saves it a moment later (one save for a run of changes). */
	setLayout(change: Partial<Layout>): void {
		const next = { ...this.layout, ...change };
		next.sideWidth = Math.round(Math.min(SIDE_MAX, Math.max(SIDE_MIN, next.sideWidth)));
		this.layout = next;
		if (this.#saveTimer !== null) clearTimeout(this.#saveTimer);
		this.#saveTimer = setTimeout(() => {
			this.#saveTimer = null;
			void this.#source.layoutSet($state.snapshot(this.layout));
		}, LAYOUT_SAVE_WAIT);
	}

	/** Saves a layout change still waiting, as the page goes away. */
	flushLayout(): void {
		if (this.#saveTimer === null) return;
		clearTimeout(this.#saveTimer);
		this.#saveTimer = null;
		void this.#source.layoutSet($state.snapshot(this.layout));
	}

	/** Opens the Files panel and checks the files (Check this recording's files). */
	checkFiles(): void {
		this.setLayout({ sideOpen: true, filesOpen: true });
		this.checkRequests += 1;
	}
}

/** The one workspace the app has. */
export const workspace = new WorkspaceState();
