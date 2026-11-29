import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Sheet from './Sheet.svelte';
import { html } from './test-utils';

function opener(): HTMLButtonElement {
	const b = document.createElement('button');
	b.textContent = 'Details';
	document.body.prepend(b);
	b.focus();
	return b;
}

afterEach(() => {
	document.body.innerHTML = '';
});

const body = html(
	'<div><label for="t">Title</label><input id="t"><label for="p">Preacher</label><input id="p"></div>'
);
const footer = html(
	'<div><button type="button">Cancel</button><button type="button">Save details</button></div>'
);

describe('Sheet', () => {
	it('is a named dialog with no axe problems', async () => {
		const { container } = render(Sheet, {
			open: true,
			title: 'Sermon details',
			description: 'These show on the published page.',
			children: body,
			footer
		});
		const dialog = screen.getByRole('dialog', { name: 'Sermon details' });
		expect(dialog.getAttribute('aria-describedby')).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it('moves focus to the first field when it opens', async () => {
		opener();
		render(Sheet, { open: true, title: 'Sermon details', children: body, footer });
		await tick();
		expect(document.activeElement).toBe(screen.getByRole('textbox', { name: 'Title' }));
	});

	it('keeps Tab and Shift+Tab inside', async () => {
		const user = userEvent.setup();
		opener();
		render(Sheet, { open: true, title: 'Sermon details', children: body, footer });
		await tick();
		await user.tab();
		expect(document.activeElement).toBe(screen.getByRole('textbox', { name: 'Preacher' }));
		await user.tab();
		await user.tab();
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Save details' }));
		await user.tab();
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Close' }));
		await user.tab({ shift: true });
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Save details' }));
	});

	it('closes on Escape and gives focus back', async () => {
		const user = userEvent.setup();
		const back = opener();
		const onclose = vi.fn();
		render(Sheet, { open: true, title: 'Sermon details', children: body, onclose });
		await tick();
		await user.keyboard('{Escape}');
		await tick();
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(document.activeElement).toBe(back);
		expect(onclose).toHaveBeenCalledOnce();
	});

	it('closes from its Close button and gives focus back', async () => {
		const user = userEvent.setup();
		const back = opener();
		render(Sheet, { open: true, title: 'Sermon details', children: body });
		await tick();
		await user.click(screen.getByRole('button', { name: 'Close' }));
		await tick();
		expect(document.activeElement).toBe(back);
	});

	it('closes when the page sets open to false', async () => {
		const back = opener();
		const { rerender } = render(Sheet, { open: true, title: 'Sermon details', children: body });
		await tick();
		await rerender({ open: false });
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(document.activeElement).toBe(back);
	});
});
