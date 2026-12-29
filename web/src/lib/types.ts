// The objects the API lists, as docs/design/api.md and crates/server/src/api.rs give them.
// Times are milliseconds since the Unix epoch.

export interface Stream {
  id: number
  video_id: string
  title: string
  state: 'registered' | 'backfilling' | 'recording' | 'paused' | 'error' | 'ended'
  state_reason: string | null
  period: number | null
  /** Seconds. */
  fragment_len: number
  follow_sq: number | null
  last_fetch_at: number | null
  open_fragments: number
  lost_fragments: number
  program_id: number | null
}

/** A number of fragments and their size. */
export interface Stored {
  fragments: number
  bytes: number
}

/** Where a stored fragment starts: stream seconds, and the wall clock once it is known. */
export interface Moment {
  sq: number
  time: number
  at: number | null
}

/** One track on disk. `held`, `recent` and `removable` add up to `total`. */
export interface TrackStorage {
  itag: number
  kind: 'audio' | 'video' | 'other'
  format: string | null
  first: Moment | null
  last: Moment | null
  total: Stored
  /** Kept by a version, or by a change or clip that is open or was until lately. */
  held: Stored
  /** Kept only because audio is kept for its first days. */
  recent: Stored
  /** What the next sweep may remove. */
  removable: Stored
}

/** What `GET /streams/{id}/storage` answers. */
export interface StreamStorage {
  total: Stored
  tracks: TrackStorage[]
}

/** What a sweep left of one track. `held` and `unheld` add up to all of it. */
export interface TrackHistory {
  itag: number
  held: Stored
  /** The part of `held` that only versions keep. */
  version_only: Stored
  /** Under no hold, so a later sweep may remove it. */
  unheld: Stored
}

/** One item of `GET /streams/{id}/storage/samples`: a sweep, and what it left of the stream. */
export interface StorageSample {
  at: number
  /** Bytes free on the data volume after the sweep. */
  free: number | null
  /** What the sweep removed, of every stream. */
  removed: Stored
  tracks: TrackHistory[]
}

/** A program, the thing a stream loops through. */
export interface Program {
  id: number
  short_name: string
  channel_id: number | null
  name_template: string
  addition_suffix: string
  artist: string | null
  content_date: string | null
  description: string | null
  audio_language: string | null
  output_dir: string
  stream_ids: number[]
}

/** One version of a program seen on a stream. Times are stream seconds, except `first_seen_at`. */
export interface Version {
  id: number
  stream_id: number
  period_audio: number
  period_video: number | null
  anchor_time: number
  first_seen_at: number
  on_air_from: number
  on_air_until: number | null
  last_cycle_start: number | null
}

/** Material of a program that is known and stored; analysis masks it from M7. */
export interface KnownClip {
  id: number
  name: string
  duration: number
  feature: string
}

/** What `POST /streams` answers: the new stream and what the probe found. */
export interface AddedStream {
  stream: Stream
  probe: Record<string, unknown>
}

export interface Change {
  id: number
  program_id: number
  stream_id: number
  state: 'provisional' | 'confirmed' | 'dismissed'
  detected_at: number
  dvr_deadline_at: number | null
  start_time: number | null
  old_version_id: number | null
  new_version_id: number | null
  /** Whether every part it added, or lost when it added none, has been exported. */
  exported: boolean
}

/** What a change's regions are classed as. */
export type RegionClass = 'existing' | 'new' | 'revival' | 'known' | 'deleted' | 'no_data'

/** How much of a new region's first airing is stored as video. */
export type VideoStored = 'stored' | 'partial' | 'missing'

/** Why a new region has no place in the latest cycle. */
export type Unplaced = 'reshaped' | 'other_stream' | 'not_followed' | 'no_new_version'

/** Where a new region lies in the latest cycle of the version on air, in stream seconds. */
export type Latest =
  | { state: 'placed'; start: number; end: number; version: number; changed_inside: boolean }
  | { state: 'unplaced'; reason: Unplaced }

/**
 * A region of a change, as `GET /changes/{id}` lists it. A new or returning region says where it
 * stands, and these and deleted ones whether a clip holds them.
 */
export interface Region {
  id: number
  class: RegionClass
  start: number
  end: number
  match_start: number | null
  match_version: number | null
  exported?: boolean
  video?: VideoStored
  first_airing_in_dvr?: boolean | null
  latest?: Latest
}

export type ClipKind = 'cycle' | 'addition'

/** A clip, from the moment its regions are chosen until it is exported. */
export interface Clip {
  id: number
  state: 'draft' | 'exported'
  kind: ClipKind
  change_id: number | null
  version_id: number | null
  stream_id: number
  start: number | null
  end: number | null
  name: string | null
  duration: number | null
  output_path: string | null
  plex_status: 'none' | 'requested' | 'confirmed' | 'failed'
}

/** A change with its regions and the clips made from it. */
export interface ChangeDetail extends Change {
  regions: Region[]
  clips: Clip[]
}

/** A region on one bar of the version strip. Times are stream seconds. */
export interface BarRegion {
  id: number
  class: RegionClass
  start: number
  end: number
  match_start: number | null
  video_boundaries: number[]
}

/** One version of a change, from the start of its cycle. */
export interface Bar {
  version_id: number
  start: number
  period: number
  regions: BarRegion[]
}

/** One automatic check of a change. */
export interface SelfCheck {
  name: string
  expected: number
  actual: number
  tolerance: number
  passed: boolean
}

