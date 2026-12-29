<script lang="ts">
  import {
    across,
    axisTop,
    dated,
    freePath,
    LAYERS,
    layerPaths,
    moved,
    nearest,
    type Point,
  } from '../../lib/disk-history'
  import { gib, moment } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import { DiskHistoryDetail } from './history.svelte'

  let { streamId }: { streamId: number } = $props()

  const NAMES = {
    version: 'Held by versions alone',
    other: 'Held by changes and clips',
    unheld: 'Not held',
  } as const

  // The page is made anew for another stream, so its ID never changes here.
  // svelte-ignore state_referenced_locally
  const detail = new DiskHistoryDetail(streamId)

  $effect(() => detail.start())

  let plot = $state<HTMLElement | null>(null)
  /** When the sweep chosen by key or click ran, or null for the latest. */
  let chosenAt = $state<number | null>(null)
  /** The sweep under the pointer, while it is over the chart. */
  let hovered = $state<number | null>(null)

  let points = $derived(detail.points ?? [])
  let last = $derived(points.length - 1)
  let chosen = $derived.by(() => {
    const index = points.findIndex((point) => point.at === chosenAt)
    return index < 0 ? last : index
  })
  let shown = $derived(Math.min(hovered ?? chosen, last))
  let point = $derived<Point | undefined>(points[shown])
  let top = $derived(axisTop(Math.max(0, ...points.map((item) => item.total))))
  let freeTop = $derived(axisTop(Math.max(0, ...points.map((item) => item.free ?? 0))))
  let paths = $derived(points.length > 1 ? layerPaths(points, top) : null)

  function freeText(item: Point): string {
    return item.free === null ? 'Not read' : gib(item.free)
  }

  function removedText(item: Point): string {
    const { fragments, bytes } = item.removed
    return `${fragments} fragment${fragments === 1 ? '' : 's'} (${gib(bytes)})`
  }

  function describe(item: Point): string {
    const layers = LAYERS.map((layer) => `${NAMES[layer]} ${gib(item.layers[layer])}`)
    return [moment(item.at, live.timezone), ...layers, `Free ${freeText(item)}`].join(', ')
  }

  function indexAt(event: MouseEvent): number | null {
    const box = plot?.getBoundingClientRect()
    return box && box.width > 0 ? nearest(points, (event.clientX - box.left) / box.width) : null
  }

  function choose(index: number | null): void {
    if (index !== null) {
      chosenAt = index === last ? null : points[index].at
    }
  }

  function key(event: KeyboardEvent): void {
    const next = moved(event.key, chosen, points.length)
    if (next !== null) {
      event.preventDefault()
      hovered = null
      choose(next)
    }
  }
</script>

