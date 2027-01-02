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

/** Whether the vault is one whose setup was never finished: it has no kit. */
export function needsSetup(recovery: RecoveryStatus): boolean {
  return recovery.kit === null && !recovery.earlier_kit;
}
