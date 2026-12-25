import { describe, expect, it } from "vitest";

import {
  agentOutcome,
  confirmation,
  confirmed,
  domainState,
  errorMessage,
  groupsMatch,
  isCommandError,
  minutesLeft,
  openBackupError,
  pickGroups,
  recoveryAdvice,
  updateWords,
  type AgentRecord,
  type RecoveryStatus,
  type Status,
} from "./api";

describe("errors", () => {
  it("recognises what a command throws", () => {
    const error = { code: "Locked", message: "the password domain is locked", domain: "password" };
    expect(isCommandError(error)).toBe(true);
    expect(errorMessage(error)).toBe("the password domain is locked");
  });

  it("describes anything else", () => {
    expect(isCommandError("text")).toBe(false);
    expect(isCommandError(null)).toBe(false);
    expect(errorMessage(new Error("boom"))).toBe("boom");
    expect(errorMessage("plain")).toBe("plain");
  });
});

describe("status", () => {
  const status: Status = {
    exists: true,
    vault_id: "00",
    device_id: "11",
    domains: [
      { name: "password", available: true, unlocked: true, elsewhere: false },
      { name: "totp", available: true, unlocked: false, elsewhere: false },
    ],
    has_recovery_kit: false,
    sandboxed: true,
  };

  it("finds the state of a domain", () => {
    expect(domainState(status, "password")?.unlocked).toBe(true);
    expect(domainState(status, "totp")?.unlocked).toBe(false);
    expect(domainState(status, "passkey")).toBeUndefined();
  });
});

describe("recovery", () => {
  const key = Array.from({ length: 11 }, (_, index) => `${"0123456789A"[index]}BCD1`).join("-");

  it("asks for two different groups of the key", () => {
    for (let round = 0; round < 200; round += 1) {
      const [first, second] = pickGroups(key);
      expect(first).toBeGreaterThanOrEqual(0);
      expect(second).toBeLessThan(11);
      expect(first).toBeLessThan(second);
    }
  });

  it("reads the groups as a person writes them", () => {
    expect(groupsMatch(key, [0, 10], ["0BCD1", "ABCD1"])).toBe(true);
    expect(groupsMatch(key, [0, 10], [" obcdl ", "abcdi"])).toBe(true);
    expect(groupsMatch(key, [0, 10], ["ABCD1", "0BCD1"])).toBe(false);
    expect(groupsMatch(key, [0, 10], ["0BCD1", ""])).toBe(false);
  });

  const good: RecoveryStatus = {
    kit: { created_ms: 1, device_name: "PC", this_device: true, usable: true },
    earlier_kit: false,
    not_covered: [],
    backup: { folder: null, there: false, last_ms: null, up_to_date: false, overdue: false },
  };

  it("says what is missing, the most important first", () => {
    expect(recoveryAdvice(good)).toBe("");
    expect(recoveryAdvice({ ...good, kit: null })).toContain("no recovery kit yet");
    expect(recoveryAdvice({ ...good, kit: null, earlier_kit: true })).toContain("earlier version");
    const revoked = { ...good, kit: { ...good.kit!, usable: false }, not_covered: ["totp" as const] };
    expect(recoveryAdvice(revoked)).toContain("PC");
    expect(recoveryAdvice({ ...good, not_covered: ["totp", "passkey"] })).toContain(
      "one-time codes and passkeys",
    );
    const late = { ...good.backup, folder: "E:\\", overdue: true };
    expect(recoveryAdvice({ ...good, backup: late })).toContain("No backup");
    expect(recoveryAdvice({ ...good, backup: { ...late, last_ms: 1 } })).toContain("last backup");
  });

  it("tells a wrong key from a wrong file", () => {
    const error = (code: string) => ({ code, message: "m", domain: null });
    expect(openBackupError(error("BackupNotOpened"))).toContain("does not open");
    expect(openBackupError(error("NotABackup"))).toContain("not a ZeroPass backup");
    expect(openBackupError(error("Internal"))).toBe("m");
  });
});

describe("time left", () => {
  it("is told in minutes and seconds, rounded up", () => {
    expect(minutesLeft(120_000)).toBe("2:00");
    expect(minutesLeft(103_000)).toBe("1:43");
    expect(minutesLeft(1)).toBe("0:01");
    expect(minutesLeft(0)).toBe("0:00");
    expect(minutesLeft(-5)).toBe("0:00");
  });
});

