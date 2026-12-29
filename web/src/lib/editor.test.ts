import { describe, expect, test } from 'vitest'
import {
  candidateRows,
  followDecision,
  fromPlayhead,
  nextKeyframe,
  placement,
  playheadStep,
  previousKeyframe,
  savedNotice,
  snapToKeyframe,
  span,
  tileAt,
  timeAtRatio,
  timecode,
  toStreamTime,
  toVideoTime,
  windowTicks,
} from './editor'
import type { EdgeReport, Job } from './types'

const KEYFRAMES = [
  { sq: 12, time: 120 },
  { sq: 10, time: 100 },
  { sq: 11, time: 110 },
]
const WINDOW = { start: 100, end: 140 }

const REPORT: EdgeReport = {
  around: 120,
  window: WINDOW,
  preview_start: 99.5,
  keyframes: KEYFRAMES,
  black: [],
  silence: [],
  starts: [{ keyframe: KEYFRAMES[1], evidence: 'both', interval: { start: 100, end: 101 } }],
  ends: [
    { time: 130.5, edge: 'sound_returns', evidence: 'silence_only' },
    { time: 128, edge: 'region_ends', evidence: 'comparison' },
    { time: 121, edge: 'black_begins', evidence: 'black_only' },
    { time: 122, edge: 'black_ends', evidence: 'black_only' },
  ],
  relaxed: false,
}

describe('snapToKeyframe', () => {
  test('returns the keyframe at or before the time', () => {
    expect(snapToKeyframe(KEYFRAMES, 115)?.sq).toBe(11)
    expect(snapToKeyframe(KEYFRAMES, 120)?.sq).toBe(12)
  })

  test('returns null when every keyframe is later', () => {
    expect(snapToKeyframe(KEYFRAMES, 99)).toBeNull()
  })
})

describe('previousKeyframe and nextKeyframe', () => {
  test('find the neighbours of a time between keyframes', () => {
    expect(previousKeyframe(KEYFRAMES, 115)?.sq).toBe(11)
    expect(nextKeyframe(KEYFRAMES, 115)?.sq).toBe(12)
  })

  test('skip the keyframe the playhead is on', () => {
    expect(previousKeyframe(KEYFRAMES, 110)?.sq).toBe(10)
    expect(nextKeyframe(KEYFRAMES, 110)?.sq).toBe(12)
  })

  test('return null at the ends', () => {
    expect(previousKeyframe(KEYFRAMES, 100)).toBeNull()
    expect(nextKeyframe(KEYFRAMES, 120)).toBeNull()
  })
})

describe('placement', () => {
  test('gives the percentage of the window', () => {
    expect(placement(WINDOW, 110)).toBe(25)
  })

  test('is null outside the window', () => {
    expect(placement(WINDOW, 99)).toBeNull()
    expect(placement(WINDOW, 141)).toBeNull()
  })
})

describe('span', () => {
  test('gives the left edge and width of an interval', () => {
    expect(span(WINDOW, { start: 110, end: 120 })).toEqual({ left: 25, width: 25 })
  })

  test('cuts an interval to the window and drops one outside it', () => {
    expect(span(WINDOW, { start: 90, end: 110 })).toEqual({ left: 0, width: 25 })
    expect(span(WINDOW, { start: 150, end: 160 })).toBeNull()
  })
})

describe('windowTicks', () => {
  test('marks a two-minute window every 10 s and labels every 30 s from its start', () => {
    const marks = windowTicks({ start: 1_140, end: 1_260 })

    expect(marks).toHaveLength(13)
    expect(marks[3]).toEqual({ left: 25, label: '0:30' })
    expect(marks.filter((mark) => mark.label !== null).map((mark) => mark.label)).toEqual([
      '0:00',
      '0:30',
      '1:00',
      '1:30',
      '2:00',
    ])
  })

  test('uses a finer step for a short window and none for an empty one', () => {
    expect(windowTicks({ start: 0, end: 30 }).map((mark) => mark.left)).toEqual([
      0,
      (5 / 30) * 100,
      (10 / 30) * 100,
      50,
      (20 / 30) * 100,
      (25 / 30) * 100,
      100,
    ])
    expect(windowTicks({ start: 10, end: 10 })).toEqual([])
  })
})

