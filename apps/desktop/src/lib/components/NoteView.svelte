<script lang="ts">
  import type { Details } from "../api";
  import CopyButton from "./CopyButton.svelte";
  import Icon from "./Icon.svelte";
  import MoreMenu from "./MoreMenu.svelte";
  import Tile from "./Tile.svelte";

  type Note = Extract<Details, { kind: "note" }>;
  let {
    note,
    onedit,
    ondelete,
  }: { note: Note; onedit: () => void; ondelete: () => void } = $props();

  let error = $state("");
</script>

<article class="detail">
  <header>
    <Tile title={note.title} large />
    <div class="titles">
      <h2>{note.title || "(no title)"}</h2>
      <p class="muted">Secure note</p>
    </div>
    <div class="tools">
      <CopyButton id={note.id} field="note" label="Copy text" onerror={(message) => (error = message)} />
      <button class="button" onclick={onedit}><Icon name="edit" size={16} />Edit</button>
      <MoreMenu what={note.title || "this note"} question="Delete it for good?" {ondelete} />
    </div>
  </header>
  <pre class="body">{note.body}</pre>
  {#if error}
    <p class="notice error">{error}</p>
  {/if}
</article>

<style>
  .detail {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  header {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .titles {
    flex: 1;
    min-width: 0;
  }

  .tools {
    display: flex;
    gap: 6px;
  }

  .body {
    margin: 0;
    padding: 16px;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface);
    font-family: inherit;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
