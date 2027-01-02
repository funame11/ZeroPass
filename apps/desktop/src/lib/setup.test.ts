import { describe, expect, it } from "vitest";

import type { RecoveryStatus } from "./api";
import { needsSetup, setupSteps, stepsDone } from "./setup";

const NEW: RecoveryStatus = {
  kit: null,
  earlier_kit: false,
  not_covered: [],
  backup: { folder: null, there: false, last_ms: null, up_to_date: false, overdue: false },
};
const KIT = { created_ms: 1, device_name: "PC", this_device: true, usable: true };

describe("the first steps of a vault", () => {
  it("counts the vault itself, then what is there", () => {
    expect(stepsDone(setupSteps(null, 0))).toBe(1);
    expect(stepsDone(setupSteps(NEW, 0))).toBe(1);
    expect(stepsDone(setupSteps({ ...NEW, kit: KIT }, 3))).toBe(3);
    expect(stepsDone(setupSteps({ ...NEW, kit: KIT, backup: { ...NEW.backup, folder: "E:\\" } }, 3))).toBe(4);
  });

  it("does not count a kit that is not used any more", () => {
    expect(setupSteps({ ...NEW, kit: { ...KIT, usable: false } }, 0).kit).toBe(false);
  });

  it("is asked for until a folder for backups is chosen, where the kit was made", () => {
    expect(needsSetup({ ...NEW, kit: KIT })).toBe(true);
    expect(needsSetup({ ...NEW, kit: KIT, backup: { ...NEW.backup, folder: "E:\\" } })).toBe(false);
    expect(needsSetup({ ...NEW, kit: { ...KIT, this_device: false } })).toBe(false);
  });

  it("is asked for without a kit, but not instead of the advice about an old one", () => {
    expect(needsSetup(NEW)).toBe(true);
    expect(needsSetup({ ...NEW, earlier_kit: true })).toBe(false);
    expect(needsSetup({ ...NEW, kit: { ...KIT, usable: false } })).toBe(false);
  });
});
