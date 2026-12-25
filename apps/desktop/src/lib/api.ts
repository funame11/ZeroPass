// The commands of the application (src-tauri/src/commands.rs). Every call
// goes to the Rust side of this program, which asks the vault daemon; the page
// itself reaches nothing else.

import { invoke } from "@tauri-apps/api/core";

export type DomainName = "password" | "totp" | "passkey";

export interface DomainState {
  name: DomainName;
  available: boolean;
  unlocked: boolean;
  /** For a domain this device does not have: other devices seem to have it. */
  elsewhere: boolean;
}

export interface Status {
  exists: boolean;
  vault_id: string;
  device_id: string;
  domains: DomainState[];
  has_recovery_kit: boolean;
  sandboxed: boolean;
}

export interface AppInfo {
  version: string;
  vault_path: string;
}

/** What a failed command throws. */
export interface CommandError {
  /** The daemon's error code (`Locked`, `WrongPassword`, ...), or `Client`. */
  code: string;
  message: string;
  domain: DomainName | null;
}

export function isCommandError(value: unknown): value is CommandError {
  return (
    typeof value === "object" &&
    value !== null &&
    "code" in value &&
    "message" in value
  );
}

/**
 * Asks the user for the master password, to confirm something; `null` if they
 * would not. Set by App.svelte.
 */
export const confirmation: {
  ask: ((problem: string) => Promise<string | null>) | null;
} = { ask: null };

/**
 * Runs what the daemon may want confirmed with the master password first (on a
 * device without Windows Hello): then the user is asked for it, and `again`
 * does it with the password.
 */
export async function confirmed<T>(
  run: () => Promise<T>,
  again: (password: string) => Promise<T> = async (password) => {
    await invoke<void>("confirm_password", { password });
    return run();
  },
): Promise<T> {
  let problem = "";
  let attempt = run;
  for (;;) {
    try {
      return await attempt();
    } catch (caught) {
      const code = isCommandError(caught) ? caught.code : "";
      const wrong = code === "WrongPassword" && attempt !== run;
      if (confirmation.ask === null || !(wrong || (code === "PasswordNeeded" && attempt === run))) throw caught;
      problem = wrong ? "That is not the master password." : "";
    }
    const password = await confirmation.ask(problem);
    if (password === null) {
      const cancelled: CommandError = { code: "UserCancelled", message: "Not confirmed. Nothing was done.", domain: null };
      throw cancelled;
    }
    attempt = () => again(password);
  }
}

/** A message for the user, whatever was thrown. */
export function errorMessage(error: unknown): string {
  if (isCommandError(error)) {
    return error.message;
  }
  if (error instanceof Error) {
    return error.message;
  }
  return String(error);
}

/** The minimum length of a master password (zp-vault). */
export const MIN_MASTER_PASSWORD_CHARS = 12;

export function domainState(
  status: Status,
  name: DomainName,
): DomainState | undefined {
  return status.domains.find((domain) => domain.name === name);
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  status: () => invoke<Status>("status"),
  createVault: (password: string, withoutHardware = false) =>
    invoke<Status>("create_vault", { password, withoutHardware }),
  /** Makes the one-time code or passkey domain on this device (ADR-0011). */
  setUpDomain: (domain: DomainName) => invoke<Status>("set_up_domain", { domain }),
  unlock: (domain: DomainName, password?: string) =>
    invoke<void>("unlock", { domain, password: password ?? null }),
  lock: (domain?: DomainName) => invoke<void>("lock", { domain: domain ?? null }),
  uiReady: () => invoke<void>("ui_ready"),
};

export type ItemKind = "login" | "note" | "totp" | "passkey" | "unknown";

/** What a list shows of an item. No secrets. */
export interface Summary {
  id: string;
  kind: ItemKind;
  title: string;
  username: string;
  urls: string[];
}

export type Details =
  | {
      kind: "login";
      id: string;
      title: string;
      username: string;
      urls: string[];
      notes: string;
      has_password: boolean;
    }
  | { kind: "note"; id: string; title: string; body: string }
  | {
      kind: "totp";
      id: string;
      issuer: string;
      account: string;
      digits: number;
      period: number;
      login_id: string | null;
    }
  | { kind: "passkey"; id: string; rp_id: string; user_name: string };

export interface LoginInput {
  title: string;
  username: string;
  /** `null` keeps the current password of an existing login. */
  password: string | null;
  urls: string[];
  notes: string;
}

