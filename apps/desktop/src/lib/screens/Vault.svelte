<script lang="ts">
  import { onMount, tick } from "svelte";

  import {
    api,
    domainState,
    errorMessage,
    isCommandError,
    items,
    newerNotice,
    recovery,
    recoveryAdvice,
    type AppInfo,
    type Details,
    type RecoveryStatus,
    type Status,
    type Summary,
  } from "../api";
  import AgentLog from "../components/AgentLog.svelte";
  import Codes from "../components/Codes.svelte";
  import Devices from "../components/Devices.svelte";
  import Generator from "../components/Generator.svelte";
  import Icon, { type IconName } from "../components/Icon.svelte";
  import LoginForm from "../components/LoginForm.svelte";
  import LoginView from "../components/LoginView.svelte";
  import Logo from "../components/Logo.svelte";
  import NoteEditor from "../components/NoteEditor.svelte";
  import NoteView from "../components/NoteView.svelte";
  import Passkeys from "../components/Passkeys.svelte";
  import Settings from "../components/Settings.svelte";
  import Setup, { type Place } from "../components/Setup.svelte";
  import Tile from "../components/Tile.svelte";
  import Toast from "../components/Toast.svelte";
  import { userActive } from "../activity";
  import { byTitle, filterItems, hostOf } from "../search";
  import { needsSetup, setupSteps, STEP_COUNT, stepsDone } from "../setup";

  let {
    status,
    info,
    onlock,
    onchanged,
  }: {
    status: Status;
    info: AppInfo | null;
    onlock: () => void;
    /** The state of the vault may have changed: ask again. */
    onchanged: () => void;
  } = $props();

  type Section = "setup" | "logins" | "notes" | "codes" | "passkeys" | "generator" | "agents" | "devices" | "settings";
  let section = $state<Section>("logins");
  let all: Summary[] = $state([]);
  let newer = $state(0);
  let query = $state("");
  let selected: string | null = $state(null);
  let details: Details | null = $state(null);
  let mode = $state<"view" | "new" | "edit">("view");
  let error = $state("");
  let search: HTMLInputElement | undefined = $state();
  let recoverable: RecoveryStatus | null = $state(null);
  let advice = $derived(recoverable ? recoveryAdvice(recoverable) : "");
  /** The setup was not finished when the vault was opened: the first steps are offered. */
  let settingUp = $state(false);
  let steps = $derived(setupSteps(recoverable, all.length));
  let offersSetup = $derived(section === "setup" || (settingUp && stepsDone(steps) < STEP_COUNT));
  /** The user went somewhere: nothing else chooses the screen. */
  let chose = false;

  async function loadRecovery() {
    try {
      recoverable = await recovery.status();
      if (needsSetup(recoverable)) settingUp = true;
    } catch {
      // Told on the settings screen, where it can be tried again.
    }
  }

  let kindOf = $derived(section === "notes" ? "note" : "login");
  let shown = $derived(
    filterItems(
      all.filter((item) => item.kind === kindOf),
      query,
    ).sort(byTitle),
  );
  let logins = $derived(all.filter((item) => item.kind === "login"));
  let listed = $derived(section === "logins" || section === "notes");

  function handle(caught: unknown) {
    if (isCommandError(caught) && caught.code === "Locked" && caught.domain === "password") {
      // The vault locked itself: back to the unlock screen.
      onchanged();
      return;
    }
    error = errorMessage(caught);
  }

  async function load() {
    try {
      const listing = await items.listing("password");
      all = listing.items;
      newer = listing.newer;
      error = "";
    } catch (caught) {
      handle(caught);
    }
  }

  async function open(id: string) {
    selected = id;
    mode = "view";
    details = null;
    try {
      details = await items.get(id);
    } catch (caught) {
      handle(caught);
    }
  }

  async function go(place: Place) {
    if (place === "devices") {
      choose("devices");
      return;
    }
    choose("settings");
    await tick();
    document.getElementById(`settings-${place}`)?.scrollIntoView();
  }

  function create() {
    chose = true;
    selected = null;
    details = null;
    mode = "new";
  }

  function choose(next: Section) {
    chose = true;
    section = next;
    selected = null;
    details = null;
    mode = "view";
    query = "";
    // What other devices changed shows when the user looks.
    if (next === "logins" || next === "notes") void load();
    if (next === "settings") void loadRecovery();
  }

  async function saved(id: string) {
    await load();
    await open(id);
  }

  async function remove() {
    if (!selected) return;
    try {
      await items.delete(selected);
      selected = null;
      details = null;
      await load();
    } catch (caught) {
      handle(caught);
    }
  }

  /** How often the list is read again: other devices change the vault too. */
  const RELOAD_MS = 10_000;
  /** How often it is asked whether the vault could be recovered. */
  const RECOVERY_MS = 10 * 60_000;
  /** How recently the user must have been active for a background reload. */
  const ACTIVE_MS = 60_000;

  onMount(() => {
    void Promise.all([load(), loadRecovery()]).then(() => {
      if (!chose && settingUp && all.length === 0) section = "setup";
    });
    const recoveryTimer = setInterval(() => void loadRecovery(), RECOVERY_MS);
    const keys = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      const key = event.key.toLowerCase();
      if (key === "l") {
        event.preventDefault();
        onlock();
      } else if (key === "f" && listed) {
        event.preventDefault();
        search?.focus();
      } else if (key === "n" && listed) {
        event.preventDefault();
        // Not under a question, nor over a form with something typed in it.
        if (mode === "view" && document.querySelector("dialog[open]") === null) create();
      }
    };
    const onFocus = () => void load();
    const timer = setInterval(() => {
      // Not while a form is open: nothing the user types is disturbed, but
      // there is no need either.
      // Only while the user is here: reading the vault counts as using it,
      // and an idle window must let the vault lock itself.
      if (mode === "view" && userActive(ACTIVE_MS, Date.now(), document.visibilityState === "visible")) void load();
    }, RELOAD_MS);
    window.addEventListener("keydown", keys);
    window.addEventListener("focus", onFocus);
    return () => {
      clearInterval(recoveryTimer);
      clearInterval(timer);
      window.removeEventListener("keydown", keys);
      window.removeEventListener("focus", onFocus);
    };
  });

  interface Entry {
    id: Section;
    label: string;
    icon: IconName;
  }

  /** What is in the vault, tools, and what is set once. */
  const groups: Entry[][] = [
    [
      { id: "logins", label: "Logins", icon: "key" },
      { id: "notes", label: "Secure notes", icon: "note" },
      { id: "codes", label: "One-time codes", icon: "clock" },
      { id: "passkeys", label: "Passkeys", icon: "passkey" },
    ],
    [
      { id: "generator", label: "Password generator", icon: "dice" },
      { id: "agents", label: "AI sign-ins", icon: "agent" },
    ],
    [
      { id: "devices", label: "Devices", icon: "devices" },
      { id: "settings", label: "Settings", icon: "settings" },
    ],
  ];

  /** Whether Windows Hello has to open what `id` shows. */
  function locked(id: Section): boolean {
    if (id !== "codes" && id !== "passkeys") return false;
    const domain = domainState(status, id === "codes" ? "totp" : "passkey");
    return domain?.available === true && !domain.unlocked;
  }

  function subtitle(item: Summary): string {
    if (item.username) return item.username;
    const host = item.urls.length > 0 ? hostOf(item.urls[0] ?? "") : "";
    return host;
  }
