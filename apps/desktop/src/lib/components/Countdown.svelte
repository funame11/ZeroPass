<script lang="ts">
  // The seconds a one-time code still lasts, and a ring that empties.
  let { remaining }: { remaining: number } = $props();

  const RADIUS = 15;
  const LENGTH = 2 * Math.PI * RADIUS;
  /** From here on a code may end before it is typed. */
  const LOW = 5;

  // The daemon tells the seconds left, not how long a code lasts: 30 seconds
  // for nearly every site, unless more have been seen.
  let longest = $state(30);
  $effect.pre(() => {
    if (remaining > longest) longest = remaining > 60 ? remaining : 60;
  });
</script>

<span class="countdown" class:low={remaining <= LOW} title="seconds until the next code">
  <svg viewBox="0 0 40 40" aria-hidden="true">
    <circle class="track" cx="20" cy="20" r={RADIUS} />
    <circle class="left" cx="20" cy="20" r={RADIUS} stroke-dasharray={`${(LENGTH * remaining) / longest} ${LENGTH}`} />
  </svg>
  {remaining}
  <span class="visually-hidden">seconds left</span>
</span>

<style>
  .countdown {
    position: relative;
    width: 40px;
    height: 40px;
    flex: none;
    display: grid;
    place-items: center;
    font-size: 13px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--text-2);
  }

  svg {
    position: absolute;
    inset: 0;
    transform: rotate(-90deg);
  }

  circle {
    fill: none;
    stroke-width: 3;
  }

  .track {
    stroke: var(--border);
  }

  .left {
    stroke: var(--accent);
  }

  .low {
    color: var(--warn);
  }

  .low .left {
    stroke: var(--warn);
    stroke-width: 5;
  }
</style>
