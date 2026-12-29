<script lang="ts">
  import { offText } from '../../lib/cycle'
  import {
    blockers,
    needsLengthAccepted,
    proposalOff,
    spaceText,
    type ExportForm,
  } from '../../lib/export'
  import { clock, moment } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { ExportProposal } from '../../lib/types'
  import PosterFrame from './PosterFrame.svelte'

  let {
    clipId,
    proposal,
    form = $bindable(),
    library,
    plex,
    submit,
  }: {
    clipId: number
    proposal: ExportProposal
    form: ExportForm
    library: boolean
    plex: boolean
    submit: () => void
  } = $props()

  const reasons = $derived(blockers(proposal, form, library))
  const off = $derived(proposalOff(proposal))
  const isNameUnchanged = $derived(form.name.trim() === proposal.name)

  function onsubmit(event: SubmitEvent): void {
    event.preventDefault()
    submit()
  }
</script>

<form {onsubmit}>
  <p>
    Length {clock(proposal.duration)}{#if off !== null}, {offText(off)}{/if}. The name refers to
    {moment(proposal.named_at * 1000, live.timezone)}.
  </p>
  <p class:muted={proposal.space.enough} role={proposal.space.enough ? undefined : 'alert'}>
    Disk: the export {spaceText(proposal.space)}.
  </p>
  {#if needsLengthAccepted(proposal)}
    <p role="alert">
      The cycle is not one period long, so part of it repeats or is missing. Fit its edges in the
      editor, or export it as it is.
    </p>
    <label>
      <input type="checkbox" bind:checked={form.acceptLength} />
      Export this length
    </label>
  {/if}
  <div class="field wide">
    <label for="export-name">Name</label>
    <input id="export-name" type="text" bind:value={form.name} />
    <p class="muted">
      {#if isNameUnchanged}
        Title tag: {proposal.title}
      {:else}
        Title tag: the title follows the name, without its year.
      {/if}
    </p>
  </div>
  <div class="field">
    <label for="export-artist">Artist</label>
    <input id="export-artist" type="text" bind:value={form.artist} />
  </div>
  <div class="field">
    <label for="export-date">Date</label>
    <input id="export-date" type="text" bind:value={form.date} />
  </div>
  <div class="field wide">
    <label for="export-description">Description</label>
    <textarea id="export-description" rows="3" bind:value={form.description}></textarea>
  </div>
  {#if proposal.kind === 'addition'}
    <PosterFrame {clipId} bind:seconds={form.posterSeconds} max={proposal.duration} />
  {:else}
    <p class="muted">The poster is the thumbnail of the stream.</p>
  {/if}
  {#if proposal.air !== null && !proposal.air.passes}
    <p role="alert">The cut leaves the time its version was on air.</p>
    <label>
      <input type="checkbox" bind:checked={form.overrideAirTime} />
      Export anyway
    </label>
  {/if}
  <div>
    <label>
      <input type="checkbox" bind:checked={form.publish} disabled={!library} />
      Move it into the library when it is built
    </label>
    {#if !library}
      <p class="muted">No library is set, so the clip can only be built.</p>
    {/if}
    {#if !plex}
      <p class="muted">Plex is not set up, so it will not be asked.</p>
    {/if}
  </div>
  {#if reasons.length > 0}
    <ul>
      {#each reasons as reason (reason)}
        <li>{reason}</li>
      {/each}
    </ul>
  {/if}
  <button type="submit" disabled={reasons.length > 0}>Export</button>
</form>
