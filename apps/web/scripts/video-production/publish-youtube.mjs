/** YouTube: sign in, refresh the access token, and send one video as a private draft or a scheduled video.
 *  It uses the resumable upload protocol: https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol */
import { setTimeout as pause } from "node:timers/promises";
import { MIN_PUBLISH_LEAD_MS } from "./publish-plan.mjs";
import { PlatformStop, VideoChanged, approvedChunks, formBody, jsonBody, readChunk as readFileChunk, requestWithRetry, uploadTimeoutMs } from "./publish-net.mjs";

export const YOUTUBE_ENDPOINTS = Object.freeze({
  auth: "https://accounts.google.com/o/oauth2/v2/auth",
  token: "https://oauth2.googleapis.com/token",
  upload: "https://www.googleapis.com/upload/youtube/v3/videos",
});
const YOUTUBE_SCOPE = "https://www.googleapis.com/auth/youtube.upload";
/** 8 MiB: the protocol needs a multiple of 256 KiB for each chunk except the last. */
const YOUTUBE_CHUNK = 8 * 1024 * 1024;
const STOP_REASONS = new Set(["quotaExceeded", "uploadLimitExceeded", "rateLimitExceeded", "userRateLimitExceeded", "dailyLimitExceeded"]);

export function youtubeAuthorizeUrl({ clientId, redirectUri, state, challenge, endpoints = YOUTUBE_ENDPOINTS }) {
  const url = new URL(endpoints.auth);
  url.search = new URLSearchParams({
    client_id: clientId, redirect_uri: redirectUri, response_type: "code", scope: YOUTUBE_SCOPE,
    state, code_challenge: challenge, code_challenge_method: "S256", access_type: "offline", prompt: "consent",
  }).toString();
  return url.toString();
}

async function tokenRequest(fields, { fetch, sleep, endpoints }) {
  const response = await requestWithRetry(fetch, endpoints.token, {
    method: "POST", headers: { "content-type": "application/x-www-form-urlencoded" }, body: formBody(fields),
  }, { sleep, what: "The Google sign-in" });
  const body = await jsonBody(response);
  if (response.ok && typeof body?.access_token === "string") return body;
  const reason = typeof body?.error === "string" ? body.error : `HTTP ${response.status}`;
  throw new PlatformStop(`Google refused the sign-in (${reason}). Run "connect youtube" again. In the Testing status, Google ends a refresh token after 7 days.`);
}

/** Change the code from the sign-in page into a refresh token. */
export async function youtubeExchangeCode({ clientId, clientSecret, code, verifier, redirectUri, fetch = globalThis.fetch, sleep = pause, endpoints = YOUTUBE_ENDPOINTS }) {
  const body = await tokenRequest({ client_id: clientId, client_secret: clientSecret, code, code_verifier: verifier, redirect_uri: redirectUri, grant_type: "authorization_code" }, { fetch, sleep, endpoints });
  if (typeof body.refresh_token !== "string") throw Error("Google gave no refresh token. Remove the app's access at https://myaccount.google.com/permissions, then connect again.");
  if (!String(body.scope ?? "").split(" ").includes(YOUTUBE_SCOPE)) throw Error("Google did not give the YouTube upload permission. Connect again and allow it.");
  return { refreshToken: body.refresh_token };
}

export async function youtubeAccessToken({ clientId, clientSecret, refreshToken, fetch = globalThis.fetch, sleep = pause, endpoints = YOUTUBE_ENDPOINTS }) {
  const body = await tokenRequest({ client_id: clientId, client_secret: clientSecret, refresh_token: refreshToken, grant_type: "refresh_token" }, { fetch, sleep, endpoints });
  return { accessToken: body.access_token, refreshToken: typeof body.refresh_token === "string" ? body.refresh_token : undefined };
}

