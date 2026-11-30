// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { toasts } from '../components/toasts.svelte';
import type { Details, SermonDetails } from '../shell/bridge';
import DetailsSheet from './DetailsSheet.svelte';
import { DetailsFlow, type DetailsCommands } from './details.svelte';

afterEach(() => toasts.clear());

const ok = <T>(data: T) => Promise.resolve({ status: 'ok' as const, data });

const GOT: SermonDetails = {
	details: {
		title: 'Sunday service',
		church: 'Example Church',
		preacher: 'Preacher One',
		serviceDate: '2026-11-29',
		passage: '',
		series: '',
		topics: ''
	},
	heard: [
		{
			id: 0,
			field: 'title',
			value: 'Bread for the journey',
			time: '12:34',
			spokenTime: '12 minutes 34 seconds',
			said: 'Our sermon is titled Bread for the journey.'
		},
		{
			id: 1,
			field: 'passage',
			value: 'John 6:35',
			time: '12:40',
			spokenTime: '12 minutes 40 seconds',
			said: 'Turn with me to John 6:35.'
		}
	]
};

function core(heard = GOT.heard) {
	const saved: { id: string; details: Details; used: number[] }[] = [];
	const source: DetailsCommands = {
		detailsGet: () => ok({ details: { ...GOT.details }, heard }),
		detailsSet: (id, details, used) => {
			saved.push({ id, details, used });
			return ok(details);
		}
	};
	return { source, saved };
}

async function opened(heard = GOT.heard) {
	const c = core(heard);
	const flow = new DetailsFlow(c.source);
	const user = userEvent.setup();
	const result = render(DetailsSheet, { flow });
	await flow.show('sermon-1');
	await screen.findByRole('textbox', { name: 'Title' });
	return { ...c, flow, user, ...result };
}

describe('the recording details sheet', () => {
	it('shows the details and what was heard, named and passing axe', async () => {
		const { container } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Recording details' });
		await expectNoAxeViolations(container);
		expect(within(sheet).getByRole<HTMLInputElement>('textbox', { name: 'Title' }).value).toBe(
			'Sunday service'
		);
		expect(within(sheet).getByLabelText(/Date of the service/)).toBeTruthy();
		const heading = within(sheet).getByRole('heading', { name: 'Details heard in the recording' });
		expect(heading).toBeTruthy();
		const use = within(sheet).getAllByRole('button', { name: 'Use this detail' });
		expect(use).toHaveLength(2);
		expect(use[1].getAttribute('aria-describedby')).toBeTruthy();
		expect(sheet.textContent).toContain('Bible passage: John 6:35');
		expect(sheet.textContent).toContain('12 minutes 40 seconds');
	});

	it('uses a heard detail only when chosen, and saves which one', async () => {
		const { flow, user, saved } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Recording details' });
		const passage = within(sheet).getByRole<HTMLInputElement>('textbox', {
			name: 'Bible passage'
		});
		expect(passage.value).toBe('');
		const items = within(sheet).getAllByRole('listitem');
		await user.click(within(items[1]).getByRole('button', { name: 'Use this detail' }));
		expect(passage.value).toBe('John 6:35');
		expect(within(sheet).getByRole('status').textContent).toBe(
			'Bible passage will be “John 6:35” when you save.'
		);
		expect(saved).toHaveLength(0);
		// The preacher is typed.
		const preacher = within(sheet).getByRole('textbox', { name: 'Preacher' });
		await user.clear(preacher);
		await user.type(preacher, 'Guest Speaker');
		await user.click(within(sheet).getByRole('button', { name: 'Save' }));
		await vi.waitFor(() => expect(saved).toHaveLength(1));
		expect(saved[0]).toEqual({
			id: 'sermon-1',
			details: { ...GOT.details, passage: 'John 6:35', preacher: 'Guest Speaker' },
			used: [1]
		});
		expect(flow.open).toBe(false);
		expect(toasts.items.map((t) => t.message)).toContain('Details saved.');
	});

	it('does not count a heard detail that was typed over', async () => {
		const { user, saved } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Recording details' });
		const items = within(sheet).getAllByRole('listitem');
		await user.click(within(items[0]).getByRole('button', { name: 'Use this detail' }));
		const title = within(sheet).getByRole('textbox', { name: 'Title' });
		await user.type(title, ' (part 2)');
		await user.click(within(sheet).getByRole('button', { name: 'Save' }));
		await vi.waitFor(() => expect(saved).toHaveLength(1));
		expect(saved[0].used).toEqual([]);
		expect(saved[0].details.title).toBe('Bread for the journey (part 2)');
	});

	it('needs the date of the service', async () => {
		const { user, saved } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Recording details' });
		await user.clear(within(sheet).getByLabelText(/Date of the service/));
		await user.click(within(sheet).getByRole('button', { name: 'Save' }));
		expect(within(sheet).getByText('Enter the date of the service.')).toBeTruthy();
		expect(saved).toHaveLength(0);
	});

	it('Cancel and Escape keep what was saved', async () => {
		const { flow, user, saved } = await opened();
		const sheet = screen.getByRole('dialog', { name: 'Recording details' });
		await user.type(within(sheet).getByRole('textbox', { name: 'Topics' }), 'grace');
		await user.keyboard('{Escape}');
		expect(flow.open).toBe(false);
		expect(saved).toHaveLength(0);
	});

	it('says when nothing was heard', async () => {
		const { container } = await opened([]);
		expect(screen.getByText('No details were heard in the recording. Type them in.')).toBeTruthy();
		await expectNoAxeViolations(container);
	});
});
