// @vitest-environment jsdom
// Checks the generated bindings against a mocked core: the command name, its
// arguments, the result shape and the event name must match what src-tauri sends.
import { afterEach, describe, expect, it } from 'vitest';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { commands, events, type PingReceived } from './bindings';

afterEach(() => clearMocks());

describe('bindings', () => {
	it('calls ping and hears the pingReceived event', async () => {
		mockIPC(
			async (cmd, args) => {
				if (cmd !== 'ping') throw new Error(`unexpected command ${cmd}`);
				const { message } = args as { message: string };
				await emit('ping-received', { sequence: 1, message } satisfies PingReceived);
				return { sequence: 1, reply: message };
			},
			{ shouldMockEvents: true }
		);

		const heard: PingReceived[] = [];
		const stop = await events.pingReceived.listen((event) => {
			heard.push(event.payload);
		});
		const result = await commands.ping('hello');
		stop();

		expect(result).toEqual({ status: 'ok', data: { sequence: 1, reply: 'hello' } });
		expect(heard).toEqual([{ sequence: 1, message: 'hello' }]);
	});

	it('returns a typed error', async () => {
		// The core rejects with the serialised error itself, not an Error instance.
		// eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
		mockIPC(() => Promise.reject({ kind: 'emptyMessage' }));

		const result = await commands.ping(' ');

		expect(result).toEqual({ status: 'error', error: { kind: 'emptyMessage' } });
	});
});
