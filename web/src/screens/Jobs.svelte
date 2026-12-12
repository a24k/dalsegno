<script lang="ts">
  import { api, ApiError } from '../lib/api'
  import JobTable from '../lib/JobTable.svelte'
  import ListState from '../lib/ListState.svelte'
  import { Clock, LiveList } from '../lib/live-list.svelte'
  import type { Job } from '../lib/types'

  const PAGE = 50

  const jobs = new LiveList<Job>('/jobs', 'job.progress', 'newest-first', PAGE)
  const clock = new Clock()
  let problem = $state<string | null>(null)

  $effect(() => jobs.start())
  $effect(() => clock.start())

  async function cancel(job: Job): Promise<void> {
    problem = null
    try {
      await api.post(`/jobs/${job.id}/cancel`)
      // The live update shows the new state; this covers a page that is not connected.
      await jobs.load()
    } catch (error) {
      problem = error instanceof ApiError ? error.message : 'The job could not be cancelled.'
    }
  }
</script>

<h1>Jobs</h1>

{#if problem}
  <p role="alert">{problem}</p>
{/if}

<section aria-label="Job list">
  <ListState list={jobs} empty="No job has run yet.">
    {#snippet children(items)}
      <JobTable jobs={items} now={clock.now} {cancel} />
      {#if jobs.total !== null && jobs.total > items.length}
        <p class="muted">The newest {items.length} of {jobs.total} jobs.</p>
      {/if}
    {/snippet}
  </ListState>
</section>
