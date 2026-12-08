import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { promisify } from "node:util";
import { checkPlan, probeVideo, readPublishPlan, youtubeTagLength, youtubeVideoResource } from "./publish-plan.mjs";

const NOW = Date.parse("2026-12-07T00:00:00Z");
const youtube = { title: "Kanji 水", description: "Water.", categoryId: "27", madeForKids: false, containsSyntheticMedia: false };
const plan = (items, extra = {}) => ({ kind: "contentgen-publish-plan", schemaVersion: 1, items, ...extra });

async function withPlan(content, work) {
  const dir = await mkdtemp(join(tmpdir(), "publish-plan-"));
  try {
    const path = join(dir, "plan.json");
    await writeFile(path, typeof content === "string" ? content : JSON.stringify(content));
    return await work(path, dir);
  } finally { await rm(dir, { recursive: true, force: true }); }
}

const video = (over = {}) => ({ path: "/v.mp4", size: 5_000_000, sha256: "a".repeat(64), mime: "video/mp4", codec: "h264", width: 1080, height: 1920, fps: 30, seconds: 58, ...over });

test("reads a plan: defaults go under each item, and paths resolve from the plan folder or the home folder", async () => {
  await withPlan(plan([
    { id: "kanji-水", video: "videos/水.mp4", youtube: { title: "T", description: "", publishAt: "2026-12-10T09:00:00+09:00" }, tiktok: { caption: "c" } },
    { id: "b", video: "~/Movies/b.mp4", tiktok: {} },
  ], { defaults: { youtube: { categoryId: "27", madeForKids: false, containsSyntheticMedia: true, tags: ["kanji"] } } }), async (path, dir) => {
    const read = await readPublishPlan(path);
    assert.deepEqual(read.errors, []);
    assert.equal(read.sha256, createHash("sha256").update(await readFile(path)).digest("hex"));
    assert.equal(read.items[0].video, join(dir, "videos/水.mp4"));
    assert.equal(read.items[1].video, join(homedir(), "Movies/b.mp4"));
    assert.deepEqual(read.items[0].youtube, { title: "T", description: "", categoryId: "27", madeForKids: false, containsSyntheticMedia: true, tags: ["kanji"], publishAt: "2026-12-10T09:00:00+09:00" });
    assert.deepEqual(read.items[1].tiktok, {});
    assert.equal(read.items[1].youtube, undefined);   // defaults never make a target
  });
});

test("collects every wrong field in one read, and refuses a broken file", async () => {
  await withPlan(plan([
    { id: "a", video: "a.mp4", youtube: { ...youtube, title: "x".repeat(101), description: "<b>", madeForKids: undefined, publishAt: "2026-12-10 09:00", typo: 1 } },
    { id: "a", video: "b.mp4", youtube: { ...youtube, tags: ["x".repeat(250), "y y".repeat(83)], defaultLanguage: "english" } },
    { id: "-bad", video: "", tiktok: { caption: "c".repeat(2201) } },
    { id: "d", video: "d.mp4" },
  ], { defaults: { youtube: { colour: "red" } } }), async (path) => {
    const { errors, warnings } = await readPublishPlan(path);
    const expected = [
      /^defaults\.youtube\.colour is not a setting/u,
      /^a\.youtube\.typo is not a setting/u,
      /^a\.youtube\.title has 101 characters; YouTube allows 100$/u,
      /^a\.youtube\.description cannot contain < or >$/u,
      /^a\.youtube\.madeForKids must be true or false/u,
      /^a\.youtube\.publishAt must be an ISO 8601 time with Z or an offset/u,
      /^items\[1\]\.id "a" is used twice$/u,
      /^items\[1\]\.youtube\.tags count 502 characters; YouTube allows 500/u,   // 250 + (249 + 2 quotes) + 1 comma
      /^items\[1\]\.youtube\.defaultLanguage must be a language tag/u,
      /^items\[2\]\.id must be 1 to 80/u,
      /^items\[2\]\.video must be a file path$/u,
      /^items\[2\]\.tiktok\.caption has 2201 UTF-16 units; TikTok allows 2200$/u,
      /^d needs youtube, tiktok or both$/u,
    ];
    for (const pattern of expected) assert.ok(errors.some(e => pattern.test(e)), `missing ${pattern} in ${JSON.stringify(errors, null, 1)}`);
    assert.ok(warnings.some(w => /over 100 characters; YouTube drops it/u.test(w)));
  });
  // Date.parse moves an impossible date to a later day, so the schedule would not be the approved one.
  for (const publishAt of ["2026-11-31T09:00:00+09:00", "2026-02-29T09:00:00Z", "2026-12-10T24:00:00Z", "2026-12-10T09:60:00Z"]) {
    await withPlan(plan([{ id: "a", video: "a.mp4", youtube: { ...youtube, publishAt } }]), async (path) => {
      assert.match((await readPublishPlan(path)).errors.join("\n"), /publishAt must be an ISO 8601 time/u, publishAt);
    });
  }
  await withPlan(plan([{ id: "a", video: "a.mp4", youtube: { ...youtube, publishAt: "2028-02-29T23:59:59.5-05:00" } }]), async (path) => assert.deepEqual((await readPublishPlan(path)).errors, []));
  await withPlan("{ not json", async (path) => assert.rejects(readPublishPlan(path), /not valid JSON/u));
  await withPlan({ kind: "other", schemaVersion: 1, items: [] }, async (path) => assert.rejects(readPublishPlan(path), /"kind": "contentgen-publish-plan"/u));
  await withPlan(plan([]), async (path) => assert.rejects(readPublishPlan(path), /at least one item/u));
});

