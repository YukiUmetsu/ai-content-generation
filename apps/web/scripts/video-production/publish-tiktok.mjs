/** TikTok: sign in, refresh the access token, and send one video to the creator's inbox as a draft.
 *  The upload flow takes no caption: https://developers.tiktok.com/doc/content-posting-api-reference-upload-video */
import { setTimeout as pause } from "node:timers/promises";
import { PlatformStop, VideoChanged, approvedChunks, formBody, jsonBody, readChunk as readFileChunk, requestWithRetry, uploadTimeoutMs } from "./publish-net.mjs";

export const TIKTOK_ENDPOINTS = Object.freeze({
  auth: "https://www.tiktok.com/v2/auth/authorize/",
  token: "https://open.tiktokapis.com/v2/oauth/token/",
  init: "https://open.tiktokapis.com/v2/post/publish/inbox/video/init/",
  status: "https://open.tiktokapis.com/v2/post/publish/status/fetch/",
});
const TIKTOK_SCOPE = "video.upload";
const SINGLE_CHUNK_MAX = 64 * 1000 * 1000;
const CHUNK = 16 * 1024 * 1024;
const STOP_CODES = new Set(["access_token_invalid", "scope_not_authorized", "rate_limit_exceeded", "spam_risk_too_many_pending_share",
  "spam_risk_too_many_posts", "spam_risk_user_banned_from_posting", "reached_active_user_cap", "internal_error"]);
const IN_INBOX = new Set(["SEND_TO_USER_INBOX", "PUBLISH_COMPLETE"]);

/** The chunk plan of the media transfer guide: one chunk up to 64 MB, else 16 MiB chunks and a larger last chunk.
 *  16 MiB gives a video above 64 MB at least 3 chunks, so no chunk is larger than 64 MB. */
export function tiktokChunks(size) {
  if (size <= SINGLE_CHUNK_MAX) return { chunkSize: size, count: 1 };
  return { chunkSize: CHUNK, count: Math.floor(size / CHUNK) };
}

export function tiktokAuthorizeUrl({ clientKey, redirectUri, state, challenge, endpoints = TIKTOK_ENDPOINTS }) {
  const url = new URL(endpoints.auth);
  url.search = new URLSearchParams({
    client_key: clientKey, scope: TIKTOK_SCOPE, response_type: "code", redirect_uri: redirectUri,
    state, code_challenge: challenge, code_challenge_method: "S256",
  }).toString();
  return url.toString();
}

async function tokenRequest(fields, { fetch, sleep, endpoints }) {
  const response = await requestWithRetry(fetch, endpoints.token, {
    method: "POST", headers: { "content-type": "application/x-www-form-urlencoded" }, body: formBody(fields),
  }, { sleep, what: "The TikTok sign-in" });
  const body = await jsonBody(response);
  if (response.ok && typeof body?.access_token === "string" && typeof body.refresh_token === "string") {
    if (!String(body.scope ?? "").split(",").includes(TIKTOK_SCOPE)) throw new PlatformStop(`TikTok did not give the ${TIKTOK_SCOPE} permission. Run "connect tiktok" again and allow it.`);
    return body;
  }
  const reason = typeof body?.error === "string" ? body.error : `HTTP ${response.status}`;
  throw new PlatformStop(`TikTok refused the sign-in (${reason}${body?.log_id ? `, log ${body.log_id}` : ""}). Run "connect tiktok" again.`);
}

export async function tiktokExchangeCode({ clientKey, clientSecret, code, verifier, redirectUri, fetch = globalThis.fetch, sleep = pause, endpoints = TIKTOK_ENDPOINTS }) {
  const body = await tokenRequest({ client_key: clientKey, client_secret: clientSecret, code, code_verifier: verifier, redirect_uri: redirectUri, grant_type: "authorization_code" }, { fetch, sleep, endpoints });
  return { refreshToken: body.refresh_token, openId: body.open_id };
}

