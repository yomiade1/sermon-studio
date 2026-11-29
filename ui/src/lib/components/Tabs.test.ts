import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Tabs from './Tabs.svelte';
import { htmlWith } from './test-utils';

const tabs = [
	{ id: 'boundaries', label: 'Boundaries', step: 1, done: true },
	{ id: 'transcript', label: 'Transcript', step: 2 },
	{ id: 'publish', label: 'Publish', step: 3, disabled: true }
];
const panel = htmlWith((id) => `<p>Page for ${id}</p>`);

describe('Tabs', () => {
	it('is a named tab list with a labelled panel and no axe problems', async () => {
		const { container } = render(Tabs, { label: 'Steps', tabs, selected: 'transcript', panel });
		expect(screen.getByRole('tablist', { name: 'Steps' })).toBeTruthy();
		const selected = screen.getByRole('tab', { selected: true });
		expect(selected.textContent).toContain('Transcript');
		const tabpanel = screen.getByRole('tabpanel');
		expect(tabpanel.getAttribute('aria-labelledby')).toBe(selected.id);
		expect(selected.getAttribute('aria-controls')).toBe(tabpanel.id);
		expect(tabpanel.textContent).toBe('Page for transcript');
		await expectNoAxeViolations(container);
	});

	it('says when a step is done and when it is locked', () => {
		render(Tabs, { label: 'Steps', tabs, selected: 'transcript', panel });
		expect(screen.getByRole('tab', { name: 'Boundaries , done' })).toBeTruthy();
		expect(screen.getByRole('tab', { name: 'Publish' }).getAttribute('aria-disabled')).toBe('true');
	});

	it('is one Tab stop; Left, Right, Home and End move and open', async () => {
		const user = userEvent.setup();
		const onchange = vi.fn<(value: string) => void>();
		render(Tabs, { label: 'Steps', tabs, selected: 'boundaries', panel, onchange });
		await user.tab();
		expect(document.activeElement?.textContent).toContain('Boundaries');
		await user.keyboard('{ArrowRight}');
		expect(screen.getByRole('tabpanel').textContent).toBe('Page for transcript');
		await user.keyboard('{ArrowLeft}');
		expect(screen.getByRole('tabpanel').textContent).toBe('Page for boundaries');
		await user.keyboard('{End}');
		// A locked step takes focus, so people find it, but does not open.
		expect(document.activeElement?.textContent).toContain('Publish');
		expect(screen.getByRole('tabpanel').textContent).toBe('Page for boundaries');
		await user.keyboard('{Home}');
		expect(document.activeElement?.textContent).toContain('Boundaries');
		await user.tab();
		expect(document.activeElement).toBe(screen.getByRole('tabpanel'));
		expect(onchange.mock.calls.map((c) => c[0])).toEqual(['transcript', 'boundaries']);
	});

	it('pressing a locked step says why instead of opening it', async () => {
		const user = userEvent.setup();
		const onlocked = vi.fn();
		render(Tabs, { label: 'Steps', tabs, selected: 'transcript', panel, onlocked });
		await user.tab();
		await user.keyboard('{ArrowRight}{Enter}');
		expect(onlocked).toHaveBeenCalledWith('publish');
		expect(screen.getByRole('tabpanel').textContent).toBe('Page for transcript');
	});
});
