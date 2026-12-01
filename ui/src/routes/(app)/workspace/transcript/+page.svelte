<!--
  The Transcript step: read and correct the text.

  - Corrected: the editor (CodeMirror 6, `#lib/transcript/editor.ts`), one
    line for each caption, times in the margin as buttons that play from the
    line. Every change is saved row by row as it is made
    (`#lib/transcript/saving.ts`), and the toolbar's one save state says so.
  - As heard: the words as the speech model first wrote them, read only.
  - Readable: the paragraphs, the whole text on the page at once.
  - The spoken word is highlighted while the recording plays; Follow
    playback keeps it on the screen. Unsure words have a dotted underline,
    words the spelling check does not know a wavy one.
  - Undo and Redo are the core's (they survive closing the app) and say what
    they undo: "Undo typing". Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z in the editor.
  - Find and replace on Ctrl+F; Spelling at the caret or with F7; Earlier
    versions beside the text.
  - The caret, the selection and the scroll position stay through every
    one of these, and come back when the sermon is opened again in this
    session.

  `&at=12:34` (a line a search found) opens at that line. The side column is
  shared: Earlier versions here; P3-06's Passages to check, P3-07's Speakers,
  P3-08's Names and words (from the toolbar or the command palette) and
  P3-09's Lines and timings (`#lib/cues`) mount beside it, stacked in toolbar
  order with Passages to check last. Enter splits the line at the cursor.
-->
<script module lang="ts">
	/** Where the person was in each sermon, for coming back in this session. */
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- a record, never shown
	const placeKept = new Map<string, Place>();
	type Mode = 'corrected' | 'heard' | 'readable';
	/** A place in the text by line and column, so it survives the text being read again. */
	interface Spot {
		line: number;
		col: number;
	}
	interface Place {
		anchor: Spot;
		head: Spot;
		scroll: number;
		mode: Mode;
		follow: boolean;
		/** The found line's time the page was opened at, if any. */
		at: string | null;
	}
</script>

