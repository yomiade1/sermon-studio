/**
 * Appearance: theme, text size, higher contrast and reduced motion.
 *
 * Saved in the library through `settings_get` and `settings_set`, and shown by
 * attributes on <html> that tokens.css and shell.css read:
 * `data-theme`, `data-contrast="more"`, `data-motion="less"` and
 * `data-text-size="large" | "extra-large"`.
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

	/** Reads the saved appearance and shows it. */
	async load(): Promise<void> {
		const result = await commands.settingsGet();
		if (result.status === 'ok') this.#show(result.data);
		else this.problem = 'Your appearance settings could not be read, so the usual look is shown.';
	}

	/** Follows changes made in another window. Returns a function that stops. */
	async follow(): Promise<() => void> {
		return events.settingsChanged.listen((e) => {
			if (e.payload.sequence > this.#sequence) {
				this.#sequence = e.payload.sequence;
				this.#show(e.payload.settings);
			}
		});
	}

	/** Changes one part, shows it at once and saves it. */
	async set<K extends keyof Appearance>(key: K, value: Appearance[K]): Promise<void> {
		const next: Appearance = { ...this.current, [key]: value };
		this.current = next;
		applyAppearance(next);
		const result = await commands.settingsSet({ appearance: next });
		this.problem =
			result.status === 'ok' ? null : 'That change shows now, but it could not be saved.';
	}

	#show(settings: Settings) {
		this.current = { ...settings.appearance };
		applyAppearance(this.current);
	}
}

export const appearance = new AppearanceState();