/** Record a refused target, or stop YouTube for this run on a quota or a token problem. */
async function refused(response, entry, save, mayExist = false) {
  const body = await jsonBody(response);
  const reason = body?.error?.errors?.[0]?.reason ?? body?.error?.status ?? `HTTP ${response.status}`;
  const message = String(body?.error?.message ?? "").slice(0, 300);
  if (entry.state === "starting") entry.state = "pending";
  if (response.status === 401) { await save(); throw new PlatformStop(`YouTube refused the access token (${reason}). Run "connect youtube" again.`); }
  if (STOP_REASONS.has(reason) || response.status === 429 || response.status >= 500) {
    await save();
    throw new PlatformStop(`YouTube stopped uploads for now (${reason}${message ? `: ${message}` : ""}). The remaining videos stay unsent. Run upload again later.`);
  }
  // After a send of the last bytes lost its answer, a refusal does not prove that YouTube has no video.
  entry.state = mayExist ? "uncertain" : "failed";
  entry.error = { status: response.status, reason, message };
  delete entry.session;
  await save();
}

/** The last byte that a 308 answer confirms, or -1 when the session has no bytes. */
function confirmedEnd(response) {
  const match = /^bytes=0-(\d+)$/u.exec(response.headers.get("range") ?? "");
  return match ? Number(match[1]) : -1;
}

async function finish(response, entry, save) {
  const body = await jsonBody(response);
  if (typeof body?.id !== "string") {
    entry.state = "uncertain";
    entry.error = { reason: "no-video-id", message: "YouTube finished the upload but gave no video ID." };
  } else {
    entry.state = "done";
    entry.remote = { videoId: body.id, privacyStatus: body.status?.privacyStatus, publishAt: body.status?.publishAt, uploadStatus: body.status?.uploadStatus };
    delete entry.error;
  }
  delete entry.session;
  await save();
}

/** Send one target. The entry changes state as the upload moves, and `save` writes it at each change.
 *  Throws PlatformStop when YouTube must stop for this run. */
