/**
 * A mock core for browser tests: it answers the same commands as src-tauri,
 * with the types from the generated bindings, over a library of 1,000
 * synthetic sermons like the one `make-test-library` builds. Only a build with
 * `VITE_SS_MOCK=1` includes it (see `bridge.ts`).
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
	LibraryItem,
	LibraryPage_Serialize as LibraryPage,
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

interface Row extends LibraryItem {
	group: LibraryFilter;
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
		const group: LibraryFilter =
			tone === 'done'
				? 'published'
				: tone === 'todo' || tone === 'problem'
					? 'needsYou'
					: status === 'Ready to carry on'
						? 'working'
						: 'all';
		rows.push({
			id: `synthetic-${String(i).padStart(5, '0')}`,
			title: `${TITLES[i % TITLES.length]} (${Math.floor(i / TITLES.length) + 1})`,
			details: [date, preacher, duration(40 + (i % 7) * 10)].filter(Boolean).join(' · '),
			month: `${MONTHS[day.getUTCMonth()]} ${day.getUTCFullYear()}`,
			status,
			tone,
			group
		});
	}
	return rows;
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
	/** Commands called so far, for tests. */
	calls: { cmd: string; args: unknown }[];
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

	const matches = (row: Row, filter: LibraryFilter, words: string[]) =>
		(filter === 'all' || row.group === filter) &&
		words.every((w) =>
			`${row.title} ${row.details}`
				.toLowerCase()
				.split(/[^\p{L}\p{N}]+/u)
				.some((part) => part.startsWith(w))
		);

	function list(args: {
		filter: LibraryFilter;
		query: string;
		after: string | null;
		limit: number;
	}): LibraryPage {
		const words = args.query.toLowerCase().split(/\s+/).filter(Boolean);
		const start = args.after ? rows.findIndex((r) => r.id === args.after) + 1 : 0;
		const items: LibraryItem[] = [];
		let i = start;
		for (; i < rows.length && items.length < args.limit; i++) {
			const row = rows[i];
			if (!matches(row, args.filter, words)) continue;
			items.push({
				id: row.id,
				title: row.title,
				details: row.details,
				month: row.month,
				status: row.status,
				tone: row.tone
			});
		}
		const more = rows.slice(i).some((r) => matches(r, args.filter, words));
		return {
			items,
			next: more && items.length ? items[items.length - 1].id : null,
			sequence
		};
	}

	function counts(): LibraryCounts {
		const n = (f: LibraryFilter) => rows.filter((r) => r.group === f).length;
		return {
			all: rows.length,
			needsYou: n('needsYou'),
			working: n('working'),
			published: n('published'),
			sequence
		};
	}

	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		control.calls.push({ cmd, args });
		if (control.delay) await new Promise((r) => setTimeout(r, control.delay));
		if (params.get('mockError') === 'inUse' && cmd.startsWith('library_')) {
			// The core rejects with the error itself, as Tauri sends it.
			// eslint-disable-next-line @typescript-eslint/only-throw-error
			throw { kind: 'inUse' } satisfies LibraryError;
		}
		switch (cmd) {
			case 'library_list':
				return list(args as Parameters<typeof list>[0]);
			case 'library_count':
				return counts();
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
		}
	});
}
