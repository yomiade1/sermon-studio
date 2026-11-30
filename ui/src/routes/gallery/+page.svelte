<!--
  Component gallery: every component in the kit, in each state it can show,
  for visual review in light, dark, higher contrast and Windows contrast themes.
  Query string for tests and links: ?theme=light|dark&contrast=more&motion=less
-->
<script lang="ts">
	import '#lib/tokens/tokens.css';
	import '#lib/tokens/base.css';
	import {
		Button,
		Card,
		CommandPalette,
		Field,
		IconButton,
		List,
		ListRow,
		Menu,
		Note,
		Pill,
		ProgressBar,
		SegmentedControl,
		Select,
		Sheet,
		Switch,
		Tabs,
		Toaster,
		Tooltip,
		toast,
		type Command,
		type MenuItem,
		type TabItem
	} from '#lib/components/index.js';
	import { clock, Waveform, type Bounds, type BoundsChange } from '#lib/waveform/index.js';
	import { SECTIONS, SERVICE_MS, syntheticLoader } from '#lib/waveform/synthetic.js';
	import { fakePassages, PassagesFlow, PassagesPanel } from '#lib/passages/index.js';
	import { fakeSpeakers, SpeakersFlow, SpeakersPanel } from '#lib/speakers/index.js';
	import { clock as playerClock } from '#lib/player/index.js';

	const params = new URLSearchParams(typeof location === 'undefined' ? '' : location.search);
	const initialTheme = params.get('theme');

	let theme = $state(initialTheme === 'light' || initialTheme === 'dark' ? initialTheme : 'auto');
	let contrast = $state(params.get('contrast') === 'more');
	let motion = $state(params.get('motion') === 'less');

	$effect(() => {
		const root = document.documentElement;
		if (theme === 'auto') delete root.dataset.theme;
		else root.dataset.theme = theme;
		if (contrast) root.dataset.contrast = 'more';
		else delete root.dataset.contrast;
		if (motion) root.dataset.motion = 'less';
		else delete root.dataset.motion;
	});

	// Sample state for the demos.
	let title = $state('Grace in the storm');
	let start = $state('38:4');
	let speed = $state('1');
	let autoplay = $state(true);
	let view = $state('edit');
	let step = $state('transcript');
	let sheetOpen = $state(false);
	let paletteOpen = $state(false);
	let lastChoice = $state('Nothing chosen yet.');
	let waveStart = $state(26 * 60_000 + 40_000);
	let waveEnd = $state(74 * 60_000 + 5_000);
	let wavePosition = $state(30 * 60_000);
	let waveNote = $state('Nothing moved yet.');
	const wavePeaks = syntheticLoader(Number(params.get('peakDelay') ?? 0));
	// Passages to check over an in-memory sermon (`passages/fake.ts`).
	const passagesFlow = new PassagesFlow(fakePassages().commands);
	let passagesNote = $state('Nothing played yet.');
	// Speakers over an in-memory service (`speakers/fake.ts`); `guessMs` slows a guess.
	const speakersFlow = new SpeakersFlow(
		fakeSpeakers({ guessMs: Number(params.get('guessMs') ?? 0) }).commands
	);
	let speakersNote = $state('Nothing played yet.');

	const tabs: TabItem[] = [
		{ id: 'boundaries', label: 'Boundaries', step: 1, done: true },
		{ id: 'transcript', label: 'Transcript', step: 2 },
		{ id: 'publish', label: 'Publish', step: 3, disabled: true }
	];

	const rowMenu: MenuItem[] = [
		{ id: 'open', label: 'Open' },
		{ id: 'check', label: 'Check this recording’s files' },
		{ id: 'backup', label: 'Save a backup…' },
		{ id: 'versions', label: 'Earlier versions', disabled: true },
		{ id: 'remove', label: 'Remove from the library', danger: true, separator: true }
	];

	const commands: Command[] = [
		{ id: 'import', label: 'Import a service', icon: 'import', hint: 'Ctrl O' },
		{ id: 'settings', label: 'Open settings', icon: 'settings', keywords: ['appearance', 'theme'] },
		{ id: 'help', label: 'Keyboard shortcuts', icon: 'help', hint: 'F1' },
		{ id: 'report', label: 'Save a report for support', icon: 'file' },
		{ id: 'folder', label: 'Open the output folder', icon: 'folder' }
	];

	function onkeydown(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			paletteOpen = true;
		}
	}