</script>

{#snippet entryButton(entry: Entry)}
  <button
    class="nav"
    class:active={section === entry.id}
    onclick={() => choose(entry.id)}
    aria-current={section === entry.id ? "page" : undefined}
    title={entry.label}
  >
    <Icon name={entry.icon} />
    <span class="label">{entry.label}</span>
    {#if entry.id === "logins"}<span class="count">{logins.length}</span>{/if}
    {#if entry.id === "notes"}<span class="count">{all.length - logins.length}</span>{/if}
    {#if locked(entry.id)}<span class="closed" title="Opens with Windows Hello"><Icon name="lock" size={14} /></span>{/if}
    {#if entry.id === "settings" && advice}<span class="dot" title={advice}></span>{/if}
  </button>
{/snippet}

<div class="layout" class:listed>
  <nav class="sidebar">
    <div class="brand">
      <Logo />
      <span class="label">ZeroPass</span>
    </div>
    {#if offersSetup}
      <button
        class="nav"
        class:active={section === "setup"}
        onclick={() => choose("setup")}
        aria-current={section === "setup" ? "page" : undefined}
        title="Finish setup"
      >
        <Icon name="check" />
        <span class="label">Finish setup</span>
        <span class="count">{stepsDone(steps)} of {STEP_COUNT}</span>
      </button>
    {/if}
    {#each groups as group, index (index)}
      <ul class:last={index === groups.length - 1}>
        {#each group as entry (entry.id)}
          <li>{@render entryButton(entry)}</li>
        {/each}
      </ul>
    {/each}
    <button class="button lock" onclick={onlock} aria-keyshortcuts="Control+L" title="Lock (Ctrl+L)">
      <Icon name="lock" />
      <span class="label">Lock</span>
      <span class="key-hint" aria-hidden="true">Ctrl+L</span>
    </button>
  </nav>

  {#if listed}
    <section class="list">
      <div class="list-head">
        <label class="search">
          <Icon name="search" size={16} />
          <input
            bind:this={search}
            type="search"
            placeholder="Search"
            bind:value={query}
            aria-label="Search"
            aria-keyshortcuts="Control+F"
          />
          {#if query === ""}<span class="key-hint" aria-hidden="true">Ctrl+F</span>{/if}
        </label>
        <button
          class="button primary new"
          onclick={create}
          aria-label={section === "notes" ? "New secure note" : "New login"}
          aria-keyshortcuts="Control+N"
          title={section === "notes" ? "New secure note" : "New login"}><Icon name="plus" /></button
        >
      </div>
      <ul class="items">
        {#each shown as item (item.id)}
          <li>
            <button class="item" class:active={selected === item.id} onclick={() => void open(item.id)}>
              <Tile title={item.title} />
              <span class="item-text">
                <span class="item-title">{item.title || "(no title)"}</span>
                <span class="item-sub muted">{subtitle(item)}</span>
              </span>
            </button>
          </li>
        {:else}
          <li class="empty muted">
            {#if query}
              Nothing matches “{query}”. Try part of the site’s address.
            {:else if section === "notes"}
              No secure notes yet.
            {:else}
              No logins yet. Add one with +.
            {/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <main class="content">
    {#if advice && section !== "settings" && section !== "setup"}
      <p class="notice warn banner">
        <span>{advice}</span>
        <button class="link" onclick={() => choose("settings")}>Open Settings</button>
      </p>
    {/if}
    {#if error}
      <p class="notice error" role="alert">{error}</p>
    {:else if newer > 0 && listed}
      <p class="notice warn">{newerNotice(newer)}</p>
    {/if}

    {#if section === "setup"}
      <Setup {steps} ongo={(place) => void go(place)} />
    {:else if section === "codes"}
      <Codes domain={domainState(status, "totp")} {logins} {onchanged} />
    {:else if section === "passkeys"}
      <Passkeys domain={domainState(status, "passkey")} {onchanged} />
    {:else if section === "generator"}
      <div class="generator">
        <h2>Password generator</h2>
        <Generator />
      </div>
    {:else if section === "agents"}
      <AgentLog {onchanged} />
    {:else if section === "devices"}
      <Devices {onchanged} />
    {:else if section === "settings"}
      <Settings
        {status}
        {info}
        recovery={recoverable}
        onstate={(found) => (recoverable = found)}
        {onchanged}
      />
    {:else if mode === "new"}
      {#if section === "notes"}
        {#key "new-note"}
          <NoteEditor onsaved={(id) => void saved(id)} oncancel={() => (mode = "view")} />
        {/key}
      {:else}
        {#key "new-login"}
          <LoginForm onsaved={(id) => void saved(id)} oncancel={() => (mode = "view")} />
        {/key}
      {/if}
    {:else if details?.kind === "login"}
      {#if mode === "edit"}
        {#key details.id}
          <LoginForm existing={details} onsaved={(id) => void saved(id)} oncancel={() => (mode = "view")} />
        {/key}
      {:else}
        <LoginView login={details} onedit={() => (mode = "edit")} ondelete={() => void remove()} />
      {/if}
    {:else if details?.kind === "note"}
      {#if mode === "edit"}
        {#key details.id}
          <NoteEditor existing={details} onsaved={(id) => void saved(id)} oncancel={() => (mode = "view")} />
        {/key}
      {:else}
        <NoteView note={details} onedit={() => (mode = "edit")} ondelete={() => void remove()} />
      {/if}
    {:else}
      <div class="placeholder muted">
        {section === "notes" ? "Choose a note, or add one with +." : "Choose a login, or add one with +."}
      </div>
    {/if}
  </main>
</div>

<Toast />

<style>
  .layout {
    height: 100%;
    display: grid;
    grid-template-columns: 208px minmax(0, 1fr);
  }

  .layout.listed {
    grid-template-columns: 208px 280px minmax(0, 1fr);
  }

  .sidebar {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 16px 8px 12px;
    border-right: 1px solid var(--border);
    background: var(--surface);
    min-height: 0;
    overflow-y: auto;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 8px;
    font-size: 15px;
    font-weight: 700;
  }

  .sidebar ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .sidebar ul.last {
    margin-top: auto;
  }

  .nav {
    width: 100%;
    min-height: 36px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }

  .nav:hover {
    background: var(--surface-2);
  }

  .nav.active {
    background: var(--accent-soft);
    color: var(--on-accent-soft);
    font-weight: 600;
  }

  .count,
  .closed {
    margin-left: auto;
    font-size: 12px;
    font-weight: 400;
    color: var(--text-3);
  }

  .dot {
    margin-left: auto;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--warn);
  }

  .lock {
    flex: none;
    justify-content: flex-start;
    gap: 10px;
    padding: 0 10px;
  }

  .lock .key-hint {
    margin-left: auto;
  }

  .list {
    display: flex;
    flex-direction: column;
    border-right: 1px solid var(--border);
    min-height: 0;
  }

  .list-head {
    display: flex;
    gap: 8px;
    padding: 14px 12px 10px;
  }

  .search {
    flex: 1;
    min-width: 0;
    min-height: 36px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 8px 0 10px;
    border: 1px solid var(--control);
    border-radius: var(--radius);
    background: var(--surface);
    color: var(--text-3);
  }

  .search:focus-within {
    border-color: var(--focus);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--focus) 25%, transparent);
  }

  .search input {
    flex: 1;
    width: 0;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
  }

  .search input::placeholder {
    color: var(--text-3);
    opacity: 1;
  }

  .new {
    width: 36px;
    flex: none;
    padding: 0;
  }

  .items {
    list-style: none;
    margin: 0;
    padding: 0 6px 6px;
    overflow: auto;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .item {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 11px;
    min-height: 54px;
    padding: 7px 10px;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .item:hover {
    background: var(--surface-2);
  }

  .item.active {
    background: var(--accent-soft);
  }

  .item-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.4;
  }

  .item-title,
  .item-sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .item-title {
    font-weight: 600;
  }

  .item-sub {
    font-size: 12px;
  }

  .empty {
    padding: 16px 10px;
    font-size: 13px;
  }

  .content {
    padding: 24px 26px;
    overflow: auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .banner {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .link {
    border: 0;
    background: none;
    padding: 0;
    color: inherit;
    font-weight: 600;
    text-decoration: underline;
    white-space: nowrap;
    cursor: pointer;
  }

  .placeholder {
    margin: auto;
  }

  .generator {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 560px;
  }

  /* A narrow window: the menu shrinks to its icons, whose names stay for
     screen readers and as tooltips. */
  @media (max-width: 860px) {
    .layout {
      grid-template-columns: 56px minmax(0, 1fr);
    }

    .layout.listed {
      grid-template-columns: 56px 240px minmax(0, 1fr);
    }

    .sidebar {
      gap: 8px;
      padding-top: 12px;
    }

    .brand {
      padding: 0 7px;
    }

    .label {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }

    .nav,
    .lock {
      position: relative;
      justify-content: center;
      padding: 0;
    }

    .count,
    .closed,
    .lock .key-hint {
      display: none;
    }

    .dot {
      position: absolute;
      top: 6px;
      right: 6px;
    }

    .content {
      padding: 18px;
    }
  }
</style>
