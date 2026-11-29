<!--
  Editor spike, CodeMirror 6: the whole 1,500-cue transcript in one editor.
  Query string: ?theme=light|dark&contrast=more
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { EditorState } from '@codemirror/state';
	import { EditorView } from '@codemirror/view';
	import SpikeFrame from '../SpikeFrame.svelte';
	import { transcript } from '../cm-transcript.js';
	import { formatTime, makeTranscript } from '../transcript.js';
	import { afterPaint, applyLook, newSaveLog, recordSave, recorder } from '../probe.js';

	const helpId = 'cm-help';
	const help =
		'One line for each caption. Alt+Enter plays from the line. Alt+T says the line and its time. ' +
		'F8 and Shift+F8 go to the next or previous unsure word. Ctrl+Space plays or pauses.';

	let host: HTMLDivElement;
	let playing = $state(false);
	let follow = $state(true);
	let status = $state('');

	onMount(() => {
		applyLook();
		const t0 = performance.now();
		const cues = makeTranscript(1500);
		const saves = newSaveLog();
		const rec = recorder();
		let clock = 0;
		let timer: ReturnType<typeof setInterval> | undefined;

		function play(t: number) {
			clock = t;
			playing = true;
			clearInterval(timer);
			timer = setInterval(() => {
				clock += 0.1;
				if (tx.setTime(view, clock, follow)) rec.moved();
			}, 100);
		}
		function pause() {
			playing = false;
			clearInterval(timer);
		}

		const tx = transcript({
			cues,
			onCueChanges: (changes) =>
				recordSave(
					saves,
					changes.map((c) => c.cue)
				),
			onPlayFrom: (t) => play(t),
			onTogglePlay: () => (playing ? pause() : play(clock))
		});

		function showStatus(state: EditorState) {
			const n = state.doc.lineAt(state.selection.main.head).number;
			status = `Line ${n.toLocaleString()} of ${cues.length.toLocaleString()} · ${formatTime(cues[n - 1]?.start ?? 0)}`;
		}

		const view = new EditorView({
			parent: host,
			state: EditorState.create({
				doc: tx.doc,
				extensions: [
					tx.extension,
					EditorView.contentAttributes.of({ 'aria-describedby': helpId }),
					EditorView.updateListener.of((u) => {
						if (u.selectionSet) showStatus(u.state);
					})
				]
			})
		});
		const buildMs = performance.now() - t0;
		showStatus(view.state);
		toggle = () => (playing ? pause() : play(clock));

		void afterPaint().then(() => {
			window.spike = {
				kind: 'codemirror',
				ready: true,
				cues: cues.length,
				loadMs: performance.now(),
				buildMs,
				saves,
				start: () => rec.start(),
				stop: () => rec.stop(),
				play: (t, f) => {
					follow = f;
					play(t);
				},
				pause,
				async focusCue(i) {
					const line = view.state.doc.line(i + 1);
					view.dispatch({
						selection: { anchor: line.to },
						effects: EditorView.scrollIntoView(line.to, { y: 'center' })
					});
					view.focus();
					await afterPaint();
				},
				textOf: (i) => view.state.doc.line(i + 1).text,
				nowCue: () => {
					const el = view.contentDOM.querySelector('.cm-now');
					if (!el) return -1;
					return view.state.doc.lineAt(view.posAtDOM(el)).number - 1;
				},
				scroller: () => view.scrollDOM
			};
		});

		return () => {
			clearInterval(timer);
			view.destroy();
			delete window.spike;
		};
	});

	let toggle = $state<() => void>(() => {});
</script>

<SpikeFrame
	title="Editor spike: CodeMirror 6"
	other={{ route: '/spike-editor/fallback', label: 'Open the list of line editors' }}
	{playing}
	bind:follow
	{status}
	{helpId}
	{help}
	ontoggle={() => toggle()}
>
	<div class="host" bind:this={host}></div>
</SpikeFrame>

<style>
	.host {
		height: 100%;
	}
	@media (forced-colors: active) {
		.host :global(.cm-now) {
			color: MarkText;
		}
	}
</style>
