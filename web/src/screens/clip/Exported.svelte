<script lang="ts">
  import type { Clip } from '../../lib/types'

  let {
    clip,
    builtOnly,
    library,
    publish,
  }: { clip: Clip; builtOnly: boolean; library: boolean; publish: () => void } = $props()

  const PLEX: Record<Clip['plex_status'], string> = {
    none: 'Plex was not asked',
    requested: 'Plex was asked to scan it',
    confirmed: 'Plex has the clip',
    failed: 'Plex did not list the clip in time',
  }
</script>

<dl>
  <dt>Name</dt>
  <dd>{clip.name ?? `Clip ${clip.id}`}</dd>
  <dt>Folder</dt>
  <dd>{clip.output_path ?? 'Not known'}</dd>
  <dt>Plex</dt>
  <dd>{PLEX[clip.plex_status]}</dd>
</dl>
{#if builtOnly}
  <p>The clip is built but still in the work area, not in the library.</p>
  {#if library}
    <div class="actions">
      <button type="button" class="primary" onclick={publish}>Move into the library</button>
    </div>
  {:else}
    <p class="muted">No library is set, so the clip can only be built.</p>
  {/if}
{/if}
