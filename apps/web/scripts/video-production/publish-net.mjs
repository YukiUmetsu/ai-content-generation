/** Network parts that the YouTube and TikTok draft uploads share: bounded retries, PKCE,
 *  the loopback sign-in listener and file chunks. Errors never name a URL, because upload URLs are capabilities. */
import { createHash, randomBytes } from "node:crypto";
import { open } from "node:fs/promises";
import { createServer } from "node:http";
import { setTimeout as pause } from "node:timers/promises";

const RETRY_STATUS = new Set([500, 502, 503, 504]);

/** Stop one platform for this run: a quota, a cap, a refused token or a network that does not answer. */
export class PlatformStop extends Error {}

/** One request, tried at most `attempts` times on a network error or a 500, 502, 503 or 504 answer. */
export async function requestWithRetry(fetchImpl, url, init, { attempts = 3, sleep = pause, timeoutMs = 60_000, what = "the request" } = {}) {
  for (let attempt = 1; ; attempt++) {
    let response = null;
    try {
      response = await fetchImpl(url, { ...init, redirect: "manual", signal: AbortSignal.timeout(timeoutMs) });
    } catch {
      if (attempt >= attempts) throw new PlatformStop(`${what} got no answer after ${attempts} tries. Run the command again later.`);
    }
    if (response && (!RETRY_STATUS.has(response.status) || attempt >= attempts)) return response;
    await response?.body?.cancel().catch(() => {});
    await sleep(1000 * 4 ** (attempt - 1));
  }
}

/** The JSON body of an answer, or null when it has none. */
export async function jsonBody(response) {
  try { return JSON.parse(await response.text()); } catch { return null; }
}

export const formBody = (fields) => new URLSearchParams(Object.entries(fields).filter(([, value]) => value !== undefined && value !== ""));

export const randomToken = (bytes = 32) => randomBytes(bytes).toString("base64url");
/** RFC 7636 S256: base64url of the SHA-256 of the verifier. */
export const challengeS256 = (verifier) => createHash("sha256").update(verifier).digest("base64url");
/** TikTok's desktop Login Kit page asks for the hex SHA-256 of the verifier. */
export const challengeHex = (verifier) => createHash("sha256").update(verifier).digest("hex");

/** The time limit for one upload request: one minute, plus one second for each 50 KB. */
export const uploadTimeoutMs = (bytes) => 60_000 + Math.ceil(bytes / 50);

/** The video file is not the approved video now. */
export class VideoChanged extends Error {
  constructor() { super("The video file changed after the approval. The CLI did not send its last bytes. Approve the new file, then upload again."); }
}

/** Reads the chunks of one video and hashes the bytes that go out. Before it gives the chunk that ends the
 *  video, it proves that the bytes are the approved bytes. If not, it throws VideoChanged. */
export function approvedChunks(path, { size, sha256 }, read = readChunk) {
  let hash = null, next = 0;
  return async (start, end) => {
    try {
      if (!hash || start !== next) {
        // A step back, or a run that continues an earlier upload: hash the bytes before `start` again.
        hash = createHash("sha256");
        for (let at = 0; at < start; at += 8 * 1024 * 1024) hash.update(await read(path, at, Math.min(at + 8 * 1024 * 1024, start)));
      }
      const bytes = await read(path, start, end);
      hash.update(bytes);
      next = end;
      if (end < size) return bytes;
      const same = hash.digest("hex") === sha256;
      hash = null;
      if (same) return bytes;
    } catch { /* A file that became shorter is not the approved file. */ }
    throw new VideoChanged();
  };
}

/** Bytes [start, end) of a file. */
export async function readChunk(path, start, end) {
  const handle = await open(path, "r");
  try {
    const buffer = Buffer.alloc(end - start);
    let read = 0;
    while (read < buffer.length) {
      const { bytesRead } = await handle.read(buffer, read, buffer.length - read, start + read);
      if (!bytesRead) throw Error("The video file became shorter during the upload.");
      read += bytesRead;
    }
    return buffer;
  } finally { await handle.close(); }
}

/** Listen on 127.0.0.1 for the browser's return from a sign-in page.
 *  Only an answer with the expected state ends the wait, so another local page cannot give a code. */
export async function startOAuthListener({ port = 0, timeoutMs = 5 * 60_000 } = {}) {
  let settle;
  const result = new Promise((resolveResult, reject) => { settle = { resolve: resolveResult, reject }; });
  let expectedState = null;
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://127.0.0.1");
    const reply = (status, text) => { response.writeHead(status, { "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" }); response.end(text); };
    if (request.method !== "GET" || !["/callback", "/callback/"].includes(url.pathname)) return reply(404, "Not found.");
    if (!expectedState || url.searchParams.get("state") !== expectedState) return reply(400, "This sign-in answer does not match the waiting command.");
    const error = url.searchParams.get("error");
    const code = url.searchParams.get("code");
    if (error || !code) {
      reply(400, "ContentGen: the sign-in did not finish. Look at the terminal.");
      settle.reject(Error(`The sign-in did not finish: ${error ?? "no code"}${url.searchParams.get("error_description") ? ` (${url.searchParams.get("error_description")})` : ""}.`));
      return;
    }
    reply(200, "ContentGen: the sign-in finished. You can close this tab.");
    settle.resolve(code);
  });
  await new Promise((resolveListen, reject) => { server.once("error", reject); server.listen(port, "127.0.0.1", resolveListen); });
  const redirectUri = `http://127.0.0.1:${server.address().port}/callback/`;
  return {
    redirectUri,
    async waitForCode(state) {
      expectedState = state;
      const timer = setTimeout(() => settle.reject(Error("The sign-in did not finish in 5 minutes.")), timeoutMs);
      try { return await result; } finally { clearTimeout(timer); }
    },
    close: () => new Promise(resolveClose => { server.closeAllConnections?.(); server.close(() => resolveClose()); }),
  };
}
