import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Toaster from './Toaster.svelte';
import { toast, toasts } from './toasts.svelte';

afterEach(() => {
	toasts.clear();
	toasts.resume();
	vi.useRealTimers();
});

const shown = () => within(screen.getByRole('region', { name: 'Messages' }));

function live(container: HTMLElement) {
	return container.querySelector('[aria-live="polite"]');
}

describe('Toaster', () => {
	it('shows a toast, reads it out once, and has no axe problems', async () => {
		const { container } = render(Toaster);
		toast('Details saved.');
		await tick();
		expect(screen.getByRole('region', { name: 'Messages' }).textContent).toContain(
			'Details saved.'
		);
		expect(live(container)?.textContent?.trim()).toBe('Details saved.');
		await expectNoAxeViolations(container);
	});

	it('reads the same message again when it repeats', async () => {
		const { container } = render(Toaster);
		toast('Saved.');
		await tick();
		const first = live(container)?.textContent;
		toast('Saved.');
		await tick();
		expect(live(container)?.textContent).not.toBe(first);
	});

	it('Undo runs the action and closes the toast', async () => {
		const user = userEvent.setup();
		const undo = vi.fn();
		const { container } = render(Toaster);
		toast('Removed “Grace in the storm”.', { action: { label: 'Undo', run: undo } });
		await tick();
		await expectNoAxeViolations(container);
		await user.tab();
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Undo' }));
		await user.keyboard('{Enter}');
		expect(undo).toHaveBeenCalledOnce();
		expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
	});

	it('gives focus back when a focused toast closes', async () => {
		const user = userEvent.setup();
		const back = document.createElement('button');
		back.textContent = 'Remove';
		document.body.prepend(back);
		render(Toaster);
		toast('Removed.', { action: { label: 'Undo', run: () => {} } });
		await tick();
		back.focus();
		await user.tab();
		expect(document.activeElement?.textContent).toBe('Undo');
		await user.keyboard('{Escape}');
		await tick();
		expect(document.activeElement).toBe(back);
		back.remove();
	});

	it('closes by itself, but waits while focus is on it', async () => {
		vi.useFakeTimers();
		render(Toaster);
		toast('Processing started.', { duration: 1000 });
		await tick();
		const close = screen.getByRole('button', { name: 'Close message' });
		close.focus();
		vi.advanceTimersByTime(5000);
		await tick();
		expect(shown().queryByText('Processing started.')).not.toBeNull();
		close.blur();
		vi.advanceTimersByTime(1100);
		await tick();
		expect(shown().queryByText('Processing started.')).toBeNull();
	});

	it('shows at most three at once', async () => {
		render(Toaster);
		for (const m of ['One.', 'Two.', 'Three.', 'Four.']) toast(m);
		await tick();
		expect(shown().queryByText('One.')).toBeNull();
		expect(shown().getByText('Four.')).toBeTruthy();
	});
});
