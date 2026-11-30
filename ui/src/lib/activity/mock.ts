/**
 * The mock core's processing, sermon page, details and setup commands, for
 * browser tests. `shell/mock.ts` installs it and passes each command it
 * does not answer itself to `answer`. Only a build with `VITE_SS_MOCK=1`
 * includes it.
 *
 * Tests drive processing through `window.__ssMock.sermon`: `progress`,
 * `finish` and `fail` send the job events the core sends, each one more than
 * the last. `?mockJobs=1` starts with the first sermon being processed (42%
 * of "Listening to the service", 12 minutes left) and the second waiting.
 *
 * `hashes` counts the setup checks that would hash files; opening Settings
 * must leave it at 0. The pickers answer with `recordingPick`, `packPick`,
 * `folderPick` and `reportPick` (null: the person cancelled). A recording
 * named "other.mp4" is a different recording.
 */
import { emit } from '@tauri-apps/api/event';
import type {
	Details,
	FindOutcome,
	Heard,
	JobChanged_Serialize as JobChanged,
	JobFailed,
	JobFinished,
	JobItem_Serialize as JobItem,
	JobList_Serialize as JobList,
	JobPhase,
	JobProgress_Serialize as JobProgress,
	LibraryChanged,
	LibraryError,
	PackOutcome,
	ReportSaved,
	SermonDetails,
	SermonView_Serialize as SermonView,
	SetupStatus,
	StatusTone
} from '../bindings';

/** What the mock knows of a Library row. */
export interface MockRow {
	id: string;
	title: string;
	details: string;
	status: string;
	tone: StatusTone;
	percent: number | null;
}

/** What the sermon mock needs from the rest of the mock core. */
export interface MockLibrary {
	row: (id: string) => MockRow | undefined;
	/** Rows in Library order. */
	rows: () => MockRow[];
	/** Sets a row's status as the core would word it. */
	setStatus: (row: MockRow, status: string, tone: StatusTone, percent?: number | null) => void;
	/** The next Library event sequence. */
	next: () => number;
}

export interface SermonMockControl {
	/** Setup checks that hashed files. */
	hashes: number;
	recordingPick: string | null;
	packPick: string | null;
	folderPick: string | null;
	reportPick: string | null;
	/** Reports saved, as their file names. */
	reports: string[];
	/** Details saved, oldest first, with the heard details used. */
	saved: { id: string; details: Details; used: number[] }[];
	/**
	 * Sends `jobProgress`, then `libraryChanged` unless `refresh` is false:
	 * the core refreshes the Library at most once a second for progress, so a
	 * test sending progress faster than that passes false and sends
	 * `__ssMock.changed()` itself.
	 */
	progress: (
		id: string,
		percent: number,
		secondsLeft: number | null,
		step?: string,
		refresh?: boolean
	) => Promise<void>;
	finish: (id: string, status?: string) => Promise<void>;
	fail: (id: string, message?: string) => Promise<void>;
	/** Sends a job event with a sequence that skips one, as if one was lost. */
	skip: () => void;
}

/** Not a command this mock answers. */
export const NOT_MINE = Symbol('not mine');

const MISSING =
	'Sermon Studio cannot find the recording. Put it back where it was, or into the same folder, and try again.';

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

interface Job {
	project: string;
	phase: JobPhase;
	step: string | null;
	percent: number | null;
	secondsLeft: number | null;
}

function refuse(message: string): never {
	// The core rejects with the error itself, as Tauri sends it.
	// eslint-disable-next-line @typescript-eslint/only-throw-error
	throw { kind: 'unavailable', message } satisfies LibraryError;
}

/** The service date of a synthetic sermon, from its number. */
function dateOf(id: string): string {
	const m = /^synthetic-(\d+)$/.exec(id);
	const day = new Date(Date.UTC(2026, 10, 29) - (m ? Number(m[1]) : 0) * 7 * 86_400_000);
	return day.toISOString().slice(0, 10);
}

function longDate(iso: string): string {
	const [y, m, d] = iso.split('-').map(Number);
	return `${d} ${MONTHS[m - 1]} ${y}`;
}

