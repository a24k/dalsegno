<script lang="ts">
  import { api } from '../../lib/api'
  import type { Feedback } from '../../lib/feedback.svelte'
  import { clock } from '../../lib/format'
  import {
    changedInsideText,
    dvrText,
    isFirstAiringGone,
    latestClipBody,
    newParts,
    unplacedText,
    videoText,
  } from '../../lib/new-parts'
  import type { Region } from '../../lib/types'

  let {
    changeId,
    regions,
    feedback,
    made,
  }: {
    changeId: number
    regions: Region[]
    feedback: Feedback
    made: () => void
  } = $props()

  let parts = $derived(newParts(regions))

  function makeLatest(latest: { start: number; end: number }): void {
    void feedback.run(
      async () => {
        await api.post('/clips', latestClipBody(changeId, latest))
        made()
      },
      'The clip is made.',
      'The clip could not be made.',
    )
  }
</script>

{#if parts.length > 0}
  <section aria-labelledby="new-parts-heading">
    <h2 id="new-parts-heading">New parts</h2>
    <ul class="parts">
      {#each parts as part (part.id)}
        {@const kind = part.class === 'revival' ? 'Returning part' : 'New part'}
        {@const label = `${kind} at ${part.start.toFixed(1)} s, ${clock(part.end - part.start)} long`}
        <li aria-label={label}>
          <p>
            <strong>{clock(part.end - part.start)}</strong>
            <span class="muted">first aired at stream time {part.start.toFixed(1)} s</span>
            {#if part.class === 'revival'}
              <span class="muted">(back from an older version)</span>
            {/if}
            {#if part.exported}
              <span class="state" data-state="exported">exported</span>
            {/if}
          </p>
          <p>{videoText(part)}. {dvrText(part)}.</p>
          {#if part.latest?.state === 'placed'}
            {@const latest = part.latest}
            {#if isFirstAiringGone(part)}
              <p role="note">
                The first airing can no longer be cut, so make the clip from the latest cycle.
              </p>
            {/if}
            {@const altered = changedInsideText(part)}
            <p>
              Still on air: latest cycle at stream time {latest.start.toFixed(1)} s to
              {latest.end.toFixed(1)} s, with no deadline.
            </p>
            {#if altered}
              <p role="note">{altered}.</p>
            {/if}
            <div class="actions">
              <span class="note">From the latest cycle</span>
              <button type="button" class="primary" onclick={() => makeLatest(latest)}>
                Make clip<span class="visually-hidden"> from the latest cycle</span>
              </button>
            </div>
          {:else if part.latest?.state === 'unplaced'}
            <p>Not in the latest cycle: {unplacedText(part.latest.reason)}.</p>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .parts {
    list-style: none;
    padding: 0;
  }

  .parts li + li {
    border-top: 1px solid var(--line);
    margin-top: 0.75rem;
    padding-top: 0.75rem;
  }

  .parts p {
    margin: 0.25rem 0;
  }
</style>
