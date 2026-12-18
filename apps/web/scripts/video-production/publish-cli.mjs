#!/usr/bin/env node
/** Send finished videos to YouTube and TikTok as drafts, from a publish plan.
 *
 *   pnpm video:publish -- check <plan.json> [--json]          # offline: what the CLI will send
 *   pnpm video:publish -- approve <plan.json>                 # record the approval of this plan and these videos
 *   pnpm video:publish -- upload <plan.json> --allow-network [--only <id>]... [--platform youtube|tiktok] [--retry-uncertain] [--update-metadata]
 *   pnpm video:publish -- status <plan.json> [--allow-network] [--json]
 *   pnpm video:publish -- connect youtube|tiktok --allow-network [--port <n>]
 *
 * check, approve, upload and status take --ledger <path> (default: one ledger for each user, see publish-ledger.mjs).
 * docs/how-to-upload-drafts.md describes the plan, the target states and the platform rules.
 */
import { execFile } from "node:child_process";
import { userInfo } from "node:os";
import { basename, resolve } from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { productionProviderKey, storeProviderKey } from "./provider-keychain.mjs";
import { DEFAULT_LEDGER, readLedger, withLedger } from "./publish-ledger.mjs";
import { PlatformStop, challengeHex, challengeS256, randomToken, startOAuthListener } from "./publish-net.mjs";
import { PLATFORMS, approvedFiles, checkPlan, metadataHash, probeVideo, readPublishPlan, youtubeTagLength } from "./publish-plan.mjs";
import { applyTiktokStatus, tiktokAccessToken, tiktokAuthorizeUrl, tiktokExchangeCode, tiktokPostStatus, uploadToTiktok, TIKTOK_ENDPOINTS } from "./publish-tiktok.mjs";
import { NEEDS_EDIT_SCOPE, sendYoutubeCaptions, setYoutubeThumbnail, updateYoutubeMetadata, uploadToYoutube, youtubeAccessToken, youtubeAuthorizeUrl, youtubeExchangeCode, YOUTUBE_ENDPOINTS } from "./publish-youtube.mjs";

const COMMANDS = ["check", "approve", "upload", "status", "connect"];
const FLAGS = {
  check: ["--json", "--ledger"],
  approve: ["--ledger"],
  upload: ["--allow-network", "--only", "--platform", "--retry-uncertain", "--update-metadata", "--ledger"],
  status: ["--allow-network", "--json", "--ledger"],
  connect: ["--allow-network", "--port"],
};
/** Refresh an access token older than this before the next upload. Google tokens last one hour. */
const TOKEN_REFRESH_MS = 45 * 60_000;
const fail = (message) => { throw new Error(message); };

export function parsePublishArgs(argv) {
  const args = argv[0] === "--" ? argv.slice(1) : [...argv];
  const command = args.shift();
  if (!COMMANDS.includes(command)) fail(`Give a command: ${COMMANDS.join(", ")}`);
  const options = { command, plan: null, platform: null, json: false, allowNetwork: false, only: [], retryUncertain: false, updateMetadata: false, ledger: null, port: 0 };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!arg.startsWith("--")) {
      if (command === "connect") {
        if (options.platform) fail(`Unexpected value ${arg}`);
        if (!PLATFORMS.includes(arg)) fail("connect needs youtube or tiktok");
        options.platform = arg;
      } else {
        if (options.plan) fail(`Unexpected value ${arg}`);
        options.plan = resolve(arg);
      }
      continue;
    }
    if (!FLAGS[command].includes(arg)) fail(`${arg} is not an option of ${command} (${FLAGS[command].join(", ")})`);
    if (arg === "--json") options.json = true;
    else if (arg === "--allow-network") options.allowNetwork = true;
    else if (arg === "--retry-uncertain") options.retryUncertain = true;
    else if (arg === "--update-metadata") options.updateMetadata = true;
    else {
      const value = args[++i];
      if (value === undefined || value.startsWith("--")) fail(`${arg} needs a value`);
      if (arg === "--only") options.only.push(value);
      else if (arg === "--ledger") options.ledger = resolve(value);
      else if (arg === "--platform") {
        if (!PLATFORMS.includes(value)) fail("--platform must be youtube or tiktok");
        options.platform = value;
      } else if (arg === "--port") {
        options.port = Number(value);
        if (!Number.isInteger(options.port) || options.port < 1024 || options.port > 65535) fail("--port must be a number from 1024 to 65535");
      }
    }
  }
  if (command === "connect" && !options.platform) fail("connect needs youtube or tiktok");
  if (command !== "connect" && !options.plan) fail(`${command} needs the plan file`);
  if (["upload", "connect"].includes(command) && !options.allowNetwork)
    fail(`${command} sends data to ${command === "connect" ? "the platform's sign-in" : "YouTube and TikTok"}: add --allow-network`);
  return options;
}

