<!--
  The app shell: top bar, sidebar and page, the command palette, the import,
  settings and help sheets, toasts, and the recovery screen.

  Start-up: connect to the core, read the appearance and show it, draw the
  shell and tell the core (which then shows the window), then read the
  Library. F6 and Shift+F6 move between the top bar, the sidebar and the page.
  Ctrl+O opens the import sheet, as does dropping recordings on the window.
  Ctrl+1 goes to the Library (Ctrl+2 to 4 open a sermon's steps, in the
  workspace).

  1.1.1's menu bar (File, Tools, Help, Navigate) is the command palette
  (Ctrl+K), as in the prototype: its commands are here, with a sermon's own
  (its steps, its folder, Check this recording's files) while one is open,
  and those are also in the workspace's More actions menu.
-->
<script lang="ts">
	import { onMount, tick, type Snippet } from 'svelte';
	import { goto, preloadCode } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { activity } from '../activity/activity.svelte';
	import { openSermon } from '../activity/open';
	import Button from '../components/Button.svelte';
	import CommandPalette from '../components/CommandPalette.svelte';
	import Note from '../components/Note.svelte';
	import Sheet from '../components/Sheet.svelte';
	import Toaster from '../components/Toaster.svelte';
	import type { Command } from '../components/types';
	import DropHint from '../import/DropHint.svelte';
	import DetailsSheet from '../details/DetailsSheet.svelte';
	import { details } from '../details/details.svelte';
	import ImportSheet from '../import/ImportSheet.svelte';
	import { followImports, importer } from '../import/import.svelte';
	import SettingsSheet from '../settings/SettingsSheet.svelte';
	import Recovery from './Recovery.svelte';
	import Shortcuts from './Shortcuts.svelte';
	import Sidebar from './Sidebar.svelte';
	import TopBar from './TopBar.svelte';
	import { appearance } from './appearance.svelte';
	import { commands, connect, connected, events, type LibraryFilter } from './bridge';
	import { FILTER_TITLES } from './library.svelte';
	import { onRegionKey } from './regions';
	import { library, sheets } from './state.svelte';
	import { toast } from '../components/toasts.svelte';
	import { describeError } from './library.svelte';
	import {
		PAGES,
		PAGE_NAMES,
		lockedReason,
		pageOf,
		workspace,
		workspaceHref,
		type Page
	} from '../workspace/workspace.svelte';
	import { vocabularyRequests } from '../vocabulary/vocabulary.svelte';

	interface Props {
		children: Snippet;
	}

	let { children }: Props = $props();

	type Phase = 'starting' | 'ready' | 'offline' | 'failed';
	let phase: Phase = $state('starting');

	const PALETTE: Command[] = [
		{
			id: 'import',
			label: 'Import a service',
			icon: 'import',
			hint: 'Ctrl O',
			keywords: ['add', 'recording', 'file', 'folder', 'open']
		},
		{ id: 'filter:all', label: 'Show all sermons', icon: 'library', keywords: ['library', 'go'] },
		{
			id: 'filter:needsYou',
			label: 'Show sermons that need you',
			icon: 'todo',
			keywords: ['to do']
		},
		{ id: 'filter:working', label: 'Show sermons being worked on', icon: 'activity' },
		{ id: 'filter:published', label: 'Show published sermons', icon: 'done' },
		{
			id: 'filter:removed',
			label: 'Show recently removed sermons',
			icon: 'undo',
			keywords: ['deleted', 'put back', 'restore']
		},
		{ id: 'search', label: 'Search the library', icon: 'search', keywords: ['find'] },
		{
			id: 'output',
			label: 'Open the output folder',
			icon: 'folder',
			keywords: ['files', 'explorer', 'published']
		},
		{ id: 'settings', label: 'Settings', icon: 'settings', keywords: ['appearance', 'theme'] },
		{
			id: 'theme',
			label: 'Switch between light and dark',
			icon: 'settings',
			keywords: ['dark', 'light', 'theme', 'appearance']
		},
		{ id: 'help', label: 'Keyboard shortcuts', icon: 'help', keywords: ['help', 'keys'] }
	];

	/** A sermon's workspace is open, not the Library. */
	const onSermon = $derived(page.url.pathname.includes('/workspace'));
	const openId = $derived(onSermon ? page.url.searchParams.get('id') : null);

	/** The open sermon's commands: its steps, its folder and its files. */
	const sermonCommands: Command[] = $derived.by(() => {
		if (!openId) return [];
		const view = workspace.id === openId ? workspace.view : null;
		return [
			{ id: 'library', label: 'Go to the library', icon: 'library', hint: 'Ctrl 1' },
			...PAGES.filter((p) => lockedReason(view, p) === null).map((p): Command => ({
				id: `page:${p}`,
				label: `Go to ${PAGE_NAMES[p]}`,
				icon: 'right',
				hint: `Ctrl ${PAGES.indexOf(p) + 2}`,
				keywords: ['step']
			})),
			{
				id: 'folder',
				label: 'Open the recording’s folder',
				icon: 'folder',
				keywords: ['files', 'explorer']
			},
			{
				id: 'check',
				label: 'Check this recording’s files',
				icon: 'check',
				keywords: ['verify', 'repair', 'files']
			},
			{ id: 'details', label: 'Show the recording details', icon: 'info', keywords: ['edit'] },
			...(lockedReason(view, 'transcript') === null
				? [
						{
							id: 'names',
							label: 'Open Names and words',
							icon: 'book',
							keywords: ['vocabulary', 'dictionary', 'corrections', 'spelling', 'Bible names']
						} satisfies Command
					]
				: [])
		];
	});
	const paletteCommands = $derived([...sermonCommands, ...PALETTE]);

	function showFilter(filter: LibraryFilter) {
		sheets.sidebar = false;
		void library.setFilter(filter);
		if (onSermon) void goto(resolve('/(app)'));
	}

	function focusSearch() {
		document.getElementById('library-search')?.focus();
	}

	function toggleTheme() {
		const dark =
			appearance.current.theme === 'dark' ||
			(appearance.current.theme === 'auto' && matchMedia('(prefers-color-scheme: dark)').matches);
		void appearance.set('theme', dark ? 'light' : 'dark');
	}

	async function openFolder(which: 'output' | 'folder') {
		const answer =
			which === 'output'
				? await commands.outputOpenFolder()
				: openId
					? await commands.projectOpenFolder(openId)
					: null;
		if (!answer) return;
		if (answer.status === 'error') toast(describeError(answer.error));
		else if (!answer.data.opened && answer.data.message) toast(answer.data.message);
	}

	function run(id: string) {
		if (id.startsWith('page:') && openId)
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
			void goto(workspaceHref(openId, id.slice('page:'.length) as Page));
		else if (id === 'library') void goto(resolve('/(app)'));
		else if (id === 'output' || id === 'folder') void openFolder(id);
		else if (id === 'check') workspace.checkFiles();
		else if (id === 'details' && openId) void details.show(openId);
		else if (id === 'names' && openId) {
			vocabularyRequests.open();
			if (pageOf(page.url.pathname) !== 'transcript')
				// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
				void goto(workspaceHref(openId, 'transcript'));
		} else if (id.startsWith('filter:')) showFilter(id.slice('filter:'.length) as LibraryFilter);
		else if (id === 'search') void tick().then(focusSearch);
		else if (id === 'settings') sheets.settings = true;
		else if (id === 'help') sheets.help = true;
		else if (id === 'theme') toggleTheme();
		else if (id === 'import') startImport();
	}

	function startImport() {
		sheets.sidebar = false;
		void importer.start();
	}

	function onkeydown(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			// A palette that was just closed shuts its dialog in an effect that
			// runs after this event; wait for pending updates before deciding,
			// so a quick second Ctrl+K is not lost.
			void tick().then(() => {
				if (!document.querySelector('dialog[open]')) sheets.palette = true;
			});
			return;
		}
		if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key === '1') {
			if (document.querySelector('dialog[open]')) return;
			e.preventDefault();
			void goto(resolve('/(app)'));
			return;
		}
		if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'o') {
			e.preventDefault();
			if (phase === 'ready' && !document.querySelector('dialog[open]')) startImport();
			return;
		}
		if (e.key === 'Escape' && sheets.sidebar) {
			sheets.sidebar = false;
			return;
		}
		onRegionKey(e);
	}

	/** Where in the interface's own code an error came from: the first frame. */
	function where(error: unknown): string {
		const stack = error instanceof Error ? (error.stack ?? '') : '';
		const frame = stack.split('\n').find((l) => /:\d+:\d+/.test(l)) ?? '';
		const m = /([\w.-]+\.(?:js|ts|svelte)):(\d+)/.exec(frame);
		return m ? `${m[1]}:${m[2]}` : 'unknown';
	}

	function fail(error: unknown) {
		if (phase === 'failed') return;
		phase = 'failed';
		const kind = error instanceof Error ? error.name : typeof error;
		void commands.reportProblem({ kind, location: where(error) }).catch(() => {});
	}

	onMount(() => {
		const stops: (() => void)[] = [];
		const onerror = (e: ErrorEvent) => fail(e.error);
		const onrejection = (e: PromiseRejectionEvent) => fail(e.reason);
		addEventListener('error', onerror);
		addEventListener('unhandledrejection', onrejection);
		stops.push(() => {
			removeEventListener('error', onerror);
			removeEventListener('unhandledrejection', onrejection);
		});

		void (async () => {
			await connect();
			if (!connected()) {
				phase = 'offline';
				return;
			}
			stops.push(await events.appFailed.listen(() => (phase = 'failed')));
			await appearance.load();
			stops.push(await appearance.follow());
			phase = 'ready';
			await tick();
			await commands.appReady('firstPaint');
			stops.push(await library.follow());
			stops.push(await followImports());
			stops.push(await activity.follow());
			void workspace.loadLayout();
			void library.loadCounts();
			await library.reload();
			await tick();
			await commands.appReady('libraryShown');
			// Fetch the workspace pages' code while the Library sits idle, so the
			// first sermon opened is as quick as the ones after it (the editor is
			// the largest piece; PLAN section 8: opening under 200 ms).
			const warm = () =>
				void Promise.all([
					preloadCode('/(app)/workspace/transcript'),
					preloadCode('/(app)/workspace/boundaries')
				]).catch(() => {});
			if (typeof requestIdleCallback === 'function') requestIdleCallback(warm, { timeout: 2000 });
			else setTimeout(warm, 500);
		})().catch(fail);

		return () => stops.forEach((stop) => stop());
	});
