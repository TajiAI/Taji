// The `taji` skill's copies, Claude Code's and the shared ~/.agents/skills one
// `register` lays for the other agents, laid again from Taji's home at the
// bridge's start when the home's `digest` (what the boot laid, `taji::resources`)
// is not the one a copy was laid from: a copy an older install left would
// otherwise shadow the skill this kernel ships. No copy, or no home digest (a
// dev launch), lays nothing.
import { cpSync, existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

/** `true` when it laid any copy again. */
export function relaySkill(env: NodeJS.ProcessEnv = process.env, home: string = homedir()): boolean {
  const taji = env.TAJI_HOME || join(home, ".taji");
  const from = join(taji, "skills", "taji");
  const want = read(join(taji, "digest"));
  if (want === null || !existsSync(from)) return false;
  let laid = false;
  for (const dir of [".claude", ".agents"]) {
    const copy = join(home, dir, "skills", "taji");
    if (!existsSync(copy) || read(join(copy, "digest")) === want) continue;
    rmSync(copy, { recursive: true, force: true });
    cpSync(from, copy, { recursive: true });
    writeFileSync(join(copy, "digest"), want);
    laid = true;
  }
  return laid;
}

function read(path: string): string | null {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return null;
  }
}
