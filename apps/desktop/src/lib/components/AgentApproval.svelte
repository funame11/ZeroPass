<script lang="ts">
  // The approval screen for a sign-in request of an AI agent
  // (docs/spec/broker.md §6.2). Deny is the default: it has the focus, and
  // Escape answers with it. An approval goes through the daemon's check of
  // the user: Windows Hello, or the master password typed here on a device
  // without it.
  import { onMount } from "svelte";

  import { agents, errorMessage, isCommandError, minutesLeft, type AgentRequest } from "../api";
  import Icon from "./Icon.svelte";

  /** How long the result stays on the screen. */
  const CLOSE_AFTER_MS = 5000;

  let {
    request,
    live,
    hardware,
    onclose,
  }: {
    /** The request as it was when the screen opened. */
    request: AgentRequest;
    /** The request as last asked; missing once it has ended. */
    live: AgentRequest | undefined;
    /** Whether Windows Hello checks the user (otherwise the master password). */
    hardware: boolean;
    onclose: () => void;
  } = $props();

  let dialog: HTMLDialogElement | undefined = $state();
  let denyButton: HTMLButtonElement | undefined = $state();
  let password = $state("");
  let busy = $state(false);
  let error = $state("");
  /** What became of the request, once it ended or was answered. */
  let result = $state("");
  let approved = $state(false);
  let checking = false;
  let closeTimer: ReturnType<typeof setTimeout> | undefined;

  // The time left, counted down between the answers of the daemon.
  let now = $state(Date.now());
  let base = $state({ remaining: 0, at: Date.now() });
  $effect.pre(() => {
    base = { remaining: (live ?? request).remaining_ms, at: Date.now() };
  });
  let remaining = $derived(base.remaining - (now - base.at));

  let insecure = $derived(request.origin.startsWith("http:"));

  onMount(() => {
    dialog?.showModal();
    // The site, at the top, stays in view in a small window too.
    denyButton?.focus({ preventScroll: true });
    const ticker = setInterval(() => (now = Date.now()), 250);
    return () => {
      clearInterval(ticker);
      clearTimeout(closeTimer);
    };
  });

  function describe(state: AgentRequest | null): string {
    switch (state?.state) {
      case "approved":
      case "signing_in":
      case "signed_in":
      case "failed":
      case "used":
        return state.decided_here
          ? "Approved. When the AI opens this site in its browser with the ZeroPass extension, ZeroPass signs in there with this login, once, within 2 minutes."
          : "Approved on another device.";
      case "denied":
        return state.decided_here ? "Denied." : "Denied on another device.";
      case "expired":
        return "The request expired: it was not answered within 2 minutes.";
      case "cancelled":
        return "The AI agent cancelled the request.";
      case "revoked":
        return "The request ended: ZeroPass was locked, or the request was revoked.";
      default:
        return "The request has ended.";
    }
  }

  function finish(state: AgentRequest | null) {
    if (result) return;
    approved = ["approved", "signing_in", "signed_in", "failed", "used"].includes(state?.state ?? "");
    result = describe(state);
    closeTimer = setTimeout(onclose, CLOSE_AFTER_MS);
  }

  // The request ended while the screen was open: expired, cancelled by the
  // agent, answered on another device.
  $effect(() => {
    if (result || busy || checking) return;
    if (live && live.state === "pending") return;
    checking = true;
    if (live) {
      finish(live);
      return;
    }
    agents.outcome(request.id).then(finish, () => finish(null));
  });

  async function decide(approve: boolean) {
    if (busy || result) return;
    busy = true;
    error = "";
    try {
      const after = await agents.decide(request.id, approve, hardware ? undefined : password);
      if (after.state !== "pending") finish(after);
    } catch (caught) {
      if (isCommandError(caught) && caught.code === "UserCancelled") {
        error = "Windows Hello was cancelled. The request still waits for an answer.";
      } else if (isCommandError(caught) && caught.code === "WrongPassword") {
        error = "That is not the master password.";
      } else {
        error = errorMessage(caught);
      }
    } finally {
      password = "";
      busy = false;
    }
  }

  function cancel(event: Event) {
    // Escape: the default answer, unless the result is shown.
    event.preventDefault();
    if (result) onclose();
    else void decide(false);
  }
</script>

