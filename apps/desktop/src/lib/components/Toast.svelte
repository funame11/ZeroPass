<script lang="ts">
  import { toast } from "../toast.svelte";
  import Icon from "./Icon.svelte";
</script>

<!-- Always there, so that a screen reader notices the change. -->
<div class="place" role="status">
  {#if toast.message}
    <p class="toast"><Icon name="check" />{toast.message}</p>
  {/if}
</div>

<style>
  .place {
    position: fixed;
    inset: auto 16px 20px;
    z-index: 20;
    display: flex;
    justify-content: center;
    pointer-events: none;
  }

  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 11px 16px;
    border-radius: 10px;
    background: var(--text);
    color: var(--bg);
    box-shadow: var(--shadow-over);
  }
</style>
