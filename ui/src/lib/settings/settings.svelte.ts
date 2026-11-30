/**
 * The settings sheet's state: the settings as saved, the changes not saved
 * yet, and what Sermon Studio found on this computer.
 *
 * Changes apply on Save. Until then the appearance is shown as a preview
 * on the page, so the person can see it, and Cancel or Escape puts the saved
 * look back; nothing else changes until Save.
 *
 * Opening the sheet reads the settings and the setup status. The status
 * only looks at whether the files are there: no file is hashed until the
 * person selects "Check the files".
 */
import { applyAppearance, appearance } from '../shell/appearance.svelte';
import {
	commands,
	type Appearance,
	type LibraryError,
	type PartStatus,
	type Readiness,
	type Settings,
	type SetupStatus
} from '../shell/bridge';

/** The commands the sheet uses; tests pass their own. */
export interface SettingsCommands {
	settingsGet: typeof commands.settingsGet;
	settingsSet: typeof commands.settingsSet;
	settingsChooseOutput: typeof commands.settingsChooseOutput;
	setupStatus: typeof commands.setupStatus;
	setupCheck: typeof commands.setupCheck;
	modelImportPack: typeof commands.modelImportPack;
}

export const DEFAULT_SETTINGS: Settings = {
	appearance: { theme: 'auto', textSize: 'standard', higherContrast: false, reducedMotion: false },
	recognition: { speed: 'balanced', device: 'auto', threads: 0 },
	files: { outputFolder: '' }
};

/** The word on each part's status pill, and its tone. */
export const READINESS: Record<Readiness, { word: string; tone: 'done' | 'problem' | 'neutral' }> =
	{
		checked: { word: 'Checked', tone: 'done' },
		found: { word: 'Ready', tone: 'done' },
		missing: { word: 'Missing', tone: 'problem' },
		changed: { word: 'Changed', tone: 'problem' },
		notSupported: { word: 'Cannot be used', tone: 'problem' }
	};

function words(error: LibraryError): string {
	return error.kind === 'inUse'
		? 'This library is open in another Sermon Studio window. Close that one first.'
		: error.message;
}

const copy = (s: Settings): Settings => JSON.parse(JSON.stringify(s)) as Settings;

export class SettingsFlow {
	/** The settings as saved. */
	saved: Settings = $state.raw(copy(DEFAULT_SETTINGS));
	/** The settings with the changes not saved yet. */
	draft: Settings = $state(copy(DEFAULT_SETTINGS));
	status: SetupStatus | null = $state.raw(null);
	loaded = $state(false);
	saving = $state(false);
	checking = $state(false);
	importing = $state(false);
	/** Why the settings could not be read or saved. */
	problem: string | null = $state(null);
	/** What the last model pack import did. */
	pack: { installed: boolean; message: string } | null = $state(null);

	#source: SettingsCommands;
	#read = 0;

	constructor(source: SettingsCommands = commands) {
		this.#source = source;
	}

	/** Whether anything differs from what is saved. */
	get changed(): boolean {
		return JSON.stringify(this.draft) !== JSON.stringify(this.saved);
	}

	/** Reads the settings and what is on this computer. Hashes nothing. */
	async load(): Promise<void> {
		const read = ++this.#read;
		this.loaded = false;
		this.problem = null;
		this.pack = null;
		const [got, status] = await Promise.all([
			this.#source.settingsGet(),
			this.#source.setupStatus()
		]);
		if (read !== this.#read) return;
		if (got.status === 'ok') {
			this.saved = copy(got.data);
			this.draft = copy(got.data);
		} else {
			this.problem = `Your settings could not be read. ${words(got.error)}`;
		}
		if (status.status === 'ok') this.status = status.data;
		this.loaded = got.status === 'ok';
	}

	/** Changes one part of the look, and shows it as a preview. */
	setAppearance<K extends keyof Appearance>(key: K, value: Appearance[K]): void {
		this.draft.appearance[key] = value;
		applyAppearance(this.draft.appearance);
	}

	/** Leaves without saving: the saved look comes back. */
	cancel(): void {
		++this.#read;
		applyAppearance(this.saved.appearance);
		this.draft = copy(this.saved);
	}

	/** Saves every setting. Returns whether the sheet can close. */
	async save(): Promise<boolean> {
		if (!this.loaded) return false;
		this.saving = true;
		const result = await this.#source.settingsSet(copy(this.draft));
		this.saving = false;
		if (result.status === 'error') {
			this.problem = `Your settings were not saved. ${words(result.error)}`;
			return false;
		}
		this.problem = null;
		this.saved = copy(result.data);
		this.draft = copy(result.data);
		appearance.showSaved(result.data);
		return true;
	}

	/** Asks the core for a folder (it opens the Windows folder picker). */
	async chooseOutput(): Promise<void> {
		const chosen = await this.#source.settingsChooseOutput();
		if (chosen.status === 'error') this.problem = words(chosen.error);
		else if (chosen.data !== null) this.draft.files.outputFolder = chosen.data;
	}

	/** Goes back to the usual output folder. */
	useUsualOutput(): void {
		this.draft.files.outputFolder = '';
	}

	/** Checks FFmpeg's and the speech model's files now. Takes a few seconds. */
	async check(): Promise<void> {
		this.checking = true;
		const status = await this.#source.setupCheck();
		this.checking = false;
		if (status.status === 'ok') this.status = status.data;
		else this.problem = words(status.error);
	}

	/** Imports a model pack the person chooses in the core's picker. */
	async importPack(): Promise<void> {
		this.importing = true;
		const outcome = await this.#source.modelImportPack();
		this.importing = false;
		if (outcome.status === 'error') {
			this.pack = { installed: false, message: words(outcome.error) };
			return;
		}
		if (outcome.data === null) return;
		this.pack = outcome.data;
		const status = await this.#source.setupStatus();
		if (status.status === 'ok') this.status = status.data;
	}
}

/** Whether a part needs the person to do something. */
export function needsAttention(part: PartStatus): boolean {
	return READINESS[part.readiness].tone === 'problem';
}

/** The one settings sheet the app shows. */
export const settings = new SettingsFlow();
