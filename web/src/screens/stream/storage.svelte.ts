// What a stream has on disk, read apart from the stream: it adds up every stored fragment, so it
// is read once a minute rather than with each live update.

import { api, errorMessage } from '../../lib/api'
import { onResync } from '../../lib/live.svelte'
import type { StreamStorage } from '../../lib/types'

const REFRESH_MS = 60_000

export class StorageDetail {
  storage = $state<StreamStorage | null>(null)
  error = $state<string | null>(null)

  readonly #path: string

  constructor(streamId: number) {
    this.#path = `/streams/${streamId}/storage`
  }

  async load(): Promise<void> {
    try {
      this.storage = (await api.get<StreamStorage>(this.#path)).items
      this.error = null
    } catch (error) {
      this.error = errorMessage(error, 'What is on disk could not be read.')
    }
  }

  /** Reads now, at each resync and once a minute, until the returned function is called. */
  start(): () => void {
    const stopRefetching = onResync(() => void this.load())
    const timer = setInterval(() => void this.load(), REFRESH_MS)
    void this.load()
    return () => {
      stopRefetching()
      clearInterval(timer)
    }
  }
}