test("counts YouTube tags as YouTube does, and always makes the video private", () => {
  assert.equal(youtubeTagLength(["a b", "cd"]), 3 + 2 + 2 + 1);   // quotes around a tag with a space, and one comma
  assert.equal(youtubeTagLength([]), 0);
  const draft = youtubeVideoResource({ ...youtube });
  assert.deepEqual(draft.status, { privacyStatus: "private", selfDeclaredMadeForKids: false, containsSyntheticMedia: false });
  assert.equal(youtubeVideoResource({ ...youtube, publishAt: "2026-12-10T09:00:00+09:00" }).status.publishAt, "2026-12-10T00:00:00.000Z");
});

test("warns about the tags that YouTube drops with no error", async () => {
  await withPlan(plan([{ id: "a", video: "a.mp4", youtube: { ...youtube, tags: ["x", "水", "Kanji", "kanji", "é"] } }]), async (path) => {
    const { warnings } = await readPublishPlan(path);
    assert.ok(warnings.some(w => w.includes('"x" has one ASCII or Latin-1 character; YouTube drops it')));
    assert.ok(warnings.some(w => w.includes('"é" has one ASCII or Latin-1 character')));
    assert.ok(warnings.some(w => w.includes('"kanji" twice')));
    assert.ok(!warnings.some(w => w.includes('"水"')));
  });
});

test("checks each target against its platform with no network", async () => {
  const videos = {
    "/ok.mp4": video({ path: "/ok.mp4" }),
    "/wide.mp4": video({ path: "/wide.mp4", sha256: "b".repeat(64), width: 1920, height: 1080, seconds: 200 }),
    "/bad.mp4": video({ path: "/bad.mp4", sha256: "c".repeat(64), codec: "prores", fps: 120, width: 200, seconds: 700, size: 5e9 }),
  };
  const probe = async (path) => { if (!videos[path]) throw Error("no such file"); return videos[path]; };
  const read = {
    path: "/plan.json", sha256: "p", errors: [], warnings: [],
    items: [
      { id: "ok", video: "/ok.mp4", youtube: { ...youtube, publishAt: "2026-12-07T00:10:00Z" }, tiktok: { caption: "c" } },
      { id: "wide", video: "/wide.mp4", youtube: { ...youtube }, tiktok: {} },
      { id: "bad", video: "/bad.mp4", tiktok: {} },
      { id: "again", video: "/ok.mp4", youtube: { ...youtube } },
      { id: "gone", video: "/gone.mp4", youtube: { ...youtube } },
    ],
  };
  const report = await checkPlan(read, { probe, now: NOW });
  const target = (id, platform) => report.targets.find(t => t.itemId === id && t.platform === platform);
  assert.match(target("ok", "youtube").errors[0], /less than 15 minutes away/u);
  assert.equal(target("ok", "youtube").short, true);
  assert.equal(target("ok", "youtube").key, `youtube:${"a".repeat(64)}`);
  assert.deepEqual(target("ok", "tiktok").errors, []);
  assert.equal(target("wide", "youtube").short, false);
  assert.match(target("wide", "tiktok").warnings[0], /at most 3 minutes/u);
  assert.equal(target("bad", "tiktok").errors.length, 5);
  assert.match(target("again", "youtube").errors[0], /the same video goes to youtube in ok/u);
  assert.match(target("gone", "youtube").errors[0], /cannot be read: no such file/u);
  assert.equal(report.errorCount, 1 + 5 + 1 + 1);
  // A schedule that already went out is not an error later.
  const ledger = { targets: { [`youtube:${"a".repeat(64)}`]: { state: "done" } } };
  assert.deepEqual((await checkPlan({ ...read, items: [read.items[0]] }, { probe, now: NOW, ledger })).targets[0].errors, []);
});

test("probes a real video with ffprobe and hashes the file", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "publish-probe-"));
  try {
    const path = join(dir, "clip.mp4");
    try {
      await promisify(execFile)("ffmpeg", ["-v", "error", "-f", "lavfi", "-i", "color=c=blue:s=360x640:r=30:d=1", "-c:v", "libx264", "-pix_fmt", "yuv420p", path]);
    } catch { t.skip("ffmpeg is not installed"); return; }
    const probed = await probeVideo(path);
    assert.equal(probed.sha256, createHash("sha256").update(await readFile(path)).digest("hex"));
    assert.deepEqual({ codec: probed.codec, width: probed.width, height: probed.height, fps: probed.fps, mime: probed.mime }, { codec: "h264", width: 360, height: 640, fps: 30, mime: "video/mp4" });
    assert.ok(probed.seconds > 0.9 && probed.seconds < 1.1);
    await writeFile(join(dir, "notes.txt"), "x");
    await assert.rejects(probeVideo(join(dir, "notes.txt")), /not an \.mp4/u);
    await writeFile(join(dir, "fake.mp4"), "not a video");
    await assert.rejects(probeVideo(join(dir, "fake.mp4")));
  } finally { await rm(dir, { recursive: true, force: true }); }
});
