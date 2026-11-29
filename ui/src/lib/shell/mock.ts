/**
 * A mock core for browser tests: it answers the same commands as src-tauri,
 * with the types from the generated bindings, over a library of 1,000
 * synthetic sermons like the one `make-test-library` builds. Only a build with
 * `VITE_SS_MOCK=1` includes it (see `bridge.ts`).
 *
 * Every 25th sermon, from the fourth, has a transcript line that mentions
 * Zarephath, so a search finds it by its transcript. `?mockStates=1` gives the
 * first 14 sermons one each of the row states in the parity checklist.
 *
 * Tests reach it through `window.__ssMock`.
 */
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import type {
	AppFailed,
	InterfaceProblem,
	LibraryChanged,
	LibraryCounts,
	LibraryError,
	LibraryFilter,
	LibraryItem_Serialize as LibraryItem,
	LibraryLine,
	LibraryPage_Serialize as LibraryPage,
	LibrarySort,
	LibraryUpdate,
	LinePart,
	NextUp_Serialize as NextUp,
	Settings,
	SettingsChanged,
	StatusTone
} from '../bindings';

const TITLES = [
	'Grace in the storm',
	'Hope for the weary',
	'The patient father',
	'Bread for the journey',
	'Light in a dark place',
	'A house built on rock',
	'Rest for the restless',
	'The road to Emmaus',
	'Faith that waits',
	'Seeds and harvest',
	'Joy in the morning',
	'Living water'
];
const PREACHERS = ['Preacher One', 'Preacher Two', 'Guest Speaker', 'Preacher Three', ''];
const MONTHS = [
	'January',
	'February',
	'March',
	'April',
	'May',
	'June',
	'July',
	'August',
	'September',
	'October',
	'November',
	'December'
];
const STAGES: [string, StatusTone][] = [
	['Published', 'done'],
	['Published', 'done'],
	['Published', 'done'],
	['Published', 'done'],
	['Transcript to review', 'todo'],
	['Ready to carry on', 'neutral'],
	['Boundaries to check', 'todo'],
	['Published', 'done'],
	['Needs retry', 'problem'],
	['Not processed yet', 'neutral']
];

/** One of each row state in the parity checklist, for `?mockStates=1`. */
export const ROW_STATES: [string, StatusTone, number | null][] = [
	['Not processed yet', 'neutral', null],
	['Preparing the audio · 12%', 'neutral', 12],
	['Listening to the service · 42%', 'neutral', 42],
	['Finding the sermon · 85%', 'neutral', 85],
	['Saving the sermon audio · 30%', 'neutral', 30],
	['Writing the transcript · 64%', 'neutral', 64],
	['Creating files · 90%', 'neutral', 90],
	['Boundaries to check', 'todo', null],
	['Transcript to review', 'todo', null],
	['Published', 'done', null],
	['Needs retry', 'problem', null],
	['Paused', 'neutral', null],
	['Stopped', 'neutral', null],
	['Ready to carry on', 'neutral', null]
];

/** The transcript line some sermons have, at 12:34. */
const LINE = 'She gave all she had at Zarephath, and the jar of flour did not run dry.';
/** Words in nearly every transcript: left out of a transcript search, as the core does. */
const COMMON = new Set(['the', 'and', 'a', 'of', 'to', 'she', 'had', 'at']);

interface Row extends LibraryItem {
	group: LibraryFilter;
	/** Position in the newest-first order, for sorting. */
	order: number;
	hidden: boolean;
	/** When the row was removed (`Date.now()`), or null. */
	removedAt: number | null;
	lines: string[];
}

function groupOf(status: string, tone: StatusTone): LibraryFilter {
	if (tone === 'done') return 'published';
	if (tone === 'todo' || tone === 'problem') return 'needsYou';
	if (status === 'Ready to carry on' || status.includes('%')) return 'working';
	return 'all';
}

function duration(minutes: number): string {
	return minutes >= 60 ? `${Math.floor(minutes / 60)} hr ${minutes % 60} min` : `${minutes} min`;
}

/** The same library as `src-tauri/src/testing.rs`, already described. */
function makeRows(count: number): Row[] {
	const rows: Row[] = [];
	const first = Date.UTC(2026, 10, 29);
	for (let i = 0; i < count; i++) {
		const day = new Date(first - i * 7 * 86_400_000);
		const date = `${day.getUTCDate()} ${MONTHS[day.getUTCMonth()]} ${day.getUTCFullYear()}`;
		const [status, tone] = STAGES[i % STAGES.length];
		const preacher = PREACHERS[i % PREACHERS.length];
		rows.push({
			id: `synthetic-${String(i).padStart(5, '0')}`,
			title: `${TITLES[i % TITLES.length]} (${Math.floor(i / TITLES.length) + 1})`,
			details: [date, preacher, duration(40 + (i % 7) * 10)].filter(Boolean).join(' · '),
			month: `${MONTHS[day.getUTCMonth()]} ${day.getUTCFullYear()}`,
			status,
			tone,
			percent: null,
			line: null,
			group: groupOf(status, tone),
			order: i,
			hidden: false,
			removedAt: null,
			lines: i % 25 === 3 ? ['Good morning, church.', LINE] : ['Good morning, church.']
		});
	}
	return rows;
}

