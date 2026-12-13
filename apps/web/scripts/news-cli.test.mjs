import assert from "node:assert/strict";
import { test } from "node:test";
import { apiBase, clean, formatPreview, formatStatus, run } from "./news-cli.mjs";

function recorder(replies) {
  const calls = [];
  const fetch = async (url, init = {}) => {
    calls.push({ url: String(url), method: init.method ?? "GET", headers: init.headers ?? {} });
    const reply = replies.shift() ?? { status: 500, body: {} };
    return {
      ok: reply.status >= 200 && reply.status < 300,
      status: reply.status,
      json: async () => reply.body,
    };
  };
  return { calls, fetch };
}

function capture() {
  const lines = [];
  return { lines, out: (line) => lines.push(line), text: () => lines.join("\n") };
}

test("only a loopback http server is called", () => {
  assert.equal(apiBase({}).href, "http://127.0.0.1:8787/");
  for (const ok of ["http://127.0.0.1:9000", "http://localhost:8787/"]) {
    assert.ok(apiBase({ CONTENTGEN_API: ok }), ok);
  }
  for (const bad of [
    "https://example.com",
    "http://10.0.0.5:8787",
    // The server trusts only 127.0.0.1 and localhost as Host.
    "http://[::1]:8787",
    "http://127.0.0.1.example.com:8787",
    "http://localhost.example.com",
    "http://user:pw@127.0.0.1:8787",
    "https://127.0.0.1:8787",
    "file:///etc/passwd",
    "not a url",
  ]) {
    assert.throws(() => apiBase({ CONTENTGEN_API: bad }), /loopback/, bad);
  }
});

test("a refused URL makes no request", async () => {
  const { calls, fetch } = recorder([]);
  const err = capture();
  const code = await run(["status"], {
    env: { CONTENTGEN_API: "https://example.com" },
    fetch,
    out: () => {},
    err: err.out,
  });
  assert.equal(code, 1);
  assert.equal(calls.length, 0);
  assert.match(err.text(), /ループバック/);
  assert.match(err.text(), /loopback/);
});

test("untrusted text loses control characters", () => {
  assert.equal(clean("a\u001b[31mred\u0007\nnext‮evil"), "a [31mred next evil");
  assert.equal(clean(null), "");
  assert.equal(clean("x".repeat(500)).length, 200);
});

test("pair asks the server for a code with the local header", async () => {
  const { calls, fetch } = recorder([
    {
      status: 200,
      body: {
        code: "K7QX2M9P",
        expiresAt: 1_800_000_600,
        instructions: "Telegramでボットに /start K7QX2M9P を送ってください",
      },
    },
  ]);
  const out = capture();
  assert.equal(await run(["pair", "--replace"], { env: {}, fetch, out: out.out, err: () => {} }), 0);
  assert.equal(calls[0].url, "http://127.0.0.1:8787/api/news/telegram/pairing?replace=true");
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].headers["x-contentgen-news"], "local-only");
  assert.match(out.text(), /\/start K7QX2M9P/);
  assert.match(out.text(), /Send \/start K7QX2M9P to the bot/);
});

test("pair explains an existing pairing", async () => {
  const { fetch } = recorder([{ status: 409, body: { error: { message: "already paired" } } }]);
  const err = capture();
  assert.equal(await run(["pair"], { env: {}, fetch, out: () => {}, err: err.out }), 1);
  assert.match(err.text(), /--replace/);
});

test("status prints Japanese and English lines", () => {
  const text = formatStatus({
    enabled: true,
    deskEnabled: true,
    paired: true,
    sourcesTotal: 12,
    sourcesFailing: [{ name: "Down\u001b Feed", since: 0 }],
    itemsToday: 5,
    lastRun: { jstDate: "2026-12-11", state: "ranked" },
    nextCutoff: { jst: "12/12 04:00 JST", creatorLocal: "12/11 13:00 CST" },
    telegramFailing: [{ kind: "top3", jstDate: "2026-12-11", lastError: "network error" }],
    lastTick: null,
    configError: null,
  }).join("\n");
  assert.match(text, /この番組: オン/);
  assert.match(text, /This show: on/);
  assert.match(text, /ニュースデスク: オン/);
  assert.match(text, /News desk: on/);
  assert.match(text, /Down Feed/);
  assert.doesNotMatch(text, /\u001b/);
  assert.match(text, /12\/12 04:00 JST/);
  assert.match(text, /12\/11 13:00 CST/);
  assert.match(text, /network error/);
  const off = formatStatus({ enabled: false, deskEnabled: false, paired: false, sourcesTotal: 0, sourcesFailing: [],
    itemsToday: 0, lastRun: null, nextCutoff: { jst: "x", creatorLocal: "y" }, telegramFailing: [] }).join("\n");
  assert.match(off, /この番組: オフ/);
  assert.match(off, /no external calls/);
  assert.match(off, /shows\.jp-ai-news\.enabled: true/);
});

