import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import CommandPalette from './CommandPalette.svelte';

const commands = [
	{ id: 'import', label: 'Import a service', icon: 'import' as const, hint: 'Ctrl O' },
	{
		id: 'settings',
		label: 'Open settings',
		icon: 'settings' as const,
		keywords: ['appearance', 'theme']
	},
	{ id: 'report', label: 'Save a report for support', icon: 'file' as const },
	{ id: 'folder', label: 'Open the output folder', icon: 'folder' as const }
];

afterEach(() => {
	document.body.innerHTML = '';
});

async function setup() {
	const user = userEvent.setup();
	const back = document.createElement('button');
	back.textContent = 'Search';
	document.body.prepend(back);
	back.focus();
	const onrun = vi.fn();
	const r = render(CommandPalette, { open: true, commands, onrun });
	await tick();
	const input = screen.getByRole('combobox', { name: 'Search sermons and commands' });
	return { user, onrun, back, input, ...r };
}

const activeLabel = (input: HTMLElement) =>
	document.getElementById(input.getAttribute('aria-activedescendant') ?? '')?.textContent?.trim();

describe('CommandPalette', () => {
	it('is a dialog with a combobox and a listbox, and no axe problems', async () => {
		const { input, container } = await setup();
		expect(screen.getByRole('dialog', { name: 'Search sermons and commands' })).toBeTruthy();
		const list = screen.getByRole('listbox', { name: 'Results' });
		expect(input.getAttribute('aria-controls')).toBe(list.id);
		expect(input.getAttribute('aria-expanded')).toBe('true');
		expect(screen.getAllByRole('option')).toHaveLength(4);
		expect(document.activeElement).toBe(input);
		await expectNoAxeViolations(container);
	});

	it('Up and Down move the chosen result, with wrap', async () => {
		const { user, input } = await setup();
		expect(activeLabel(input)).toContain('Import a service');
		await user.keyboard('{ArrowDown}');
		expect(activeLabel(input)).toBe('Open settings');
		expect(screen.getByRole('option', { selected: true }).textContent).toContain('Open settings');
		await user.keyboard('{ArrowUp}{ArrowUp}');
		expect(activeLabel(input)).toBe('Open the output folder');
	});

	it('filters by every word typed, including keywords', async () => {
		const { user, input } = await setup();
		await user.keyboard('theme');
		expect(screen.getAllByRole('option').map((o) => o.textContent?.trim())).toEqual([
			'Open settings'
		]);
		await user.clear(input);
		await user.keyboard('open folder');
		expect(screen.getAllByRole('option')).toHaveLength(1);
		expect(activeLabel(input)).toBe('Open the output folder');
	});

	it('says so when nothing matches', async () => {
		const { user, container } = await setup();
		await user.keyboard('zebra');
		expect(screen.queryAllByRole('option')).toHaveLength(0);
		expect(screen.getByRole('status').textContent).toContain('Nothing matches');
		await expectNoAxeViolations(container);
	});

	it('Enter runs the chosen command, closes and returns focus', async () => {
		const { user, onrun, back } = await setup();
		await user.keyboard('{ArrowDown}{ArrowDown}{Enter}');
		await tick();
		expect(onrun).toHaveBeenCalledWith('report');
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(document.activeElement).toBe(back);
	});

	it('Escape clears the words first, then closes and returns focus', async () => {
		const { user, input, back } = await setup();
		await user.keyboard('set');
		await user.keyboard('{Escape}');
		expect((input as HTMLInputElement).value).toBe('');
		expect(screen.getByRole('dialog')).toBeTruthy();
		await user.keyboard('{Escape}');
		await tick();
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(document.activeElement).toBe(back);
	});

	it('Tab stays in the search box', async () => {
		const { user, input } = await setup();
		await user.tab();
		expect(document.activeElement).toBe(input);
	});

	it('a click runs a result', async () => {
		const { user, onrun } = await setup();
		await user.click(screen.getByRole('option', { name: /Open the output folder/ }));
		expect(onrun).toHaveBeenCalledWith('folder');
	});
});