/** Gives the first rows one each of the checklist's row states. */
function everyState(rows: Row[]): void {
	ROW_STATES.forEach(([status, tone, percent], i) => {
		const row = rows[i];
		if (!row) return;
		Object.assign(row, { status, tone, percent, group: groupOf(status, tone) });
	});
}

const fold = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
const wordsOf = (text: string) =>
	fold(text)
		.split(/[^\p{L}\p{N}]+/u)
		.filter(Boolean);

/** Whether `word` (folded) finds `token` in a transcript, as the core matches. */
const findsInLine = (word: string, token: string) =>
	word.length >= 3 ? token.startsWith(word) : token === word;

/** The line marked for `words`, as the core sends it. */
function markLine(text: string, words: string[]): LinePart[] {
	const parts: LinePart[] = [];
	for (const piece of text.split(/([\p{L}\p{N}]+)/u)) {
		if (!piece) continue;
		const marked = words.some((w) => findsInLine(w, fold(piece)));
		const last = parts[parts.length - 1];
		if (last && last.marked === marked) last.text += piece;
		else parts.push({ text: piece, marked });
	}
	return parts;
}

/** How long ago a row was removed, in the core's words (`removed_words`). */
export function removedWords(removedAt: number, now: number): string {
	const HOUR = 3_600_000;
	const DAY = 24 * HOUR;
	const ago = Math.max(0, now - removedAt);
	const days = Math.floor(ago / DAY);
	const count = (n: number, one: string, many: string) =>
		`Removed ${n} ${n === 1 ? one : many} ago`;
	if (days === 0)
		return ago < HOUR ? 'Removed just now' : count(Math.floor(ago / HOUR), 'hour', 'hours');
	if (days <= 13) return count(days, 'day', 'days');
	if (days <= 59) return count(Math.floor(days / 7), 'week', 'weeks');
	if (days <= 729) return count(Math.floor(days / 30), 'month', 'months');
	return count(Math.floor(days / 365), 'year', 'years');
}

const SETTINGS_KEY = 'ss-mock-settings';
const DEFAULTS: Settings = {
	appearance: {
		theme: 'auto',
		textSize: 'standard',
		higherContrast: false,
		reducedMotion: false
	}
};

function loadSettings(): Settings {
	try {
		const saved = sessionStorage.getItem(SETTINGS_KEY);
		return saved ? (JSON.parse(saved) as Settings) : DEFAULTS;
	} catch {
		return DEFAULTS;
	}
}

interface MockControl {
	/** Rows in the library. */
	count: number;
	/** How long each command waits before answering, in milliseconds. */
	delay: number;
	/** Commands called so far, with when (`performance.now()`), for tests. */
	calls: { cmd: string; args: unknown; at: number }[];
	/** Problems the interface reported. */
	problems: InterfaceProblem[];
	/** Send `appFailed`, as the core's panic hook does. */
	fail: () => Promise<void>;
	/** Send `libraryChanged`. */
	changed: () => Promise<void>;
}

declare global {
	interface Window {
		__ssMock?: MockControl;
	}
}

