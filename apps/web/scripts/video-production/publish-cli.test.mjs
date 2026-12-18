import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtemp, readFile, rm, stat, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { connect as connectSocket } from "node:net";
import { main, parsePublishArgs } from "./publish-cli.mjs";
import { startOAuthListener } from "./publish-net.mjs";
import { UPLOAD_SCOPE, fakeServer, fakeTiktok, fakeYoutube, form, reply } from "./publish.fixture.mjs";

const NOW = Date.parse("2026-12-07T00:00:00Z");
const youtube = { title: "Kanji 水", description: "Water.", tags: ["kanji"], publishAt: "2026-12-10T09:00:00+09:00" };
const defaults = { youtube: { categoryId: "27", madeForKids: false, containsSyntheticMedia: false } };
const planFor = (items) => ({ kind: "contentgen-publish-plan", schemaVersion: 1, defaults, items });
const ITEMS = [
  { id: "a", video: "a.mp4", youtube, tiktok: { caption: "水 #kanji" } },
  { id: "b", video: "b.mp4", youtube: { ...youtube, title: "Kanji 火", publishAt: undefined } },
];

/** A plan folder with two small videos, fake platforms and fake Keychain secrets. */
async function setup({ youtubeFaults, youtubeOptions, tiktokFaults, tiktokOptions = { processingPolls: 0 } } = {}) {
  const dir = await mkdtemp(join(tmpdir(), "publish-cli-"));
  await writeFile(join(dir, "a.mp4"), "video a bytes");
  await writeFile(join(dir, "b.mp4"), "video b bytes!");
  const plan = join(dir, "plan.json");
  const writePlan = (items = ITEMS) => writeFile(plan, JSON.stringify(planFor(items)));
  await writePlan();
  const yt = await fakeYoutube(youtubeFaults, youtubeOptions);
  const tt = await fakeTiktok(tiktokFaults, tiktokOptions);
  const secrets = { "youtube-client-id": "yt-client", "youtube-client-secret": "yt-secret", "youtube-refresh-token": "yt-refresh",
    "tiktok-client-key": "tt-client", "tiktok-client-secret": "tt-secret", "tiktok-refresh-token": "tt-refresh-0" };
  const stored = [];
  const lines = [];
  const ledgerPath = join(dir, "ledger", "ledger.json");
  const deps = {
    log: (line) => lines.push(line), ledgerPath, now: () => NOW, sleep: async () => {}, actor: "tester", canStoreSecrets: true,
    probe: async (path) => {
      const bytes = await readFile(path);
      return { path, size: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex"), mime: "video/mp4", codec: "h264", width: 1080, height: 1920, fps: 30, seconds: 30 };
    },
    readSecret: async (name) => secrets[name] ?? "",
    storeSecret: async (name, value) => { stored.push({ name, value, requestsBefore: tt.requests.map(r => r.path) }); secrets[name] = value; },
    endpoints: { youtube: yt.endpoints, tiktok: tt.endpoints }, tiktokPoll: { pollEveryMs: 1 },
  };
  const run = (...argv) => main(argv, {}, deps);
  const ledger = async () => JSON.parse(await readFile(ledgerPath, "utf8"));
  const close = async () => { await yt.close(); await tt.close(); await rm(dir, { recursive: true, force: true }); };
  return { dir, plan, writePlan, yt, tt, secrets, stored, lines, ledgerPath, deps, run, ledger, close };
}

test("reads the commands and refuses options that do not apply", () => {
  assert.equal(parsePublishArgs(["--", "check", "p.json", "--json"]).json, true);
  assert.deepEqual(parsePublishArgs(["upload", "p.json", "--allow-network", "--only", "a", "--only", "b", "--platform", "tiktok"]).only, ["a", "b"]);
  assert.equal(parsePublishArgs(["connect", "tiktok", "--allow-network", "--port", "3455"]).port, 3455);
  assert.throws(() => parsePublishArgs([]), /Give a command/u);
  assert.throws(() => parsePublishArgs(["upload", "p.json"]), /add --allow-network/u);
  assert.throws(() => parsePublishArgs(["connect", "youtube"]), /add --allow-network/u);
  assert.throws(() => parsePublishArgs(["check"]), /needs the plan file/u);
  assert.throws(() => parsePublishArgs(["check", "p.json", "--allow-network"]), /not an option of check/u);
  assert.throws(() => parsePublishArgs(["upload", "p.json", "--allow-network", "--platform", "x"]), /youtube or tiktok/u);
  assert.throws(() => parsePublishArgs(["connect", "vimeo", "--allow-network"]), /youtube or tiktok/u);
  assert.throws(() => parsePublishArgs(["connect", "youtube", "--allow-network", "--port", "80"]), /1024 to 65535/u);
  assert.throws(() => parsePublishArgs(["check", "a.json", "b.json"]), /Unexpected value/u);
});

test("an upload needs an approval of this plan and these videos, and sends each target once", async () => {
  const s = await setup();
  try {
    const report = await s.run("check", s.plan);
    assert.equal(report.targets.length, 3);
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /no approval/u);
    assert.equal(s.yt.requests.length + s.tt.requests.length, 0);

    await s.run("approve", s.plan);
    const approval = (await s.ledger()).approvals[0];
    assert.equal(approval.actor, "tester");
    assert.deepEqual(approval.targets, ["a:youtube", "a:tiktok", "b:youtube"]);
    await s.run("approve", s.plan);
    assert.equal((await s.ledger()).approvals.length, 1);

    const outcome = await s.run("upload", s.plan, "--allow-network");
    assert.deepEqual(outcome, { done: 3, notDone: 0 });
    assert.equal(s.yt.sessions.size, 2);
    assert.equal(s.tt.uploads.size, 1);
    assert.deepEqual(s.yt.sessions.get("s1").metadata.status.publishAt, "2026-12-10T00:00:00.000Z");
    // TikTok's new refresh token is in the Keychain before the first upload request.
    assert.deepEqual(s.stored.map(x => [x.name, x.value, x.requestsBefore]), [["tiktok-refresh-token", "tt-refresh-1", ["/token"]]]);
    assert.ok(s.lines.some(line => line.includes("Paste this caption: 水 #kanji")));

    const saved = await readFile(s.ledgerPath, "utf8");
    assert.equal((await stat(s.ledgerPath)).mode & 0o777, 0o600);
    for (const secret of ["yt-access", "tt-access", "tt-refresh", "yt-refresh", "yt-secret", "tt-secret"]) assert.ok(!saved.includes(secret), `the ledger holds ${secret}`);
    const entries = Object.values(JSON.parse(saved).targets);
    assert.deepEqual(entries.map(e => [e.itemId, e.platform, e.state]), [["a", "youtube", "done"], ["a", "tiktok", "done"], ["b", "youtube", "done"]]);
    assert.ok(entries.every(e => !e.session && !e.uploadUrl));

    // A second run sends nothing.
    const requests = s.yt.requests.length + s.tt.requests.length;
    await s.run("upload", s.plan, "--allow-network");
    assert.equal(s.yt.requests.length + s.tt.requests.length, requests);
    assert.ok(s.lines.some(line => line.startsWith("a → youtube: already done")));

    // A changed plan needs a new approval. The video that went out does not go again.
    await s.writePlan([{ ...ITEMS[0], youtube: { ...youtube, title: "Kanji 水 (water)" } }, ITEMS[1]]);
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /changed after the last approval/u);
    await s.run("approve", s.plan);
    await s.run("upload", s.plan, "--allow-network");
    assert.equal(s.yt.requests.length + s.tt.requests.length, requests);
    s.lines.length = 0;
    await s.run("check", s.plan);
    assert.ok(s.lines.includes("  note: the plan's metadata changed after the upload. The platform keeps the earlier metadata. To change it on YouTube, run upload with --update-metadata."));

    // A changed video of an item that went out is an error: another upload makes a second post.
    await writeFile(join(s.dir, "b.mp4"), "video b, rendered again");
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /The plan has 1 error/u);
    assert.ok(s.lines.some(line => line.includes("youtube can already have this item")));
  } finally { await s.close(); }
});