export interface NoteInput {
  title: string;
  body: string;
}

export interface Code {
  code: string;
  seconds_remaining: number;
}

export interface GeneratorOptions {
  length: number;
  lowercase: boolean;
  uppercase: boolean;
  digits: boolean;
  symbols: boolean;
  avoid_ambiguous: boolean;
}

export interface Generated {
  password: string;
  bits: number;
}

export type CopyField = "password" | "username" | "note" | "code";

/** The items of a domain, and how many this device cannot show. */
export interface Listing {
  items: Summary[];
  /** Items written with keys that have not reached this device (ADR-0011). */
  unreadable: number;
  /** Items of kinds that only a newer version of ZeroPass knows. */
  newer: number;
}

/** What to say about the items a newer version of ZeroPass made. */
export function newerNotice(count: number): string {
  const made = count === 1 ? "1 item was" : `${count} items were`;
  return `${made} made by a newer version of ZeroPass on another device. Update ZeroPass on this PC to see ${count === 1 ? "it" : "them"}.`;
}

export const items = {
  listing: (domain: DomainName) => invoke<Listing>("list_items", { domain }),
  get: (id: string) => confirmed(() => invoke<Details>("get_item", { id })),
  revealPassword: (id: string) => confirmed(() => invoke<string>("reveal_password", { id })),
  copy: (id: string, field: CopyField) => confirmed(() => invoke<void>("copy", { id, field })),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  addLogin: (login: LoginInput) => invoke<string>("add_login", { login }),
  updateLogin: (id: string, login: LoginInput) =>
    confirmed(() => invoke<void>("update_login", { id, login })),
  addNote: (note: NoteInput) => invoke<string>("add_note", { note }),
  updateNote: (id: string, note: NoteInput) => confirmed(() => invoke<void>("update_note", { id, note })),
  addTotp: (uri: string, loginId: string | null) =>
    invoke<string>("add_totp", { uri, loginId }),
  delete: (id: string) => confirmed(() => invoke<void>("delete_item", { id })),
  totpCode: (id: string) => invoke<Code>("totp_code", { id }),
  generate: (options: GeneratorOptions) =>
    invoke<Generated>("generate_password", { options }),
  createRecoveryKit: (replace: boolean) =>
    confirmed(() => invoke<string>("create_recovery_kit", { replace })),
  changeMasterPassword: (current: string, next: string) =>
    invoke<void>("change_master_password", { current, new: next }),
};

export interface Device {
  id: string;
  name: string;
  state: "this" | "active" | "revoked";
  changes_held: number;
}

export interface SyncStatus {
  running: boolean;
  syncing: boolean;
  not_syncing_because: string;
  transports: string[];
  problems: string[];
  lan_endpoints: string[];
}

export interface SyncReport {
  other_devices: number;
  results: { name: string; sent: number; received: number; error: string }[];
}

export type PairProgress =
  | { stage: "idle" }
  | { stage: "starting" }
  | {
      stage: "waiting";
      code: string;
      qr: string;
      lifetime_secs: number;
      transports: string[];
      problems: string[];
    }
  | { stage: "confirm"; device_id: string; name: string; keys_only: boolean }
  | {
      stage: "done";
      device_id: string;
      name: string;
      keys_only: boolean;
      first_sync_error: string;
      sent: number;
      received: number;
    }
  | { stage: "failed"; message: string }
  | { stage: "cancelled" };

/** What receiving the one-time code and passkey keys achieved (ADR-0011). */
export interface KeysReceived {
  domains: DomainName[];
  first_sync_error: string;
}

export interface Joined {
  vault_id: string;
  first_sync_error: string;
  sent: number;
  received: number;
}

export const devices = {
  list: () => invoke<Device[]>("list_devices"),
  revoke: (id: string, evenWithoutKeys = false) =>
    confirmed(() => invoke<void>("revoke_device", { id, evenWithoutKeys })),
  syncStatus: (start: boolean) => invoke<SyncStatus>("sync_status", { start }),
  syncNow: (seconds: number) => invoke<SyncReport>("sync_now", { seconds }),
  pairStart: () =>
    confirmed(
      () => invoke<void>("pair_start", { password: null }),
      (password) => invoke<void>("pair_start", { password }),
    ),
  pairProgress: () => invoke<PairProgress>("pair_progress"),
  pairAnswer: (approved: boolean) => invoke<void>("pair_answer", { approved }),
  pairCancel: () => invoke<void>("pair_cancel"),
  join: (code: string, name: string, password: string, withoutHardware = false) =>
    invoke<Joined>("join_vault", { code, name, password, withoutHardware }),
  defaultName: () => invoke<string>("default_device_name"),
  receiveKeys: (code: string) => invoke<KeysReceived>("receive_keys", { code }),
};

