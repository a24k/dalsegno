import { describe, expect, test } from 'vitest'
import {
  blockers,
  gib,
  spaceText,
  exportBody,
  formFromProposal,
  needsLengthAccepted,
  proposalOff,
} from './export'
import type { ExportProposal } from './types'

const PROPOSAL: ExportProposal = {
  kind: 'addition',
  name: 'Example TV 20261201-2138 added (2026)',
  title: 'Example TV 20261201-2138 added',
  artist: 'Example TV',
  date: '2026-01-01',
  description: 'Only the part added to the loop.',
  poster_seconds: 90,
  start: 15600295.8,
  duration: 2611.3,
  named_at: 1796128710,
  air: null,
  period: null,
  space: { needed: 2 * 1024 ** 3, free: 100 * 1024 ** 3, reserve: 10 * 1024 ** 3, enough: true },
  name_taken: false,
}

const CYCLE: ExportProposal = {
  ...PROPOSAL,
  kind: 'cycle',
  poster_seconds: null,
  air: { from: 1, until: 2, passes: false },
  period: 2611.3,
}

describe('formFromProposal', () => {
  test('copies the proposal and publishes when a library is set', () => {
    expect(formFromProposal(PROPOSAL, true)).toEqual({
      name: PROPOSAL.name,
      artist: 'Example TV',
      date: '2026-01-01',
      description: PROPOSAL.description,
      posterSeconds: 90,
      overrideAirTime: false,
      acceptLength: false,
      publish: true,
    })
  })

  test('does not publish without a library', () => {
    expect(formFromProposal(PROPOSAL, false).publish).toBe(false)
  })
})

describe('exportBody', () => {
  test('sends only the flags when nothing changed', () => {
    const form = formFromProposal(PROPOSAL, true)
    expect(exportBody(PROPOSAL, form)).toEqual({
      override_air_time: false,
      accept_length: false,
      publish: true,
    })
  })

  test('sends the text fields that differ', () => {
    const form = {
      ...formFromProposal(PROPOSAL, true),
      name: ' New name ',
      artist: 'Other',
      date: '2026-02-02',
      description: 'Changed',
    }
    expect(exportBody(PROPOSAL, form)).toEqual({
      name: 'New name',
      artist: 'Other',
      date: '2026-02-02',
      description: 'Changed',
      override_air_time: false,
      accept_length: false,
      publish: true,
    })
  })

  test('compares the name trimmed', () => {
    const form = { ...formFromProposal(PROPOSAL, true), name: `  ${PROPOSAL.name} ` }
    expect(exportBody(PROPOSAL, form).name).toBeUndefined()
  })

  test('sends the poster time of an addition when it differs', () => {
    const form = { ...formFromProposal(PROPOSAL, true), posterSeconds: 12.5 }
    expect(exportBody(PROPOSAL, form).poster_seconds).toBe(12.5)
  })

  test('leaves out the poster time of a cycle', () => {
    const form = { ...formFromProposal(CYCLE, true), posterSeconds: 12.5 }
    expect(exportBody(CYCLE, form).poster_seconds).toBeUndefined()
  })

  test('sends the override and the publish flag as set', () => {
    const form = { ...formFromProposal(CYCLE, false), overrideAirTime: true }
    expect(exportBody(CYCLE, form)).toMatchObject({ override_air_time: true, publish: false })
  })
})

describe('blockers', () => {
  test('is empty for the proposal with a library', () => {
    expect(blockers(PROPOSAL, formFromProposal(PROPOSAL, true), true)).toEqual([])
  })

  test('names an empty name', () => {
    const form = { ...formFromProposal(PROPOSAL, true), name: '  ' }
    expect(blockers(PROPOSAL, form, true)).toHaveLength(1)
  })

  test('names a taken name only while it is unchanged', () => {
    const taken = { ...PROPOSAL, name_taken: true }
    const form = formFromProposal(taken, true)
    expect(blockers(taken, form, true)).toHaveLength(1)
    expect(blockers(taken, { ...form, name: 'Another' }, true)).toEqual([])
  })

  test('blocks a cycle off air until the override is ticked', () => {
    const form = formFromProposal(CYCLE, true)
    expect(blockers(CYCLE, form, true)).toHaveLength(1)
    expect(blockers(CYCLE, { ...form, overrideAirTime: true }, true)).toEqual([])
  })

  test('does not block a cycle that passes', () => {
    const passing = { ...CYCLE, air: { from: 1, until: null, passes: true } }
    expect(blockers(passing, formFromProposal(passing, true), true)).toEqual([])
  })

  test('blocks publishing without a library', () => {
    const form = { ...formFromProposal(PROPOSAL, true), publish: true }
    expect(blockers(PROPOSAL, form, false)).toHaveLength(1)
    expect(blockers(PROPOSAL, { ...form, publish: false }, false)).toEqual([])
  })
})

describe('the length of a cycle', () => {
  const LONG: ExportProposal = { ...CYCLE, air: null, period: 2581.3 }

  test('is measured against its period', () => {
    expect(proposalOff(LONG)).toBeCloseTo(30)
    expect(proposalOff(PROPOSAL)).toBeNull()
  })

  test('must be accepted when it is off the period', () => {
    const form = formFromProposal(LONG, true)

    expect(needsLengthAccepted(LONG)).toBe(true)
    expect(blockers(LONG, form, true)).toEqual([
      'The cycle is not one period long. Tick "Export this length".',
    ])
    expect(blockers(LONG, { ...form, acceptLength: true }, true)).toEqual([])
  })

  test('passes when it is one period long', () => {
    expect(needsLengthAccepted(CYCLE)).toBe(false)
  })
})

describe('disk space', () => {
  const SHORT: ExportProposal = {
    ...PROPOSAL,
    space: { needed: 50 * 1024 ** 3, free: 40 * 1024 ** 3, reserve: 10 * 1024 ** 3, enough: false },
  }

  test('reads in GiB', () => {
    expect(gib(1.25 * 1024 ** 3)).toBe('1.3 GiB')
    expect(gib(1_806_496)).toBe('2 MiB')
    expect(spaceText(SHORT.space)).toBe(
      'needs about 50.0 GiB and keeps 10.0 GiB for recording, with 40.0 GiB free',
    )
  })

  test('blocks an export the disk has no room for', () => {
    expect(blockers(SHORT, formFromProposal(SHORT, true), true)).toEqual([
      'The disk is short of room: needs about 50.0 GiB and keeps 10.0 GiB for recording, with 40.0 GiB free. Free some space and reload.',
    ])
  })
})
