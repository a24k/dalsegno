<script lang="ts">
  import { ago, percent } from './format'
  import { isActive, type Job } from './types'

  let { jobs, now, cancel }: { jobs: Job[]; now: number; cancel?: (job: Job) => void } = $props()

  function about(job: Job): string {
    const stream = job.target?.stream
    return typeof stream === 'string' ? stream : ''
  }
</script>

<table>
  <thead>
    <tr>
      <th scope="col">Job</th>
      <th scope="col">About</th>
      <th scope="col">State</th>
      <th scope="col">Progress</th>
      <th scope="col">When</th>
      {#if cancel}
        <th scope="col"><span class="visually-hidden">Actions</span></th>
      {/if}
    </tr>
  </thead>
  <tbody>
    {#each jobs as job (job.id)}
      <tr>
        <th scope="row">{job.id} {job.kind}</th>
        <td>{about(job)}</td>
        <td>
          <span class="state" data-state={job.state}>{job.state}</span>
          {#if job.state === 'failed' && job.error}
            <p class="why">Why: {job.error}</p>
          {/if}
        </td>
        <td>
          {#if job.progress !== null}
            <progress max="1" value={job.progress} aria-label="Job {job.id} progress"></progress>
            {percent(job.progress)}
          {/if}
        </td>
        <td>
          {job.finished_at === null
            ? `queued ${ago(job.created_at, now)}`
            : `queued ${ago(job.created_at, now)}, finished ${ago(job.finished_at, now)}`}
        </td>
        {#if cancel}
          <td>
            {#if isActive(job)}
              <button type="button" class="danger" onclick={() => cancel(job)}>
                Cancel<span class="visually-hidden"> job {job.id}</span>
              </button>
            {/if}
          </td>
        {/if}
      </tr>
    {/each}
  </tbody>
</table>
