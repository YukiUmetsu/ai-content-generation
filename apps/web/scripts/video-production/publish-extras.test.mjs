import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { PlatformStop } from "./publish-net.mjs";
import { approvedFiles, captionKey, checkPlan, imageSize, metadataHash, probeCaption, probeThumbnail, readCues, readPublishPlan, sha256, youtubeVideoResource } from "./publish-plan.mjs";
import { NEEDS_EDIT_SCOPE, sendYoutubeCaptions, setYoutubeThumbnail, updateYoutubeMetadata, youtubeAccessToken } from "./publish-youtube.mjs";
import { EDIT_SCOPE, UPLOAD_SCOPE, fakeServer, fakeYoutube, reply } from "./publish.fixture.mjs";

const NOW = Date.parse("2026-12-07T00:00:00Z");
const youtube = { title: "超知能", description: "Deep dive.", categoryId: "28", madeForKids: false, containsSyntheticMedia: true };
const sleep = async () => {};

/** A PNG header with this size: the signature and the IHDR chunk. */
const png = (width, height) => {
  const bytes = Buffer.alloc(33);
  bytes.writeUInt32BE(0x89504e47, 0); bytes.writeUInt32BE(0x0d0a1a0a, 4); bytes.writeUInt32BE(13, 8); bytes.write("IHDR", 12, "latin1");
  bytes.writeUInt32BE(width, 16); bytes.writeUInt32BE(height, 20);
  return bytes;
};
/** A JPEG with an APP0 segment before the SOF0 segment that holds the size. */
const jpeg = (width, height) => Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x4a, 0x46, 0xff, 0xc0, 0x00, 0x11, 0x08, height >> 8, height & 255, width >> 8, width & 255, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd9]);
const SRT = (text = "Hello") => `1\r\n00:00:00,433 --> 00:00:01,200\r\n${text}\r\n\r\n2\r\n00:00:01,200 --> 00:00:04,933\r\nWorld\r\n`;

async function folder(files) {
  const dir = await mkdtemp(join(tmpdir(), "publish-extras-"));
  for (const [name, content] of Object.entries(files)) await writeFile(join(dir, name), content);
  return { dir, path: (name) => join(dir, name), close: () => rm(dir, { recursive: true, force: true }) };
}

test("a plan names a thumbnail and caption tracks for one video; defaults cannot give them", async () => {
  const f = await folder({});
  try {
    await writeFile(f.path("plan.json"), JSON.stringify({
      kind: "contentgen-publish-plan", schemaVersion: 1,
      defaults: { youtube: { ...youtube, thumbnail: "t.png", captions: [] } },
      items: [
        { id: "ok", video: "v.mp4", youtube: { thumbnail: "thumb/F2.png", captions: [{ language: "en", file: "subs/ep2.en.srt" }, { language: "zh-Hans", file: "subs/ep2.zh-Hans.srt", name: "AI" }] } },
        { id: "bad", video: "w.mp4", youtube: { thumbnail: "", captions: [{ language: "english", file: "x.srt" }, { language: "en", file: "", typo: 1 }, { language: "EN", file: "y.srt" }, { language: "en", file: "z.srt" }, { language: "ja", file: "a.srt", name: "名".repeat(51) }] } },
      ],
    }));
    const read = await readPublishPlan(f.path("plan.json"));
    assert.deepEqual(read.items[0].youtube.captions, [
      { language: "en", name: "", file: join(f.dir, "subs/ep2.en.srt") },
      { language: "zh-Hans", name: "AI", file: join(f.dir, "subs/ep2.zh-Hans.srt") },
    ]);
    assert.equal(read.items[0].youtube.thumbnail, join(f.dir, "thumb/F2.png"));
    for (const pattern of [
      /^defaults\.youtube\.thumbnail belongs to one video/u, /^defaults\.youtube\.captions belongs to one video/u,
      /^bad\.youtube\.thumbnail must be a file path$/u,
      /^bad\.youtube\.captions\[0\]\.language must be a BCP-47 language tag/u,
      /^bad\.youtube\.captions\[1\]\.typo is not a setting/u, /^bad\.youtube\.captions\[1\]\.file must be a file path$/u,
      /^bad\.youtube\.captions\[3\] repeats the language en with the name ""/u,   // "EN" and "en" are one language for YouTube
      /^bad\.youtube\.captions\[4\]\.name has 153 UTF-8 bytes; YouTube allows 150$/u,
    ]) assert.ok(read.errors.some(e => pattern.test(e)), `missing ${pattern} in ${JSON.stringify(read.errors, null, 1)}`);
    // The files do not change the video resource that videos.insert gets.
    assert.deepEqual(Object.keys(youtubeVideoResource(read.items[0].youtube).snippet).sort(), ["categoryId", "description", "title"]);
  } finally { await f.close(); }
});

