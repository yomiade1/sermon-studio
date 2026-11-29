import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Switch from './Switch.svelte';

describe('Switch', () => {
	it.each([false, true])('checked=%s has no axe problems', async (checked) => {
		const { container } = render(Switch, {
			label: 'Higher contrast',
			description: 'Darker secondary text and stronger borders.',
			checked
		});
		const sw = screen.getByRole('switch', { name: 'Higher contrast' });
		expect(sw.getAttribute('aria-checked')).toBe(String(checked));
		expect(sw.getAttribute('aria-describedby')).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it('flips with Space and Enter', async () => {
		const user = userEvent.setup();
		const onchange = vi.fn();
		render(Switch, { label: 'Reduce motion', onchange });
		const sw = screen.getByRole('switch', { name: 'Reduce motion' });
		await user.tab();
		expect(document.activeElement).toBe(sw);
		await user.keyboard(' ');
		expect(sw.getAttribute('aria-checked')).toBe('true');
		await user.keyboard('{Enter}');
		expect(sw.getAttribute('aria-checked')).toBe('false');
		expect(onchange.mock.calls).toEqual([[true], [false]]);
	});

	it('does nothing when disabled, and has no axe problems', async () => {
		const user = userEvent.setup();
		const onchange = vi.fn();
		const { container } = render(Switch, { label: 'Reduce motion', disabled: true, onchange });
		await user.click(screen.getByRole('switch'));
		expect(onchange).not.toHaveBeenCalled();
		await expectNoAxeViolations(container);
	});
});
