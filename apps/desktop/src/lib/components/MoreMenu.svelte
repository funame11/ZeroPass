<script lang="ts">
  // The "…" button, for what is seldom wanted and cannot be undone: opens a
  // small panel with it, which asks once more as ever (ConfirmButton).
  import ConfirmButton from "./ConfirmButton.svelte";
  import Icon from "./Icon.svelte";

  let {
    what,
    question,
    ondelete,
  }: {
    /** What the menu is about, for its name: a title. */
    what: string;
    question: string;
    ondelete: () => void;
  } = $props();

  let open = $state(false);
  let root: HTMLElement | undefined = $state();
  let opener: HTMLButtonElement | undefined = $state();

  $effect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      if (event.target instanceof Node && !root?.contains(event.target)) open = false;
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      open = false;
      opener?.focus();
    };
    window.addEventListener("pointerdown", outside);
    window.addEventListener("focusin", outside);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("pointerdown", outside);
      window.removeEventListener("focusin", outside);
      window.removeEventListener("keydown", escape);
    };
  });
</script>

<span class="more" bind:this={root}>
  <button
    bind:this={opener}
    class="icon-button"
    type="button"
    aria-label={`More for ${what}`}
    title="More"
    aria-expanded={open}
    onclick={() => (open = !open)}
  >
    <Icon name="more" />
  </button>
  {#if open}
    <span class="panel">
      <ConfirmButton
        label="Delete"
        {question}
        onconfirm={() => {
          open = false;
          ondelete();
        }}
      />
    </span>
  {/if}
</span>

<style>
  .more {
    position: relative;
    flex: none;
  }

  .panel {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 5;
    width: max-content;
    max-width: 260px;
    padding: 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: var(--shadow-over);
  }
</style>