/** Both versions of a change, as `GET /changes/{id}/diff` gives them. */
export interface Comparison {
  change_id: number
  state: Change['state']
  old: Bar | null
  new: Bar | null
  checks: SelfCheck[]
}

export interface Job {
  id: number
  kind: string
  target: Record<string, unknown> | null
  state: 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled'
  progress: number | null
  error: string | null
  created_at: number
  started_at: number | null
  finished_at: number | null
}

/** Streams that can be started, as the service allows it. */
export function canStart(stream: Stream): boolean {
  return stream.state === 'registered' || stream.state === 'paused' || stream.state === 'error'
}

/** Streams that can be stopped. */
export function canStop(stream: Stream): boolean {
  return stream.state === 'backfilling' || stream.state === 'recording' || stream.state === 'error'
}

/** Changes that still ask something of the operator. */
export function isOpen(change: Change): boolean {
  return change.state === 'provisional' || change.state === 'confirmed'
}

/** Jobs that can still be cancelled. */
export function isActive(job: Job): boolean {
  return job.state === 'queued' || job.state === 'running'
}

/** Open changes as the dashboard groups them. */
export interface Waiting {
  /** Still to be exported: the nearest deadline first, then those with none. */
  pending: Change[]
  /** How many were left out because their deadline has passed. */
  missed: number
}

/**
 * Picks the changes that wait for the operator. One that is exported waits for nothing. One past
 * its DVR deadline (D-23) is left to the history, unless it is not confirmed yet.
 */
export function waiting(changes: readonly Change[], now: number): Waiting {
  const open = changes.filter((change) => isOpen(change) && !change.exported)
  const isMissed = (change: Change) =>
    change.state === 'confirmed' && change.dvr_deadline_at !== null && change.dvr_deadline_at <= now
  const soonest = (change: Change) => change.dvr_deadline_at ?? Number.POSITIVE_INFINITY
  return {
    pending: open.filter((change) => !isMissed(change)).sort((a, b) => soonest(a) - soonest(b)),
    missed: open.filter(isMissed).length,
  }
}

/** A stretch of stream time, in seconds. */
export interface Interval {
  start: number
  end: number
}

/** A fragment start, which is a keyframe. */
export interface Keyframe {
  sq: number
  time: number
}

/** What a boundary candidate rests on. */
export type Evidence = 'both' | 'black_only' | 'silence_only' | 'comparison'

/** A keyframe a cut can start from. */
export interface StartCandidate {
  keyframe: Keyframe
  evidence: Evidence
  interval: Interval
}

/** What happens at a time a cut can end at. */
export type EndEdge =
  'sound_stops' | 'sound_returns' | 'black_begins' | 'black_ends' | 'region_ends'

/** A time a cut can end at. */
export interface EndCandidate {
  time: number
  edge: EndEdge
  evidence: Evidence
}

/** What the candidates job found around one edge of a clip. Times are stream seconds. */
export interface EdgeReport {
  around: number
  /** The stream time the preview and the sheet cover. */
  window: Interval
  /** The stream time of the preview's first frame. */
  preview_start: number
  keyframes: Keyframe[]
  black: Interval[]
  silence: Interval[]
  starts: StartCandidate[]
  ends: EndCandidate[]
  relaxed: boolean
  /** How the thumbnails sit in the sheet image; absent or null for a report made before it. */
  sprite?: SpriteLayout | null
}

/** Tile `i` of an edge's sprite shows the video at `start + i * interval`, row by row. */
export interface SpriteLayout {
  start: number
  interval: number
  count: number
  columns: number
  rows: number
  tile_width: number
  tile_height: number
}

/** The period of a cycle clip as measured from black at its start. */
export interface RefinedPeriod {
  period: number
  agreeing: number
}

export interface MeasuredPeriod {
  start: number
  audio: number
  video: RefinedPeriod | null
}

/** What `GET /clips/{id}/candidates` answers, with the job when it is still being found. */
export interface ClipCandidates {
  clip: Clip
  start: EdgeReport | null
  end: EdgeReport | null
  period: MeasuredPeriod | null
  job: Job | null
}

export type Edge = 'start' | 'end'

/** What a cycle cut from a version says about the time that version was on air. */
export interface AirCheck {
  from: number
  until: number | null
  passes: boolean
}

export type ProposalKind = 'first_cycle' | 'cycle' | 'addition'

/** Whether the disk has room for an export, in bytes. `needed` leaves out the reserve. */
export interface SpaceCheck {
  needed: number
  free: number
  /** Kept free for recording, which must never wait on an export. */
  reserve: number
  enough: boolean
}

/** What the service proposes to name and tag a draft clip with. Times are stream seconds. */
export interface ExportProposal {
  kind: ProposalKind
  name: string
  title: string
  artist: string
  date: string
  description: string
  poster_seconds: number | null
  start: number
  duration: number
  /** Unix seconds of the moment the name refers to. */
  named_at: number
  air: AirCheck | null
  /** The period a cycle should last, in seconds; null for an addition. */
  period: number | null
  space: SpaceCheck
  name_taken: boolean
}

/** What `GET /clips/{id}/export` answers. */
export interface ClipExport {
  clip: Clip
  /** Built, but still in the work area and not yet in the library. */
  built_only: boolean
  proposal: ExportProposal | null
  job: Job | null
  library: boolean
  plex: boolean
}

/** The body of `POST /clips/{id}/export`; every field is optional. */
export interface ExportRequest {
  name?: string
  artist?: string
  date?: string
  description?: string
  poster_seconds?: number
  override_air_time?: boolean
  accept_length?: boolean
  publish?: boolean
}