test("reads the size of PNG and JPEG pictures, and the cues of SRT and WebVTT files", async () => {
  assert.deepEqual(imageSize(png(1280, 720)), { width: 1280, height: 720 });
  assert.deepEqual(imageSize(jpeg(1920, 1080)), { width: 1920, height: 1080 });
  assert.equal(imageSize(Buffer.from("GIF89a")), null);
  assert.deepEqual(readCues(SRT(), ".srt"), { cues: 2, end: 4.933 });
  assert.deepEqual(readCues("﻿WEBVTT\n\n01:02.000 --> 1:01:03.500\nHi\n", ".vtt"), { cues: 1, end: 3663.5 });
  assert.throws(() => readCues("1\n00:00:00,000 --> 00:00:01,000\nHi\n", ".vtt"), /must start with "WEBVTT"/u);
  assert.throws(() => readCues("1\n00:00:02,000 --> 00:00:01,000\nHi\n", ".srt"), /ends before it starts/u);
  // Long files and arrows with no spaces count; a timing line that does not parse is an error, not a lost cue.
  assert.deepEqual(readCues("1\r\n00:00:01,000-->00:00:02,000\r\nA\r\n\r\n2\r\n100:00:00,000 --> 100:00:01,500\r\nB\r\n", ".srt"), { cues: 2, end: 360001.5 });
  assert.throws(() => readCues("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n0:0:3,000 --> 0:0:4,000\nB\n", ".srt"), /line 6 has "-->"/u);
  assert.deepEqual(readCues("1\n00:00:01,000 --> 00:00:02,000\nInput --> output\n", ".srt"), { cues: 1, end: 2 });   // SRT text can hold "-->"
  assert.throws(() => readCues("WEBVTT\n\n00:01.000 --> 00:02.000\nInput --> output\n", ".vtt"), /line 4 has "-->"/u);
  assert.throws(() => readCues("1\n00:00:00,000 --> 00:00:01,000\n\n", ".srt"), /has no text/u);
  assert.throws(() => readCues("just words", ".srt"), /no cues/u);

  const f = await folder({ "t.png": png(1280, 720), "t.jpg": jpeg(640, 360), "fake.png": jpeg(10, 10), "t.gif": "GIF89a", "en.srt": SRT(), "bad.srt": Buffer.from([0xff, 0xfe, 0x00]) });
  try {
    assert.deepEqual(await probeThumbnail(f.path("t.png")), { path: f.path("t.png"), size: 33, sha256: sha256(png(1280, 720)), mime: "image/png", width: 1280, height: 720 });
    assert.equal((await probeThumbnail(f.path("t.jpg"))).mime, "image/jpeg");
    await assert.rejects(probeThumbnail(f.path("fake.png")), /not a PNG picture|does not match/u);
    await assert.rejects(probeThumbnail(f.path("t.gif")), /not a \.png, \.jpg or \.jpeg/u);
    assert.deepEqual(await probeCaption(f.path("en.srt")), { path: f.path("en.srt"), size: Buffer.byteLength(SRT()), sha256: sha256(Buffer.from(SRT())), cues: 2, end: 4.933 });
    await assert.rejects(probeCaption(f.path("bad.srt")), /not UTF-8 text/u);
    await assert.rejects(probeCaption(f.path("t.png")), /not an \.srt or \.vtt/u);
  } finally { await f.close(); }
});

