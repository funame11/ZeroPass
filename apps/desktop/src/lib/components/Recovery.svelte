<script lang="ts">
  // Everything about getting the vault back, in one place (ADR-0017 §5):
  // the recovery kit, the backups, and trying them out.
  import {
    dateTime,
    errorMessage,
    groupsMatch,
    isCommandError,
    items,
    pickGroups,
    recovery,
    recoveryAdvice,
    type BackupContents,
    type RecoveryStatus,
    type Status,
  } from "../api";
  import ConfirmButton from "./ConfirmButton.svelte";
  import OpenBackup from "./OpenBackup.svelte";

  let {
    status,
    state: known,
    onstate,
    onchanged,
  }: {
    status: Status;
    /** `null` until known. */
    state: RecoveryStatus | null;
    /** What is known about recovery changed. */
    onstate: (state: RecoveryStatus) => void;
    onchanged: () => void;
  } = $props();

  let hasKit = $derived(status.has_recovery_kit);

  // Making a kit: the key is shown, then two of its groups are asked for.
  let recoveryKey = $state("");
  let asking: [number, number] | null = $state(null);
  let first = $state("");
  let second = $state("");
  let mismatch = $state(false);
  let kitBusy = $state(false);
  let kitError = $state("");
  let confirmed = $state(false);

  async function createKit() {
    kitBusy = true;
    kitError = "";
    confirmed = false;
    try {
      recoveryKey = await items.createRecoveryKit(hasKit);
    } catch (caught) {
      kitError =
        isCommandError(caught) && caught.code === "UserCancelled"
          ? "Windows Hello was cancelled. Every part of the vault must be open to make a recovery kit."
          : errorMessage(caught);
    } finally {
      kitBusy = false;
    }
  }

  function writtenDown() {
    asking = pickGroups(recoveryKey);
    first = "";
    second = "";
    mismatch = false;
  }

  async function confirmKey(event: SubmitEvent) {
    event.preventDefault();
    if (asking === null) return;
    if (!groupsMatch(recoveryKey, asking, [first, second])) {
      mismatch = true;
      return;
    }
    recoveryKey = "";
    asking = null;
    confirmed = true;
    onchanged();
    // The earlier backups open with the earlier key only.
    if (known?.backup.folder) await backUp();
    else await refresh();
  }

  async function refresh() {
    try {
      onstate(await recovery.status());
    } catch (caught) {
      backupError = errorMessage(caught);
    }
  }

  // Backups.
  let backupBusy = $state(false);
  let backupError = $state("");
  let written = $state("");
  let leftOut = $state(0);

  async function backUp() {
    backupBusy = true;
    backupError = "";
    written = "";
    try {
      const made = await recovery.backUp();
      written = made.path;
      leftOut = made.left_out;
      onstate(made.recovery);
    } catch (caught) {
      backupError = errorMessage(caught);
      await refresh();
    } finally {
      backupBusy = false;
    }
  }

  async function chooseFolder() {
    backupError = "";
    written = "";
    try {
      const found = await recovery.chooseFolder();
      if (found === null) return;
      onstate(found);
      await backUp();
    } catch (caught) {
      backupError = errorMessage(caught);
    }
  }

  async function stop() {
    backupError = "";
    written = "";
    try {
      onstate(await recovery.stop());
    } catch (caught) {
      backupError = errorMessage(caught);
    }
  }

  // Trying it out.
  let checking = $state(false);
  let otherVault = $state(false);

  function checked(contents: BackupContents) {
    otherVault = contents.vault_id !== status.vault_id;
  }

  let canBackUp = $derived(known?.kit?.usable === true);
  let advice = $derived(known ? recoveryAdvice(known) : "");
</script>

