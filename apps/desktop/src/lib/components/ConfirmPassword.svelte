<script lang="ts">
  // Asks for the master password to confirm something, on a device without
  // Windows Hello (docs/spec/ipc.md §17). Cancel is the default: Escape
  // answers with it.
  import { onMount } from "svelte";

  let {
    title,
    text,
    problem,
    onanswer,
  }: {
    title: string;
    text: string;
    /** Why it is asked again; "" the first time. */
    problem: string;
    /** The password, or `null`: not confirmed. */
    onanswer: (password: string | null) => void;
  } = $props();

  let dialog: HTMLDialogElement | undefined = $state();
  let input: HTMLInputElement | undefined = $state();
  let password = $state("");

  onMount(() => {
    dialog?.showModal();
    input?.focus();
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (password === "") return;
    const typed = password;
    password = "";
    onanswer(typed);
  }

  function cancel(event?: Event) {
    event?.preventDefault();
    password = "";
    onanswer(null);
  }
</script>

<dialog bind:this={dialog} class="card confirm" aria-labelledby="confirm-title" oncancel={cancel}>
  <h2 id="confirm-title">{title}</h2>
  <p>{text}</p>
  <form onsubmit={submit}>
    <label class="field">
      <span>Master password</span>
      <input bind:this={input} class="input" type="password" autocomplete="current-password" bind:value={password} />
    </label>
    {#if problem}
      <p class="notice error" role="alert">{problem}</p>
    {/if}
    <div class="actions">
      <button class="button" type="button" onclick={() => cancel()}>Cancel</button>
      <button class="button primary" type="submit" disabled={password === ""}>Confirm</button>
    </div>
  </form>
</dialog>

<style>
  .confirm {
    width: min(460px, calc(100% - 32px));
    padding: 24px;
    border: 1px solid var(--border);
    color: var(--text);
    background: var(--surface);
  }

  .confirm[open],
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .confirm::backdrop {
    background: rgb(15 23 42 / 55%);
  }

  h2 {
    margin: 0;
    font-size: 18px;
  }

  p {
    margin: 0;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
