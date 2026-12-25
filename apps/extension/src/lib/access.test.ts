import { describe, expect, it } from "vitest";

import { Access, type AccessWorld } from "./access";

type Reply = Record<string, unknown>;

/** A bridge that wants the token "right" for everything but `check`. */
function world(check: (ticket: unknown, call: number) => Reply | Error) {
  const asked: Reply[] = [];
  const saved: string[] = [];
  let checks = 0;
  const made: AccessWorld = {
    ask: async (request) => {
      asked.push(request);
      if (request.type === "check") {
        const answer = check(request.ticket, ++checks);
        if (answer instanceof Error) throw { code: answer.message, message: "" };
        return answer;
      }
      if (request.type === "open_app") return {};
      if (request.token !== "right") throw { code: "CheckNeeded", message: "confirm this" };
      return { done: request.type };
    },
    load: async () => saved.at(-1) ?? "",
    save: async (token) => {
      saved.push(token);
    },
    wait: async () => {},
  };
  return { access: new Access(made), asked, saved };
}

const types = (asked: Reply[]) => asked.map((request) => request.type);

describe("the confirmation of the browser", () => {
  it("is asked for once, and shown with every request after", async () => {
    const { access, asked, saved } = world(() => ({ token: "right" }));
    await expect(access.confirmed({ type: "fill" })).resolves.toEqual({ done: "fill" });
    expect(types(asked)).toEqual(["fill", "check", "fill"]);
    expect(saved).toEqual(["right"]);
    await access.confirmed({ type: "save" });
    await access.ask({ type: "compare" });
    expect(types(asked).filter((type) => type === "check")).toHaveLength(1);
    expect(asked.at(-1)).toEqual({ type: "compare", token: "right" });
  });

  it("is not asked for by what the user did not do", async () => {
    const { access, asked } = world(() => ({ token: "right" }));
    await expect(access.ask({ type: "compare" })).rejects.toMatchObject({ code: "CheckNeeded" });
    expect(types(asked)).toEqual(["compare"]);
  });

  it("is asked for once by requests made together", async () => {
    const { access, asked } = world(() => ({ token: "right" }));
    await Promise.all([access.confirmed({ type: "fill" }), access.confirmed({ type: "save" })]);
    expect(types(asked).filter((type) => type === "check")).toHaveLength(1);
  });

  it("waits for the application where there is no Windows Hello", async () => {
    const { access, asked } = world((ticket, call) => {
      expect(ticket).toBe(call === 1 ? "" : "t");
      return call < 4 ? { ticket: "t" } : { token: "right" };
    });
    await expect(access.confirmed({ type: "fill" })).resolves.toEqual({ done: "fill" });
    expect(types(asked)).toEqual(["fill", "check", "open_app", "check", "check", "check", "fill"]);
  });

  it("gives nothing when the user says no, or nothing", async () => {
    const refused = world(() => new Error("UserCancelled"));
    await expect(refused.access.confirmed({ type: "fill" })).rejects.toMatchObject({ code: "UserCancelled" });
    expect(refused.saved).toEqual([]);
    const paused = world((_, call) => (call === 1 ? { ticket: "t" } : new Error("CheckPaused")));
    await expect(paused.access.confirmed({ type: "fill" })).rejects.toMatchObject({ code: "CheckPaused" });
    const silent = world(() => ({ ticket: "t" }));
    await expect(silent.access.confirmed({ type: "fill" })).rejects.toMatchObject({ code: "UserCancelled" });
    expect(silent.saved).toEqual([]);
  });
});
