/** YouTube: sign in, refresh the access token, and send one video as a private draft or a scheduled video.
 *  It uses the resumable upload protocol: https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol
 *  After the upload it sets the thumbnail, sends the caption tracks and, when asked, changes the metadata of the video. */
import { randomBytes } from "node:crypto";
import { readFile } from "node:fs/promises";
import { setTimeout as pause } from "node:timers/promises";
import { MIN_PUBLISH_LEAD_MS, captionKey, metadataHash, sha256 } from "./publish-plan.mjs";
import { PlatformStop, VideoChanged, approvedChunks, formBody, jsonBody, readChunk as readFileChunk, requestWithRetry, uploadTimeoutMs } from "./publish-net.mjs";

export const YOUTUBE_ENDPOINTS = Object.freeze({
  auth: "https://accounts.google.com/o/oauth2/v2/auth",
  token: "https://oauth2.googleapis.com/token",
  upload: "https://www.googleapis.com/upload/youtube/v3/videos",
  thumbnails: "https://www.googleapis.com/upload/youtube/v3/thumbnails/set",
  captionUpload: "https://www.googleapis.com/upload/youtube/v3/captions",
  api: "https://www.googleapis.com/youtube/v3",
});
const YOUTUBE_SCOPE = "https://www.googleapis.com/auth/youtube.upload";
/** Caption tracks and metadata changes need this scope. youtube.upload does not allow them. */
export const YOUTUBE_EDIT_SCOPE = "https://www.googleapis.com/auth/youtube.force-ssl";
/** 8 MiB: the protocol needs a multiple of 256 KiB for each chunk except the last. */
const YOUTUBE_CHUNK = 8 * 1024 * 1024;
const STOP_REASONS = new Set(["quotaExceeded", "uploadLimitExceeded", "rateLimitExceeded", "userRateLimitExceeded", "dailyLimitExceeded"]);

