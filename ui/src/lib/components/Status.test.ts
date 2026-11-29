// Pill, progress bar, note and card: status and grouping, with no keyboard behaviour of their own
// beyond what they contain.
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { expectNoAxeViolations } from './axe';
import Card from './Card.svelte';
import Note from './Note.svelte';
import Pill from './Pill.svelte';
import ProgressBar from './ProgressBar.svelte';
import { html } from './test-utils';

describe('Pill', () => {
	it.each(['todo', 'done', 'problem', 'neutral'] as const)(
		'%s shows a word and an icon',
		async (tone) => {
			const { container } = render(Pill, { tone, children: html('Needs you') });
			expect(container.textContent?.trim()).toBe('Needs you');
			expect(container.querySelector('svg[aria-hidden="true"]')).toBeTruthy();
			await expectNoAxeViolations(container);
		}
	);
});

describe('ProgressBar', () => {
	it('reports its value in words', async () => {
		const { container } = render(ProgressBar, {
			label: 'Finding the sermon',
			value: 40.4,
			minutesLeft: 12
		});
		const bar = screen.getByRole('progressbar', { name: 'Finding the sermon' });
		expect(bar.getAttribute('aria-valuenow')).toBe('40');
		expect(bar.getAttribute('aria-valuemin')).toBe('0');
		expect(bar.getAttribute('aria-valuemax')).toBe('100');
		expect(bar.getAttribute('aria-valuetext')).toBe('40%, about 12 minutes left');
		await expectNoAxeViolations(container);
	});

	it('says "less than a minute" and "1 minute" plainly', () => {
		render(ProgressBar, { label: 'A', value: 99, minutesLeft: 0.4 });
		render(ProgressBar, { label: 'B', value: 90, minutesLeft: 1 });
		expect(screen.getByRole('progressbar', { name: 'A' }).getAttribute('aria-valuetext')).toBe(
			'99%, less than a minute left'
		);
		expect(screen.getByRole('progressbar', { name: 'B' }).getAttribute('aria-valuetext')).toBe(
			'90%, about 1 minute left'
		);
	});

	it('has no value while the length of the work is not known', async () => {
		const { container } = render(ProgressBar, { label: 'Getting ready' });
		const bar = screen.getByRole('progressbar', { name: 'Getting ready' });
		expect(bar.hasAttribute('aria-valuenow')).toBe(false);
		expect(bar.getAttribute('aria-valuetext')).toBe('Working');
		await expectNoAxeViolations(container);
	});
});

describe('Note', () => {
	it.each([
		['info', 'Note'],
		['caution', 'Caution'],
		['done', 'Done'],
		['problem', 'Problem']
	] as const)('%s says its tone in words', async (tone, word) => {
		const { container } = render(Note, {
			tone,
			title: 'Recognition stays on this computer.',
			children: html('Nothing is sent online.')
		});
		expect(container.textContent).toContain(`${word}:`);
		await expectNoAxeViolations(container);
	});

	it('is announced when asked', () => {
		const { container } = render(Note, {
			tone: 'problem',
			live: 'assertive',
			title: 'The file could not be read.'
		});
		expect(container.querySelector('[role="alert"]')).toBeTruthy();
		render(Note, { tone: 'done', live: 'polite', title: 'Saved.' });
		expect(screen.getByRole('status').textContent).toContain('Saved.');
	});

	it('keeps its action buttons reachable', async () => {
		const user = userEvent.setup();
		const { container } = render(Note, {
			tone: 'caution',
			title: 'Two parts overlap.',
			actions: html('<button type="button">Show me</button>')
		});
		await user.tab();
		expect(document.activeElement?.textContent).toBe('Show me');
		await expectNoAxeViolations(container);
	});
});

describe('Card', () => {
	it('with a title is a region named by its heading', async () => {
		const { container } = render(Card, {
			title: 'Sermon length',
			level: 3,
			actions: html('<button type="button">Change</button>'),
			children: html('<p>38 minutes</p>')
		});
		const region = screen.getByRole('region', { name: 'Sermon length' });
		expect(region.querySelector('h3')?.textContent).toBe('Sermon length');
		await expectNoAxeViolations(container);
	});

	it('without a title is a plain group', async () => {
		const { container } = render(Card, { children: html('<p>Nothing here yet.</p>') });
		expect(screen.queryByRole('region')).toBeNull();
		await expectNoAxeViolations(container);
	});
});
