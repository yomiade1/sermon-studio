<!--
  The sermon workspace: `/workspace?id=…` and its pages,
  `/workspace/boundaries`, `/workspace/transcript` and `/workspace/publish`
  (with `&at=12:34` when opened from a line a search found).

  - Toolbar: Back, where you are (Library › Boundaries), the sermon's title
    and details, the one save state, Details, Steps and files, and More
    actions (Open the recording's folder, Check this recording's files,
    Save a report for support, Remove from the library).
  - Steps: Boundaries, Transcript and Publish as tabs with ticks; a locked
    one says why. Ctrl+2, Ctrl+3 and Ctrl+4 go to them, as in 1.1.1.
  - The page: the open step's own page (`children`: P3-04 Boundaries, P3-05
    Transcript, Phase 4 Publish mount there), or, while the recording is
    processed, could not be processed or has not been, the workspace's own
    page (processing with Transcript so far, failure, Carry on, Start).
    Once every section is approved and while its words are written, the
    Transcript step shows them so far (`Writing`) in place of its page.
  - The side panel, behind a splitter: 1.1.1's five steps, and Check this
    recording's files. Its width and which parts are open are kept.
  - The player's transport bar (P3-01) mounts at the bottom.

  Opening goes to the sermon's next step: the address it was opened with
  is replaced when that step is not the one to show.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { activity } from '#lib/activity/activity.svelte.js';
	import Button from '#lib/components/Button.svelte';
	import IconButton from '#lib/components/IconButton.svelte';
	import Menu from '#lib/components/Menu.svelte';
	import Note from '#lib/components/Note.svelte';
	import Pill from '#lib/components/Pill.svelte';
	import Tabs from '#lib/components/Tabs.svelte';
	import { toast } from '#lib/components/toasts.svelte.js';
	import type { MenuItem, TabItem } from '#lib/components/types.js';
	import { details } from '#lib/details/details.svelte.js';
	import { commands, events } from '#lib/shell/bridge.js';
	import { describeError } from '#lib/shell/library.svelte.js';
	import { player, TransportBar } from '#lib/player/index.js';
	import { library } from '#lib/shell/state.svelte.js';
	import FilesPanel from '#lib/workspace/FilesPanel.svelte';
	import SaveIndicator from '#lib/workspace/SaveIndicator.svelte';
	import Splitter from '#lib/workspace/Splitter.svelte';
	import StateView from '#lib/workspace/StateView.svelte';
	import StepList from '#lib/workspace/StepList.svelte';
	import {
		PAGES,
		PAGE_NAMES,
		SIDE_MAX,
		SIDE_MIN,
		lockedReason,
		needsStateView,
		pageDone,
		pageFor,
		pageOf,
		focusHeading,
		workspace,
		workspaceHref,
		writingHere,
		type Page
	} from '#lib/workspace/workspace.svelte.js';
	import Writing from '#lib/workspace/Writing.svelte';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();

	const id = $derived(page.url.searchParams.get('id') ?? '');

	// The service's audio in the shared player while this sermon is open.
	$effect(() => {
		if (id) player.load({ project: id, kind: 'service' });
		return () => player.clear();
	});
	const at = $derived(page.url.searchParams.get('at'));
	const current = $derived(pageOf(page.url.pathname));
	const view = $derived(workspace.id === id ? workspace.view : null);
	const job = $derived(activity.job(id));
	const stateView = $derived(needsStateView(view, job !== undefined));
	// The Transcript step while its words are written: the transcript so far.
	const writing = $derived(writingHere(view, current));
	const save = $derived(workspace.saveState(job !== undefined));
	const layout = $derived(workspace.layout);
	const where = $derived(current ? PAGE_NAMES[current] : view ? view.sermon.status : 'Sermon');

	let heading: HTMLHeadingElement | undefined = $state();
	let lockedNote = $state('');
	let liveWidth: number | null = $state(null);
	let focusedFor = '';

	const tabs: TabItem[] = $derived(
		PAGES.map((p, i) => ({
			id: p,
			label: PAGE_NAMES[p],
			step: i + 1,
			done: pageDone(view, p),
			disabled: lockedReason(view, p) !== null
		}))
	);

	const moreItems: MenuItem[] = [
		{ id: 'folder', label: 'Open the recording’s folder', icon: 'folder' },
		{ id: 'check', label: 'Check this recording’s files', icon: 'check' },
		{ id: 'report', label: 'Save a report for support', icon: 'file' },
		{ id: 'remove', label: 'Remove from the library', icon: 'x', danger: true, separator: true }
	];

	/** Reads the sermon when the address names another one, and focuses its title. */
	$effect(() => {
		const want = id;
		if (!want || want === focusedFor) return;
		focusedFor = want;
		lockedNote = '';
		const cached = workspace.id === want && workspace.view !== null;
		void (cached ? Promise.resolve() : workspace.load(want)).then(async () => {
			await tick();
			heading?.focus();
		});
	});

	/**
	 * When the words are ready, the Transcript page takes the place of the
	 * transcript so far: focus, left on nothing, goes to its heading.
	 */
	let wasWriting = false;
	$effect(() => {
		const now = writing;
		if (wasWriting && !now && current === 'transcript') {
			const lost = document.activeElement === null || document.activeElement === document.body;
			if (lost) void focusHeading('transcript-heading');
		}
		wasWriting = now;
	});

	/** Goes to the page to show when the address shows another. */
	$effect(() => {
		if (!view || (stateView && !writing)) return;
		const wanted = current && lockedReason(view, current) === null ? current : pageFor(view, at);
		if (wanted && wanted !== current) {
			// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
			void goto(workspaceHref(id, wanted, at), { replace: true, reset: false });
		}
	});

	function show(p: Page) {
		const reason = lockedReason(view, p);
		if (reason) {
			lockedNote = `${PAGE_NAMES[p]} is locked. ${reason}`;
			return;
		}
		lockedNote = '';
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved in workspaceHref
		void goto(workspaceHref(id, p), { reset: false });
	}

	function back() {
		void goto(resolve('/(app)'));
	}

	async function more(action: string) {
		if (action === 'folder') {
			const answer = await commands.projectOpenFolder(id);
			if (answer.status === 'error') toast(describeError(answer.error));
			else if (!answer.data.opened && answer.data.message) toast(answer.data.message);
		} else if (action === 'check') {
			workspace.checkFiles();
		} else if (action === 'report') {
			const answer = await commands.projectSaveReport(id);
			if (answer.status === 'error') toast(describeError(answer.error));
			else if (answer.data)
				toast(
					`Saved the report as ${answer.data.fileName}. It has no titles, names or transcript words in it.`
				);
		} else if (action === 'remove') {
			await library.remove([id]);
			back();
		}
	}

	function onkeydown(e: KeyboardEvent) {
		if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
		const n = ['2', '3', '4'].indexOf(e.key);
		if (n < 0 || document.querySelector('dialog[open]')) return;
		e.preventDefault();
		show(PAGES[n]);
	}

	function setOpen(key: 'stepsOpen' | 'filesOpen', open: boolean) {
		if (workspace.layout[key] !== open) workspace.setLayout({ [key]: open });
	}

	onMount(() => {
		void workspace.loadLayout();
		let stop: (() => void) | undefined;
		void events.libraryChanged
			.listen(() => {
				if (id) void workspace.load(id);
			})
			.then((s) => (stop = s));
		const flush = () => workspace.flushLayout();
		addEventListener('pagehide', flush);
		return () => {
			stop?.();
			removeEventListener('pagehide', flush);
			flush();
		};
	});