describe("the audit log of AI sign-ins", () => {
  const record = (fields: Partial<AgentRecord>): AgentRecord => ({
    id: "00".repeat(16),
    state: "pending",
    origin: "https://github.com",
    title: "GitHub",
    username: "alice",
    agent: "claude-code 2.1.0",
    requested_ms: 1,
    requested_on: "Desk",
    here: true,
    decided_ms: 0,
    decided_by: "",
    decided_here: false,
    ended_ms: 0,
    remaining_ms: 0,
    failure: "",
    revocable: false,
    ...fields,
  });

  it("tells how each request stands, and who decided", () => {
    expect(agentOutcome(record({ remaining_ms: 5000 }))).toBe("Waits for an answer");
    expect(agentOutcome(record({}))).toBe("Not answered in time");
    expect(agentOutcome(record({ state: "approved", decided_ms: 2, decided_here: true, decided_by: "Desk" }))).toBe(
      "Approved here, not started yet",
    );
    expect(agentOutcome(record({ state: "signing_in", decided_ms: 2, decided_by: "Phone" }))).toBe(
      "Approved on Phone; ZeroPass is signing in",
    );
    expect(agentOutcome(record({ state: "signed_in", decided_ms: 2, decided_here: true }))).toBe(
      "Approved here; ZeroPass signed in",
    );
    expect(agentOutcome(record({ state: "failed", decided_ms: 2, decided_here: true, failure: "needs_user" }))).toBe(
      "Approved here; ZeroPass could not sign in: a step only you can take",
    );
    expect(agentOutcome(record({ state: "failed", failure: "something new" }))).toBe(
      "Approved; ZeroPass could not sign in: the site did not accept it",
    );
    expect(agentOutcome(record({ state: "used", decided_ms: 2, decided_by: "Phone" }))).toBe(
      "Approved on Phone, filled in",
    );
    expect(agentOutcome(record({ state: "expired", decided_ms: 2, decided_by: "Phone" }))).toBe(
      "Approved on Phone, not started in time",
    );
    expect(agentOutcome(record({ state: "expired" }))).toBe("Not answered in time");
    expect(agentOutcome(record({ state: "denied", decided_ms: 2, decided_here: true }))).toBe("Denied here");
    expect(agentOutcome(record({ state: "cancelled" }))).toBe("Cancelled by the agent");
    expect(agentOutcome(record({ state: "revoked" }))).toBe("Revoked");
    // Another device's request, answered here: that device follows on sync.
    expect(
      agentOutcome(record({ here: false, requested_on: "Phone", decided_ms: 2, decided_here: true, decided_by: "Desk" })),
    ).toBe("Answered here; Phone follows when it syncs");
  });
});

describe("update checks", () => {
  it("are told in a sentence", () => {
    expect(
      updateWords({
        status: "available",
        installed: "0.1.0",
        version: "0.1.1",
        notes: "https://github.com/funame11/ZeroPass/releases/tag/v0.1.1",
      }),
    ).toBe("ZeroPass 0.1.1 is available (this is 0.1.0).");
    expect(updateWords({ status: "up-to-date", installed: "0.1.1" })).toBe("ZeroPass 0.1.1 is up to date.");
    expect(updateWords({ status: "unavailable", installed: "0.1.1", reason: "no-key" })).toMatch(/holds no key/);
    expect(updateWords({ status: "unavailable", installed: "0.1.1", reason: "no-release" })).toMatch(
      /^No release of ZeroPass/,
    );
    expect(updateWords({ status: "off" })).toMatch(/turned off/);
    expect(updateWords({ status: "skipped" })).toMatch(/less than 20 hours ago/);
    expect(updateWords({ status: "error", installed: "0.1.1", error: "offline" })).toBe(
      "ZeroPass could not check for updates: offline",
    );
    expect(updateWords({ status: "not-checked" })).toBe("This build of ZeroPass does not check for updates.");
  });
});

describe("confirming with the master password", () => {
  const needed = { code: "PasswordNeeded", message: "", domain: null };
  const wrong = { code: "WrongPassword", message: "", domain: null };

  function asking(answers: (string | null)[]) {
    const problems: string[] = [];
    confirmation.ask = async (problem) => {
      problems.push(problem);
      return answers.shift() ?? null;
    };
    return problems;
  }

  it("is not asked for when nothing needs it", async () => {
    const problems = asking([]);
    await expect(confirmed(async () => "done")).resolves.toBe("done");
    expect(problems).toEqual([]);
  });

  it("asks again after a wrong password, then does it once", async () => {
    const problems = asking(["guess", "right"]);
    const tried: string[] = [];
    const result = confirmed(
      () => Promise.reject(needed),
      async (password) => {
        tried.push(password);
        if (password !== "right") throw wrong;
        return "done";
      },
    );
    await expect(result).resolves.toBe("done");
    expect(tried).toEqual(["guess", "right"]);
    expect(problems).toEqual(["", "That is not the master password."]);
  });

  it("does nothing when the user cancels, or on another error", async () => {
    asking([null]);
    await expect(confirmed(() => Promise.reject(needed))).rejects.toMatchObject({ code: "UserCancelled" });
    const problems = asking([]);
    await expect(confirmed(() => Promise.reject(wrong))).rejects.toBe(wrong);
    expect(problems).toEqual([]);
  });
});
