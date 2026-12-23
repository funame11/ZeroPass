import { afterEach, describe, expect, it, vi } from "vitest";

import { ClickGuard, isAltered, SETTLE_MS } from "./guard";

function box(): { host: HTMLElement; box: HTMLElement; around: HTMLElement } {
  const around = document.createElement("div");
  const host = document.createElement("zeropass-test");
  const inner = document.createElement("div");
  host.attachShadow({ mode: "closed" }).append(inner);
  around.append(host);
  document.body.append(around);
  return { host, box: inner, around };
}

/** A click as the browser would report it, over `under`. */
function click(under: Element | null, trusted = true): MouseEvent {
  document.elementFromPoint = () => under;
  return { isTrusted: trusted, detail: 1, clientX: 10, clientY: 10 } as MouseEvent;
}

afterEach(() => {
  vi.useRealTimers();
  document.body.replaceChildren();
});

describe("a click on a box of ZeroPass", () => {
  it("counts once the box has been showing for a moment", () => {
    vi.useFakeTimers({ toFake: ["performance"] });
    const shown = box();
    const guard = new ClickGuard(shown.host, shown.box);
    expect(guard.accepts(click(shown.host))).toBe(false);
    vi.advanceTimersByTime(SETTLE_MS);
    expect(guard.accepts(click(shown.host))).toBe(true);
    expect(guard.accepts(click(shown.host, false))).toBe(false);
    guard.redrawn();
    expect(guard.accepts(click(shown.host))).toBe(false);
  });

  it("does not count under something else", () => {
    vi.useFakeTimers({ toFake: ["performance"] });
    const shown = box();
    const guard = new ClickGuard(shown.host, shown.box);
    vi.advanceTimersByTime(SETTLE_MS);
    expect(guard.accepts(click(shown.around))).toBe(false);
    expect(shown.box.textContent).toContain("did not take this click");
  });

  it("does not count when the page changed how the box looks", () => {
    const shown = box();
    expect(isAltered(shown.host)).toBe(false);
    for (const [property, value] of [
      ["opacity", "0.01"],
      ["filter", "opacity(0)"],
      ["clip-path", "inset(50%)"],
      ["transform", "scale(0.01)"],
      ["visibility", "hidden"],
    ] as const) {
      for (const element of [shown.host, shown.around]) {
        element.style.setProperty(property, value);
        expect(isAltered(shown.host), property).toBe(true);
        element.style.removeProperty(property);
      }
    }
    expect(isAltered(shown.host)).toBe(false);
  });
});
