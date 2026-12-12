<script lang="ts">
  let {
    clipId,
    seconds = $bindable(),
    max,
  }: { clipId: number; seconds: number | null; max: number } = $props()

  /** The time whose frame is shown, set by the button. */
  let shown = $state<number | null>(null)
  let isBroken = $state(false)

  function show(): void {
    isBroken = false
    shown = seconds
  }
</script>

<div>
  <label for="export-poster">Poster frame, seconds from the start</label>
  <input id="export-poster" type="number" step="any" min="0" {max} bind:value={seconds} />
  <button type="button" disabled={seconds === null} onclick={show}>Show frame</button>
</div>
{#if shown !== null}
  {#if isBroken}
    <p class="muted">No stored video covers this time.</p>
  {:else}
    <img
      alt="Poster frame at {shown} s"
      src="/api/v1/clips/{clipId}/poster?at={shown}"
      onerror={() => (isBroken = true)}
    />
  {/if}
{/if}

<style>
  /* A preview of the poster, not the poster at its full size. */
  img {
    display: block;
    width: min(100%, 32rem);
    margin-top: var(--space-2);
    border-radius: var(--radius);
  }
</style>