const megabytes = (bytes) => `${(bytes / 1e6).toFixed(1)} MB`;
const clip = (text, max = 90) => { const line = text.replace(/\s+/gu, " "); return line.length > max ? `${line.slice(0, max - 1)}…` : line; };

function entryLine(entry) {
  if (!entry) return "not sent";
  const error = entry.error ? ` (${entry.error.reason}${entry.error.message ? `: ${entry.error.message}` : ""})` : "";
  if (entry.state !== "done") return `${entry.state}${error}`;
  if (entry.platform === "youtube") return `done: https://studio.youtube.com/video/${entry.remote.videoId}/edit`;
  return `done: in the TikTok inbox (${entry.remote.status})`;
}

function printReport(report, log) {
  log(`plan ${report.plan.path} · sha256 ${report.plan.sha256.slice(0, 12)}`);
  for (const error of report.errors) log(`  error: ${error}`);
  for (const warning of report.warnings) log(`  warning: ${warning}`);
  for (const target of report.targets) {
    const what = target.platform === "youtube"
      ? (target.metadata.status.publishAt ? `private until ${target.metadata.status.publishAt}, then public` : "private draft")
      : "draft in the creator's TikTok inbox";
    log(`${target.itemId} → ${target.platform} · ${what}`);
    const v = target.video;
    if (v) log(`  video ${v.path} · ${v.width}×${v.height} · ${v.fps} fps · ${v.seconds} s · ${megabytes(v.size)}${target.platform === "youtube" ? ` · ${target.short ? "a Short" : "not a Short"}` : ""}`);
    if (target.platform === "youtube") {
      const { snippet, status } = target.metadata;
      log(`  title: ${snippet.title}`);
      log(`  description: ${clip(snippet.description) || "(empty)"}`);
      if (snippet.tags) log(`  tags: ${snippet.tags.length} (${youtubeTagLength(snippet.tags)} of 500 characters)`);
      log(`  category ${snippet.categoryId} · made for kids: ${status.selfDeclaredMadeForKids} · altered or synthetic: ${status.containsSyntheticMedia}`);
      if (target.thumbnail) log(`  thumbnail ${target.thumbnail.path} · ${target.thumbnail.width}×${target.thumbnail.height} · ${megabytes(target.thumbnail.size)}`);
      if (target.captions?.length) {
        const cues = target.captions.map(c => `${c.language}${c.name ? ` "${c.name}"` : ""}${c.file ? ` (${c.file.cues})` : ""}`);
        log(`  captions: ${target.captions.length} track(s), cues in brackets: ${cues.join(", ")}`);
      }
    } else log(`  caption (to paste in the app): ${clip(target.metadata.caption) || "(none)"}`);
    log(`  ledger: ${entryLine(target.ledger)}`);
    for (const line of extrasLines(target)) log(`  ${line}`);
    const drift = metadataDrift(target, target.ledger);
    if (drift.metadata) log(`  note: the plan's metadata changed after the upload. The platform keeps the earlier metadata.${target.platform === "youtube" ? " To change it on YouTube, run upload with --update-metadata." : ""}`);
    if (drift.schedule) log("  note: the plan's publishAt is not the video's schedule. Change the schedule in YouTube Studio.");
    for (const error of target.errors) log(`  error: ${error}`);
    for (const warning of target.warnings) log(`  warning: ${warning}`);
  }
  const warnings = report.warnings.length + report.targets.reduce((sum, t) => sum + t.warnings.length, 0);
  log(`${report.targets.length} target(s) · ${report.errorCount} error(s) · ${warnings} warning(s)`);
}

