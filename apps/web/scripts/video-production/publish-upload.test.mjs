import assert from "node:assert/strict";
import { test } from "node:test";
import { PlatformStop } from "./publish-net.mjs";
import { youtubeVideoResource } from "./publish-plan.mjs";
import { tiktokAccessToken, tiktokChunks, uploadToTiktok } from "./publish-tiktok.mjs";
import { uploadToYoutube, youtubeAccessToken, youtubeExchangeCode } from "./publish-youtube.mjs";
import { fakeServer, fakeTiktok, fakeYoutube, form, reply } from "./publish.fixture.mjs";

const VIDEO = Buffer.from("0123456789abcdefghij"); // 20 bytes
const NOW = Date.parse("2026-12-07T00:00:00Z");
const fields = { title: "水", description: "Water.", categoryId: "27", madeForKids: false, containsSyntheticMedia: true, publishAt: "2026-12-10T09:00:00+09:00" };
const ytTarget = (over = {}) => ({ video: { path: "/v.mp4", size: VIDEO.length, mime: "video/mp4" }, metadata: youtubeVideoResource({ ...fields, ...over }) });
const ttTarget = (size = VIDEO.length) => ({ video: { path: "/v.mp4", size, mime: "video/mp4" }, metadata: { caption: "c" } });
const readChunk = async (_path, start, end) => VIDEO.subarray(start, end);
const sleeps = [];
const sleep = async (ms) => { sleeps.push(ms); };
/** An entry and a save that records each saved state. */
const tracked = (entry = { state: "pending" }) => {
  const states = [];
  return { entry, states, save: async () => { states.push(entry.state); } };
};

test("YouTube: a fresh upload starts a private session, sends ranged chunks and records the video ID", async () => {
  const yt = await fakeYoutube();
  try {
    const { entry, states, save } = tracked();
    await uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    const [init, ...puts] = yt.requests;
    assert.equal(init.url, "/upload?uploadType=resumable&part=snippet,status");
    assert.equal(init.headers.authorization, "Bearer A");
    assert.equal(init.headers["x-upload-content-length"], "20");
    assert.equal(init.headers["x-upload-content-type"], "video/mp4");
    const sent = JSON.parse(init.body.toString());
    assert.deepEqual(sent.status, { privacyStatus: "private", selfDeclaredMadeForKids: false, containsSyntheticMedia: true, publishAt: "2026-12-10T00:00:00.000Z" });
    assert.deepEqual(puts.map(r => r.headers["content-range"]), ["bytes 0-7/20", "bytes 8-15/20", "bytes 16-19/20"]);
    assert.ok(puts.every(r => r.headers.authorization === "Bearer A" && r.headers["content-type"] === "video/mp4"));
    assert.deepEqual(yt.sessions.get("s1").data, VIDEO);
    assert.equal(entry.state, "done");
    assert.equal(entry.remote.videoId, "video-s1");
    assert.equal(entry.session, undefined);
    assert.deepEqual(states, ["starting", "sending", "sending", "done"]);   // the second "sending" saves finalChunkSent
  } finally { await yt.close(); }
});

test("YouTube: an interrupted chunk asks the session where to go on, and the video stays whole", async () => {
  let failed = false;
  const yt = await fakeYoutube({ put: (record, res) => {
    if (!failed && record.headers["content-range"] === "bytes 8-15/20") { failed = true; reply(res, 503, {}); return true; }
    return false;
  } });
  try {
    const { entry, save } = tracked();
    sleeps.length = 0;
    await uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.deepEqual(yt.requests.slice(1).map(r => r.headers["content-range"]), ["bytes 0-7/20", "bytes 8-15/20", "bytes */20", "bytes 8-15/20", "bytes 16-19/20"]);
    assert.deepEqual(sleeps, [1000]);
    assert.equal(entry.state, "done");
    assert.deepEqual(yt.sessions.get("s1").data, VIDEO);
  } finally { await yt.close(); }
});

