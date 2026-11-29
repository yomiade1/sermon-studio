import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Field from './Field.svelte';
import Select from './Select.svelte';

describe('Field', () => {
	it('is labelled and has no axe problems', async () => {
		const { container } = render(Field, { label: 'Title', value: 'Grace in the storm' });
		const input = screen.getByRole<HTMLInputElement>('textbox', { name: 'Title' });
		expect(input.value).toBe('Grace in the storm');
		await expectNoAxeViolations(container);
	});

	it('joins the hint and the error, and marks the field invalid', async () => {
		const { container } = render(Field, {
			label: 'Start time',
			hint: 'Such as 38:40 or 1:14:05.',
			error: 'Type a time such as 38:40.'
		});
		const input = screen.getByRole('textbox', { name: 'Start time' });
		expect(input.getAttribute('aria-invalid')).toBe('true');
		const ids = (input.getAttribute('aria-describedby') ?? '').split(' ');
		const text = ids.map((id) => document.getElementById(id)?.textContent?.trim());
		expect(text).toEqual(['Such as 38:40 or 1:14:05.', 'Type a time such as 38:40.']);
		await expectNoAxeViolations(container);
	});

	it('can hide its label but keep the name, with a search icon', async () => {
		const { container } = render(Field, {
			label: 'Search sermons',
			hideLabel: true,
			icon: 'search',
			type: 'search'
		});
		expect(screen.getByRole('searchbox', { name: 'Search sermons' })).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it('takes typing from the keyboard', async () => {
		const user = userEvent.setup();
		render(Field, { label: 'Preacher' });
		await user.tab();
		await user.keyboard('Sam');
		expect(screen.getByRole<HTMLInputElement>('textbox', { name: 'Preacher' }).value).toBe('Sam');
	});
});

describe('Select', () => {
	const options = [
		{ value: '1', label: '100%' },
		{ value: '1.15', label: '115%' },
		{ value: '1.3', label: '130%' }
	];

	it('is labelled and has no axe problems', async () => {
		const { container } = render(Select, {
			label: 'Text size',
			options,
			value: '1',
			hint: 'Bigger text for the whole app.'
		});
		const select = screen.getByRole('combobox', { name: 'Text size' });
		expect(select.getAttribute('aria-describedby')).toBeTruthy();
		await expectNoAxeViolations(container);
	});

	it('has no axe problems with an error', async () => {
		const { container } = render(Select, { label: 'Speed', options, error: 'Pick a speed.' });
		expect(screen.getByRole('combobox', { name: 'Speed' }).getAttribute('aria-invalid')).toBe(
			'true'
		);
		await expectNoAxeViolations(container);
	});

	it('is reached with Tab and changed from the keyboard', async () => {
		const user = userEvent.setup();
		render(Select, { label: 'Text size', options, value: '1' });
		await user.tab();
		const select = screen.getByRole<HTMLSelectElement>('combobox', { name: 'Text size' });
		expect(document.activeElement).toBe(select);
		await user.selectOptions(select, '130%');
		expect(select.value).toBe('1.3');
	});
});
