#!/usr/bin/env node
// pnpm news pair|status|preview [--show <id>]
//
// Talks to the local ContentGen server only: http://127.0.0.1:8787, or
// CONTENTGEN_API when it names a loopback http address. Every line is
// printed in Japanese and English. Text that came from feeds is untrusted,
// so control characters are removed before it reaches the terminal.

import { pathToFileURL } from "node:url";

export const DEFAULT_API = "http://127.0.0.1:8787";
// The hosts the server accepts as Host; it refuses [::1].
const LOOPBACK_HOSTS = new Set(["127.0.0.1", "localhost"]);
const TEXT_CAP = 200;
export const DEFAULT_SHOW = "jp-ai-news";
const SHOW_ID = /^[a-z0-9-]{1,40}$/;
const USAGE = "使い方 / Usage: pnpm news pair|status|preview [--show <id>]"
  + "  (pair --replace で別のチャットに変更 / to pair another chat;"
  + " --show は status と preview だけ、既定は jp-ai-news / --show is for status and preview, default jp-ai-news)";

/** The server base URL. Throws unless it is plain http on a loopback host. */
export function apiBase(env = process.env) {
  const raw = env.CONTENTGEN_API || DEFAULT_API;
  let url;
  try {
    url = new URL(raw);
  } catch {
    url = null;
  }
  if (!url || url.protocol !== "http:" || !LOOPBACK_HOSTS.has(url.hostname) || url.username || url.password) {
    throw new Error("CONTENTGEN_API はループバックの http アドレスだけ使えます / CONTENTGEN_API must be a loopback http address");
  }
  return new URL(`${url.origin}/`);
}

/** Untrusted text without control or bidirectional-override characters, capped. */
export function clean(text) {
  if (text === null || text === undefined) return "";
  return String(text)
    .replace(/[\u0000-\u001f\u007f-\u009f‎‏‪-‮⁦-⁩]/g, " ")
    .replace(/ {2,}/g, " ")
    .trim()
    .slice(0, TEXT_CAP);
}

