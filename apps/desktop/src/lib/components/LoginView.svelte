<script lang="ts">
  import { errorMessage, items, type Details } from "../api";
  import { hostOf } from "../search";
  import CopyButton from "./CopyButton.svelte";
  import Icon from "./Icon.svelte";
  import MoreMenu from "./MoreMenu.svelte";
  import Tile from "./Tile.svelte";

  type Login = Extract<Details, { kind: "login" }>;
  let {
    login,
    onedit,
    ondelete,
  }: { login: Login; onedit: () => void; ondelete: () => void } = $props();

  let password: string | null = $state(null);
  let error = $state("");
  let hideTimer: ReturnType<typeof setTimeout> | undefined;

  // Another item: forget what was shown of the previous one.
  $effect(() => {
    void login.id;
    password = null;
    error = "";
    return () => clearTimeout(hideTimer);
  });

  async function toggle() {
    if (password !== null) {
      password = null;
      return;
    }
    try {
      password = await items.revealPassword(login.id);
      // Shown for a while only.
      clearTimeout(hideTimer);
      hideTimer = setTimeout(() => (password = null), 30_000);
    } catch (caught) {
      error = errorMessage(caught);
    }
  }
</script>

<article class="detail">
  <header>
    <Tile title={login.title} large />
    <div class="titles">
      <h2>{login.title || "(no title)"}</h2>
      <p class="muted">{(login.urls[0] && hostOf(login.urls[0])) || "Login"}</p>
    </div>
    <button class="button" onclick={onedit}><Icon name="edit" size={16} />Edit</button>
    <MoreMenu what={login.title || "this login"} question="Delete it for good?" {ondelete} />
  </header>

  <dl class="rows">
    <div class="row">
      <div class="text">
        <dt>User name</dt>
        <dd>{login.username || "—"}</dd>
      </div>
      {#if login.username}
        <CopyButton
          id={login.id}
          field="username"
          label="Copy user name"
          look="icon"
          onerror={(message) => (error = message)}
        />
      {/if}
    </div>

    <div class="row">
      <div class="text">
        <dt>Password</dt>
        {#if login.has_password}
          <dd class="mono">{password ?? "••••••••••••"}</dd>
        {:else}
          <dd class="muted">No password</dd>
        {/if}
      </div>
      {#if login.has_password}
        <button
          class="icon-button"
          type="button"
          onclick={() => void toggle()}
          aria-label={password === null ? "Show password" : "Hide password"}
          title={password === null ? "Show password, for 30 seconds" : "Hide password"}
        >
          <Icon name={password === null ? "eye" : "eye-off"} />
        </button>
        <CopyButton id={login.id} field="password" look="primary" onerror={(message) => (error = message)} />
      {/if}
    </div>

    {#if login.urls.length > 0}
      <div class="row">
        <div class="text">
          <dt>{login.urls.length === 1 ? "Website" : "Websites"}</dt>
          {#each login.urls as url (url)}
            <dd>{url}</dd>
          {/each}
        </div>
      </div>
    {/if}

    {#if login.notes}
      <div class="row">
        <div class="text">
          <dt>Notes</dt>
          <dd class="notes">{login.notes}</dd>
        </div>
      </div>
    {/if}
  </dl>

  {#if login.urls.length > 0}
    <p class="muted only"><Icon name="shield" />Filled in only on this site’s own domain, never on a look-alike.</p>
  {/if}

  {#if error}
    <p class="notice error">{error}</p>
  {/if}
</article>

<style>
  .detail {
    display: flex;
    flex-direction: column;
    gap: 20px;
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

  .titles h2,
  .titles p {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .titles h2 {
    font-size: 20px;
  }

  .rows {
    margin: 0;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 64px;
    padding: 9px 10px 9px 16px;
  }

  .text {
    flex: 1;
    min-width: 0;
  }

  dt {
    color: var(--text-3);
    font-size: 12px;
  }

  dd {
    margin: 0;
    font-size: 15px;
    overflow-wrap: anywhere;
  }

  .notes {
    white-space: pre-wrap;
  }

  .only {
    display: flex;
    gap: 8px;
    font-size: 13px;
  }
</style>