/** TikTok gives a new refresh token at each refresh and ends the old one. The caller must save it before it uses the access token. */
export async function tiktokAccessToken({ clientKey, clientSecret, refreshToken, fetch = globalThis.fetch, sleep = pause, endpoints = TIKTOK_ENDPOINTS }) {
  const body = await tokenRequest({ client_key: clientKey, client_secret: clientSecret, refresh_token: refreshToken, grant_type: "refresh_token" }, { fetch, sleep, endpoints });
  return { accessToken: body.access_token, refreshToken: body.refresh_token };
}

/** One TikTok API call. Gives `{ data }` or `{ error: { code, message, logId } }`. */
async function api(url, payload, { accessToken, fetch, sleep, what }) {
  const response = await requestWithRetry(fetch, url, {
    method: "POST", headers: { authorization: `Bearer ${accessToken}`, "content-type": "application/json; charset=UTF-8" }, body: JSON.stringify(payload),
  }, { sleep, what });
  const body = await jsonBody(response);
  const code = body?.error?.code;
  if (response.ok && code === "ok") return { data: body.data ?? {} };
  return { error: { code: code ?? (response.status >= 500 ? "internal_error" : `http_${response.status}`), message: String(body?.error?.message ?? "").slice(0, 300), logId: body?.error?.log_id ?? body?.error?.logid } };
}

const stopFor = (error) => new PlatformStop(`TikTok stopped uploads for now (${error.code}${error.message ? `: ${error.message}` : ""}). The remaining videos stay unsent. Run upload again later.`);

export async function tiktokPostStatus({ publishId, accessToken, fetch = globalThis.fetch, sleep = pause, endpoints = TIKTOK_ENDPOINTS }) {
  return api(endpoints.status, { publish_id: publishId }, { accessToken, fetch, sleep, what: "The TikTok status request" });
}

/** Apply one status answer to the entry. Gives true when the entry reached a final state. */
export function applyTiktokStatus(entry, data) {
  if (IN_INBOX.has(data.status)) {
    entry.state = "done";
    entry.remote = { ...entry.remote, status: data.status };
    delete entry.error;
    delete entry.uploadUrl;
    return true;
  }
  if (data.status === "FAILED") {
    entry.state = "failed";
    entry.error = { reason: data.fail_reason ?? "FAILED", message: "TikTok could not take the video." };
    delete entry.uploadUrl;
    return true;
  }
  return false;
}

/** Send one target to the inbox. The entry changes state as the upload moves, and `save` writes it at each change.
 *  Throws PlatformStop when TikTok must stop for this run. */