</script>

<svelte:head>
	<title>Component gallery · Sermon Studio</title>
</svelte:head>

<svelte:window {onkeydown} />

<header class="top">
	<h1>Component gallery</h1>
	<div class="controls">
		<SegmentedControl
			label="Theme"
			bind:value={theme}
			options={[
				{ value: 'auto', label: 'Follow Windows' },
				{ value: 'light', label: 'Light' },
				{ value: 'dark', label: 'Dark' }
			]}
		/>
		<Switch label="Higher contrast" bind:checked={contrast} />
		<Switch label="Reduce motion" bind:checked={motion} />
	</div>
</header>

<main>
	<p class="lead">
		Every part of the Studio kit in each state it can show. Blue is the one action to press. Amber
		only means “you are here”. Use Tab, the arrow keys and Escape to try each one.
	</p>

	<section aria-labelledby="g-buttons">
		<h2 id="g-buttons">Buttons</h2>
		<div class="row">
			<Button variant="primary" onclick={() => toast('The files are made and checked.')}>
				Create the files
			</Button>
			<Button>Details</Button>
			<Button variant="quiet">Not now</Button>
			<Button variant="danger" icon="x">Remove</Button>
		</div>
		<div class="row">
			<Button variant="primary" size="sm" icon="import">Import a service</Button>
			<Button size="sm">Small</Button>
			<Button variant="quiet" size="sm">Quiet small</Button>
			<Button variant="primary" disabled>Not ready</Button>
			<Button disabled>Disabled</Button>
		</div>
	</section>

	<section aria-labelledby="g-icon">
		<h2 id="g-icon">Icon buttons and tooltip</h2>
		<div class="row">
			<IconButton label="Activity" icon="activity" />
			<IconButton label="Help and keyboard shortcuts" icon="help" />
			<IconButton label="Settings" icon="settings" variant="secondary" />
			<IconButton label="Play" icon="play" size="sm" variant="secondary" />
			<IconButton label="Close" icon="x" size="sm" />
			<IconButton label="Undo" icon="undo" disabled />
			<Tooltip text="Opens beside the transcript, not in a new window.">
				{#snippet children(describedby)}
					<Button size="sm" aria-describedby={describedby}>Speakers</Button>
				{/snippet}
			</Tooltip>
		</div>
	</section>

	<section aria-labelledby="g-fields">
		<h2 id="g-fields">Fields and select</h2>
		<div class="grid">
			<Field label="Title" bind:value={title} />
			<Field
				label="Search sermons"
				hideLabel
				icon="search"
				type="search"
				placeholder="Search sermons"
			/>
			<Field
				label="Start time"
				bind:value={start}
				hint="Such as 38:40 or 1:14:05."
				error="Type a time such as 38:40 or 1:14:05."
			/>
			<Field label="Preacher" size="sm" placeholder="Name" />
			<Field label="Reference" value="SS-4E81-B07A" disabled />
			<Select
				label="Playback speed"
				bind:value={speed}
				options={[
					{ value: '0.75', label: '0.75×' },
					{ value: '1', label: 'Normal' },
					{ value: '1.25', label: '1.25×' }
				]}
			/>
			<Select
				label="Text size"
				hint="Bigger text for the whole app."
				options={[
					{ value: '1', label: '100%' },
					{ value: '1.15', label: '115%' },
					{ value: '1.3', label: '130%' }
				]}
			/>
			<Select
				label="Series"
				error="Pick a series or choose None."
				options={[{ value: '', label: 'Choose…' }]}
			/>
		</div>
	</section>

	<section aria-labelledby="g-switch">
		<h2 id="g-switch">Switches and segmented control</h2>
		<div class="stack narrow">
			<Switch label="Play when a sermon opens" bind:checked={autoplay} />
			<Switch
				label="Watch a folder"
				description="New recordings in the folder are imported for you."
			/>
			<Switch
				label="Send to WordPress"
				description="Set up WordPress in Settings first."
				disabled
			/>
			<Switch label="Keep backups" checked disabled />
		</div>
		<div class="row">
			<SegmentedControl
				label="Transcript view"
				bind:value={view}
				options={[
					{ value: 'edit', label: 'Edit' },
					{ value: 'read', label: 'Read' },
					{ value: 'compare', label: 'Compare', icon: 'list' }
				]}
			/>
		</div>
	</section>

	<section aria-labelledby="g-tabs">
		<h2 id="g-tabs">Tabs with step ticks</h2>
		<Tabs
			label="Steps"
			{tabs}
			bind:selected={step}
			onlocked={() => toast('Finish the step before this one first.')}
		>
			{#snippet panel(id)}
				<p class="hint">The {id} page goes here. Publish is locked until the transcript is done.</p>
			{/snippet}
		</Tabs>
	</section>

	<section aria-labelledby="g-status">
		<h2 id="g-status">Pills and progress</h2>
		<div class="row">
			<Pill tone="todo">Needs you</Pill>
			<Pill tone="done">Published</Pill>
			<Pill tone="problem">Could not read the file</Pill>
			<Pill>Working</Pill>
		</div>
		<div class="grid">
			<ProgressBar label="Finding the sermon" value={40} minutesLeft={12} />
			<ProgressBar label="Writing the transcript" value={92} minutesLeft={0.5} />
			<ProgressBar label="Done" value={100} />
			<ProgressBar label="Getting ready" />
		</div>
	</section>

	<section aria-labelledby="g-notes">
		<h2 id="g-notes">Notes</h2>
		<div class="stack">
			<Note title="Recognition stays on this computer.">Nothing is sent online.</Note>
			<Note tone="caution" title="Two parts overlap.">
				Check where the prayer ends.
				{#snippet actions()}<Button size="sm">Show me</Button>{/snippet}
			</Note>
			<Note tone="done" title="The files are made and checked." />
			<Note tone="problem" title="The recording could not be read.">Try importing it again.</Note>
		</div>
	</section>

	<section aria-labelledby="g-cards">
		<h2 id="g-cards">Cards and list rows</h2>
		<div class="grid">
			<Card title="Sermon length" level={3}>
				{#snippet actions()}<Button size="sm">Change</Button>{/snippet}
				<p class="hint">38 minutes, from 38:40 to 1:16:52.</p>
			</Card>
			<Card>
				<p class="hint">A card without a heading, for grouping only.</p>
			</Card>
		</div>
		<h3 class="month" id="g-month">November</h3>
		<List label="November">
			<ListRow
				title="Grace in the storm"
				meta="23 November · Sam Lee · Mark 4:35–41"
				onopen={() => toast('Opens the sermon.')}
			>
				{#snippet leading()}<span class="plate">23<br />Nov</span>{/snippet}
				{#snippet status()}<Pill tone="todo">Needs you</Pill>{/snippet}
				{#snippet actions()}
					<Menu
						label="More actions for Grace in the storm"
						items={rowMenu}
						size="sm"
						onselect={(id) => (lastChoice = `Chose ${id}.`)}
					/>
				{/snippet}
			</ListRow>
			<ListRow title="Rooted and built up" meta="16 November · Ana Ruiz · Colossians 2:6–7" current>
				{#snippet leading()}<span class="plate">16<br />Nov</span>{/snippet}
				{#snippet status()}<ProgressBar
						label="Writing the transcript"
						value={64}
						minutesLeft={9}
					/>{/snippet}
			</ListRow>
			<ListRow title="A quiet harvest" meta="9 November · Sam Lee">
				{#snippet leading()}<span class="plate">9<br />Nov</span>{/snippet}
				{#snippet status()}<Pill tone="done">Published</Pill>{/snippet}
			</ListRow>
		</List>
		<p class="hint" aria-live="polite">{lastChoice}</p>
	</section>

	<section aria-labelledby="g-wave">
		<h2 id="g-wave">Waveform</h2>
		<Waveform
			durationMs={SERVICE_MS}
			loadPeaks={wavePeaks}
			bind:startMs={waveStart}
			bind:endMs={waveEnd}
			positionMs={wavePosition}
			sections={SECTIONS}
			onseek={(ms: number) => (wavePosition = ms)}
			onboundschange={(b: Bounds, how: BoundsChange) =>
				(waveNote = `Moved by ${how}: ${clock(b.startMs, true)} to ${clock(b.endMs, true)}.`)}
		/>
		<p class="wave-note" aria-live="polite">{waveNote}</p>
	</section>

	<section aria-labelledby="g-passages">
		<h2 id="g-passages">Passages to check, beside the transcript</h2>
		<div class="narrow passages-demo">
			<PassagesPanel
				project="gallery"
				cut="cut_1"
				flow={passagesFlow}
				listen={(startMs: number, endMs: number) =>
					(passagesNote = `Played ${playerClock(startMs / 1000)} to ${playerClock(endMs / 1000)}.`)}
				onshow={(line: number) => (passagesNote = `Showed line ${line + 1}.`)}
			/>
		</div>
		<p class="hint passages-note" aria-live="polite">{passagesNote}</p>
	</section>

	<section aria-labelledby="g-speakers">
		<h2 id="g-speakers">Speakers, beside the transcript</h2>
		<div class="speakers-demo">
			<SpeakersPanel
				project="gallery"
				cut="cut_1"
				flow={speakersFlow}
				position={() => 61_000}
				listen={(startMs: number, endMs: number) =>
					(speakersNote = `Played ${playerClock(startMs / 1000)} to ${playerClock(endMs / 1000)}.`)}
			/>
		</div>
		<p class="hint speakers-note" aria-live="polite">{speakersNote}</p>
	</section>

	<section aria-labelledby="g-overlays">
		<h2 id="g-overlays">Sheet, menu, toast and command palette</h2>
		<div class="row">
			<Button onclick={() => (sheetOpen = true)}>Open a sheet</Button>
			<Menu
				label="Tools"
				icon="list"
				align="start"
				items={rowMenu}
				onselect={(id) => (lastChoice = `Chose ${id}.`)}
			/>
			<Button
				onclick={() =>
					toast('Removed “Grace in the storm”. The recording was not deleted.', {
						action: { label: 'Undo', run: () => toast('Put back.') }
					})}
			>
				Show a toast with Undo
			</Button>
			<Button onclick={() => (paletteOpen = true)}>Open the command palette (Ctrl K)</Button>
		</div>
	</section>
</main>

<Sheet bind:open={sheetOpen} title="Sermon details" description="These show on the published page.">
	<Field label="Title" bind:value={title} />
	<Field label="Preacher" />
	<Select
		label="Series"
		options={[
			{ value: '', label: 'None' },
			{ value: 'mark', label: 'Mark' }
		]}
	/>
	{#snippet footer()}
		<Button variant="quiet" onclick={() => (sheetOpen = false)}>Cancel</Button>
		<Button
			variant="primary"
			onclick={() => {
				sheetOpen = false;
				toast('Details saved.');
			}}
		>
			Save details
		</Button>
	{/snippet}
</Sheet>

<CommandPalette bind:open={paletteOpen} {commands} onrun={(id) => toast(`Ran “${id}”.`)} />

<Toaster />

<style>
	.top {
		display: flex;
		align-items: center;
		gap: var(--space-4);
		flex-wrap: wrap;
		padding: var(--space-3) var(--space-4);
		background: var(--surface);
		border-bottom: 1px solid var(--border);
	}
	h1 {
		margin: 0 auto 0 0;
		font-size: var(--fs-xl);
		font-weight: 600;
	}
	.controls {
		display: flex;
		align-items: center;
		gap: var(--space-5);
		flex-wrap: wrap;
	}
	main {
		max-width: 58rem;
		margin: 0 auto;
		padding: var(--space-6) var(--space-4) 8rem;
		display: flex;
		flex-direction: column;
		gap: var(--space-8);
	}
	.lead {
		margin: 0;
		color: var(--muted);
	}
	section {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	h2 {
		margin: 0;
		font-size: var(--fs-lg);
		font-weight: 600;
	}
	.row {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, 15rem), 1fr));
		gap: var(--space-4);
		align-items: start;
	}
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.narrow {
		max-width: 28rem;
	}
	/* As wide as the transcript's side column. */
	.speakers-demo {
		max-width: 22rem;
	}
	.hint {
		margin: 0;
		color: var(--muted);
		font-size: var(--fs-md);
	}
	.month {
		margin: var(--space-2) 0 0;
		font: 600 var(--fs-sm) var(--font-ui);
		letter-spacing: 0.05em;
		text-transform: uppercase;
		color: var(--subtle);
	}
	.plate {
		display: grid;
		place-items: center;
		width: 3rem;
		height: 3rem;
		border-radius: var(--r-m);
		background: var(--sunken);
		color: var(--muted);
		font: 600 var(--fs-xs) / 1.05 var(--font-read);
		text-align: center;
	}
</style>