const HEARD: Omit<Heard, 'id'>[] = [
	{
		field: 'title',
		value: 'Bread for the journey',
		time: '12:34',
		spokenTime: '12 minutes 34 seconds',
		said: 'Our sermon is titled Bread for the journey.'
	},
	{
		field: 'passage',
		value: 'John 6:35',
		time: '12:40',
		spokenTime: '12 minutes 40 seconds',
		said: 'Turn with me to John 6:35.'
	}
];

export function sermonMock(library: MockLibrary, params: URLSearchParams) {
	const jobs = new Map<string, Job>();
	const failures = new Map<string, string>();
	const details = new Map<string, Details>();
	let jobSequence = 0;
	let skipNext = false;

	const control: SermonMockControl = {
		hashes: 0,
		recordingPick: null,
		packPick: null,
		folderPick: 'D:\\Church\\Sermons',
		reportPick: 'sermon-studio-report.json',
		reports: [],
		saved: [],
		progress: async (
			id,
			percent,
			secondsLeft,
			step = 'Listening to the service',
			refresh = true
		) => {
			const job = jobs.get(id);
			if (!job) return;
			Object.assign(job, { phase: 'running', step, percent, secondsLeft });
			const row = library.row(id);
			if (row) library.setStatus(row, `${step} · ${percent}%`, 'neutral', percent);
			await emitJob(
				'job-progress',
				{
					sequence: 0,
					project: id,
					step,
					percent,
					secondsLeft
				} satisfies JobProgress,
				refresh
			);
		},
		finish: async (id, status = 'Boundaries to check') => {
			jobs.delete(id);
			const row = library.row(id);
			if (row) library.setStatus(row, status, 'todo');
			await emitJob('job-finished', { sequence: 0, project: id, status } satisfies JobFinished);
			await promote();
		},
		fail: async (id, message = MISSING) => {
			jobs.delete(id);
			failures.set(id, message);
			const row = library.row(id);
			if (row) library.setStatus(row, 'Needs retry', 'problem');
			await emitJob('job-failed', { sequence: 0, project: id, message } satisfies JobFailed);
			await promote();
		},
		skip: () => {
			skipNext = true;
		}
	};

	/**
	 * Sends a job event with the next job sequence, then `libraryChanged`
	 * unless `refresh` is false.
	 */
	async function emitJob<T extends { sequence: number }>(name: string, payload: T, refresh = true) {
		if (skipNext) {
			skipNext = false;
			jobSequence += 1;
		}
		payload.sequence = ++jobSequence;
		await emit(name, payload);
		if (refresh)
			await emit('library-changed', { sequence: library.next() } satisfies LibraryChanged);
	}

	function changed(project: string, phase: JobPhase) {
		return emitJob('job-changed', {
			sequence: 0,
			project,
			phase,
			message: null
		} satisfies JobChanged);
	}

	/** The first waiting recording runs when nothing else does. */
	async function promote() {
		if ([...jobs.values()].some((j) => j.phase === 'running')) return;
		const waiting = [...jobs.values()].find((j) => j.phase === 'waiting');
		if (!waiting) return;
		waiting.phase = 'running';
		const row = library.row(waiting.project);
		if (row) library.setStatus(row, 'Preparing the audio', 'neutral');
		await changed(waiting.project, 'running');
	}

	function list(): JobList {
		return {
			jobs: [...jobs.values()].map((j) => ({ ...j }) satisfies JobItem),
			sequence: jobSequence
		};
	}

	function row(id: string): MockRow {
		return library.row(id) ?? refuse('This sermon is not in the library.');
	}

	async function start(ids: string[]): Promise<JobList> {
		for (const id of ids) {
			const r = row(id);
			const job = jobs.get(id);
			if (job && job.phase !== 'paused') continue;
			failures.delete(id);
			const running = [...jobs.values()].some((j) => j.phase === 'running');
			const phase: JobPhase = running && !job ? 'waiting' : 'running';
			if (job) job.phase = 'running';
			else jobs.set(id, { project: id, phase, step: null, percent: null, secondsLeft: null });
			library.setStatus(
				r,
				phase === 'running' ? 'Preparing the audio' : 'Not processed yet',
				'neutral'
			);
			await changed(id, job ? 'running' : phase);
		}
		return list();
	}

	function view(id: string): SermonView {
		const r = row(id);
		const message = failures.get(id) ?? (r.tone === 'problem' ? MISSING : null);
		return {
			id,
			title: r.title,
			details: r.details,
			status: r.status,
			tone: r.tone,
			unfinished: !jobs.has(id) && ['Paused', 'Stopped', 'Ready to carry on'].includes(r.status),
			failure: message
				? {
						message,
						recordingMissing: message === MISSING,
						recordingName: `${dateOf(id)} Sunday service.mp4`
					}
				: null
		};
	}

	function detailsOf(id: string): Details {
		const r = row(id);
		let d = details.get(id);
		if (!d) {
			const preacher = r.details.split(' · ')[1] ?? '';
			d = {
				title: r.title,
				church: 'Example Church',
				preacher: /\d/.test(preacher) && /min/.test(preacher) ? '' : preacher,
				serviceDate: dateOf(id),
				passage: '',
				series: '',
				topics: ''
			};
			details.set(id, d);
		}
		return d;
	}

	const STATUS: SetupStatus = {
		ffmpeg: {
			readiness: 'found',
			words: 'The audio and video tool is installed. It is checked each time it is used.'
		},
		model: {
			readiness: 'missing',
			words: 'The speech model is not installed yet. Import a model pack to add it.'
		},
		processor: {
			readiness: 'checked',
			words: "This computer's processor can run the speech engine."
		},
		mostThreads: 3,
		usualOutputFolder: 'Documents\\SermonStudio\\output'
	};
	let status: SetupStatus = STATUS;

	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const id = args.id as string;
		switch (cmd) {
			case 'job_list':
				return list();
			case 'job_start':
				return start(args.ids as string[]);
			case 'job_pause': {
				const job = jobs.get(id) ?? refuse('This recording is not being processed.');
				job.phase = 'paused';
				library.setStatus(row(id), 'Paused', 'neutral');
				await changed(id, 'paused');
				await promote();
				return list();
			}
			case 'job_resume':
				return start([id]);
			case 'job_cancel': {
				if (!jobs.delete(id)) refuse('This recording is not being processed.');
				library.setStatus(row(id), 'Stopped', 'neutral');
				await changed(id, 'stopped');
				await promote();
				return list();
			}
			case 'project_view':
				return view(id);
			case 'details_get':
				return {
					details: { ...detailsOf(id) },
					heard: HEARD.map((h, i) => ({ ...h, id: i }))
				} satisfies SermonDetails;
			case 'details_set': {
				const next = args.details as Details;
				if (!next.serviceDate.trim()) refuse('Enter the date of the service.');
				const r = row(id);
				const saved = { ...next, title: next.title.trim(), preacher: next.preacher.trim() };
				details.set(id, saved);
				control.saved.push({ id, details: saved, used: args.used as number[] });
				r.title = saved.title || r.title;
				r.details = [longDate(saved.serviceDate), saved.preacher].filter(Boolean).join(' · ');
				await emit('library-changed', { sequence: library.next() } satisfies LibraryChanged);
				return saved;
			}
			case 'project_find_recording': {
				const pick = control.recordingPick;
				if (pick === null) return null;
				if (pick === 'other.mp4')
					return {
						found: false,
						message:
							'That is a different recording. Choose the recording this sermon was made from.'
					} satisfies FindOutcome;
				failures.delete(id);
				await start([id]);
				return {
					found: true,
					message: 'Found the recording. Processing carries on from where it stopped.'
				} satisfies FindOutcome;
			}
			case 'project_save_report': {
				const pick = control.reportPick;
				if (pick === null) return null;
				control.reports.push(pick);
				return { fileName: pick } satisfies ReportSaved;
			}
			case 'setup_status':
				return status;
			case 'setup_check':
				control.hashes += 2;
				status = {
					...status,
					ffmpeg: {
						readiness: 'checked',
						words: 'The audio and video tool is installed, and its files are unchanged.'
					}
				};
				return status;
			case 'model_import_pack':
				if (control.packPick === null) return null;
				return {
					installed: false,
					message: 'The model pack is not signed by Sermon Studio, so it cannot be trusted.'
				} satisfies PackOutcome;
			case 'settings_choose_output':
				return control.folderPick;
			default:
				return NOT_MINE;
		}
	}

	/** Starts the first sermon being processed and the second waiting. */
	async function begin() {
		if (params.get('mockJobs') !== '1') return;
		const [first, second] = library.rows();
		if (!first || !second) return;
		await start([first.id, second.id]);
		await control.progress(first.id, 42, 720);
	}

	return { control, answer, begin };
}
