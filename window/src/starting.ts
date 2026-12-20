// The starting page: what the window shows while the kernel boots. The kernel logs each step a person waits on to
// `<state dir>/taji.log` under `taji::boot` (`engine/crates/taji/src/boot.rs` `Step`), a file the window already reads
// (`quit.ts`); the page shows the newest step logged since the wait began, and past `LATE_MS` where the log is.

/** How long a start may take before the page says it is taking longer: a first start on Windows took 19 s to listen. */
export const LATE_MS = 30_000;

/** A `data:` page of `html` on the window's own background: the starting page and each message the window shows in place of `/app/`. */
export const page = (html: string) =>
  `data:text/html;charset=utf-8,${encodeURIComponent(
    `<title>Taji</title><body style="margin:0;height:100vh;display:grid;place-items:center;background:#0f0f0f;color:#8a8f98;font:14px system-ui">${html}</body>`,
  )}`;

export const escape = (words: string) => words.replace(/[<&"]/g, (c) => (c === "<" ? "&lt;" : c === "&" ? "&amp;" : "&quot;"));

/** The words of the newest `taji::boot` line in `log` stamped at or after `since` (ms), else none: a line from a run before this wait is not this boot's. */
export function stepOf(log: string, since: number): string | undefined {
  const floor = Math.floor(since / 1000) * 1000;
  for (const [, stamp, words] of [...log.matchAll(/^\[(\S+Z) INFO +taji::boot\] (.+)$/gm)].reverse()) {
    if (Date.parse(stamp as string) >= floor) return words as string;
  }
  return undefined;
}

/** The page's body: the step, as a sentence, then where the log is once the wait is `late`. */
export function startingHtml(step: string | undefined, late: boolean, log: string): string {
  const words = step ? `${step[0]?.toUpperCase()}${step.slice(1)}…` : "Starting Taji…";
  const longer = late ? `<p style="margin:8px 0 0;font-size:12px">This is taking longer than usual. Taji's log is ${escape(log)}</p>` : "";
  return `<div style="max-width:480px;text-align:center"><p style="margin:0">${escape(words)}</p>${longer}</div>`;
}
