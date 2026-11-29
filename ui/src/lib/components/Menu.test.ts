import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Menu from './Menu.svelte';

const items = [
	{ id: 'open', label: 'Open' },
	{ id: 'check', label: 'Check this recording’s files' },
	{ id: 'backup', label: 'Save a backup', disabled: true },
	{ id: 'versions', label: 'Earlier versions' },
	{ id: 'remove', label: 'Remove from the library', danger: true, separator: true }
];

function setup() {
	const user = userEvent.setup();
	const onselect = vi.fn();
	const r = render(Menu, { label: 'More actions for Grace in the storm', items, onselect });
	const button = screen.getByRole('button', { name: 'More actions for Grace in the storm' });
	return { user, onselect, button, ...r };
}

const focused = () => document.activeElement?.textContent?.trim();

describe('Menu', () => {
	it('closed and open have no axe problems', async () => {
		const { user, button, container } = setup();
		expect(button.getAttribute('aria-haspopup')).toBe('menu');
		expect(button.getAttribute('aria-expanded')).toBe('false');
		await expectNoAxeViolations(container);
		await user.click(button);
		expect(button.getAttribute('aria-expanded')).toBe('true');
		const menu = screen.getByRole('menu', { name: 'More actions for Grace in the storm' });
		expect(button.getAttribute('aria-controls')).toBe(menu.id);
		await expectNoAxeViolations(container);
	});

	it('Enter opens it on the first item; Down and Up move and wrap; disabled items are skipped', async () => {
		const { user } = setup();
		await user.tab();
		await user.keyboard('{Enter}');
		await tick();
		expect(focused()).toBe('Open');
		await user.keyboard('{ArrowDown}{ArrowDown}');
		expect(focused()).toBe('Earlier versions');
		await user.keyboard('{ArrowDown}{ArrowDown}');
		expect(focused()).toBe('Open');
		await user.keyboard('{ArrowUp}');
		expect(focused()).toBe('Remove from the library');
		await user.keyboard('{Home}');
		expect(focused()).toBe('Open');
		await user.keyboard('{End}');
		expect(focused()).toBe('Remove from the library');
	});

	it('Space and Down open it on the first item, Up on the last', async () => {
		const { user, button } = setup();
		await user.tab();
		await user.keyboard(' ');
		await tick();
		expect(focused()).toBe('Open');
		await user.keyboard('{Escape}');
		expect(document.activeElement).toBe(button);
		await user.keyboard('{ArrowDown}');
		await tick();
		expect(focused()).toBe('Open');
		await user.keyboard('{Escape}{ArrowUp}');
		await tick();
		expect(focused()).toBe('Remove from the library');
	});

	it('typing a letter jumps to the next item that starts with it', async () => {
		const { user } = setup();
		await user.tab();
		await user.keyboard('{Enter}');
		await tick();
		await user.keyboard('e');
		expect(focused()).toBe('Earlier versions');
		await user.keyboard('r');
		expect(focused()).toBe('Remove from the library');
	});

	it('Enter chooses an item, closes the menu and returns focus', async () => {
		const { user, onselect, button } = setup();
		await user.tab();
		await user.keyboard('{Enter}');
		await tick();
		await user.keyboard('{ArrowDown}{Enter}');
		expect(onselect).toHaveBeenCalledWith('check');
		expect(screen.queryByRole('menu')).toBeNull();
		expect(document.activeElement).toBe(button);
	});

	it('Escape closes it and returns focus; Tab closes it and moves on', async () => {
		const { user, button } = setup();
		await user.tab();
		await user.keyboard('{Enter}');
		await tick();
		await user.keyboard('{Escape}');
		expect(screen.queryByRole('menu')).toBeNull();
		expect(document.activeElement).toBe(button);
		await user.keyboard('{Enter}');
		await tick();
		await user.tab();
		expect(screen.queryByRole('menu')).toBeNull();
	});

	it('a disabled item cannot be chosen', async () => {
		const { user, onselect } = setup();
		await user.tab();
		await user.keyboard('{Enter}');
		await tick();
		await user.click(screen.getByRole('menuitem', { name: 'Save a backup' }));
		expect(onselect).not.toHaveBeenCalled();
	});

	it('a click outside closes it', async () => {
		const { user, button } = setup();
		await user.click(button);
		expect(screen.getByRole('menu')).toBeTruthy();
		await user.click(document.body);
		expect(screen.queryByRole('menu')).toBeNull();
	});
});
