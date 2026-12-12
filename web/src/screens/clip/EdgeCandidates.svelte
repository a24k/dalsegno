<script lang="ts">
  import { candidateRows, timecode } from '../../lib/editor'
  import type { Edge, EdgeReport } from '../../lib/types'

  let {
    edge,
    report,
    readOnly,
    use,
  }: { edge: Edge; report: EdgeReport; readOnly: boolean; use: (time: number) => void } = $props()

  let rows = $derived(candidateRows(edge, report))
</script>

<h3>Candidates</h3>
<p>
  {rows.length === 1 ? '1 candidate' : `${rows.length} candidates`} found{report.relaxed
    ? ', with detection relaxed'
    : ''}. None is chosen for you.
</p>
{#if rows.length > 0}
  <table>
    <thead>
      <tr>
        <th scope="col">Time</th>
        <th scope="col">Stream time</th>
        <th scope="col">Detail</th>
        {#if !readOnly}
          <th scope="col"><span class="visually-hidden">Actions</span></th>
        {/if}
      </tr>
    </thead>
    <tbody>
      {#each rows as row (row.key)}
        <tr>
          <th scope="row">{timecode(row.time - report.window.start)}</th>
          <td>{row.time.toFixed(3)} s</td>
          <td>{row.detail}</td>
          {#if !readOnly}
            <td>
              <button type="button" onclick={() => use(row.time)}>
                Use<span class="visually-hidden"> {timecode(row.time - report.window.start)}</span>
              </button>
            </td>
          {/if}
        </tr>
      {/each}
    </tbody>
  </table>
{/if}
