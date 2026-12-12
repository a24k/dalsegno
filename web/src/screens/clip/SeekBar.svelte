<script lang="ts">
  import { placement, span, tileAt, timeAtRatio, timecode, windowTicks } from '../../lib/editor'
  import type { EdgeReport } from '../../lib/types'

  let {
    report,
    edgeTime,
    playhead,
    label,
    sheet,
    seek,
    set,
  }: {
    report: EdgeReport
    edgeTime: number | null
    /** The stream time of the video's position. */
    playhead: number
    label: string
    /** The URL of the edge's thumbnail sprite. */
    sheet: string
    seek: (time: number) => void
    set: () => void
  } = $props()

  /** The tip's padding and border on each side, in pixels, to keep it inside the panel. */
  const TIP_FRAME = 6

  let track = $state<HTMLElement | null>(null)
  /** The stream time under the pointer, while it is over the bar. */
  let hovered = $state<number | null>(null)
  let isFocused = $state(false)

  function timeAt(event: MouseEvent): number | null {
    if (!track) {
      return null
    }
    const box = track.getBoundingClientRect()
    return box.width > 0 ? timeAtRatio(report.window, (event.clientX - box.left) / box.width) : null
  }

  function click(event: MouseEvent): void {
    const time = timeAt(event)
    if (time !== null) {
      seek(time)
    }
  }

  function key(event: KeyboardEvent): void {
    if (event.key === 'Enter') {
      event.preventDefault()
      set()
    }
  }

  let edgeAt = $derived(edgeTime === null ? null : placement(report.window, edgeTime))
  let playheadAt = $derived(placement(report.window, playhead))
  let marks = $derived(windowTicks(report.window))
  // The thumbnail follows the pointer, or the playhead while the keys move it.
  let tipTime = $derived(hovered ?? (isFocused ? playhead : null))
  let tile = $derived(report.sprite && tipTime !== null ? tileAt(report.sprite, tipTime) : null)
  let tipAt = $derived(tipTime === null ? null : placement(report.window, tipTime))
</script>

