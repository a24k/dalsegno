<script lang="ts">
  import { Feedback } from '../lib/feedback.svelte'
  import FeedbackMessages from '../lib/FeedbackMessages.svelte'
  import { router } from '../lib/router.svelte'
  import { ClipExporter } from './clip/exporter.svelte'
  import ExportForm from './clip/ExportForm.svelte'
  import ExportJob from './clip/ExportJob.svelte'
  import Exported from './clip/Exported.svelte'
  import Header from './clip/Header.svelte'

  const exporter = new ClipExporter(Number(router.route.params.id))
  const feedback = new Feedback()

  $effect(() => exporter.start())

  function submit(): void {
    void feedback.run(() => exporter.submit(), 'The export is queued.', 'The export failed.')
  }

  function publish(): void {
    void feedback.run(
      () => exporter.publishBuilt(),
      'The clip is in the library.',
      'The clip could not be moved into the library.',
    )
  }
</script>

{#if exporter.isMissing || Number.isNaN(exporter.id)}
  <h1>Not found</h1>
  <p>There is no such clip. <a href="/">Dashboard</a></p>
{:else if exporter.data && exporter.clip}
  {@const clip = exporter.clip}
  {@const data = exporter.data}
  <h1>Export clip {clip.id}</h1>
  <FeedbackMessages {feedback} />
  {#if exporter.error}
    <p role="alert">{exporter.error}</p>
  {/if}
  <Header {clip} />
  {#if clip.state === 'draft'}
    <div class="actions">
      <a class="button" href="/clips/{clip.id}/edit">Edit boundaries</a>
    </div>
  {/if}
  <ExportJob job={exporter.exporting} problem={exporter.jobProblem} />
  {#if clip.state === 'exported'}
    <section aria-label="Exported clip">
      <Exported {clip} builtOnly={data.built_only} library={data.library} {publish} />
    </section>
  {:else if exporter.exporting === null && data.proposal && exporter.form}
    <section aria-label="Export form">
      <ExportForm
        clipId={clip.id}
        proposal={data.proposal}
        bind:form={exporter.form}
        library={data.library}
        plex={data.plex}
        {submit}
      />
    </section>
  {/if}
{:else if exporter.error}
  <p role="alert">{exporter.error}</p>
{:else}
  <p>Loading…</p>
{/if}
