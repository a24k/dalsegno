// Where the regions of a change go on the version strip, and the words for them.

import { clock } from './format'
import type { Bar, BarRegion, Comparison, RegionClass } from './types'

const MINUTE = 60
/** The most labelled ticks the axis shows; the rest are plain marks. */
const MOST_LABELS = 12

/** How far a block sits along the axis and how wide it is, both in percent. */
export interface Placement {
  left: number
  width: number
}

/** The length of the axis: the longer of the two periods. */
export function axisLength(comparison: Comparison): number {
  return Math.max(comparison.old?.period ?? 0, comparison.new?.period ?? 0)
}

function percentOf(seconds: number, axis: number): number {
  return axis > 0 ? Math.min(100, Math.max(0, (seconds / axis) * 100)) : 0
}

/**
 * How far to turn the old bar so it lines up with the new one: the longest region on both bars
 * then starts at the same place on each. Each bar starts at a cycle start picked by timing, not
 * by content, so without this the same content sits at different places on the two.
 */
export function alignment(old: Bar, fresh: Bar): number {
  const shared = fresh.regions
    .map((region) => ({ region, other: old.regions.find((item) => item.id === region.id) }))
    .filter((pair): pair is { region: BarRegion; other: BarRegion } => pair.other !== undefined)
    .sort((a, b) => b.region.end - b.region.start - (a.region.end - a.region.start))[0]
  if (!shared) {
    return 0
  }
  return shared.region.start - fresh.start - (shared.other.start - old.start)
}

/** One block of a bar: a region, or the part of one that runs on past the cycle's end. */
export interface Piece {
  index: number
  region: BarRegion
  left: number
  width: number
  /** The shorter part of a region split at the cycle's end, drawn as a continuation. */
  isContinuation: boolean
}

/**
 * The blocks of a bar turned by `shift` seconds. The cycle loops, so a region that runs past
 * its end goes on at the start; the longer of its two parts carries the label and the control.
 */
export function pieces(bar: Bar, axis: number, shift: number): Piece[] {
  return bar.regions.flatMap((region, index) => {
    const length = region.end - region.start
    const offset = (((region.start - bar.start + shift) % bar.period) + bar.period) % bar.period
    const block = (from: number, to: number, isContinuation: boolean): Piece => ({
      index,
      region,
      left: percentOf(from, axis),
      width: percentOf(to, axis) - percentOf(from, axis),
      isContinuation,
    })
    const overrun = offset + length - bar.period
    if (overrun <= 0) {
      return [block(offset, offset + length, false)]
    }
    const isTailLonger = bar.period - offset >= overrun
    return [block(offset, bar.period, !isTailLonger), block(0, overrun, isTailLonger)]
  })
}

/** Where a point inside a bar, such as a video boundary, goes on the axis. */
export function placePoint(bar: Bar, time: number, axis: number): number {
  return percentOf(time - bar.start, axis)
}

/** Where a block's chip hangs: from the block's start, or back from its end. */
export interface ChipAnchor {
  left: number
  align: 'start' | 'end'
}

/**
 * Anchors a chip so it stays inside the bar: at the start of a block in the left half, and at
 * the end of one in the right half, so it grows away from the nearer end of the bar.
 */
export function chipAnchor(placement: Placement): ChipAnchor {
  const middle = placement.left + placement.width / 2
  return middle < 50
    ? { left: placement.left, align: 'start' }
    : { left: placement.left + placement.width, align: 'end' }
}

/** A tick on the axis: its place in percent, and its label when it has one. */
export interface Tick {
  left: number
  label: string | null
}

/** A tick for each minute, labelled often enough to read and not more. */
export function ticks(axis: number): Tick[] {
  const minutes = Math.floor(axis / MINUTE)
  const every = Math.max(1, Math.ceil(minutes / MOST_LABELS))
  return Array.from({ length: minutes + 1 }, (_, minute) => ({
    left: percentOf(minute * MINUTE, axis),
    label: minute % every === 0 ? clock(minute * MINUTE) : null,
  }))
}

/** A class as a phrase: `no_data` is `no data`. */
export function className(value: RegionClass): string {
  return value.replace('_', ' ')
}

/** The length of a region, as `h:mm:ss`. */
function length(region: BarRegion): string {
  return clock(region.end - region.start)
}

/** What a block shows when it is wide enough: its class and length. */
export function regionLabel(region: BarRegion): string {
  return `${className(region.class)} ${length(region)}`
}

/** The full name of a region, for its `title` and accessible name, from its bar's start. */
export function regionName(bar: Bar, region: BarRegion): string {
  const from = clock(region.start - bar.start)
  const to = clock(region.end - bar.start)
  return `${className(region.class)}, ${from} to ${to}, ${length(region)}`
}

/** The accessible label of a video boundary, from its bar's start. */
export function boundaryLabel(bar: Bar, time: number): string {
  return `video boundary at ${clock(time - bar.start)}`
}
