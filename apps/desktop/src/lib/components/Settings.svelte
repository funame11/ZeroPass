<script lang="ts">
  import { onMount } from "svelte";

  import {
    errorMessage,
    isCommandError,
    items,
    MIN_MASTER_PASSWORD_CHARS,
    updates,
    updateWords,
    type AppInfo,
    type RecoveryStatus,
    type Status,
    type UpdateSettings,
    type UpdateStatus,
  } from "../api";
  import Recovery from "./Recovery.svelte";
  import Transfer from "./Transfer.svelte";
  import UpdateOffer from "./UpdateOffer.svelte";

  let {
    status,
    info,
    recovery,
    onstate,
    onchanged,
  }: {
    status: Status;
    info: AppInfo | null;
    /** `null` until known. */
    recovery: RecoveryStatus | null;
    onstate: (state: RecoveryStatus) => void;
    onchanged: () => void;
  } = $props();

  // Master password.
  let current = $state("");
  let next = $state("");
  let again = $state("");
  let passwordBusy = $state(false);
  let passwordError = $state("");
  let passwordDone = $state(false);
  let passwordReady = $derived(
    current.length > 0 &&
      [...next].length >= MIN_MASTER_PASSWORD_CHARS &&
      next === again &&
      !passwordBusy,
  );

  async function changePassword(event: SubmitEvent) {
    event.preventDefault();
    if (!passwordReady) return;
    passwordBusy = true;
    passwordError = "";
    passwordDone = false;
    try {
      await items.changeMasterPassword(current, next);
      current = "";
      next = "";
      again = "";
      passwordDone = true;
      // The password domain locked: the new password opens it.
      onchanged();
    } catch (caught) {
      passwordError =
        isCommandError(caught) && caught.code === "WrongPassword"
          ? "The current master password is not right."
          : errorMessage(caught);
    } finally {
      passwordBusy = false;
    }
  }

  // Updates (docs/spec/update.md §8). `undefined` until known, `null`
  // without zp-update.
  let updateSettings: UpdateSettings | null | undefined = $state(undefined);
  let updateBusy = $state(false);
  let checking = $state(false);
  let updateError = $state("");
  let checked: UpdateStatus | null = $state(null);

  onMount(() => {
    updates
      .settings()
      .then((found) => (updateSettings = found))
      .catch((caught) => {
        updateSettings = null;
        updateError = errorMessage(caught);
      });
  });

  async function setAutomatic(automatic: boolean) {
    updateBusy = true;
    updateError = "";
    try {
      updateSettings = await updates.settings(automatic);
    } catch (caught) {
      updateError = errorMessage(caught);
    } finally {
      updateBusy = false;
    }
  }

  async function checkNow() {
    checking = true;
    updateError = "";
    checked = null;
    try {
      checked = await updates.check(false);
    } catch (caught) {
      updateError = errorMessage(caught);
    } finally {
      checking = false;
    }
  }
</script>

<div class="settings">
  <h2>Settings</h2>

  <Recovery {status} state={recovery} {onstate} {onchanged} />

  <section class="card block">
    <h3>Master password</h3>
    <form class="password" onsubmit={changePassword}>
      <label class="field">
        <span>Current master password</span>
        <input class="input" type="password" autocomplete="current-password" bind:value={current} />
      </label>
      <label class="field">
        <span>New master password (at least {MIN_MASTER_PASSWORD_CHARS} characters)</span>
        <input class="input" type="password" autocomplete="new-password" bind:value={next} />
      </label>
      <label class="field">
        <span>Repeat the new master password</span>
        <input class="input" type="password" autocomplete="new-password" bind:value={again} />
      </label>
      {#if again.length > 0 && next !== again}
        <p class="notice warn">The two new passwords differ.</p>
      {/if}
      {#if passwordError}
        <p class="notice error" role="alert">{passwordError}</p>
      {/if}
      {#if passwordDone}
        <p class="notice ok">The master password was changed. Unlock with the new one.</p>
      {/if}
      <div>
        <button class="button" type="submit" disabled={!passwordReady}>
          {passwordBusy ? "Changing…" : "Change master password"}
        </button>
      </div>
    </form>
  </section>

  <div id="settings-import"><Transfer {onchanged} /></div>

  <section class="card block">
    <h3>Updates</h3>
    {#if updateSettings === null}
      <p class="muted">This build of ZeroPass does not check for updates.</p>
    {:else if updateSettings}
      <label class="check">
        <input
          type="checkbox"
          checked={updateSettings.automatic}
          disabled={updateBusy}
          onchange={(event) => void setAutomatic(event.currentTarget.checked)}
        />
        Check for updates when ZeroPass opens
      </label>
      <p class="muted small">
        At most once in 20 hours, ZeroPass asks GitHub for the update
        information of its latest release, which the project's owner signs.
        GitHub sees this computer's address and the version installed;
        nothing about your vault leaves this computer.
      </p>
      <div>
        <button class="button" onclick={() => void checkNow()} disabled={checking}>
          {checking ? "Checking…" : "Check now"}
        </button>
      </div>
      {#if checked?.status === "available"}
        <UpdateOffer version={checked.version} notes={checked.notes} />
      {:else if checked}
        <p class="notice" class:error={checked.status === "error"} class:info={checked.status !== "error"} role="status">
          {updateWords(checked)}
        </p>
      {/if}
    {/if}
    {#if updateError}
      <p class="notice error" role="alert">{updateError}</p>
    {/if}
  </section>

  <section class="card block">
    <h3>About</h3>
    <dl>
      <dt>Version</dt>
      <dd>{info?.version ?? ""}</dd>
      <dt>Vault file</dt>
      <dd class="mono">{info?.vault_path ?? ""}</dd>
      <dt>Vault daemon</dt>
      <dd>{status.sandboxed ? "Runs in a sandbox without network access" : "Runs WITHOUT its sandbox"}</dd>
      <dt>This device</dt>
      <dd class="mono">{status.device_id}</dd>
    </dl>
  </section>
</div>

<style>
  .settings {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 680px;
  }

  .block {
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    box-shadow: none;
  }

  .password {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .small {
    font-size: 12px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 8px;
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
