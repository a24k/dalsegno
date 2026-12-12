<script lang="ts">
  import {
    fromPlayhead,
    nextKeyframe,
    playheadStep,
    previousKeyframe,
    snapToKeyframe,
    timecode,
    toStreamTime,
    toVideoTime,
  } from '../../lib/editor'
  import type { Edge, EdgeReport } from '../../lib/types'
  import EdgeCandidates from './EdgeCandidates.svelte'
  import SeekBar from './SeekBar.svelte'

  let {
    clipId,
    edge,
    report,
    isRemaking = false,
    saved,
    draft,
    linked = false,
    readOnly,
    edit,
  }: {
    clipId: number
    edge: Edge
    report: EdgeReport | null
    /** Whether a job is making this edge's preview around its saved time. */
    isRemaking?: boolean
    saved: number | null
    draft: number | null
    /** Whether this edge follows the other one, a period away. */
    linked?: boolean
    readOnly: boolean
    edit: (time: number | null) => void
  } = $props()

  const heading = $derived(edge === 'start' ? 'Start' : 'End')
  let video = $state<HTMLVideoElement | null>(null)
  let videoTime = $state(0)

  let entered = $derived(draft ?? saved)
  let isUnsaved = $derived(draft !== null && draft !== saved)
  let playhead = $derived(report ? toStreamTime(report, videoTime) : 0)
  let snapped = $derived(
    edge === 'start' && report && entered !== null
      ? snapToKeyframe(report.keyframes, entered)
      : null,
  )
  let version = $derived(report ? encodeURIComponent(String(report.around)) : '')

  function seek(time: number): void {
    if (video && report) {
      video.currentTime = Math.max(0, toVideoTime(report, time))
    }
  }

  /** Takes a candidate's time, and brings the preview there so it can be seen at once. */
  function useCandidate(time: number): void {
    edit(time)
    seek(time)
  }

  function setToPlayhead(): void {
    if (report && !readOnly) {
      edit(fromPlayhead(edge, report.keyframes, playhead))
    }
  }

  function typed(event: Event): void {
    const input = event.currentTarget as HTMLInputElement
    edit(Number.isFinite(input.valueAsNumber) ? input.valueAsNumber : null)
  }

  function key(event: KeyboardEvent): void {
    if (!report || event.target instanceof HTMLInputElement) {
      return
    }
    const step = playheadStep(event.key, event.shiftKey)
    const jump =
      event.key === ','
        ? previousKeyframe(report.keyframes, playhead)
        : event.key === '.'
          ? nextKeyframe(report.keyframes, playhead)
          : null
    if (step !== null) {
      seek(playhead + step)
    } else if (jump) {
      seek(jump.time)
    } else if (event.key !== ',' && event.key !== '.') {
      return
    }
    event.preventDefault()
  }
</script>

<!-- The keys act only with focus inside the panel, as the help text says. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<!-- The player on the left, and what to set and choose beside it on the right. -->
<section class="panel" aria-labelledby="{edge}-heading" onkeydown={key}>
  <h2 id="{edge}-heading">{heading}</h2>
  <div class="player">
    {#if report === null && isRemaking}
      <p>
        Making the preview around {saved === null ? 'the new time' : `${saved.toFixed(3)} s`}. It
        shows here when the job is done.
      </p>
    {:else if report === null}
      <p>No preview for this edge yet.</p>
    {:else}
      <!-- svelte-ignore a11y_media_has_caption -->
      <video
        bind:this={video}
        bind:currentTime={videoTime}
        controls
        preload="metadata"
        playsinline
        src="/api/v1/clips/{clipId}/preview?edge={edge}&v={version}"
      ></video>
      <SeekBar
        {report}
        edgeTime={saved}
        {playhead}
        label="Seek the {edge} preview"
        sheet="/api/v1/clips/{clipId}/sheet?edge={edge}&v={version}"
        {seek}
        set={setToPlayhead}
      />
      <p class="muted hint">
        Window {timecode(0)} to {timecode(report.window.end - report.window.start)} from stream time
        {report.window.start.toFixed(1)} s. Playhead {timecode(playhead - report.window.start)}.
      </p>
    {/if}
  </div>
  <div class="side">
    <p>
      Saved {edge}: {saved === null ? 'none' : `${saved.toFixed(3)} s`}
      {#if isUnsaved}
        <span class="state" data-state="unsaved">unsaved change</span>
      {/if}
    </p>
    {#if linked && !readOnly}
      <p class="linked">
        <span class="state" data-state="linked">linked</span> Follows the start, one period on.
      </p>
    {/if}
    <div class="controls">
      {#if !readOnly}
        <!-- The edge as a number and the way to set it from the playhead, on one row. -->
        <div class="set">
          <label>
            {heading} in seconds of stream time
            <input type="number" step="0.001" value={entered} oninput={typed} />
          </label>
          {#if report}
            <button type="button" class="primary" onclick={setToPlayhead}>
              Set {edge} to playhead
            </button>
          {/if}
        </div>
        {#if report && entered !== null}
          <p class="muted hint">{timecode(entered - report.window.start)} from the window start</p>
        {/if}
        {#if edge === 'start' && entered !== null && report}
          <p class="muted hint">
            {#if snapped}
              Starts at the keyframe at {snapped.time.toFixed(3)} s (sq {snapped.sq}).
            {:else}
              No keyframe at or before this time is in the window; the service will find one.
            {/if}
          </p>
        {/if}
      {/if}
    </div>
    <div class="candidates">
      {#if report}
        <EdgeCandidates {edge} {report} {readOnly} use={useCandidate} />
      {/if}
    </div>
  </div>
</section>

<style>
  /* Two columns where there is room: the player, and the controls beside it. */
  .panel {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(18rem, 2fr);
    grid-template-areas:
      'heading heading'
      'player side';
    gap: var(--space-3) var(--space-5);
    align-items: start;
  }

  .panel > * {
    margin: 0;
  }

  h2 {
    grid-area: heading;
  }

  .player {
    grid-area: player;
  }

  .side {
    display: grid;
    gap: var(--space-3);
    grid-area: side;
  }

  .side > * {
    margin: 0;
  }

  @media (max-width: 60rem) {
    .panel {
      grid-template-columns: minmax(0, 1fr);
      grid-template-areas:
        'heading'
        'player'
        'side';
    }
  }

  /* The candidates table and its heading start at the top of their place. */
  .candidates > :global(:first-child) {
    margin-top: 0;
  }

  video {
    width: 100%;
    background: #000;
  }

  .set {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    justify-content: space-between;
    align-items: flex-end;
  }

  /* The label above its box, so the box and the button share a row. */
  .set label {
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
  }

  .set button {
    margin-left: auto;
  }

  .hint {
    margin: var(--space-1) 0 0;
    font-size: var(--text-sm);
  }

  label {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    font-weight: 600;
  }
</style>
