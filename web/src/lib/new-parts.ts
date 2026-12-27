// The new parts of a change as they stand now: what of their first airing is stored, and where
// they lie in the latest cycle of the version on air (#76, #77, #78).

import type { Region, Unplaced } from './types'

/** The regions of a change whose video may never have been exported, in time order. */
export function newParts(regions: readonly Region[]): Region[] {
  return regions.filter((region) => region.class === 'new' || region.class === 'revival')
}

/**
 * How long the parts are that the old version lost and no clip holds, in seconds: what the DVR
 * deadline binds (D-23). `null` while the change has no comparison to say.
 */
export function removedSeconds(regions: readonly Region[]): number | null {
  if (regions.length === 0) {
    return null
  }
  return regions
    .filter((region) => region.class === 'deleted' && !region.exported)
    .reduce((total, region) => total + (region.end - region.start), 0)
}

/** Whether any new part still loops in the version on air, which has no deadline. */
export function isStillOnAir(regions: readonly Region[]): boolean {
  return newParts(regions).some((region) => region.latest?.state === 'placed')
}

export function videoText(region: Region): string {
  switch (region.video) {
    case 'stored':
      return 'Video of the first airing is stored'
    case 'partial':
      return 'Video of the first airing is partly stored'
    default:
      return 'Video of the first airing is not stored'
  }
}

/** Whether the first airing can no longer give the clip: not stored, and out of the DVR. */
export function isFirstAiringGone(region: Region): boolean {
  return region.video !== 'stored' && region.first_airing_in_dvr === false
}

export function dvrText(region: Region): string {
  if (region.first_airing_in_dvr === true) {
    return 'The first airing is still in the DVR'
  }
  if (region.first_airing_in_dvr === false) {
    return 'The first airing has left the DVR'
  }
  return 'The first airing cannot be dated yet'
}

const REASONS: Record<Unplaced, string> = {
  reshaped: 'A later change removed its start or its end, so make it by hand',
  other_stream: 'The version on air is on another stream',
  not_followed: 'The stream has not been followed, so nothing says where it is now',
  no_new_version: 'The change made no new version',
}

/** Why a new part has no place in the latest cycle. */
export function unplacedText(reason: Unplaced): string {
  return REASONS[reason]
}

/**
 * What to say when a later change put something inside a part or took something out, with how
 * much longer or shorter it is now; nothing when it came through whole.
 */
export function changedInsideText(region: Region): string | null {
  const latest = region.latest
  if (latest?.state !== 'placed' || !latest.changed_inside) {
    return null
  }
  const difference = latest.end - latest.start - (region.end - region.start)
  if (Math.abs(difference) <= LENGTH_TOLERANCE_SECONDS) {
    return 'A later change altered its inside, so check the clip in the boundary editor'
  }
  const sign = difference < 0 ? '−' : '+'
  return (
    `A later change altered its inside (${sign}${Math.abs(difference).toFixed(1)} s), ` +
    'so check the clip in the boundary editor'
  )
}

/**
 * A length change within this is the edges' own uncertainty, not a change, so it is not shown.
 * It matches the edge tolerance of the lineage carry.
 */
const LENGTH_TOLERANCE_SECONDS = 3

/** The body of `POST /clips` for a new part cut from the latest cycle. */
export function latestClipBody(
  changeId: number,
  latest: { start: number; end: number },
): Record<string, unknown> {
  return { change: changeId, kind: 'addition', start: latest.start, end: latest.end }
}