test("check probes the files of each YouTube target, warns about a poor fit, and the approval holds the files", async () => {
  const video = { path: "/v.mp4", size: 9, sha256: "a".repeat(64), mime: "video/mp4", codec: "h264", width: 1920, height: 1080, fps: 30, seconds: 4 };
  const short = { ...video, path: "/s.mp4", sha256: "b".repeat(64), width: 1080, height: 1920 };
  const thumbs = { "/t.png": { path: "/t.png", size: 3e6, sha256: "t", mime: "image/png", width: 1000, height: 1000 } };
  const subs = { "/en.srt": { path: "/en.srt", size: 10, sha256: "e", cues: 2, end: 9.5 } };
  const report = await checkPlan({
    path: "/plan.json", sha256: "p", errors: [], warnings: [],
    items: [
      { id: "long", video: "/v.mp4", youtube: { ...youtube, thumbnail: "/t.png", captions: [{ language: "en", name: "", file: "/en.srt" }, { language: "ko", name: "", file: "/missing.srt" }] } },
      { id: "short", video: "/s.mp4", youtube: { ...youtube, categoryId: "30", thumbnail: "/t.png" } },
    ],
  }, {
    now: NOW, probe: async (path) => (path === "/v.mp4" ? video : short),
    probeImage: async (path) => thumbs[path], probeText: async (path) => { if (!subs[path]) throw Error("no such file"); return subs[path]; },
  });
  const [long, s] = report.targets;
  assert.deepEqual(long.errors, ["ko captions: /missing.srt cannot be read: no such file"]);
  assert.deepEqual(long.captions.map(c => [c.key, c.file?.path ?? null]), [["en|", "/en.srt"], ["ko|", null]]);
  assert.ok(long.warnings.includes("the thumbnail has 2.9 MiB; YouTube Studio asks for at most 2 MB"));
  assert.ok(long.warnings.includes("the thumbnail is 1000×1000, not 16:9"));
  assert.ok(long.warnings.includes("the en captions end at 9.5 s, after the video (4 s)"));
  assert.deepEqual(s.errors, ["YouTube takes at most 2 MiB for a thumbnail in the Movies category"]);
  assert.ok(s.warnings.some(w => w.startsWith("YouTube sets a Short's thumbnail only after processing")));
  assert.deepEqual(approvedFiles(report), { "/t.png": "t", "/en.srt": "e" });
});

/** A YouTube target with a video that YouTube has, and its files in a folder. */
async function onYoutube(files, { captions = [], thumbnail } = {}) {
  const f = await folder(files);
  const probedCaptions = [];
  for (const c of captions) probedCaptions.push({ language: c.language, name: c.name ?? "", key: captionKey(c.language, c.name ?? ""), file: await probeCaption(f.path(c.file)) });
  const metadata = youtubeVideoResource(youtube);
  const target = { metadata, metadataSha256: sha256(JSON.stringify(metadata)), thumbnail: thumbnail ? await probeThumbnail(f.path(thumbnail)) : null, captions: probedCaptions };
  return { f, target };
}
const doneEntry = (videoId = "vid-1") => ({ platform: "youtube", state: "done", remote: { videoId }, metadataSha256: "old" });
const tracked = (entry) => { const saved = []; return { entry, saved, save: async () => { saved.push(structuredClone(entry)); } }; };

test("thumbnail: sends the approved bytes once, refuses a changed file, and records a refusal of the channel", async () => {
  let forbid = false;
  const yt = await fakeYoutube({ thumbnail: (record, res) => forbid && (reply(res, 403, { error: { code: 403, message: "The channel cannot set custom thumbnails.", errors: [{ reason: "forbidden" }] } }), true) });
  const { f, target } = await onYoutube({ "t.png": png(1280, 720) }, { thumbnail: "t.png" });
  try {
    yt.videos.set("vid-1", { snippet: {}, status: {} });
    const { entry, save } = tracked(doneEntry());
    const run = () => setYoutubeThumbnail({ entry, target, accessToken: "A", save, sleep, now: () => NOW, endpoints: yt.endpoints });
    assert.equal(await run(), "done");
    const [request] = yt.requests;
    assert.equal(request.url, "/thumbnails?videoId=vid-1&uploadType=media");
    assert.equal(request.headers.authorization, "Bearer A");
    assert.deepEqual(yt.thumbnails.get("vid-1"), { type: "image/png", data: png(1280, 720) });
    assert.deepEqual(entry.extras.thumbnail, { state: "done", sha256: target.thumbnail.sha256, at: new Date(NOW).toISOString() });
    assert.equal(await run(), "skipped");
    assert.equal(yt.requests.length, 1);

    await writeFile(f.path("t.png"), png(1280, 721));   // changed after the approval
    entry.extras.thumbnail.sha256 = "older";
    assert.equal(await run(), "failed");
    assert.equal(entry.extras.thumbnail.error.reason, "file-changed");
    assert.equal(yt.requests.length, 1);

    await writeFile(f.path("t.png"), png(1280, 720));
    forbid = true;
    assert.equal(await run(), "failed");
    assert.deepEqual(entry.extras.thumbnail.error, { status: 403, reason: "forbidden", message: "The channel cannot set custom thumbnails." });
  } finally { await yt.close(); await f.close(); }
});

