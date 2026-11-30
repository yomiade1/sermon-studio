/**
 * Activity: the recordings being processed, as the activity button, the
 * popover and a sermon's page show them.
 *
 * The core's job events (`jobChanged`, `jobProgress`, `jobFinished`,
 * `jobFailed`) each carry one more than the last one's sequence. A gap means
 * one was missed, so the whole list is read again (`jobList`), and events
 * the list already covers are dropped. Progress is never saved; it lives
 * here and in the core only while a recording works.
 *
 * Titles come from `projectView`, once per recording. When a recording is
 * ready or cannot be processed, `announcement` says so for the live region.
 */
import {
	commands,
	events,
	type JobItem_Serialize,
	type JobList_Serialize,
	type JobPhase,
	type LibraryError
} from '../shell/bridge';

/** One recording in the queue, as the interface shows it. */
export interface Job {
	project: string;
	title: string;
	phase: JobPhase;
	/** The step, in words: "Listening to the service". */
	step: string | null;
	/** Of the step, 0 to 100, when known. */
	percent: number | null;
	secondsLeft: number | null;
	/** Why it is being tried again, for `retrying`. */
	message: string | null;
}

/** The commands Activity uses; tests pass their own. */
export interface ActivityCommands {
	jobList: typeof commands.jobList;
	jobStart: typeof commands.jobStart;
	jobPause: typeof commands.jobPause;
	jobResume: typeof commands.jobResume;
	jobCancel: typeof commands.jobCancel;
	projectView: typeof commands.projectView;
}

/** The commands the failure view uses; tests pass their own. */
export interface FailureCommands {
	projectFindRecording: typeof commands.projectFindRecording;
	projectSaveReport: typeof commands.projectSaveReport;
}

/** Phases a recording is still in the queue for. */
const QUEUED: readonly JobPhase[] = ['waiting', 'running', 'retrying', 'paused'];

/** The steps of a first run, in order, for a sermon's page. */
export const FIRST_RUN_STEPS = [
	'Preparing the audio',
	'Listening to the service',
	'Finding the sermon'
] as const;

/** "About 12 minutes left", from seconds; null when not known. */
export function timeLeft(seconds: number | null | undefined): string | null {
	if (seconds === null || seconds === undefined) return null;
	if (seconds < 60) return 'Less than a minute left';
	const minutes = Math.round(seconds / 60);
	if (minutes < 90) return `About ${minutes} ${minutes === 1 ? 'minute' : 'minutes'} left`;
	const hours = Math.floor(minutes / 60);
	const rest = minutes % 60;
	return `About ${hours} hr ${rest} min left`;
}

/** What a job's line says: "Listening to the service · 42%", or "Waiting for its turn". */
export function jobWords(job: Job): string {
	switch (job.phase) {
		case 'waiting':
			return 'Waiting for its turn';
		case 'paused':
			return 'Paused. Finished work is kept.';
		case 'retrying':
			return job.message ? `Trying again soon. ${job.message}` : 'Trying again soon';
		default:
			return [job.step ?? 'Starting', job.percent === null ? '' : `${job.percent}%`]
				.filter(Boolean)
				.join(' · ');
	}
}

