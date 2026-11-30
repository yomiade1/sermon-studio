// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { toasts } from '../components/toasts.svelte';
import { applyAppearance } from '../shell/appearance.svelte';
import type { Settings, SetupStatus } from '../shell/bridge';
import SettingsSheet from './SettingsSheet.svelte';
import { DEFAULT_SETTINGS, SettingsFlow, type SettingsCommands } from './settings.svelte';

afterEach(() => {
	clearMocks();
	toasts.clear();
	applyAppearance(DEFAULT_SETTINGS.appearance);
});

const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data });

const STATUS: SetupStatus = {
	ffmpeg: { readiness: 'found', words: 'The audio and video tool is installed.' },
	model: { readiness: 'missing', words: 'The speech model is not installed yet.' },
	processor: { readiness: 'checked', words: 'This processor can run the speech engine.' },
	mostThreads: 3,
	usualOutputFolder: 'Documents\\SermonStudio\\output'
};

/** A core that keeps the settings it is given and counts checks that hash. */
function core(start: Settings = DEFAULT_SETTINGS) {
	let held: Settings = JSON.parse(JSON.stringify(start)) as Settings;
	const calls: string[] = [];
	let hashes = 0;
	const source: SettingsCommands = {
		settingsGet: () => {
			calls.push('get');
			return ok(JSON.parse(JSON.stringify(held)) as Settings);
		},
		settingsSet: (s) => {
			calls.push('set');
			held = JSON.parse(JSON.stringify(s)) as Settings;
			return ok(held);
		},
		settingsChooseOutput: () => {
			calls.push('choose');
			return ok('D:\\Church\\Sermons');
		},
		setupStatus: () => {
			calls.push('status');
			return ok(STATUS);
		},
		setupCheck: () => {
			calls.push('check');
			hashes += 2;
			return ok({ ...STATUS, ffmpeg: { readiness: 'checked' as const, words: 'Unchanged.' } });
		},
		modelImportPack: () => {
			calls.push('pack');
			return ok({
				installed: false,
				message: 'The model pack is not signed by Sermon Studio, so it cannot be trusted.'
			});
		}
	};
	return { source, calls, saved: () => held, hashes: () => hashes };
}

describe('the settings flow', () => {
	it('round-trips every setting through Save', async () => {
		mockIPC(() => null, { shouldMockEvents: true });
		const c = core();
		const flow = new SettingsFlow(c.source);
		await flow.load();
		expect(flow.changed).toBe(false);
		flow.draft.recognition = { speed: 'mostAccurate', device: 'processor', threads: 2 };
		flow.setAppearance('theme', 'dark');
		await flow.chooseOutput();
		expect(flow.changed).toBe(true);
		expect(await flow.save()).toBe(true);
		const wanted: Settings = {
			appearance: { ...DEFAULT_SETTINGS.appearance, theme: 'dark' },
			recognition: { speed: 'mostAccurate', device: 'processor', threads: 2 },
			files: { outputFolder: 'D:\\Church\\Sermons' }
		};
		expect(c.saved()).toEqual(wanted);

		const again = new SettingsFlow(c.source);
		await again.load();
		expect(again.draft).toEqual(wanted);
		expect(again.saved).toEqual(wanted);
		again.useUsualOutput();
		expect(again.draft.files.outputFolder).toBe('');
	});

	it('opening reads the settings and looks at the files, but hashes nothing', async () => {
		const c = core();
		const flow = new SettingsFlow(c.source);
		await flow.load();
		await flow.load();
		expect(c.calls).toEqual(['get', 'status', 'get', 'status']);
		expect(c.hashes()).toBe(0);
		await flow.check();
		expect(c.hashes()).toBe(2);
		expect(flow.status?.ffmpeg.readiness).toBe('checked');
	});

	it('Cancel puts the saved look back and keeps nothing', async () => {
		const c = core();
		const flow = new SettingsFlow(c.source);
		await flow.load();
		flow.setAppearance('theme', 'dark');
		expect(document.documentElement.dataset.theme).toBe('dark');
		flow.cancel();
		expect(document.documentElement.dataset.theme).toBeUndefined();
		expect(flow.draft).toEqual(DEFAULT_SETTINGS);
		expect(c.calls).not.toContain('set');
	});

	it('says why settings were not saved', async () => {
		const c = core();
		const flow = new SettingsFlow({
			...c.source,
			settingsSet: () =>
				Promise.resolve({
					status: 'error' as const,
					error: {
						kind: 'unavailable' as const,
						message: 'Choose a whole folder, such as one in Documents, for your files.'
					}
				})
		});
		await flow.load();
		expect(await flow.save()).toBe(false);
		expect(flow.problem).toBe(
			'Your settings were not saved. Choose a whole folder, such as one in Documents, for your files.'
		);
	});
});

