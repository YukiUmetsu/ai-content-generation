/** The publish ledger: each approval, and the state of each upload target.
 *  It holds upload session URLs, so it is written with mode 0600. It holds no OAuth token. */
import { randomBytes } from "node:crypto";
import { chmod, mkdir, open, readFile, rename, unlink } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = fileURLToPath(new URL("../../../../", import.meta.url));
export const DEFAULT_LEDGER = join(repoRoot, "data", "publish", "ledger.json");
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
  if (ledger?.kind !== KIND || ledger.schemaVersion !== 1 || !Array.isArray(ledger.approvals) || typeof ledger.targets !== "object" || ledger.targets === null)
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

async function lock(path) {
  const lockPath = `${path}.lock`;
  await mkdir(dirname(path), { recursive: true, mode: 0o700 });
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      const handle = await open(lockPath, "wx", 0o600);
      await handle.writeFile(String(process.pid));
      await handle.close();
      return () => unlink(lockPath).catch(() => {});
    } catch (error) {
      if (error.code !== "EEXIST") throw error;
      const pid = Number(await readFile(lockPath, "utf8").catch(() => ""));
      // A lock with no live process is left by a crash. Take it over once.
      if (Number.isInteger(pid) && pid > 0 && alive(pid)) throw Error(`Another publish command (process ${pid}) uses the ledger ${path}. Wait for it to stop.`);
      await unlink(lockPath).catch(() => {});
    }
  }
  throw Error(`The ledger lock ${lockPath} cannot be taken.`);
}

/** Run `work(ledger, save)` with the ledger locked. `save` writes the ledger at once, so a crash keeps each state change. */
export async function withLedger(path, work) {
  const release = await lock(path);
  try {
    const ledger = await readLedger(path);
    return await work(ledger, () => writeLedger(path, ledger));
  } finally { await release(); }
}
