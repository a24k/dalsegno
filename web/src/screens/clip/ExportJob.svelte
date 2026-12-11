<script lang="ts">
  import { percent } from '../../lib/format'
  import type { Job } from '../../lib/types'

  let { job, problem }: { job: Job | null; problem: string | null } = $props()
</script>

{#if problem !== null}
  <p role="alert">The export failed: {problem}</p>
{/if}
{#if job !== null}
  <p role="status">
    Exporting… job {job.id} is {job.state}
    {#if job.progress !== null}
      <progress max="1" value={job.progress} aria-label="Export progress"></progress>
      {percent(job.progress)}
    {/if}
  </p>
{/if}
