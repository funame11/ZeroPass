// Whether a click on ZeroPass's own box in a page is one the user meant
// (docs/spec/extension.md §7.1). `isTrusted` says that the user clicked, not
// that they saw what they clicked: a page can make the box transparent, lay
// something over it, or bring it up under the pointer at the last moment.

/** How long a box must have been showing before it takes a click. */
export const SETTLE_MS = 400;
/** How often the browser looks at whether the box can be seen, at most. */
const LOOK_MS = 100;

type Look = IntersectionObserverEntry & { isVisible?: boolean };

/** Whether the page has changed how `host`, or anything around it, is drawn. */
export function isAltered(host: Element): boolean {
  const view = host.ownerDocument.defaultView;
  if (!view) return true;
  for (let node: Element | null = host; node; node = node.parentElement) {
    const style = view.getComputedStyle(node);
    if (style.display === "none" || style.visibility === "hidden") return true;
    if (Number.parseFloat(style.opacity || "1") < 1) return true;
    for (const property of ["filter", "clip-path", "mask-image", "transform", "scale", "rotate", "translate"]) {
      const value = style.getPropertyValue(property);
      if (value !== "" && value !== "none") return true;
    }
    const blend = style.getPropertyValue("mix-blend-mode");
    if (blend !== "" && blend !== "normal") return true;
  }
  return false;
}

/** Watches one box, inside the closed shadow root of `host`. */
export class ClickGuard {
  private shownAt = performance.now();
  private readonly observer: IntersectionObserver | null = null;
  /** What the browser says about the box; `null` where it cannot tell. */
  private visible: boolean | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly box: HTMLElement,
  ) {
    // Chrome and Edge tell whether anything covers or changes the box, even
    // what lets clicks through. Firefox does not: only `isAltered` and what
    // lies under the pointer are left there.
    if (typeof IntersectionObserverEntry !== "undefined" && "isVisible" in IntersectionObserverEntry.prototype) {
      this.visible = false;
      const options = { trackVisibility: true, delay: LOOK_MS } as IntersectionObserverInit;
      this.observer = new IntersectionObserver((looks: Look[]) => {
        this.visible = looks.at(-1)?.isVisible === true;
      }, options);
      this.observer.observe(box);
    }
  }

  /** The box shows something new: the user needs time to see it. */
  redrawn(): void {
    this.shownAt = performance.now();
  }

  /** Whether to act on a click on a button of the box. */
  accepts(event: MouseEvent): boolean {
    // Only the user's own click: not one the page made up.
    if (!event.isTrusted) return false;
    if (performance.now() - this.shownAt < SETTLE_MS) return false;
    // A click with the keyboard has no place (`detail` is 0).
    const covered =
      event.detail > 0 && this.host.ownerDocument.elementFromPoint(event.clientX, event.clientY) !== this.host;
    if (this.visible !== false && !covered && !isAltered(this.host)) return true;
    this.refuse();
    return false;
  }

  stop(): void {
    this.observer?.disconnect();
  }

  /** Says why nothing happens, for a page that does this without bad intent. */
  private refuse(): void {
    if (this.box.querySelector(".refused")) return;
    const note = document.createElement("div");
    note.className = "refused";
    note.style.cssText = "padding: 8px 10px; font-size: 12px;";
    note.textContent = "ZeroPass did not take this click: this page covers this box or changes how it looks.";
    this.box.append(note);
  }
}