export async function uploadToTiktok({ entry, target, accessToken, save, fetch = globalThis.fetch, sleep = pause, readChunk = readFileChunk,
  endpoints = TIKTOK_ENDPOINTS, pollEveryMs = 5000, pollTimes = 24 }) {
  const { size: total, mime } = target.video;
  const chunk = approvedChunks(target.video.path, target.video, readChunk);
  // The upload URL must be on TikTok's API domain, with the scheme of the init request.
  const onUploadHost = (url) => {
    try {
      const upload = new URL(url), api = new URL(endpoints.init);
      return upload.protocol === api.protocol && (upload.host === api.host || upload.hostname.endsWith(`.${api.hostname.split(".").slice(-2).join(".")}`));
    } catch { return false; }
  };
  const status = () => tiktokPostStatus({ publishId: entry.remote.publishId, accessToken, fetch, sleep, endpoints });
  const poll = async () => {
    entry.state = "processing";
    delete entry.uploadUrl;
    await save();
    for (let i = 0; i < pollTimes; i++) {
      await sleep(pollEveryMs);
      const answer = await status().catch(() => null);
      // No answer after the request's own tries: the network is down. "status --allow-network" asks again later.
      if (!answer) return;
      if (answer.data && applyTiktokStatus(entry, answer.data)) return save();
    }
    // Still in processing: "status --allow-network" asks again later.
  };

  if (["sending", "processing"].includes(entry.state) && entry.remote?.publishId) {
    // A run before this one stopped during the upload: ask TikTok about it.
    const answer = await status();
    if (answer.data && applyTiktokStatus(entry, answer.data)) return save();
    if (answer.data && (entry.state === "processing" || answer.data.uploaded_bytes === total)) return poll();
    if (answer.error && STOP_CODES.has(answer.error.code)) throw stopFor(answer.error);
    // After the last bytes went out, a status that is not final does not prove that no draft comes: the byte count can lag.
    if (entry.finalChunkSent) {
      entry.state = "uncertain";
      entry.error = { reason: answer.error?.code ?? answer.data?.status ?? "unknown", message: "The CLI sent the last bytes, and TikTok does not confirm the upload. The inbox can have this video." };
      return save();
    }
    // The old upload never got its last bytes, so it cannot make a draft. Start a new one.
  }

  const { chunkSize, count } = tiktokChunks(total);
  entry.state = "starting";
  delete entry.error;
  await save();
  const started = await api(endpoints.init, { source_info: { source: "FILE_UPLOAD", video_size: total, chunk_size: chunkSize, total_chunk_count: count } },
    { accessToken, fetch, sleep, what: "The TikTok upload request" });
  if (started.error || typeof started.data.publish_id !== "string" || !onUploadHost(started.data.upload_url)) {
    entry.state = "pending";
    const error = started.error ?? { code: "no_upload_url", message: "TikTok gave no usable upload URL." };
    if (STOP_CODES.has(error.code) || !started.error) { await save(); throw stopFor(error); }
    entry.state = "failed";
    entry.error = { reason: error.code, message: error.message, logId: error.logId };
    return save();
  }
  entry.state = "sending";
  entry.remote = { publishId: started.data.publish_id };
  entry.uploadUrl = started.data.upload_url;
  entry.finalChunkSent = false;
  await save();

  let finalLost = false;   // a send of the last bytes got no answer, so TikTok can have them all
  for (let index = 0; index < count; index++) {
    const start = index * chunkSize;
    const end = index === count - 1 ? total - 1 : start + chunkSize - 1;
    const last = index === count - 1;
    let body;
    try { body = await chunk(start, end + 1); } catch (error) {
      if (!(error instanceof VideoChanged)) throw error;
      // The last bytes did not go out, so this upload makes no draft.
      entry.state = "failed";
      entry.error = { reason: "video-changed", message: error.message };
      delete entry.uploadUrl;
      return save();
    }
    if (last) { entry.finalChunkSent = true; await save(); }
    let answer = null;
    for (let attempt = 1; attempt <= 3; attempt++) {
      try {
        answer = await fetch(entry.uploadUrl, { method: "PUT", redirect: "manual", signal: AbortSignal.timeout(uploadTimeoutMs(body.length)),
          headers: { "content-type": mime, "content-range": `bytes ${start}-${end}/${total}` }, body });
      } catch { answer = null; }
      if (answer && ![500, 502, 503, 504].includes(answer.status)) break;
      if (last) finalLost = true;
      await answer?.body?.cancel().catch(() => {});
      if (attempt < 3) await sleep(1000 * 4 ** (attempt - 1));
    }
    await answer?.body?.cancel().catch(() => {});
    if (answer?.status === (last ? 201 : 206)) continue;
    if (last) {
      // The answer to the last bytes is lost or wrong. TikTok can still have every byte, so ask before anything else.
      const asked = await status().catch(() => null);
      if (asked?.data && applyTiktokStatus(entry, asked.data)) return save();
      if (asked?.data && asked.data.uploaded_bytes === total) return poll();
      if (!asked?.data) throw new PlatformStop("TikTok did not answer about the last part of an upload. Run upload again later to check it.");
      // Only a direct refusal of each send proves that TikTok did not take the last bytes.
      if (finalLost || answer.status < 400) {
        entry.state = "uncertain";
        entry.error = { reason: `chunk_http_${answer?.status ?? "none"}`, message: "The CLI sent the last bytes, and TikTok does not confirm the upload. The inbox can have this video." };
        delete entry.uploadUrl;
        return save();
      }
    }
    entry.state = "failed";
    entry.error = { reason: answer ? `chunk_http_${answer.status}` : "chunk_no_answer", message: `TikTok did not take part ${index + 1} of ${count}. The next upload run starts again.` };
    delete entry.uploadUrl;
    return save();
  }
  return poll();
}
