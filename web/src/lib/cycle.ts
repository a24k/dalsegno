// How a cycle clip keeps one period long: its edges move together, and its length is checked.

import { snapToKeyframe } from './editor'
import type { Edge, Keyframe, MeasuredPeriod } from './types'

/** A cycle more than this far from its period repeats or misses part of it, in seconds. */
export const LENGTH_TOLERANCE_SECONDS = 1

/** The period a cycle should last: the video measure when two cycles agree, else the audio. */
export function cyclePeriod(measured: MeasuredPeriod | null): number | null {
  return measured === null ? null : (measured.video?.period ?? measured.audio)
}

/** Where a cut from `start` really starts: the keyframe at or before it, when one is known. */
export function cutStart(keyframes: readonly Keyframe[], start: number): number {
  return snapToKeyframe(keyframes, start)?.time ?? start
}

/**
 * Both edges after one moves while they are linked. A moved start takes the end one period
 * after its keyframe; a moved end takes the start one period before it.
 */
export function linkedEdges(
  edge: Edge,
  time: number,
  period: number,
  keyframes: readonly Keyframe[],
): Record<Edge, number> {
  return edge === 'start'
    ? { start: time, end: cutStart(keyframes, time) + period }
    : { start: time - period, end: time }
}

/** How much longer than its period a cut is, from the keyframe its start snaps to. */
export function lengthOff(
  start: number,
  end: number,
  period: number,
  keyframes: readonly Keyframe[],
): number {
  return end - cutStart(keyframes, start) - period
}

/** Whether a cut is far enough off its period to ask before exporting it. */
export function isOffPeriod(off: number): boolean {
  return Math.abs(off) > LENGTH_TOLERANCE_SECONDS
}

/** The difference in words, as "0.0 s", "30.4 s longer" or "2.1 s shorter" than the period. */
export function offText(off: number): string {
  const amount = `${Math.abs(off).toFixed(1)} s`
  if (amount === '0.0 s') {
    return 'exactly one period'
  }
  return off > 0 ? `${amount} longer than the period` : `${amount} shorter than the period`
}