export type ImportPreview =
  | { kind: "cancelled" }
  | { kind: "zeropass"; file: string }
  | {
      kind: "other";
      file: string;
      format: string;
      logins: number;
      notes: number;
      totp: number;
      skipped: number;
    };

export interface ImportResult {
  logins: number;
  notes: number;
  totp: number;
  passkeys: number;
  failures: string[];
}

export interface ExportResult {
  path: string | null;
  logins: number;
  notes: number;
  totp: number;
  passkeys: number;
}

export const transfer = {
  choose: () => invoke<ImportPreview>("import_choose"),
  confirm: (passphrase?: string) =>
    invoke<ImportResult>("import_confirm", { passphrase: passphrase ?? null }),
  cancel: () => invoke<void>("import_cancel"),
  export: (passphrase: string) => confirmed(() => invoke<ExportResult>("export_vault", { passphrase })),
};

/** The recovery kit and the backups of the vault (ADR-0017). */
export interface RecoveryStatus {
  kit: {
    created_ms: number;
    device_name: string;
    this_device: boolean;
    /** Not if the device that made it was revoked. */
    usable: boolean;
  } | null;
  /** A kit of an earlier version, which opens copies of this vault file only. */
  earlier_kit: boolean;
  /** Parts of the vault that the kit does not open. */
  not_covered: DomainName[];
  backup: {
    folder: string | null;
    /** Whether the folder can be reached now: a drive may be unplugged. */
    there: boolean;
    last_ms: number | null;
    up_to_date: boolean;
    /** The last good backup is more than 30 days old, or there is none. */
    overdue: boolean;
  };
}

/** What a backup file holds. */
export interface BackupContents {
  vault_id: string;
  created_ms: number;
  device_name: string;
  domains: { name: DomainName; items: number; unreadable: number; newer: number }[];
}

export const recovery = {
  status: () => invoke<RecoveryStatus>("recovery_status"),
  /** `null` if the dialog was closed. */
  chooseFolder: () => invoke<RecoveryStatus | null>("backup_choose_folder"),
  stop: () => invoke<RecoveryStatus>("backup_stop"),
  backUp: () =>
    invoke<{ path: string; left_out: number; recovery: RecoveryStatus }>("backup_now"),
  /** The name of the file chosen to be opened; `null` if the dialog was closed. */
  chooseFile: () => invoke<string | null>("backup_choose_file"),
  /** Opens the chosen file and tells what it holds. Restores nothing. */
  open: (key: string) => invoke<BackupContents>("backup_open", { key }),
  /** Starts the vault anew here from the chosen file. */
  restore: (key: string, password: string, name: string, withoutHardware = false) =>
    invoke<Status>("backup_restore", { key, password, name, withoutHardware }),
  forget: () => invoke<void>("backup_forget"),
  /** A new master password with the recovery key; nothing else changes. */
  resetPassword: (key: string, password: string) =>
    invoke<Status>("reset_master_password", { key, password }),
};

/** The parts of the vault, as the user knows them. */
export const DOMAIN_WORDS: Record<DomainName, string> = {
  password: "Logins and secure notes",
  totp: "One-time codes",
  passkey: "Passkeys",
};

/** `1 item`, `2 items`. */
export function countWords(count: number, what: string): string {
  return `${count} ${what}${count === 1 ? "" : "s"}`;
}

/** A time as this computer writes it. */
export function dateTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

/** What the user has to do so that the vault can be recovered; "" if nothing. */
export function recoveryAdvice(status: RecoveryStatus): string {
  if (status.kit === null) {
    return status.earlier_kit
      ? "Your recovery kit is of an earlier version of ZeroPass and cannot open backups. Make a new one."
      : "This vault has no recovery kit yet. Without one, a forgotten master password or a lost device can mean that the vault is lost.";
  }
  if (!status.kit.usable) {
    return `The device that made the recovery kit (${status.kit.device_name}) was removed from the vault, so the kit is not used any more. Make a new one.`;
  }
  if (status.not_covered.length > 0) {
    const parts = status.not_covered.map((name) => DOMAIN_WORDS[name].toLowerCase()).join(" and ");
    return `The recovery kit does not cover your ${parts}. Make a new one.`;
  }
  if (status.backup.overdue) {
    return status.backup.last_ms === null
      ? "No backup has been made in the folder you chose yet."
      : `The last backup is from ${dateTime(status.backup.last_ms)}. Plug in its drive, or choose another folder.`;
  }
  return "";
}