<section class="card block" id="settings-recovery">
  <h3>Recovery kit</h3>
  {#if recoveryKey && asking === null}
    <p class="notice warn">
      Write this recovery key down on paper and keep it away from this device and
      from your backups. It is shown only now. With it and a backup file you get
      the vault back if every device is lost; with it alone you can set a new
      master password here.
    </p>
    <p class="key mono" aria-label="recovery key">{recoveryKey}</p>
    <div>
      <button class="button primary" onclick={writtenDown}>I have written it down</button>
    </div>
  {:else if recoveryKey && asking}
    <form class="form" onsubmit={confirmKey}>
      <p>From your paper, enter these two groups of the recovery key:</p>
      <div class="groups">
        <label class="field">
          <span>Group {asking[0] + 1}</span>
          <input class="input mono" bind:value={first} autocomplete="off" spellcheck="false" />
        </label>
        <label class="field">
          <span>Group {asking[1] + 1}</span>
          <input class="input mono" bind:value={second} autocomplete="off" spellcheck="false" />
        </label>
      </div>
      {#if mismatch}
        <p class="notice error" role="alert">
          That is not what the recovery key says. Look at it again and correct the paper.
        </p>
      {/if}
      <div class="actions">
        <button class="button primary" type="submit" disabled={first.trim() === "" || second.trim() === ""}>
          Confirm
        </button>
        <button class="button ghost" type="button" onclick={() => (asking = null)}>Show the key again</button>
      </div>
    </form>
  {:else}
    {#if known?.kit}
      <p class="muted">
        This vault has a recovery kit, made on {dateTime(known.kit.created_ms)}
        {known.kit.this_device ? "on this device" : `on the device “${known.kit.device_name}”`}.
        It opens the backups of every device of the vault.
      </p>
      {#if !known.kit.this_device}
        <p class="muted small">
          If nobody you trust made it there, revoke that device and make a new kit.
        </p>
      {/if}
    {:else if hasKit}
      <p class="muted">This vault has a recovery kit of an earlier version of ZeroPass.</p>
    {/if}
    {#if confirmed}
      <p class="notice ok" role="status">
        The recovery key on your paper is right. If you had an earlier one, it no
        longer works for new backups: destroy that paper.
      </p>
    {/if}
    {#if advice}
      <p class="notice warn">{advice}</p>
    {/if}
    <p class="muted small">
      Every part of the vault must be open to make a kit: Windows Hello asks up to
      twice, once for your one-time codes and once for your passkeys.
      {#if hasKit}A new kit replaces the one before, on every device.{/if}
    </p>
    <div>
      <button
        class="button"
        class:primary={!hasKit}
        onclick={() => void createKit()}
        disabled={kitBusy}
      >
        {kitBusy ? "Waiting…" : hasKit ? "Make a new recovery kit" : "Make a recovery kit"}
      </button>
    </div>
  {/if}
  {#if kitError}
    <p class="notice error" role="alert">{kitError}</p>
  {/if}
</section>

<section class="card block" id="settings-backups">
  <h3>Backups</h3>
  <p class="muted small">
    A backup is one file with the whole vault, which only the recovery key opens.
    Choose a folder on another drive, such as a USB drive. While ZeroPass is open
    it makes a backup there once a day if something changed, and keeps the last
    three it made.
  </p>
  {#if known?.backup.folder}
    <dl>
      <dt>Folder</dt>
      <dd class="mono">{known.backup.folder}</dd>
      <dt>Last backup</dt>
      <dd>
        {known.backup.last_ms === null ? "none yet" : dateTime(known.backup.last_ms)}
        {#if known.backup.up_to_date}(nothing changed since){/if}
      </dd>
    </dl>
    {#if !known.backup.there}
      <p class="notice info">
        The folder cannot be reached now. ZeroPass goes on when its drive is back.
      </p>
    {/if}
    <div class="actions">
      <button class="button" onclick={() => void backUp()} disabled={backupBusy || !canBackUp || !known.backup.there}>
        {backupBusy ? "Backing up…" : "Back up now"}
      </button>
      <button class="button" onclick={() => void chooseFolder()} disabled={backupBusy || !canBackUp}>
        Change the folder…
      </button>
      <ConfirmButton
        label="Stop backups"
        question="Make no more backups? Those already made stay."
        onconfirm={() => void stop()}
        small={false}
        danger={false}
        disabled={backupBusy}
      />
    </div>
  {:else if known}
    <div>
      <button class="button" class:primary={canBackUp} onclick={() => void chooseFolder()} disabled={backupBusy || !canBackUp}>
        {backupBusy ? "Backing up…" : "Choose a folder…"}
      </button>
    </div>
    {#if !canBackUp}
      <p class="muted small">Make a recovery kit first: it is what opens a backup.</p>
    {/if}
  {/if}
  {#if written}
    <p class="notice ok" role="status">Backed up to {written}.</p>
    {#if leftOut > 0}
      <p class="notice warn">
        {leftOut} change(s) are not in it yet. Open One-time codes and Passkeys once, then back up again.
      </p>
    {/if}
  {/if}
  {#if backupError}
    <p class="notice error" role="alert">{backupError}</p>
  {/if}

  {#if hasKit}
    <h4>Check my recovery kit</h4>
    {#if checking}
      <p class="muted small">
        Opens a backup with the key on your paper and counts what would come back.
        Nothing is changed.
      </p>
      <OpenBackup onopened={checked} onchosen={() => (otherVault = false)} />
      {#if otherVault}
        <p class="notice warn">This is a backup of another vault, not of this one.</p>
      {/if}
      <div>
        <button
          class="button ghost"
          onclick={() => {
            checking = false;
            otherVault = false;
          }}>Close</button
        >
      </div>
    {:else}
      <div><button class="button" onclick={() => (checking = true)}>Check my recovery kit…</button></div>
    {/if}
  {/if}
</section>

<style>
  .block,
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .block {
    padding: 18px;
    box-shadow: none;
  }

  h4 {
    margin: 6px 0 0;
    font-size: 14px;
    font-weight: 600;
  }

  .key {
    padding: 14px;
    border: 2px dashed var(--warn);
    border-radius: var(--radius);
    font-size: 18px;
    text-align: center;
    word-break: break-word;
    user-select: all;
  }

  .groups,
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .groups .field {
    width: 140px;
  }

  .small {
    font-size: 12px;
  }

  dl {
    margin: 0;
    display: grid;
    grid-template-columns: 120px 1fr;
    gap: 8px 16px;
    font-size: 13px;
  }

  dt {
    color: var(--text-3);
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
