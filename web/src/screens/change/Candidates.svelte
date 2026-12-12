<script lang="ts">
  import { api } from '../../lib/api'
  import type { Feedback } from '../../lib/feedback.svelte'
  import { clock } from '../../lib/format'
  import { clipBody, type Candidate } from '../../lib/selection'

  let {
    changeId,
    candidates,
    feedback,
    made,
  }: { changeId: number; candidates: Candidate[]; feedback: Feedback; made: () => void } = $props()

  function make(candidate: Candidate): void {
    const body = clipBody(changeId, candidate.kind, candidate.versionId, candidate)
    void feedback.run(
      async () => {
        await api.post('/clips', body)
        made()
      },
      'The clip is made.',
      'The clip could not be made.',
    )
  }
</script>

<section aria-labelledby="candidates-heading">
  <h2 id="candidates-heading">Suggested clips</h2>
  {#if candidates.length === 0}
    <p>No clip is suggested for this change.</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th scope="col">Clip</th>
          <th scope="col">Kind</th>
          <th scope="col">Length</th>
          <th scope="col"><span class="visually-hidden">Actions</span></th>
        </tr>
      </thead>
      <tbody>
        {#each candidates as candidate (candidate.label)}
          <tr>
            <th scope="row">{candidate.label}</th>
            <td>{candidate.kind}</td>
            <td>{clock(candidate.end - candidate.start)}</td>
            <td>
              <!-- The visible words start the name, so the button is found by what it says. -->
              <button
                type="button"
                class="primary"
                aria-label="Make clip: {candidate.label}"
                onclick={() => make(candidate)}
              >
                Make clip
              </button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>
