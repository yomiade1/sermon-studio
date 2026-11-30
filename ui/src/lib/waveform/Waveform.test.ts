import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import type { Bounds, BoundsChange } from './bounds';
import { dragging } from './drag.svelte';
import { SECTIONS, SERVICE_MS, syntheticLoader } from './synthetic';
import Waveform from './Waveform.svelte';

const MIN = 60_000;
const WIDTH = 900;

function setup(extra: Record<string, unknown> = {}) {
	const onboundschange = vi.fn<(b: Bounds, how: BoundsChange) => void>();
	const onseek = vi.fn<(ms: number) => void>();
	const ondragchange = vi.fn<(d: boolean) => void>();
	const result = render(Waveform, {
		durationMs: SERVICE_MS,
		loadPeaks: syntheticLoader(),
		startMs: 26 * MIN,
		endMs: 74 * MIN,
		positionMs: 30 * MIN,
		sections: SECTIONS,
		onboundschange,
		onseek,
		ondragchange,
		...extra
	});
	return { ...result, onboundschange, onseek, ondragchange };
}

const start = () => screen.getByRole('slider', { name: 'Sermon start' });
const end = () => screen.getByRole('slider', { name: 'Sermon end' });
const playhead = () => screen.getByRole('slider', { name: 'Playhead' });
/** The x of a time when the whole service is shown. */
const xOf = (ms: number) => (ms / SERVICE_MS) * WIDTH;

beforeEach(() => {
	// jsdom has no layout and no canvas: give the stage a size and draw nothing.
	vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(WIDTH);
	vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(128);
	vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
});

afterEach(() => {
	vi.restoreAllMocks();
});