/** Two different groups of a recovery key to ask for. */
export function pickGroups(key: string): [number, number] {
  const count = key.trim().split("-").length;
  const random = crypto.getRandomValues(new Uint32Array(2));
  const first = (random[0] ?? 0) % count;
  const second = (first + 1 + ((random[1] ?? 0) % (count - 1))) % count;
  return first < second ? [first, second] : [second, first];
}

/** As a recovery key is read: any case, O for 0, I and L for 1. */
function normalGroup(text: string): string {
  return text
    .toUpperCase()
    .replace(/[\s-]/g, "")
    .replace(/O/g, "0")
    .replace(/[IL]/g, "1");
}

/** Whether `typed` are the groups `asked` for of `key`. */
export function groupsMatch(key: string, asked: [number, number], typed: [string, string]): boolean {
  const groups = key.trim().split("-").map(normalGroup);
  return asked.every((group, index) => groups[group] === normalGroup(typed[index] ?? ""));
}

/** Why a backup could not be opened or restored. */
export function openBackupError(error: unknown): string {
  if (isCommandError(error)) {
    if (error.code === "BackupNotOpened") {
      return "This recovery key does not open this backup. A backup opens with the recovery key that was valid when it was made. If the key is right, the file is damaged: try another one.";
    }
    if (error.code === "NotABackup") return "That file is not a ZeroPass backup.";
    if (error.code === "UserCancelled") return "Windows Hello was cancelled. Nothing was restored.";
  }
  return errorMessage(error);
}

/** The state of a sign-in request of an AI agent (docs/spec/broker.md §5.1). */
export type AgentState =
  | "pending"
  | "approved"
  | "signing_in"
  | "signed_in"
  | "failed"
  | "used"
  | "denied"
  | "expired"
  | "cancelled"
  | "revoked"
  | "unknown";

/** A sign-in request of an AI agent: no secret in it. */
export interface AgentRequest {
  id: string;
  state: AgentState;
  origin: string;
  title: string;
  username: string;
  /** The name the agent gives itself: nobody checked it. */
  agent: string;
  remaining_ms: number;
  /** Whether this device approved or denied it. */
  decided_here: boolean;
}

export const agents = {
  /** What this device received and waits or is approved, as of a second ago. */
  requests: () => invoke<AgentRequest[]>("agent_requests"),
  /**
   * Approves (after Windows Hello, or `password` where there is none) or
   * denies. Answers the request as it is afterwards.
   */
  decide: (requestId: string, approve: boolean, password?: string) =>
    invoke<AgentRequest>("agent_decide", { requestId, approve, password: password ?? null }),
  /** How a request ended, if the audit log can be read (unlocked). */
  outcome: (requestId: string) => invoke<AgentRequest | null>("agent_outcome", { requestId }),
  /** The audit log: every device's requests, the newest first; `limit` 0 for all. */
  log: (limit: number) => invoke<AgentRecord[]>("agent_log", { limit }),
  /**
   * Ends a request at once, or every one still open (no `requestId`). One
   * another device received ends when that device syncs.
   */
  revoke: (requestId?: string) => invoke<void>("agent_revoke", { requestId: requestId ?? null }),
};

/** The browser extension, on a device without Windows Hello. */
export const browserAccess = {
  /** Whether it waits for the user to confirm it here, as of a second ago. */
  waits: () => invoke<boolean>("browser_waits"),
  /** Lets it use the logins, with the master password; without, it may not. */
  answer: (password: string | null) => invoke<void>("browser_admit", { password }),
};