test("a YouTube quota stop leaves its videos unsent, TikTok goes on, and the next run continues", async () => {
  let quota = true;
  const s = await setup({ youtubeFaults: { init: (record, res) => {
    if (!quota) return false;
    reply(res, 403, { error: { code: 403, message: "The quota is gone.", errors: [{ reason: "quotaExceeded" }] } });
    return true;
  } } });
  try {
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /2 target\(s\) are not done/u);
    assert.equal(s.yt.requests.filter(r => r.path === "/upload").length, 1);   // b was not tried
    assert.deepEqual(Object.values((await s.ledger()).targets).map(e => [e.itemId, e.platform, e.state]), [["a", "youtube", "pending"], ["a", "tiktok", "done"]]);
    assert.ok(s.lines.some(line => /youtube stopped\. YouTube stopped uploads for now \(quotaExceeded/u.test(line)));
    quota = false;
    assert.deepEqual(await s.run("upload", s.plan, "--allow-network"), { done: 3, notDone: 0 });
  } finally { await s.close(); }
});

test("--only and --platform choose targets, and an uncertain target waits for --retry-uncertain", async () => {
  const s = await setup();
  try {
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--only", "zz"), /no item with this id/u);
    assert.deepEqual(await s.run("upload", s.plan, "--allow-network", "--only", "a", "--platform", "youtube"), { done: 1, notDone: 0 });
    assert.equal(s.tt.requests.length, 0);
    assert.equal(s.yt.sessions.size, 1);

    const ledger = await s.ledger();
    const key = Object.keys(ledger.targets)[0];
    ledger.targets[key] = { ...ledger.targets[key], state: "uncertain", error: { reason: "session-expired-after-last-bytes" } };
    await writeFile(s.ledgerPath, JSON.stringify(ledger));
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--platform", "youtube"), /1 target\(s\) are not done/u);
    assert.ok(s.lines.some(line => line.startsWith("a → youtube: uncertain. Check YouTube Studio")));
    assert.equal(s.yt.sessions.size, 2);   // b went; a did not
    await s.run("upload", s.plan, "--allow-network", "--platform", "youtube", "--retry-uncertain");
    assert.equal(s.yt.sessions.size, 3);
    assert.equal((await s.ledger()).targets[key].state, "done");
  } finally { await s.close(); }
});

