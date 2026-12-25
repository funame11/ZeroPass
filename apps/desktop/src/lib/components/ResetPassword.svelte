<script lang="ts">
  // A new master password with the recovery key (docs/spec/backup.md §6).
  import { errorMessage, isCommandError, MIN_MASTER_PASSWORD_CHARS, recovery } from "../api";

  let { ondone, oncancel }: { ondone: () => void; oncancel: () => void } = $props();

  let key = $state("");
  let password = $state("");
  let again = $state("");
  let busy = $state(false);
  let error = $state("");

  let ready = $derived(
    key.trim() !== "" &&
      [...password].length >= MIN_MASTER_PASSWORD_CHARS &&
      password === again &&
      !busy,
  );

  async function reset(event: SubmitEvent) {
    event.preventDefault();
    if (!ready) return;
    busy = true;
    error = "";
    try {
      await recovery.resetPassword(key, password);
      key = "";
      password = "";
      again = "";
      ondone();
    } catch (caught) {
      const code = isCommandError(caught) ? caught.code : "";
      error =
        code === "NoRecoveryKit"
          ? "This vault has no recovery kit. If another device of the vault still opens, set this one up again from it."
          : code === "WrongRecoveryKey"
            ? "That recovery key does not belong to this vault's latest recovery kit."
            : errorMessage(caught);
    } finally {
      busy = false;
    }
  }
</script>

<form class="reset" onsubmit={reset}>
  <h1>Set a new master password</h1>
  <p class="muted">
    With the recovery key you wrote down. Nothing else changes: this device stays
    in the vault, and the recovery key stays good.
  </p>
  <label class="field">
    <span>Recovery key</span>
    <input class="input mono" bind:value={key} autocomplete="off" spellcheck="false" disabled={busy} />
  </label>
  <label class="field">
    <span>New master password (at least {MIN_MASTER_PASSWORD_CHARS} characters)</span>
    <input class="input" type="password" autocomplete="new-password" bind:value={password} disabled={busy} />
  </label>
  <label class="field">
    <span>Repeat the new master password</span>
    <input class="input" type="password" autocomplete="new-password" bind:value={again} disabled={busy} />
  </label>
  {#if again.length > 0 && password !== again}
    <p class="notice warn">The two passwords differ.</p>
  {/if}
  {#if error}
    <p class="notice error" role="alert">{error}</p>
  {/if}
  <div class="actions">
    <button class="button primary" type="submit" disabled={!ready}>{busy ? "Changing…" : "Set the password"}</button>
    <button class="button ghost" type="button" onclick={oncancel} disabled={busy}>Back</button>
  </div>
</form>

<style>
  .reset {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .actions {
    display: flex;
    gap: 8px;
  }
</style>
