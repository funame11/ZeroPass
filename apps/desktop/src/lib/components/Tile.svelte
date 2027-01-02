<script lang="ts">
  // The coloured tile that stands for an item. Nothing is fetched for it.
  import { initialOf, tintOf } from "../tint";

  let { title, large = false }: { title: string; large?: boolean } = $props();
</script>

<span class="tile t{tintOf(title)}" class:large aria-hidden="true">{initialOf(title)}</span>

<style>
  /* White on each of these is at least 4.5:1. */
  .tile {
    width: 32px;
    height: 32px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 8px;
    color: #fff;
    font-weight: 600;
  }

  .large {
    width: 48px;
    height: 48px;
    border-radius: 12px;
    font-size: 21px;
  }

  .t0 {
    background: #0e7490;
  }

  .t1 {
    background: #047857;
  }

  .t2 {
    background: #475569;
  }

  .t3 {
    background: #1d4ed8;
  }

  .t4 {
    background: #9a3412;
  }

  .t5 {
    background: #7e22ce;
  }
</style>
