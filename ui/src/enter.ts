// The way in, begun beside the app's code rather than after it (`main.tsx`): the token for the page's one-time nonce, then
// the settings the first render reads. Static imports would hold the token request behind them, so there are none.

/** The nonce in `?n=` for this run's token; null with none, or one the kernel would not honour. The address keeps its query until `open` (`app.tsx`): `Shell` reads its door there as it is imported. */
async function token(): Promise<string | null> {
  const nonce = new URLSearchParams(location.search).get("n");
  if (!nonce) return null;
  const answer = await fetch("/app/token", { method: "POST", headers: { "x-taji-nonce": nonce } });
  return answer.ok ? ((await answer.json()) as { token: string }).token : null;
}

/** Whether the page holds a token, its settings read under it. */
export async function enter(): Promise<boolean> {
  const [held, { holdToken, loadSettings }] = await Promise.all([token(), import("@taji/plugin/host")]);
  if (held === null) return false;
  holdToken(held);
  await loadSettings();
  return true;
}