<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import { EditorSelection, EditorState } from '@codemirror/state';
	import { EditorView } from '@codemirror/view';
	import type {
		EditOutcome_Serialize as EditOutcome,
		EditSort,
		History_Serialize as History,
		LineDiffView,
		LineEdit,
		LineUpdate_Serialize as LineUpdate,
		ParagraphView,
		TranscriptView_Serialize as TranscriptView,
		VersionItem
	} from '#lib/bindings.js';
	import Button from '#lib/components/Button.svelte';
	import Note from '#lib/components/Note.svelte';
	import SegmentedControl from '#lib/components/SegmentedControl.svelte';
	import Switch from '#lib/components/Switch.svelte';
	import { toast } from '#lib/components/toasts.svelte.js';
	import type { SegmentOption } from '#lib/components/types.js';
	import { PassagesPanel, passages } from '#lib/passages/index.js';
	import { SpeakersPanel, speakers } from '#lib/speakers/index.js';
	import { VocabularyPanel, vocabulary, vocabularyRequests } from '#lib/vocabulary/index.js';
	import {
		LinesPanel,
		cues,
		targetOf,
		type CuesOutcome,
		type LineAction,
		type LineTarget
	} from '#lib/cues/index.js';
	import { player } from '#lib/player/index.js';
	import { commands } from '#lib/shell/bridge.js';
	import { describeError } from '#lib/shell/library.svelte.js';
	import {
		fromCore,
		knownWord,
		lineUpdates,
		setMatches,
		spellingEffect,
		transcriptEditor,
		type LineChange,
		type TranscriptEditor
	} from '#lib/transcript/editor.js';
	import FindBar from '#lib/transcript/FindBar.svelte';
	import ReadableView from '#lib/transcript/ReadableView.svelte';
	import { Saver } from '#lib/transcript/saving.js';
	import SpellingBar from '#lib/transcript/SpellingBar.svelte';
	import VersionsPanel from '#lib/transcript/VersionsPanel.svelte';
	import {
		clockMs,
		count,
		countWords,
		findIn,
		lineAt,
		parseClock,
		plural,
		stepLabel
	} from '#lib/transcript/model.js';
	import { focusHeading, workspace, workspaceHref } from '#lib/workspace/workspace.svelte.js';
	import '#lib/transcript/test-hooks.js';

	const id = $derived(page.url.searchParams.get('id') ?? '');
	const at = $derived(page.url.searchParams.get('at'));

	const MODES: SegmentOption[] = [
		{ value: 'corrected', label: 'Corrected' },
		{ value: 'heard', label: 'As heard' },
		{ value: 'readable', label: 'Readable' }
	];

	let data = $state.raw<TranscriptView | null>(null);
	let problem: string | null = $state(null);
	let history: History = $state({ undo: null, redo: null });
	let mode: Mode = $state('corrected');
	let follow = $state(true);
	let busy = $state(false);
	let announcement = $state('');

	// The editors: plain objects, not reactive state.
	let correctedHost: HTMLDivElement | undefined = $state();
	let heardHost: HTMLDivElement | undefined = $state();
	let corrected: { ed: TranscriptEditor; view: EditorView } | null = null;
	let heard: { ed: TranscriptEditor; view: EditorView } | null = null;
	let ids: number[] = [];
	let indexOf = new Map<number, number>();
	let loadedFor = '';

	// Where the caret is, for the status line.
	let heardShown = $state(false);
	let caretLine = $state(0);
	let playingLine = $state(-1);
	let stats = $state({ words: 0, unsure: 0 });

	// Spelling.
	let spellingReady = $state(false);
	let spellLeft = $state(0);
	let spellWord: { from: number; to: number; text: string } | null = $state(null);
	let suggestions: string[] | null = $state(null);
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- a cache, never shown
	const suggestionCache = new Map<string, string[]>();

	// Find and replace.
	let findOpen = $state(false);
	let findText = $state('');
	let replaceText = $state('');
	let matchCase = $state(false);
	let wholeWord = $state(true);
	let found: [number, number][] = [];
	let foundCount = $state(0);
	let currentMatch = $state(-1);
	let findInput: HTMLInputElement | undefined = $state();

	// Readable and Earlier versions.
	let paragraphs: ParagraphView[] | null = $state.raw(null);
	let readPlaying = $state(-1);
	let versionsOpen = $state(false);
	let passagesOpen = $state(true);
	let speakersOpen = $state(false);
	// Names and words (P3-08): opened from the toolbar or the command palette.
	let namesOpen = $state(false);
	let namesFocus = $state(false);
	let linesOpen = $state(false);
	let lineTarget: LineTarget | null = $state.raw(null);
	// The side column shows when any of its panels is open; they stack in it.
	let sideOpen = $derived(versionsOpen || passagesOpen || speakersOpen || namesOpen || linesOpen);
	let versions: VersionItem[] | null = $state.raw(null);
	let compared: { id: string; lines: LineDiffView[] | null } | null = $state.raw(null);
	let versionProblem: string | null = $state(null);

	const saver = new Saver({
		send: (sort: EditSort, edits: LineEdit[]) =>
			commands.transcriptEdit(data?.cut ?? 0, sort, edits),
		onSaved: (outcome) => afterSave(outcome),
		onFailed: (message) => void saveFailed(message),
		onState: (state) => workspace.reportEdits(state)
	});

	function say(words: string) {
		// A trailing no-break space toggles, so the same words are read again.
		announcement = announcement.endsWith(' ') ? words : `${words} `;
	}

	// -------------------------------------------------------------------------
	// Opening
	// -------------------------------------------------------------------------

	async function load(want: string, keepPlace: boolean, kept: Place | null = null) {
		problem = null;
		const result = await commands.transcriptOpen(want);
		if (want !== id) return;
		if (result.status === 'error') {
			problem = describeError(result.error);
			return;
		}
		const place = keepPlace && corrected ? placeOf() : kept;
		const focused = corrected?.view.hasFocus ?? false;
		destroyEditors();
		data = result.data;
		history = result.data.history;
		ids = result.data.lines.map((l) => l.id);
		indexOf = new Map(ids.map((x, i) => [x, i]));
		paragraphs = null;
		versions = null;
		compared = null;
		await tick();
		buildCorrected(place);
		if (focused) corrected?.view.focus();
		void loadSpelling();
	}

	function placeOf(): Place | null {
		if (!corrected) return null;
		const state = corrected.view.state;
		const spot = (pos: number): Spot => {
			const line = state.doc.lineAt(pos);
			return { line: line.number - 1, col: pos - line.from };
		};
		const sel = state.selection.main;
		return {
			anchor: spot(sel.anchor),
			head: spot(sel.head),
			scroll: correctedHost?.isConnected ? (scroller()?.scrollTop ?? 0) : lastScroll,
			mode,
			follow,
			at
		};
	}

	/** Puts the caret, the selection and the scroll back where `place` says. */
	function restorePlace(view: EditorView, place: Place) {
		const doc = view.state.doc;
		const pos = (spot: Spot) => {
			const line = doc.line(Math.min(Math.max(0, spot.line), doc.lines - 1) + 1);
			return line.from + Math.min(spot.col, line.length);
		};
		view.dispatch({ selection: EditorSelection.single(pos(place.anchor), pos(place.head)) });
		const s = scroller();
		// The page may not be its full height in the first frame: try again until it holds.
		let tries = 0;
		const apply = () => {
			if (!s || !view.dom.isConnected) return;
			s.scrollTop = place.scroll;
			if (Math.abs(s.scrollTop - place.scroll) > 2 && ++tries < 30) requestAnimationFrame(apply);
		};
		requestAnimationFrame(apply);
	}

	/** The page's scroll position, kept as it changes: the page may be gone when it is needed. */
	let lastScroll = 0;
	let stopScroll: (() => void) | null = null;

	function watchScroll() {
		stopScroll?.();
		const s = scroller();
		if (!s) return;
		const onscroll = () => {
			if (mode === 'corrected') lastScroll = s.scrollTop;
		};
		s.addEventListener('scroll', onscroll, { passive: true });
		stopScroll = () => s.removeEventListener('scroll', onscroll);
	}

	function scroller(): HTMLElement | null {
		let el = correctedHost?.parentElement ?? null;
		while (el) {
			const o = getComputedStyle(el).overflowY;
			if (o === 'auto' || o === 'scroll') return el;
			el = el.parentElement;
		}
		return document.scrollingElement as HTMLElement | null;
	}

	function buildCorrected(place: Place | null) {
		if (!data || !correctedHost) return;
		const ed = transcriptEditor({
			lines: data.lines,
			readOnly: false,
			label: 'Transcript',
			describedBy: 'transcript-keys',
			hooks: {
				onEdit,
				onUndo: () => void undoRedo(false),
				onRedo: () => void undoRedo(true),
				onPlay: playFrom,
				onFind: () => void openFind(),
				onSpellingNext: (dir) => void nextSpelling(dir),
				onSelection: (state) => selectionMoved(state),
				onSplit: (line, at) => void splitAt(line, at)
			}
		});
		const view = new EditorView({
			parent: correctedHost,
			state: EditorState.create({ doc: ed.doc, extensions: ed.extension })
		});
		corrected = { ed, view };
		watchScroll();
		stats = {
			words: countWords(data.lines.map((l) => l.text)),
			unsure: view.state.field(ed.unsure).size
		};
		const atMs = parseClock(at);
		if (place) {
			restorePlace(view, place);
		} else if (atMs !== null) {
			const n = Math.max(0, lineAt(ed.starts, atMs));
			const line = view.state.doc.line(Math.min(n, view.state.doc.lines - 1) + 1);
			view.dispatch({
				selection: EditorSelection.cursor(line.from),
				effects: EditorView.scrollIntoView(line.from, { y: 'center' })
			});
		}
		selectionMoved(view.state);
	}

	function buildHeard() {
		if (!data || !heardHost || heard) return;
		const ed = transcriptEditor({
			lines: data.lines.map((l) => ({
				start: l.start,
				text: l.heard ?? '',
				words: l.heardWords
			})),
			readOnly: true,
			label: 'Transcript as heard, read only',
			describedBy: 'transcript-keys',
			hooks: { onPlay: playFrom, onFind: () => void openFind() }
		});
		const view = new EditorView({
			parent: heardHost,
			state: EditorState.create({ doc: ed.doc, extensions: ed.extension })
		});
		heard = { ed, view };
	}

	function destroyEditors() {
		corrected?.view.destroy();
		heard?.view.destroy();
		corrected = null;
		heard = null;
		heardShown = mode === 'heard';
	}

	async function loadSpelling() {
		const cut = data?.cut;
		if (cut === undefined) return;
		const result = await commands.transcriptSpelling(cut);
		if (result.status !== 'ok' || !corrected || data?.cut !== cut) return;
		const effect = spellingEffect(
			result.data
				.map((l) => ({ index: indexOf.get(l.id) ?? -1, spans: l.misspelt }))
				.filter((l) => l.index >= 0)
		);
		corrected.view.dispatch({ effects: effect });
		spellingReady = true;
		countSpelling();
	}

	function countSpelling() {
		if (corrected) spellLeft = corrected.view.state.field(corrected.ed.misspelt).size;
	}

	// -------------------------------------------------------------------------
	// Saving, Undo and Redo
	// -------------------------------------------------------------------------

	function onEdit(changes: LineChange[], sort: EditSort) {
		saver.push(
			sort,
			changes.map((c) => ({ id: ids[c.index], before: c.before, after: c.after }))
		);
	}

	function afterSave(outcome: EditOutcome) {
		history = outcome.history;
		applyUpdates(outcome.lines, false);
	}

	/** Puts the core's lines in the editor: their words, and their text when it came from the core. */
	function applyUpdates(lines: LineUpdate[], text: boolean) {
		if (!corrected) return;
		const view = corrected.view;
		if (text) {
			const changes = [];
			for (const u of lines) {
				const index = indexOf.get(u.id);
				if (index === undefined) continue;
				const line = view.state.doc.line(index + 1);
				if (line.text !== u.text) changes.push({ from: line.from, to: line.to, insert: u.text });
			}
			if (changes.length) view.dispatch({ changes, annotations: fromCore.of(true) });
		}
		const effects = lineUpdates(
			view.state,
			lines.map((u) => ({
				index: indexOf.get(u.id) ?? -1,
				text: u.text,
				words: u.words,
				misspelt: spellingReady ? u.misspelt : null
			}))
		);
		if (effects.length) view.dispatch({ effects });
		if (text && data) {
			stats = {
				words: countWords(textsNow()),
				unsure: view.state.field(corrected.ed.unsure).size
			};
		}
		countSpelling();
		selectionMoved(view.state);
	}

	function textsNow(): string[] {
		if (!corrected) return [];
		const out: string[] = [];
		for (const line of corrected.view.state.doc.iterLines()) out.push(line);
		return out;
	}

	async function saveFailed(message: string) {
		toast(`${message} Your last change was not saved; the transcript was read again.`);
		await load(id, true);
	}

	/** Undo and Redo run one after another, in the order asked. */
	let undoChain: Promise<void> = Promise.resolve();

	function undoRedo(redo: boolean): Promise<void> {
		undoChain = undoChain.then(() => runUndo(redo));
		return undoChain;
	}

	async function runUndo(redo: boolean) {
		if (!data) return;
		await saver.flush();
		const kind = redo ? history.redo : history.undo;
		if (!kind) {
			say(redo ? 'Nothing to redo.' : 'Nothing to undo.');
			return;
		}
		busy = true;
		const result = redo
			? await commands.transcriptRedo(data.cut)
			: await commands.transcriptUndo(data.cut);
		busy = false;
		if (result.status === 'error') {
			toast(describeError(result.error));
			await load(id, true);
			return;
		}
		history = result.data.history;
		applyUpdates(result.data.lines, true);
		paragraphs = null;
		if (mode === 'readable') void loadReadable();
		// Undoing a check changes Passages to check too; lines may come or go.
		if (kind === 'review' && passagesOpen) void passages.load(id, data.cutId);
		if (kind === 'speakers' && speakersOpen) void speakers.load(id, data.cutId);
		if (kind === 'corrections' && namesOpen) void vocabulary.load(data.cut);
		if (kind === 'lines') await load(id, true);
		if ((kind === 'lines' || kind === 'tidy') && linesOpen && data) void cues.load(data.cut);
		const label = stepLabel(redo ? 'Redo' : 'Undo', kind).replace(/^(Undo|Redo) /, '');
		say(
			`${redo ? 'Redone' : 'Undone'}: ${label}. ${plural(result.data.lines.length, 'line')} changed.`
		);
	}

	// -------------------------------------------------------------------------
	// Passages to check
	// -------------------------------------------------------------------------

	/** Brings in lines Passages to check changed, and the sermon's one undo history. */
	async function refreshFromCore() {
		if (!data) return;
		await saver.flush();
		const result = await commands.transcriptRefresh(data.cut);
		if (result.status === 'error') return;
		history = result.data.history;
		if (result.data.lines.length) {
			applyUpdates(result.data.lines, true);
			paragraphs = null;
			if (mode === 'readable') void loadReadable();
		}
	}

	// Each Keep, Change, Use the suggestion or Undo there says what it did.
	let passagesSeen: unknown = null;
	$effect(() => {
		const view = passages.view;
		if (view === passagesSeen) return;
		const first = passagesSeen === null;
		passagesSeen = view;
		if (!first && view) void refreshFromCore();
	});

	// Speakers' changes are steps on the same history.
	let speakersSeen: unknown = null;
	$effect(() => {
		const view = speakers.view;
		if (view === speakersSeen) return;
		const first = speakersSeen === null;
		speakersSeen = view;
		if (!first && view) void refreshFromCore();
	});

	function showPassageLine(line: number) {
		if (mode !== 'corrected') void setMode('corrected');
		if (!corrected || line < 0 || line >= corrected.view.state.doc.lines) return;
		const l = corrected.view.state.doc.line(line + 1);
		corrected.view.dispatch({
			selection: EditorSelection.range(l.from, l.to),
			effects: EditorView.scrollIntoView(l.from, { y: 'center' })
		});
	}

	function listenPassage(startMs: number, endMs: number) {
		if (!data) return;
		void player.playRange((data.offset + startMs) / 1000, (data.offset + endMs) / 1000);
	}

	// -------------------------------------------------------------------------
	// Lines and timings
	// -------------------------------------------------------------------------

	/** A change of the lines was saved: read them again, and put the cursor on the changed line. */
	async function linesChanged(outcome: CuesOutcome, action: LineAction | 'tidy' | 'enter') {
		history = outcome.history;
		paragraphs = null;
		if (mode === 'readable') void loadReadable();
		if (passagesOpen && data) void passages.load(id, data.cutId);
		if (action === 'tidy') return;
		await load(id, true);
		if (action === 'enter' && outcome.line !== null && corrected) {
			const i = indexOf.get(outcome.line) ?? -1;
			if (i < 0) return;
			const line = corrected.view.state.doc.line(i + 1);
			corrected.view.dispatch({ selection: EditorSelection.cursor(line.from) });
			corrected.view.focus();
			say(outcome.message);
		}
	}

	/** Enter in the text: split the line at the cursor. */
	async function splitAt(line: number, at: number) {
		if (!data || busy) return;
		const done = await cues.act({ kind: 'split', line: ids[line], at }, data.cut);
		if (done) await linesChanged(done, 'enter');
		else if (cues.refusal) say(cues.refusal);
	}

	// -------------------------------------------------------------------------
	// Playing
	// -------------------------------------------------------------------------

	function playFrom(ms: number) {
		if (!data) return;
		player.seek((data.offset + ms) / 1000);
		void player.play();
	}

	function onPosition(seconds: number) {
		if (!data) return;
		const ms = seconds * 1000 - data.offset;
		const following = follow && player.playing;
		if (mode === 'corrected' && corrected) {
			corrected.ed.setTime(corrected.view, ms, following);
			const n = corrected.ed.nowLine(corrected.view.state);
			if (n !== playingLine) playingLine = n;
		} else if (mode === 'heard' && heard) {
			heard.ed.setTime(heard.view, ms, following);
		} else if (mode === 'readable' && paragraphs) {
			const i = lineAt(
				paragraphs.map((p) => p.start),
				ms
			);
			if (i !== readPlaying) {
				readPlaying = i;
				if (following && i >= 0)
					document
						.getElementById(`para-${i}`)
						?.scrollIntoView({ block: 'nearest', behavior: 'instant' });
			}
		}
	}

	// -------------------------------------------------------------------------
	// Caret and spelling
	// -------------------------------------------------------------------------

	function selectionMoved(state: EditorState) {
		lineTarget = targetOf(state, ids, (i) => data?.lines[i]);
		const head = state.selection.main.head;
		const n = state.doc.lineAt(head).number - 1;
		if (n !== caretLine) caretLine = n;
		if (!corrected) return;
		let hit: { from: number; to: number } | null = null;
		state.field(corrected.ed.misspelt).between(head, head, (from, to) => {
			hit = { from, to };
			return false;
		});
		const h = hit as { from: number; to: number } | null;
		if (!h) {
			if (spellWord) spellWord = null;
			return;
		}
		if (spellWord && spellWord.from === h.from && spellWord.to === h.to) return;
		const text = state.sliceDoc(h.from, h.to);
		spellWord = { from: h.from, to: h.to, text };
		void suggest(text);
	}

	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- requests on their way, never shown
	const asking = new Map<string, Promise<string[]>>();

	async function suggest(word: string) {
		const cached = suggestionCache.get(word);
		if (cached) {
			suggestions = cached;
			return;
		}
		suggestions = null;
		let request = asking.get(word);
		if (!request) {
			request = commands.transcriptSuggest(word).then((r) => (r.status === 'ok' ? r.data : []));
			asking.set(word, request);
		}
		const list = await request;
		asking.delete(word);
		suggestionCache.set(word, list);
		if (spellWord?.text === word) suggestions = list;
	}

	async function nextSpelling(dir: 1 | -1) {
		if (!corrected) return;
		const view = corrected.view;
		const all: { from: number; to: number }[] = [];
		view.state.field(corrected.ed.misspelt).between(0, view.state.doc.length, (from, to) => {
			all.push({ from, to });
		});
		if (!all.length) {
			say(spellingReady ? 'No spelling to check.' : 'The spelling check is still starting.');
			return;
		}
		const head = view.state.selection.main.head;
		let i =
			dir === 1
				? all.findIndex((r) => r.from > head)
				: all.findLastIndex((r) => r.to < view.state.selection.main.from);
		if (i < 0) i = dir === 1 ? 0 : all.length - 1;
		const r = all[i];
		view.dispatch({
			selection: EditorSelection.range(r.from, r.to),
			effects: EditorView.scrollIntoView(r.from, { y: 'center' })
		});
		await suggest(view.state.sliceDoc(r.from, r.to));
		await tick();
		document.querySelector<HTMLButtonElement>('.spell button')?.focus();
	}

	function useSpelling(word: string) {
		if (!corrected || !spellWord) return;
		const { from, to } = spellWord;
		corrected.view.dispatch({
			changes: { from, to, insert: word },
			selection: EditorSelection.cursor(from + word.length),
			userEvent: 'input.replace'
		});
		corrected.view.focus();
		say(`Changed to ${word}.`);
	}

	async function addWord() {
		if (!corrected || !spellWord || !data) return;
		const word = spellWord.text;
		const result = await commands.transcriptAddWord(data.cut, word);
		if (result.status === 'error') {
			toast(describeError(result.error));
			return;
		}
		corrected.view.dispatch({ effects: knownWord.of(word) });
		countSpelling();
		spellWord = null;
		corrected.view.focus();
		toast(`“${word}” was added to Added words in Names and words. It is not marked again.`);
		if (namesOpen) void vocabulary.load(data.cut);
	}

	// -------------------------------------------------------------------------
	// Names and words
	// -------------------------------------------------------------------------

	/** Lines Apply approved corrections or Undo last corrections changed. */
	function fromNames(outcome: EditOutcome) {
		history = outcome.history;
		applyUpdates(outcome.lines, true);
		paragraphs = null;
		if (mode === 'readable') void loadReadable();
	}

	function toggleNames() {
		namesFocus = false;
		namesOpen = !namesOpen;
	}

	$effect(() => {
		if (vocabularyRequests.pending && data) {
			vocabularyRequests.take();
			namesFocus = true;
			// Already open: its heading takes focus now; else it does as it opens.
			if (namesOpen)
				document.querySelector<HTMLElement>('#transcript-side [data-names-heading]')?.focus();
			namesOpen = true;
		}
	});

	function backToWord() {
		corrected?.view.focus();
	}

	// -------------------------------------------------------------------------
	// Find and replace
	// -------------------------------------------------------------------------

	function activeView(): EditorView | null {
		return mode === 'heard' ? (heard?.view ?? null) : (corrected?.view ?? null);
	}

	async function openFind() {
		if (mode === 'readable') await setMode('corrected');
		findOpen = true;
		const view = activeView();
		if (view) {
			const sel = view.state.selection.main;
			const picked = view.state.sliceDoc(sel.from, sel.to);
			if (picked && !picked.includes('\n') && picked.length < 200) findText = picked;
		}
		await tick();
		findInput?.focus();
		findInput?.select();
		search();
	}

	function closeFind() {
		findOpen = false;
		found = [];
		foundCount = 0;
		currentMatch = -1;
		for (const v of [corrected?.view, heard?.view])
			v?.dispatch({ effects: setMatches.of({ ranges: [], current: -1 }) });
		activeView()?.focus();
	}

	function search(keepPlace = false) {
		const view = activeView();
		if (!view) return;
		const out: [number, number][] = [];
		if (findText) {
			for (let n = 1; n <= view.state.doc.lines; n++) {
				const line = view.state.doc.line(n);
				for (const [a, b] of findIn(line.text, { text: findText, matchCase, wholeWord }))
					out.push([line.from + a, line.from + b]);
			}
		}
		found = out;
		foundCount = out.length;
		const head = view.state.selection.main.from;
		currentMatch = out.length
			? keepPlace
				? Math.min(Math.max(0, currentMatch), out.length - 1)
				: Math.max(
						0,
						out.findIndex(([a]) => a >= head)
					)
			: -1;
		view.dispatch({ effects: setMatches.of({ ranges: out, current: currentMatch }) });
	}

	function moveMatch(dir: 1 | -1) {
		const view = activeView();
		if (!view || !found.length) return;
		search(true);
		if (!found.length) return;
		currentMatch = (currentMatch + dir + found.length) % found.length;
		const [a, b] = found[currentMatch];
		view.dispatch({
			selection: EditorSelection.range(a, b),
			effects: [
				setMatches.of({ ranges: found, current: currentMatch }),
				EditorView.scrollIntoView(a, { y: 'center' })
			]
		});
	}

	function showMatch() {
		const view = activeView();
		const m = found[currentMatch];
		if (!view || !m) return;
		view.dispatch({
			selection: EditorSelection.range(m[0], m[1]),
			effects: [
				setMatches.of({ ranges: found, current: currentMatch }),
				EditorView.scrollIntoView(m[0], { y: 'center' })
			]
		});
	}

	function replaceOne() {
		if (!corrected || mode !== 'corrected') return;
		search(true);
		const m = found[currentMatch];
		if (!m) return;
		corrected.view.dispatch({
			changes: { from: m[0], to: m[1], insert: replaceText },
			selection: EditorSelection.cursor(m[0] + replaceText.length),
			userEvent: 'input.replace'
		});
		search(true);
		if (found.length) showMatch();
		say(`Replaced 1. ${plural(foundCount, 'more', 'more')} found.`);
	}

	async function replaceAll() {
		if (!data || !findText || busy) return;
		busy = true;
		await saver.flush();
		const result = await commands.transcriptReplaceAll(
			data.cut,
			findText,
			replaceText,
			matchCase,
			wholeWord
		);
		busy = false;
		if (result.status === 'error') {
			toast(describeError(result.error));
			return;
		}
		history = result.data.outcome.history;
		applyUpdates(result.data.outcome.lines, true);
		search(true);
		say(
			result.data.count === 0
				? 'Nothing was replaced.'
				: `Replaced ${plural(result.data.count, 'time')} in ${plural(result.data.outcome.lines.length, 'line')}.`
		);
	}

	// -------------------------------------------------------------------------
	// Views
	// -------------------------------------------------------------------------

	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- a record, never shown
	const scrollByMode = new Map<Mode, number>();

	async function setMode(next: Mode) {
		if (next === mode) return;
		const s = scroller();
		if (s) scrollByMode.set(mode, s.scrollTop);
		if (findOpen) closeFind();
		mode = next;
		await tick();
		if (next === 'heard') {
			heardShown = true;
			await tick();
			buildHeard();
		}
		if (next === 'readable') void loadReadable();
		const saved = scrollByMode.get(next);
		if (s && saved !== undefined) s.scrollTop = saved;
		(next === 'corrected' ? corrected : next === 'heard' ? heard : null)?.view.requestMeasure();
	}

	async function loadReadable() {
		if (!data) return;
		await saver.flush();
		const result = await commands.transcriptReadable(data.cut);
		if (result.status === 'ok') paragraphs = result.data;
		else toast(describeError(result.error));
	}

	// -------------------------------------------------------------------------
	// Earlier versions
	// -------------------------------------------------------------------------

	async function toggleVersions() {
		versionsOpen = !versionsOpen;
		if (versionsOpen && versions === null) await readVersions();
	}

	async function readVersions() {
		if (!data) return;
		const result = await commands.transcriptVersions(data.cut);
		if (result.status === 'ok') versions = result.data;
		else versionProblem = describeError(result.error);
	}

	async function saveVersion(name: string): Promise<boolean> {
		if (!data) return false;
		busy = true;
		await saver.flush();
		const result = await commands.transcriptVersionSave(data.cut, name);
		busy = false;
		if (result.status === 'error') {
			versionProblem = describeError(result.error);
			return false;
		}
		versionProblem = null;
		versions = result.data;
		say(`Saved the version “${name.trim()}”.`);
		return true;
	}

	/** Deletes a version; the toast's Undo brings it back. The text does not change. */
	async function deleteVersion(version: string): Promise<boolean> {
		if (!data || busy) return false;
		const cut = data.cut;
		const item = versions?.find((v) => v.id === version);
		const name = item?.name ?? 'the version';
		busy = true;
		const result = await commands.transcriptVersionDelete(cut, version);
		busy = false;
		if (result.status === 'error') {
			versionProblem = describeError(result.error);
			return false;
		}
		versionProblem = null;
		versions = result.data;
		if (compared?.id === version) compared = null;
		toast(
			item?.old
				? `Deleted “${name}” from this list. Version 1.1.1’s files are not changed.`
				: `Deleted the version “${name}”. The transcript has not changed.`,
			{ action: { label: 'Undo', run: () => void restoreVersion(cut, version, name) } }
		);
		return true;
	}

	async function restoreVersion(cut: number, version: string, name: string) {
		const result = await commands.transcriptVersionRestore(cut, version);
		if (result.status === 'error') {
			toast(describeError(result.error));
			return;
		}
		if (data?.cut === cut) versions = result.data;
		say(`Brought back the version “${name}”.`);
	}

	async function compare(version: string) {
		if (!data) return;
		if (compared?.id === version) {
			compared = null;
			return;
		}
		await saver.flush();
		compared = { id: version, lines: null };
		const result = await commands.transcriptVersionDiff(data.cut, version);
		if (compared?.id !== version) return;
		if (result.status === 'ok') compared = { id: version, lines: result.data };
		else {
			compared = null;
			versionProblem = describeError(result.error);
		}
	}

	async function goBack(version: string) {
		if (!data || busy) return;
		const name = versions?.find((v) => v.id === version)?.name ?? 'the version';
		busy = true;
		await saver.flush();
		const result = await commands.transcriptVersionGoBack(data.cut, version);
		busy = false;
		if (result.status === 'error') {
			versionProblem = describeError(result.error);
			return;
		}
		history = result.data.history;
		applyUpdates(result.data.lines, true);
		paragraphs = null;
		if (mode === 'readable') void loadReadable();
		if (compared) {
			compared = null;
			void compare(version);
		}
		toast(
			result.data.lines.length === 0
				? `The transcript already reads as “${name}”.`
				: `Went back to “${name}”. ${plural(result.data.lines.length, 'line')} changed.`,
			result.data.lines.length === 0
				? {}
				: { action: { label: 'Undo', run: () => void undoRedo(false) } }
		);
	}

	function showLine(lineId: number) {
		if (mode !== 'corrected') void setMode('corrected');
		const index = indexOf.get(lineId);
		if (!corrected || index === undefined) return;
		const line = corrected.view.state.doc.line(index + 1);
		corrected.view.dispatch({
			selection: EditorSelection.cursor(line.from),
			effects: EditorView.scrollIntoView(line.from, { y: 'center' })
		});
		corrected.view.focus();
	}

	// -------------------------------------------------------------------------
	// The page
	// -------------------------------------------------------------------------

	$effect(() => {
		const want = id;
		if (!want || want === loadedFor) return;
		loadedFor = want;
		const kept = placeKept.get(want);
		if (kept) {
			mode = kept.mode === 'readable' ? 'corrected' : kept.mode;
			follow = kept.follow;
		}
		// Back where the person was, unless a found line asks for another place.
		const back = kept && (!at || kept.at === at) ? kept : null;
		void load(want, false, back).then(() => {
			if (mode === 'heard') {
				heardShown = true;
				void tick().then(buildHeard);
			}
		});
	});

	function onkeydown(e: KeyboardEvent) {
		if (e.defaultPrevented || document.querySelector('dialog[open]')) return;
		const mod = e.ctrlKey || e.metaKey;
		if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'f') {
			e.preventDefault();
			void openFind();
		}
	}

	async function continueToPublish() {
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
		await goto(workspaceHref(id, 'publish'), { reset: false });
		// The button is gone with this page: focus goes to the new page's heading.
		await focusHeading('step-heading');
	}

	/** For browser tests only: where the caret and the page are. Left out of every other build. */
	function testHooks() {
		if (import.meta.env.VITE_SS_MOCK !== '1') return;
		window.__ssTranscript = {
			selection: () => {
				const s = corrected?.view.state.selection.main;
				return s ? { anchor: s.anchor, head: s.head } : null;
			},
			scrollTop: () => scroller()?.scrollTop ?? 0,
			text: (i: number) => corrected?.view.state.doc.line(i + 1).text ?? '',
			lines: () => corrected?.view.state.doc.lines ?? 0,
			caretTo: (i: number, end: boolean) => {
				if (!corrected) return;
				const line = corrected.view.state.doc.line(i + 1);
				corrected.view.dispatch({
					selection: EditorSelection.cursor(end ? line.to : line.from),
					effects: EditorView.scrollIntoView(line.from, { y: 'center' })
				});
				corrected.view.focus();
			},
			select: (from: number, to: number) => {
				corrected?.view.dispatch({ selection: EditorSelection.range(from, to) });
				corrected?.view.focus();
			},
			lineStart: (i: number) => corrected?.view.state.doc.line(i + 1).from ?? 0
		};
	}

	// Where the person was, while the page is still there to measure.
	let placeSaved = false;
	beforeNavigate(() => {
		const place = placeOf();
		if (place && id) {
			placeKept.set(id, place);
			placeSaved = true;
		}
	});

	onMount(() => {
		const stop = player.onPosition(onPosition);
		cues.flush = () => saver.flush();
		testHooks();
		return () => {
			stop();
			cues.flush = null;
			stopScroll?.();
			if (import.meta.env.VITE_SS_MOCK === '1') delete window.__ssTranscript;
			if (!placeSaved) {
				const place = placeOf();
				if (place && id) placeKept.set(id, place);
			}
			const cut = data?.cut;
			void saver.flush().then(() => {
				if (cut !== undefined) void commands.transcriptClose(cut);
			});
			destroyEditors();
		};
	});

	const undoLabel = $derived(stepLabel('Undo', history.undo));
	const redoLabel = $derived(stepLabel('Redo', history.redo));
	const lineCount = $derived(data?.lines.length ?? 0);
	const caretTime = $derived(data?.lines[caretLine]?.start ?? 0);