<div class="bar">
  <!-- The time axis, counted from the window start like the times in the panel. -->
  <div class="axis" aria-hidden="true">
    {#each marks as mark (mark.left)}
      <span class="mark" style="left: {mark.left}%" data-label={mark.label ?? undefined}>
        {#if mark.label}<span>{mark.label}</span>{/if}
      </span>
    {/each}
  </div>
  <!-- Three lanes, black over silence over keyframes, under the clip edge and the playhead. -->
  <div
    class="seek"
    bind:this={track}
    role="slider"
    tabindex="0"
    aria-label={label}
    aria-valuemin={report.window.start}
    aria-valuemax={report.window.end}
    aria-valuenow={playhead}
    aria-valuetext="{playhead.toFixed(1)} s"
    onclick={click}
    onkeydown={key}
    onpointermove={(event) => (hovered = timeAt(event))}
    onpointerleave={() => (hovered = null)}
    onfocus={() => (isFocused = true)}
    onblur={() => (isFocused = false)}
  >
    <div class="lane lane-black">
      {#each report.black as interval, index (index)}
        {@const box = span(report.window, interval)}
        {#if box}
          <span class="black" style="left: {box.left}%; width: {box.width}%"></span>
        {/if}
      {/each}
    </div>
    <div class="lane lane-silence">
      {#each report.silence as interval, index (index)}
        {@const box = span(report.window, interval)}
        {#if box}
          <span class="silence" style="left: {box.left}%; width: {box.width}%"></span>
        {/if}
      {/each}
    </div>
    <div class="lane lane-keys">
      {#each report.keyframes as keyframe (keyframe.sq)}
        {@const at = placement(report.window, keyframe.time)}
        {#if at !== null}
          <span class="tick" style="left: {at}%"></span>
        {/if}
      {/each}
    </div>
    {#if edgeAt !== null}
      <span class="edge" style="left: {edgeAt}%"></span>
    {/if}
    {#if playheadAt !== null}
      <span class="playhead" style="left: {playheadAt}%"></span>
    {/if}
  </div>
  {#if report.sprite && tile && tipAt !== null}
    <!-- A visual aid only: the slider already says its time. -->
    {@const half = report.sprite.tile_width / 2 + TIP_FRAME}
    <div
      class="tip"
      style="left: clamp({half}px, {tipAt}%, calc(100% - {half}px))"
      aria-hidden="true"
    >
      <div
        class="thumb"
        style="width: {report.sprite.tile_width}px; height: {report.sprite
          .tile_height}px; background-image: url('{sheet}'); background-position: -{tile.x}px -{tile.y}px"
      ></div>
      <span>{timecode((tipTime ?? 0) - report.window.start)}</span>
    </div>
  {/if}
</div>
<ul class="legend muted">
  <li><span class="key key-black"></span> black</li>
  <li><span class="key key-silence"></span> silence</li>
  <li><span class="key key-tick"></span> keyframe</li>
  <li><span class="key key-edge"></span> clip edge</li>
  <li><span class="key key-playhead"></span> playhead</li>
</ul>

<style>
  /* The axis, the bar and the tip over them. */
  .bar {
    position: relative;
  }

  /* The thumbnail above the bar, kept inside the panel at either end. */
  .tip {
    position: absolute;
    bottom: calc(100% - 1rem);
    z-index: 1;
    display: grid;
    justify-items: center;
    gap: var(--space-1);
    padding: var(--space-1);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    background: var(--card);
    box-shadow: 0 2px 8px rgb(0 0 0 / 0.25);
    font-size: 0.75rem;
    font-variant-numeric: tabular-nums;
    pointer-events: none;
    transform: translateX(-50%);
  }

  .thumb {
    background-color: #000;
    background-repeat: no-repeat;
  }

  .axis {
    position: relative;
    height: 1.25rem;
    margin-top: var(--space-2);
    color: var(--muted);
    font-size: 0.75rem;
  }

  .mark {
    position: absolute;
    bottom: 0;
    height: 0.25rem;
    border-left: 1px solid var(--line-strong);
  }

  .mark[data-label] {
    height: 0.5rem;
  }

  .mark span {
    position: absolute;
    bottom: 0.5rem;
    transform: translateX(-50%);
    white-space: nowrap;
  }

  /* The first and last labels stay inside the panel. */
  .mark:first-child span {
    transform: none;
  }

  .mark:last-child span {
    transform: translateX(-100%);
  }

  .seek {
    position: relative;
    display: grid;
    grid-template-rows: 2fr 1.5fr 1fr;
    height: 3.5rem;
    margin-bottom: var(--space-2);
    overflow: hidden;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    background: var(--surface);
    cursor: pointer;
  }

  .seek:hover {
    border-color: var(--accent);
  }

  .lane {
    position: relative;
  }

  .lane + .lane {
    border-top: 1px dashed var(--line);
  }

  .lane > span,
  .seek > span {
    position: absolute;
  }

  .black {
    top: 15%;
    bottom: 15%;
    border-radius: 2px;
    background: #1b1d21;
    outline: 1px solid var(--line-strong);
  }

  .silence {
    top: 15%;
    bottom: 15%;
    border-radius: 2px;
    background: color-mix(in srgb, var(--busy) 55%, transparent);
  }

  .tick {
    top: 20%;
    bottom: 20%;
    width: 1px;
    background: var(--muted);
  }

  /* The clip edge: a thick accent line with a marker at the top. */
  .edge {
    top: 0;
    bottom: 0;
    width: 3px;
    margin-left: -1px;
    background: var(--accent);
  }

  .edge::before {
    content: '';
    position: absolute;
    top: 0;
    left: -4px;
    border: 5.5px solid transparent;
    border-top-color: var(--accent);
  }

  /* The playhead: a red line with a knob at the top. */
  .playhead {
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: var(--alert);
  }

  .playhead::before {
    content: '';
    position: absolute;
    top: -1px;
    left: -3px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--alert);
  }

  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-4);
    padding: 0;
    margin: 0;
    list-style: none;
    font-size: 0.75rem;
  }

  .key {
    display: inline-block;
    width: 1rem;
    height: 0.625rem;
    margin-right: var(--space-1);
    vertical-align: middle;
    border-radius: 2px;
  }

  .key-black {
    background: #1b1d21;
    outline: 1px solid var(--line-strong);
  }

  .key-silence {
    background: color-mix(in srgb, var(--busy) 55%, transparent);
  }

  .key-tick,
  .key-edge,
  .key-playhead {
    width: 3px;
    height: 0.875rem;
    border-radius: 0;
  }

  .key-tick {
    width: 1px;
    background: var(--muted);
  }

  .key-edge {
    background: var(--accent);
  }

  .key-playhead {
    width: 2px;
    background: var(--alert);
  }
</style>
