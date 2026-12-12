<script lang="ts">
  import { ago, percent } from './format'
  import { isActive, type Job } from './types'

  let { jobs, now, cancel }: { jobs: Job[]; now: number; cancel?: (job: Job) => void } = $props()

  function about(job: Job): string {
    const stream = job.target?.stream
    return typeof stream === 'string' ? stream : ''
  }

  function why(job: Job): string | null {
    return job.state === 'failed' && job.error ? job.error : null
  }

  const columns = $derived(cancel ? 6 : 5)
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
      {@const reason = why(job)}
      <tr class:has-detail={reason !== null}>
        <th scope="row">{job.id} {job.kind}</th>
        <td>{about(job)}</td>
        <td><span class="state" data-state={job.state}>{job.state}</span></td>
        <td>
          {#if job.progress !== null}
            <progress max="1" value={job.progress} aria-label="Job {job.id} progress"></progress>
            {percent(job.progress)}
          {/if}
        </td>
        <td class="when">
          <span>queued {ago(job.created_at, now)}</span>
          {#if job.finished_at !== null}
            <span><span class="visually-hidden">, </span>finished {ago(job.finished_at, now)}</span>
          {/if}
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
      {#if reason !== null}
        <tr class="detail">
          <td colspan={columns}><p class="why">Why: {reason}</p></td>
        </tr>
      {/if}
    {/each}
  </tbody>
</table>

<style>
  /* Each part of the time stays on a line of its own; the hidden comma keeps it one phrase. */
  .when span {
    display: block;
    white-space: nowrap;
  }

  /* A failed job's reason runs under its row, across the whole table. */
  tr.has-detail > :global(*) {
    border-bottom: none;
  }

  .detail td {
    padding-top: 0;
  }

  .why {
    margin: 0;
    color: var(--muted);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  tr.has-detail:hover + .detail,
  tr.has-detail:has(+ .detail:hover) {
    background: var(--surface);
  }
</style>