test("a missing connection stops only its platform", async () => {
  const s = await setup();
  try {
    delete s.secrets["tiktok-refresh-token"];
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /1 target\(s\) are not done/u);
    assert.ok(s.lines.some(line => line.includes('TikTok is not connected')));
    assert.equal(s.tt.requests.length, 0);
    assert.equal(s.yt.sessions.size, 2);
  } finally { await s.close(); }
});

test("status asks TikTok about a draft that is still in processing", async () => {
  const s = await setup({ tiktokOptions: { processingPolls: 1000 } });
  try {
    s.deps.tiktokPoll = { pollEveryMs: 1, pollTimes: 1 };
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--platform", "tiktok"), /1 target\(s\) are not done/u);
    assert.ok(s.lines.includes("  TikTok still processes the video. Run status --allow-network later."));
    const offline = await s.run("status", s.plan);
    assert.equal(offline.find(row => row.platform === "tiktok").state, "processing");
    s.tt.uploads.get("p1").status = "SEND_TO_USER_INBOX";
    s.lines.length = 0;
    const rows = await s.run("status", s.plan, "--allow-network");
    assert.equal(rows.find(row => row.platform === "tiktok").state, "done");
    assert.ok(s.lines.includes("  caption to paste: 水 #kanji"));
    assert.equal((await s.ledger()).targets[Object.keys((await s.ledger()).targets)[0]].state, "done");
  } finally { await s.close(); }
});

test("a lock stops a second command until its owner or a person removes it; a damaged ledger is not replaced", async () => {
  const s = await setup();
  try {
    await s.run("approve", s.plan);
    const lockPath = `${s.ledgerPath}.lock`;
    await writeFile(lockPath, String(process.pid));
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /Another publish command .*delete .*ledger\.json\.lock/u);
    // A lock of a process that stopped: two runs that both remove it could both get in, so the CLI asks a person.
    await writeFile(lockPath, "2147483646");
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /process 2147483646\) stopped and left the lock .*delete that file/u);
    assert.equal(await readFile(lockPath, "utf8"), "2147483646");
    assert.equal(s.tt.requests.length + s.yt.requests.length, 0);
    await rm(lockPath);
    assert.deepEqual(await s.run("upload", s.plan, "--allow-network", "--platform", "tiktok"), { done: 1, notDone: 0 });
    await assert.rejects(readFile(lockPath), { code: "ENOENT" });   // released
    await writeFile(s.ledgerPath, "{");
    await assert.rejects(s.run("approve", s.plan), /not valid JSON/u);
    assert.equal(await readFile(s.ledgerPath, "utf8"), "{");
    // An array drops the named entries when it is written, so the uploads would be lost.
    await writeFile(s.ledgerPath, JSON.stringify({ kind: "contentgen-publish-ledger", schemaVersion: 1, approvals: [], targets: [] }));
    await assert.rejects(s.run("approve", s.plan), /not a schemaVersion 1/u);
  } finally { await s.close(); }
});

