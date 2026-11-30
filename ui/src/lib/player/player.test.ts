import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { cycleRegion } from '../shell/regions';
import type { AudioEngine, EngineEvent } from './engine';
import { clock, spoken } from './format';
import { listenForKeys, playerAction } from './keys';
import { connectMediaKeys, describeToSession } from './media-session';
import { timecodeAt, timeOf } from './mock-audio';
import { Player, POSITION_RATE, type FrameClock, type Timer } from './player.svelte';
import { mediaPath, type AudioSource } from './source';
import TransportBar from './TransportBar.svelte';
import sources from './TransportBar.svelte?raw';

/** An engine that plays on a clock the test moves. */
class FakeEngine implements AudioEngine {
	paused = true;
	duration = 0;
	rate = 1;
	volume = 1;
	output = null;
	url: string | null = null;
	#time = 0;
	constructor(readonly emit: (e: EngineEvent) => void) {}
	get time() {
		return this.#time;
	}
	set time(t: number) {
		this.#time = t;
		this.emit('seeked');
	}
	/** Moves the audio on by `ms` of real time. */
	advance(ms: number) {
		if (!this.paused) this.#time = Math.min(this.duration, this.#time + (ms / 1000) * this.rate);
	}
	load(url: string | null) {
		this.url = url;
		this.paused = true;
		this.duration = 0;
		this.#time = 0;
		if (url) this.emit('loading');
	}
	/** The audio says how long it is and that it can play. */
	finishLoading(duration = 600) {
		this.duration = duration;
		this.emit('duration');
		this.emit('ready');
	}
	play() {
		this.paused = false;
		this.emit('play');
		return Promise.resolve();
	}
	pause() {
		if (this.paused) return;
		this.paused = true;
		this.emit('pause');
	}
	destroy() {}
}

/** A frame clock and timers the test runs by hand. */
function harness() {
	let now = 0;
	let frames = new Map<number, (t: number) => void>();
	let timers = new Map<number, { at: number; fn: () => void }>();
	let ids = 0;
	let engine: FakeEngine | null = null;
	const clockApi: FrameClock = {
		request: (fn) => (frames.set(++ids, fn), ids),
		cancel: (id) => void frames.delete(id)
	};
	const timer: Timer = {
		set: (fn, ms) => (timers.set(++ids, { at: now + ms, fn }), ids),
		clear: (id) => void timers.delete(id)
	};
	const player = new Player({
		engine: (emit) => (engine = new FakeEngine(emit)),
		clock: clockApi,
		timer,
		url: (s) => Promise.resolve(`test://${mediaPath(s)}`)
	});
	return {
		player,
		get engine() {
			if (!engine) throw new Error('no engine yet');
			return engine;
		},
		/** Runs frames every `frameMs` for `ms`, moving the audio with them. */
		run(ms: number, frameMs = 1000 / 60) {
			const end = now + ms;
			while (now + frameMs <= end + 1e-9) {
				now += frameMs;
				engine?.advance(frameMs);
				for (const [id, t] of [...timers]) {
					if (t.at <= now) {
						timers.delete(id);
						t.fn();
					}
				}
				const due = frames;
				frames = new Map();
				for (const fn of due.values()) fn(now);
			}
		},
		get pendingTimers() {
			return timers.size;
		},
		reset() {
			timers = new Map();
		}
	};
}

async function loaded(duration = 600) {
	const h = harness();
	h.player.load({ project: 'job_1', kind: 'service' }, { title: 'Grace in the storm' });
	await Promise.resolve();
	await Promise.resolve();
	h.engine.finishLoading(duration);
	return h;
}

