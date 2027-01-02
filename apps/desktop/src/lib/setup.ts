import type { RecoveryStatus } from "./api";

/** What a new vault needs so that it can be got back, and to be of use. */
export interface SetupSteps {
  kit: boolean;
  backups: boolean;
  logins: boolean;
}

export function setupSteps(recovery: RecoveryStatus | null, items: number): SetupSteps {
  return {
    kit: recovery?.kit?.usable === true,
    backups: recovery !== null && recovery.backup.folder !== null,
    logins: items > 0,
  };
}

/** How many steps are done; the first, creating the vault, always is. */
export function stepsDone(steps: SetupSteps): number {
  return 1 + [steps.kit, steps.backups, steps.logins].filter(Boolean).length;
}

export const STEP_COUNT = 4;

/**
 * Whether the setup of the vault was not finished: it has no kit, or the kit
 * was made here and no folder for backups was chosen. On the other devices of
 * the vault a folder is not asked for: one device that makes backups is enough.
 */
export function needsSetup(recovery: RecoveryStatus): boolean {
  if (recovery.kit === null) return !recovery.earlier_kit;
  return recovery.kit.usable && recovery.kit.this_device && recovery.backup.folder === null;
}
