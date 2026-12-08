/** Read and check a publish plan: the videos and their YouTube and TikTok draft metadata.
 *  No network. docs/how-to-upload-drafts.md gives the rules and their sources. */
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { readFile, realpath, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, extname, isAbsolute, join, resolve } from "node:path";
import { promisify } from "node:util";

const exec = promisify(execFile);
const PLAN_KIND = "contentgen-publish-plan";
export const PLATFORMS = Object.freeze(["youtube", "tiktok"]);
/** YouTube publishes a past publishAt at once, so a schedule must leave this much time. */
export const MIN_PUBLISH_LEAD_MS = 15 * 60 * 1000;
const FIELDS = Object.freeze({
  youtube: ["title", "description", "tags", "categoryId", "defaultLanguage", "defaultAudioLanguage", "madeForKids", "containsSyntheticMedia", "publishAt"],
  tiktok: ["caption"],
});
const ID = /^[\p{L}\p{N}][\p{L}\p{N}._-]{0,79}$/u;
const LANGUAGE = /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/u;
const ZONED_TIME = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2})(?:\.\d{1,3})?)?(?:Z|[+-]\d{2}:\d{2})$/u;

/** A time with Z or an offset, and with a real calendar date: Date.parse moves 2026-02-30 to March 2. */
function zonedTime(text) {
  const parts = typeof text === "string" && ZONED_TIME.exec(text);
  if (!parts || !Number.isFinite(Date.parse(text))) return false;
  const [year, month, day, hour, minute, second = 0] = parts.slice(1, 7).map(part => (part === undefined ? undefined : Number(part)));
  const date = new Date(Date.UTC(year, month - 1, day, hour, minute, second));
  return date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day
    && date.getUTCHours() === hour && date.getUTCMinutes() === minute && date.getUTCSeconds() === second;
}
const CONTAINERS = Object.freeze({ ".mp4": ["video/mp4", "mp4"], ".m4v": ["video/mp4", "mp4"], ".mov": ["video/quicktime", "mov"], ".webm": ["video/webm", "webm"] });
const TIKTOK_CODECS = new Set(["h264", "hevc", "vp8", "vp9"]);
const MB = 1000 * 1000;

const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
const chars = (text) => [...text].length;
export const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

function unknownKeys(object, allowed, at, errors) {
  for (const key of Object.keys(object)) if (!allowed.includes(key)) errors.push(`${at}.${key} is not a setting (${allowed.join(", ")})`);
}

function resolvePath(path, base) {
  if (path === "~" || path.startsWith("~/")) return join(homedir(), path.slice(1));
  return isAbsolute(path) ? path : resolve(base, path);
}

/** The total that YouTube counts for tags: a comma between tags and quotes around a tag with a space. */
export function youtubeTagLength(tags) {
  return tags.reduce((sum, tag) => sum + chars(tag) + (/\s/u.test(tag) ? 2 : 0), 0) + Math.max(0, tags.length - 1);
}

