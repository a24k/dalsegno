<script lang="ts">
  import { ago, clock, gib, holes, moment, period } from '../../lib/format'
  import { live } from '../../lib/live.svelte'
  import type { Moment, Stream, TrackStorage } from '../../lib/types'
  import { StorageDetail } from './storage.svelte'

  let { stream, now }: { stream: Stream; now: number } = $props()

  const KINDS = { audio: 'Audio', video: 'Video', other: 'Other' } as const

  // The page is made anew for another stream, so its ID never changes here.
  // svelte-ignore state_referenced_locally
  const detail = new StorageDetail(stream.id)

  $effect(() => detail.start())

  function streamRange(first: Moment, last: Moment): string {
    return `${clock(first.time)} to ${clock(last.time)}`
  }

  function trackName(track: TrackStorage): string {
    const format = track.format === null ? '' : `, ${track.format}`
    return `${KINDS[track.kind]} (itag ${track.itag}${format})`
  }
</script>

<h3>Recording</h3>
<dl>
  <dt>Period</dt>
  <dd>{period(stream.period)}</dd>
  <dt>Fragment length</dt>
  <dd>{stream.fragment_len.toFixed(1)} s</dd>
  <dt>Next fragment</dt>
  <dd>{stream.follow_sq ?? 'Not followed yet'}</dd>
  <dt>Last fetch</dt>
  <dd>{ago(stream.last_fetch_at, now)}</dd>
  <dt>Holes</dt>
  <dd>{holes(stream.open_fragments, stream.lost_fragments)}</dd>
</dl>

<h3>On disk</h3>
{#if detail.error}
  <p role="alert">{detail.error}</p>
{/if}
{#if detail.storage}
  <table>
    <thead>
      <tr>
        <th scope="col">Track</th>
        <th scope="col">Stored range</th>
        <th scope="col">Size</th>
        <th scope="col">Held</th>
        <th scope="col">Recent</th>
        <th scope="col">Next sweep removes</th>
      </tr>
    </thead>
    <tbody>
      {#each detail.storage.tracks as track (track.itag)}
        <tr>
          <th scope="row">{trackName(track)}</th>
          <td>
            {#if track.first && track.last}
              {#if track.first.at !== null && track.last.at !== null}
                <div>
                  {moment(track.first.at, live.timezone)} to {moment(track.last.at, live.timezone)}
                </div>
              {/if}
              <div class="muted">Stream time {streamRange(track.first, track.last)}</div>
            {:else}
              Nothing stored
            {/if}
          </td>
          <td>{gib(track.total.bytes)}</td>
          <td>{gib(track.held.bytes)}</td>
          <td>{gib(track.recent.bytes)}</td>
          <td>{gib(track.removable.bytes)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
  <p class="muted">
    {gib(detail.storage.total.bytes)} in all. Held is kept for a version, a change or a clip. Recent is
    audio still in its first 14 days.
  </p>
{:else if !detail.error}
  <p>Loading…</p>
{/if}
