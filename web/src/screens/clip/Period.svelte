<script lang="ts">
  import { isOffPeriod, offText } from '../../lib/cycle'
  import { clock } from '../../lib/format'
  import type { MeasuredPeriod } from '../../lib/types'

  let {
    period,
    isMeasuring = false,
    expected,
    off,
    isLinked,
    readOnly,
    toggleLink,
    fitEnd,
  }: {
    period: MeasuredPeriod | null
    /** Whether a job is measuring it from the clip's start. */
    isMeasuring?: boolean
    /** The period the cycle should last, or null before it is measured. */
    expected: number | null
    /** How much longer than `expected` the cut is, from its start's keyframe. */
    off: number | null
    isLinked: boolean
    readOnly: boolean
    toggleLink: () => void
    fitEnd: () => void
  } = $props()

  const isOff = $derived(off !== null && isOffPeriod(off))
</script>

<!-- A cycle's length against its period, and whether its edges move together. -->
<section class="cycle" aria-labelledby="cycle-heading">
  <h2 id="cycle-heading">Cycle</h2>
  <p>
    Period:
    {#if period === null && isMeasuring}
      being measured from the start
    {:else if period === null}
      not measured
    {:else}
      audio {period.audio.toFixed(1)} s,
      {#if period.video === null}
        video not found
      {:else}
        video {period.video.period.toFixed(2)} s (from {period.video.agreeing} agreeing edges)
      {/if}
    {/if}
  </p>
  {#if expected !== null && off !== null}
    <p>
      Length {clock(expected + off)}, {offText(off)}.
      {#if isOff}
        <span class="state" data-state="off">not one period</span>
      {/if}
    </p>
  {/if}
  {#if !readOnly && expected !== null}
    <div class="actions">
      <span class="note">
        {#if isLinked}
          Linked: moving one edge moves the other, one period apart.
        {:else}
          Unlinked: each edge moves on its own.
        {/if}
      </span>
      {#if isOff}
        <button type="button" onclick={fitEnd}>Fit the end to the period</button>
      {/if}
      <button type="button" aria-pressed={isLinked} onclick={toggleLink}>
        {isLinked ? 'Unlink edges' : 'Link edges'}
      </button>
    </div>
  {/if}
</section>