/** The ledger's state of a YouTube target's thumbnail and caption tracks, against the plan's files. */
function extrasLines(target) {
  if (target.platform !== "youtube" || !target.ledger || target.ledger.state !== "done") return [];
  const extras = target.ledger.extras ?? {};
  const lines = [];
  if (target.thumbnail) {
    const sent = extras.thumbnail;
    lines.push(`thumbnail: ${!sent ? "not sent" : sent.state === "done" && sent.sha256 !== target.thumbnail.sha256 ? "changed after it was sent" : sent.state}${sent?.error ? ` (${sent.error.reason})` : ""}`);
  }
  if (target.captions?.length) {
    const tracks = extras.captions ?? {};
    const done = target.captions.filter(c => tracks[c.key]?.state === "done" && tracks[c.key].sha256 === c.file?.sha256).length;
    const open = target.captions.filter(c => tracks[c.key] && tracks[c.key].state !== "done").map(c => `${c.language} ${tracks[c.key].state}${tracks[c.key].error ? ` (${tracks[c.key].error.reason})` : ""}`);
    lines.push(`captions: ${done} of ${target.captions.length} on YouTube${open.length ? ` · ${open.join(", ")}` : ""}`);
  }
  if (extras.metadata?.state === "failed") lines.push(`metadata change: failed (${extras.metadata.error.reason})`);
  return lines;
}

function findApproval(ledger, report) {
  const videos = Object.fromEntries(report.targets.map(t => [t.itemId, t.video.sha256]));
  // An approval holds the thumbnail and caption files too. An approval from before they existed holds none.
  const files = approvedFiles(report);
  return ledger.approvals.findLast(a => a.planSha256 === report.plan.sha256
    && Object.keys(videos).length === Object.keys(a.videos).length && Object.entries(videos).every(([id, sha]) => a.videos[id] === sha)
    && Object.keys(files).length === Object.keys(a.files ?? {}).length && Object.entries(files).every(([path, sha]) => a.files[path] === sha));
}

/** What differs between a target that went out and the plan: its metadata, and on YouTube its schedule,
 *  which --update-metadata does not change. */
function metadataDrift(target, entry) {
  if (entry?.state !== "done") return { metadata: false, schedule: false };
  if (target.platform !== "youtube") return { metadata: entry.metadataSha256 !== target.metadataSha256, schedule: false };
  const kept = entry.publishAt ?? null;
  return { metadata: entry.metadataSha256 !== metadataHash(target.metadata, kept), schedule: (target.metadata.status.publishAt ?? null) !== kept };
}

/** After the video is on YouTube: the metadata change (with --update-metadata), the thumbnail and the caption tracks.
 *  Returns true when every one of them is on YouTube. Throws PlatformStop when YouTube must stop for this run. */
async function youtubeExtras({ target, entry, args, ctx, accessToken, canEdit, save }) {
  const { log } = ctx;
  const common = { entry, target, accessToken, save, fetch: ctx.fetch, sleep: ctx.sleep, now: ctx.now, endpoints: ctx.endpoints.youtube };
  let complete = true;
  if (target.thumbnail) {
    const result = await setYoutubeThumbnail(common);
    if (result !== "skipped") log(`  thumbnail: ${result === "done" ? "set" : `failed (${entry.extras.thumbnail.error.reason}${entry.extras.thumbnail.error.message ? `: ${entry.extras.thumbnail.error.message}` : ""})`}`);
    complete &&= result !== "failed";
  }
  const changeMetadata = args.updateMetadata && metadataDrift(target, entry).metadata;
  const needsEdit = target.captions.length || changeMetadata;
  if (needsEdit && canEdit === false) { log(`  ${NEEDS_EDIT_SCOPE}`); return false; }
  if (target.captions.length) {
    const outcome = await sendYoutubeCaptions({ ...common, log });
    log(`  captions: ${outcome.done} of ${target.captions.length} on YouTube`);
    complete &&= outcome.notDone === 0;
  }
  if (changeMetadata) {
    const result = await updateYoutubeMetadata(common);
    if (result === "done") {
      log("  metadata: changed on YouTube (title, description, tags, category, languages, made for kids, altered or synthetic)");
      if (metadataDrift(target, entry).schedule) log("  note: the schedule stays as it is on YouTube. Change it in YouTube Studio.");
    } else log(`  metadata: failed (${entry.extras.metadata.error.reason}${entry.extras.metadata.error.message ? `: ${entry.extras.metadata.error.message}` : ""})`);
    complete &&= result === "done";
  }
  return complete;
}

