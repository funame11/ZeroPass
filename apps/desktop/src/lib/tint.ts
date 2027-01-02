/** How many colours Tile.svelte has for the tile of an item (`.t0` and on). */
export const TINTS = 6;

/** The colour of an item's tile: the same for the same title, everywhere. */
export function tintOf(title: string): number {
  // FNV-1a: spreads over so few colours, unlike a plain sum.
  let hash = 0x811c9dc5;
  for (const char of title.trim().toLowerCase()) hash = Math.imul(hash ^ (char.codePointAt(0) ?? 0), 0x01000193) >>> 0;
  return hash % TINTS;
}

/** What stands on the tile: the first character, as a person sees it. */
export function initialOf(title: string): string {
  const [first] = new Intl.Segmenter(undefined, { granularity: "grapheme" }).segment(title.trim());
  return first?.segment.toUpperCase() ?? "?";
}
