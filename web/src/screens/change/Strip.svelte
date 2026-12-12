<script lang="ts">
  import { isSelected, type BarName, type Selection } from '../../lib/selection'
  import type { ChipAnchor } from '../../lib/strip'
  import {
    alignment,
    axisLength,
    chipAnchor,
    boundaryLabel,
    pieces,
    placePoint,
    regionLabel,
    regionName,
    ticks,
  } from '../../lib/strip'
  import type { Bar, Comparison } from '../../lib/types'
  import './strip.css'

  let {
    comparison,
    selection,
    toggle,
  }: {
    comparison: Comparison
    selection: Selection | null
    toggle: (bar: BarName, index: number) => void
  } = $props()

  /** The chip that says a block's region in full, while the pointer or focus is on it. */
  let chip = $state<{ bar: BarName; anchor: ChipAnchor; text: string } | null>(null)

  let axis = $derived(axisLength(comparison))

  function show(bar: BarName, placement: { left: number; width: number }, text: string): void {
    chip = { bar, anchor: chipAnchor(placement), text }
  }

  function hide(): void {
    chip = null
  }
  let marks = $derived(ticks(axis))
  // The old bar is turned to line up with the new one, when there is a new one.
  let oldShift = $derived(
    comparison.old && comparison.new ? alignment(comparison.old, comparison.new) : 0,
  )
</script>

{#snippet barRow(name: BarName, title: string, bar: Bar, shift: number)}
  <h3 id="{name}-bar">{title}</h3>
  <div class="track" role="group" aria-labelledby="{name}-bar">
    {#each pieces(bar, axis, shift) as piece (`${piece.region.id}-${piece.isContinuation}`)}
      {@const placement = { left: piece.left, width: piece.width }}
      {#if piece.isContinuation}
        <!-- The part of a region that runs on past the cycle's end; its block is the control. -->
        <span
          class="block continuation"
          data-class={piece.region.class}
          data-selected={isSelected(selection, name, piece.index)}
          style="left: {placement.left}%; width: {placement.width}%"
          aria-hidden="true"
        >
          ↩ {regionLabel(piece.region)}
        </span>
      {:else}
        <button
          type="button"
          class="block"
          data-class={piece.region.class}
          style="left: {placement.left}%; width: {placement.width}%"
          aria-label={regionName(bar, piece.region)}
          aria-pressed={isSelected(selection, name, piece.index)}
          onclick={() => toggle(name, piece.index)}
          onpointerenter={() => show(name, placement, regionName(bar, piece.region))}
          onpointerleave={hide}
          onfocus={() => show(name, placement, regionName(bar, piece.region))}
          onblur={hide}
        >
          {regionLabel(piece.region)}
        </button>
      {/if}
    {/each}
    {#each bar.regions as region (region.id)}
      {#each region.video_boundaries as boundary (boundary)}
        <span
          class="boundary"
          role="img"
          aria-label={boundaryLabel(bar, boundary)}
          title={boundaryLabel(bar, boundary)}
          style="left: {placePoint(bar, boundary, axis)}%"
        ></span>
      {/each}
    {/each}
    {#if chip?.bar === name}
      <span
        class="chip"
        data-align={chip.anchor.align}
        style="left: {chip.anchor.left}%"
        aria-hidden="true"
      >
        {chip.text}
      </span>
    {/if}
  </div>
{/snippet}

<section class="strip" aria-labelledby="strip-heading">
  <h2 id="strip-heading">Versions</h2>
  <p class="muted">
    Each bar is one cycle, on one time axis, with the old one turned so the same parts line up. A
    dashed block goes on from the end of its cycle. Choose neighbouring regions to make a clip.
  </p>
  <div class="axis" aria-hidden="true">
    {#each marks as tick (tick.left)}
      <span class="tick" style="left: {tick.left}%" data-label={tick.label ?? undefined}>
        {#if tick.label}<span>{tick.label}</span>{/if}
      </span>
    {/each}
  </div>
  {#if comparison.old}
    {@render barRow('old', 'Old version', comparison.old, oldShift)}
  {/if}
  {#if comparison.new}
    {@render barRow('new', 'New version', comparison.new, 0)}
  {:else}
    <p>No new version yet: the change is still provisional.</p>
  {/if}
</section>