async function loadChecked(planPath, ledger, { probe, now }) {
  const plan = await readPublishPlan(planPath);
  return checkPlan(plan, { probe, now: now(), ledger });
}

/** Access tokens for this run. TikTok's new refresh token is saved before its access token is used. */
function tokenSource({ env, fetch, sleep, now, readSecret, storeSecret, endpoints, log }) {
  const tokens = new Map();
  const canEdit = new Map();
  const secret = (name) => readSecret(name, { env });
  const source = async (platform) => {
    const held = tokens.get(platform);
    if (held && now() - held.at < TOKEN_REFRESH_MS) return held.accessToken;
    let accessToken;
    if (platform === "youtube") {
      const [clientId, clientSecret, refreshToken] = await Promise.all([secret("youtube-client-id"), secret("youtube-client-secret"), secret("youtube-refresh-token")]);
      if (!clientId || !refreshToken) throw new PlatformStop('YouTube is not connected. Put the OAuth client in the Keychain, then run "connect youtube --allow-network".');
      const token = await youtubeAccessToken({ clientId, clientSecret, refreshToken, fetch, sleep, endpoints: endpoints.youtube });
      if (token.refreshToken && token.refreshToken !== refreshToken)
        await storeSecret("youtube-refresh-token", token.refreshToken).catch(error => log(`warning: Google gave a new refresh token, and the Keychain did not save it: ${error.message}`));
      accessToken = token.accessToken;
      canEdit.set(platform, token.canEdit);
    } else {
      // A refresh ends the old refresh token, and only the Keychain can save the new one. Thus the refresh token comes only from
      // the Keychain, with no environment fallback: a Keychain that the CLI cannot read cannot save the new token either.
      const [clientKey, clientSecret, refreshToken] = await Promise.all([secret("tiktok-client-key"), secret("tiktok-client-secret"), readSecret("tiktok-refresh-token", { env: {} })]);
      if (!clientKey || !clientSecret) throw new PlatformStop('TikTok is not connected. Put the client key and secret in the Keychain, then run "connect tiktok --allow-network".');
      if (!refreshToken) throw new PlatformStop('TikTok is not connected, or the macOS Keychain is locked: the Keychain gives no TikTok refresh token. Unlock it, or run "connect tiktok --allow-network".');
      const token = await tiktokAccessToken({ clientKey, clientSecret, refreshToken, fetch, sleep, endpoints: endpoints.tiktok });
      try { await storeSecret("tiktok-refresh-token", token.refreshToken); } catch (error) {
        throw new PlatformStop(`TikTok gave a new refresh token and ended the old one, and the Keychain did not save it (${error.message}). Run "connect tiktok --allow-network" again.`);
      }
      accessToken = token.accessToken;
    }
    tokens.set(platform, { accessToken, at: now() });
    return accessToken;
  };
  /** true or false when Google named the scopes of the YouTube token, else null. */
  source.canEdit = (platform) => canEdit.get(platform) ?? null;
  return source;
}

