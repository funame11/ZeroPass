<script lang="ts">
  // Starting the vault anew on this PC from a backup (docs/spec/backup.md §5).
  import { onMount } from "svelte";

  import {
    devices,
    isCommandError,
    MIN_MASTER_PASSWORD_CHARS,
    openBackupError,
    recovery,
    type Status,
  } from "../api";
  import OpenBackup from "./OpenBackup.svelte";

  let { onrestored, oncancel }: { onrestored: (status: Status) => void; oncancel: () => void } = $props();

  /** The recovery key that opened the backup; empty until one did. */
  let key = $state("");
  let name = $state("");
  let password = $state("");
  let again = $state("");
  let busy = $state(false);
  let error = $state("");
  /** Windows Hello could not be used: the user may set it up, or go on without. */
  let noHello = $state(false);

  let ready = $derived(
    key !== "" && [...password].length >= MIN_MASTER_PASSWORD_CHARS && password === again && !busy,
  );

  onMount(() => {
    devices
      .defaultName()
      .then((found) => {
        if (name === "") name = found;
      })
      .catch(() => {});
  });

  async function restore(withoutHardware: boolean) {
    if (!ready) return;
    busy = true;
    error = "";
    noHello = false;
    try {
      const status = await recovery.restore(key, password, name, withoutHardware);
      key = "";
      password = "";
      again = "";
      onrestored(status);
    } catch (caught) {
      if (isCommandError(caught) && caught.code === "HardwareUnavailable") {
        noHello = true;
      } else {
        error = openBackupError(caught);
      }
    } finally {
      busy = false;
    }
  }
</script>

<div class="restore">
  <h1>Restore from a backup</h1>
  <p class="muted">
    You need a backup file (<span class="mono">.zpbackup</span>) and the recovery
    key you wrote down.
  </p>
  <p class="notice warn">
    If another device of the vault still opens, go back and join from it instead.
    Restoring removes every earlier device from the vault: they stop syncing.
  </p>
  <OpenBackup onopened={(_, opened) => (key = opened)} onchosen={() => (key = "")} disabled={busy} />
  {#if key !== ""}
    <form
      class="restore"
      onsubmit={(event) => {
        event.preventDefault();
        void restore(false);
      }}
    >
      <label class="field">
        <span>This device's name</span>
        <input class="input" bind:value={name} disabled={busy} />
      </label>
      <label class="field">
        <span>New master password (at least {MIN_MASTER_PASSWORD_CHARS} characters)</span>
        <input class="input" type="password" autocomplete="new-password" bind:value={password} disabled={busy} />
      </label>
      <label class="field">
        <span>Repeat the master password</span>
        <input class="input" type="password" autocomplete="new-password" bind:value={again} disabled={busy} />
      </label>
      {#if again.length > 0 && password !== again}
        <p class="notice warn">The two passwords differ.</p>
      {/if}
      {#if busy}
        <p class="notice info">Restoring… Windows Hello may ask you to confirm twice.</p>
      {/if}
      {#if error}
        <p class="notice error" role="alert">{error}</p>
      {/if}
      {#if noHello}
        <div class="notice warn no-hello" role="alert">
          <p>
            Windows Hello is not set up on this PC, so it cannot keep your one-time
            codes and passkeys. Set up a PIN in Settings &gt; Accounts &gt; Sign-in
            options, then choose Restore again.
          </p>
          <p>
            Without it, only your logins and notes come back here. The rest stays in
            the backup file: keep it, and restore again on a device that can hold them.
          </p>
          <div>
            <button class="button small" type="button" onclick={() => void restore(true)} disabled={!ready}>
              Restore without them
            </button>
          </div>
        </div>
      {/if}
      <div>
        <button class="button primary" type="submit" disabled={!ready}>{busy ? "Restoring…" : "Restore"}</button>
      </div>
    </form>
  {/if}
  <div>
    <button class="button ghost" type="button" onclick={oncancel} disabled={busy}>Back</button>
  </div>
</div>

<style>
  .restore,
  .no-hello {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
</style>