/** Words for a problem the core reported. */
export function problemWords(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

export class ActivityState {
	/** Recordings in the queue, in the order they were started. */
	jobs: Job[] = $state.raw([]);
	/** The last thing that finished or failed, for the live region. */
	announcement = $state('');
	/** A problem with the last action, in words. */
	problem: string | null = $state(null);

	#source: ActivityCommands;
	#sequence = 0;
	// A lookup the page does not draw from.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity
	#titles = new Map<string, string>();
	#reading: Promise<void> | null = null;

	constructor(source: ActivityCommands = commands) {
		this.#source = source;
	}

	/** How many recordings are being processed or waiting. */
	get count(): number {
		return this.jobs.length;
	}

	/** The queue entry for `project`, if it has one. */
	job(project: string): Job | undefined {
		return this.jobs.find((j) => j.project === project);
	}

	/** Reads the whole queue again. */
	reload(): Promise<void> {
		this.#reading ??= this.#read().finally(() => (this.#reading = null));
		return this.#reading;
	}

	async #read(): Promise<void> {
		const list = await this.#source.jobList();
		if (list.status === 'ok') await this.#take(list.data);
	}

	async #take(list: JobList_Serialize): Promise<void> {
		if (list.sequence < this.#sequence) return;
		const jobs = await Promise.all(list.jobs.map((j) => this.#fromItem(j)));
		// Events that came while the titles were read are newer than the list.
		if (list.sequence < this.#sequence) {
			// Once this read has finished.
			setTimeout(() => void this.reload(), 0);
			return;
		}
		this.#sequence = list.sequence;
		this.jobs = jobs;
	}

	async #fromItem(item: JobItem_Serialize): Promise<Job> {
		const existing = this.job(item.project);
		return {
			project: item.project,
			title: await this.#title(item.project),
			phase: item.phase,
			step: item.step,
			percent: item.percent,
			secondsLeft: item.secondsLeft,
			message: existing?.message ?? null
		};
	}

	async #title(project: string): Promise<string> {
		const known = this.#titles.get(project);
		if (known !== undefined) return known;
		const view = await this.#source.projectView(project);
		const title = view.status === 'ok' ? view.data.title : 'A recording';
		this.#titles.set(project, title);
		return title;
	}

	/**
	 * Whether an event with `sequence` follows on. An older one is dropped
	 * (false); after a gap the queue is read again (false).
	 */
	#next(sequence: number): boolean {
		if (sequence <= this.#sequence) return false;
		if (sequence !== this.#sequence + 1) {
			void this.reload();
			return false;
		}
		this.#sequence = sequence;
		return true;
	}

	#update(project: string, change: Partial<Job>): void {
		const at = this.jobs.findIndex((j) => j.project === project);
		if (at === -1) {
			// A recording this list has not seen yet: read it all again.
			void this.reload();
			return;
		}
		const jobs = this.jobs.slice();
		jobs[at] = { ...jobs[at], ...change };
		this.jobs = jobs;
	}

	#drop(project: string): void {
		this.jobs = this.jobs.filter((j) => j.project !== project);
	}

	/** Follows the core's job events. Returns a function that stops. */
	async follow(): Promise<() => void> {
		const stops = await Promise.all([
			events.jobChanged.listen((e) => {
				const p = e.payload;
				if (!this.#next(p.sequence)) return;
				if (QUEUED.includes(p.phase)) {
					if (this.job(p.project)) this.#update(p.project, { phase: p.phase, message: p.message });
					else void this.reload();
				} else {
					this.#drop(p.project);
				}
			}),
			events.jobProgress.listen((e) => {
				const p = e.payload;
				if (!this.#next(p.sequence)) return;
				this.#update(p.project, {
					phase: 'running',
					step: p.step,
					percent: p.percent,
					secondsLeft: p.secondsLeft
				});
			}),
			events.jobFinished.listen((e) => {
				const p = e.payload;
				const title = this.#titles.get(p.project) ?? 'A recording';
				if (this.#next(p.sequence)) this.#drop(p.project);
				this.announcement = `“${title}” is ready: ${p.status}.`;
			}),
			events.jobFailed.listen((e) => {
				const p = e.payload;
				const title = this.#titles.get(p.project) ?? 'A recording';
				if (this.#next(p.sequence)) this.#drop(p.project);
				this.announcement = `“${title}” could not be processed. ${p.message}`;
			})
		]);
		await this.reload();
		return () => stops.forEach((stop) => stop());
	}

	async #control(run: () => ReturnType<typeof commands.jobList>, failed: string): Promise<boolean> {
		const result = await run();
		if (result.status === 'error') {
			this.problem = `${failed} ${problemWords(result.error)}`;
			return false;
		}
		this.problem = null;
		await this.#take(result.data);
		return true;
	}

	/** Processes these recordings (Try again, Carry on). */
	start(ids: string[]): Promise<boolean> {
		return this.#control(() => this.#source.jobStart(ids), 'Processing did not start.');
	}

	pause(id: string): Promise<boolean> {
		return this.#control(() => this.#source.jobPause(id), 'Processing was not paused.');
	}

	resume(id: string): Promise<boolean> {
		return this.#control(() => this.#source.jobResume(id), 'Processing did not carry on.');
	}

	stop(id: string): Promise<boolean> {
		return this.#control(() => this.#source.jobCancel(id), 'Processing was not stopped.');
	}
}

/** The one Activity the app shows. */
export const activity = new ActivityState();
