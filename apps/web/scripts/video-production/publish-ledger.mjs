/** The publish ledger: each approval, and the state of each upload target.
 *  It holds upload session URLs, so it is written with mode 0600. It holds no OAuth token. */
import { randomBytes } from "node:crypto";
import { chmod, link, mkdir, open, readFile, rename, unlink, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

/** One ledger for each user, not for each checkout, so that a second worktree cannot send a video again. */
export const DEFAULT_LEDGER = process.platform === "darwin"
  ? join(homedir(), "Library", "Application Support", "ContentGen", "publish", "ledger.json")
  : join(process.env.XDG_DATA_HOME || join(homedir(), ".local", "share"), "contentgen", "publish", "ledger.json");
const KIND = "contentgen-publish-ledger";

const emptyLedger = () => ({ kind: KIND, schemaVersion: 1, approvals: [], targets: {} });

/** Read the ledger. A missing file is an empty ledger. A damaged file throws: it is never replaced. */
export async function readLedger(path) {
  let text;
  try { text = await readFile(path, "utf8"); } catch (error) {
    if (error.code === "ENOENT") return emptyLedger();
    throw error;
  }
  let ledger;
  try { ledger = JSON.parse(text); } catch { throw Error(`The ledger ${path} is not valid JSON. Repair it by hand. The CLI does not replace it.`); }
  if (ledger?.kind !== KIND || ledger.schemaVersion !== 1 || !Array.isArray(ledger.approvals) || typeof ledger.targets !== "object" || ledger.targets === null || Array.isArray(ledger.targets))
    throw Error(`The ledger ${path} is not a schemaVersion 1 ${KIND}.`);
  return ledger;
}

async function writeLedger(path, ledger) {
  await mkdir(dirname(path), { recursive: true, mode: 0o700 });
  const temp = `${path}.${randomBytes(6).toString("hex")}.tmp`;
  const handle = await open(temp, "wx", 0o600);
  try {
    await handle.writeFile(`${JSON.stringify(ledger, null, 2)}\n`);
    await handle.sync();
  } finally { await handle.close(); }
  try {
    await rename(temp, path);
    await chmod(path, 0o600);
  } catch (error) {
    await unlink(temp).catch(() => {});
    throw error;
  }
}

function alive(pid) {
  try { process.kill(pid, 0); return true; } catch (error) { return error.code === "EPERM"; }
}

/** The lock file appears with its process ID in one step (a hard link), so no process reads an empty lock.
 *  The CLI never removes a lock of another process: two processes that both remove a dead lock can both get in. */
async function lock(path) {
  const lockPath = `${path}.lock`;
  const mine = String(process.pid);
  await mkdir(dirname(path), { recursive: true, mode: 0o700 });
  const temp = `${lockPath}.${randomBytes(6).toString("hex")}.tmp`;
  await writeFile(temp, mine, { flag: "wx", mode: 0o600 });
  try {
    await link(temp, lockPath);
  } catch (error) {
    if (error.code !== "EEXIST") throw error;
    const pid = Number(await readFile(lockPath, "utf8").catch(() => ""));
    if (Number.isInteger(pid) && pid > 0 && alive(pid))
      throw Error(`Another publish command (process ${pid}) uses the ledger ${path}. Wait for it to stop. If process ${pid} is not a publish command, delete ${lockPath}.`);
    throw Error(`An earlier publish command (process ${pid || "unknown"}) stopped and left the lock ${lockPath}. If no publish command runs now, delete that file, then run the command again.`);
  } finally { await unlink(temp).catch(() => {}); }
  return async () => {
    if (await readFile(lockPath, "utf8").catch(() => "") === mine) await unlink(lockPath).catch(() => {});
  };
}

/** Run `work(ledger, save)` with the ledger locked. `save` writes the ledger at once, so a crash keeps each state change. */
export async function withLedger(path, work) {
  const release = await lock(path);
  try {
    const ledger = await readLedger(path);
    return await work(ledger, () => writeLedger(path, ledger));
  } finally { await release(); }
}
