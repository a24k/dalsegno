import { describe, expect, test } from 'vitest'
import {
  alignment,
  axisLength,
  chipAnchor,
  boundaryLabel,
  placePoint,
  regionLabel,
  regionName,
  pieces,
  ticks,
} from './strip'
import type { Bar, BarRegion, Comparison } from './types'

function region(id: number, cls: BarRegion['class'], start: number, end: number): BarRegion {
  return { id, class: cls, start, end, match_start: null, video_boundaries: [] }
}

const NEW_BAR: Bar = {
  version_id: 4,
  start: 10_000,
  period: 1_800,
  regions: [region(1, 'existing', 10_000, 10_900), region(2, 'new', 10_900, 11_650)],
}

const OLD_BAR: Bar = { version_id: 3, start: 5_000, period: 3_600, regions: [] }

describe('axisLength', () => {
  test('is the longer of the two periods', () => {
    const comparison = { old: OLD_BAR, new: NEW_BAR } as Comparison

    expect(axisLength(comparison)).toBe(3_600)
  })

  test('is the period of the only bar when there is no new version', () => {
    const comparison = { old: OLD_BAR, new: null } as Comparison

    expect(axisLength(comparison)).toBe(3_600)
  })

  test('is zero when there is no bar', () => {
    expect(axisLength({ old: null, new: null } as Comparison)).toBe(0)
  })
})

describe('pieces on a shared axis', () => {
  test('puts a region by its distance from the bar start, on the longer period', () => {
    const [, piece] = pieces(NEW_BAR, 3_600, 0)

    expect(piece.left).toBeCloseTo(25)
    expect(piece.width).toBeCloseTo(750 / 36)
  })

  test('puts nothing anywhere on an empty axis', () => {
    expect(pieces(NEW_BAR, 0, 0)[0]).toMatchObject({ left: 0, width: 0 })
  })
})

describe('placePoint', () => {
  test('puts a video boundary by its distance from the bar start', () => {
    expect(placePoint(NEW_BAR, 10_450, 1_800)).toBeCloseTo(25)
  })
})

describe('alignment', () => {
  // The same 600 s piece sits 100 s into the new cycle and 700 s into the old one.
  const fresh: Bar = {
    version_id: 2,
    start: 50_000,
    period: 1_000,
    regions: [region(7, 'existing', 50_100, 50_700), region(8, 'new', 50_700, 50_720)],
  }
  const old: Bar = {
    version_id: 1,
    start: 40_000,
    period: 1_000,
    regions: [region(9, 'existing', 40_000, 40_050), region(7, 'existing', 40_700, 41_300)],
  }

  test('turns the old bar so the longest shared region starts where it does on the new', () => {
    expect(alignment(old, fresh)).toBe(-600)
  })

  test('leaves a bar alone when nothing is shared', () => {
    expect(alignment(old, { ...fresh, regions: [region(8, 'new', 50_700, 50_720)] })).toBe(0)
  })
})

describe('pieces', () => {
  const bar: Bar = {
    version_id: 1,
    start: 0,
    period: 1_000,
    regions: [region(1, 'existing', 100, 400), region(2, 'existing', 900, 1_200)],
  }

  test('places a region that stays inside the cycle as one block', () => {
    expect(pieces(bar, 1_000, 0)[0]).toEqual({
      index: 0,
      region: bar.regions[0],
      left: 10,
      width: 30,
      isContinuation: false,
    })
  })

  test('goes on at the start with what runs past the end, the longer part labelled', () => {
    const wrapped = pieces(bar, 1_000, 0).filter((piece) => piece.index === 1)

    expect(wrapped).toEqual([
      { index: 1, region: bar.regions[1], left: 90, width: 10, isContinuation: true },
      { index: 1, region: bar.regions[1], left: 0, width: 20, isContinuation: false },
    ])
  })

  test('turns the regions by the alignment first', () => {
    const turned = pieces(bar, 1_000, -100)

    expect(turned.map((piece) => [piece.index, piece.left, piece.width])).toEqual([
      [0, 0, 30],
      [1, 80, 20],
      [1, 0, 10],
    ])
    expect(turned.map((piece) => piece.isContinuation)).toEqual([false, false, true])
  })
})

describe('chipAnchor', () => {
  test('starts the chip at a block in the left half of the bar', () => {
    expect(chipAnchor({ left: 0.5, width: 1 })).toEqual({ left: 0.5, align: 'start' })
  })

  test('ends the chip at a block in the right half of the bar', () => {
    expect(chipAnchor({ left: 97, width: 2 })).toEqual({ left: 99, align: 'end' })
  })
})

describe('labels', () => {
  test('gives the class and the length', () => {
    expect(regionLabel(NEW_BAR.regions[1])).toBe('new 0:12:30')
  })

  test('writes a class with an underscore as words', () => {
    expect(regionLabel(region(3, 'no_data', 0, 60))).toBe('no data 0:01:00')
  })

  test('names a region by its span from the bar start', () => {
    expect(regionName(NEW_BAR, NEW_BAR.regions[1])).toBe('new, 0:15:00 to 0:27:30, 0:12:30')
  })

  test('names a video boundary from the bar start', () => {
    expect(boundaryLabel(NEW_BAR, 10_310)).toBe('video boundary at 0:05:10')
  })
})

describe('ticks', () => {
  test('marks each minute and labels few enough to read', () => {
    const marks = ticks(3_600)

    expect(marks).toHaveLength(61)
    expect(marks[0]).toEqual({ left: 0, label: '0:00:00' })
    expect(marks[1].label).toBeNull()
    expect(marks[5].label).toBe('0:05:00')
    expect(marks[60].left).toBe(100)
  })

  test('labels every minute on a short axis', () => {
    expect(ticks(300).every((tick) => tick.label !== null)).toBe(true)
  })
})
