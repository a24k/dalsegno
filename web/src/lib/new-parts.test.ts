import { describe, expect, test } from 'vitest'
import {
  dvrText,
  isFirstAiringGone,
  isStillOnAir,
  latestClipBody,
  newParts,
  removedSeconds,
  unplacedText,
  videoText,
} from './new-parts'
import type { Region } from './types'

function region(fields: Partial<Region>): Region {
  return {
    id: 1,
    class: 'existing',
    start: 0,
    end: 100,
    match_start: null,
    match_version: null,
    ...fields,
  }
}

const placed = region({
  id: 2,
  class: 'new',
  start: 100,
  end: 160,
  video: 'missing',
  first_airing_in_dvr: false,
  latest: { state: 'placed', start: 9_100, end: 9_160, version: 4 },
})

describe('newParts', () => {
  test('keeps only the new regions', () => {
    const regions = [region({}), placed, region({ class: 'deleted' })]

    expect(newParts(regions)).toEqual([placed])
  })
})

describe('removedSeconds', () => {
  test('adds up what the old version lost', () => {
    const regions = [
      region({}),
      region({ class: 'deleted', start: 10, end: 70 }),
      region({ class: 'deleted', start: 200, end: 230.5 }),
    ]

    expect(removedSeconds(regions)).toBe(90.5)
  })

  test('is zero for a pure addition and unknown without a comparison', () => {
    expect(removedSeconds([region({}), placed])).toBe(0)
    expect(removedSeconds([])).toBeNull()
  })
})

describe('isStillOnAir', () => {
  test('holds when a new part lies in the latest cycle', () => {
    expect(isStillOnAir([placed])).toBe(true)
  })

  test('fails when no new part has a place', () => {
    const reshaped = { ...placed, latest: { state: 'unplaced', reason: 'reshaped' } as const }

    expect(isStillOnAir([reshaped, region({})])).toBe(false)
  })
})

describe('the first airing', () => {
  test('is gone once it is neither stored nor in the DVR', () => {
    expect(isFirstAiringGone(placed)).toBe(true)
    expect(isFirstAiringGone({ ...placed, video: 'stored' })).toBe(false)
    expect(isFirstAiringGone({ ...placed, first_airing_in_dvr: true })).toBe(false)
    expect(isFirstAiringGone({ ...placed, first_airing_in_dvr: null })).toBe(false)
  })

  test('is described by what is stored and where it is', () => {
    expect(videoText(placed)).toBe('Video of the first airing is not stored')
    expect(videoText({ ...placed, video: 'partial' })).toBe(
      'Video of the first airing is partly stored',
    )
    expect(videoText({ ...placed, video: 'stored' })).toBe('Video of the first airing is stored')
    expect(dvrText(placed)).toBe('The first airing has left the DVR')
    expect(dvrText({ ...placed, first_airing_in_dvr: true })).toBe(
      'The first airing is still in the DVR',
    )
    expect(dvrText({ ...placed, first_airing_in_dvr: null })).toBe(
      'The first airing cannot be dated yet',
    )
  })
})

describe('unplacedText', () => {
  test('says why a part has no place', () => {
    expect(unplacedText('reshaped')).toContain('cut into it')
    expect(unplacedText('not_followed')).toContain('not been followed')
  })
})

describe('latestClipBody', () => {
  test('cuts an addition at the latest airing', () => {
    expect(latestClipBody(7, { start: 9_100, end: 9_160 })).toEqual({
      change: 7,
      kind: 'addition',
      start: 9_100,
      end: 9_160,
    })
  })
})