function youtubeFields(fields, at, errors, warnings) {
  const text = (key, { required = true, max, allowEmpty = false }) => {
    const value = fields[key];
    if (value === undefined && !required) return undefined;
    if (typeof value !== "string" || (!allowEmpty && !value.trim())) { errors.push(`${at}.${key} must be ${allowEmpty ? "a" : "a non-empty"} string`); return undefined; }
    if (chars(value) > max) errors.push(`${at}.${key} has ${chars(value)} characters; YouTube allows ${max}`);
    if (/[<>]/u.test(value)) errors.push(`${at}.${key} cannot contain < or >`);
    return value;
  };
  const flag = (key) => {
    if (typeof fields[key] !== "boolean") errors.push(`${at}.${key} must be true or false; a person must choose it`);
    return fields[key];
  };
  const out = {
    title: text("title", { max: 100 }),
    description: text("description", { max: 5000, allowEmpty: true }),
    categoryId: fields.categoryId,
    madeForKids: flag("madeForKids"),
    containsSyntheticMedia: flag("containsSyntheticMedia"),
  };
  if (typeof fields.categoryId !== "string" || !/^\d{1,4}$/u.test(fields.categoryId)) errors.push(`${at}.categoryId must be a YouTube category number as a string, such as "27"`);
  if (fields.tags !== undefined) {
    if (!Array.isArray(fields.tags) || fields.tags.some(tag => typeof tag !== "string" || !tag.trim())) errors.push(`${at}.tags must be a list of non-empty strings`);
    else {
      out.tags = fields.tags;
      const length = youtubeTagLength(fields.tags);
      if (length > 500) errors.push(`${at}.tags count ${length} characters; YouTube allows 500 (one character between tags and the quotes around a tag with a space count)`);
      if (/[<>]/u.test(fields.tags.join(""))) errors.push(`${at}.tags cannot contain < or >`);
      const seen = new Set();
      for (const tag of fields.tags) {
        const key = tag.toLowerCase();
        if (seen.has(key)) warnings.push(`${at}.tags has "${tag}" twice; YouTube drops the second one`);
        seen.add(key);
        if (chars(tag) > 100) warnings.push(`${at}.tags "${tag.slice(0, 20)}…" is over 100 characters; YouTube drops it`);
        if (/^[\u0000-\u00ff]$/u.test(tag)) warnings.push(`${at}.tags "${tag}" has one ASCII or Latin-1 character; YouTube drops it`);
      }
    }
  }
  for (const key of ["defaultLanguage", "defaultAudioLanguage"]) if (fields[key] !== undefined) {
    if (typeof fields[key] === "string" && LANGUAGE.test(fields[key])) out[key] = fields[key];
    else errors.push(`${at}.${key} must be a language tag such as "en" or "ja"`);
  }
  if (fields.publishAt !== undefined) {
    if (zonedTime(fields.publishAt)) out.publishAt = fields.publishAt;
    else errors.push(`${at}.publishAt must be an ISO 8601 time with Z or an offset, such as 2026-12-10T09:00:00+09:00`);
  }
  return out;
}

function tiktokFields(fields, at, errors) {
  if (fields.caption === undefined) return {};
  if (typeof fields.caption !== "string") { errors.push(`${at}.caption must be a string`); return {}; }
  // TikTok counts UTF-16 code units, which is what String length counts.
  if (fields.caption.length > 2200) errors.push(`${at}.caption has ${fields.caption.length} UTF-16 units; TikTok allows 2200`);
  return { caption: fields.caption };
}

