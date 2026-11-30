<!--
  Recording details: title, preacher, date, Bible passage, series, church and
  topics, and the details heard in the recording, each with the time and
  words it was said in and "Use this detail". Save keeps the changes; Cancel
  or Escape leaves the details as they were.
-->
<script lang="ts">
	import Button from '../components/Button.svelte';
	import Field from '../components/Field.svelte';
	import Note from '../components/Note.svelte';
	import Sheet from '../components/Sheet.svelte';
	import { toast } from '../components/toasts.svelte';
	import { details, FIELD_LABELS, FIELDS, MAX_CHARS, type DetailsFlow } from './details.svelte';

	interface Props {
		flow?: DetailsFlow;
	}

	let { flow = details }: Props = $props();

	const id = $props.id();

	async function save() {
		if (await flow.save()) toast('Details saved.');
	}
</script>

<Sheet
	bind:open={flow.open}
	title="Recording details"
	description="These details appear in your library and in every file you publish."
>
	{#if flow.loading}
		<p class="hint" role="status">Reading the details…</p>
	{:else}
		<div class="fields">
			{#each FIELDS as field (field)}
				{#if field === 'serviceDate'}
					<Field
						label={FIELD_LABELS[field]}
						type="date"
						required
						aria-required="true"
						bind:value={flow.draft[field]}
						error={flow.dateError ?? undefined}
					/>
				{:else}
					<Field
						label={FIELD_LABELS[field]}
						maxlength={MAX_CHARS}
						hint={field === 'topics' ? 'Separate topics with commas.' : undefined}
						bind:value={flow.draft[field]}
					/>
				{/if}
			{/each}
		</div>

		<section class="heard" aria-labelledby="{id}-heard">
			<h3 id="{id}-heard">Details heard in the recording</h3>
			{#if flow.heard.length === 0}
				<p class="hint">No details were heard in the recording. Type them in.</p>
			{:else}
				<p class="hint">
					Sermon Studio may have heard some details in the recording. They are only used if you
					choose one and save.
				</p>
				<ul>
					{#each flow.heard as item (item.id)}
						<li>
							<p id="{id}-h{item.id}">
								<strong>{FIELD_LABELS[item.field]}: {item.value}</strong>
							</p>
							<p class="said" id="{id}-s{item.id}">
								Said at <span class="num" aria-hidden="true">{item.time}</span><span
									class="sr-only"
								>
									{item.spokenTime}
								</span>: “{item.said}”
							</p>
							{#if flow.inUse(item)}
								<p class="using"><span aria-hidden="true">✓</span> Used. It is saved with Save.</p>
							{:else}
								<Button
									size="sm"
									aria-describedby="{id}-h{item.id} {id}-s{item.id}"
									onclick={() => flow.use(item)}
								>
									Use this detail
								</Button>
							{/if}
						</li>
					{/each}
				</ul>
				<p class="sr-only" role="status">{flow.choice}</p>
			{/if}
		</section>
	{/if}
	{#if flow.problem}
		<Note tone="problem" live="assertive">{flow.problem}</Note>
	{/if}
	{#snippet footer()}
		<Button onclick={() => flow.close()}>Cancel</Button>
		<Button variant="primary" disabled={flow.saving || flow.loading} onclick={() => void save()}>
			Save
		</Button>
	{/snippet}
</Sheet>

<style>
	.fields {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(13rem, 1fr));
		gap: var(--space-3);
	}
	.heard {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	h3 {
		margin: 0;
		font-size: var(--fs-lg);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	li {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-1);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--r-m);
		background: var(--surface-2);
	}
	p {
		margin: 0;
	}
	.hint,
	.said {
		color: var(--muted);
		font-size: var(--fs-sm);
	}
	.said {
		overflow-wrap: anywhere;
	}
	.using {
		color: var(--ok);
		font-size: var(--fs-sm);
		font-weight: 600;
	}
</style>
