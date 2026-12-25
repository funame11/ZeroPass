<script lang="ts">
  // Chooses a backup file, opens it with its recovery key and shows what it
  // holds: the first half of restoring, and all of checking.
  import { onDestroy } from "svelte";

  import { countWords, dateTime, DOMAIN_WORDS, openBackupError, recovery, type BackupContents } from "../api";

  let {
    onopened,
    onchosen = () => {},
    disabled = false,
  }: {
    /** The backup opened: `key` is the recovery key that did it. */
    onopened: (contents: BackupContents, key: string) => void;
    /** Another file was chosen: what was opened before no longer counts. */
    onchosen?: () => void;
    disabled?: boolean;
  } = $props();

  let file = $state("");
  let key = $state("");
  let busy = $state(false);
  let error = $state("");
  let contents: BackupContents | null = $state(null);

  onDestroy(() => {
    void recovery.forget();
  });

  async function choose() {
    error = "";
    try {
      const chosen = await recovery.chooseFile();
      if (chosen === null) return;
      file = chosen;
      contents = null;
      onchosen();
    } catch (caught) {
      error = openBackupError(caught);
    }
  }

  async function open(event: SubmitEvent) {
    event.preventDefault();
    if (busy || key.trim() === "") return;
    busy = true;
    error = "";
    contents = null;
    try {
      contents = await recovery.open(key);
      onopened(contents, key);
      key = "";
    } catch (caught) {
      error = openBackupError(caught);
    } finally {
      busy = false;
    }
  }
</script>

<div class="open">
  <div class="file">
    <button class="button" type="button" onclick={() => void choose()} disabled={disabled || busy}>
      {file ? "Choose another file…" : "Choose a backup file…"}
    </button>
    {#if file}<span class="mono name">{file}</span>{/if}
  </div>
  {#if file && contents === null}
    <form class="open" onsubmit={open}>
      <label class="field">
        <span>Recovery key (from the paper)</span>
        <input class="input mono" bind:value={key} autocomplete="off" spellcheck="false" disabled={busy} />
      </label>
      <div>
        <button class="button primary" type="submit" disabled={busy || key.trim() === ""}>
          {busy ? "Opening…" : "Open the backup"}
        </button>
      </div>
    </form>
  {/if}
  {#if error}
    <p class="notice error" role="alert">{error}</p>
  {/if}
  {#if contents}
    <div class="notice ok contents" role="status">
      <p>
        The recovery key opens this backup. It was made on
        <strong>{dateTime(contents.created_ms)}</strong> by the device
        <strong>{contents.device_name}</strong> and holds:
      </p>
      <ul>
        {#each contents.domains as domain (domain.name)}
          <li>
            {DOMAIN_WORDS[domain.name]}: {domain.items}
            {#if domain.unreadable > 0}
              — {countWords(domain.unreadable, "more item")} cannot be opened with this recovery kit
            {/if}
            {#if domain.newer > 0}
              — {countWords(domain.newer, "more item")} of a newer version of ZeroPass
            {/if}
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</div>

<style>
  .open {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .file {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .name {
    font-size: 13px;
    overflow-wrap: anywhere;
  }

  .contents ul {
    margin: 6px 0 0;
    padding-left: 20px;
  }
</style>