async function upload(args, ctx) {
  const { log, ledgerPath, now } = ctx;
  return withLedger(ledgerPath, async (ledger, save) => {
    const report = await loadChecked(args.plan, ledger, ctx);
    if (report.errorCount) { printReport(report, log); fail(`The plan has ${report.errorCount} error(s). Fix them, then approve again.`); }
    if (!findApproval(ledger, report)) fail("This plan, or a video in it, changed after the last approval, or it has no approval. Run check, then approve.");
    for (const id of args.only) if (!report.targets.some(t => t.itemId === id)) fail(`--only ${id}: the plan has no item with this id`);
    const selected = report.targets.filter(t => (!args.only.length || args.only.includes(t.itemId)) && (!args.platform || t.platform === args.platform));
    if (!selected.length) fail("No target of the plan matches --only and --platform. The CLI sent nothing.");
    const token = tokenSource(ctx);
    const stopped = new Map();
    const outcome = { done: 0, notDone: 0 };
    // A stop from a thumbnail, caption or metadata call (their quota, a missing permission) stops only these calls:
    // video uploads have their own quota and continue.
    let extrasStopped = null;
    const runExtras = async (target, entry, accessToken, save) => {
      if (extrasStopped) { log(`  thumbnail, captions and metadata wait for a later run: ${extrasStopped}`); return false; }
      try { return await youtubeExtras({ target, entry, args, ctx, accessToken, canEdit: token.canEdit("youtube"), save }); }
      catch (error) {
        if (!(error instanceof PlatformStop)) throw error;
        extrasStopped = error.message;
        log(`  YouTube stopped the thumbnail, captions and metadata changes for this run. ${error.message}`);
        return false;
      }
    };
    for (const target of selected) {
      const name = `${target.itemId} → ${target.platform}`;
      if (stopped.has(target.platform)) { outcome.notDone++; continue; }
      const entry = ledger.targets[target.key] ??= { platform: target.platform, videoSha256: target.video.sha256, state: "pending" };
      const extras = target.platform === "youtube" && (target.thumbnail || target.captions.length || args.updateMetadata);
      if (entry.state === "done") {
        log(`${name}: already ${entryLine(entry)}`);
        if (!extras) { outcome.done++; continue; }
        const saveEntry = () => { entry.updatedAt = new Date(now()).toISOString(); return save(); };
        try {
          const accessToken = await token("youtube");
          if (await runExtras(target, entry, accessToken, saveEntry)) outcome.done++;
          else outcome.notDone++;
        } catch (error) {
          if (!(error instanceof PlatformStop)) throw error;
          stopped.set(target.platform, error.message);
          log(`${name}: ${target.platform} stopped. ${error.message}`);
          outcome.notDone++;
        }
        continue;
      }
      if (entry.state === "uncertain") {
        if (!args.retryUncertain) {
          log(`${name}: uncertain. Check ${target.platform === "youtube" ? "YouTube Studio" : "the TikTok inbox"} for this video. If it is not there, run upload again with --retry-uncertain.`);
          outcome.notDone++;
          continue;
        }
        for (const key of ["session", "remote", "uploadUrl", "error"]) delete entry[key];
        entry.state = "pending";
        entry.finalChunkSent = false;
      }
      Object.assign(entry, { itemId: target.itemId, plan: report.plan.path, planSha256: report.plan.sha256, video: target.video.path });
      // TikTok takes no metadata. uploadToYoutube records the metadata that its upload session sends.
      if (target.platform === "tiktok") Object.assign(entry, { metadataSha256: target.metadataSha256, caption: target.metadata.caption });
      const saveEntry = () => { entry.updatedAt = new Date(now()).toISOString(); return save(); };
      try {
        const accessToken = await token(target.platform);
        log(`${name}: sending ${basename(target.video.path)} (${megabytes(target.video.size)})`);
        const common = { entry, target, accessToken, save: saveEntry, fetch: ctx.fetch, sleep: ctx.sleep, endpoints: ctx.endpoints[target.platform] };
        if (target.platform === "youtube") await uploadToYoutube({ ...common, now });
        else await uploadToTiktok({ ...common, ...ctx.tiktokPoll });
        log(`  ${entryLine(entry)}`);
        // A new video has the plan's metadata, so only its thumbnail and captions are left.
        if (entry.state === "done" && extras && !(await runExtras(target, entry, await token("youtube"), saveEntry))) {
          if (entry.publishAt) log(`  scheduled: public at ${entry.publishAt}`);
          outcome.notDone++;
          continue;
        }
      } catch (error) {
        if (!(error instanceof PlatformStop)) throw error;
        stopped.set(target.platform, error.message);
        log(`${name}: ${target.platform} stopped. ${error.message}`);
        outcome.notDone++;
        continue;
      }
      if (entry.state === "done" && target.platform === "youtube" && entry.publishAt) log(`  scheduled: public at ${entry.publishAt}`);
      if (entry.state === "done" && target.platform === "tiktok") log(`  Open TikTok and tap the inbox notification. Paste this caption: ${entry.caption || "(none)"}`);
      if (entry.state === "processing") log("  TikTok still processes the video. Run status --allow-network later.");
      if (entry.state === "done") outcome.done++; else outcome.notDone++;
    }
    const stops = [...stopped.keys(), ...(extrasStopped ? ["youtube extras"] : [])];
    log(`${outcome.done} done · ${outcome.notDone} not done${stops.length ? ` · stopped: ${stops.join(", ")}` : ""}`);
    if (outcome.notDone) fail(`${outcome.notDone} target(s) are not done. Read the lines above.`);
    return outcome;
  });
}