test("an item that went out from another video file is not sent again, and status finds it when the video is gone", async () => {
  const s = await setup();
  try {
    await s.run("approve", s.plan);
    await s.run("upload", s.plan, "--allow-network");
    // The video of item a is rendered again: new bytes for the same plan item.
    await writeFile(join(s.dir, "a.mp4"), "video a bytes, rendered again");
    s.lines.length = 0;
    await assert.rejects(s.run("approve", s.plan), /error/u);
    assert.equal(s.lines.filter(line => line.includes("can already have this item from the video") && line.includes("Another upload makes a second post")).length, 2);
    // The same plan file through a symlink is the same plan.
    await symlink(s.dir, join(s.dir, "self"));
    s.lines.length = 0;
    await assert.rejects(s.run("approve", join(s.dir, "self", "plan.json")), /error/u);
    assert.equal(s.lines.filter(line => line.includes("can already have this item from the video")).length, 2);
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /error/u);
    assert.equal(s.yt.sessions.size, 2);
    assert.equal(s.tt.uploads.size, 1);
    // A new id is a new post. A video that changes after the approval needs a new approval.
    await s.writePlan([{ ...ITEMS[0], id: "a2" }, ITEMS[1]]);
    await s.run("approve", s.plan);
    await writeFile(join(s.dir, "a.mp4"), "video a bytes, rendered a third time");
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /changed after the last approval/u);
    assert.equal(s.yt.sessions.size, 2);
    // The video is gone: status still shows the earlier uploads.
    await rm(join(s.dir, "a.mp4"));
    await s.writePlan();
    const rows = await s.run("status", s.plan);
    assert.deepEqual(rows.filter(row => row.itemId === "a").map(row => [row.platform, row.state]), [["youtube", "done"], ["tiktok", "done"]]);
  } finally { await s.close(); }
});

test("status --allow-network fails when TikTok cannot be checked; an upload that selects nothing fails", async () => {
  const faults = {};
  const s = await setup({ tiktokFaults: faults, tiktokOptions: { processingPolls: 1000 } });
  try {
    s.deps.tiktokPoll = { pollEveryMs: 1, pollTimes: 1 };
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--platform", "tiktok"), /1 target\(s\) are not done/u);
    // TikTok answers the status request with an error: the draft was not checked.
    faults.status = (record, res) => { reply(res, 503, {}); return true; };
    await assert.rejects(s.run("status", s.plan, "--allow-network"), /status check did not finish: TikTok did not give the status of a \(internal_error\)/u);
    delete faults.status;
    delete s.secrets["tiktok-refresh-token"];
    await assert.rejects(s.run("status", s.plan, "--allow-network"), /TikTok status check did not finish: TikTok is not connected/u);
    const requests = s.yt.requests.length + s.tt.requests.length;
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--only", "b", "--platform", "tiktok"), /No target of the plan matches/u);
    assert.equal(s.yt.requests.length + s.tt.requests.length, requests);
  } finally { await s.close(); }
});

test("the sign-in listener answers a malformed request and keeps waiting", async () => {
  const listener = await startOAuthListener({ timeoutMs: 5000 });
  try {
    const { port } = new URL(listener.redirectUri);
    const raw = await new Promise((resolveRaw, reject) => {
      const socket = connectSocket(Number(port), "127.0.0.1", () => socket.end("GET //[ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"));
      let text = "";
      socket.on("data", (data) => { text += data; });
      socket.on("end", () => resolveRaw(text));
      socket.on("error", reject);
    });
    assert.match(raw, /^HTTP\/1\.1 400/u);
    const code = listener.waitForCode("state-1");
    const answer = await fetch(`${listener.redirectUri}?state=state-1&code=c1`);
    assert.equal(answer.status, 200);
    assert.equal(await code, "c1");
  } finally { await listener.close(); }
});

