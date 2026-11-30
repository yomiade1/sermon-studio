// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { expectNoAxeViolations } from '../components/axe';
import { fakePassages } from './fake';
import PassagesPanel from './PassagesPanel.svelte';
import { PassagesFlow } from './passages.svelte';

async function opened(options: { listen?: boolean; onshow?: boolean } = {}) {
	const core = fakePassages();
	const flow = new PassagesFlow(core.commands);
	const listen = vi.fn();
	const onshow = vi.fn();
	const user = userEvent.setup();
	render(PassagesPanel, {
		project: 'job_1',
		cut: 'cut_1',
		flow,
		listen: options.listen === false ? undefined : listen,
		onshow: options.onshow ? onshow : undefined
	});
	await screen.findByText('0 of 5 checked');
	return { core, flow, listen, onshow, user };
}

const cards = () => [...document.querySelectorAll<HTMLElement>('[data-passage]')];
const card = (i: number) => cards()[i];
const meter = () => screen.getByRole('progressbar', { name: 'Passages checked' });

describe('Passages to check', () => {
	it('lists the three kinds with a progress meter, and has no axe problems', async () => {
		await opened();
		expect(cards()).toHaveLength(5);
		expect(screen.getByRole('heading', { name: 'Passages to check' })).toBeTruthy();
		expect(meter().getAttribute('aria-valuenow')).toBe('0');
		expect(meter().getAttribute('aria-valuetext')).toBe('0 of 5 checked');
		const first = within(card(0));
		expect(first.getByText('Bible reference')).toBeTruthy();
		expect(first.getByText('Matches')).toBeTruthy();
		expect(within(card(1)).getByText('Hard to hear')).toBeTruthy();
		expect(within(card(2)).getByText('Check')).toBeTruthy();
		expect(within(card(3)).getByText(/So we are going to keep/)).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('keeps a passage, updates the rows in place and moves focus to the next', async () => {
		const { user } = await opened();
		const third = card(2);
		await user.click(within(card(0)).getByRole('button', { name: /^Keep as heard/ }));
		await screen.findByText('1 of 5 checked');
		// The rows were updated, not drawn again.
		expect(card(2)).toBe(third);
		expect(document.activeElement).toBe(card(1));
		expect(within(card(0)).getByText('Checked')).toBeTruthy();
		expect(screen.getByRole('status', { name: '' }).textContent).toContain(
			'Kept as heard. 1 of 5 checked.'
		);
		await expectNoAxeViolations();
	});

	it('keeps focus on the next passage when Keep is pressed with the keyboard', async () => {
		const { user } = await opened();
		within(card(1))
			.getByRole('button', { name: /^Keep as heard/ })
			.focus();
		await user.keyboard('{Enter}');
		await screen.findByText('1 of 5 checked');
		expect(document.activeElement).toBe(card(2));
		// And again from there.
		await user.tab();
		await user.tab();
		expect(document.activeElement?.getAttribute('aria-label')).toMatch(/^Keep as heard/);
		await user.keyboard('{Enter}');
		await screen.findByText('2 of 5 checked');
		expect(document.activeElement).toBe(card(3));
	});

	it('changes the words of a line, and Escape closes Change without saving', async () => {
		const { user, core } = await opened();
		await user.click(within(card(1)).getByRole('button', { name: /^Change the words/ }));
		const field = screen.getByRole('textbox', { name: 'Corrected words' });
		expect(document.activeElement).toBe(field);
		expect((field as HTMLInputElement).value).toContain('[inaudible]');
		await user.keyboard('{Escape}');
		expect(screen.queryByRole('textbox', { name: 'Corrected words' })).toBeNull();
		expect(document.activeElement).toBe(card(1));

		await user.click(within(card(1)).getByRole('button', { name: /^Change the words/ }));
		const again = screen.getByRole('textbox', { name: 'Corrected words' });
		await user.clear(again);
		await user.type(again, 'Where you go, I will go, and where you stay I will stay.{Enter}');
		// The marker is gone, so the line is no longer hard to hear.
		await screen.findByText('0 of 4 checked');
		expect(document.activeElement).toBe(card(1));
		expect(core.calls.at(-1)?.action).toEqual({
			action: 'change',
			id: 'p-hard-1',
			text: 'Where you go, I will go, and where you stay I will stay.',
			listened: false
		});
	});

	it('refuses empty corrected words at the passage', async () => {
		const { user } = await opened();
		await user.click(within(card(1)).getByRole('button', { name: /^Change the words/ }));
		await user.clear(screen.getByRole('textbox', { name: 'Corrected words' }));
		await user.click(screen.getByRole('button', { name: 'Save change' }));
		expect(
			await within(card(1)).findByText('Type the corrected words for this line.')
		).toBeTruthy();
		expect(meter().getAttribute('aria-valuenow')).toBe('0');
	});

	it('uses a suggestion only after the listening confirmation', async () => {
		const { user, core } = await opened();
		await user.click(within(card(3)).getByRole('button', { name: /^Use the suggestion/ }));
		const tick = screen.getByRole('checkbox', {
			name: 'I listened, and the new wording keeps the meaning'
		});
		expect(document.activeElement).toBe(tick);
		await user.click(screen.getByRole('button', { name: 'Use this wording' }));
		expect(screen.getByText('Listen to the line, then tick the box.')).toBeTruthy();
		expect(tick.getAttribute('aria-invalid')).toBe('true');
		expect(core.calls.filter((c) => c.cmd === 'passages_act')).toHaveLength(0);
		await user.click(tick);
		await user.click(screen.getByRole('button', { name: 'Use this wording' }));
		await screen.findByText('1 of 5 checked');
		expect(core.calls.at(-1)?.action).toEqual({
			action: 'change',
			id: 'w-4',
			text: null,
			listened: true
		});
	});

	it('offers no Use for a suggestion that changes protected wording', async () => {
		await opened();
		const blocked = within(card(4));
		expect(blocked.queryByRole('button', { name: /^Use the suggestion/ })).toBeNull();
		expect(blocked.getByText(/changes protected wording \(no\)/)).toBeTruthy();
		expect(blocked.getByRole('button', { name: /^Keep the current wording/ })).toBeTruthy();
	});

	it('undoes the latest step, and a checked passage can be checked again', async () => {
		const { user } = await opened();
		expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Undo' }).disabled).toBe(true);
		await user.click(within(card(0)).getByRole('button', { name: /^Keep as heard/ }));
		await screen.findByText('1 of 5 checked');
		await user.click(screen.getByRole('button', { name: 'Undo checking' }));
		await screen.findByText('0 of 5 checked');
		await user.click(within(card(2)).getByRole('button', { name: /^Keep as heard/ }));
		await screen.findByText('1 of 5 checked');
		await user.click(within(card(2)).getByRole('button', { name: /^Check again/ }));
		await screen.findByText('0 of 5 checked');
		expect(document.activeElement).toBe(card(2));
	});

	it('listens to a passage and shows its line', async () => {
		const { user, listen, onshow } = await opened({ onshow: true });
		await user.click(within(card(1)).getByRole('button', { name: /^Listen/ }));
		expect(listen).toHaveBeenCalledWith(11_000, 19_500);
		expect(onshow).toHaveBeenCalledWith(1, 11_000);
	});

	it('reviews one by one', async () => {
		const { user, flow } = await opened();
		await user.click(screen.getByRole('switch', { name: 'One at a time' }));
		expect(cards()).toHaveLength(1);
		expect(screen.getByText('Passage 1 of 5')).toBeTruthy();
		expect(document.activeElement).toBe(card(0));
		await user.click(screen.getByRole('button', { name: 'Next' }));
		expect(screen.getByText('Passage 2 of 5')).toBeTruthy();
		await user.click(within(card(0)).getByRole('button', { name: /^Keep as heard/ }));
		await screen.findByText('1 of 5 checked');
		expect(screen.getByText('Passage 3 of 5')).toBeTruthy();
		expect(flow.current?.id).toBe('p-ref-3');
		expect(document.activeElement).toBe(card(0));
		await user.click(screen.getByRole('button', { name: 'Previous' }));
		expect(screen.getByText('Passage 2 of 5')).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('lists every Bible reference with Matches or Check, and goes to one', async () => {
		const { user, onshow } = await opened({ onshow: true });
		const toggle = screen.getByRole('button', { name: /^Bible references/ });
		expect(toggle.getAttribute('aria-expanded')).toBe('false');
		await user.click(toggle);
		expect(toggle.getAttribute('aria-expanded')).toBe('true');
		const list = screen.getByRole('list', { name: 'Bible references found in the transcript' });
		const refs = within(list).getAllByRole('button');
		expect(refs.map((r) => r.textContent?.replace(/\s+/g, ' ').trim())).toEqual([
			'Ruth 1:16 Matches 0:04 at 4 seconds',
			'Galatians 6:9 Check 0:27 at 27 seconds'
		]);
		await user.click(refs[1]);
		expect(onshow).toHaveBeenCalledWith(3, 27_000);
		await expectNoAxeViolations();
	});

	it('says when the passages cannot be read', async () => {
		const flow = new PassagesFlow({
			passagesGet: () =>
				Promise.resolve({
					status: 'error' as const,
					error: { kind: 'unavailable' as const, message: 'The library could not be read.' }
				}),
			passagesAct: () => Promise.reject(new Error('not used')),
			passagesUndo: () => Promise.reject(new Error('not used'))
		});
		render(PassagesPanel, { project: 'job_1', cut: 'cut_1', flow });
		expect(
			await screen.findByText('The passages could not be read. The library could not be read.')
		).toBeTruthy();
	});
});

describe('every action is reversible', () => {
	it('Undo puts the list back after each action', async () => {
		const core = fakePassages();
		const flow = new PassagesFlow(core.commands);
		await flow.load('job_1', 'cut_1');
		const actions: [string, () => Promise<boolean>][] = [
			['keep', () => flow.keep(flow.items[0])],
			['keep a suggestion', () => flow.keep(flow.items[3])],
			[
				'change',
				() => {
					flow.change(flow.items[1]);
					flow.draft = 'Where you go, I will go.';
					return flow.save(flow.items[1]);
				}
			],
			[
				'use',
				() => {
					flow.change(flow.items[3]);
					flow.listened = true;
					return flow.save(flow.items[3]);
				}
			],
			['flag', () => flow.flag(2)]
		];
		for (const [name, act] of actions) {
			const before = JSON.stringify(flow.view?.items);
			expect(await act(), name).toBe(true);
			expect(JSON.stringify(flow.view?.items), name).not.toBe(before);
			await flow.undo();
			expect(JSON.stringify(flow.view?.items), name).toBe(before);
		}
	});
});
