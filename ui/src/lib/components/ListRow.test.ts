import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import ListRow from './ListRow.svelte';
import List from './List.svelte';
import { html } from './test-utils';

describe('ListRow', () => {
	it('inside a List has no axe problems', async () => {
		const { container } = render(List, {
			label: 'November',
			children: html('<li>placeholder</li>')
		});
		expect(screen.getByRole('list', { name: 'November' })).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it('opens with its title button; the details are its description', async () => {
		const user = userEvent.setup();
		const onopen = vi.fn();
		const ul = document.createElement('ul');
		document.body.append(ul);
		const { container } = render(ListRow, {
			target: ul,
			props: {
				title: 'Grace in the storm',
				meta: '23 November · Sam Lee · Mark 4:35–41',
				onopen,
				leading: html('<span>23 Nov</span>'),
				status: html('<span>Needs you</span>'),
				actions: html('<button type="button" aria-label="More actions">…</button>')
			}
		});
		const open = screen.getByRole('button', { name: 'Grace in the storm' });
		const desc = (open.getAttribute('aria-describedby') ?? '')
			.split(' ')
			.map((id) => document.getElementById(id)?.textContent);
		expect(desc).toEqual(['23 November · Sam Lee · Mark 4:35–41', 'Needs you']);
		await user.tab();
		expect(document.activeElement).toBe(open);
		await user.keyboard('{Enter}');
		expect(onopen).toHaveBeenCalledOnce();
		await user.tab();
		expect(document.activeElement).toBe(screen.getByRole('button', { name: 'More actions' }));
		await expectNoAxeViolations(container);
		ul.remove();
	});

	it('reads a detail after the details, and keeps a tick box its own Tab stop', async () => {
		const user = userEvent.setup();
		const ul = document.createElement('ul');
		document.body.append(ul);
		const { container } = render(ListRow, {
			target: ul,
			props: {
				title: 'Living water',
				meta: '4 October',
				detail: html('<span>Found at 12:34: the road</span>'),
				select: html('<input type="checkbox" aria-label="Choose Living water" />')
			}
		});
		const open = screen.getByRole('button', { name: 'Living water' });
		const desc = (open.getAttribute('aria-describedby') ?? '')
			.split(' ')
			.map((id) => document.getElementById(id)?.textContent);
		expect(desc).toEqual(['4 October', 'Found at 12:34: the road']);
		await user.tab();
		expect(document.activeElement).toBe(
			screen.getByRole('checkbox', { name: 'Choose Living water' })
		);
		await user.tab();
		expect(document.activeElement).toBe(open);
		await expectNoAxeViolations(container);
		ul.remove();
	});

	it('marks the open sermon as current', async () => {
		const ul = document.createElement('ul');
		document.body.append(ul);
		const { container } = render(ListRow, {
			target: ul,
			props: { title: 'Rooted', current: true }
		});
		expect(screen.getByRole('button', { name: 'Rooted' }).getAttribute('aria-current')).toBe(
			'true'
		);
		await expectNoAxeViolations(container);
		ul.remove();
	});
});
