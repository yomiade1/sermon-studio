import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { createRawSnippet } from 'svelte';
import { describe, expect, it } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Tooltip from './Tooltip.svelte';

const trigger = createRawSnippet((describedby: () => string | undefined) => ({
	render: () => `<button type="button" aria-describedby="${describedby() ?? ''}">Speakers</button>`
}));

describe('Tooltip', () => {
	it('describes its trigger and has no axe problems', async () => {
		const { container } = render(Tooltip, {
			text: 'Opens beside the transcript',
			children: trigger
		});
		const button = screen.getByRole('button', { name: 'Speakers' });
		const tip = container.querySelector('[role="tooltip"]');
		expect(tip?.id).toBeTruthy();
		expect(button.getAttribute('aria-describedby')).toBe(tip?.id);
		await expectNoAxeViolations(container);
	});

	it('opens on focus, closes on Escape and on blur', async () => {
		const user = userEvent.setup();
		const { container } = render(Tooltip, {
			text: 'Opens beside the transcript',
			children: trigger
		});
		const tip = container.querySelector<HTMLElement>('.tip');
		await user.tab();
		expect(tip?.dataset.open).toBe('true');
		await expectNoAxeViolations(container);
		await user.keyboard('{Escape}');
		expect(tip?.dataset.open).toBe('false');
		await user.tab({ shift: true });
		await user.tab();
		expect(tip?.dataset.open).toBe('true');
		await user.tab();
		expect(tip?.dataset.open).toBe('false');
	});

	it('opens on hover after a short wait and stays while the pointer is on it', async () => {
		const user = userEvent.setup();
		const { container } = render(Tooltip, { text: 'Help', delay: 10, children: trigger });
		const tip = container.querySelector<HTMLElement>('.tip');
		await user.hover(screen.getByRole('button'));
		await new Promise((r) => setTimeout(r, 30));
		expect(tip?.dataset.open).toBe('true');
		if (tip) await user.hover(tip);
		expect(tip?.dataset.open).toBe('true');
		await user.unhover(container.querySelector('.wrap') as Element);
		expect(tip?.dataset.open).toBe('false');
	});
});
