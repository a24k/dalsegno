import { describe, expect, test } from 'vitest'
import { blockers, exportBody, formFromProposal } from './export'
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
  name_taken: false,
}

const CYCLE: ExportProposal = {
  ...PROPOSAL,
  kind: 'cycle',
  poster_seconds: null,
  air: { from: 1, until: 2, passes: false },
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
    expect(exportBody(PROPOSAL, form)).toEqual({ override_air_time: false, publish: true })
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