test("check --json leaves out the upload session URLs that the ledger holds", async () => {
  const s = await setup();
  try {
    const report = await s.run("check", s.plan);
    const [yt, tt] = report.targets;
    await s.run("approve", s.plan);
    const ledger = await s.ledger();
    ledger.targets[yt.key] = { platform: "youtube", state: "sending", session: { uri: "https://upload.example/session-capability" } };
    ledger.targets[tt.key] = { platform: "tiktok", state: "sending", remote: { publishId: "p7" }, uploadUrl: "https://upload.example/upload-capability" };
    await writeFile(s.ledgerPath, JSON.stringify(ledger));
    s.lines.length = 0;
    await s.run("check", s.plan, "--json");
    const printed = s.lines.join("\n");
    assert.ok(!printed.includes("capability"), printed);
    assert.equal(JSON.parse(printed).targets[1].ledger.remote.publishId, "p7");
  } finally { await s.close(); }
});

test("TikTok uses a refresh token only from the Keychain, and stops when the Keychain does not save the new one", async () => {
  const s = await setup();
  try {
    await s.run("approve", s.plan);
    // A locked Keychain gives no refresh token. The CLI cannot save a new token, so it does not use the token in the environment.
    s.deps.readSecret = async (name, { env }) => (name === "tiktok-refresh-token" ? env.CONTENTGEN_TIKTOK_REFRESH_TOKEN ?? "" : s.secrets[name] ?? "");
    await assert.rejects(main(["upload", s.plan, "--allow-network"], { CONTENTGEN_TIKTOK_REFRESH_TOKEN: "tt-refresh-0" }, s.deps), /1 target\(s\) are not done/u);
    assert.ok(s.lines.some(line => line.includes("the Keychain gives no TikTok refresh token")));
    assert.equal(s.tt.requests.length, 0);
    assert.equal(s.yt.sessions.size, 2);

    // The Keychain gives the token but does not save the new one: the CLI sends no video with the access token.
    s.deps.readSecret = async (name) => s.secrets[name] ?? "";
    s.deps.storeSecret = async () => { throw Error("User interaction is not allowed."); };
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /1 target\(s\) are not done/u);
    assert.ok(s.lines.some(line => line.includes("the Keychain did not save it (User interaction is not allowed.)")));
    assert.deepEqual(s.tt.requests.map(r => r.path), ["/token"]);
    s.deps.canStoreSecrets = false;
    let listened = false;
    s.deps.listen = async () => { listened = true; };
    await assert.rejects(s.run("connect", "tiktok", "--allow-network"), /macOS Keychain/u);
    assert.equal(listened, false);
  } finally { await s.close(); }
});

/** A sign-in server that checks the PKCE verifier against the challenge from the sign-in page. */
async function connectWith(platform, check) {
  const s = await setup();
  let challenge = null;
  const token = await fakeServer((record, res) => {
    const body = form(record);
    if (check(body.code_verifier) !== challenge) return reply(res, 400, { error: "invalid_grant" });
    return reply(res, 200, platform === "youtube"
      ? { access_token: "a", refresh_token: "new-refresh", scope: "https://www.googleapis.com/auth/youtube.upload" }
      : { access_token: "a", refresh_token: "new-refresh", open_id: "open-9", scope: "video.upload" });
  });
  const answers = [];
  s.deps.endpoints[platform] = { ...s.deps.endpoints[platform], token: `${token.base}/token` };
  s.deps.openBrowser = async (url) => {
    const page = new URL(url);
    challenge = page.searchParams.get("code_challenge");
    const back = new URL(page.searchParams.get("redirect_uri"));
    back.searchParams.set("state", "forged");
    back.searchParams.set("code", "evil");
    answers.push((await fetch(back)).status);
    back.searchParams.set("state", page.searchParams.get("state"));
    back.searchParams.set("code", "good-code");
    answers.push((await fetch(back)).status);
    s.page = page;
  };
  try {
    await s.run("connect", platform, "--allow-network");
    return { s, answers, request: token.requests[0] };
  } finally { await token.close(); await s.close(); }
}

