// Pure helpers of the export screen: the form, the request it makes and what blocks it.

import { isOffPeriod } from './cycle'
import type { ExportProposal, ExportRequest, SpaceCheck } from './types'

/** What the person edits before a clip is exported. */
export interface ExportForm {
  name: string
  artist: string
  date: string
  description: string
  posterSeconds: number | null
  overrideAirTime: boolean
  acceptLength: boolean
  publish: boolean
}

/** The form as the proposal fills it; the clip is published when a library is set. */
export function formFromProposal(proposal: ExportProposal, library: boolean): ExportForm {
  return {
    name: proposal.name,
    artist: proposal.artist,
    date: proposal.date,
    description: proposal.description,
    posterSeconds: proposal.poster_seconds,
    overrideAirTime: false,
    acceptLength: false,
    publish: library,
  }
}

/** Whether the name is still the one proposed. */
function isNameUnchanged(proposal: ExportProposal, form: ExportForm): boolean {
  return form.name.trim() === proposal.name
}

const GIB = 1024 ** 3

const MIB = 1024 ** 2

/** A size in GiB to one decimal, or in whole MiB below a GiB. */
export function gib(bytes: number): string {
  return bytes < GIB ? `${Math.round(bytes / MIB)} MiB` : `${(bytes / GIB).toFixed(1)} GiB`
}

/** What an export needs against what is free, in words. */
export function spaceText(space: SpaceCheck): string {
  return `needs about ${gib(space.needed)} and keeps ${gib(space.reserve)} for recording, with ${gib(space.free)} free`
}

/** How much longer than its period a cycle is; none for an addition or an unknown period. */
export function proposalOff(proposal: ExportProposal): number | null {
  return proposal.period === null ? null : proposal.duration - proposal.period
}

/** Whether a cycle is far enough off its period that the person must accept its length. */
export function needsLengthAccepted(proposal: ExportProposal): boolean {
  const off = proposalOff(proposal)
  return off !== null && isOffPeriod(off)
}

/** The request for a form: only the text that differs from the proposal, and the flags. */
export function exportBody(proposal: ExportProposal, form: ExportForm): ExportRequest {
  const body: ExportRequest = {
    override_air_time: form.overrideAirTime,
    accept_length: form.acceptLength,
    publish: form.publish,
  }
  if (!isNameUnchanged(proposal, form)) {
    body.name = form.name.trim()
  }
  if (form.artist !== proposal.artist) {
    body.artist = form.artist
  }
  if (form.date !== proposal.date) {
    body.date = form.date
  }
  if (form.description !== proposal.description) {
    body.description = form.description
  }
  const isPosterChanged = form.posterSeconds !== proposal.poster_seconds
  if (proposal.kind === 'addition' && isPosterChanged && form.posterSeconds !== null) {
    body.poster_seconds = form.posterSeconds
  }
  return body
}

/** Why the Export button is disabled, in words; empty when nothing blocks it. */
export function blockers(proposal: ExportProposal, form: ExportForm, library: boolean): string[] {
  const reasons: string[] = []
  if (form.name.trim() === '') {
    reasons.push('The name is empty.')
  } else if (proposal.name_taken && isNameUnchanged(proposal, form)) {
    reasons.push('A clip with this name already exists. Change the name.')
  }
  if (proposal.air !== null && !proposal.air.passes && !form.overrideAirTime) {
    reasons.push('The cut leaves the time its version was on air. Tick "Export anyway".')
  }
  if (needsLengthAccepted(proposal) && !form.acceptLength) {
    reasons.push('The cycle is not one period long. Tick "Export this length".')
  }
  if (!proposal.space.enough) {
    reasons.push(
      `The disk is short of room: ${spaceText(proposal.space)}. Free some space and reload.`,
    )
  }
  if (form.publish && !library) {
    reasons.push('No library is set, so the clip cannot be moved into it.')
  }
  return reasons
}