describe('the player', () => {
	it('asks for audio by project and kind, never by path', async () => {
		const h = await loaded();
		expect(h.engine.url).toBe('test://job_1/service');
		expect(mediaPath({ project: 'job 1/..', kind: 'sermon', cut: 'cut_2' })).toBe(
			'job%201%2F../sermon/cut_2'
		);
		expect(h.player.status).toBe('ready');
		expect(h.player.duration).toBe(600);
	});

	it('plays, pauses, seeks and skips 10 seconds, inside the audio', async () => {
		const h = await loaded(60);
		await h.player.play();
		expect(h.player.playing).toBe(true);
		h.run(1000);
		expect(h.player.position).toBeCloseTo(1, 1);
		h.player.pause();
		expect(h.player.playing).toBe(false);
		h.player.seek(12.345);
		expect(h.engine.time).toBe(12.345);
		expect(h.player.position).toBe(12.345);
		h.player.skip(10);
		expect(h.engine.time).toBeCloseTo(22.345, 6);
		h.player.skip(-30);
		expect(h.engine.time).toBe(0);
		h.player.seek(500);
		expect(h.engine.time).toBe(60);
		h.player.seek(Number.NaN);
		expect(h.engine.time).toBe(0);
	});

	it('keeps speed between 0.75× and 2× and volume between 0 and 1', async () => {
		const h = await loaded();
		h.player.setRate(1.5);
		expect(h.engine.rate).toBe(1.5);
		h.player.setRate(0.5);
		expect(h.player.rate).toBe(0.75);
		h.player.setRate(3);
		expect(h.player.rate).toBe(2);
		h.player.setVolume(0.4);
		expect(h.engine.volume).toBe(0.4);
		h.player.setMuted(true);
		expect(h.engine.volume).toBe(0);
		h.player.setVolume(1.5);
		expect(h.player.volume).toBe(1);
		expect(h.player.muted).toBe(false);
		expect(h.engine.volume).toBe(1);
	});

	it('sends the position 30 times a second while playing', async () => {
		const h = await loaded();
		const seen: number[] = [];
		h.player.onPosition((s) => seen.push(s));
		await h.player.play();
		h.run(2000);
		expect(seen.length).toBeGreaterThanOrEqual(2 * POSITION_RATE - 2);
		expect(seen.length).toBeLessThanOrEqual(2 * POSITION_RATE + 2);
		// The same on a 144 Hz screen.
		seen.length = 0;
		h.run(2000, 1000 / 144);
		expect(seen.length).toBeGreaterThanOrEqual(2 * POSITION_RATE - 4);
		expect(seen.length).toBeLessThanOrEqual(2 * POSITION_RATE + 2);
		// Once on pausing, then nothing while paused, except a seek.
		seen.length = 0;
		h.player.pause();
		h.run(1000);
		expect(seen).toEqual([h.player.position]);
		h.player.seek(30);
		expect(seen.at(-1)).toBe(30);
	});

	it('stops a range preview by itself at its end', async () => {
		const h = await loaded();
		await h.player.playRange(5, 7.5);
		expect(h.player.preview).toEqual({ start: 5, end: 7.5 });
		h.run(3000, 1);
		expect(h.player.playing).toBe(false);
		expect(h.player.preview).toBeNull();
		expect(h.engine.time).toBeGreaterThanOrEqual(7.5);
		expect(h.engine.time).toBeLessThan(7.5 + 0.02);
	});

	it('stops a preview on time at double speed, and even with no frames', async () => {
		const h = await loaded();
		h.player.setRate(2);
		await h.player.playRange(10, 12);
		// One frame at the start, then none (a hidden window): the timer stops it.
		h.run(1000, 1000);
		h.run(50, 1);
		expect(h.player.playing).toBe(false);
		expect(h.engine.time).toBeGreaterThanOrEqual(12);
		expect(h.engine.time).toBeLessThan(12.1);
	});

	it('a seek or Play during a preview lets playing carry on', async () => {
		const h = await loaded();
		await h.player.playRange(5, 6);
		h.player.seek(20);
		expect(h.player.preview).toBeNull();
		h.run(2000);
		expect(h.player.playing).toBe(true);
		expect(h.pendingTimers).toBe(0);
	});

	it('loads and clears without waiting, and a missing file says so', async () => {
		const h = harness();
		h.player.load({ project: 'job_1', kind: 'service' }, { at: 42 });
		expect(h.player.status).toBe('loading');
		await Promise.resolve();
		await Promise.resolve();
		h.engine.finishLoading(100);
		expect(h.engine.time).toBe(42);
		h.engine.emit('error');
		expect(h.player.status).toBe('missing');
		await h.player.play();
		expect(h.player.playing).toBe(false);
		h.player.clear();
		expect(h.player.status).toBe('empty');
		expect(h.engine.url).toBeNull();
		expect(h.player.source).toBeNull();
	});

	it('a later load wins over an earlier one still finding its address', async () => {
		let release: (url: string) => void = () => {};
		const made: { engine?: FakeEngine } = {};
		const player = new Player({
			engine: (emit) => (made.engine = new FakeEngine(emit)),
			url: (s: AudioSource) =>
				s.project === 'slow'
					? new Promise<string>((done) => (release = done))
					: Promise.resolve(`test://${s.project}`)
		});
		player.load({ project: 'slow', kind: 'service' });
		player.load({ project: 'fast', kind: 'service' });
		await Promise.resolve();
		await Promise.resolve();
		release('test://slow');
		await Promise.resolve();
		expect(made.engine?.url).toBe('test://fast');
	});
});

