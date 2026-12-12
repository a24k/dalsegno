import { describe, expect, test } from 'vitest'
import { cyclePeriod, cutStart, isOffPeriod, lengthOff, linkedEdges, offText } from './cycle'

const KEYFRAMES = [
  { sq: 10, time: 100 },
  { sq: 11, time: 105 },
]

describe('cyclePeriod', () => {
  test('prefers the video measure', () => {
    const measured = { start: 0, audio: 1_000.4, video: { period: 1_000.1, agreeing: 3 } }

    expect(cyclePeriod(measured)).toBe(1_000.1)
  })

  test('falls back to the audio measure', () => {
    expect(cyclePeriod({ start: 0, audio: 1_000.4, video: null })).toBe(1_000.4)
  })

  test('is unknown before the period is measured', () => {
    expect(cyclePeriod(null)).toBeNull()
  })
})

describe('cutStart', () => {
  test('is the keyframe at or before the start', () => {
    expect(cutStart(KEYFRAMES, 103)).toBe(100)
  })

  test('is the start itself when no keyframe is known before it', () => {
    expect(cutStart(KEYFRAMES, 90)).toBe(90)
  })
})

describe('linkedEdges', () => {
  test('puts the end one period after the keyframe of a moved start', () => {
    expect(linkedEdges('start', 103, 1_000, KEYFRAMES)).toEqual({ start: 103, end: 1_100 })
  })

  test('puts the start one period before a moved end', () => {
    expect(linkedEdges('end', 1_200, 1_000, KEYFRAMES)).toEqual({ start: 200, end: 1_200 })
  })
})

describe('lengthOff', () => {
  test('measures from the keyframe the start snaps to', () => {
    expect(lengthOff(103, 1_130, 1_000, KEYFRAMES)).toBe(30)
  })
})

describe('isOffPeriod', () => {
  test('lets a second either way pass', () => {
    expect(isOffPeriod(1)).toBe(false)
    expect(isOffPeriod(-1)).toBe(false)
  })

  test('asks about anything further off', () => {
    expect(isOffPeriod(1.2)).toBe(true)
    expect(isOffPeriod(-30)).toBe(true)
  })
})

describe('offText', () => {
  test('says how far off and which way', () => {
    expect(offText(30.4)).toBe('30.4 s longer than the period')
    expect(offText(-2.06)).toBe('2.1 s shorter than the period')
    expect(offText(0.02)).toBe('exactly one period')
  })
})
