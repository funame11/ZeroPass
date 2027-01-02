<script lang="ts">
  import Logo from "../components/Logo.svelte";

  let { message = "" }: { message?: string } = $props();
</script>

<div class="splash">
  <Logo size={64} />
  <p class="muted">{message}</p>
</div>

<style>
  .splash {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 16px;
  }
</style>