describe('Waveform', () => {
	it('is a named group with three named sliders that speak times, and has no axe problems', async () => {
		const { container } = setup();
		expect(screen.getByRole('group', { name: 'Waveform' })).toBeTruthy();
		expect(start().getAttribute('aria-valuetext')).toBe(
			'26 minutes 0 seconds from the start of the recording'
		);
		expect(end().getAttribute('aria-valuenow')).toBe(String(74 * 60));
		expect(end().getAttribute('aria-valuemin')).toBe(String(26 * 60 + 1));
		expect(start().getAttribute('aria-valuemax')).toBe(String(74 * 60 - 1));
		expect(playhead().getAttribute('aria-valuetext')).toBe('30 minutes 0 seconds');
		expect(start().getAttribute('aria-describedby')).toBeTruthy();
		for (const name of [
			'Zoom in',
			'Zoom out',
			'Earlier',
			'Later',
			'Whole service',
			'Show the sermon'
		])
			expect(screen.getByRole('button', { name })).toBeTruthy();
		expect(
			screen.getByRole('list', { name: 'Parts of the service, best guesses' }).textContent
		).toContain('Bible reading (Scripture): 22 minutes 0 seconds to 26 minutes 0 seconds');
		await expectNoAxeViolations(container);
	});

	it('the handles take 1.1.1’s keys and commit each one', async () => {
		const user = userEvent.setup();
		const { onboundschange } = setup();
		start().focus();
		await user.keyboard('{ArrowLeft}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 26 * MIN - 1000, endMs: 74 * MIN },
			'key'
		);
		await user.keyboard('{Shift>}{ArrowRight}{/Shift}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 26 * MIN + 9000, endMs: 74 * MIN },
			'key'
		);
		await user.keyboard('{Alt>}{ArrowRight}{/Alt}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 26 * MIN + 9100, endMs: 74 * MIN },
			'key'
		);
		expect(start().getAttribute('aria-valuetext')).toBe(
			'26 minutes 9.1 seconds from the start of the recording'
		);
		await user.keyboard('{PageDown}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 25 * MIN + 59_100, endMs: 74 * MIN },
			'key'
		);
		await user.keyboard('{Home}');
		expect(onboundschange).toHaveBeenLastCalledWith({ startMs: 0, endMs: 74 * MIN }, 'key');
		// End on the start handle stops a second before the end.
		await user.keyboard('{End}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 74 * MIN - 1000, endMs: 74 * MIN },
			'key'
		);

		end().focus();
		await user.keyboard('{Home}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 74 * MIN - 1000, endMs: 74 * MIN },
			'key'
		);
		await user.keyboard('{End}');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 74 * MIN - 1000, endMs: SERVICE_MS },
			'key'
		);
		await user.keyboard('{ArrowUp}');
		// Already at the end: nothing more to commit.
		expect(onboundschange).toHaveBeenCalledTimes(7);
	});

	it('I and O put the start and end at the playhead; plus and minus zoom', async () => {
		const user = userEvent.setup();
		const { onboundschange } = setup();
		end().focus();
		await user.keyboard('i');
		expect(onboundschange).toHaveBeenLastCalledWith({ startMs: 30 * MIN, endMs: 74 * MIN }, 'key');
		await user.keyboard('O');
		expect(onboundschange).toHaveBeenLastCalledWith(
			{ startMs: 30 * MIN, endMs: 30 * MIN + 1000 },
			'key'
		);
		await user.keyboard('+');
		expect(screen.getByText(/^Showing/).textContent?.trim()).toBe('Showing 7:30 to 52:30');
		await user.keyboard('-');
		expect(screen.getByText(/^Showing/).textContent?.trim()).toBe('Showing 0:00 to 1:30:00');
	});

	it('the waveform moves the playhead and asks the player to seek', async () => {
		const user = userEvent.setup();
		const { onseek, onboundschange } = setup();
		playhead().focus();
		await user.keyboard('{ArrowRight}');
		expect(onseek).toHaveBeenLastCalledWith(30 * MIN + 1000);
		expect(playhead().getAttribute('aria-valuetext')).toBe('30 minutes 1 second');
		await user.keyboard('{Shift>}{ArrowLeft}{/Shift}');
		expect(onseek).toHaveBeenLastCalledWith(30 * MIN - 9000);
		await user.keyboard('{End}');
		expect(onseek).toHaveBeenLastCalledWith(SERVICE_MS);
		await user.keyboard('{Home}');
		expect(onseek).toHaveBeenLastCalledWith(0);
		await user.keyboard('{Control>}{ArrowRight}{/Control}');
		expect(onseek).toHaveBeenCalledTimes(4);
		await user.keyboard('++');
		expect(screen.getByText(/^Showing/).textContent?.trim()).toBe('Showing 0:00 to 22:30');
		await user.keyboard('{PageDown}');
		expect(screen.getByText(/^Showing/).textContent?.trim()).toBe('Showing 11:15 to 33:45');
		await user.keyboard('{PageUp}');
		expect(screen.getByText(/^Showing/).textContent?.trim()).toBe('Showing 0:00 to 22:30');
		expect(onboundschange).not.toHaveBeenCalled();
	});

	it('the view buttons zoom, move, show the whole service and the sermon', async () => {
		const user = userEvent.setup();
		setup();
		const showing = () => screen.getByText(/^Showing/).textContent?.trim();
		await user.click(screen.getByRole('button', { name: 'Show the sermon' }));
		expect(showing()).toBe('Showing 21:12 to 1:18:48');
		await user.click(screen.getByRole('button', { name: 'Whole service' }));
		expect(showing()).toBe('Showing 0:00 to 1:30:00');
		await user.click(screen.getByRole('button', { name: 'Zoom in' }));
		expect(showing()).toBe('Showing 7:30 to 52:30');
		await user.click(screen.getByRole('button', { name: 'Later' }));
		expect(showing()).toBe('Showing 30:00 to 1:15:00');
		await user.click(screen.getByRole('button', { name: 'Earlier' }));
		expect(showing()).toBe('Showing 7:30 to 52:30');
		await user.click(screen.getByRole('button', { name: 'Zoom out' }));
		expect(showing()).toBe('Showing 0:00 to 1:30:00');
	});

	it('a drag changes only what is drawn, then commits once on release, clamped', async () => {
		const { onboundschange, ondragchange } = setup();
		const flag = () => start().textContent?.trim();
		await fireEvent.pointerDown(start(), { button: 0, clientX: xOf(26 * MIN), pointerId: 1 });
		expect(ondragchange).toHaveBeenLastCalledWith(true);
		expect(document.activeElement).toBe(start());
		await fireEvent.pointerMove(start(), { clientX: xOf(20 * MIN), pointerId: 1 });
		await fireEvent.pointerMove(start(), { clientX: xOf(80 * MIN), pointerId: 1 });
		// Past the end: held a second before it.
		expect(flag()).toBe('Start 1:13:59');
		expect(onboundschange).not.toHaveBeenCalled();
		expect(start().getAttribute('aria-valuenow')).toBe(String(26 * 60));
		await fireEvent.pointerMove(start(), { clientX: xOf(40 * MIN), pointerId: 1 });
		await fireEvent.pointerUp(start(), { clientX: xOf(40 * MIN), pointerId: 1 });
		expect(onboundschange).toHaveBeenCalledTimes(1);
		expect(onboundschange).toHaveBeenLastCalledWith({ startMs: 40 * MIN, endMs: 74 * MIN }, 'drag');
		expect(ondragchange).toHaveBeenLastCalledWith(false);
		expect(start().getAttribute('aria-valuenow')).toBe(String(40 * 60));
	});

	it('during a drag no other key gets through, so nothing can open; Escape puts it back', async () => {
		const { onboundschange } = setup();
		const elsewhere = vi.fn();
		window.addEventListener('keydown', elsewhere);
		document.addEventListener('keydown', elsewhere, true);
		try {
			await fireEvent.pointerDown(end(), { button: 0, clientX: xOf(74 * MIN), pointerId: 1 });
			expect(dragging.active).toBe(true);
			await fireEvent.pointerMove(end(), { clientX: xOf(60 * MIN), pointerId: 1 });
			for (const init of [
				{ key: 'k', ctrlKey: true },
				{ key: 'o', ctrlKey: true },
				{ key: 'F1' },
				{ key: 'ArrowLeft' },
				{ key: 'Enter' }
			]) {
				const event = new KeyboardEvent('keydown', { ...init, bubbles: true, cancelable: true });
				end().dispatchEvent(event);
				expect(event.defaultPrevented).toBe(true);
			}
			expect(elsewhere).not.toHaveBeenCalled();
			await fireEvent.keyDown(end(), { key: 'Escape' });
			expect(dragging.active).toBe(false);
			expect(end().textContent?.trim()).toBe('End 1:14:00');
			await fireEvent.pointerUp(end(), { clientX: xOf(60 * MIN), pointerId: 1 });
			expect(onboundschange).not.toHaveBeenCalled();
			// Keys reach the page again.
			await fireEvent.keyDown(end(), { key: 'k', ctrlKey: true });
			expect(elsewhere).toHaveBeenCalled();
		} finally {
			window.removeEventListener('keydown', elsewhere);
			document.removeEventListener('keydown', elsewhere, true);
		}
	});

	it('a click on the waveform seeks on release; Shift and drag chooses a range', async () => {
		const { onseek, onboundschange } = setup();
		await fireEvent.pointerDown(playhead(), { button: 0, clientX: xOf(45 * MIN), pointerId: 1 });
		expect(onseek).not.toHaveBeenCalled();
		await fireEvent.pointerUp(playhead(), { clientX: xOf(45 * MIN), pointerId: 1 });
		expect(onseek).toHaveBeenCalledWith(45 * MIN);

		await fireEvent.pointerDown(playhead(), {
			button: 0,
			shiftKey: true,
			clientX: xOf(60 * MIN),
			pointerId: 1
		});
		await fireEvent.pointerMove(playhead(), { clientX: xOf(30 * MIN), pointerId: 1 });
		expect(onboundschange).not.toHaveBeenCalled();
		await fireEvent.pointerUp(playhead(), { clientX: xOf(30 * MIN), pointerId: 1 });
		expect(onboundschange).toHaveBeenCalledWith({ startMs: 30 * MIN, endMs: 60 * MIN }, 'range');
	});

	it('the playhead follows the player', async () => {
		const { rerender } = setup();
		await rerender({ positionMs: 50 * MIN });
		expect(playhead().getAttribute('aria-valuetext')).toBe('50 minutes 0 seconds');
	});
});

describe('the waveform uses tokens, not colours', () => {
	const sources = import.meta.glob<string>(
		['./*.svelte', './*.ts', '!./*.test.ts', '!./*.e2e.ts'],
		{
			query: '?raw',
			import: 'default',
			eager: true
		}
	);

	it('finds its files', () => {
		expect(Object.keys(sources).length).toBeGreaterThanOrEqual(8);
	});

	it.each(Object.entries(sources))('%s has no colour literals', (_file, src) => {
		expect(src).not.toMatch(/#[0-9a-fA-F]{3,8}\b(?![\w-])/);
		expect(src).not.toMatch(/\b(rgb|rgba|hsl|hsla|oklch)\(/);
	});
});