async function status(args, ctx) {
  const { log, ledgerPath } = ctx;
  return withLedger(ledgerPath, async (ledger, save) => {
    const report = await loadChecked(args.plan, ledger, ctx);
    let stopped = null;
    if (args.allowNetwork) {
      const token = tokenSource(ctx);
      for (const target of report.targets) {
        const entry = target.ledger;
        if (target.platform !== "tiktok" || !entry?.remote?.publishId || !["sending", "processing"].includes(entry.state)) continue;
        try {
          const answer = await tiktokPostStatus({ publishId: entry.remote.publishId, accessToken: await token("tiktok"), fetch: ctx.fetch, sleep: ctx.sleep, endpoints: ctx.endpoints.tiktok });
          if (answer.data && applyTiktokStatus(entry, answer.data)) { entry.updatedAt = new Date(ctx.now()).toISOString(); await save(); }
          else if (answer.error) {
            log(`${target.itemId} → tiktok: TikTok did not give the status (${answer.error.code}).`);
            stopped ??= `TikTok did not give the status of ${target.itemId} (${answer.error.code}).`;
          }
        } catch (error) {
          if (!(error instanceof PlatformStop)) throw error;
          log(`tiktok: ${error.message}`);
          stopped = error.message;
          break;
        }
      }
    }
    const rows = report.targets.map(t => ({ itemId: t.itemId, platform: t.platform, state: t.ledger?.state ?? "not sent", remote: t.ledger?.remote ?? null,
      error: t.ledger?.error ?? null, caption: t.platform === "tiktok" ? t.metadata.caption : undefined, metadataChanged: metadataDrift(t, t.ledger).metadata, scheduleChanged: metadataDrift(t, t.ledger).schedule,
      extras: t.platform === "youtube" ? t.ledger?.extras ?? null : undefined }));
    if (args.json) log(JSON.stringify(rows, null, 2));
    else for (const t of report.targets) {
      log(`${t.itemId} → ${t.platform}: ${entryLine(t.ledger)}`);
      for (const line of extrasLines(t)) log(`  ${line}`);
      if (t.platform === "tiktok" && t.ledger?.state === "done") log(`  caption to paste: ${t.metadata.caption || "(none)"}`);
    }
    if (stopped) fail(`The TikTok status check did not finish: ${stopped}`);
    return rows;
  });
}

async function connect(args, ctx) {
  const { log, env, readSecret, storeSecret } = ctx;
  if (!ctx.canStoreSecrets) fail("connect saves the refresh token in the macOS Keychain, and this system has none.");
  const secret = (name) => readSecret(name, { env });
  const youtube = args.platform === "youtube";
  const [clientId, clientSecret] = await Promise.all(youtube ? [secret("youtube-client-id"), secret("youtube-client-secret")] : [secret("tiktok-client-key"), secret("tiktok-client-secret")]);
  if (!clientId || (!youtube && !clientSecret)) fail(`Put the ${youtube ? "Google OAuth client ID" : "TikTok client key and secret"} in the Keychain first (docs/how-to-upload-drafts.md).`);
  const listener = await (ctx.listen ?? startOAuthListener)({ port: args.port });
  try {
    const verifier = randomToken(48);
    const state = randomToken(24);
    const endpoints = ctx.endpoints[args.platform];
    const url = youtube
      ? youtubeAuthorizeUrl({ clientId, redirectUri: listener.redirectUri, state, challenge: challengeS256(verifier), endpoints })
      : tiktokAuthorizeUrl({ clientKey: clientId, redirectUri: listener.redirectUri, state, challenge: challengeHex(verifier), endpoints });
    // Wait for this state before the browser opens, so a fast answer is not refused.
    const answer = listener.waitForCode(state);
    log(`Sign in on this page. It opens in your browser now:\n${url}`);
    await ctx.openBrowser(url).catch(() => log("The browser did not open. Open the page above by hand."));
    const code = await answer;
    const common = { code, verifier, redirectUri: listener.redirectUri, fetch: ctx.fetch, sleep: ctx.sleep, endpoints };
    const result = youtube
      ? await youtubeExchangeCode({ clientId, clientSecret, ...common })
      : await tiktokExchangeCode({ clientKey: clientId, clientSecret, ...common });
    await storeSecret(`${args.platform}-refresh-token`, result.refreshToken);
    log(`Connected ${youtube ? "YouTube" : `TikTok (open_id ${result.openId})`}. The refresh token is in the Keychain.`);
    if (youtube && !result.canEdit) log(`warning: uploads work, but captions and metadata changes do not. ${NEEDS_EDIT_SCOPE}`);
    return { platform: args.platform };
  } finally { await listener.close(); }
}

