// What each sweep left of a stream, which changes only when another sweep ends.

import { api, errorMessage } from '../../lib/api'
import { pointOf, type Point } from '../../lib/disk-history'
import { onLive, onResync } from '../../lib/live.svelte'
import type { Job, StorageSample } from '../../lib/types'

/** The most the API gives at once. */
const SHOWN = 200

export class DiskHistoryDetail {
  /** The latest sweeps, oldest first, or null until they are read. */
  points = $state.raw<Point[] | null>(null)
  /** How many sweeps are stored. */
  total = $state(0)
  error = $state<string | null>(null)

  readonly #path: string

  constructor(streamId: number) {
    this.#path = `/streams/${streamId}/storage/samples?limit=${SHOWN}`
  }

  async load(): Promise<void> {
    try {
      const page = await api.get<StorageSample[]>(this.#path)
      this.points = page.items.map(pointOf).reverse()
      this.total = page.meta?.total ?? page.items.length
      this.error = null
    } catch (error) {
      this.error = errorMessage(error, 'The use of disk over time could not be read.')
    }
  }

  /** Reads now, at each resync and after each sweep, until the returned function is called. */
  start(): () => void {
    const stopRefetching = onResync(() => void this.load())
    const stopListening = onLive('job.progress', (data) => {
      const job = data as Job
      if (job.kind === 'sweep' && job.state === 'succeeded') {
        void this.load()
      }
    })
    void this.load()
    return () => {
      stopRefetching()
      stopListening()
    }
  }
}