test("captions: each track goes once, a changed file replaces its track, and the CLI never changes a track it did not send", async () => {
  const yt = await fakeYoutube();
  const { f, target } = await onYoutube({ "en.srt": SRT(), "ko.srt": SRT("안녕"), "ja.srt": SRT("こんにちは") },
    { captions: [{ language: "en", file: "en.srt" }, { language: "ko", file: "ko.srt" }, { language: "ja", file: "ja.srt" }] });
  try {
    yt.videos.set("vid-1", { snippet: {}, status: {} });
    // A Japanese track that a person made in YouTube Studio, and an automatic one, which never counts.
    yt.captions.set("manual", { videoId: "vid-1", language: "ja", name: "", trackKind: "standard", data: Buffer.from("x") });
    yt.captions.set("auto", { videoId: "vid-1", language: "en", name: "", trackKind: "asr", data: Buffer.from("x") });
    const { entry, save } = tracked(doneEntry());
    const logs = [];
    const run = () => sendYoutubeCaptions({ entry, target, accessToken: "A", save, sleep, now: () => NOW, endpoints: yt.endpoints, log: (line) => logs.push(line) });
    assert.deepEqual(await run(), { done: 2, notDone: 1 });
    const inserts = yt.requests.filter(r => r.path === "/caption-upload");
    assert.deepEqual(inserts.map(r => [r.method, r.url]), [["POST", "/caption-upload?uploadType=multipart&part=snippet"], ["POST", "/caption-upload?uploadType=multipart&part=snippet"]]);
    assert.match(inserts[0].headers["content-type"], /^multipart\/related; boundary=contentgen-[0-9a-f]{24}$/u);
    const sent = [...yt.captions.values()].filter(c => c.trackKind === "standard" && c.data.length > 1);
    assert.deepEqual(sent.map(c => [c.language, c.name, c.data.toString()]), [["en", "", SRT()], ["ko", "", SRT("안녕")]]);
    assert.deepEqual(entry.extras.captions["ja|"].error.reason, "track-exists");
    assert.equal(yt.captions.get("manual").data.toString(), "x");
    assert.deepEqual(logs, ["  captions en: sent", "  captions ko: sent"]);

    // Nothing changed: no request at all, not even the list.
    yt.captions.delete("manual");
    const before = yt.requests.length;
    target.captions = target.captions.slice(0, 2);
    assert.deepEqual(await run(), { done: 2, notDone: 0 });
    assert.equal(yt.requests.length, before);

    // A new file for English replaces the English track, with its caption ID.
    await writeFile(f.path("en.srt"), SRT("Hello again"));
    target.captions[0].file = await probeCaption(f.path("en.srt"));
    assert.deepEqual(await run(), { done: 2, notDone: 0 });
    const update = yt.requests.at(-1);
    assert.equal(update.method, "PUT");
    assert.equal(yt.captions.get(entry.extras.captions["en|"].captionId).data.toString(), SRT("Hello again"));
    assert.equal(yt.captions.size, 3);   // auto, en and ko: the update made no new track
  } finally { await yt.close(); await f.close(); }
});

