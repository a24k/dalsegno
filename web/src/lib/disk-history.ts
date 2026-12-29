// The chart of what sweeps left on disk: what each layer holds, and where it goes.

import type { StorageSample } from './types'

const MIB = 1024 ** 2
const GIB = 1024 ** 3
/** The tops an axis may have, times a power of ten. Half of each reads well too. */
const ROUND_TOPS = [1, 2, 4, 6, 8, 10]
const LEAST_MIB = 2
const MOST_DATES = 5

/** What keeps a layer of the stack on disk, from the bottom up. */
export const LAYERS = ['version', 'other', 'unheld'] as const
export type Layer = (typeof LAYERS)[number]

/** One sweep on the chart, in bytes over all tracks. */
export interface Point {
  at: number
  free: number | null
  removed: { fragments: number; bytes: number }
  layers: Record<Layer, number>
  total: number
}

/** Adds up a sample's tracks by what keeps them. */
export function pointOf(sample: StorageSample): Point {
  const sum = (amount: (track: StorageSample['tracks'][number]) => number): number =>
    sample.tracks.reduce((total, track) => total + amount(track), 0)
  const held = sum((track) => track.held.bytes)
  const version = sum((track) => track.version_only.bytes)
  const unheld = sum((track) => track.unheld.bytes)
  return {
    at: sample.at,
    free: sample.free,
    removed: sample.removed,
    layers: { version, other: held - version, unheld },
    total: held + unheld,
  }
}

/** A round top for an axis that has to reach `most` bytes. */
export function axisTop(most: number): number {
  const unit = most < GIB ? MIB : GIB
  const amount = Math.max(most / unit, unit === MIB ? LEAST_MIB : 1)
  const power = 10 ** Math.floor(Math.log10(amount))
  const top = ROUND_TOPS.find((round) => round * power >= amount) ?? 10
  return top * power * unit
}

/** How far along the time axis a point lies, in percent. */
export function across(points: Point[], index: number): number {
  const first = points[0].at
  const length = points[points.length - 1].at - first
  return length > 0 ? ((points[index].at - first) / length) * 100 : 0
}

function down(bytes: number, top: number): number {
  return 100 - (bytes / top) * 100
}

function corner(x: number, y: number): string {
  return `${x.toFixed(2)},${y.toFixed(2)}`
}

/** The outline of each layer as an SVG path in a box of 100 by 100. */
export function layerPaths(points: Point[], top: number): Record<Layer, string> {
  const edge = (upTo: number): string[] =>
    points.map((point, index) => {
      const bytes = LAYERS.slice(0, upTo).reduce((sum, layer) => sum + point.layers[layer], 0)
      return corner(across(points, index), down(bytes, top))
    })
  const paths = LAYERS.map((layer, index) => {
    const outline = [...edge(index + 1), ...edge(index).reverse()]
    return [layer, `M${outline.join('L')}Z`] as const
  })
  return Object.fromEntries(paths) as Record<Layer, string>
}

/** The line of the free space, broken where it could not be read. */
export function freePath(points: Point[], top: number): string {
  return points
    .map((point, index) => {
      if (point.free === null) {
        return ''
      }
      const starts = index === 0 || points[index - 1].free === null
      return `${starts ? 'M' : 'L'}${corner(across(points, index), down(point.free, top))}`
    })
    .join('')
}

/** The point nearest to a place along the axis, given from 0 to 1. */
export function nearest(points: Point[], ratio: number): number {
  const distance = (index: number): number => Math.abs(across(points, index) - ratio * 100)
  return points.reduce((best, _, index) => (distance(index) < distance(best) ? index : best), 0)
}

/** The points whose dates the axis names: the first, the last and a few evenly between. */
export function dated(points: Point[]): number[] {
  const last = points.length - 1
  const steps = Math.min(MOST_DATES - 1, last)
  const at = Array.from({ length: steps + 1 }, (_, step) => step / Math.max(1, steps))
  return [...new Set(at.map((ratio) => nearest(points, ratio)))]
}

/** Where a key moves the chosen point, or null for a key the chart does not use. */
export function moved(key: string, index: number, count: number): number | null {
  const last = count - 1
  switch (key) {
    case 'ArrowLeft':
    case 'ArrowDown':
      return Math.max(0, index - 1)
    case 'ArrowRight':
    case 'ArrowUp':
      return Math.min(last, index + 1)
    case 'Home':
      return 0
    case 'End':
      return last
    default:
      return null
  }
}