test("YouTube: a later run continues a saved session from the bytes that YouTube has", async () => {
  const yt = await fakeYoutube();
  try {
    const first = tracked();
    // Stop the first run after its first chunk: the next chunk's read fails, like a crash.
    let reads = 0;
    const crash = async (path, start, end) => { if (++reads === 2) throw Error("crash"); return readChunk(path, start, end); };
    await assert.rejects(uploadToYoutube({ ...first, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk: crash, endpoints: yt.endpoints, chunkSize: 8 }), /crash/u);
    assert.equal(first.entry.state, "sending");
    const before = yt.requests.length;
    await uploadToYoutube({ ...first, target: ytTarget(), accessToken: "B", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.deepEqual(yt.requests.slice(before).map(r => r.headers["content-range"]), ["bytes */20", "bytes 8-15/20", "bytes 16-19/20"]);
    assert.equal(yt.requests.filter(r => r.method === "POST").length, 1);   // no second session
    assert.equal(first.entry.state, "done");
  } finally { await yt.close(); }
});

test("YouTube: an expired session before the last bytes starts again; after the last bytes it is uncertain", async () => {
  const yt = await fakeYoutube();
  try {
    const early = tracked({ state: "sending", session: { uri: `${yt.base}/session/gone` }, finalChunkSent: false });
    await uploadToYoutube({ ...early, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(early.entry.state, "done");
    assert.equal(yt.requests.filter(r => r.method === "POST").length, 1);

    const late = tracked({ state: "sending", session: { uri: `${yt.base}/session/gone` }, finalChunkSent: true });
    const before = yt.requests.length;
    await uploadToYoutube({ ...late, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(late.entry.state, "uncertain");
    assert.equal(late.entry.error.reason, "session-expired-after-last-bytes");
    assert.deepEqual(yt.requests.slice(before).map(r => r.method), ["PUT"]);   // only the question: nothing sent again
  } finally { await yt.close(); }
});

test("YouTube: a quota answer stops the platform and leaves the target unsent; a refused title fails only the target", async () => {
  let reason = "quotaExceeded";
  const yt = await fakeYoutube({ init: (record, res) => { reply(res, reason === "quotaExceeded" ? 403 : 400, { error: { code: 403, message: "m", errors: [{ reason }] } }); return true; } });
  try {
    const quota = tracked();
    await assert.rejects(uploadToYoutube({ ...quota, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints }),
      (error) => error instanceof PlatformStop && /quotaExceeded/u.test(error.message));
    assert.equal(quota.entry.state, "pending");
    reason = "invalidTitle";
    const refused = tracked();
    await uploadToYoutube({ ...refused, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints });
    assert.equal(refused.entry.state, "failed");
    assert.equal(refused.entry.error.reason, "invalidTitle");
  } finally { await yt.close(); }
});

test("YouTube: no bytes go to a session URL on another host, and a schedule under 15 minutes sends nothing", async () => {
  const yt = await fakeYoutube({ init: (record, res) => { reply(res, 200, undefined, { location: "https://elsewhere.example/session/1" }); return true; } });
  try {
    const moved = tracked();
    await assert.rejects(uploadToYoutube({ ...moved, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints }), PlatformStop);
    assert.equal(moved.entry.state, "pending");
    assert.equal(yt.requests.length, 1);
    const soon = tracked();
    await uploadToYoutube({ ...soon, target: ytTarget({ publishAt: "2026-12-07T00:10:00Z" }), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints });
    assert.equal(soon.entry.state, "failed");
    assert.equal(soon.entry.error.reason, "publish-at-too-soon");
    assert.equal(yt.requests.length, 1);
  } finally { await yt.close(); }
});

test("YouTube tokens: the code exchange sends the PKCE verifier; a refused refresh says how to connect again", async () => {
  let answer = { access_token: "a", refresh_token: "r", scope: "https://www.googleapis.com/auth/youtube.upload" };
  const server = await fakeServer((record, res) => reply(res, answer.error ? 400 : 200, answer));
  try {
    const endpoints = { token: `${server.base}/token` };
    const got = await youtubeExchangeCode({ clientId: "id", clientSecret: "secret", code: "c", verifier: "v".repeat(43), redirectUri: "http://127.0.0.1:1/callback/", sleep, endpoints });
    assert.equal(got.refreshToken, "r");
    assert.deepEqual(form(server.requests[0]), { client_id: "id", client_secret: "secret", code: "c", code_verifier: "v".repeat(43), redirect_uri: "http://127.0.0.1:1/callback/", grant_type: "authorization_code" });
    answer = { access_token: "a", scope: "https://www.googleapis.com/auth/youtube.upload" };
    await assert.rejects(youtubeExchangeCode({ clientId: "id", code: "c", verifier: "v", redirectUri: "u", sleep, endpoints }), /no refresh token/u);
    answer = { error: "invalid_grant" };
    await assert.rejects(youtubeAccessToken({ clientId: "id", refreshToken: "r", sleep, endpoints }), (error) => error instanceof PlatformStop && /invalid_grant.*7 days/u.test(error.message));
  } finally { await server.close(); }
});

test("TikTok: chunk plans follow the media transfer guide", () => {
  assert.deepEqual(tiktokChunks(3_000_000), { chunkSize: 3_000_000, count: 1 });
  assert.deepEqual(tiktokChunks(64_000_000), { chunkSize: 64_000_000, count: 1 });
  const big = tiktokChunks(100_000_000);
  assert.deepEqual(big, { chunkSize: 33_554_432, count: 2 });
  assert.ok(100_000_000 - big.chunkSize <= 128_000_000);   // the last chunk takes the rest
});

test("TikTok: an upload sends the file to the inbox and polls until TikTok puts it there", async () => {
  const tt = await fakeTiktok({}, { processingPolls: 1 });
  try {
    const { entry, states, save } = tracked();
    sleeps.length = 0;
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 7 });
    const [init, put] = tt.requests;
    assert.equal(init.headers.authorization, "Bearer T");
    assert.deepEqual(JSON.parse(init.body.toString()), { source_info: { source: "FILE_UPLOAD", video_size: 20, chunk_size: 20, total_chunk_count: 1 } });
    assert.equal(put.headers["content-range"], "bytes 0-19/20");
    assert.equal(put.headers["content-type"], "video/mp4");
    assert.equal(put.headers.authorization, undefined);
    assert.equal(entry.state, "done");
    assert.equal(entry.remote.status, "SEND_TO_USER_INBOX");
    assert.equal(entry.uploadUrl, undefined);
    assert.deepEqual(states, ["starting", "sending", "sending", "processing", "done"]);
    assert.deepEqual(sleeps, [7, 7]);
  } finally { await tt.close(); }
});

test("TikTok: a large video goes in 32 MiB chunks with a larger last chunk", async () => {
  const tt = await fakeTiktok({}, { processingPolls: 0 });
  try {
    const size = 100_000_000;
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(size), accessToken: "T", save, sleep, readChunk: async (_p, start, end) => Buffer.alloc(end - start), endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.deepEqual(tt.requests.filter(r => r.method === "PUT").map(r => r.headers["content-range"]), ["bytes 0-33554431/100000000", "bytes 33554432-99999999/100000000"]);
    assert.equal(entry.state, "done");
  } finally { await tt.close(); }
});

test("TikTok: the pending-draft cap stops the platform; a refused parameter fails the target", async () => {
  let code = "spam_risk_too_many_pending_share";
  const tt = await fakeTiktok({ init: (record, res) => { reply(res, code === "invalid_param" ? 400 : 403, { data: {}, error: { code, message: "m", log_id: "L" } }); return true; } });
  try {
    const capped = tracked();
    await assert.rejects(uploadToTiktok({ ...capped, target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints }),
      (error) => error instanceof PlatformStop && /too_many_pending_share/u.test(error.message));
    assert.equal(capped.entry.state, "pending");
    code = "invalid_param";
    const refused = tracked();
    await uploadToTiktok({ ...refused, target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints });
    assert.equal(refused.entry.state, "failed");
    assert.deepEqual(refused.entry.error, { reason: "invalid_param", message: "m", logId: "L" });
  } finally { await tt.close(); }
});

test("TikTok: a lost answer to the last bytes asks the status before anything is sent again", async () => {
  // TikTok gets the bytes, but the answer is lost. A repeated range then gets 416, as the progress no longer matches.
  const tt = await fakeTiktok({ put: (record, res, upload) => {
    if (upload.bytes) { reply(res, 416, {}); return true; }
    upload.bytes += record.body.length;
    res.destroy();
    return true;
  } }, { processingPolls: 0 });
  try {
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(entry.state, "done");
    assert.equal(tt.requests.filter(r => r.path === "/init").length, 1);
  } finally { await tt.close(); }
});

test("TikTok: a later run starts again only when the old upload cannot make a draft", async () => {
  const tt = await fakeTiktok({}, { processingPolls: 0 });
  try {
    // The old upload got no last bytes: TikTok still processes nothing, so a new upload is safe.
    const partial = tracked({ state: "sending", remote: { publishId: "unknown" }, finalChunkSent: false });
    await uploadToTiktok({ ...partial, target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(partial.entry.state, "done");
    assert.equal(tt.requests.filter(r => r.path === "/init").length, 1);
    // The old upload got its last bytes and TikTok does not know it: the inbox can have it.
    const sent = tracked({ state: "sending", remote: { publishId: "unknown" }, finalChunkSent: true });
    await uploadToTiktok({ ...sent, target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(sent.entry.state, "uncertain");
    assert.equal(tt.requests.filter(r => r.path === "/init").length, 1);
  } finally { await tt.close(); }
});

test("TikTok tokens: each refresh gives a new refresh token, and a token without the upload scope is refused", async () => {
  const tt = await fakeTiktok();
  try {
    const first = await tiktokAccessToken({ clientKey: "k", clientSecret: "s", refreshToken: "old", sleep, endpoints: tt.endpoints });
    assert.deepEqual(first, { accessToken: "tt-access-1", refreshToken: "tt-refresh-1" });
    assert.deepEqual(form(tt.requests[0]), { client_key: "k", client_secret: "s", refresh_token: "old", grant_type: "refresh_token" });
  } finally { await tt.close(); }
  const narrow = await fakeServer((record, res) => reply(res, 200, { access_token: "a", refresh_token: "r", scope: "user.info.basic" }));
  try {
    await assert.rejects(tiktokAccessToken({ clientKey: "k", clientSecret: "s", refreshToken: "old", sleep, endpoints: { token: `${narrow.base}/token` } }), /video\.upload permission/u);
  } finally { await narrow.close(); }
});