export async function uploadToYoutube({ entry, target, accessToken, save, fetch = globalThis.fetch, sleep = pause, now = Date.now, readChunk = readFileChunk, endpoints = YOUTUBE_ENDPOINTS, chunkSize = YOUTUBE_CHUNK }) {
  const { size: total, mime } = target.video;
  const chunk = approvedChunks(target.video.path, target.video, readChunk);
  const sessionPut = async (uri, range, body) => {
    try {
      return await fetch(uri, { method: "PUT", redirect: "manual", signal: AbortSignal.timeout(uploadTimeoutMs(body.length)),
        headers: { authorization: `Bearer ${accessToken}`, "content-type": mime, "content-range": range }, body });
    } catch { return null; }
  };
  const ask = (uri) => sessionPut(uri, `bytes */${total}`, new Uint8Array(0));
  // The access token and the bytes go only to the upload host that the upload request went to.
  const onUploadHost = (uri) => { try { return new URL(uri, endpoints.upload).origin === new URL(endpoints.upload).origin; } catch { return false; } };
  const publishAt = target.metadata.status.publishAt;

  if (entry.state === "sending" && entry.session?.uri) {
    // A run before this one stopped during the upload: ask the session what it has.
    if (!onUploadHost(entry.session.uri)) throw new PlatformStop("The ledger names an upload session that is not on the YouTube upload host. The CLI sent nothing. Check the ledger.");
    const answer = await ask(entry.session.uri);
    if (!answer) throw new PlatformStop("YouTube did not answer about an earlier upload. Run upload again later.");
    // A finished session made a video with the metadata of its start. The entry keeps that metadata.
    if (answer.status === 200 || answer.status === 201) return finish(answer, entry, save);
    if (answer.status === 404 && entry.finalChunkSent) {
      entry.state = "uncertain";
      entry.error = { reason: "session-expired-after-last-bytes", message: "The CLI sent the last bytes, lost the answer, and the session expired. YouTube can have this video." };
      delete entry.session;
      return save();
    }
    if (answer.status === 308 && confirmedEnd(answer) + 1 >= total) {
      await answer.body?.cancel().catch(() => {});
      entry.state = "uncertain";
      entry.error = { reason: "session-has-all-bytes", message: "The upload session has all bytes, but it gave no video ID. YouTube can have this video." };
      delete entry.session;
      return save();
    }
    if (answer.status !== 404 && answer.status !== 308) return refused(answer, entry, save, entry.finalChunkSent);
    await answer.body?.cancel().catch(() => {});
    // 308 or 404: the session has only part of the bytes, or it expired, so it makes no video. Start a new one.
    // shortcut: a later run sends the whole video again, because the CLI cannot prove which bytes the earlier
    // run sent. Save a hash of each sent chunk in the ledger if long videos need to continue across runs.
    delete entry.session;
  }
  if (publishAt && Date.parse(publishAt) - now() < MIN_PUBLISH_LEAD_MS) {
    entry.state = "failed";
    entry.error = { reason: "publish-at-too-soon", message: "publishAt is less than 15 minutes away. Change it in the plan and approve again." };
    delete entry.session;
    return save();
  }
  entry.state = "starting";
  entry.finalChunkSent = false;
  delete entry.error;
  await save();
  const started = await requestWithRetry(fetch, `${endpoints.upload}?uploadType=resumable&part=snippet,status`, {
    method: "POST",
    headers: { authorization: `Bearer ${accessToken}`, "content-type": "application/json; charset=UTF-8", "x-upload-content-length": String(total), "x-upload-content-type": mime },
    body: JSON.stringify(target.metadata),
  }, { sleep, what: "The YouTube upload request" });
  if (started.status !== 200) return refused(started, entry, save);
  const location = started.headers.get("location");
  if (!location || !onUploadHost(location)) {
    entry.state = "pending";
    await save();
    throw new PlatformStop("YouTube gave no usable upload session. Run upload again later.");
  }
  entry.state = "sending";
  entry.session = { uri: new URL(location, endpoints.upload).toString(), startedAt: new Date(now()).toISOString() };
  // The metadata that this session sent. A video from this session has it, whatever the plan says later.
  entry.metadataSha256 = target.metadataSha256;
  entry.publishAt = publishAt ?? null;
  await save();

  const uri = entry.session.uri;
  let offset = 0;
  let finalLost = false;   // a send of the last bytes got no answer, so YouTube can have the whole video
  for (let failures = 0; ;) {
    if (offset >= total) throw new PlatformStop("YouTube gave an upload position that does not fit the video. Run upload again later.");
    const end = Math.min(offset + chunkSize, total) - 1;
    let bytes;
    try { bytes = await chunk(offset, end + 1); } catch (error) {
      if (!(error instanceof VideoChanged)) throw error;
      // The session makes no video: the last bytes did not go out, or a 308 answer said that YouTube does not have them all.
      entry.state = "failed";
      entry.error = { reason: "video-changed", message: error.message };
      delete entry.session;
      return save();
    }
    if (end === total - 1 && !entry.finalChunkSent) { entry.finalChunkSent = true; await save(); }
    let answer = await sessionPut(uri, `bytes ${offset}-${end}/${total}`, bytes);
    let failed = false;
    if (!answer || [500, 502, 503, 504].includes(answer.status)) {
      // Interrupted: wait, then ask the session where to continue.
      failed = true;
      if (end === total - 1) finalLost = true;
      if (++failures > 3) throw new PlatformStop("The YouTube upload stopped after 3 failed tries. Run upload again later.");
      await answer?.body?.cancel().catch(() => {});
      await sleep(1000 * 4 ** (failures - 1));
      answer = await ask(uri);
      if (!answer || [500, 502, 503, 504].includes(answer.status)) continue;
    }
    if (answer.status === 200 || answer.status === 201) return finish(answer, entry, save);
    if (answer.status === 308) {
      await answer.body?.cancel().catch(() => {});
      const next = confirmedEnd(answer) + 1;
      // A 308 that takes no new bytes counts as a failed try, so a session that never moves cannot hold the run.
      if (next > offset) failures = 0;
      else if (!failed && ++failures > 3) throw new PlatformStop("YouTube did not take the video bytes after 3 tries. Run upload again later.");
      offset = next;
      continue;
    }
    if (answer.status === 404) {
      entry.state = finalLost ? "uncertain" : "failed";
      entry.error = finalLost
        ? { reason: "session-expired-after-last-bytes", message: "The CLI sent the last bytes, lost the answer, and the session expired. YouTube can have this video." }
        : { reason: "session-expired", message: "The upload session expired. The next upload run starts a new one." };
      delete entry.session;
      return save();
    }
    return refused(answer, entry, save, finalLost);
  }
}