test("connect youtube: S256 PKCE, the state check, and the refresh token goes to the Keychain", async () => {
  const sha = (v) => createHash("sha256").update(v).digest("base64url");
  const { s, answers, request } = await connectWith("youtube", sha);
  assert.deepEqual(answers, [400, 200]);
  assert.deepEqual(Object.fromEntries([...s.page.searchParams].filter(([k]) => ["client_id", "scope", "code_challenge_method", "access_type", "prompt", "response_type"].includes(k))),
    { client_id: "yt-client", scope: "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.force-ssl", code_challenge_method: "S256", access_type: "offline", prompt: "consent", response_type: "code" });
  assert.match(s.page.searchParams.get("redirect_uri"), /^http:\/\/127\.0\.0\.1:\d+\/callback\/$/u);
  assert.equal(form(request).code, "good-code");
  assert.deepEqual(s.stored.map(x => [x.name, x.value]), [["youtube-refresh-token", "new-refresh"]]);
  // Google gave only the upload scope: the person unticked the edit permission on the consent page.
  assert.ok(s.lines.some(line => line.startsWith("warning: uploads work, but captions and metadata changes do not.")));
});

test("connect tiktok: the challenge is the hex SHA-256 that the desktop Login Kit asks for", async () => {
  const hex = (v) => createHash("sha256").update(v).digest("hex");
  const { s, answers, request } = await connectWith("tiktok", hex);
  assert.deepEqual(answers, [400, 200]);
  assert.equal(s.page.searchParams.get("client_key"), "tt-client");
  assert.equal(s.page.searchParams.get("scope"), "video.upload");
  assert.deepEqual(Object.keys(form(request)).sort(), ["client_key", "client_secret", "code", "code_verifier", "grant_type", "redirect_uri"]);
  assert.deepEqual(s.stored.map(x => [x.name, x.value]), [["tiktok-refresh-token", "new-refresh"]]);
  assert.ok(s.lines.some(line => line.includes("open_id open-9")));
});

/** A PNG header of 1280×720: the signature and the IHDR chunk. */
const PNG = (() => {
  const bytes = Buffer.alloc(33);
  bytes.writeUInt32BE(0x89504e47, 0); bytes.writeUInt32BE(0x0d0a1a0a, 4); bytes.writeUInt32BE(13, 8); bytes.write("IHDR", 12, "latin1");
  bytes.writeUInt32BE(1280, 16); bytes.writeUInt32BE(720, 20);
  return bytes;
})();
const SRT = (text) => `1\n00:00:00,000 --> 00:00:02,000\n${text}\n`;
/** The requests to YouTube other than token refreshes. */
const calls = (s) => s.yt.requests.filter(r => r.path !== "/token");
const withFiles = (item = ITEMS[1]) => ({ ...item, youtube: { ...item.youtube, thumbnail: "thumb.png", captions: [{ language: "en", file: "en.srt" }, { language: "ko", file: "ko.srt" }] } });

test("after the upload a YouTube video gets its thumbnail and captions; a later run sends only what changed, after a new approval", async () => {
  const s = await setup();
  try {
    await writeFile(join(s.dir, "thumb.png"), PNG);
    await writeFile(join(s.dir, "en.srt"), SRT("Water"));
    await writeFile(join(s.dir, "ko.srt"), SRT("물"));
    await s.writePlan([ITEMS[0], withFiles()]);
    await s.run("check", s.plan);
    assert.ok(s.lines.includes("  captions: 2 track(s), cues in brackets: en (1), ko (1)"));
    await s.run("approve", s.plan);
    assert.deepEqual(Object.values((await s.ledger()).approvals[0].files).length, 3);
    assert.deepEqual(await s.run("upload", s.plan, "--allow-network"), { done: 3, notDone: 0 });
    const videoId = Object.values((await s.ledger()).targets).find(e => e.itemId === "b").remote.videoId;
    assert.deepEqual(s.yt.thumbnails.get(videoId).data, PNG);
    assert.deepEqual([...s.yt.captions.values()].map(c => [c.videoId, c.language, c.data.toString()]), [[videoId, "en", SRT("Water")], [videoId, "ko", SRT("물")]]);
    assert.ok(s.lines.includes("  thumbnail: set") && s.lines.includes("  captions: 2 of 2 on YouTube"));

    // Nothing changed: the second run sends nothing.
    const sent = calls(s).length;
    await s.run("upload", s.plan, "--allow-network");
    assert.equal(calls(s).length, sent);

    // A changed caption file needs a new approval, then it replaces its track only.
    await writeFile(join(s.dir, "en.srt"), SRT("Water!"));
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /changed after the last approval/u);
    await s.run("approve", s.plan);
    s.lines.length = 0;
    await s.run("upload", s.plan, "--allow-network");
    const after = calls(s).slice(sent).map(r => `${r.method} ${r.path}`);
    assert.deepEqual(after, ["GET /api/captions", "PUT /caption-upload"]);
    assert.deepEqual([...s.yt.captions.values()].map(c => c.data.toString()), [SRT("Water!"), SRT("물")]);
    await s.run("status", s.plan);
    assert.ok(s.lines.includes("  thumbnail: done") && s.lines.includes("  captions: 2 of 2 on YouTube"));
  } finally { await s.close(); }
});

