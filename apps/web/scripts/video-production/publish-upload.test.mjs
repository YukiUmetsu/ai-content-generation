import assert from "node:assert/strict";
import { test } from "node:test";
import { PlatformStop } from "./publish-net.mjs";
import { sha256, youtubeVideoResource } from "./publish-plan.mjs";
import { tiktokAccessToken, tiktokChunks, uploadToTiktok } from "./publish-tiktok.mjs";
import { uploadToYoutube, youtubeAccessToken, youtubeExchangeCode } from "./publish-youtube.mjs";
import { fakeServer, fakeTiktok, fakeYoutube, form, reply } from "./publish.fixture.mjs";

const VIDEO = Buffer.from("0123456789abcdefghij"); // 20 bytes
const NOW = Date.parse("2026-12-07T00:00:00Z");
const fields = { title: "水", description: "Water.", categoryId: "27", madeForKids: false, containsSyntheticMedia: true, publishAt: "2026-12-10T09:00:00+09:00" };
const ytTarget = (over = {}) => {
  const metadata = youtubeVideoResource({ ...fields, ...over });
  return { video: { path: "/v.mp4", size: VIDEO.length, sha256: sha256(VIDEO), mime: "video/mp4" }, metadata, metadataSha256: sha256(JSON.stringify(metadata)) };
};
const ttTarget = (size = VIDEO.length, hash = sha256(VIDEO)) => ({ video: { path: "/v.mp4", size, sha256: hash, mime: "video/mp4" }, metadata: { caption: "c" } });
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

test("YouTube: a later run sends the whole video in a new session, because it cannot prove the bytes of the old one", async () => {
  const yt = await fakeYoutube();
  try {
    // The process stops before its third save (the one before the last bytes). The next run gets the last saved entry.
    const entry = { state: "pending" };
    let saves = 0, persisted = null;
    const crash = async () => { if (++saves === 3) throw Error("crash"); persisted = structuredClone(entry); };
    await assert.rejects(uploadToYoutube({ entry, save: crash, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 }), /crash/u);
    assert.equal(persisted.state, "sending");
    assert.equal(persisted.finalChunkSent, false);
    const second = tracked(persisted);
    const before = yt.requests.length;
    await uploadToYoutube({ ...second, target: ytTarget(), accessToken: "B", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.deepEqual(yt.requests.slice(before).map(r => r.headers["content-range"] ?? r.method), ["bytes */20", "POST", "bytes 0-7/20", "bytes 8-15/20", "bytes 16-19/20"]);
    assert.equal(second.entry.state, "done");
    assert.equal(second.entry.remote.videoId, "video-s2");
    assert.equal(yt.sessions.get("s1").data.length, 16);   // the old session never gets its last bytes, so it makes no video
    assert.deepEqual(yt.sessions.get("s2").data, VIDEO);
  } finally { await yt.close(); }
});

test("YouTube: a retry of the last chunk sends the same bytes, so a file read error then cannot hide the video", async () => {
  // YouTube takes the last bytes, but the answer and the next question are lost.
  let finalPuts = 0, asks = 0, finalReads = 0;
  const yt = await fakeYoutube({ put: (record, res, session) => {
    const range = record.headers["content-range"];
    if (range === "bytes */20" && ++asks === 1) { res.destroy(); return true; }
    if (range !== "bytes 16-19/20") return false;
    if (++finalPuts === 1) { session.data = Buffer.concat([session.data, record.body]); res.destroy(); return true; }
    reply(res, 201, { id: "video-s1", status: { uploadStatus: "uploaded", privacyStatus: "private" } });
    return true;
  } });
  try {
    const flaky = async (path, start, end) => { if (start === 16 && ++finalReads > 1) throw Error("EIO"); return readChunk(path, start, end); };
    const { entry, states, save } = tracked();
    await uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk: flaky, endpoints: yt.endpoints, chunkSize: 8 });
    assert.deepEqual(yt.requests.slice(1).map(r => r.headers["content-range"]), ["bytes 0-7/20", "bytes 8-15/20", "bytes 16-19/20", "bytes */20", "bytes 16-19/20"]);
    assert.deepEqual(yt.requests[5].body, VIDEO.subarray(16));
    assert.equal(finalReads, 1);
    assert.equal(entry.state, "done");
    assert.equal(entry.remote.videoId, "video-s1");
    assert.ok(!states.includes("failed"));
    assert.equal(yt.requests.filter(r => r.method === "POST").length, 1);
  } finally { await yt.close(); }
});

