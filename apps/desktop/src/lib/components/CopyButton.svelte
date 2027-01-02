<script lang="ts">
  import { errorMessage, items, type CopyField } from "../api";
  import { copiedToast } from "../toast.svelte";
  import Icon from "./Icon.svelte";

  let {
    id,
    field,
    label = "Copy",
    look = "plain",
    onerror,
  }: {
    id: string;
    field: CopyField;
    label?: string;
    /** `icon`: only the picture, for what is copied less often. */
    look?: "plain" | "primary" | "icon";
    onerror?: (message: string) => void;
  } = $props();

  const WORDS: Record<CopyField, string> = {
    password: "Password",
    username: "User name",
    note: "Note",
    code: "Code",
  };

  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function copy() {
    try {
      await items.copy(id, field);
      copied = true;
      copiedToast(WORDS[field]);
      clearTimeout(timer);
      timer = setTimeout(() => (copied = false), 2500);
    } catch (caught) {
      onerror?.(errorMessage(caught));
    }
  }

  let words = $derived(copied ? "Copied" : label);
</script>

<button
  class={look === "icon" ? "icon-button" : "button"}
  class:primary={look === "primary"}
  type="button"
  onclick={() => void copy()}
  aria-label={look === "icon" ? words : undefined}
  title={`${look === "icon" ? `${label}. ` : ""}Copies to the clipboard, kept out of its history; cleared after 30 seconds`}
>
  <Icon name={copied ? "check" : "copy"} size={look === "icon" ? 18 : 16} />
  {#if look !== "icon"}{words}{/if}
</button>