describe('tileAt', () => {
  const layout = {
    start: 100,
    interval: 0.5,
    count: 25,
    columns: 10,
    rows: 3,
    tile_width: 160,
    tile_height: 90,
  }

  test('finds the tile at or before a time, row by row', () => {
    expect(tileAt(layout, 100)).toEqual({ x: 0, y: 0, time: 100 })
    expect(tileAt(layout, 100.4)).toEqual({ x: 0, y: 0, time: 100 })
    expect(tileAt(layout, 105.7)).toEqual({ x: 160, y: 90, time: 105.5 })
  })

  test('keeps to the tiles there are', () => {
    expect(tileAt(layout, 90)).toEqual({ x: 0, y: 0, time: 100 })
    expect(tileAt(layout, 200)).toEqual({ x: 640, y: 180, time: 112 })
  })
})

describe('timeAtRatio', () => {
  test('maps a click on the track to stream time and clamps it', () => {
    expect(timeAtRatio(WINDOW, 0.5)).toBe(120)
    expect(timeAtRatio(WINDOW, 2)).toBe(140)
    expect(timeAtRatio(WINDOW, -1)).toBe(100)
  })
})

describe('video time', () => {
  test('converts both ways against the preview start', () => {
    expect(toVideoTime(REPORT, 110)).toBe(10.5)
    expect(toStreamTime(REPORT, 10.5)).toBe(110)
  })
})

describe('timecode', () => {
  test('writes h:mm:ss.sss', () => {
    expect(timecode(3723.4)).toBe('1:02:03.400')
    expect(timecode(0)).toBe('0:00:00.000')
  })

  test('marks a time before the window start', () => {
    expect(timecode(-1.5)).toBe('-0:00:01.500')
  })
})

describe('playheadStep', () => {
  test('moves 0.1 s, or 1 s with Shift, and ignores other keys', () => {
    expect(playheadStep('ArrowRight', false)).toBe(0.1)
    expect(playheadStep('ArrowLeft', true)).toBe(-1)
    expect(playheadStep('a', false)).toBeNull()
  })
})

describe('fromPlayhead', () => {
  test('snaps a start to the keyframe before and keeps an end exact', () => {
    expect(fromPlayhead('start', KEYFRAMES, 115.5)).toBe(110)
    expect(fromPlayhead('end', KEYFRAMES, 115.5)).toBe(115.5)
  })

  test('keeps a start as it is when no keyframe is before', () => {
    expect(fromPlayhead('start', KEYFRAMES, 90)).toBe(90)
  })
})

describe('candidateRows', () => {
  test('describes the starts with their keyframe and evidence', () => {
    expect(candidateRows('start', REPORT)).toEqual([
      { key: 'start-0', time: 100, detail: 'keyframe sq 10, black and silence' },
    ])
  })

  test('describes the ends with their edge and evidence', () => {
    expect(candidateRows('end', REPORT)).toEqual([
      { key: 'end-0', time: 130.5, detail: 'sound returns, silence only' },
      { key: 'end-1', time: 128, detail: 'region ends, comparison only' },
      { key: 'end-2', time: 121, detail: 'black begins, black only' },
      { key: 'end-3', time: 122, detail: 'black ends, black only' },
    ])
  })
})

describe('followDecision', () => {
  const job = (state: Job['state']): Job => ({
    id: 4,
    kind: 'candidates',
    target: { clip: 1 },
    state,
    progress: null,
    error: null,
    created_at: 0,
    started_at: null,
    finished_at: null,
  })

  test('is ready when the answer carries no active job', () => {
    expect(followDecision(false, null)).toBe('ready')
    expect(followDecision(true, job('succeeded'))).toBe('ready')
  })

  test('follows an active job the first time', () => {
    expect(followDecision(false, job('queued'))).toBe('following')
  })

  test('stalls when a job is active again after one succeeded', () => {
    expect(followDecision(true, job('running'))).toBe('stalled')
  })
})

describe('savedNotice', () => {
  test('is plain when the job has nothing to make', () => {
    expect(savedNotice([], false)).toBe('Saved.')
  })

  test('names the edges and the period the job makes', () => {
    expect(savedNotice(['start', 'end'], true)).toBe(
      'Saved. A job is making the preview and candidates of the start and the end around the ' +
        'new time, and measuring the period from the new start. This takes a few minutes.',
    )
  })

  test('names a single edge', () => {
    expect(savedNotice(['end'], false)).toBe(
      'Saved. A job is making the preview and candidates of the end around the new time. ' +
        'This takes a few minutes.',
    )
  })
})