test("captions: a lost answer is uncertain, and the next run takes YouTube's track instead of sending a second one", async () => {
  let lose = true, failList = false;
  const yt = await fakeYoutube({ captionList: (record, res) => failList && (reply(res, 404, { error: { code: 404, message: "Not found", errors: [{ reason: "videoNotFound" }] } }), true), captionInsert: (record, res, metadata) => {
    if (!lose) return false;
    // YouTube makes the track, but the answer is lost.
    yt.captions.set("lost", { videoId: metadata.snippet.videoId, language: metadata.snippet.language, name: metadata.snippet.name, trackKind: "standard", data: Buffer.from("sent") });
    res.destroy();
    return true;
  } });
  const { f, target } = await onYoutube({ "en.srt": SRT() }, { captions: [{ language: "en", file: "en.srt" }] });
  try {
    yt.videos.set("vid-1", { snippet: {}, status: {} });
    const { entry, save, saved } = tracked(doneEntry());
    const run = () => sendYoutubeCaptions({ entry, target, accessToken: "A", save, sleep, now: () => NOW, endpoints: yt.endpoints });
    assert.deepEqual(await run(), { done: 0, notDone: 1 });
    assert.equal(saved.at(-2).extras.captions["en|"].state, "sending");   // saved before the bytes went out
    assert.equal(entry.extras.captions["en|"].state, "uncertain");
    assert.equal(yt.requests.filter(r => r.method === "POST").length, 1);   // no retry in the same run
    lose = false;
    // A caption list that fails keeps the track uncertain, so a later list can still find it.
    failList = true;
    assert.deepEqual(await run(), { done: 0, notDone: 1 });
    assert.equal(entry.extras.captions["en|"].state, "uncertain");
    failList = false;
    assert.deepEqual(await run(), { done: 1, notDone: 0 });
    assert.equal(yt.requests.filter(r => r.method === "POST").length, 1);
    assert.deepEqual(entry.extras.captions["en|"], { language: "en", name: "", state: "done", captionId: "lost", sha256: target.captions[0].file.sha256, at: new Date(NOW).toISOString() });
    assert.equal(yt.captions.size, 1);
  } finally { await yt.close(); await f.close(); }
});

test("captions: a server error stops YouTube and stays uncertain; a quota answer stops YouTube; a refused track fails alone", async () => {
  let answer = { status: 503, body: { error: { code: 503, message: "Backend Error", errors: [{ reason: "backendError" }] } } };
  const yt = await fakeYoutube({ captionInsert: (record, res) => answer && (reply(res, answer.status, answer.body), true) });
  const { f, target } = await onYoutube({ "en.srt": SRT(), "ko.srt": SRT("안녕") }, { captions: [{ language: "en", file: "en.srt" }, { language: "ko", file: "ko.srt" }] });
  try {
    yt.videos.set("vid-1", { snippet: {}, status: {} });
    const { entry, save } = tracked(doneEntry());
    const run = () => sendYoutubeCaptions({ entry, target, accessToken: "A", save, sleep, now: () => NOW, endpoints: yt.endpoints });
    await assert.rejects(run(), (error) => error instanceof PlatformStop && /HTTP 503/u.test(error.message));
    assert.equal(entry.extras.captions["en|"].state, "uncertain");
    assert.equal(entry.extras.captions["ko|"], undefined);
    answer = { status: 403, body: { error: { code: 403, message: "Quota.", errors: [{ reason: "quotaExceeded" }] } } };
    await assert.rejects(run(), (error) => error instanceof PlatformStop && /quotaExceeded/u.test(error.message));
    assert.equal(entry.extras.captions["en|"].state, "failed");
    answer = { status: 400, body: { error: { code: 400, message: "Bad metadata.", errors: [{ reason: "invalidMetadata" }] } } };
    assert.deepEqual(await run(), { done: 0, notDone: 2 });
    assert.deepEqual(entry.extras.captions["ko|"].error, { status: 400, reason: "invalidMetadata", message: "Bad metadata." });
    answer = { status: 403, body: { error: { code: 403, message: "Insufficient Permission", errors: [{ reason: "insufficientPermissions" }] } } };
    await assert.rejects(run(), (error) => error instanceof PlatformStop && error.message === NEEDS_EDIT_SCOPE);
  } finally { await yt.close(); await f.close(); }
});

