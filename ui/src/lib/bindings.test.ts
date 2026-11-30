// @vitest-environment jsdom
// Checks the generated bindings against a mocked core: the command names, their
// arguments, the result shapes and the event names must match what src-tauri sends.
import { afterEach, describe, expect, it } from 'vitest';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { commands, events, type Settings, type SettingsChanged } from './bindings';

afterEach(() => clearMocks());

const settings: Settings = {
	appearance: { theme: 'dark', textSize: 'large', higherContrast: true, reducedMotion: false },
	recognition: { speed: 'mostAccurate', device: 'processor', threads: 2 },
	files: { outputFolder: '' }
};

describe('bindings', () => {
	it('sends library_list with its arguments by name', async () => {
		let seen: unknown;
		mockIPC((cmd, args) => {
			if (cmd !== 'library_list') throw new Error(`unexpected command ${cmd}`);
			seen = args;
			return { items: [], next: null, total: 0, linesSkipped: false, sequence: 3 };
		});

		const result = await commands.libraryList('needsYou', 'grace', 'title', 'cursor', 50);

		expect(seen).toEqual({
			filter: 'needsYou',
			query: 'grace',
			sort: 'title',
			after: 'cursor',
			limit: 50
		});
		expect(result).toEqual({
			status: 'ok',
			data: { items: [], next: null, total: 0, linesSkipped: false, sequence: 3 }
		});
	});

	it('sends project_remove and project_restore with the ids', async () => {
		const seen: [string, unknown][] = [];
		mockIPC((cmd, args) => {
			seen.push([cmd, args]);
			return { count: 2, sequence: 4 };
		});

		await commands.projectRemove(['a', 'b']);
		await commands.projectRestore(['a']);

		expect(seen).toEqual([
			['project_remove', { ids: ['a', 'b'] }],
			['project_restore', { ids: ['a'] }]
		]);
	});

	it('saves settings and hears settingsChanged', async () => {
		mockIPC(
			async (cmd, args) => {
				if (cmd !== 'settings_set') throw new Error(`unexpected command ${cmd}`);
				const sent = (args as { settings: Settings }).settings;
				await emit('settings-changed', { sequence: 1, settings: sent } satisfies SettingsChanged);
				return sent;
			},
			{ shouldMockEvents: true }
		);

		const heard: SettingsChanged[] = [];
		const stop = await events.settingsChanged.listen((event) => {
			heard.push(event.payload);
		});
		const result = await commands.settingsSet(settings);
		stop();

		expect(result).toEqual({ status: 'ok', data: settings });
		expect(heard).toEqual([{ sequence: 1, settings }]);
	});

	it('returns a typed error', async () => {
		// The core rejects with the serialised error itself, not an Error instance.
		// eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
		mockIPC(() => Promise.reject({ kind: 'inUse' }));

		const result = await commands.libraryCount();

		expect(result).toEqual({ status: 'error', error: { kind: 'inUse' } });
	});
});
