/**
 * The mock core's workspace commands, for browser tests. `shell/mock.ts`
 * installs it and passes each command neither it nor the sermon mock
 * answers to `answer`. Only a build with `VITE_SS_MOCK=1` includes it.
 *
 * The five steps follow the row's status as the core works them out: Boundaries
 * to check (analysed), Transcript to review (approved, with a transcript),
 * Published (all done), and otherwise not analysed yet.
 *
 * Tests reach it as `window.__ssMock.workspace`: `shown` lists the folders
 * the core was asked to open (`folder:<id>` or `output`), `files` sets what
 * the file check finds, `repairs` lists repairs started, `layoutSaves`
 * counts layout saves. The layout is kept in `sessionStorage`, so a reload
 * finds it as the core would.
 */
import type {
	FileCheck,
	FileResult,
	FileState,
	FolderOutcome,
	Layout,
	RepairOutcome,
	SermonView_Serialize as SermonView,
	SoFar,
	Step_Serialize as Step,
	StepState,
	WorkspaceView_Serialize as WorkspaceView
} from '../bindings';
import { NOT_MINE } from '../activity/mock';
import { DEFAULT_LAYOUT } from './workspace.svelte';

export interface WorkspaceMockControl {
	shown: string[];
	files: { audio: FileState; waveform: FileState; original: FileState };
	repairs: string[];
	layoutSaves: number;
}

interface Needs {
	projectView: (id: string) => Promise<SermonView>;
	/** The running job's percent for `id`, if it is being processed. */
	percent: (id: string) => number | null;
}

const LAYOUT_KEY = 'ss-mock-layout';

const STEPS: [Step['key'], string, string][] = [
	['prepareAudio', 'Prepare audio', 'A working copy is made from the original'],
	['analyseService', 'Analyse the service', 'Music, Scripture, prayer and preaching are found'],
	['boundaries', 'Boundaries', 'You confirm where the sermon starts and ends'],
	['transcript', 'Transcript', 'You read and correct the text'],
	['publish', 'Publish', 'Choose the files for your audience']
];

const LOCK_PROCESS = 'Process the recording first.';
const LOCK_BOUNDARIES = 'Check the boundaries first. The transcript is written after that.';
const LOCK_WRITING = 'The transcript is being written. Publish opens when it is ready.';

function workspaceView(sermon: SermonView, processing: boolean): WorkspaceView {
	const status = sermon.status;
	const complete = status === 'Published';
	const transcript = complete || status === 'Transcript to review';
	// Every section approved, its transcript still being written.
	const writing = status.startsWith('Writing the transcript');
	const analysed = transcript || writing || status === 'Boundaries to check';
	const audio = analysed || sermon.unfinished || processing;
	const done = complete
		? 5
		: transcript || writing
			? 3
			: analysed
				? 2
				: audio && !processing
					? 1
					: 0;
	const steps = STEPS.map(([key, name, about], i): Step => {
		let locked: string | null = null;
		if (key === 'boundaries' && !analysed) locked = LOCK_PROCESS;
		if (key === 'transcript' && !transcript && !writing)
			locked = analysed ? LOCK_BOUNDARIES : LOCK_PROCESS;
		if (key === 'publish' && !transcript)
			locked = writing ? LOCK_WRITING : analysed ? LOCK_BOUNDARIES : LOCK_PROCESS;
		const state: StepState = i < done ? 'done' : i === done ? 'current' : 'toDo';
		return { key, name, about, state, locked };
	});
	return {
		sermon,
		steps,
		next: complete
			? 'publish'
			: transcript || writing
				? 'transcript'
				: analysed
					? 'boundaries'
					: null,
		writing
	};
}

const FILE_WORDS: Record<FileState, string> = {
	good: 'Matches what was saved.',
	missing: 'Missing. Repair makes it again from the original.',
	changed: 'Changed since it was made. Repair makes it again.',
	notMade: 'Not made yet. It is made when the recording is processed.'
};