</script>

<svelte:head>
	<title>{view ? `${where} · ${view.sermon.title} · Sermon Studio` : 'Sermon Studio'}</title>
</svelte:head>

<svelte:window {onkeydown} />

<div class="workspace">
	<header class="head">
		<div class="title-row">
			<IconButton label="Back to the library" icon="left" onclick={back} />
			<div class="grow">
				<nav class="crumb" aria-label="You are here">
					<a href={resolve('/(app)')}>Library</a>
					<span aria-hidden="true">›</span>
					<span aria-current="page">{where}</span>
				</nav>
				<h1 bind:this={heading} tabindex="-1">{view?.sermon.title ?? 'Sermon'}</h1>
				{#if view?.sermon.details}
					<p class="meta num">{view.sermon.details}</p>
				{/if}
			</div>
			{#if view && !job && stateView}
				<Pill tone={view.sermon.tone}>{view.sermon.status}</Pill>
			{/if}
			<SaveIndicator state={save} />
			<Button size="sm" disabled={!view} onclick={() => void details.show(id)}>Details</Button>
			<Button
				size="sm"
				variant="quiet"
				icon="list"
				aria-expanded={layout.sideOpen}
				aria-controls="workspace-side"
				onclick={() => workspace.setLayout({ sideOpen: !layout.sideOpen })}
			>
				Steps and files
			</Button>
			<Menu
				label="More actions for this sermon"
				items={moreItems}
				onselect={(a: string) => void more(a)}
			/>
		</div>
		<p class="locked" role="status">{lockedNote}</p>
	</header>

	<div class="body">
		<div class="page">
			{#if workspace.problem && !view}
				<div class="pad"><Note tone="problem">{workspace.problem}</Note></div>
			{:else if !view}
				<p class="pad hint" role="status">Opening the sermon…</p>
			{:else if stateView && !writing}
				<StateView {id} {view} {job} queue={activity} />
			{:else}
				<div class="steps">
					<Tabs
						label="Steps"
						{tabs}
						selected={current ?? undefined}
						onchange={(p: string) => show(p as Page)}
						onlocked={(p: string) => show(p as Page)}
					>
						{#snippet panel()}
							{#if writing}
								<Writing {id} {job} queue={activity} />
							{:else}
								{@render children()}
							{/if}
						{/snippet}
					</Tabs>
				</div>
			{/if}
		</div>
		{#if layout.sideOpen}
			<Splitter
				value={layout.sideWidth}
				min={SIDE_MIN}
				max={SIDE_MAX}
				controls="workspace-side"
				label="Resize the steps and files panel"
				oninput={(w: number | null) => (liveWidth = w)}
				onchange={(w: number) => workspace.setLayout({ sideWidth: w })}
			/>
		{/if}
		<aside
			id="workspace-side"
			class="side"
			aria-label="Steps and files"
			hidden={!layout.sideOpen}
			style:width={`${liveWidth ?? layout.sideWidth}px`}
		>
			<details open={layout.stepsOpen} ontoggle={(e) => setOpen('stepsOpen', e.currentTarget.open)}>
				<summary>Steps</summary>
				{#if view}
					<StepList steps={view.steps} {current} onopen={show} />
				{/if}
			</details>
			<details open={layout.filesOpen} ontoggle={(e) => setOpen('filesOpen', e.currentTarget.open)}>
				<summary>This recording’s files</summary>
				{#key id}
					<FilesPanel {id} requests={workspace.checkRequests} />
				{/key}
			</details>
		</aside>
	</div>

	<!-- The shared player (P3-01), below the page and the panel. -->
	<TransportBar />
</div>

<style>
	.workspace {
		flex: 1;
		min-height: 0;
		display: flex;
		flex-direction: column;
	}
	.head {
		padding: var(--space-3) var(--shell-gutter) 0;
		background: var(--surface);
		border-bottom: 1px solid var(--border);
	}
	.title-row {
		display: flex;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		flex-wrap: wrap;
	}
	.grow {
		flex: 1;
		min-width: 12rem;
	}
	.crumb {
		display: flex;
		gap: var(--space-2);
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.crumb a {
		color: var(--accent-ink);
	}
	h1 {
		margin: 0;
		font: 600 var(--fs-xl) var(--font-display);
		overflow-wrap: anywhere;
	}
	h1:focus-visible {
		outline-offset: var(--ring-offset);
	}
	.meta {
		margin: var(--space-1) 0 0;
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.locked {
		margin: 0;
		min-height: var(--space-3);
		padding-bottom: var(--space-1);
		font-size: var(--fs-sm);
		color: var(--muted);
	}
	.body {
		flex: 1;
		min-height: 0;
		display: flex;
	}
	.page {
		flex: 1;
		min-width: 0;
		overflow: auto;
	}
	.steps {
		padding: var(--space-2) var(--shell-gutter) var(--space-8);
	}
	.pad {
		padding: var(--space-6) var(--shell-gutter);
	}
	.hint {
		margin: 0;
		color: var(--muted);
	}
	.side {
		flex: none;
		min-width: 0;
		overflow: auto;
		padding: var(--space-4);
		background: var(--surface-2);
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.side[hidden] {
		display: none;
	}
	summary {
		padding-block: var(--space-2);
		font-weight: 600;
		cursor: pointer;
	}
	details[open] > summary {
		margin-bottom: var(--space-3);
	}
	@media (max-width: 820px) {
		.body {
			flex-direction: column;
			overflow: auto;
		}
		.page {
			overflow: visible;
		}
		.side {
			width: auto !important;
			border-top: 1px solid var(--border);
		}
		.body :global([role='separator']) {
			display: none;
		}
	}
</style>
