#!/usr/bin/env node
// pnpm news pair|status|preview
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
const USAGE = "使い方 / Usage: pnpm news pair|status|preview  (pair --replace で別のチャットに変更 / to pair another chat)";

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

export function formatStatus(status) {
  const lines = [];
  if (status.enabled) {
    lines.push("ニュースデスク: オン / News desk: on");
  } else {
    lines.push("ニュースデスク: オフ（外部への通信はしません） / News desk: off (no external calls)");
    lines.push("  オンにするには設定ファイルで enabled: true / To turn it on, set enabled: true in the config file");
  }
  if (status.configError) lines.push(`設定ファイルのエラー / Config error: ${clean(status.configError)}`);
  lines.push(status.paired
    ? "Telegram: ペア済み / paired"
    : "Telegram: 未ペア（pnpm news pair） / not paired (pnpm news pair)");
  const failing = Array.isArray(status.sourcesFailing) ? status.sourcesFailing : [];
  lines.push(`ソース: ${status.sourcesTotal}件（取得できない: ${failing.length}件） / Sources: ${status.sourcesTotal} (failing: ${failing.length})`);
  for (const source of failing) {
    lines.push(`  - ${clean(source.name)}（${jstTime(source.since)} から / since ${jstTime(source.since)}）`);
  }
  lines.push(`今日の記事: ${status.itemsToday}件 / Items today: ${status.itemsToday}`);
  if (status.lastRun) {
    lines.push(`前回の実行: ${clean(status.lastRun.jstDate)} ${clean(status.lastRun.state)} / Last run: ${clean(status.lastRun.jstDate)} ${clean(status.lastRun.state)}`);
  } else {
    lines.push("前回の実行: なし / Last run: none");
  }
  if (status.nextCutoff) {
    lines.push(`次の締め: ${clean(status.nextCutoff.jst)}（${clean(status.nextCutoff.creatorLocal)}） / Next cutoff: ${clean(status.nextCutoff.jst)} (${clean(status.nextCutoff.creatorLocal)})`);
  }
  for (const message of Array.isArray(status.telegramFailing) ? status.telegramFailing : []) {
    lines.push(`Telegram 送信失敗: ${clean(message.jstDate)} ${clean(message.kind)} — ${clean(message.lastError)} / Telegram send failed: ${clean(message.jstDate)} ${clean(message.kind)} — ${clean(message.lastError)}`);
  }
  return lines;
}

export function formatPreview(doc) {
  const topN = Number.isInteger(doc.topN) ? doc.topN : 3;
  const stories = (Array.isArray(doc.stories) ? doc.stories : []).slice(0, topN);
  const lines = ["プレビュー（今この時点で締めた場合。送信はしません） / Preview (if the cutoff were now; nothing is sent)"];
  if (stories.length === 0) lines.push("候補なし / No stories yet");
  for (const story of stories) {
    const mark = story.unconfirmed ? "【未確認】" : "";
    lines.push(`${story.position}. [${clean(story.tier)}] ${mark}${clean(story.headline)}`);
    const primary = story.primary
      ? clean(story.primary.publisher)
      : story.unconfirmed ? "なし（リーク・未確認） / none (leak, unconfirmed)" : "なし（報道のみ） / none (press only)";
    lines.push(`   一次情報 / Primary: ${primary} · 米メディア / US outlets: ${story.usPublishers ?? 0}`);
  }
  const problems = Array.isArray(doc.problems) ? doc.problems : [];
  if (problems.length > 0) {
    lines.push(`取得できないソース / Failing sources: ${problems.map(problem => clean(problem.name)).join(", ")}`);
  }
  return lines;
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
  if (!["pair", "status", "preview"].includes(command)) {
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
    const path = command === "status" ? "/api/news/status" : "/api/news/preview";
    const reply = await request(fetchImpl, base, path, { method: "GET" });
    if (!reply.ok || !reply.body) throw new Error(`取得に失敗しました / Request failed (HTTP ${reply.status})`);
    (command === "status" ? formatStatus(reply.body) : formatPreview(reply.body)).forEach(line => out(line));
    return 0;
  } catch (error) {
    err(error.message);
    return 1;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = await run(process.argv.slice(2));
}
