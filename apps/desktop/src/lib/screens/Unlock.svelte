<script lang="ts">
  import { api, errorMessage, isCommandError } from "../api";
  import Icon from "../components/Icon.svelte";
  import Logo from "../components/Logo.svelte";
  import ResetPassword from "../components/ResetPassword.svelte";

  let {
    hardware,
    onunlocked,
  }: {
    /** Whether Windows Hello keeps one-time codes and passkeys here. */
    hardware: boolean;
    onunlocked: () => void;
  } = $props();

  let password = $state("");
  let busy = $state(false);
  let error = $state("");
  let input: HTMLInputElement | undefined = $state();
  let forgotten = $state(false);
  let capsLock = $state(false);

  $effect(() => {
    input?.focus();
  });

  function noticeCapsLock(event: KeyboardEvent) {
    // Not every event a browser calls a key event is one (autofill).
    capsLock = event.getModifierState?.("CapsLock") ?? false;
  }

  async function unlock(event: SubmitEvent) {
    event.preventDefault();
    if (password.length === 0 || busy) return;
    busy = true;
    error = "";
    try {
      await api.unlock("password", password);
      password = "";
      onunlocked();
    } catch (caught) {
      error =
        isCommandError(caught) && caught.code === "WrongPassword"
          ? "That is not the master password."
          : errorMessage(caught);
      password = "";
      input?.focus();
    } finally {
      busy = false;
    }
  }
</script>

<main class="center">
  {#if forgotten}
  <div class="card panel">
    <ResetPassword ondone={onunlocked} oncancel={() => (forgotten = false)} />
  </div>
  {:else}
  <form class="lock" onsubmit={unlock}>
    <div class="head">
      <Logo size={72} />
      <h1>ZeroPass is locked</h1>
    </div>
    <label class="field">
      <span>Master password</span>
      <input
        bind:this={input}
        class="input password"
        type="password"
        autocomplete="current-password"
        bind:value={password}
        onkeydown={noticeCapsLock}
        onkeyup={noticeCapsLock}
        disabled={busy}
      />
    </label>
    {#if capsLock}
      <p class="caps" role="status"><Icon name="warning" size={16} />Caps Lock is on</p>
    {/if}
    {#if error}
      <p class="notice error" role="alert">{error}</p>
    {/if}
    <button class="button primary unlock" type="submit" disabled={busy || password.length === 0}>
      {busy ? "Unlocking…" : "Unlock"}
    </button>
    <button class="button ghost small" type="button" onclick={() => (forgotten = true)} disabled={busy}>
      I forgot the master password
    </button>
    {#if hardware}
      <ul class="opens">
        <li>
          <Icon name="key" size={20} />
          <p><strong>Opens now</strong><br />Logins and secure notes</p>
        </li>
        <li>
          <Icon name="lock" size={20} />
          <p><strong>Stays locked until Windows Hello</strong><br />One-time codes and passkeys</p>
        </li>
      </ul>
    {/if}
  </form>
  {/if}
</main>

<style>
  .center {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 24px;
    overflow: auto;
  }

  .panel {
    width: min(380px, 100%);
    padding: 28px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .lock {
    width: min(360px, 100%);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .head {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 16px;
    margin-bottom: 10px;
  }

  h1 {
    font-size: 24px;
  }

  .password {
    min-height: 46px;
    padding: 0 14px;
    border-radius: 10px;
    font-size: 16px;
  }

  .unlock {
    min-height: 46px;
    border-radius: 10px;
    font-size: 15px;
  }

  .caps {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13px;
    color: var(--warn);
  }

  .opens {
    list-style: none;
    margin: 4px 0 0;
    padding: 20px 0 0;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-size: 13px;
    color: var(--text-3);
  }

  li {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  strong {
    font-weight: 600;
    color: var(--text);
  }

  /* All of it in the smallest window. */
  @media (max-height: 540px) {
    .head {
      gap: 10px;
      margin-bottom: 0;
    }

    .opens {
      padding-top: 14px;
    }
  }
</style>
