/**
 * Earlier versions: deleting one by keyboard, focus afterwards, and the
 * note that a 1.1.1 version is only hidden.
 */
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import type { VersionItem } from '../bindings';
import VersionsPanel from './VersionsPanel.svelte';

const VERSIONS: VersionItem[] = [
	{ id: 'old:0', name: 'Checked once', savedAt: Date.UTC(2026, 9, 4, 18, 30), old: true },
	{
		id: 'named:3',
		name: 'Before the big change',
		savedAt: Date.UTC(2026, 10, 30, 9, 0),
		old: false
	}
];

function panel(ondelete: (id: string) => Promise<boolean>, readOnly = false) {
	return render(VersionsPanel, {
		versions: VERSIONS,
		compared: null,
		problem: null,
		busy: false,
		readOnly,
		onsave: vi.fn(() => Promise.resolve(true)),
		oncompare: vi.fn(),
		ongoback: vi.fn(),
		ondelete,
		onshow: vi.fn(),
		onclose: vi.fn()
	});
}

describe('Earlier versions', () => {
	it('deletes a version by keyboard and puts focus on the panel heading', async () => {
		const ondelete = vi.fn(() => Promise.resolve(true));
		panel(ondelete);
		const del = screen.getByRole('button', { name: 'Delete “Before the big change”' });
		del.focus();
		await userEvent.setup().keyboard('{Enter}');
		expect(ondelete).toHaveBeenCalledWith('named:3');
		expect(document.activeElement).toBe(
			screen.getByRole('heading', { level: 2, name: 'Earlier versions' })
		);
		await expectNoAxeViolations();
	});

	it('says a 1.1.1 version is only hidden, and keeps focus when nothing was deleted', async () => {
		const ondelete = vi.fn(() => Promise.resolve(false));
		panel(ondelete);
		expect(screen.getByText(/only hides it here\. Its files are not changed\./)).toBeTruthy();
		const del = screen.getByRole('button', { name: 'Delete “Checked once”' });
		await userEvent.setup().click(del);
		expect(ondelete).toHaveBeenCalledWith('old:0');
		expect(document.activeElement).toBe(del);
	});

	it('offers no Delete when the transcript is read only', () => {
		panel(
			vi.fn(() => Promise.resolve(true)),
			true
		);
		expect(screen.queryByRole('button', { name: /^Delete/ })).toBeNull();
		expect(screen.queryByText(/only hides it here/)).toBeNull();
	});
});