describe('the player keys', () => {
	function key(init: KeyboardEventInit, target: EventTarget = window) {
		const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
		target.dispatchEvent(e);
		return e;
	}

	it('knows Ctrl+Space, Ctrl+Left and Ctrl+Right, and nothing else', () => {
		const k = (init: KeyboardEventInit) => playerAction(new KeyboardEvent('keydown', init));
		expect(k({ ctrlKey: true, code: 'Space', key: ' ' })).toBe('toggle');
		expect(k({ ctrlKey: true, key: 'ArrowLeft' })).toBe('back');
		expect(k({ ctrlKey: true, key: 'ArrowRight' })).toBe('forward');
		expect(k({ key: ' ', code: 'Space' })).toBeNull();
		expect(k({ ctrlKey: true, shiftKey: true, key: 'ArrowLeft' })).toBeNull();
		expect(k({ ctrlKey: true, altKey: true, key: 'ArrowRight' })).toBeNull();
		expect(k({ ctrlKey: true, key: 'k' })).toBeNull();
	});

	it('work while typing in a text field, before the field sees them', async () => {
		const h = await loaded();
		const stop = listenForKeys(h.player);
		const field = document.createElement('textarea');
		document.body.append(field);
		field.focus();
		const fieldSaw = vi.fn();
		field.addEventListener('keydown', fieldSaw);

		const e = key({ ctrlKey: true, code: 'Space', key: ' ' }, field);
		await Promise.resolve();
		expect(e.defaultPrevented).toBe(true);
		expect(fieldSaw).not.toHaveBeenCalled();
		expect(h.player.playing).toBe(true);
		h.player.pause();
		h.player.seek(30);
		key({ ctrlKey: true, key: 'ArrowLeft' }, field);
		expect(h.engine.time).toBe(20);
		key({ ctrlKey: true, key: 'ArrowRight' }, field);
		key({ ctrlKey: true, key: 'ArrowRight' }, field);
		expect(h.engine.time).toBe(40);
		// Ordinary typing is left alone.
		const typed = key({ key: 'a' }, field);
		expect(typed.defaultPrevented).toBe(false);
		expect(fieldSaw).toHaveBeenCalledTimes(1);
		stop();
		field.remove();
	});

	it('do nothing while no audio is loaded', () => {
		const h = harness();
		const stop = listenForKeys(h.player);
		const e = key({ ctrlKey: true, key: 'ArrowLeft' });
		expect(e.defaultPrevented).toBe(false);
		stop();
	});
});

describe('the media keys', () => {
	function fakeSession() {
		const handlers = new Map<string, MediaSessionActionHandler | null>();
		const session = {
			metadata: null as MediaMetadata | null,
			playbackState: 'none' as MediaSessionPlaybackState,
			positions: [] as MediaPositionState[],
			setActionHandler(action: MediaSessionAction, handler: MediaSessionActionHandler | null) {
				handlers.set(action, handler);
			},
			setPositionState(state?: MediaPositionState) {
				if (state) this.positions.push(state);
			}
		};
		const press = (action: MediaSessionAction, details: Partial<MediaSessionActionDetails> = {}) =>
			handlers.get(action)?.({ action, ...details });
		return { session, handlers, press };
	}

	it('play, pause, stop, back, forward, previous, next and seek', async () => {
		const h = await loaded();
		const { session, handlers, press } = fakeSession();
		const stop = connectMediaKeys(h.player, session);
		press('play');
		await Promise.resolve();
		expect(h.player.playing).toBe(true);
		press('pause');
		expect(h.player.playing).toBe(false);
		h.player.seek(100);
		press('seekbackward');
		expect(h.engine.time).toBe(90);
		press('seekforward', { seekOffset: 5 });
		expect(h.engine.time).toBe(95);
		press('previoustrack');
		expect(h.engine.time).toBe(85);
		press('nexttrack');
		expect(h.engine.time).toBe(95);
		press('seekto', { seekTime: 12.5 });
		expect(h.engine.time).toBe(12.5);
		await h.player.play();
		press('stop');
		expect(h.player.playing).toBe(false);
		stop();
		expect([...handlers.values()].every((x) => x === null)).toBe(true);
	});

	it('tells the overlay what is playing and where', async () => {
		const h = await loaded(600);
		const { session } = fakeSession();
		h.player.seek(30);
		describeToSession(h.player, session);
		expect(session.playbackState).toBe('paused');
		expect(session.positions.at(-1)).toEqual({ duration: 600, playbackRate: 1, position: 30 });
		h.player.clear();
		describeToSession(h.player, session);
		expect(session.playbackState).toBe('none');
	});
});

