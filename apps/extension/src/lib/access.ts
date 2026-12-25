// The user's confirmation that this browser may use the logins
// (docs/spec/extension.md §13): a token the vault daemon gives once the user
// confirmed, kept in memory until the browser closes, and shown with every
// request. Never given to a page or a content script.

import { failed, type BridgeError } from "./protocol";

type Reply = Record<string, unknown>;

/** How often a bridge that waits for the user is asked again. */
const EVERY_MS = 1500;
/** How long the user has to answer in the application. */
const WAIT_MS = 150_000;

/** What this needs from the background; replaced in tests. */
export interface AccessWorld {
  /** Asks the bridge. */
  ask(request: Reply): Promise<Reply>;
  /** The token kept for this browser session, or "". */
  load(): Promise<string>;
  save(token: string): Promise<void>;
  wait(ms: number): Promise<void>;
}

export class Access {
  private confirming: Promise<void> | null = null;

  constructor(private readonly world: AccessWorld) {}

  /** Asks the bridge, showing the token if there is one. */
  async ask(request: Reply): Promise<Reply> {
    const token = await this.world.load();
    return this.world.ask(token === "" ? request : { ...request, token });
  }

  /** As `ask`; if it needs the user's confirmation, asks for that first. */
  async confirmed(request: Reply): Promise<Reply> {
    try {
      return await this.ask(request);
    } catch (error) {
      if (failed(error).code !== "CheckNeeded") throw error;
    }
    await this.confirm();
    return this.ask(request);
  }

  /** Has the user confirm this browser; whoever asks meanwhile waits along. */
  confirm(): Promise<void> {
    this.confirming ??= this.obtain().finally(() => {
      this.confirming = null;
    });
    return this.confirming;
  }

  private async obtain(): Promise<void> {
    let ticket = "";
    for (let waited = 0; waited <= WAIT_MS; waited += EVERY_MS) {
      const reply = await this.world.ask({ type: "check", ticket });
      if (typeof reply.token === "string" && reply.token !== "") {
        await this.world.save(reply.token);
        return;
      }
      const given = typeof reply.ticket === "string" ? reply.ticket : "";
      if (ticket === "") {
        // Without Windows Hello the application asks for the master password.
        await this.world.ask({ type: "open_app" });
      } else if (given !== ticket) {
        // The user said no, or was not asked in time.
        break;
      }
      ticket = given;
      await this.world.wait(EVERY_MS);
    }
    const error: BridgeError = {
      code: "UserCancelled",
      message: "This was not confirmed in ZeroPass.",
    };
    throw error;
  }
}
