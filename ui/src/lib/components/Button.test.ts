import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Button from './Button.svelte';
import { html } from './test-utils';

describe('Button', () => {
	it.each(['primary', 'secondary', 'quiet', 'danger'] as const)(
		'%s has no axe problems',
		async (variant) => {
			const { container } = render(Button, { variant, children: html('Create the files') });
			expect(screen.getByRole('button', { name: 'Create the files' })).toHaveProperty(
				'type',
				'button'
			);
			await expectNoAxeViolations(container);
		}
	);

	it('has no axe problems with an icon, small, or disabled', async () => {
		const { container } = render(Button, {
			icon: 'import',
			size: 'sm',
			disabled: true,
			children: html('Import a service')
		});
		await expectNoAxeViolations(container);
	});

	it('works with Enter and Space', async () => {
		const user = userEvent.setup();
		const onclick = vi.fn();
		render(Button, { onclick, children: html('Save') });
		await user.tab();
		expect(screen.getByRole('button', { name: 'Save' })).toBe(document.activeElement);
		await user.keyboard('{Enter}');
		await user.keyboard(' ');
		expect(onclick).toHaveBeenCalledTimes(2);
	});

	it('cannot be pressed or reached when disabled', async () => {
		const user = userEvent.setup();
		const onclick = vi.fn();
		render(Button, { onclick, disabled: true, children: html('Save') });
		await user.tab();
		expect(document.activeElement).toBe(document.body);
		await user.click(screen.getByRole('button', { name: 'Save' }));
		expect(onclick).not.toHaveBeenCalled();
	});

	it('marks the variant and size for styling', () => {
		render(Button, { variant: 'primary', size: 'sm', children: html('Go') });
		const b = screen.getByRole('button', { name: 'Go' });
		expect(b.classList.contains('primary')).toBe(true);
		expect(b.classList.contains('sm')).toBe(true);
	});
});