test("a show that is off while another polls does not claim no external calls", () => {
  const status = { enabled: false, deskEnabled: true, paired: true, sourcesTotal: 0, sourcesFailing: [],
    itemsToday: 0, lastRun: null, nextCutoff: { jst: "x", creatorLocal: "y" }, telegramFailing: [],
    telegramPoll: { at: 1_796_929_500, outcome: "ok" } };
  for (const show of ["jp-ai-news", "jplaunch-news"]) {
    const text = formatStatus(status, show).join("\n");
    assert.match(text, /この番組: オフ \/ This show: off/);
    assert.doesNotMatch(text, /no external calls/);
    assert.doesNotMatch(text, /外部への通信はしません/);
    assert.match(text, /ニュースデスク: オン/);
    assert.match(text, new RegExp(`shows\\.${show}\\.enabled: true`));
  }
  // An older server without the desk-wide flag: no claim either way.
  const old = formatStatus({ ...status, deskEnabled: undefined }).join("\n");
  assert.doesNotMatch(old, /no external calls/);
});

test("status prints the last tick and why Telegram cannot be read", () => {
  const base = { enabled: true, paired: false, sourcesTotal: 3, sourcesFailing: [], itemsToday: 0,
    lastRun: null, nextCutoff: { jst: "x", creatorLocal: "y" }, telegramFailing: [] };
  const text = formatStatus({
    ...base,
    lastTick: { at: 1_796_929_500, enabled: true, busy: false, polled: 8, pollFailures: 2, newItems: 5,
      captured: 3, cutoff: "ranked", deadlinePicks: 0, sent: 1, telegram: "unpaired",
      failedSteps: ["capture:database\u001b[2J"] },
    telegramPoll: { at: 1_796_929_560, outcome: "bad-token" },
  }).join("\n");
  assert.match(text, /前回の処理 \/ Last tick: 12\/11 04:05 JST/);
  assert.match(text, /取得 8件（失敗 2件）/);
  assert.match(text, /polled 8 \(2 failed\)/);
  assert.match(text, /新着 5件/);
  assert.match(text, /締め: ranked/);
  assert.match(text, /失敗した処理 \/ Failed steps: capture:database \[2J/);
  assert.doesNotMatch(text, /\u001b/);
  assert.match(text, /Telegram 受信 \/ Telegram polling: 12\/11 04:06 JST/);
  assert.match(text, /ボットトークンの形式が違います/);
  assert.match(text, /the bot token is malformed/);
  for (const [outcome, ja, en] of [
    ["ok", "正常", "ok"],
    ["no-token", "ボットトークンがありません", "no bot token"],
    ["unauthorized", "受け付けません", "rejects the bot token"],
    ["conflict", "別のプログラム", "another program"],
    ["network", "エラー", "error: network"],
  ]) {
    const line = formatStatus({ ...base, lastTick: null, telegramPoll: { at: 1_796_929_560, outcome } })
      .find(l => l.startsWith("Telegram 受信"));
    assert.ok(line?.includes(ja) && line.includes(en), `${outcome}: ${line}`);
  }
  const none = formatStatus({ ...base, lastTick: null, telegramPoll: null }).join("\n");
  assert.match(none, /前回の処理: まだなし \/ Last tick: none yet/);
  assert.doesNotMatch(none, /Telegram 受信/);
});

test("preview lists the stories that would be sent", () => {
  const text = formatPreview({
    topN: 3,
    stories: [
      { position: 1, tier: "A", headline: "Introducing GPT-6", primary: { publisher: "openai.com" }, usPublishers: 2 },
      { position: 2, tier: "C", headline: "Leak\u0007", primary: null, usPublishers: 1, unconfirmed: true },
    ],
    problems: [{ name: "Down Feed", since: 0 }],
  }).join("\n");
  assert.match(text, /1\. \[A\] Introducing GPT-6/);
  assert.match(text, /openai\.com/);
  assert.match(text, /【未確認】Leak/);
  assert.match(text, /なし/);
  assert.match(text, /Down Feed/);
  assert.doesNotMatch(text, /\u0007/);
  assert.match(formatPreview({ topN: 3, stories: [], problems: [] }).join("\n"), /No stories/);
});

test("status and the weekly preview name relisted pages apart from failing ones", () => {
  const base = { enabled: true, paired: true, sourcesTotal: 3, sourcesFailing: [], itemsToday: 0,
    lastRun: null, nextCutoff: { jst: "x", creatorLocal: "y" }, telegramFailing: [] };
  const status = formatStatus({
    ...base,
    relistedPages: [{ name: "観光庁 新着\u001b", at: 1_796_929_500 }],
  }).join("\n");
  assert.match(status, /再取得したページ \/ Relisted pages: 観光庁 新着（12\/11 04:05 JST）/);
  assert.match(status, /取得できない: 0件/);
  assert.doesNotMatch(status, /\u001b/);
  assert.doesNotMatch(formatStatus(base).join("\n"), /再取得/);
  const preview = formatPreview({
    schema: "news-week/v1", topN: 7, stories: [], watch: [], problems: [],
    relisted: [{ name: "観光庁 新着", at: 1_796_929_500 }],
  }).join("\n");
  assert.match(preview, /再取得したページ \/ Relisted pages: 観光庁 新着/);
  assert.doesNotMatch(preview, /Failing sources/);
});

test("an unknown command prints usage", async () => {
  const { calls, fetch } = recorder([]);
  const err = capture();
  assert.equal(await run(["publish"], { env: {}, fetch, out: () => {}, err: err.out }), 2);
  assert.equal(calls.length, 0);
  assert.match(err.text(), /pnpm news pair\|status\|preview/);
});

test("an unreachable server is a clear failure", async () => {
  const fetch = async () => {
    throw new TypeError("fetch failed");
  };
  const err = capture();
  assert.equal(await run(["status"], { env: {}, fetch, out: () => {}, err: err.out }), 1);
  assert.match(err.text(), /サーバー/);
  assert.match(err.text(), /server/);
});

test("status --show asks for that show", async () => {
  const { calls, fetch } = recorder([
    { status: 200, body: { enabled: true, paired: true, sourcesTotal: 4, sourcesFailing: [], itemsToday: 2,
      lastRun: { jstDate: "2026-12-11", state: "ranked" }, nextCutoff: { jst: "12/18 21:00 JST", creatorLocal: "12/18 06:00 CST" },
      telegramFailing: [], lastTick: null, weekRun: { runDate: "2026-12-11", outcome: "ranked" } } },
  ]);
  const out = capture();
  assert.equal(await run(["status", "--show", "jplaunch-news"], { env: {}, fetch, out: out.out, err: () => {} }), 0);
  assert.equal(calls[0].url, "http://127.0.0.1:8787/api/news/status?show=jplaunch-news");
  assert.match(out.text(), /jplaunch-news/);
  assert.match(out.text(), /今週の締め.*2026-12-11.*ranked/);
  assert.match(out.text(), /This week's cutoff.*ranked/);
});

test("preview --show asks for that show and lists the week", async () => {
  const { calls, fetch } = recorder([
    { status: 200, body: { schema: "news-week/v1", showId: "jplaunch-news", topN: 7,
      stories: [{ position: 1, tier: "B", categoryLabel: "ルール", headline: "免税制度の見直し\u001b", primary: { publisher: "mlit.go.jp" }, publishers: 0 }],
      watch: [{ headline: "JESTA導入へ", categoryLabel: "ルール" }], problems: [] } },
  ]);
  const out = capture();
  assert.equal(await run(["preview", "--show", "jplaunch-news"], { env: {}, fetch, out: out.out, err: () => {} }), 0);
  assert.equal(calls[0].url, "http://127.0.0.1:8787/api/news/preview?show=jplaunch-news");
  assert.match(out.text(), /1\. \[B\] 【ルール】免税制度の見直し/);
  assert.match(out.text(), /報道 \/ Outlets: 0/);
  assert.match(out.text(), /【未確認】JESTA導入へ/);
  assert.doesNotMatch(out.text(), /\u001b/);
});

test("a bad show id prints usage and asks nothing", async () => {
  for (const argv of [
    ["status", "--show", "../x"],
    ["status", "--show"],
    ["preview", "--show", "Jplaunch"],
    ["status", "--show", "a".repeat(41)],
    ["pair", "--show", "jplaunch-news"],
  ]) {
    const { calls, fetch } = recorder([]);
    const err = capture();
    assert.equal(await run(argv, { env: {}, fetch, out: () => {}, err: err.out }), 2, argv.join(" "));
    assert.equal(calls.length, 0, argv.join(" "));
    assert.match(err.text(), /--show/, argv.join(" "));
  }
});

test("without --show the default show is asked as before", async () => {
  const { calls, fetch } = recorder([{ status: 200, body: { topN: 3, stories: [], problems: [] } }]);
  assert.equal(await run(["preview"], { env: {}, fetch, out: () => {}, err: () => {} }), 0);
  assert.equal(calls[0].url, "http://127.0.0.1:8787/api/news/preview");
});

test("a show the server does not know is named", async () => {
  const { fetch } = recorder([{ status: 404, body: { error: "unknown-show" } }]);
  const err = capture();
  assert.equal(await run(["status", "--show", "nope"], { env: {}, fetch, out: () => {}, err: err.out }), 1);
  assert.match(err.text(), /No such show: nope/);
});
