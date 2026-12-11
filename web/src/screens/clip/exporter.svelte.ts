// Everything the export screen shows: what the service proposes for a clip, the form the person
// edits, and the export job that builds it.

import { api, ApiError, errorMessage } from '../../lib/api'
import { exportBody, formFromProposal, type ExportForm } from '../../lib/export'
import { onLive, onResync } from '../../lib/live.svelte'
import { type Clip, type ClipExport, type ExportRequest, type Job } from '../../lib/types'

export class ClipExporter {
  data = $state<ClipExport | null>(null)
  /** The form, set from the proposal on the first read and then left to the person. */
  form = $state<ExportForm | null>(null)
  isMissing = $state(false)
  error = $state<string | null>(null)
  /** Why the export job did not finish. */
  jobProblem = $state<string | null>(null)

  readonly id: number

  constructor(id: number) {
    this.id = id
  }

  get clip(): Clip | null {
    return this.data?.clip ?? null
  }

  /** The export job still waiting or running, if any. */
  get exporting(): Job | null {
    return this.data?.job ?? null
  }

  /** Reads the proposal. The form is filled only the first time. */
  async load(): Promise<void> {
    try {
      const data = (await api.get<ClipExport>(`/clips/${this.id}/export`)).items
      this.data = data
      if (this.form === null && data.proposal !== null) {
        this.form = formFromProposal(data.proposal, data.library)
      }
      this.isMissing = false
      this.error = null
    } catch (error) {
      this.isMissing = error instanceof ApiError && error.status === 404
      this.error = errorMessage(error, 'The export could not be read.')
    }
  }

  /** Sends the form and follows the job it queues. */
  async submit(): Promise<void> {
    const proposal = this.data?.proposal
    if (!proposal || !this.form) {
      return
    }
    await this.post(exportBody(proposal, this.form))
  }

  /** Moves a built clip from the work area into the library. */
  async publishBuilt(): Promise<void> {
    await this.post({ publish: true })
  }

  private async post(body: ExportRequest): Promise<void> {
    this.jobProblem = null
    this.data = await api.post<ClipExport>(`/clips/${this.id}/export`, body)
  }

  /** Looks up the job after an event for it: reads again once it ended, else shows its progress. */
  async follow(jobId: number): Promise<void> {
    try {
      const job = (await api.get<Job>(`/jobs/${jobId}`)).items
      if (job.state === 'queued' || job.state === 'running') {
        this.data = this.data && { ...this.data, job }
        return
      }
      this.jobProblem = job.state === 'succeeded' ? null : (job.error ?? 'The job did not finish.')
    } catch {
      // The job could not be read; the clip is read again below.
    }
    await this.load()
  }

  /** Listens first and then reads, as `ClipEditor.start` does. */
  start(): () => void {
    const stopListening = onLive('job.progress', (data) => {
      const jobId = (data as { id?: number }).id
      if (jobId !== undefined && jobId === this.exporting?.id) {
        void this.follow(jobId)
      }
    })
    const stopRefetching = onResync(() => void this.load())
    void this.load()
    return () => {
      stopListening()
      stopRefetching()
    }
  }
}
