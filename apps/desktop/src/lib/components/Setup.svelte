<script lang="ts">
  // The first steps with a new vault: one at a time, the next one open.
  import { STEP_COUNT, stepsDone, type SetupSteps } from "../setup";
  import Icon from "./Icon.svelte";

  export type Place = "recovery" | "backups" | "import" | "devices";

  let { steps, ongo }: { steps: SetupSteps; ongo: (place: Place) => void } = $props();

  interface Step {
    done: boolean;
    title: string;
    text: string;
    action?: { label: string; place: Place };
  }

  let all: Step[] = $derived([
    { done: true, title: "Create your vault", text: "Opened by your master password." },
    {
      done: steps.kit,
      title: "Make a recovery kit",
      text: "You write one key down on paper. It replaces a forgotten master password and opens your backups. Have a pen ready; Windows Hello asks you to confirm up to twice.",
      action: { label: "Make a recovery kit", place: "recovery" },
    },
    {
      done: steps.backups,
      title: "Choose a folder for backups",
      text: steps.kit
        ? "Best on another drive, such as a USB drive. ZeroPass makes a backup there once a day if something changed."
        : "Best on another drive. Needs the recovery kit first.",
      action: steps.kit ? { label: "Choose a folder", place: "backups" } : undefined,
    },
    {
      done: steps.logins,
      title: "Bring your passwords",
      text: "From Chrome, Edge, Firefox, Bitwarden or 1Password. Or add them one by one under Logins.",
      action: { label: "Import", place: "import" },
    },
  ]);
  let next = $derived(all.findIndex((step) => !step.done));
  let done = $derived(stepsDone(steps) === STEP_COUNT);
  let extension = $state(false);
</script>

<section class="setup">
  <header>
    <h2>{done ? "Your vault is set up." : "Your vault is ready. Make sure you can get it back."}</h2>
    <p class="muted">ZeroPass has no server, so nobody can reset your master password for you.</p>
  </header>

  <ol class="rows">
    {#each all as step, index (step.title)}
      <li class:next={index === next} class:done={step.done} aria-current={index === next ? "step" : undefined}>
        <span class="mark">
          {#if step.done}<Icon name="check" size={16} /><span class="visually-hidden">Done:</span>{:else}{index + 1}{/if}
        </span>
        <div class="text">
          <h3>{step.title}</h3>
          {#if !step.done || index === 0}<p>{step.text}</p>{/if}
          {#if index === next && step.action}
            {@const place = step.action.place}
            <div><button class="button primary" onclick={() => ongo(place)}>{step.action.label}</button></div>
          {/if}
        </div>
        {#if !step.done && index !== next && step.action}
          {@const place = step.action.place}
          <button class="button ghost" onclick={() => ongo(place)}>{step.action.label}</button>
        {/if}
      </li>
    {/each}
  </ol>

  <section class="later">
    <h3>When you are ready</h3>
    <div class="actions">
      <button class="button" aria-expanded={extension} onclick={() => (extension = !extension)}>
        <Icon name="globe" size={16} />Add the browser extension
      </button>
      <button class="button" onclick={() => ongo("devices")}><Icon name="devices" size={16} />Add another device</button>
    </div>
    {#if extension}
      <div class="card how">
        <p>It fills in your logins. It is not in the browsers’ stores yet, so load it from the installed copy.</p>
        <p>
          <strong>Chrome or Edge</strong>: open <span class="mono">chrome://extensions</span> or
          <span class="mono">edge://extensions</span>, turn on <strong>Developer mode</strong>, choose
          <strong>Load unpacked</strong> and pick
          <span class="mono path">C:\Program Files\ZeroPass\browser-extension\chrome</span>.
        </p>
        <p>
          <strong>Firefox</strong>: open <span class="mono">about:debugging#/runtime/this-firefox</span>, choose
          <strong>Load Temporary Add-on</strong> and pick
          <span class="mono path">C:\Program Files\ZeroPass\browser-extension\firefox\manifest.json</span>. Firefox
          forgets it when it closes.
        </p>
      </div>
    {/if}
  </section>
</section>

<style>
  .setup {
    display: flex;
    flex-direction: column;
    gap: 20px;
    max-width: 720px;
  }

  header {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  h2 {
    font-size: 22px;
  }

  li {
    display: flex;
    align-items: center;
    gap: 14px;
    min-height: 62px;
    padding: 10px 18px;
  }

  li:first-child {
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
  }

  li:last-child {
    border-radius: 0 0 var(--radius-lg) var(--radius-lg);
  }

  .next {
    align-items: flex-start;
    padding-block: 18px;
    background: var(--accent-soft);
  }

  .mark {
    width: 28px;
    height: 28px;
    flex: none;
    display: grid;
    place-items: center;
    border: 1.5px solid var(--control);
    border-radius: 50%;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-2);
  }

  .next .mark {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--accent-text);
  }

  .done .mark {
    border-color: transparent;
    background: var(--ok-soft);
    color: var(--ok);
  }

  .text {
    flex: 1;
    min-width: 0;
  }

  .text h3 {
    font-size: 14px;
    line-height: 1.5;
  }

  .text p {
    font-size: 13px;
    color: var(--text-3);
  }

  .next .text {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .next h3 {
    font-size: 16px;
  }

  .next p {
    font-size: 14px;
    color: var(--text-2);
  }

  .next .button {
    margin-top: 6px;
  }

  .later,
  .how {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .later h3 {
    font-size: 14px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .how {
    padding: 16px;
    box-shadow: none;
    font-size: 13px;
  }

  .path {
    overflow-wrap: anywhere;
    user-select: all;
  }
</style>