/** A record of the audit log of sign-in requests: no secret in it. */
export interface AgentRecord {
  id: string;
  state: AgentState;
  origin: string;
  title: string;
  username: string;
  /** The name the agent gives itself: nobody checked it. */
  agent: string;
  requested_ms: number;
  /** The device that received it, by name. */
  requested_on: string;
  /** Whether this device received it. */
  here: boolean;
  decided_ms: number;
  /** The device that approved or denied it, by name; empty if none. */
  decided_by: string;
  decided_here: boolean;
  ended_ms: number;
  remaining_ms: number;
  /** Why signing in failed, if it did (docs/spec/broker.md §7.4). */
  failure: string;
  /** Whether it may still wait, be approved, or be signing in. */
  revocable: boolean;
}

/** Why ZeroPass could not sign in, in a few words (docs/spec/broker.md §7.4). */
export function failureWords(failure: string): string {
  switch (failure) {
    case "no_form":
      return "no sign-in page found";
    case "needs_user":
      return "a step only you can take";
    case "not_sent":
      return "the form could not be sent";
    case "left":
      return "the tab was closed";
    case "timeout":
      return "it took too long";
    default:
      return "the site did not accept it";
  }
}

/** How a record of the audit log stands, in a few words. */
export function agentOutcome(record: AgentRecord): string {
  const by = record.decided_here ? " here" : record.decided_by ? ` on ${record.decided_by}` : "";
  switch (record.state) {
    case "pending":
      if (record.decided_ms !== 0 && !record.here) return `Answered${by}; ${record.requested_on} follows when it syncs`;
      return record.remaining_ms > 0 ? "Waits for an answer" : "Not answered in time";
    case "approved":
      return `Approved${by}, not started yet`;
    case "signing_in":
      return `Approved${by}; ZeroPass is signing in`;
    case "signed_in":
      return `Approved${by}; ZeroPass signed in`;
    case "failed":
      return `Approved${by}; ZeroPass could not sign in: ${failureWords(record.failure)}`;
    case "used":
      return `Approved${by}, filled in`;
    case "denied":
      return `Denied${by}`;
    case "expired":
      return record.decided_ms !== 0 ? `Approved${by}, not started in time` : "Not answered in time";
    case "cancelled":
      return "Cancelled by the agent";
    case "revoked":
      return "Revoked";
    default:
      return "Unknown";
  }
}

/** `m:ss`, rounded up. */
export function minutesLeft(ms: number): string {
  const seconds = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** What a check for updates found (docs/spec/update.md §6.6, §8). */
export type UpdateStatus =
  | { status: "available"; installed: string; version: string; notes: string }
  | { status: "up-to-date"; installed: string }
  | { status: "unavailable"; installed: string; reason: string }
  | { status: "off" }
  | { status: "skipped" }
  | { status: "error"; installed: string; error: string }
  | { status: "not-checked" };

/** Whether ZeroPass checks for updates when it opens. */
export interface UpdateSettings {
  automatic: boolean;
  /** When it last checked, in seconds since 1970; null if never. */
  last_check: number | null;
  installed: string;
}

/**
 * Update checks, through zp-update, installed beside the application: the
 * application itself has no network connection.
 */
export const updates = {
  /** Checks as ZeroPass does when it opens (`automatic`), or now. */
  check: (automatic: boolean) => invoke<UpdateStatus>("update_check", { automatic }),
  /**
   * The settings, after turning the checks when ZeroPass opens on or off if
   * `automatic` is given; null without zp-update (a development build).
   */
  settings: (automatic?: boolean) =>
    invoke<UpdateSettings | null>("update_settings", { automatic: automatic ?? null }),
  /**
   * Downloads, checks and runs the setup of the newer version. Its installer
   * ends ZeroPass, and the setup offers to open the new version; so this
   * returns only when ZeroPass was not updated, with what zp-update said.
   */
  install: () => invoke<string>("update_install"),
};

/** What a check for updates found, in a sentence. */
export function updateWords(found: UpdateStatus): string {
  switch (found.status) {
    case "available":
      return `ZeroPass ${found.version} is available (this is ${found.installed}).`;
    case "up-to-date":
      return `ZeroPass ${found.installed} is up to date.`;
    case "unavailable":
      return found.reason === "no-release"
        ? "No release of ZeroPass with update information has been published yet."
        : "This build of ZeroPass cannot check for updates: it holds no key to check them with.";
    case "off":
      return "Checking for updates when ZeroPass opens is turned off.";
    case "skipped":
      return "ZeroPass checked for updates less than 20 hours ago.";
    case "error":
      return `ZeroPass could not check for updates: ${found.error}`;
    case "not-checked":
      return "This build of ZeroPass does not check for updates.";
  }
}