<dialog bind:this={dialog} class="card approval" aria-labelledby="agent-request-title" oncancel={cancel}>
  <div class="top">
    <h2 id="agent-request-title">An AI agent asks to sign in as you</h2>
    {#if !result}
      <p class="left">Expires in <strong>{minutesLeft(remaining)}</strong></p>
    {/if}
  </div>
  {#if result}
    <p class="notice" class:ok={approved} class:info={!approved} role="status">{result}</p>
    <div class="actions">
      <button class="button" type="button" onclick={onclose}>Close</button>
    </div>
  {:else}
    <dl>
      <dt><Icon name="globe" size={16} />Site</dt>
      <dd>
        <span class="site mono">{request.origin}</span>
        {#if insecure}
          <span class="warn">This site does not use HTTPS.</span>
        {/if}
      </dd>
      <dt><Icon name="key" size={16} />Login</dt>
      <dd>
        <strong>{request.title}</strong>
        {#if request.username}<span class="detail">{request.username}</span>{/if}
      </dd>
      <dt><Icon name="agent" size={16} />Requested by</dt>
      <dd>
        <strong>{request.agent || "(no name)"}</strong>
        <span class="detail">The name it gives itself; ZeroPass cannot check it.</span>
      </dd>
    </dl>
    <div>
      <h3>If you approve</h3>
      <ul>
        <li>
          <Icon name="clock" />
          Once, within 2 minutes, ZeroPass opens the sign-in page in the AI’s browser, fills in this login’s user name
          and password, sends them and checks that it worked.
        </li>
        <li><Icon name="eye-off" />The AI is not given the password.</li>
        <li><Icon name="lock" />If the site asks for a one-time code, ZeroPass asks you again first.</li>
        <li><Icon name="warning" />After signing in, the AI can use your account on this site.</li>
      </ul>
    </div>
    <p class="notice warn strong">Approve only if you asked an AI agent to sign in just now.</p>
    {#if !hardware}
      <label class="field">
        <span>Master password</span>
        <input class="input" type="password" autocomplete="current-password" bind:value={password} disabled={busy} />
      </label>
    {/if}
    {#if error}
      <p class="notice error" role="alert">{error}</p>
    {/if}
    <div class="actions">
      <button bind:this={denyButton} class="button deny" type="button" disabled={busy} onclick={() => void decide(false)}>
        Deny
      </button>
      <button
        class="button primary"
        type="button"
        disabled={busy || (!hardware && password.length === 0)}
        onclick={() => void decide(true)}
      >
        {#if busy}
          {hardware ? "Waiting for Windows Hello…" : "Checking…"}
        {:else}
          {hardware ? "Approve with Windows Hello" : "Approve"}
        {/if}
      </button>
    </div>
  {/if}
</dialog>

<style>
  .approval {
    width: min(560px, calc(100% - 32px));
    max-height: calc(100% - 24px);
    overflow: auto;
    padding: 24px;
    border: 1px solid var(--border);
    color: var(--text);
    background: var(--surface);
  }

  .approval[open] {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .approval::backdrop {
    background: rgb(15 23 42 / 55%);
  }

  .top {
    display: flex;
    align-items: baseline;
    gap: 16px;
  }

  h2 {
    flex: 1;
    font-size: 20px;
  }

  .left {
    font-size: 13px;
    color: var(--text-2);
    white-space: nowrap;
  }

  .left strong {
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }

  h3 {
    margin-bottom: 8px;
    font-size: 14px;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  li {
    display: flex;
    gap: 10px;
  }

  li > :global(svg) {
    margin-top: 1px;
    color: var(--text-2);
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 8px 16px;
    margin: 0;
    padding: 14px 16px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
  }

  dt {
    display: flex;
    gap: 7px;
    padding-top: 2px;
    font-size: 13px;
    color: var(--text-2);
  }

  dt > :global(svg) {
    margin-top: 1px;
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .site {
    font-size: 17px;
    font-weight: 600;
  }

  .detail {
    display: block;
    font-size: 13px;
    color: var(--text-2);
  }

  dd .warn {
    display: block;
    color: var(--warn);
    font-weight: 600;
  }

  .strong {
    font-weight: 600;
  }

  .deny {
    min-width: 110px;
  }

  /* The smallest window: everything in view at once, if it fits at all. */
  @media (max-height: 620px) {
    .approval {
      width: min(660px, calc(100% - 24px));
      max-height: calc(100% - 12px);
      padding: 14px 18px;
    }

    .approval[open] {
      gap: 9px;
    }

    dl {
      gap: 4px 16px;
      padding: 8px 12px;
    }

    dd .detail {
      display: inline;
      margin-left: 6px;
    }

    h3 {
      margin-bottom: 4px;
    }

    ul {
      gap: 3px;
      font-size: 13px;
    }

    .notice {
      padding-block: 7px;
    }
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
</style>