/** Read the plan. A broken file throws. Each wrong field is collected in `errors`, so one check shows them all. */
export async function readPublishPlan(planPath) {
  const given = resolve(planPath);
  // The ledger names the plan by its real path, so a symlink or another letter case finds the same uploads.
  const path = await realpath(given);
  const bytes = await readFile(path);
  let raw;
  try { raw = JSON.parse(bytes.toString("utf8")); } catch { throw Error(`${path} is not valid JSON.`); }
  if (!isObject(raw) || raw.kind !== PLAN_KIND || raw.schemaVersion !== 1) throw Error(`The plan must have "kind": "${PLAN_KIND}" and "schemaVersion": 1.`);
  if (!Array.isArray(raw.items) || !raw.items.length) throw Error("The plan must have at least one item in items.");
  const errors = [], warnings = [];
  unknownKeys(raw, ["kind", "schemaVersion", "defaults", "items"], "plan", errors);
  const defaults = raw.defaults ?? {};
  if (!isObject(defaults)) errors.push("defaults must be an object");
  else {
    unknownKeys(defaults, PLATFORMS, "defaults", errors);
    for (const platform of PLATFORMS) if (defaults[platform] !== undefined) {
      if (isObject(defaults[platform])) unknownKeys(defaults[platform], FIELDS[platform], `defaults.${platform}`, errors);
      else errors.push(`defaults.${platform} must be an object`);
    }
  }
  const seen = new Set();
  const items = [];
  raw.items.forEach((item, index) => {
    const at = `items[${index}]`;
    if (!isObject(item)) { errors.push(`${at} must be an object`); return; }
    unknownKeys(item, ["id", "video", ...PLATFORMS], at, errors);
    let label = at;
    if (typeof item.id !== "string" || !ID.test(item.id)) errors.push(`${at}.id must be 1 to 80 letters, digits, ".", "_" or "-", and start with a letter or a digit`);
    else if (seen.has(item.id)) errors.push(`${at}.id "${item.id}" is used twice`);
    else { seen.add(item.id); label = item.id; }
    const video = typeof item.video === "string" && item.video.trim() ? resolvePath(item.video, dirname(given)) : undefined;
    if (!video) errors.push(`${label}.video must be a file path`);
    const out = { id: label, video };
    for (const platform of PLATFORMS) if (item[platform] !== undefined) {
      if (!isObject(item[platform])) { errors.push(`${label}.${platform} must be an object`); continue; }
      unknownKeys(item[platform], FIELDS[platform], `${label}.${platform}`, errors);
      const known = Object.fromEntries(Object.entries(isObject(defaults[platform]) ? defaults[platform] : {}).filter(([key]) => FIELDS[platform].includes(key)));
      const fields = { ...known, ...item[platform] };
      out[platform] = platform === "youtube" ? youtubeFields(fields, `${label}.youtube`, errors, warnings) : tiktokFields(fields, `${label}.tiktok`, errors);
    }
    if (!PLATFORMS.some(platform => out[platform])) errors.push(`${label} needs youtube, tiktok or both`);
    items.push(out);
  });
  return { path, sha256: sha256(bytes), items, errors, warnings };
}

