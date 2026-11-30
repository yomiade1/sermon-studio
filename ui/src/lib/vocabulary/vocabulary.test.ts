// @vitest-environment jsdom
import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { EditOutcome_Serialize as EditOutcome } from '../bindings';
import { expectNoAxeViolations } from '../components/axe';
import { toasts } from '../components/toasts.svelte';
import { BIBLE_NAMES, corrected, fakeVocabulary, sampleLines } from './fake';
import VocabularyPanel from './VocabularyPanel.svelte';
import { VocabularyFlow } from './vocabulary.svelte';

afterEach(() => toasts.clear());

async function opened() {
	const lines = sampleLines();
	const core = fakeVocabulary(lines);
	const flow = new VocabularyFlow(core.commands);
	const onlines = vi.fn();
	const onwords = vi.fn();
	const onshow = vi.fn();
	const onclose = vi.fn();
	const beforechange = vi.fn(() => Promise.resolve());
	const user = userEvent.setup();
	render(VocabularyPanel, {
		cut: 1,
		flow,
		onlines,
		onwords,
		onshow,
		onclose,
		beforechange,
		focusOnOpen: true
	});
	await screen.findByRole('combobox', { name: 'List' });
	return { core, flow, lines, onlines, onwords, onshow, onclose, beforechange, user };
}

const status = () =>
	[...document.querySelectorAll('[role="status"]')].map((n) => n.textContent).join(' ');
const terms = (name: string) =>
	within(screen.getByRole('list', { name }))
		.getAllByRole('listitem')
		.map((li) => li.textContent?.trim());
const rules = () => screen.queryAllByRole('listitem', { name: /^Correction \d/ });

async function addCorrection(
	user: ReturnType<typeof userEvent.setup>,
	find: string,
	replace: string
) {
	const form = screen.getByRole('form', { name: 'Add a correction' });
	if (find) await user.type(within(form).getByRole('textbox', { name: 'Find' }), find);
	if (replace)
		await user.type(within(form).getByRole('textbox', { name: 'Replace with' }), replace);
	await user.click(within(form).getByRole('button', { name: 'Add the correction' }));
}

describe('corrections work as 1.1.1 Replacement does', () => {
	it('matches whole words with any capitals by default, and Match capitals when asked', () => {
		const c = {
			id: '1',
			find: 'john',
			replace: 'Paul',
			approved: true,
			matchCase: false,
			wholeWord: true
		};
		expect(corrected(c, 'John met john and Johnson.')).toBe('Paul met Paul and Johnson.');
		expect(corrected({ ...c, matchCase: true }, 'John met john.')).toBe('John met Paul.');
		expect(corrected({ ...c, wholeWord: false }, 'Johnson')).toBe('Paulson');
	});
});