function jstTime(epoch) {
  if (!Number.isFinite(epoch) || epoch <= 0) return "?";
  return new Date(epoch * 1000).toLocaleString("ja-JP", { timeZone: "Asia/Tokyo", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) + " JST";
}

// Why the desk cannot read the bot's updates, by the server's fixed outcome.
const POLL_OUTCOMES = {
  ok: ["正常", "ok"],
  off: ["オフ", "off"],
  "no-token": ["ボットトークンがありません（設定で保存してください）", "no bot token (save it in Settings)"],
  "bad-token": ["ボットトークンの形式が違います（設定で保存し直してください）", "the bot token is malformed (save it again in Settings)"],
  "token-unreadable": ["キーチェーンからボットトークンを読めません", "cannot read the bot token from Keychain"],
  unauthorized: ["Telegram がボットトークンを受け付けません（401）。BotFather で確認してください", "Telegram rejects the bot token (401); check it with BotFather"],
  conflict: ["別のプログラムがこのボットを読んでいます（409）", "another program is reading this bot's updates (409)"],
};

function pollLine(poll) {
  const outcome = clean(poll.outcome);
  const [ja, en] = POLL_OUTCOMES[outcome] ?? ["エラー", `error: ${outcome}`];
  const at = jstTime(poll.at);
  return `Telegram 受信 / Telegram polling: ${at} ${ja} / ${en}`;
}

function tickLines(tick, weekly) {
  if (!tick) return ["前回の処理: まだなし / Last tick: none yet"];
  const at = jstTime(tick.at);
  const n = (value) => (Number.isFinite(value) ? value : 0);
  const lines = [
    `前回の処理 / Last tick: ${at} 取得 ${n(tick.polled)}件（失敗 ${n(tick.pollFailures)}件） 新着 ${n(tick.newItems)}件 保存 ${n(tick.captured)}件 送信 ${n(tick.sent)}件`
      + ` / polled ${n(tick.polled)} (${n(tick.pollFailures)} failed), new ${n(tick.newItems)}, saved ${n(tick.captured)}, sent ${n(tick.sent)}`,
  ];
  if (tick.cutoff) lines.push(`  締め: ${clean(tick.cutoff)} / Cutoff: ${clean(tick.cutoff)}`);
  if (n(tick.deadlinePicks) > 0) {
    lines.push(weekly
      ? "  締め切りで今週の選択を確定しました / Closed the week's selection at the deadline"
      : "  締め切りで #1 を選びました / Picked #1 at the deadline");
  }
  if (tick.telegram) lines.push(`  Telegram 未送信の理由 / Not sent because: ${clean(tick.telegram)}`);
  const failed = Array.isArray(tick.failedSteps) ? tick.failedSteps.map(clean) : [];
  if (failed.length > 0) lines.push(`  失敗した処理 / Failed steps: ${failed.join(", ")}`);
  return lines;
}

/**
 * The show's own switch, then the desk's. Only a desk with every show off
 * makes no external calls; a show that is off may share the desk with one
 * that polls. `deskEnabled` is missing from an older server: no claim then.
 */
function switchLines(status, show) {
  const id = clean(show);
  const lines = [];
  if (status.enabled) {
    lines.push("この番組: オン / This show: on");
  } else {
    lines.push("この番組: オフ / This show: off");
    const v1 = id === DEFAULT_SHOW ? "（v1 の設定ファイルでは enabled: true）" : "";
    const v1En = id === DEFAULT_SHOW ? " (enabled: true in a v1 file)" : "";
    lines.push(`  オンにするには設定ファイルで shows.${id}.enabled: true${v1} / To turn it on, set shows.${id}.enabled: true in the config file${v1En}`);
  }
  if (status.deskEnabled === true) {
    lines.push("ニュースデスク: オン / News desk: on");
  } else if (status.deskEnabled === false) {
    lines.push("ニュースデスク: オフ（外部への通信はしません） / News desk: off (no external calls)");
  }
  return lines;
}

export function formatStatus(status, show = DEFAULT_SHOW) {
  const lines = [`番組 / Show: ${clean(show)}`];
  lines.push(...switchLines(status, show));
  if (status.configError) lines.push(`設定ファイルのエラー / Config error: ${clean(status.configError)}`);
  lines.push(status.paired
    ? "Telegram: ペア済み / paired"
    : "Telegram: 未ペア（pnpm news pair） / not paired (pnpm news pair)");
  const failing = Array.isArray(status.sourcesFailing) ? status.sourcesFailing : [];
  lines.push(`ソース: ${status.sourcesTotal}件（取得できない: ${failing.length}件） / Sources: ${status.sourcesTotal} (failing: ${failing.length})`);
  for (const source of failing) {
    lines.push(`  - ${clean(source.name)}（${jstTime(source.since)} から / since ${jstTime(source.since)}）`);
  }
  const relisted = Array.isArray(status.relistedPages) ? status.relistedPages : [];
  if (relisted.length > 0) {
    const pages = relisted.map(page => `${clean(page.name)}（${jstTime(page.at)}）`).join(", ");
    lines.push(`再取得したページ / Relisted pages: ${pages}`);
  }
  lines.push(`今日の記事: ${status.itemsToday}件 / Items today: ${status.itemsToday}`);
  if (status.lastRun) {
    lines.push(`前回の実行: ${clean(status.lastRun.jstDate)} ${clean(status.lastRun.state)} / Last run: ${clean(status.lastRun.jstDate)} ${clean(status.lastRun.state)}`);
  } else {
    lines.push("前回の実行: なし / Last run: none");
  }
  if (status.weekRun) {
    const date = clean(status.weekRun.runDate);
    const outcome = clean(status.weekRun.outcome);
    lines.push(`今週の締め（${date}）: ${outcome} / This week's cutoff (${date}): ${outcome}`);
  }
  if (status.nextCutoff) {
    lines.push(`次の締め: ${clean(status.nextCutoff.jst)}（${clean(status.nextCutoff.creatorLocal)}） / Next cutoff: ${clean(status.nextCutoff.jst)} (${clean(status.nextCutoff.creatorLocal)})`);
  }
  for (const message of Array.isArray(status.telegramFailing) ? status.telegramFailing : []) {
    lines.push(`Telegram 送信失敗: ${clean(message.jstDate)} ${clean(message.kind)} — ${clean(message.lastError)} / Telegram send failed: ${clean(message.jstDate)} ${clean(message.kind)} — ${clean(message.lastError)}`);
  }
  if (status.telegramPoll) lines.push(pollLine(status.telegramPoll));
  lines.push(...tickLines(status.lastTick, Boolean(status.weekRun)));
  return lines;
}

const PREVIEW_HEADER = "プレビュー（今この時点で締めた場合。送信はしません） / Preview (if the cutoff were now; nothing is sent)";

function problemLines(doc) {
  const problems = Array.isArray(doc.problems) ? doc.problems : [];
  if (problems.length === 0) return [];
  return [`取得できないソース / Failing sources: ${problems.map(problem => clean(problem.name)).join(", ")}`];
}

/** Watched pages stored as a new baseline in the week: no item came from that read. */
function relistedLines(doc) {
  const pages = Array.isArray(doc.relisted) ? doc.relisted : [];
  if (pages.length === 0) return [];
  return [`再取得したページ / Relisted pages: ${pages.map(page => clean(page.name)).join(", ")}`];
}

/** A weekly show's preview: its stories with their category, then the 【未確認】 list. */
function formatWeekPreview(doc) {
  const topN = Number.isInteger(doc.topN) ? doc.topN : 7;
  const stories = (Array.isArray(doc.stories) ? doc.stories : []).slice(0, topN);
  const lines = [PREVIEW_HEADER];
  if (stories.length === 0) lines.push("候補なし / No stories yet");
  for (const story of stories) {
    lines.push(`${story.position}. [${clean(story.tier)}] 【${clean(story.categoryLabel)}】${clean(story.headline)}`);
    const primary = story.primary ? clean(story.primary.publisher) : "なし / none";
    const outlets = Number.isFinite(story.publishers) ? story.publishers : 0;
    lines.push(`   公式 / Official: ${primary} · 報道 / Outlets: ${outlets}`);
  }
  const watch = Array.isArray(doc.watch) ? doc.watch : [];
  if (watch.length > 0) {
    lines.push("未確認（公式発表待ち） / Unconfirmed (waiting for an official source)");
    for (const story of watch) lines.push(`   【未確認】${clean(story.headline)}`);
  }
  lines.push(...problemLines(doc));
  lines.push(...relistedLines(doc));
  return lines;
}

export function formatPreview(doc) {
  if (doc.schema === "news-week/v1") return formatWeekPreview(doc);
  const topN = Number.isInteger(doc.topN) ? doc.topN : 3;
  const stories = (Array.isArray(doc.stories) ? doc.stories : []).slice(0, topN);
  const lines = [PREVIEW_HEADER];
  if (stories.length === 0) lines.push("候補なし / No stories yet");
  for (const story of stories) {
    const mark = story.unconfirmed ? "【未確認】" : "";
    lines.push(`${story.position}. [${clean(story.tier)}] ${mark}${clean(story.headline)}`);
    const primary = story.primary
      ? clean(story.primary.publisher)
      : story.unconfirmed ? "なし（リーク・未確認） / none (leak, unconfirmed)" : "なし（報道のみ） / none (press only)";
    lines.push(`   一次情報 / Primary: ${primary} · 米メディア / US outlets: ${story.usPublishers ?? 0}`);
  }
  lines.push(...problemLines(doc));
  return lines;
}

/**
 * The show named by `--show <id>`: `{ ok: true, show: null }` without the
 * flag, `{ ok: false }` when its value is missing or not a show id.
 */
export function showOption(args) {
  if (args.some(arg => arg.startsWith("--show="))) return { ok: false };
  const at = args.indexOf("--show");
  if (at === -1) return { ok: true, show: null };
  const value = args[at + 1];
  if (typeof value !== "string" || !SHOW_ID.test(value)) return { ok: false };
  return { ok: true, show: value };
}

function formatPairing(pairing) {
  const code = clean(pairing.code);
  const lines = [
    clean(pairing.instructions),
    `Send /start ${code} to the bot in Telegram.`,
    `有効期限 / Expires: ${jstTime(pairing.expiresAt)}`,
  ];
  if (pairing.enabled === false) {
    lines.push("注意: ニュースデスクがオフのため、オンにするまでボットは読まれません / Note: the desk is off, so the bot is not read until it is on");
  }
  return lines;
}

async function request(fetchImpl, base, path, init) {
  let response;
  try {
    response = await fetchImpl(new URL(path, base), init);
  } catch {
    throw new Error(`サーバーに接続できません。cargo run -p contentgen-server で起動してください / Cannot reach the server at ${base.origin}. Start it with cargo run -p contentgen-server`);
  }
  let body = null;
  try {
    body = await response.json();
  } catch {
    body = null;
  }
  return { status: response.status, ok: response.ok, body };
}

/** Runs one command. Returns the process exit code. */
export async function run(argv, { env = process.env, fetch: fetchImpl = globalThis.fetch, out = console.log, err = console.error } = {}) {
  const [command, ...rest] = argv;
  const option = showOption(rest);
  // Pairing is the desk's: one bot and one chat serve every show.
  if (!["pair", "status", "preview"].includes(command) || !option.ok || (command === "pair" && option.show)) {
    err(USAGE);
    return 2;
  }
  let base;
  try {
    base = apiBase(env);
  } catch (error) {
    err(error.message);
    return 1;
  }
  try {
    if (command === "pair") {
      const replace = rest.includes("--replace");
      const reply = await request(fetchImpl, base, `/api/news/telegram/pairing${replace ? "?replace=true" : ""}`, {
        method: "POST",
        headers: { "x-contentgen-news": "local-only" },
      });
      if (reply.status === 409) {
        err("すでにペア済みです。別のチャットにするには pnpm news pair --replace / Already paired. To pair another chat: pnpm news pair --replace");
        return 1;
      }
      if (!reply.ok || !reply.body) throw new Error(`ペアリングに失敗しました / Pairing failed (HTTP ${reply.status})`);
      formatPairing(reply.body).forEach(line => out(line));
      return 0;
    }
    const query = option.show ? `?show=${encodeURIComponent(option.show)}` : "";
    const path = `${command === "status" ? "/api/news/status" : "/api/news/preview"}${query}`;
    const reply = await request(fetchImpl, base, path, { method: "GET" });
    if (reply.status === 404 && reply.body?.error === "unknown-show") {
      err(`その番組はありません / No such show: ${clean(option.show)}`);
      return 1;
    }
    if (!reply.ok || !reply.body) throw new Error(`取得に失敗しました / Request failed (HTTP ${reply.status})`);
    const show = option.show ?? DEFAULT_SHOW;
    (command === "status" ? formatStatus(reply.body, show) : formatPreview(reply.body)).forEach(line => out(line));
    return 0;
  } catch (error) {
    err(error.message);
    return 1;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = await run(process.argv.slice(2));
}
