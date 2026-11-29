import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from './axe';
import SegmentedControl from './SegmentedControl.svelte';

const options = [
	{ value: 'edit', label: 'Edit' },
	{ value: 'read', label: 'Read' },
	{ value: 'compare', label: 'Compare', icon: 'list' as const }
];

function radios() {
	return screen.getAllByRole('radio');
}

describe('SegmentedControl', () => {
	it('is a named radio group and has no axe problems', async () => {
		const { container } = render(SegmentedControl, { label: 'View', options, value: 'read' });
		expect(screen.getByRole('radiogroup', { name: 'View' })).toBeTruthy();
		expect(radios().map((r) => r.getAttribute('aria-checked'))).toEqual(['false', 'true', 'false']);
		await expectNoAxeViolations(container);
	});

	it('is one Tab stop, on the chosen option', async () => {
		const user = userEvent.setup();
		render(SegmentedControl, { label: 'View', options, value: 'read' });
		expect(radios().map((r) => r.tabIndex)).toEqual([-1, 0, -1]);
		await user.tab();
		expect(document.activeElement).toBe(radios()[1]);
		await user.tab();
		expect(document.activeElement).toBe(document.body);
	});

	it('moves and chooses with the arrow keys, Home and End, and wraps', async () => {
		const user = userEvent.setup();
		const onchange = vi.fn<(value: string) => void>();
		render(SegmentedControl, { label: 'View', options, value: 'edit', onchange });
		await user.tab();
		await user.keyboard('{ArrowRight}');
		expect(document.activeElement).toBe(radios()[1]);
		expect(radios()[1].getAttribute('aria-checked')).toBe('true');
		await user.keyboard('{End}');
		expect(radios()[2].getAttribute('aria-checked')).toBe('true');
		await user.keyboard('{ArrowRight}');
		expect(radios()[0].getAttribute('aria-checked')).toBe('true');
		await user.keyboard('{ArrowLeft}');
		expect(radios()[2].getAttribute('aria-checked')).toBe('true');
		await user.keyboard('{Home}');
		expect(document.activeElement).toBe(radios()[0]);
		expect(onchange.mock.calls.map((c) => c[0])).toEqual([
			'read',
			'compare',
			'edit',
			'compare',
			'edit'
		]);
	});

	it('chooses on click', async () => {
		const user = userEvent.setup();
		render(SegmentedControl, { label: 'View', options, value: 'edit' });
		await user.click(screen.getByRole('radio', { name: 'Compare' }));
		expect(screen.getByRole('radio', { name: 'Compare' }).getAttribute('aria-checked')).toBe(
			'true'
		);
	});
});
