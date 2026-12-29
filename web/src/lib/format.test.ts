import { describe, expect, test } from 'vitest'
import {
  ago,
  clock,
  dvrClock,
  gib,
  holes,
  moment,
  percent,
  period,
  timeLeft,
  zoneNames,
} from './format'

// 2026-11-04 13:00 UTC, which is 22:00 in Japan.
const DEADLINE = Date.UTC(2026, 10, 4, 13, 0)
const HOUR = 3_600_000

const ZONE = 'Asia/Tokyo'

describe('moment', () => {
  test('gives the moment in the zone, with its abbreviation or its offset', () => {
    expect(moment(DEADLINE, ZONE)).toBe('11/04 22:00 JST')
    expect(moment(DEADLINE, 'UTC')).toBe('11/04 13:00 UTC')
    expect(moment(DEADLINE, 'Europe/Paris')).toBe('11/04 14:00 CET')
    expect(moment(DEADLINE, 'America/Sao_Paulo')).toBe('11/04 10:00 GMT-3')
  })

  test('follows summer time and writes midnight as 00', () => {
    expect(moment(Date.UTC(2026, 6, 1, 4), 'America/New_York')).toBe('07/01 00:00 EDT')
  })

  test('gives UTC for a zone the browser does not know', () => {
    expect(moment(DEADLINE, 'Mars/Olympus')).toBe('11/04 13:00 UTC')
  })
})

describe('zoneNames', () => {
  test('gives UTC first and once, whether or not the browser lists it', () => {
    expect(zoneNames(['Asia/Tokyo', 'UTC'])).toEqual(['UTC', 'Asia/Tokyo'])
    expect(zoneNames(['Asia/Tokyo'])).toEqual(['UTC', 'Asia/Tokyo'])
  })
})

describe('timeLeft', () => {
  test('says there is no deadline while the version is on air', () => {
    expect(timeLeft(null, DEADLINE, ZONE)).toBe('No deadline while it is on air')
  })

  test('gives whole hours and the deadline', () => {
    expect(timeLeft(DEADLINE, DEADLINE - 48.5 * HOUR, ZONE)).toBe(
      '48 hours left, export by 11/04 22:00 JST',
    )
  })

  test('gives minutes in the last hour', () => {
    expect(timeLeft(DEADLINE, DEADLINE - 0.25 * HOUR, ZONE)).toBe(
      '15 min left, export by 11/04 22:00 JST',
    )
  })

  test('says when the deadline has passed', () => {
    expect(timeLeft(DEADLINE, DEADLINE + 1, ZONE)).toBe('Past the deadline of 11/04 22:00 JST')
  })
})

describe('ago', () => {
  test('uses the largest whole unit', () => {
    expect(ago(null, DEADLINE)).toBe('never')
    expect(ago(DEADLINE - 10_000, DEADLINE)).toBe('just now')
    expect(ago(DEADLINE - 5 * 60_000, DEADLINE)).toBe('5 min ago')
    expect(ago(DEADLINE - 3 * HOUR, DEADLINE)).toBe('3 h ago')
    expect(ago(DEADLINE - 50 * HOUR, DEADLINE)).toBe('2 days ago')
  })
})

describe('numbers', () => {
  test('give a share, a period and holes in words', () => {
    expect(percent(null)).toBeNull()
    expect(percent(0.426)).toBe('43%')
    expect(period(null)).toBe('No period yet')
    expect(holes(12, 0)).toBe('12 to fill, 0 lost')
  })

  test('give a period in hours and minutes with the exact seconds', () => {
    expect(period(42244.8)).toBe('11 h 44 min (42244.8 s)')
    expect(period(7200)).toBe('2 h (7200.0 s)')
    expect(period(1800.04)).toBe('30 min (1800.0 s)')
    expect(period(12.5)).toBe('12.5 s')
  })
})

describe('dvrClock', () => {
  test('gives the deadline of the removed parts, their length and the hours left', () => {
    expect(dvrClock(DEADLINE, DEADLINE - 5.5 * HOUR, 754, ZONE)).toBe(
      "Export the old version's removed parts (0:12:34) by 11/04 22:00 JST (5 hours left)",
    )
  })

  test('gives the minutes left in the last hour', () => {
    expect(dvrClock(DEADLINE, DEADLINE - 20 * 60_000, 754, ZONE)).toBe(
      "Export the old version's removed parts (0:12:34) by 11/04 22:00 JST (20 min left)",
    )
  })

  test('speaks of the old version while nothing says what it lost', () => {
    expect(dvrClock(DEADLINE, DEADLINE - 5.5 * HOUR, null, ZONE)).toBe(
      'Export the old version by 11/04 22:00 JST (5 hours left)',
    )
  })

  test('says so once the deadline has passed', () => {
    expect(dvrClock(DEADLINE, DEADLINE, 754, ZONE)).toBe(
      "The DVR deadline of the old version's removed parts (0:12:34) has passed",
    )
    expect(dvrClock(DEADLINE, DEADLINE, null, ZONE)).toBe('The DVR deadline has passed')
  })

  test('says the deadline binds nothing when the old version lost nothing', () => {
    expect(dvrClock(DEADLINE, DEADLINE - HOUR, 0, ZONE)).toBe(
      'The old version lost nothing that is still to be exported, so its DVR deadline binds nothing',
    )
  })
})

describe('clock', () => {
  test('gives hours, minutes and seconds', () => {
    expect([0, 310, 750, 3725].map(clock)).toEqual(['0:00:00', '0:05:10', '0:12:30', '1:02:05'])
  })

  test('rounds to the second and never goes below zero', () => {
    expect([59.6, -3].map(clock)).toEqual(['0:01:00', '0:00:00'])
  })
})

describe('gib', () => {
  test('reads in GiB, or in MiB below one', () => {
    expect(gib(1.25 * 1024 ** 3)).toBe('1.3 GiB')
    expect(gib(1_806_496)).toBe('2 MiB')
  })
})