test("metadata change: reads the video, sends the plan's fields (no tags clears the tags), keeps the rest, privacy and the schedule", async () => {
  const yt = await fakeYoutube();
  const { f, target } = await onYoutube({});
  try {
    yt.videos.set("vid-1", {
      snippet: { title: "Old", description: "Old.", tags: ["old"], categoryId: "27", defaultLanguage: "ja", defaultAudioLanguage: "ja", channelId: "UC1", thumbnails: {} },
      status: { privacyStatus: "private", publishAt: "2026-12-20T00:00:00Z", embeddable: false, license: "creativeCommon", publicStatsViewable: true, uploadStatus: "processed", selfDeclaredMadeForKids: true, containsSyntheticMedia: false },
    });
    const { entry, save } = tracked(doneEntry());
    assert.equal(await updateYoutubeMetadata({ entry, target, accessToken: "A", save, sleep, now: () => NOW, endpoints: yt.endpoints }), "done");
    const [get, put] = yt.requests;
    assert.equal(get.url, "/api/videos?part=snippet%2Cstatus&id=vid-1");
    assert.equal(put.url, "/api/videos?part=snippet%2Cstatus");
    assert.deepEqual(yt.videos.get("vid-1"), {
      snippet: { title: "超知能", description: "Deep dive.", tags: [], categoryId: "28", defaultLanguage: "ja", defaultAudioLanguage: "ja" },
      status: { privacyStatus: "private", publishAt: "2026-12-20T00:00:00Z", embeddable: false, license: "creativeCommon", publicStatsViewable: true, selfDeclaredMadeForKids: false, containsSyntheticMedia: true },
    });
    assert.equal(entry.metadataSha256, target.metadataSha256);
    assert.equal(entry.extras.metadata.state, "done");

    const gone = tracked(doneEntry("deleted"));
    assert.equal(await updateYoutubeMetadata({ ...gone, target, accessToken: "A", sleep, now: () => NOW, endpoints: yt.endpoints }), "failed");
    assert.equal(gone.entry.extras.metadata.error.reason, "video-not-found");
    assert.equal(gone.entry.metadataSha256, "old");

    // With no audio language in the plan or on YouTube, videos.update would set English (US): the CLI sends nothing.
    yt.videos.set("vid-2", { snippet: { title: "Old", categoryId: "27" }, status: { privacyStatus: "private" } });
    const bare = tracked(doneEntry("vid-2"));
    const puts = yt.requests.filter(r => r.method === "PUT").length;
    assert.equal(await updateYoutubeMetadata({ ...bare, target, accessToken: "A", sleep, now: () => NOW, endpoints: yt.endpoints }), "failed");
    assert.equal(bare.entry.extras.metadata.error.reason, "needs-audio-language");
    assert.equal(yt.requests.filter(r => r.method === "PUT").length, puts);

    // The plan's schedule is not sent: the ledger records the metadata with the schedule that YouTube kept.
    const planned = youtubeVideoResource({ ...youtube, publishAt: "2026-12-24T00:00:00Z" });
    const scheduled = { ...target, metadata: planned, metadataSha256: sha256(JSON.stringify(planned)) };
    assert.equal(metadataHash(planned, planned.status.publishAt), scheduled.metadataSha256);
    const kept = tracked({ ...doneEntry(), publishAt: "2026-12-20T00:00:00.000Z" });
    assert.equal(await updateYoutubeMetadata({ ...kept, target: scheduled, accessToken: "A", sleep, now: () => NOW, endpoints: yt.endpoints }), "done");
    assert.equal(kept.entry.metadataSha256, metadataHash(planned, "2026-12-20T00:00:00.000Z"));
    assert.notEqual(kept.entry.metadataSha256, scheduled.metadataSha256);
  } finally { await yt.close(); await f.close(); }
});

test("a refreshed token says whether it can change videos and captions", async () => {
  let scope = `${UPLOAD_SCOPE} ${EDIT_SCOPE}`;
  const server = await fakeServer((record, res) => reply(res, 200, scope === undefined ? { access_token: "a" } : { access_token: "a", scope }));
  try {
    const get = () => youtubeAccessToken({ clientId: "id", refreshToken: "r", sleep, endpoints: { token: `${server.base}/token` } });
    assert.equal((await get()).canEdit, true);
    scope = UPLOAD_SCOPE;
    assert.equal((await get()).canEdit, false);
    scope = undefined;
    assert.equal((await get()).canEdit, null);
  } finally { await server.close(); }
});