describe('Names and words', () => {
	it('shows the five lists, focuses its heading, and has no axe problems', async () => {
		await opened();
		const heading = screen.getByRole('heading', { name: 'Names and words', level: 2 });
		expect(document.activeElement).toBe(heading);
		const list = screen.getByRole('combobox', { name: 'List' });
		const options = within(list)
			.getAllByRole('option')
			.map((o) => o.textContent);
		expect(options).toEqual([
			'Church names (0)',
			'Preachers (0)',
			'Bible names (0)',
			'Church words (0)',
			'Added words (0)'
		]);
		expect(
			screen.getByRole('switch', {
				name: 'Help the speech model recognise these words next time'
			})
		).toBeTruthy();
		await expectNoAxeViolations();
	});

	it('adds and removes words with the keyboard; Undo puts a word back', async () => {
		const { user, onwords } = await opened();
		const field = screen.getByRole('textbox', { name: 'Add to Church names' });
		await user.click(field);
		await user.keyboard('Grace Chapel{Enter}');
		await waitFor(() => expect(terms('Church names')).toEqual(['Grace Chapel']));
		expect((field as HTMLInputElement).value).toBe('');
		expect(onwords).toHaveBeenCalledTimes(1);
		// The same word with other capitals is kept once.
		await user.keyboard('grace chapel{Enter}');
		await waitFor(() => expect(status()).toContain('Added “grace chapel” to Church names.'));
		expect(terms('Church names')).toEqual(['Grace Chapel']);
		await user.keyboard('Hope Hall{Enter}');
		await waitFor(() => expect(terms('Church names')).toHaveLength(2));

		const remove = screen.getByRole('button', { name: 'Remove Grace Chapel' });
		remove.focus();
		await user.keyboard('{Enter}');
		await waitFor(() => expect(terms('Church names')).toEqual(['Hope Hall']));
		// Focus moves to the next word's Remove.
		expect(document.activeElement?.getAttribute('aria-label')).toBe('Remove Hope Hall');
		expect(toasts.items.at(-1)?.message).toBe('Removed “Grace Chapel” from Church names.');
		toasts.act(toasts.items.at(-1)?.id ?? 0);
		await waitFor(() => expect(terms('Church names')).toEqual(['Hope Hall', 'Grace Chapel']));
		await expectNoAxeViolations();
	});

	it('adds the common Bible names once, and shows Added words', async () => {
		const { user, lines } = await opened();
		await user.selectOptions(screen.getByRole('combobox', { name: 'List' }), 'bible');
		await user.click(screen.getByRole('button', { name: 'Add common Bible names' }));
		await waitFor(() => expect(terms('Bible names')).toEqual([...BIBLE_NAMES]));
		await user.click(screen.getByRole('button', { name: 'Add common Bible names' }));
		await waitFor(() =>
			expect(status()).toContain('Bible names already has the common Bible names.')
		);
		lines.added.push('Zarephath');
		await user.selectOptions(screen.getByRole('combobox', { name: 'List' }), 'added');
		await user.click(screen.getByRole('button', { name: 'Add' }));
		expect(screen.getByText('Type a word or name to add.')).toBeTruthy();
		expect(screen.getByText(/Every sermon’s spelling check knows them/)).toBeTruthy();
	});

	it('switches the speech-model hint', async () => {
		const { user } = await opened();
		const hint = screen.getByRole('switch', {
			name: 'Help the speech model recognise these words next time'
		});
		await user.click(hint);
		await waitFor(() => expect(hint.getAttribute('aria-checked')).toBe('true'));
		expect(status()).toContain('The speech model will be helped with these words next time.');
	});

	it('keeps a corrections table, saves each change and shows what would change', async () => {
		const { user, onshow } = await opened();
		await addCorrection(user, 'Habakuk', 'Habakkuk');
		await waitFor(() => expect(rules()).toHaveLength(1));
		const row = within(rules()[0]);
		expect(row.getByRole<HTMLInputElement>('textbox', { name: 'Find' }).value).toBe('Habakuk');
		for (const name of ['Approved', 'Match capitals', 'Whole words only'])
			expect(row.getByRole('checkbox', { name })).toBeTruthy();
		expect(row.getByRole('checkbox', { name: 'Whole words only' })).toHaveProperty('checked', true);

		// Changing Replace with and pressing Enter saves that row.
		const replace = row.getByRole('textbox', { name: 'Replace with' });
		await user.clear(replace);
		await user.type(replace, 'Habakkuk the prophet{Enter}');
		await waitFor(() =>
			expect(status()).toContain('Saved the correction Habakuk → Habakkuk the prophet.')
		);

		await user.click(screen.getByRole('button', { name: 'Show what would change' }));
		const preview = await screen.findByRole('region', { name: 'What would change' });
		expect(within(preview).getByText(/Not approved/)).toBeTruthy();
		expect(within(preview).getByText('1 correction would change 2 lines.', { exact: false }));
		await user.click(within(preview).getAllByRole('button', { name: /^Show the line at/ })[1]);
		expect(onshow).toHaveBeenCalledWith(2);
		await expectNoAxeViolations();

		// An empty Find is refused, and nothing is saved.
		await addCorrection(user, '', 'x');
		expect(screen.getByText('Type the words to find.')).toBeTruthy();
		expect(rules()).toHaveLength(1);
	});

	it('applies approved corrections only when allowed, after asking, and undoes them', async () => {
		const { user, onlines, lines, beforechange } = await opened();
		await addCorrection(user, 'Habakuk', 'Habakkuk');
		await waitFor(() => expect(rules()).toHaveLength(1));
		const apply = () => screen.getByRole('button', { name: 'Apply approved corrections…' });
		expect(apply()).toHaveProperty('disabled', true);
		expect(screen.getByText(/choose “Let me apply approved corrections”/)).toBeTruthy();

		await user.click(within(rules()[0]).getByRole('checkbox', { name: 'Approved' }));
		await user.selectOptions(
			screen.getByRole('combobox', { name: 'When corrections are approved' }),
			'approved'
		);
		await waitFor(() => expect(apply()).toHaveProperty('disabled', false));
		expect(screen.getByText('1 approved correction would change the transcript.')).toBeTruthy();

		await user.click(apply());
		const confirm = await screen.findByRole('region', { name: 'Apply these corrections?' });
		expect(document.activeElement).toBe(confirm);
		expect(within(confirm).getByText(/What was heard is kept, and you can undo this/)).toBeTruthy();
		expect(lines.lines()[0].text).toContain('Habakuk chapter');
		// Cancel changes nothing and goes back to the button.
		await user.click(within(confirm).getByRole('button', { name: 'Cancel' }));
		expect(document.activeElement).toBe(apply());
		expect(lines.lines()[0].text).toContain('Habakuk chapter');

		await user.click(apply());
		await user.click(
			within(await screen.findByRole('region', { name: 'Apply these corrections?' })).getByRole(
				'button',
				{ name: 'Apply these corrections' }
			)
		);
		await waitFor(() => expect(onlines).toHaveBeenCalledTimes(1));
		expect(beforechange).toHaveBeenCalled();
		expect(lines.lines().map((l) => l.text)).toEqual([
			'Please turn with me to Habakkuk chapter three.',
			'Habakkuk waited, and so did pastor jon.',
			'Let us pray together.'
		]);
		const outcome = onlines.mock.calls[0][0] as EditOutcome;
		expect(outcome.history.undo).toBe('corrections');
		expect(status()).toContain('Applied the approved corrections. 2 lines changed.');
		const undo = screen.getByRole('button', { name: 'Undo last corrections' });
		expect(document.activeElement).toBe(undo);
		await user.keyboard('{Enter}');
		await waitFor(() => expect(onlines).toHaveBeenCalledTimes(2));
		expect(lines.lines()[0].text).toBe('Please turn with me to Habakuk chapter three.');
		expect(status()).toContain('Undid the last corrections. 2 lines changed back.');
		await expectNoAxeViolations();
	});

	it('imports a list with its approvals off, offers Undo, and exports', async () => {
		const { user, core, onwords } = await opened();
		await user.click(screen.getByRole('button', { name: 'Import a list…' }));
		await waitFor(() => expect(terms('Church names')).toEqual(['Grace Chapel']));
		expect(onwords).toHaveBeenCalled();
		expect(within(rules()[0]).getByRole('checkbox', { name: 'Approved' })).toHaveProperty(
			'checked',
			false
		);
		expect(toasts.items.at(-1)?.message).toContain('Approve its corrections again');
		toasts.act(toasts.items.at(-1)?.id ?? 0);
		await waitFor(() => expect(rules()).toHaveLength(0));
		await user.click(screen.getByRole('button', { name: 'Export this list…' }));
		await waitFor(() => expect(core.control.exported).toEqual(['names-and-words.json']));
		expect(status()).toContain('Saved the list as names-and-words.json.');
	});

	it('says why a change was refused', async () => {
		const { user, core } = await opened();
		core.control.fail = 'The change could not be saved. The disk may be full.';
		await user.type(screen.getByRole('textbox', { name: 'Add to Church names' }), 'Hope{Enter}');
		const said = await screen.findAllByText('The change could not be saved. The disk may be full.');
		expect(said.length).toBeGreaterThan(0);
		expect(screen.queryByRole('list', { name: 'Church names' })).toBeNull();
	});

	it('closes from its close button', async () => {
		const { user, onclose } = await opened();
		await user.click(screen.getByRole('button', { name: 'Close Names and words' }));
		expect(onclose).toHaveBeenCalled();
	});
});
