import { describe, expect, it } from "vitest";

import { initialOf, TINTS, tintOf } from "./tint";

describe("the tile of an item", () => {
  it("keeps its colour whatever the case and the spaces around", () => {
    expect(tintOf(" GitHub ")).toBe(tintOf("github"));
    for (const title of ["", "a", "City library", "図書館", "🔑"]) {
      expect(tintOf(title)).toBeGreaterThanOrEqual(0);
      expect(tintOf(title)).toBeLessThan(TINTS);
    }
  });

  it("shows the first character whole", () => {
    expect(initialOf("github")).toBe("G");
    expect(initialOf("  図書館")).toBe("図");
    expect(initialOf("👩‍💻 work")).toBe("👩‍💻");
    expect(initialOf("  ")).toBe("?");
  });
});