test("--update-metadata changes the title of a video on YouTube; without it the plan's change stays a note", async () => {
  const s = await setup();
  try {
    await s.run("approve", s.plan);
    await s.run("upload", s.plan, "--allow-network", "--only", "b");
    await s.writePlan([ITEMS[0], { ...ITEMS[1], youtube: { ...ITEMS[1].youtube, title: "Kanji 火 (fire)" } }]);
    await s.run("approve", s.plan);
    const sent = calls(s).length;
    await s.run("upload", s.plan, "--allow-network", "--only", "b");
    assert.equal(calls(s).length, sent);
    // With no audio language, YouTube would set English (US): the change waits for the plan to give one.
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--only", "b", "--update-metadata"), /1 target\(s\) are not done/u);
    assert.ok(s.lines.some(line => line.includes("needs-audio-language")));
    await s.writePlan([ITEMS[0], { ...ITEMS[1], youtube: { ...ITEMS[1].youtube, title: "Kanji 火 (fire)", defaultAudioLanguage: "ja" } }]);
    await s.run("approve", s.plan);
    s.lines.length = 0;
    await s.run("upload", s.plan, "--allow-network", "--only", "b", "--update-metadata");
    const [video] = s.yt.videos.values();
    assert.equal(video.snippet.title, "Kanji 火 (fire)");
    assert.equal(video.status.privacyStatus, "private");
    assert.ok(s.lines.some(line => line.startsWith("  metadata: changed on YouTube")));
    s.lines.length = 0;
    await s.run("check", s.plan);
    assert.ok(!s.lines.some(line => line.includes("metadata changed after the upload")));
    // A second run has nothing to change.
    const before = calls(s).length;
    await s.run("upload", s.plan, "--allow-network", "--only", "b", "--update-metadata");
    assert.equal(calls(s).length, before);
  } finally { await s.close(); }
});

test("a YouTube connection with only the upload scope sends the video and the thumbnail, and says to connect again for captions", async () => {
  const s = await setup({ youtubeOptions: { scope: UPLOAD_SCOPE } });
  try {
    await writeFile(join(s.dir, "thumb.png"), PNG);
    await writeFile(join(s.dir, "en.srt"), SRT("Water"));
    await writeFile(join(s.dir, "ko.srt"), SRT("물"));
    await s.writePlan([withFiles()]);
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network"), /1 target\(s\) are not done/u);
    assert.equal(s.yt.thumbnails.size, 1);
    assert.equal(s.yt.captions.size, 0);
    assert.ok(s.lines.some(line => line.includes('Run "connect youtube --allow-network" again')));
    assert.ok(!s.yt.requests.some(r => r.path.includes("caption")));
  } finally { await s.close(); }
});

test("a quota stop from captions stops only the extras: the next video still goes up", async () => {
  const quota = (record, res) => (reply(res, 403, { error: { code: 403, message: "Quota.", errors: [{ reason: "quotaExceeded" }] } }), true);
  const s = await setup({ youtubeFaults: { captionInsert: quota } });
  try {
    await writeFile(join(s.dir, "thumb.png"), PNG);
    await writeFile(join(s.dir, "en.srt"), SRT("Water"));
    await writeFile(join(s.dir, "ko.srt"), SRT("물"));
    await s.writePlan([withFiles(), withFiles(ITEMS[0])]);
    await s.run("approve", s.plan);
    await assert.rejects(s.run("upload", s.plan, "--allow-network", "--platform", "youtube"), /2 target\(s\) are not done/u);
    assert.equal(s.yt.videos.size, 2);
    assert.equal(s.yt.captions.size, 0);
    assert.equal(s.yt.requests.filter(r => r.path === "/caption-upload").length, 1);   // the second video sends no caption after the stop
    assert.ok(s.lines.some(line => line.startsWith("  thumbnail, captions and metadata wait for a later run")));
    assert.ok(s.lines.some(line => line.endsWith("stopped: youtube extras")));
  } finally { await s.close(); }
});