</script>

<svelte:window {onkeydown} />

<section class="transcript" aria-labelledby="transcript-heading">
	<h2 id="transcript-heading" class="sr-only">Transcript</h2>
	{#if problem}
		<Note tone="problem" title="The transcript could not be opened">{problem}</Note>
	{:else if !data}
		<p class="hint" role="status">Opening the transcript…</p>
	{:else}
		<div class="bar">
			<SegmentedControl
				label="Version of the text"
				options={MODES}
				value={mode}
				onchange={(v: string) => void setMode(v as Mode)}
			/>
			<Button
				size="sm"
				variant="quiet"
				icon="search"
				aria-expanded={findOpen}
				aria-keyshortcuts="Control+F"
				onclick={() => (findOpen ? closeFind() : void openFind())}
			>
				Find
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="undo"
				disabled={!history.undo || busy || mode !== 'corrected'}
				aria-keyshortcuts="Control+Z"
				onclick={() => void undoRedo(false)}
			>
				{undoLabel}
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="forward"
				disabled={!history.redo || busy || mode !== 'corrected'}
				aria-keyshortcuts="Control+Y"
				onclick={() => void undoRedo(true)}
			>
				{redoLabel}
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="check"
				aria-expanded={passagesOpen}
				aria-controls="transcript-side"
				onclick={() => (passagesOpen = !passagesOpen)}
			>
				Passages to check
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="volume"
				aria-expanded={speakersOpen}
				aria-controls="transcript-side"
				onclick={() => (speakersOpen = !speakersOpen)}
			>
				Speakers
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="book"
				aria-expanded={namesOpen}
				aria-controls="transcript-side"
				onclick={toggleNames}
			>
				Names and words
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="menu"
				aria-expanded={linesOpen}
				aria-controls="transcript-side"
				onclick={() => (linesOpen = !linesOpen)}
			>
				Lines and timings
			</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="list"
				aria-expanded={versionsOpen}
				aria-controls="transcript-side"
				onclick={() => void toggleVersions()}
			>
				Earlier versions
			</Button>
			<div class="follow">
				<Switch
					label="Follow playback"
					checked={follow}
					onchange={(on: boolean) => (follow = on)}
				/>
			</div>
			<div class="grow"></div>
			<Button size="sm" variant="primary" onclick={() => void continueToPublish()}>
				Continue to Publish
			</Button>
		</div>

		{#if findOpen}
			<FindBar
				bind:find={findText}
				bind:replace={replaceText}
				bind:matchCase
				bind:wholeWord
				bind:findInput
				found={foundCount}
				current={currentMatch}
				{busy}
				readOnly={mode !== 'corrected'}
				onsearch={() => search()}
				onmove={moveMatch}
				onreplace={replaceOne}
				onreplaceall={() => void replaceAll()}
				onclose={closeFind}
			/>
		{/if}

		{#if mode === 'corrected' && spellWord}
			<SpellingBar
				word={spellWord.text}
				{suggestions}
				left={spellLeft}
				onuse={useSpelling}
				onadd={() => void addWord()}
				onback={backToWord}
			/>
		{/if}

		<p id="transcript-keys" class="keys">
			Each line is one caption. Enter splits the line at the cursor. Alt+T says the line and its
			time. Alt+Enter, or Alt and click, plays from a word. F8 goes to the next unsure word, F7 to
			the next spelling to check. Ctrl+F finds and replaces.
		</p>

		<div class="tx" class:with-side={sideOpen}>
			<div class="main">
				<div class="editor" hidden={mode !== 'corrected'} bind:this={correctedHost}></div>
				{#if heardShown}
					<div class="heard-wrap" hidden={mode !== 'heard'}>
						<Note tone="info" title="As heard">
							These are the words the speech model wrote, before any corrections. They cannot be
							changed.
						</Note>
						<div class="editor" bind:this={heardHost}></div>
					</div>
				{/if}
				{#if mode === 'readable'}
					<ReadableView {paragraphs} playing={readPlaying} onplay={playFrom} />
				{/if}
				<p class="status num">
					<span>Line {count(caretLine + 1)} of {count(lineCount)} · {clockMs(caretTime)}</span>
					{#if playingLine >= 0}<span>Playing line {count(playingLine + 1)}</span>{/if}
					<span>{plural(lineCount, 'line')} · {plural(stats.words, 'word')}</span>
					<span>{plural(stats.unsure, 'unsure word')}</span>
					{#if spellingReady}<span>{plural(spellLeft, 'spelling')} to check</span>{/if}
				</p>
			</div>
			<!-- The side column: Passages to check (P3-06), Speakers (P3-07),
			     Names and words (P3-08), Lines and timings (P3-09) and Earlier versions. -->
			<aside id="transcript-side" class="side" aria-label="Transcript tools" hidden={!sideOpen}>
				{#if speakersOpen}
					<SpeakersPanel project={id} cut={data.cutId} />
				{/if}
				{#if namesOpen}
					<VocabularyPanel
						cut={data.cut}
						beforechange={() => saver.flush()}
						onlines={fromNames}
						onwords={() => void loadSpelling()}
						onshow={showLine}
						onclose={() => (namesOpen = false)}
						focusOnOpen={namesFocus}
						undoKind={history.undo}
					/>
				{/if}
				{#if linesOpen}
					<LinesPanel
						cut={data.cut}
						target={lineTarget}
						onchanged={(o: CuesOutcome, a: LineAction | 'tidy') => void linesChanged(o, a)}
						onclose={() => (linesOpen = false)}
					/>
				{/if}
				{#if versionsOpen}
					<VersionsPanel
						{versions}
						{compared}
						problem={versionProblem}
						{busy}
						onsave={saveVersion}
						oncompare={(v: string) => void compare(v)}
						ongoback={(v: string) => void goBack(v)}
						ondelete={deleteVersion}
						onshow={showLine}
						onclose={() => (versionsOpen = false)}
					/>
				{/if}
				{#if passagesOpen}
					<PassagesPanel
						project={id}
						cut={data.cutId}
						listen={listenPassage}
						onshow={showPassageLine}
					/>
				{/if}
			</aside>
		</div>
	{/if}
	<p class="sr-only" role="status" aria-live="polite">{announcement}</p>
</section>

<style>
	.transcript {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.bar {
		position: sticky;
		top: 0;
		z-index: 3;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2) 0;
		background: var(--bg);
		border-bottom: 1px solid var(--border);
	}
	.follow {
		display: flex;
		align-items: center;
	}
	.grow {
		flex: 1;
	}
	.keys {
		margin: 0;
		font-size: var(--fs-sm);
		color: var(--muted);
		max-width: 52rem;
	}
	.tx {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
		align-items: start;
	}
	.tx.with-side {
		grid-template-columns: minmax(0, 1fr) minmax(16rem, 22rem);
	}
	.main {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.editor[hidden],
	.heard-wrap[hidden] {
		display: none;
	}
	.heard-wrap {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.editor {
		max-width: 52rem;
	}
	.status {
		position: sticky;
		bottom: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-4);
		margin: 0;
		padding: var(--space-1) var(--space-2);
		background: var(--bg);
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.side {
		position: sticky;
		top: calc(var(--target-main) + var(--space-6));
		max-height: 75vh;
		overflow: auto;
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--r-l);
	}
	.side[hidden] {
		display: none;
	}
	/* Open panels stack in the side column in toolbar order, with Passages
	   to check (open by default) last; each has a rule above it and the
	   same inner space. */
	.side > :global(section) {
		padding: var(--space-3);
	}
	.side > :global(section + section) {
		border-top: 1px solid var(--border);
	}
	.hint {
		margin: 0;
		color: var(--muted);
	}
	@media (max-width: 1100px) {
		.tx.with-side {
			grid-template-columns: minmax(0, 1fr);
		}
		.side {
			position: static;
			max-height: none;
		}
	}
	@media (forced-colors: active) {
		.transcript :global(.cm-now) {
			color: MarkText;
		}
		.transcript :global(.cm-match-current) {
			outline-color: Highlight;
		}
	}
</style>