</script>

<svelte:window {onkeydown} />

{#if phase === 'failed'}
	<Recovery onreload={() => location.reload()} />
{:else if phase === 'offline'}
	<main class="offline">
		<h1>Sermon Studio</h1>
		<Note tone="info">Open this page from the Sermon Studio app.</Note>
	</main>
{:else if phase === 'ready'}
	<div class="app">
		<TopBar
			onpalette={() => (sheets.palette = true)}
			onhelp={() => (sheets.help = true)}
			onsettings={() => (sheets.settings = true)}
			onmenu={() => (sheets.sidebar = !sheets.sidebar)}
			onshow={(id: string) => void openSermon(id)}
		/>
		<Sidebar
			filter={library.filter}
			counts={library.counts}
			open={sheets.sidebar}
			onfilter={showFilter}
			onimport={startImport}
			onsettings={() => (sheets.settings = true)}
			onhelp={() => (sheets.help = true)}
			onclose={() => (sheets.sidebar = false)}
		/>
		<main
			class="main"
			data-region
			tabindex="-1"
			aria-label={onSermon ? 'Sermon' : FILTER_TITLES[library.filter]}
		>
			{@render children()}
		</main>
	</div>

	<CommandPalette bind:open={sheets.palette} commands={paletteCommands} onrun={run} />
	<ImportSheet />
	<DropHint shown={importer.dragging} />
	<SettingsSheet bind:open={sheets.settings} />
	<DetailsSheet />
	<Sheet bind:open={sheets.help} title="Help and shortcuts">
		<Shortcuts />
		{#snippet footer()}
			<Button variant="primary" onclick={() => (sheets.help = false)}>Done</Button>
		{/snippet}
	</Sheet>
	<Toaster />
{/if}

<style>
	.app {
		height: 100%;
		display: grid;
		grid-template-columns: var(--shell-side-w) minmax(0, 1fr);
		grid-template-rows: var(--shell-top-h) minmax(0, 1fr);
		grid-template-areas:
			'top top'
			'side main';
	}
	.main {
		grid-area: main;
		min-width: 0;
		min-height: 0;
		display: flex;
		flex-direction: column;
	}
	.main:focus-visible {
		outline-offset: calc(-1 * var(--ring-width));
	}
	.offline {
		max-width: var(--shell-cmd-max);
		margin: var(--space-8) auto;
		padding-inline: var(--shell-gutter);
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	@media (max-width: 820px) {
		.app {
			grid-template-columns: minmax(0, 1fr);
			grid-template-areas:
				'top'
				'main';
		}
	}
</style>