const openWithSystem = (url) => process.platform === "darwin" ? promisify(execFile)("/usr/bin/open", [url]) : Promise.reject(Error("no browser opener"));

export async function main(argv = process.argv.slice(2), env = process.env, deps = {}) {
  const args = parsePublishArgs(argv);
  const ctx = {
    env, log: deps.log ?? ((line) => process.stdout.write(`${line}\n`)), ledgerPath: args.ledger ?? deps.ledgerPath ?? DEFAULT_LEDGER,
    probe: deps.probe ?? probeVideo, now: deps.now ?? Date.now, fetch: deps.fetch ?? globalThis.fetch, sleep: deps.sleep ?? pause,
    readSecret: deps.readSecret ?? productionProviderKey, storeSecret: deps.storeSecret ?? storeProviderKey, openBrowser: deps.openBrowser ?? openWithSystem,
    canStoreSecrets: deps.canStoreSecrets ?? process.platform === "darwin",
    listen: deps.listen, actor: deps.actor ?? userInfo().username, tiktokPoll: deps.tiktokPoll ?? {},
    endpoints: { youtube: deps.endpoints?.youtube ?? YOUTUBE_ENDPOINTS, tiktok: deps.endpoints?.tiktok ?? TIKTOK_ENDPOINTS },
  };
  if (args.command === "check") {
    const report = await loadChecked(args.plan, await readLedger(ctx.ledgerPath), ctx);
    // Upload session URLs let anyone send bytes to an open upload, so the JSON leaves them out.
    if (args.json) ctx.log(JSON.stringify(report, (key, value) => (key === "session" || key === "uploadUrl" ? undefined : value), 2));
    else printReport(report, ctx.log);
    if (report.errorCount) fail(`The plan has ${report.errorCount} error(s).`);
    return report;
  }
  if (args.command === "approve") return withLedger(ctx.ledgerPath, async (ledger, save) => {
    const report = await loadChecked(args.plan, ledger, ctx);
    printReport(report, ctx.log);
    if (report.errorCount) fail(`The plan has ${report.errorCount} error(s). Fix them before the approval.`);
    const existing = findApproval(ledger, report);
    if (existing) { ctx.log(`Already approved by ${existing.actor} at ${existing.approvedAt}.`); return existing; }
    const approval = {
      plan: report.plan.path, planSha256: report.plan.sha256, videos: Object.fromEntries(report.targets.map(t => [t.itemId, t.video.sha256])), files: approvedFiles(report),
      targets: report.targets.map(t => `${t.itemId}:${t.platform}`), actor: ctx.actor, approvedAt: new Date(ctx.now()).toISOString(),
    };
    ledger.approvals.push(approval);
    await save();
    ctx.log(`Approved ${approval.targets.length} target(s) as ${approval.actor}. Next: upload ${args.plan} --allow-network`);
    return approval;
  });
  if (args.command === "upload") return upload(args, ctx);
  if (args.command === "status") return status(args, ctx);
  return connect(args, ctx);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch((error) => { process.stderr.write(`video:publish: ${error.message}\n`); process.exitCode = 1; });
}
