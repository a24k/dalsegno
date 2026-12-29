// Words and numbers for the screens. Times are in the time zone the service is set to, as the
// notifications give them (docs/design/api.md), and not in the browser's.

const MINUTE_MS = 60_000
const HOUR_MS = 60 * MINUTE_MS
const DAY_MS = 24 * HOUR_MS

/** The zone until the service names one. */
export const DEFAULT_ZONE = 'UTC'
/** Each locale abbreviates only the zones of its own places, so several are asked in turn. */
const ABBREVIATING_LOCALES = ['en-US', 'en-GB', 'en-AU', 'en-IN', 'ja']

function partsOf(
  ms: number,
  locale: string,
  options: Intl.DateTimeFormatOptions,
): Record<string, string> {
  const parts = new Intl.DateTimeFormat(locale, options).formatToParts(ms)
  return Object.fromEntries(parts.map((part) => [part.type, part.value]))
}

/** The zone's abbreviation at a moment, or its offset, such as `GMT-3`, when it has none. */
function abbreviation(ms: number, timeZone: string): string {
  const names = ABBREVIATING_LOCALES.map(
    (locale) => partsOf(ms, locale, { timeZone, timeZoneName: 'short' }).timeZoneName,
  )
  return names.find((name) => !/^GMT[+-]/.test(name)) ?? names[0]
}

/**
 * The zones to suggest, UTC first and each once: some browsers list UTC themselves and others
 * leave it out.
 */
export function zoneNames(listed = Intl.supportedValuesOf('timeZone')): string[] {
  return [...new Set([DEFAULT_ZONE, ...listed])]
}

function isKnownZone(zone: string): boolean {
  try {
    new Intl.DateTimeFormat('en-GB', { timeZone: zone })
    return true
  } catch {
    return false
  }
}

/**
 * A moment in the service's time zone, such as `11/04 22:00 JST`. A zone this browser does not
 * know gives UTC, which the label says.
 */
export function moment(ms: number, zone: string): string {
  const timeZone = isKnownZone(zone) ? zone : DEFAULT_ZONE
  const parts = partsOf(ms, 'en-GB', {
    timeZone,
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  })
  return `${parts.month}/${parts.day} ${parts.hour}:${parts.minute} ${abbreviation(ms, timeZone)}`
}

/** A time left in minutes below an hour, else in whole hours. */
function amountLeft(left: number): string {
  return left < HOUR_MS
    ? `${Math.max(1, Math.floor(left / MINUTE_MS))} min`
    : `${Math.floor(left / HOUR_MS)} hours`
}

/**
 * The time left to export a change (D-23). A change with no deadline belongs to a version
 * still on air, whose sections come round again.
 */
export function timeLeft(deadline: number | null, now: number, zone: string): string {
  if (deadline === null) {
    return 'No deadline while it is on air'
  }
  const left = deadline - now
  if (left <= 0) {
    return `Past the deadline of ${moment(deadline, zone)}`
  }
  return `${amountLeft(left)} left, export by ${moment(deadline, zone)}`
}

/**
 * The DVR clock of a change that is still open, as its screen words it (D-23). The deadline
 * binds only what the old version lost and is not exported: `removed` is how long that is, in
 * seconds, or `null`
 * while the change has no comparison to say.
 */
export function dvrClock(
  deadline: number,
  now: number,
  removed: number | null,
  zone: string,
): string {
  if (removed !== null && removed <= 0) {
    return 'The old version lost nothing that is still to be exported, so its DVR deadline binds nothing'
  }
  const what =
    removed === null ? 'the old version' : `the old version's removed parts (${clock(removed)})`
  const left = deadline - now
  if (left <= 0) {
    return removed === null
      ? 'The DVR deadline has passed'
      : `The DVR deadline of ${what} has passed`
  }
  return `Export ${what} by ${moment(deadline, zone)} (${amountLeft(left)} left)`
}

/** A span of stream time as `h:mm:ss`. */
export function clock(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds))
  const hours = Math.floor(whole / 3600)
  const minutes = Math.floor((whole % 3600) / 60)
  const rest = whole % 60
  return `${hours}:${String(minutes).padStart(2, '0')}:${String(rest).padStart(2, '0')}`
}

/** How long ago something happened, in the largest whole unit. */
export function ago(ms: number | null, now: number): string {
  if (ms === null) {
    return 'never'
  }
  const elapsed = Math.max(0, now - ms)
  if (elapsed < MINUTE_MS) {
    return 'just now'
  }
  if (elapsed < HOUR_MS) {
    return `${Math.floor(elapsed / MINUTE_MS)} min ago`
  }
  if (elapsed < DAY_MS) {
    return `${Math.floor(elapsed / HOUR_MS)} h ago`
  }
  return `${Math.floor(elapsed / DAY_MS)} days ago`
}

/** A share done as a whole percentage, or null before a job reports any. */
export function percent(progress: number | null): string | null {
  return progress === null ? null : `${Math.round(progress * 100)}%`
}

/** A loop period in hours and minutes with the exact seconds, or that none is known yet. */
export function period(seconds: number | null): string {
  if (seconds === null) {
    return 'No period yet'
  }
  const exact = `${seconds.toFixed(1)} s`
  const minutes = Math.round(seconds / 60)
  if (minutes < 1) {
    return exact
  }
  const hours = Math.floor(minutes / 60)
  const rest = minutes % 60
  const rounded = hours === 0 ? `${rest} min` : rest === 0 ? `${hours} h` : `${hours} h ${rest} min`
  return `${rounded} (${exact})`
}

/** A stream's holes, as `dalsegno status` gives them. */
export function holes(open: number, lost: number): string {
  return `${open} to fill, ${lost} lost`
}

const GIB = 1024 ** 3
const MIB = 1024 ** 2

/** A size in GiB to one decimal, or in whole MiB below a GiB. */
export function gib(bytes: number): string {
  return bytes < GIB ? `${Math.round(bytes / MIB)} MiB` : `${(bytes / GIB).toFixed(1)} GiB`
}
