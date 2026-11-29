import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import IconButton from './IconButton.svelte';

describe('IconButton', () => {
	it('is named by its label and has no axe problems', async () => {
		const { container } = render(IconButton, { label: 'Settings', icon: 'settings' });
		expect(screen.getByRole('button', { name: 'Settings' })).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it.each(['quiet', 'secondary'] as const)(
		'%s, small and disabled have no axe problems',
		async (variant) => {
			const { container } = render(IconButton, {
				label: 'Close',
				icon: 'x',
				variant,
				size: 'sm',
				disabled: true
			});
			await expectNoAxeViolations(container);
		}
	);

	it('shows its label as a tooltip on keyboard focus, and Escape hides it', async () => {
		const user = userEvent.setup();
		const { container } = render(IconButton, { label: 'Activity', icon: 'activity' });
		const tip = container.querySelector<HTMLElement>('.tip');
		expect(tip?.dataset.open).toBe('false');
		await user.tab();
		expect(tip?.dataset.open).toBe('true');
		// The tooltip repeats the name, so it is hidden from screen readers.
		expect(tip?.getAttribute('aria-hidden')).toBe('true');
		await user.keyboard('{Escape}');
		expect(tip?.dataset.open).toBe('false');
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Activity' }));
	});

	it('works with Enter and Space', async () => {
		const user = userEvent.setup();
		const onclick = vi.fn();
		render(IconButton, { label: 'Play', icon: 'play', onclick });
		await user.tab();
		await user.keyboard('{Enter} ');
		expect(onclick).toHaveBeenCalledTimes(2);
	});
});
