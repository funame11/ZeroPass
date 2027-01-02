// The short message at the bottom of the window after something was copied.

/** How long a message stays. */
const SHOWN_MS = 4000;

export const toast: { message: string } = $state({ message: "" });

let timer: ReturnType<typeof setTimeout> | undefined;

/** Says that `what` was copied, and what becomes of the clipboard. */
export function copiedToast(what: string): void {
  toast.message = `${what} copied. ZeroPass empties the clipboard in 30 seconds.`;
  clearTimeout(timer);
  timer = setTimeout(() => (toast.message = ""), SHOWN_MS);
}