function fileCheck(files: WorkspaceMockControl['files']): FileCheck {
	const results: FileResult[] = [
		{
			file: 'original',
			name: 'Original recording',
			state: files.original,
			words:
				files.original === 'good'
					? 'Found. Sermon Studio only reads it and never changes it.'
					: 'Not where it was. Put it back, or find it from the sermon’s page.'
		},
		{
			file: 'workingAudio',
			name: 'Working audio',
			state: files.audio,
			words: FILE_WORDS[files.audio]
		},
		{ file: 'waveform', name: 'Waveform', state: files.waveform, words: FILE_WORDS[files.waveform] }
	];
	const needsRepair = [files.audio, files.waveform].some((s) => s === 'missing' || s === 'changed');
	const canRepair = needsRepair && files.original === 'good';
	return {
		files: results,
		needsRepair,
		canRepair,
		summary: !needsRepair
			? 'Every saved file was checked. Nothing needs repair.'
			: canRepair
				? 'Some files need repair. Repair makes them again from the original recording. Your corrections are kept.'
				: 'Some files need repair, but the original recording is not where it was. Find it first.'
	};
}

const SAID = [
	'Good morning, church. It is good to see you all.',
	'Let us stand and sing together.',
	'Please turn with me to the book of Ruth.',
	'Where you go, I will go, and where you stay, I will stay.',
	'Faithfulness is not loud. It shows up, day after day.'
];

function clock(seconds: number): string {
	const m = Math.floor(seconds / 60);
	const s = seconds % 60;
	return `${m}:${String(s).padStart(2, '0')}`;
}

export function workspaceMock(needs: Needs) {
	const control: WorkspaceMockControl = {
		shown: [],
		files: { audio: 'good', waveform: 'good', original: 'good' },
		repairs: [],
		layoutSaves: 0
	};

	function layout(): Layout {
		try {
			const saved = sessionStorage.getItem(LAYOUT_KEY);
			if (saved) return JSON.parse(saved) as Layout;
		} catch {
			// Storage refused: the usual layout.
		}
		return { ...DEFAULT_LAYOUT };
	}

	function soFar(id: string): SoFar {
		const percent = needs.percent(id) ?? 0;
		const count = Math.min(200, Math.floor(percent / 4));
		return {
			lines: Array.from({ length: count }, (_, i) => ({
				time: clock(i * 37),
				spokenTime: `${Math.floor((i * 37) / 60)} minutes ${(i * 37) % 60} seconds`,
				text: SAID[i % SAID.length]
			})),
			partsDone: Math.floor(count / 5)
		};
	}

	async function answer(cmd: string, args: Record<string, unknown>): Promise<unknown> {
		const id = args.id as string;
		switch (cmd) {
			case 'workspace_open': {
				const sermon = await needs.projectView(id);
				return workspaceView(sermon, needs.percent(id) !== null);
			}
			case 'workspace_check_files':
				await needs.projectView(id);
				return fileCheck(control.files);
			case 'workspace_repair_files': {
				const check = fileCheck(control.files);
				if (!check.canRepair)
					return { started: false, message: check.summary } satisfies RepairOutcome;
				control.repairs.push(id);
				control.files = { ...control.files, audio: 'good', waveform: 'good' };
				return {
					started: true,
					message: 'Repairing. The files are made again from the original recording.'
				} satisfies RepairOutcome;
			}
			case 'workspace_so_far':
				return soFar(id);
			case 'project_open_folder':
				await needs.projectView(id);
				control.shown.push(`folder:${id}`);
				return { opened: true, message: null } satisfies FolderOutcome;
			case 'output_open_folder':
				control.shown.push('output');
				return { opened: true, message: null } satisfies FolderOutcome;
			case 'layout_get':
				return layout();
			case 'layout_set':
				control.layoutSaves += 1;
				try {
					sessionStorage.setItem(LAYOUT_KEY, JSON.stringify(args.layout));
				} catch {
					// Private windows may refuse.
				}
				return null;
			default:
				return NOT_MINE;
		}
	}

	return { control, answer };
}