test("YouTube: after the last bytes went out, a refusal or a session with all bytes is uncertain, not failed", async () => {
  // YouTube takes the last bytes, but the answer and the next question are lost. Then it refuses the second send.
  let finalPuts = 0, asks = 0;
  const yt = await fakeYoutube({ put: (record, res, session) => {
    const range = record.headers["content-range"];
    if (range === "bytes */20" && ++asks === 1) { res.destroy(); return true; }
    if (range !== "bytes 16-19/20" || ++finalPuts > 1) return false;
    session.data = Buffer.concat([session.data, record.body]);
    res.destroy();
    return true;
  } });
  try {
    const { entry, save } = tracked();
    await uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(finalPuts, 2);
    assert.equal(entry.state, "uncertain");
    assert.equal(entry.error.status, 400);

    // A later run: the old session says 308 with all bytes. The CLI does not start a second upload.
    const full = tracked({ state: "sending", session: { uri: `${yt.base}/session/s1` }, finalChunkSent: true });
    yt.sessions.get("s1").total = 21;   // the fake now answers 308 for the 20 bytes that it has
    const before = yt.requests.length;
    await uploadToYoutube({ ...full, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(full.entry.state, "uncertain");
    assert.equal(full.entry.error.reason, "session-has-all-bytes");
    assert.deepEqual(yt.requests.slice(before).map(r => r.headers["content-range"]), ["bytes */20"]);

    // A direct refusal of the first send of the last bytes, or a direct 404: the session has only part of the bytes.
    for (const [status, reason] of [[400, "invalidRequest"], [404, "session-expired"]]) {
      const direct = await fakeYoutube({ put: (record, res) => {
        if (record.headers["content-range"] !== "bytes 16-19/20") return false;
        reply(res, status, { error: { code: status, message: "m", errors: [{ reason: "invalidRequest" }] } });
        return true;
      } });
      try {
        const { entry: refusedEntry, save: refusedSave } = tracked();
        await uploadToYoutube({ entry: refusedEntry, target: ytTarget(), accessToken: "A", save: refusedSave, sleep, now: () => NOW, readChunk, endpoints: direct.endpoints, chunkSize: 8 });
        assert.equal(refusedEntry.state, "failed");
        assert.equal(refusedEntry.error.reason, reason);
      } finally { await direct.close(); }
    }

    // --retry-uncertain starts again. A refused start then fails the target: no bytes of the new session went out.
    const retry = tracked({ state: "uncertain", finalChunkSent: true });
    const refuse = await fakeYoutube({ init: (record, res) => { reply(res, 400, { error: { code: 400, message: "m", errors: [{ reason: "invalidTitle" }] } }); return true; } });
    try {
      await uploadToYoutube({ ...retry, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: refuse.endpoints, chunkSize: 8 });
      assert.equal(retry.entry.state, "failed");
      assert.equal(retry.entry.error.reason, "invalidTitle");
    } finally { await refuse.close(); }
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

test("YouTube: a later run never finishes an old session with metadata that is not the approved metadata", async () => {
  // The first run starts with publishAt Dec 10 and stops after two chunks.
  const yt = await fakeYoutube();
  try {
    const entry = { state: "pending" };
    let saves = 0, persisted = null;
    const crash = async () => { if (++saves === 3) throw Error("crash"); persisted = structuredClone(entry); };
    await assert.rejects(uploadToYoutube({ entry, save: crash, target: ytTarget(), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 }), /crash/u);
    // The plan now has no publishAt. The old session has part of the bytes, so it makes no video: a new session sends the new metadata.
    const draft = tracked(structuredClone(persisted));
    await uploadToYoutube({ ...draft, target: ytTarget({ publishAt: undefined }), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(yt.requests.filter(r => r.method === "POST").length, 2);
    assert.equal(yt.sessions.get("s2").metadata.status.publishAt, undefined);
    assert.equal(yt.sessions.get("s1").data.length, 16);   // the old session never got its last bytes
    assert.equal(draft.entry.publishAt, null);
    assert.equal(draft.entry.metadataSha256, ytTarget({ publishAt: undefined }).metadataSha256);

    // A finished old session made its video with the old metadata. The entry keeps that metadata, so check can say so.
    const finished = tracked(structuredClone(persisted));
    yt.sessions.get("s1").data = VIDEO;
    await uploadToYoutube({ ...finished, target: ytTarget({ publishAt: undefined }), accessToken: "A", sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(finished.entry.state, "done");
    assert.equal(finished.entry.publishAt, "2026-12-10T00:00:00.000Z");
    assert.equal(finished.entry.metadataSha256, ytTarget().metadataSha256);

    // A schedule that is now too near: the unfinished session is dropped, and no bytes are sent.
    const late = tracked(structuredClone(persisted));
    const before = yt.requests.length;
    yt.sessions.get("s1").data = VIDEO.subarray(0, 16);
    await uploadToYoutube({ ...late, target: ytTarget(), accessToken: "A", sleep, now: () => Date.parse("2026-12-09T23:50:00Z"), readChunk, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(late.entry.state, "failed");
    assert.equal(late.entry.error.reason, "publish-at-too-soon");
    assert.equal(late.entry.session, undefined);
    assert.deepEqual(yt.requests.slice(before).map(r => r.headers["content-range"]), ["bytes */20"]);
  } finally { await yt.close(); }
});

test("YouTube: a session in the ledger on another host gets no request", async () => {
  let requests = 0;
  const fetch = async () => { requests++; throw Error("no request expected"); };
  const moved = tracked({ state: "sending", session: { uri: "https://elsewhere.example/upload/session" }, finalChunkSent: false });
  await assert.rejects(uploadToYoutube({ ...moved, target: ytTarget(), accessToken: "A", fetch, sleep, now: () => NOW, readChunk, endpoints: { upload: "https://www.googleapis.com/upload/youtube/v3/videos" } }),
    (error) => error instanceof PlatformStop && /not on the YouTube upload host/u.test(error.message));
  assert.equal(requests, 0);
});

test("YouTube: a session that never takes bytes, or confirms bytes the video does not have, stops the run", async () => {
  const stuck = await fakeYoutube({ put: (record, res) => { res.writeHead(308); res.end(); return true; } });
  try {
    const { entry, save } = tracked();
    await assert.rejects(uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk, endpoints: stuck.endpoints, chunkSize: 8 }),
      (error) => error instanceof PlatformStop && /did not take the video bytes after 3 tries/u.test(error.message));
    assert.equal(stuck.requests.filter(r => r.method === "PUT").length, 4);
    assert.equal(entry.state, "sending");   // the next run asks the session again
  } finally { await stuck.close(); }
  const beyond = await fakeYoutube({ put: (record, res) => { res.writeHead(308, { range: "bytes=0-99" }); res.end(); return true; } });
  try {
    const { entry, save } = tracked();
    await assert.rejects(uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk, endpoints: beyond.endpoints, chunkSize: 8 }),
      (error) => error instanceof PlatformStop && /does not fit the video/u.test(error.message));
  } finally { await beyond.close(); }
});

test("YouTube: after a 308 for part of a chunk, the hash holds the bytes that went out, not a new read of the file", async () => {
  // The first read gets bytes that a render writes at that time. Later reads get the approved bytes.
  let reads = 0, cut = false;
  const rendering = async (path, start, end) => (++reads === 1 ? Buffer.alloc(end - start, 0x58) : readChunk(path, start, end));
  const yt = await fakeYoutube({ put: (record, res, session) => {
    if (cut || record.headers["content-range"] !== "bytes 8-15/20") return false;
    cut = true;   // YouTube keeps only 4 bytes of this chunk.
    session.data = Buffer.concat([session.data, record.body.subarray(0, 4)]);
    res.writeHead(308, { range: "bytes=0-11" });
    res.end();
    return true;
  } });
  try {
    const { entry, save } = tracked();
    await uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk: rendering, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(entry.state, "failed");
    assert.equal(entry.error.reason, "video-changed");
    assert.equal(yt.sessions.get("s1").data.length, 12);   // the last bytes never went out
    assert.equal(reads, 3);   // [0,8), [8,16) and [12,20): no new read of the bytes before 12
  } finally { await yt.close(); }
});

test("YouTube: a 308 position before the last chunk, or after it, stops the run before more bytes go out", async () => {
  for (const [range, at] of [["bytes 8-15/20", "bytes=0-3"], ["bytes 0-7/20", "bytes=0-9"]]) {
    const yt = await fakeYoutube({ put: (record, res) => {
      if (record.headers["content-range"] !== range) return false;
      res.writeHead(308, { range: at });
      res.end();
      return true;
    } });
    try {
      const { entry, save } = tracked();
      await assert.rejects(uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk, endpoints: yt.endpoints, chunkSize: 8 }),
        (error) => error instanceof PlatformStop && /cannot check against the sent bytes/u.test(error.message));
      assert.equal(yt.requests.at(-1).headers["content-range"], range);
      assert.equal(entry.state, "sending");   // the next run starts a new session
    } finally { await yt.close(); }
  }
});

test("a video file that changes during the upload never gets its last bytes sent", async () => {
  // The file is rendered again after the approval: the second half is not the approved bytes.
  const changed = async (_path, start, end) => Buffer.concat([VIDEO.subarray(0, 10), Buffer.from("XXXXXXXXXX")]).subarray(start, end);
  const yt = await fakeYoutube();
  try {
    const { entry, save } = tracked();
    await uploadToYoutube({ entry, target: ytTarget(), accessToken: "A", save, sleep, now: () => NOW, readChunk: changed, endpoints: yt.endpoints, chunkSize: 8 });
    assert.equal(entry.state, "failed");
    assert.equal(entry.error.reason, "video-changed");
    assert.equal(entry.finalChunkSent, false);
    assert.deepEqual(yt.requests.filter(r => r.method === "PUT").map(r => r.headers["content-range"]), ["bytes 0-7/20", "bytes 8-15/20"]);
  } finally { await yt.close(); }
  const tt = await fakeTiktok({}, { processingPolls: 0 });
  try {
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk: changed, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(entry.state, "failed");
    assert.equal(entry.error.reason, "video-changed");
    assert.equal(tt.requests.filter(r => r.method === "PUT").length, 0);
  } finally { await tt.close(); }
});

test("YouTube tokens: the code exchange sends the PKCE verifier; a refused refresh says how to connect again", async () => {
  let answer = { access_token: "a", refresh_token: "r", scope: "https://www.googleapis.com/auth/youtube.upload" };
  const server = await fakeServer((record, res) => reply(res, answer.error ? 400 : 200, answer));
  try {
    const endpoints = { token: `${server.base}/token` };
    const got = await youtubeExchangeCode({ clientId: "id", clientSecret: "secret", code: "c", verifier: "v".repeat(43), redirectUri: "http://127.0.0.1:1/callback/", sleep, endpoints });
    assert.equal(got.refreshToken, "r");
    assert.equal(got.canEdit, false);   // the upload scope alone: captions and metadata changes need youtube.force-ssl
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
  // Above 64 MB, no chunk is larger than 64 MB: the last chunk takes the rest.
  for (const size of [64_000_001, 67_108_863, 100_000_000, 4_000_000_000]) {
    const { chunkSize, count } = tiktokChunks(size);
    assert.equal(chunkSize, 16_777_216);
    assert.ok(count >= 3 && size - (count - 1) * chunkSize <= 64_000_000, `${size}`);
  }
  assert.deepEqual(tiktokChunks(100_000_000), { chunkSize: 16_777_216, count: 5 });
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

test("TikTok: a large video goes in 16 MiB chunks with a larger last chunk", async () => {
  const tt = await fakeTiktok({}, { processingPolls: 0 });
  try {
    const size = 100_000_000;
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(size, sha256(Buffer.alloc(size))), accessToken: "T", save, sleep, readChunk: async (_p, start, end) => Buffer.alloc(end - start), endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.deepEqual(tt.requests.filter(r => r.method === "PUT").map(r => r.headers["content-range"]), ["bytes 0-16777215/100000000", "bytes 16777216-33554431/100000000",
      "bytes 33554432-50331647/100000000", "bytes 50331648-67108863/100000000", "bytes 67108864-99999999/100000000"]);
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

test("TikTok: after a lost answer to the last bytes, a status that does not confirm the upload is uncertain", async () => {
  // TikTok takes the bytes, but the answer is lost. The second send gets 416, and the status has no byte count yet.
  const tt = await fakeTiktok({
    put: (record, res, upload) => {
      if (upload.bytes) { reply(res, 416, {}); return true; }
      upload.bytes += record.body.length;
      res.destroy();
      return true;
    },
    status: (record, res) => { reply(res, 200, { data: { status: "PROCESSING_UPLOAD" }, error: { code: "ok", message: "", log_id: "l" } }); return true; },
  });
  try {
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(entry.state, "uncertain");
    assert.equal(tt.requests.filter(r => r.path === "/init").length, 1);
  } finally { await tt.close(); }
  // An answer below 400 that is not 201 does not refuse the last bytes.
  const odd = await fakeTiktok({
    put: (record, res, upload) => { upload.bytes += record.body.length; reply(res, 206, {}); return true; },
    status: (record, res) => { reply(res, 200, { data: { status: "PROCESSING_UPLOAD" }, error: { code: "ok", message: "", log_id: "l" } }); return true; },
  });
  try {
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: odd.endpoints, pollEveryMs: 1 });
    assert.equal(entry.state, "uncertain");
    assert.equal(entry.error.reason, "chunk_http_206");
  } finally { await odd.close(); }
  // A direct refusal of the only send: TikTok did not take the last bytes.
  const refusing = await fakeTiktok({ put: (record, res) => { reply(res, 416, {}); return true; } });
  try {
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: refusing.endpoints, pollEveryMs: 1 });
    assert.equal(entry.state, "failed");
    assert.equal(entry.error.reason, "chunk_http_416");
  } finally { await refusing.close(); }
});

test("TikTok: polling stops when TikTok does not answer, so the run does not hold the ledger", async () => {
  let asks = 0;
  const tt = await fakeTiktok({ status: (record, res) => { asks++; res.destroy(); return true; } });
  try {
    const { entry, save } = tracked();
    await uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1, pollTimes: 24 });
    assert.equal(entry.state, "processing");
    assert.equal(asks, 3);   // one poll, with the request's own 3 tries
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

test("TikTok: a later run starts again only when the last bytes never went out, and sends nothing to an upload URL off TikTok", async () => {
  const tt = await fakeTiktok({}, { processingPolls: 0 });
  try {
    await uploadToTiktok({ ...tracked(), target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    tt.uploads.get("p1").bytes = 12;
    tt.uploads.get("p1").status = "PROCESSING_UPLOAD";
    // The last bytes went out, and TikTok counts 12 of 20. The count can lag, so the inbox can still get a draft.
    const sent = tracked({ state: "sending", remote: { publishId: "p1" }, finalChunkSent: true });
    await uploadToTiktok({ ...sent, target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(sent.entry.state, "uncertain");
    assert.equal(tt.requests.filter(r => r.path === "/init").length, 1);
    // The last bytes never went out: the old upload cannot make a draft, so a new one starts.
    const stuck = tracked({ state: "sending", remote: { publishId: "p1" }, finalChunkSent: false });
    await uploadToTiktok({ ...stuck, target: ttTarget(), accessToken: "T", sleep, readChunk, endpoints: tt.endpoints, pollEveryMs: 1 });
    assert.equal(stuck.entry.state, "done");
    assert.equal(stuck.entry.remote.publishId, "p2");
  } finally { await tt.close(); }
  const elsewhere = await fakeTiktok({ init: (record, res) => {
    reply(res, 200, { data: { publish_id: "p9", upload_url: "https://upload.example.com/up/p9" }, error: { code: "ok", message: "", log_id: "l" } });
    return true;
  } });
  try {
    const { entry, save } = tracked();
    await assert.rejects(uploadToTiktok({ entry, target: ttTarget(), accessToken: "T", save, sleep, readChunk, endpoints: elsewhere.endpoints }),
      (error) => error instanceof PlatformStop && /no_upload_url/u.test(error.message));
    assert.equal(entry.state, "pending");
    assert.equal(elsewhere.requests.filter(r => r.method === "PUT").length, 0);
  } finally { await elsewhere.close(); }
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
