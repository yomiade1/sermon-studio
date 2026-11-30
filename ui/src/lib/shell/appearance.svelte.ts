/**
 * Appearance: theme, text size, higher contrast and reduced motion.
 *
 * Saved in the library through `settings_get` and `settings_set`, and shown by
 * attributes on <html> that tokens.css and shell.css read:
 * `data-theme`, `data-contrast="more"`, `data-motion="less"` and
 * `data-text-size="large" | "extra-large"`.
 *
 * The settings sheet edits a copy and saves on Save (`settings/`). The
 * command palette's "Switch between light and dark" saves at once, with the
 * other settings as they were saved.
 */
import { commands, events, type Appearance, type Settings } from './bridge';

export const DEFAULT_APPEARANCE: Appearance = {
	theme: 'auto',
	textSize: 'standard',
	higherContrast: false,
	reducedMotion: false
};

const TEXT_SIZE_ATTR: Record<Appearance['textSize'], string | undefined> = {
	standard: undefined,
	large: 'large',
	extraLarge: 'extra-large'
};

function setAttr(root: HTMLElement, name: string, value: string | undefined) {
	if (value === undefined) root.removeAttribute(name);
	else root.setAttribute(name, value);
}

/** Puts `a` on <html> (or `root`). */
export function applyAppearance(a: Appearance, root: HTMLElement = document.documentElement) {
	setAttr(root, 'data-theme', a.theme === 'auto' ? undefined : a.theme);
	setAttr(root, 'data-contrast', a.higherContrast ? 'more' : undefined);
	setAttr(root, 'data-motion', a.reducedMotion ? 'less' : undefined);
	setAttr(root, 'data-text-size', TEXT_SIZE_ATTR[a.textSize]);
}

class AppearanceState {
	current: Appearance = $state({ ...DEFAULT_APPEARANCE });
	/** Words for the person when saving fails. */
	problem: string | null = $state(null);
	#sequence = 0;
	/** Every setting as last saved, so a change here keeps the others. */
	#saved: Settings | null = null;

	/** Reads the saved appearance and shows it. */
	async load(): Promise<void> {
		const result = await commands.settingsGet();
		if (result.status === 'ok') this.showSaved(result.data);
		else this.problem = 'Your appearance settings could not be read, so the usual look is shown.';
	}

	/** Follows changes made in another window. Returns a function that stops. */
	async follow(): Promise<() => void> {
		return events.settingsChanged.listen((e) => {
			if (e.payload.sequence > this.#sequence) {
				this.#sequence = e.payload.sequence;
				this.showSaved(e.payload.settings);
			}
		});
	}

	/** Changes one part, shows it at once and saves it with the other settings. */
	async set<K extends keyof Appearance>(key: K, value: Appearance[K]): Promise<void> {
		const next: Appearance = { ...this.current, [key]: value };
		this.current = next;
		applyAppearance(next);
		if (!this.#saved) {
			// The other settings were never read; saving now would lose them.
			this.problem = 'That change shows now, but it could not be saved.';
			return;
		}
		const result = await commands.settingsSet({ ...this.#saved, appearance: next });
		if (result.status === 'ok') this.#saved = result.data;
		this.problem =
			result.status === 'ok' ? null : 'That change shows now, but it could not be saved.';
	}

	/** Shows the settings as saved. */
	showSaved(settings: Settings) {
		this.#saved = settings;
		this.current = { ...settings.appearance };
		applyAppearance(this.current);
	}
}

export const appearance = new AppearanceState();