async function fileSha256(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

/** Size, SHA-256 and the picture facts of one video, from ffprobe. */
export async function probeVideo(path, { ffprobe = "ffprobe", run = exec } = {}) {
  const info = await stat(path);
  if (!info.isFile()) throw Error("it is not a file");
  const container = CONTAINERS[extname(path).toLowerCase()];
  if (!container) throw Error("it is not an .mp4, .m4v, .mov or .webm file");
  const { stdout } = await run(ffprobe, ["-v", "error", "-print_format", "json", "-show_format", "-show_streams", path], { timeout: 30000, maxBuffer: 4 * 1024 * 1024 });
  const probed = JSON.parse(stdout);
  const formats = String(probed.format?.format_name ?? "").split(",");
  if (!formats.includes(container[1])) throw Error(`ffprobe reads it as "${probed.format?.format_name}", not ${container[1]}`);
  const stream = (probed.streams ?? []).find(s => s.codec_type === "video");
  if (!stream) throw Error("it has no video stream");
  const [num, den] = String(stream.avg_frame_rate ?? "0/1").split("/").map(Number);
  return {
    path, size: info.size, sha256: await fileSha256(path), mime: container[0],
    codec: stream.codec_name, width: stream.width, height: stream.height,
    fps: den ? Math.round(num / den * 100) / 100 : 0, seconds: Math.round(Number(probed.format?.duration) * 100) / 100,
  };
}

/** The resource that videos.insert gets. privacyStatus is always private: YouTube makes a video public when it is missing. */
export function youtubeVideoResource(fields) {
  const snippet = { title: fields.title, description: fields.description, categoryId: fields.categoryId };
  if (fields.tags) snippet.tags = fields.tags;
  if (fields.defaultLanguage) snippet.defaultLanguage = fields.defaultLanguage;
  if (fields.defaultAudioLanguage) snippet.defaultAudioLanguage = fields.defaultAudioLanguage;
  const status = { privacyStatus: "private", selfDeclaredMadeForKids: fields.madeForKids, containsSyntheticMedia: fields.containsSyntheticMedia };
  if (fields.publishAt) status.publishAt = new Date(fields.publishAt).toISOString();
  return { snippet, status };
}

function videoRules(platform, video, errors, warnings) {
  if (platform === "youtube") {
    if (video.size > 256 * 1024 ** 3) errors.push("YouTube takes at most 256 GiB");
    return;
  }
  if (video.size > 4000 * MB) errors.push("TikTok takes at most 4 GB");
  if (!TIKTOK_CODECS.has(video.codec)) errors.push(`TikTok takes H.264, H.265, VP8 or VP9, not ${video.codec}`);
  if (video.fps < 23 || video.fps > 60) errors.push(`TikTok takes 23 to 60 frames per second, not ${video.fps}`);
  if ([video.width, video.height].some(side => side < 360 || side > 4096)) errors.push(`TikTok takes 360 to 4096 pixels on each side, not ${video.width}×${video.height}`);
  if (!(video.seconds <= 600)) errors.push(`TikTok takes at most 10 minutes, not ${video.seconds} s`);
  else if (video.seconds > 180) warnings.push("most TikTok accounts can post at most 3 minutes; the creator can trim it in the app");
}

/** A ledger entry from which the platform can have a video. */
const mayHaveVideo = (entry) => ["done", "processing", "uncertain"].includes(entry.state) || (entry.state === "sending" && entry.finalChunkSent === true);

/** Check every target with no network. `ledger` gives the state of a target that went out before. */
export async function checkPlan(plan, { probe = probeVideo, now = Date.now(), ledger } = {}) {
  const videos = new Map();
  const byKey = new Map();
  const targets = [];
  for (const item of plan.items) {
    let video = null, problem = null;
    if (item.video) {
      if (!videos.has(item.video)) videos.set(item.video, probe(item.video).then(v => ({ video: v }), e => ({ problem: `${item.video} cannot be read: ${e.message}` })));
      ({ video = null, problem = null } = await videos.get(item.video));
    }
    for (const platform of PLATFORMS) if (item[platform]) {
      const errors = problem ? [problem] : [], warnings = [];
      const target = { itemId: item.id, platform, video, errors, warnings };
      target.metadata = platform === "youtube" ? youtubeVideoResource(item.youtube) : { caption: item.tiktok.caption ?? "" };
      target.metadataSha256 = sha256(JSON.stringify(target.metadata));
      target.ledger = null;
      if (video) {
        videoRules(platform, video, errors, warnings);
        if (platform === "youtube") target.short = video.seconds <= 180 && video.height >= video.width;
        target.key = `${platform}:${video.sha256}`;
        if (byKey.has(target.key)) errors.push(`the same video goes to ${platform} in ${byKey.get(target.key)}`);
        else byKey.set(target.key, item.id);
        target.ledger = ledger?.targets?.[target.key] ?? null;
      }
      // Uploads of this plan item from another video file: a video rendered again, or a video that moved or is gone.
      const others = Object.entries(ledger?.targets ?? {}).filter(([key, e]) => key !== target.key && e.platform === platform && e.plan === plan.path && e.itemId === item.id);
      const sent = others.findLast(([, e]) => mayHaveVideo(e));
      target.ledger ??= sent?.[1] ?? (video ? null : others.at(-1)?.[1] ?? null);
      if (video && sent) errors.push(`${platform} can already have this item from the video ${sent[1].video} (${sent[1].state}). Another upload makes a second post. To post this file as a new post, give the item a new id. If you deleted the earlier post, delete the ledger entry "${sent[0]}".`);
      // A schedule that went out before can be in the past now. It is not a problem of this run.
      if (platform === "youtube" && item.youtube.publishAt && target.ledger?.state !== "done" && Date.parse(item.youtube.publishAt) - now < MIN_PUBLISH_LEAD_MS)
        errors.push(`publishAt ${item.youtube.publishAt} is less than 15 minutes away; YouTube publishes a past time at once`);
      targets.push(target);
    }
  }
  const errorCount = plan.errors.length + targets.reduce((sum, t) => sum + t.errors.length, 0);
  return { plan: { path: plan.path, sha256: plan.sha256 }, errors: plan.errors, warnings: plan.warnings, targets, errorCount };
}