export function youtubeAuthorizeUrl({ clientId, redirectUri, state, challenge, endpoints = YOUTUBE_ENDPOINTS }) {
  const url = new URL(endpoints.auth);
  url.search = new URLSearchParams({
    client_id: clientId, redirect_uri: redirectUri, response_type: "code", scope: `${YOUTUBE_SCOPE} ${YOUTUBE_EDIT_SCOPE}`,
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
  const scopes = String(body.scope ?? "").split(" ");
  if (!scopes.includes(YOUTUBE_SCOPE)) throw Error("Google did not give the YouTube upload permission. Connect again and allow it.");
  return { refreshToken: body.refresh_token, canEdit: scopes.includes(YOUTUBE_EDIT_SCOPE) };
}

export async function youtubeAccessToken({ clientId, clientSecret, refreshToken, fetch = globalThis.fetch, sleep = pause, endpoints = YOUTUBE_ENDPOINTS }) {
  const body = await tokenRequest({ client_id: clientId, client_secret: clientSecret, refresh_token: refreshToken, grant_type: "refresh_token" }, { fetch, sleep, endpoints });
  // Google gives the scopes of the token. With no scope in the answer, the CLI tries, and YouTube refuses what the token cannot do.
  const canEdit = typeof body.scope === "string" ? body.scope.split(" ").includes(YOUTUBE_EDIT_SCOPE) : null;
  return { accessToken: body.access_token, refreshToken: typeof body.refresh_token === "string" ? body.refresh_token : undefined, canEdit };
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

/** The reason and the message of a refused answer. */
async function refusal(response) {
  const body = await jsonBody(response);
  return { status: response.status, reason: body?.error?.errors?.[0]?.reason ?? body?.error?.status ?? `HTTP ${response.status}`, message: String(body?.error?.message ?? "").slice(0, 300) };
}

const SCOPE_REASONS = new Set(["insufficientPermissions", "ACCESS_TOKEN_SCOPE_INSUFFICIENT", "PERMISSION_DENIED"]);
export const NEEDS_EDIT_SCOPE = 'The YouTube connection has no permission to change videos or captions. Run "connect youtube --allow-network" again and allow "See, edit and permanently delete your YouTube videos, ratings, comments and captions".';

/** A refused extra: stop YouTube for this run on a quota, a token or a server problem. Else the caller records it. */
function stopOn(problem, what) {
  if (problem.status === 401) throw new PlatformStop(`YouTube refused the access token (${problem.reason}). Run "connect youtube" again.`);
  if (STOP_REASONS.has(problem.reason) || problem.status === 429 || problem.status >= 500)
    throw new PlatformStop(`YouTube stopped ${what} for now (${problem.reason}${problem.message ? `: ${problem.message}` : ""}). Run upload again later.`);
  if (problem.status === 403 && SCOPE_REASONS.has(problem.reason)) throw new PlatformStop(NEEDS_EDIT_SCOPE);
}

/** The bytes of an approved file. A file that changed after the approval gives null. */
async function approvedBytes(file, read) {
  const bytes = await read(file.path).catch(() => null);
  return bytes && bytes.length === file.size && sha256(bytes) === file.sha256 ? bytes : null;
}

const extrasOf = (entry) => (entry.extras ??= {});
const stamp = (now) => new Date(now()).toISOString();

/** Set the thumbnail of a video that YouTube has. A thumbnail with the same bytes as the last one sent is skipped.
 *  thumbnails.set replaces the thumbnail, so a second send after a lost answer does no harm. */
export async function setYoutubeThumbnail({ entry, target, accessToken, save, fetch = globalThis.fetch, sleep = pause, now = Date.now, read = readFile, endpoints = YOUTUBE_ENDPOINTS }) {
  const file = target.thumbnail;
  const extras = extrasOf(entry);
  if (extras.thumbnail?.state === "done" && extras.thumbnail.sha256 === file.sha256) return "skipped";
  const bytes = await approvedBytes(file, read);
  if (!bytes) {
    extras.thumbnail = { state: "failed", sha256: file.sha256, at: stamp(now), error: { reason: "file-changed", message: "The thumbnail file changed after the approval. Approve again." } };
    await save();
    return "failed";
  }
  const url = new URL(endpoints.thumbnails);
  url.search = new URLSearchParams({ videoId: entry.remote.videoId, uploadType: "media" }).toString();
  const response = await requestWithRetry(fetch, url.toString(), {
    method: "POST", headers: { authorization: `Bearer ${accessToken}`, "content-type": file.mime, "content-length": String(bytes.length) }, body: bytes,
  }, { sleep, what: "The YouTube thumbnail request" });
  if (response.ok) {
    await response.body?.cancel().catch(() => {});
    extras.thumbnail = { state: "done", sha256: file.sha256, at: stamp(now) };
    await save();
    return "done";
  }
  const problem = await refusal(response);
  stopOn(problem, "thumbnails");
  // 403 forbidden: a channel that has no permission for custom thumbnails (a phone-verified account can upload them).
  extras.thumbnail = { state: "failed", sha256: file.sha256, at: stamp(now), error: problem };
  await save();
  return "failed";
}

/** A multipart/related body: the JSON metadata, then the file. */
function multipart(metadata, bytes) {
  const boundary = `contentgen-${randomBytes(12).toString("hex")}`;
  const head = Buffer.from(`--${boundary}\r\ncontent-type: application/json; charset=UTF-8\r\n\r\n${JSON.stringify(metadata)}\r\n--${boundary}\r\ncontent-type: application/octet-stream\r\n\r\n`);
  return { contentType: `multipart/related; boundary=${boundary}`, body: Buffer.concat([head, bytes, Buffer.from(`\r\n--${boundary}--\r\n`)]) };
}

/** The caption tracks that YouTube has for a video: all but automatic (ASR) tracks, by language and name. */
async function listCaptions({ videoId, accessToken, fetch, sleep, endpoints }) {
  const url = new URL(`${endpoints.api}/captions`);
  url.search = new URLSearchParams({ part: "snippet", videoId }).toString();
  const response = await requestWithRetry(fetch, url.toString(), { method: "GET", headers: { authorization: `Bearer ${accessToken}` } }, { sleep, what: "The YouTube caption list" });
  if (!response.ok) {
    const problem = await refusal(response);
    stopOn(problem, "captions");
    return { problem };
  }
  const body = await jsonBody(response);
  if (!Array.isArray(body?.items)) throw new PlatformStop("YouTube gave a caption list that the CLI cannot read. Run upload again later.");
  const tracks = new Map();
  for (const item of body.items) {
    const snippet = item?.snippet ?? {};
    if (typeof item?.id !== "string" || typeof snippet.language !== "string" || String(snippet.trackKind).toLowerCase() === "asr") continue;
    tracks.set(captionKey(snippet.language, snippet.name ?? ""), { id: item.id, status: snippet.status });
  }
  return { tracks };
}

/** Send the caption tracks of a video that YouTube has.
 *  A track goes once: the ledger keeps its caption ID and the SHA-256 of its file. A changed file replaces the track (captions.update).
 *  Before it sends a track, the CLI lists the video's tracks, so a track whose answer was lost is not sent twice:
 *  YouTube's track with the same language and name becomes the ledger's track. A track that the CLI did not make is not changed.
 *  Returns { done, notDone }. Throws PlatformStop when YouTube must stop for this run. */
export async function sendYoutubeCaptions({ entry, target, accessToken, save, fetch = globalThis.fetch, sleep = pause, now = Date.now, read = readFile, endpoints = YOUTUBE_ENDPOINTS, log = () => {} }) {
  const extras = extrasOf(entry);
  const tracks = (extras.captions ??= {});
  const outcome = { done: 0, notDone: 0 };
  const work = target.captions.filter(c => !(tracks[c.key]?.state === "done" && tracks[c.key].sha256 === c.file.sha256));
  outcome.done = target.captions.length - work.length;
  if (!work.length) return outcome;
  const listed = await listCaptions({ videoId: entry.remote.videoId, accessToken, fetch, sleep, endpoints });
  if (listed.problem) {
    // A track whose send was lost keeps its state: the next list that works can still find it.
    for (const caption of work) {
      const record = tracks[caption.key] ??= { language: caption.language, name: caption.name };
      Object.assign(record, { state: ["uncertain", "sending"].includes(record.state) ? "uncertain" : "failed", at: stamp(now), error: listed.problem });
    }
    await save();
    outcome.notDone += work.length;
    return outcome;
  }
  for (const caption of work) {
    const record = tracks[caption.key] ??= { language: caption.language, name: caption.name };
    const onYoutube = listed.tracks.get(caption.key);
    const fail = async (error) => { Object.assign(record, { state: "failed", at: stamp(now), error }); await save(); outcome.notDone++; };
    // An earlier send whose answer was lost, or a run that stopped during the send: YouTube's track with this language and name is that track.
    if (["uncertain", "sending"].includes(record.state) && onYoutube) {
      Object.assign(record, { state: "done", captionId: onYoutube.id, sha256: record.sentSha256, at: stamp(now) });
      delete record.sentSha256;
    }
    const ours = onYoutube && record.captionId === onYoutube.id;
    if (onYoutube && !ours) {
      await fail({ reason: "track-exists", message: `YouTube already has a ${caption.language} track named "${caption.name}" that this ledger did not send. Delete it in YouTube Studio, or give the plan's track a name.` });
      continue;
    }
    // A track that a failed caption list marked failed, or one that the list proved after a lost answer.
    if (ours && record.sha256 === caption.file.sha256) { record.state = "done"; delete record.error; await save(); outcome.done++; continue; }
    const bytes = await approvedBytes(caption.file, read);
    if (!bytes) { await fail({ reason: "file-changed", message: "The caption file changed after the approval. Approve again." }); continue; }
    const metadata = ours
      ? { id: onYoutube.id, snippet: { isDraft: false } }
      : { snippet: { videoId: entry.remote.videoId, language: caption.language, name: caption.name, isDraft: false } };
    const { contentType, body } = multipart(metadata, bytes);
    const url = new URL(endpoints.captionUpload);
    url.search = new URLSearchParams({ uploadType: "multipart", part: "snippet" }).toString();
    const init = { method: ours ? "PUT" : "POST", headers: { authorization: `Bearer ${accessToken}`, "content-type": contentType }, body };
    let response;
    if (ours) response = await requestWithRetry(fetch, url.toString(), init, { sleep, what: "The YouTube caption update" });   // a second update does no harm
    else {
      // A new track goes once in a run: a second send after a lost answer can make a second track.
      record.state = "sending";
      record.sentSha256 = caption.file.sha256;
      await save();
      response = await fetch(url.toString(), { ...init, redirect: "manual", signal: AbortSignal.timeout(120_000) }).catch(() => null);
      if (!response || response.status >= 500) {
        await response?.body?.cancel().catch(() => {});
        Object.assign(record, { state: "uncertain", at: stamp(now), error: { reason: response ? `HTTP ${response.status}` : "no-answer", message: "The answer was lost. The next upload run asks YouTube for this track before it sends it again." } });
        await save();
        outcome.notDone++;
        if (response) throw new PlatformStop(`YouTube stopped captions for now (HTTP ${response.status}). Run upload again later.`);
        continue;
      }
    }
    if (response.ok) {
      const answer = await jsonBody(response);
      const id = typeof answer?.id === "string" ? answer.id : ours ? onYoutube.id : null;
      if (!id) { Object.assign(record, { state: "uncertain", at: stamp(now), error: { reason: "no-caption-id", message: "YouTube took the track but gave no caption ID. The next upload run asks YouTube for it." } }); await save(); outcome.notDone++; continue; }
      Object.assign(record, { state: "done", captionId: id, sha256: caption.file.sha256, at: stamp(now) });
      delete record.error; delete record.sentSha256;
      await save();
      outcome.done++;
      log(`  captions ${caption.language}${caption.name ? ` "${caption.name}"` : ""}: ${ours ? "replaced" : "sent"}`);
      continue;
    }
    const problem = await refusal(response);
    if (!ours) { record.state = "failed"; delete record.sentSha256; await save(); }
    stopOn(problem, "captions");
    await fail(problem);
  }
  return outcome;
}

/** Change the title, description, tags, category, languages and the made-for-kids and altered-or-synthetic settings of a video
 *  that YouTube has. videos.update clears each property that the request leaves out, so the CLI reads the video first and
 *  sends the other properties back as they are. Privacy and the schedule stay as they are on YouTube.
 *  The plan owns the title, description, tags and category: a plan with no tags clears the video's tags. A language that the
 *  plan does not give stays as it is on YouTube. */
export async function updateYoutubeMetadata({ entry, target, accessToken, save, fetch = globalThis.fetch, sleep = pause, now = Date.now, endpoints = YOUTUBE_ENDPOINTS }) {
  const videoId = entry.remote.videoId;
  const url = new URL(`${endpoints.api}/videos`);
  url.search = new URLSearchParams({ part: "snippet,status", id: videoId }).toString();
  const got = await requestWithRetry(fetch, url.toString(), { method: "GET", headers: { authorization: `Bearer ${accessToken}` } }, { sleep, what: "The YouTube video request" });
  const fail = async (error) => { extrasOf(entry).metadata = { state: "failed", at: stamp(now), error }; await save(); return "failed"; };
  if (!got.ok) { const problem = await refusal(got); stopOn(problem, "metadata changes"); return fail(problem); }
  const current = (await jsonBody(got))?.items?.[0];
  if (current?.id !== videoId || !current.snippet || !current.status) return fail({ reason: "video-not-found", message: "YouTube has no video with this ID for this account. It can be deleted." });
  const plan = target.metadata;
  // videos.update sets the audio language to en-US when the request has none.
  if (!plan.snippet.defaultAudioLanguage && !current.snippet.defaultAudioLanguage) {
    return fail({ reason: "needs-audio-language", message: 'Add "defaultAudioLanguage" to the plan. Without it, YouTube sets the audio language to English (US).' });
  }
  const snippet = { ...pick(current.snippet, ["defaultLanguage", "defaultAudioLanguage"]), tags: [], ...plan.snippet };
  const status = {
    ...pick(current.status, ["privacyStatus", "publishAt", "embeddable", "license", "publicStatsViewable"]),
    selfDeclaredMadeForKids: plan.status.selfDeclaredMadeForKids, containsSyntheticMedia: plan.status.containsSyntheticMedia,
  };
  const put = new URL(`${endpoints.api}/videos`);
  put.search = new URLSearchParams({ part: "snippet,status" }).toString();
  const response = await requestWithRetry(fetch, put.toString(), {
    method: "PUT", headers: { authorization: `Bearer ${accessToken}`, "content-type": "application/json; charset=UTF-8" }, body: JSON.stringify({ id: videoId, snippet, status }),
  }, { sleep, what: "The YouTube metadata change" });
  if (!response.ok) { const problem = await refusal(response); stopOn(problem, "metadata changes"); return fail(problem); }
  await response.body?.cancel().catch(() => {});
  // What the video has now: the plan's metadata with the schedule that YouTube kept.
  entry.metadataSha256 = metadataHash(plan, entry.publishAt);
  extrasOf(entry).metadata = { state: "done", sha256: entry.metadataSha256, at: stamp(now) };
  await save();
  return "done";
}

const pick = (object, keys) => Object.fromEntries(keys.filter(key => object[key] !== undefined).map(key => [key, object[key]]));