describe('the transport bar', () => {
	it('is named, has every control, and has no axe problems', async () => {
		const h = await loaded(5400);
		const { container } = render(TransportBar, { player: h.player });
		expect(screen.getByRole('region', { name: 'Player' })).toBeTruthy();
		for (const name of ['Back 10 seconds', 'Play', 'Forward 10 seconds', 'Mute']) {
			expect(screen.getByRole('button', { name })).toBeTruthy();
		}
		const position = screen.getByRole('slider', { name: 'Position' });
		expect(position.getAttribute('aria-valuetext')).toBe('0 seconds of 1 hour, 30 minutes');
		expect(screen.getByRole('slider', { name: 'Volume' }).getAttribute('aria-valuetext')).toBe(
			'100%'
		);
		expect(screen.getByRole('combobox', { name: 'Speed' })).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it('plays and pauses, moves and changes speed and volume', async () => {
		const user = userEvent.setup();
		const h = await loaded(600);
		render(TransportBar, { player: h.player });
		await user.click(screen.getByRole('button', { name: 'Play' }));
		expect(h.player.playing).toBe(true);
		await user.click(screen.getByRole('button', { name: 'Pause' }));
		expect(h.player.playing).toBe(false);
		await user.click(screen.getByRole('button', { name: 'Forward 10 seconds' }));
		expect(h.engine.time).toBe(10);
		await user.click(screen.getByRole('button', { name: 'Back 10 seconds' }));
		expect(h.engine.time).toBe(0);
		await fireEvent.input(screen.getByRole('slider', { name: 'Position' }), {
			target: { value: '125' }
		});
		expect(h.engine.time).toBe(125);
		flushSync();
		expect(screen.getByRole('slider', { name: 'Position' }).getAttribute('aria-valuetext')).toBe(
			'2 minutes, 5 seconds of 10 minutes'
		);
		await user.selectOptions(screen.getByRole('combobox', { name: 'Speed' }), '1.5');
		expect(h.engine.rate).toBe(1.5);
		await fireEvent.input(screen.getByRole('slider', { name: 'Volume' }), {
			target: { value: '40' }
		});
		expect(h.engine.volume).toBeCloseTo(0.4);
		const mute = screen.getByRole('button', { name: 'Mute' });
		await user.click(mute);
		expect(mute.getAttribute('aria-pressed')).toBe('true');
		expect(h.engine.volume).toBe(0);
	});

	it('says when the audio is not ready, with controls off, and no axe problems', async () => {
		const h = await loaded();
		h.engine.emit('error');
		const { container } = render(TransportBar, { player: h.player });
		expect(screen.getByRole('status').textContent).toBe(
			'The audio for this sermon is not ready yet.'
		);
		expect(screen.getByRole('button', { name: 'Play' }).hasAttribute('disabled')).toBe(true);
		await expectNoAxeViolations(container);
	});

	it('is a part of the window that F6 reaches, also inside the page', async () => {
		const h = await loaded();
		const main = document.createElement('main');
		main.setAttribute('data-region', '');
		main.tabIndex = -1;
		main.innerHTML = '<button>In the page</button>';
		document.body.append(main);
		render(TransportBar, { props: { player: h.player }, target: main });
		const page = screen.getByRole('button', { name: 'In the page' });
		page.focus();
		cycleRegion(false);
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Back 10 seconds' }));
		cycleRegion(false);
		expect(document.activeElement).toBe(page);
		main.remove();
	});

	it('uses tokens, not colours', () => {
		expect(sources).not.toMatch(/#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i);
	});
});

describe('times', () => {
	it('on a clock and in words', () => {
		expect(clock(0)).toBe('0:00');
		expect(clock(65.9)).toBe('1:05');
		expect(clock(3723)).toBe('1:02:03');
		expect(spoken(0)).toBe('0 seconds');
		expect(spoken(61)).toBe('1 minute, 1 second');
		expect(spoken(3600)).toBe('1 hour');
	});

	it('the synthetic recording tells the time from one sample', () => {
		for (const t of [0.001, 3.25, 7.9, 12.345, 50.02, 81.5]) {
			expect(timeOf(timecodeAt(t), t + 0.3)).toBeCloseTo(t, 6);
		}
	});
});