export function install(): void {
	const params = new URLSearchParams(location.search);
	let rows = makeRows(Number(params.get('mockCount') ?? 1000));
	let settings = loadSettings();
	let sequence = 0;
	const control: MockControl = {
		count: rows.length,
		delay: Number(params.get('mockDelay') ?? 0),
		calls: [],
		problems: [],
		fail: () => emit('app-failed', { sequence: ++sequence } satisfies AppFailed),
		changed: () => emit('library-changed', { sequence: ++sequence } satisfies LibraryChanged)
	};
	window.__ssMock = control;

	if (params.get('mockStates') === '1') everyState(rows);

	const inFilter = (row: Row, filter: LibraryFilter) =>
		filter === 'removed' ? row.hidden : !row.hidden && (filter === 'all' || row.group === filter);

	const sorters: Record<LibrarySort, (a: Row, b: Row) => number> = {
		newest: (a, b) => a.order - b.order,
		oldest: (a, b) => b.order - a.order,
		changed: (a, b) => a.order - b.order,
		title: (a, b) => a.title.toLowerCase().localeCompare(b.title.toLowerCase()) || a.order - b.order
	};

	/** Every row the search finds, in order, with any found line. */
	function search(filter: LibraryFilter, query: string, sort: LibrarySort) {
		const words = wordsOf(query);
		const inLines = words.filter((w) => !COMMON.has(w));
		const linesSkipped = words.length > 0 && inLines.length === 0;
		const found: { row: Row; line: LibraryLine | null }[] = [];
		for (const row of rows) {
			if (!inFilter(row, filter)) continue;
			if (words.length === 0) {
				found.push({ row, line: null });
				continue;
			}
			const detailWords = wordsOf(`${row.title} ${row.details}`);
			if (words.every((w) => detailWords.some((d) => d.startsWith(w)))) {
				found.push({ row, line: null });
				continue;
			}
			if (inLines.length === 0) continue;
			const hit = row.lines.find((text) => {
				const tokens = wordsOf(text);
				return inLines.every((w) => tokens.some((t) => findsInLine(w, t)));
			});
			if (hit) {
				found.push({
					row,
					line: {
						cue: `${row.id}-cue`,
						cut: 'cut-1',
						time: '12:34',
						spokenTime: '12 minutes 34 seconds',
						parts: markLine(hit, inLines)
					}
				});
			}
		}
		// Recently removed is most recently removed first, whatever the order.
		found.sort((a, b) =>
			filter === 'removed'
				? (b.row.removedAt ?? 0) - (a.row.removedAt ?? 0) || a.row.order - b.row.order
				: sorters[sort](a.row, b.row)
		);
		return { found, linesSkipped };
	}

	const item = (row: Row, line: LibraryLine | null = null): LibraryItem => ({
		id: row.id,
		title: row.title,
		details:
			row.hidden && row.removedAt !== null
				? [row.details, removedWords(row.removedAt, Date.now())].filter(Boolean).join(' · ')
				: row.details,
		month: row.month,
		status: row.status,
		tone: row.tone,
		percent: row.percent,
		line
	});

	function list(args: {
		filter: LibraryFilter;
		query: string;
		sort: LibrarySort;
		after: string | null;
		limit: number;
	}): LibraryPage {
		const { found, linesSkipped } = search(args.filter, args.query, args.sort ?? 'newest');
		const start = args.after ? Number(args.after.replace('from:', '')) : 0;
		const end = Math.min(found.length, start + args.limit);
		return {
			items: found.slice(start, end).map((f) => item(f.row, f.line)),
			next: end < found.length ? `from:${end}` : null,
			total: found.length,
			linesSkipped,
			sequence
		};
	}

	function counts(): LibraryCounts {
		const n = (f: LibraryFilter) => rows.filter((r) => inFilter(r, f)).length;
		return {
			all: n('all'),
			needsYou: n('needsYou'),
			working: n('working'),
			published: n('published'),
			removed: n('removed'),
			sequence
		};
	}

	function nextUp(): NextUp | null {
		const row = rows.find(
			(r) =>
				!r.hidden && (r.status === 'Boundaries to check' || r.status === 'Transcript to review')
		);
		if (!row) return null;
		return {
			item: item(row),
			what:
				row.status === 'Boundaries to check'
					? 'We found the sermon. Check where it starts and ends.'
					: 'The transcript is ready. Read it through and check the marked passages.'
		};
	}

	async function setHidden(ids: string[], hidden: boolean): Promise<LibraryUpdate> {
		const wanted = new Set(ids);
		const hit = rows.filter((r) => wanted.has(r.id));
		if (hit.length !== wanted.size) {
			// eslint-disable-next-line @typescript-eslint/only-throw-error
			throw {
				kind: 'unavailable',
				message: 'That recording is not in the library.'
			} satisfies LibraryError;
		}
		const now = Date.now();
		for (const r of hit) {
			// A removal keeps the time it was first made, as the core does.
			if (hidden && !r.hidden) r.removedAt = now;
			if (!hidden) r.removedAt = null;
			r.hidden = hidden;
		}
		const at = ++sequence;
		await emit('library-changed', { sequence: at } satisfies LibraryChanged);
		return { count: hit.length, sequence: at };
	}

	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		control.calls.push({ cmd, args, at: performance.now() });
		if (control.delay) await new Promise((r) => setTimeout(r, control.delay));
		if (
			params.get('mockError') === 'inUse' &&
			(cmd.startsWith('library_') || cmd.startsWith('project_'))
		) {
			// The core rejects with the error itself, as Tauri sends it.
			// eslint-disable-next-line @typescript-eslint/only-throw-error
			throw { kind: 'inUse' } satisfies LibraryError;
		}
		switch (cmd) {
			case 'library_list':
				return list(args as Parameters<typeof list>[0]);
			case 'library_count':
				return counts();
			case 'library_next_up':
				return nextUp();
			case 'project_remove':
				return setHidden((args as { ids: string[] }).ids, true);
			case 'project_restore':
				return setHidden((args as { ids: string[] }).ids, false);
			case 'settings_get':
				return settings;
			case 'settings_set': {
				settings = (args as { settings: Settings }).settings;
				try {
					sessionStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
				} catch {
					// Private windows may refuse; the setting still applies.
				}
				await emit('settings-changed', {
					sequence: ++sequence,
					settings
				} satisfies SettingsChanged);
				return settings;
			}
			case 'app_ready':
				return null;
			case 'report_problem':
				control.problems.push((args as { problem: InterfaceProblem }).problem);
				return null;
			default:
				throw new Error(`The mock core has no command ${cmd}`);
		}
	}

	mockIPC((cmd, args) => answer(cmd, (args ?? {}) as Record<string, unknown>), {
		shouldMockEvents: true
	});
	// For tests that change the library size after loading.
	Object.defineProperty(control, 'count', {
		get: () => rows.length,
		set: (n: number) => {
			rows = makeRows(n);
			if (params.get('mockStates') === '1') everyState(rows);
		}
	});
}