describe('the settings sheet', () => {
	async function opened() {
		mockIPC(() => null, { shouldMockEvents: true });
		const c = core();
		const flow = new SettingsFlow(c.source);
		const user = userEvent.setup();
		const result = render(SettingsSheet, { open: true, flow });
		await screen.findByText('The audio and video tool is installed.');
		return { ...c, flow, user, ...result };
	}

	it('is named, keyboard operable and passes axe, with the advanced choices behind a disclosure', async () => {
		const { container, user, flow } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Settings' });
		await expectNoAxeViolations(container);
		for (const name of ['Recognition', 'Files', 'Appearance', 'This computer'])
			expect(within(sheet).getByRole('heading', { name })).toBeTruthy();
		const speed = within(sheet).getByRole('radiogroup', { name: 'Speed or accuracy' });
		expect(
			within(speed).getByRole('radio', { name: 'Balanced' }).getAttribute('aria-checked')
		).toBe('true');
		within(speed).getByRole('radio', { name: 'Balanced' }).focus();
		await user.keyboard('{ArrowRight}');
		expect(flow.draft.recognition.speed).toBe('mostAccurate');

		const more = within(sheet).getByText('More recognition choices');
		const disclosure = more.closest('details');
		expect(disclosure?.open).toBe(false);
		await user.click(more);
		expect(disclosure?.open).toBe(true);
		await user.selectOptions(
			within(sheet).getByRole('combobox', { name: 'Where recognition runs' }),
			'processor'
		);
		await user.selectOptions(
			within(sheet).getByRole('combobox', { name: 'Processor threads' }),
			'2'
		);
		expect(flow.draft.recognition).toEqual({
			speed: 'mostAccurate',
			device: 'processor',
			threads: 2
		});
		const threads = within(sheet).getByRole('combobox', { name: 'Processor threads' });
		expect(
			within(threads)
				.getAllByRole('option')
				.map((o) => o.textContent)
		).toEqual(['As many as suit this computer (3)', '1', '2', '3']);
		await expectNoAxeViolations(container);
	});

	it('changes apply on Save', async () => {
		const { user, saved, calls } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Settings' });
		await user.click(within(sheet).getByRole('radio', { name: 'Faster' }));
		await user.click(within(sheet).getByRole('button', { name: /Change/ }));
		expect(await within(sheet).findByText('D:\\Church\\Sermons')).toBeTruthy();
		expect(calls).not.toContain('set');
		await user.click(within(sheet).getByRole('button', { name: 'Save' }));
		await vi.waitFor(() => expect(saved().recognition.speed).toBe('faster'));
		expect(saved().files.outputFolder).toBe('D:\\Church\\Sermons');
		expect(toasts.items.map((t) => t.message)).toContain('Settings saved.');
	});

	it('Escape cancels: nothing is saved and the look goes back', async () => {
		const { user, calls } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Settings' });
		await user.click(within(sheet).getByRole('radio', { name: 'Dark' }));
		expect(document.documentElement.dataset.theme).toBe('dark');
		await user.keyboard('{Escape}');
		await vi.waitFor(() => expect(document.documentElement.dataset.theme).toBeUndefined());
		expect(calls).not.toContain('set');
	});

	it('imports a model pack through the core and says why it was refused', async () => {
		const { user, calls } = await opened();
		await user.click(screen.getByRole('button', { name: 'Import a model pack…' }));
		expect(
			await screen.findByText(
				'The model pack is not signed by Sermon Studio, so it cannot be trusted.'
			)
		).toBeTruthy();
		expect(calls).toContain('pack');
		await user.click(screen.getByRole('button', { name: 'Check the files' }));
		await vi.waitFor(() => expect(calls).toContain('check'));
	});
});