<h3>Disk use over time</h3>
{#if detail.error}
  <p role="alert">{detail.error}</p>
{/if}
{#if paths && point}
  <p>
    After the sweep of {moment(point.at, live.timezone)}, which removed {removedText(point)} in all streams:
  </p>
  <ul class="legend">
    {#each [...LAYERS].reverse() as layer (layer)}
      <li>
        <span class="key" data-layer={layer}></span>
        {NAMES[layer]} <strong>{gib(point.layers[layer])}</strong>
      </li>
    {/each}
    <li>Total <strong>{gib(point.total)}</strong></li>
    <li>
      <span class="key" data-layer="free"></span>
      Free on the volume <strong>{freeText(point)}</strong>
    </li>
  </ul>
  <!-- Two plots, each with its own scale, over one time axis. -->
  <div class="chart">
    <div class="scale" aria-hidden="true">
      <span>{gib(top)}</span><span>{gib(top / 2)}</span><span>0</span>
    </div>
    <div class="scale scale-free" aria-hidden="true">
      <span>{gib(freeTop)}</span><span>0</span>
    </div>
    <div
      class="plot"
      bind:this={plot}
      role="slider"
      tabindex="0"
      aria-label="Sweep"
      aria-valuemin={0}
      aria-valuemax={last}
      aria-valuenow={chosen}
      aria-valuetext={describe(points[chosen])}
      onclick={(event) => choose(indexAt(event))}
      onkeydown={key}
      onpointermove={(event) => (hovered = indexAt(event))}
      onpointerleave={() => (hovered = null)}
    >
      <svg class="stack" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        <path class="grid" d="M0,0H100M0,50H100M0,100H100" />
        {#each LAYERS as layer (layer)}
          <path class="layer" data-layer={layer} d={paths[layer]} />
        {/each}
      </svg>
      <span class="name" aria-hidden="true">Free space</span>
      <svg class="free" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        <path class="grid" d="M0,0H100M0,100H100" />
        <path class="line" d={freePath(points, freeTop)} />
      </svg>
      <span class="cursor" style="left: {across(points, shown)}%"></span>
    </div>
    <div class="dates" aria-hidden="true">
      {#each dated(points) as index (index)}
        <span style="left: {across(points, index)}%">
          {moment(points[index].at, live.timezone).split(' ')[0]}
        </span>
      {/each}
    </div>
  </div>
  <details>
    <summary>Show the sweeps as a table</summary>
    <div class="rows">
      <table>
        <thead>
          <tr>
            <th scope="col">Sweep</th>
            {#each LAYERS as layer (layer)}
              <th scope="col">{NAMES[layer]}</th>
            {/each}
            <th scope="col">Free</th>
            <th scope="col">Removed in all streams</th>
          </tr>
        </thead>
        <tbody>
          {#each points.toReversed() as item, index (index)}
            <tr>
              <th scope="row">{moment(item.at, live.timezone)}</th>
              {#each LAYERS as layer (layer)}
                <td>{gib(item.layers[layer])}</td>
              {/each}
              <td>{freeText(item)}</td>
              <td>{removedText(item)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </details>
  {#if detail.total > points.length}
    <p class="muted">The latest {points.length} of {detail.total} sweeps.</p>
  {/if}
{:else if detail.points}
  <p class="muted">The chart starts once two daily sweeps have run.</p>
{:else if !detail.error}
  <p>Loading…</p>
{/if}

<style>
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
    padding: 0;
    margin: 0 0 var(--space-3);
    list-style: none;
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
  }

  .key {
    display: inline-block;
    width: 0.75rem;
    height: 0.75rem;
    margin-right: var(--space-1);
    border-radius: 2px;
    background: var(--layer);
  }

  .key[data-layer='free'] {
    height: 2px;
    vertical-align: middle;
  }

  [data-layer='version'] {
    --layer: var(--chart-1);
  }

  [data-layer='other'] {
    --layer: var(--chart-2);
  }

  [data-layer='unheld'] {
    --layer: var(--chart-3);
  }

  [data-layer='free'] {
    --layer: var(--muted);
  }

  .chart {
    --stack-height: 12rem;
    --name-height: 1.75rem;
    --free-height: 4rem;
    display: grid;
    grid-template-columns: max-content 1fr;
    grid-template-rows: var(--stack-height) var(--name-height) var(--free-height) 1.5rem;
    column-gap: var(--space-2);
    margin-block: var(--space-3);
    color: var(--muted);
    font-size: 0.75rem;
    font-variant-numeric: tabular-nums;
  }

  /* Each figure is centred on its line. */
  .scale {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    margin-block: -0.5em;
    line-height: 1;
    text-align: right;
  }

  .scale-free {
    grid-row: 3;
  }

  .plot {
    position: relative;
    grid-area: 1 / 2 / 4 / 3;
    cursor: crosshair;
    touch-action: pan-y;
  }

  svg {
    display: block;
    width: 100%;
    overflow: visible;
  }

  .stack {
    height: var(--stack-height);
  }

  .free {
    height: var(--free-height);
  }

  .name {
    display: block;
    height: var(--name-height);
    padding-top: var(--space-2);
    line-height: 1;
  }

  path {
    vector-effect: non-scaling-stroke;
  }

  .grid {
    stroke: var(--line);
    stroke-width: 1px;
  }

  /* The card shows between two layers, so they part without relying on colour. */
  .layer {
    fill: var(--layer);
    stroke: var(--card);
    stroke-width: 1px;
  }

  .line {
    fill: none;
    stroke: var(--muted);
    stroke-width: 2px;
    stroke-linejoin: round;
  }

  .cursor {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--fg);
    pointer-events: none;
  }

  .dates {
    position: relative;
    grid-column: 2;
  }

  .dates span {
    position: absolute;
    top: var(--space-1);
    transform: translateX(-50%);
  }

  .dates span:first-child {
    transform: none;
  }

  .dates span:last-child {
    transform: translateX(-100%);
  }

  .rows {
    max-height: 24rem;
    overflow: auto;
  }
</style>
