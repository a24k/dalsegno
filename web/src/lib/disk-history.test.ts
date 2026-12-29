import { describe, expect, test } from 'vitest'
import {
  across,
  axisTop,
  dated,
  freePath,
  layerPaths,
  moved,
  nearest,
  pointOf,
  type Point,
} from './disk-history'

const GIB = 1024 ** 3
const MIB = 1024 ** 2
const stored = (bytes: number) => ({ fragments: 1, bytes })

function point(at: number, layers: [number, number, number], free: number | null = null): Point {
  const [version, other, unheld] = layers
  return {
    at,
    free,
    removed: stored(0),
    layers: { version, other, unheld },
    total: version + other + unheld,
  }
}

describe('pointOf', () => {
  test('adds up the tracks by what keeps them', () => {
    const track = { itag: 1, held: stored(30), version_only: stored(20), unheld: stored(5) }

    const { layers, total } = pointOf({
      at: 9,
      free: null,
      removed: stored(0),
      tracks: [track, track],
    })

    expect(layers).toEqual({ version: 40, other: 20, unheld: 10 })
    expect(total).toBe(70)
  })

  test('is empty for a sweep that found nothing of the stream', () => {
    expect(pointOf({ at: 9, free: 1, removed: stored(0), tracks: [] }).total).toBe(0)
  })
})

describe('axisTop', () => {
  test('is the next round size', () => {
    expect(axisTop(18.2 * GIB)).toBe(20 * GIB)
    expect(axisTop(20.5 * GIB)).toBe(40 * GIB)
    expect(axisTop(300 * MIB)).toBe(400 * MIB)
  })

  test('is above nothing when there is nothing', () => {
    expect(axisTop(0)).toBe(2 * MIB)
  })
})

describe('the shapes', () => {
  const points = [point(0, [10, 0, 10], 40), point(10, [20, 20, 0], 20)]

  test('stack each layer on those below', () => {
    expect(layerPaths(points, 40)).toEqual({
      version: 'M0.00,75.00L100.00,50.00L100.00,100.00L0.00,100.00Z',
      other: 'M0.00,75.00L100.00,0.00L100.00,50.00L0.00,75.00Z',
      unheld: 'M0.00,50.00L100.00,0.00L100.00,0.00L0.00,75.00Z',
    })
  })

  test('break the free space where it was not read', () => {
    const gap = [...points, point(20, [0, 0, 0]), point(40, [0, 0, 0], 40)]

    expect(freePath(gap, 40)).toBe('M0.00,0.00L25.00,50.00M100.00,0.00')
  })

  test('put points at the same moment at the start', () => {
    expect(across([point(5, [0, 0, 0]), point(5, [0, 0, 0])], 1)).toBe(0)
  })
})

describe('choosing a point', () => {
  const points = [0, 1, 2, 10].map((at) => point(at, [0, 0, 0]))

  test('takes the nearest in time', () => {
    expect(nearest(points, 0.12)).toBe(1)
    expect(nearest(points, 0.9)).toBe(3)
  })

  test('moves with the keys and stops at the ends', () => {
    expect(moved('ArrowLeft', 0, 4)).toBe(0)
    expect(moved('ArrowRight', 1, 4)).toBe(2)
    expect(moved('End', 0, 4)).toBe(3)
    expect(moved('Home', 2, 4)).toBe(0)
    expect(moved('a', 2, 4)).toBeNull()
  })
})

describe('dated', () => {
  test('names the ends and a few between, once each', () => {
    const daily = Array.from({ length: 41 }, (_, at) => point(at, [0, 0, 0]))

    expect(dated(daily)).toEqual([0, 10, 20, 30, 40])
    expect(dated(daily.slice(0, 2))).toEqual([0, 1])
  })
})
