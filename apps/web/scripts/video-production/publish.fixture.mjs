/** Local stand-ins for YouTube and TikTok, for the publish tests. They listen on 127.0.0.1 and record each request. */
import { createServer } from "node:http";

export async function fakeServer(handler) {
  const requests = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const record = { method: req.method, path: new URL(req.url, "http://x").pathname, url: req.url, headers: req.headers, body: Buffer.concat(chunks) };
    requests.push(record);
    try { await handler(record, res); } catch (error) { res.writeHead(599); res.end(String(error)); }
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  return { base, requests, close: () => new Promise(resolve => { server.closeAllConnections(); server.close(() => resolve()); }) };
}

export const reply = (res, status, body, headers = {}) => {
  res.writeHead(status, { "content-type": "application/json", ...headers });
  res.end(body === undefined ? "" : JSON.stringify(body));
};
export const form = (record) => Object.fromEntries(new URLSearchParams(record.body.toString()));

/** The two parts of a multipart/related body: the JSON metadata and the file. */
export function multipartParts(record) {
  const boundary = /boundary=([^;]+)/u.exec(record.headers["content-type"] ?? "")?.[1];
  const text = record.body.toString("latin1");
  const parts = text.split(`--${boundary}`).slice(1, -1).map(part => part.replace(/^\r\n/u, "").replace(/\r\n$/u, ""));
  const body = (part) => part.slice(part.indexOf("\r\n\r\n") + 4);
  return { metadata: JSON.parse(Buffer.from(body(parts[0]), "latin1").toString("utf8")), file: Buffer.from(body(parts[1]), "latin1") };
}

export const UPLOAD_SCOPE = "https://www.googleapis.com/auth/youtube.upload";
export const EDIT_SCOPE = "https://www.googleapis.com/auth/youtube.force-ssl";

/** A YouTube that keeps resumable sessions, videos, thumbnails and caption tracks.
 *  `faults` changes one answer: { init, put(record, res, session), thumbnail, captionList, captionInsert, captionUpdate, videoGet, videoPut } → bool.
 *  `scope` is the scope that the token answer names. */
export async function fakeYoutube(faults = {}, { scope = `${UPLOAD_SCOPE} ${EDIT_SCOPE}` } = {}) {
  const sessions = new Map();
  const videos = new Map();      // videoId → { snippet, status }
  const thumbnails = new Map();  // videoId → { type, data }
  const captions = new Map();    // caption ID → { videoId, language, name, trackKind, data }
  let next = 0, nextCaption = 0;
  const yt = await fakeServer((record, res) => {
    if (record.path === "/token") return reply(res, 200, { access_token: "yt-access", expires_in: 3599, token_type: "Bearer", scope });
    const params = new URL(record.url, "http://x").searchParams;
    if (record.path === "/thumbnails") {
      if (faults.thumbnail?.(record, res)) return;
      if (!videos.has(params.get("videoId"))) return reply(res, 404, { error: { code: 404, message: "No video", errors: [{ reason: "videoNotFound" }] } });
      thumbnails.set(params.get("videoId"), { type: record.headers["content-type"], data: record.body });
      return reply(res, 200, { kind: "youtube#thumbnailSetResponse", items: [{ default: { url: "https://i.ytimg.com/x.jpg" } }] });
    }
    if (record.path === "/api/captions" && record.method === "GET") {
      if (faults.captionList?.(record, res)) return;
      const items = [...captions].filter(([, c]) => c.videoId === params.get("videoId"))
        .map(([id, c]) => ({ kind: "youtube#caption", id, snippet: { videoId: c.videoId, language: c.language, name: c.name, trackKind: c.trackKind, status: "serving" } }));
      return reply(res, 200, { kind: "youtube#captionListResponse", items });
    }
    if (record.path === "/caption-upload") {
      const { metadata, file } = multipartParts(record);
      if (record.method === "POST") {
        if (faults.captionInsert?.(record, res, metadata)) return;
        const id = `cap${++nextCaption}`;
        captions.set(id, { videoId: metadata.snippet.videoId, language: metadata.snippet.language, name: metadata.snippet.name, trackKind: "standard", data: file });
        return reply(res, 200, { kind: "youtube#caption", id, snippet: metadata.snippet });
      }
      if (faults.captionUpdate?.(record, res, metadata)) return;
      const track = captions.get(metadata.id);
      if (!track) return reply(res, 404, { error: { code: 404, message: "No track", errors: [{ reason: "captionNotFound" }] } });
      track.data = file;
      return reply(res, 200, { kind: "youtube#caption", id: metadata.id, snippet: { language: track.language, name: track.name } });
    }
    if (record.path === "/api/videos" && record.method === "GET") {
      if (faults.videoGet?.(record, res)) return;
      const video = videos.get(params.get("id"));
      return reply(res, 200, { kind: "youtube#videoListResponse", items: video ? [{ id: params.get("id"), ...structuredClone(video) }] : [] });
    }
    if (record.path === "/api/videos" && record.method === "PUT") {
      const body = JSON.parse(record.body.toString());
      if (faults.videoPut?.(record, res, body)) return;
      if (!videos.has(body.id)) return reply(res, 404, { error: { code: 404, message: "No video", errors: [{ reason: "videoNotFound" }] } });
      // videos.update keeps only what the request names: each left-out property is cleared.
      videos.set(body.id, { snippet: body.snippet, status: body.status });
      return reply(res, 200, { id: body.id, snippet: body.snippet, status: body.status });
    }
    if (record.method === "POST" && record.path === "/upload") {
      if (faults.init?.(record, res)) return;
      const id = `s${++next}`;
      sessions.set(id, { total: Number(record.headers["x-upload-content-length"]), data: Buffer.alloc(0), metadata: JSON.parse(record.body.toString()) });
      return reply(res, 200, undefined, { location: `${yt.base}/session/${id}` });
    }
    const match = /^\/session\/(\w+)$/u.exec(record.path);
    const session = match && sessions.get(match[1]);
    if (!session) return reply(res, 404, { error: { code: 404, message: "Not found" } });
    if (faults.put?.(record, res, session)) return;
    const range = record.headers["content-range"];
    const query = /^bytes \*\/(\d+)$/u.exec(range);
    const part = /^bytes (\d+)-(\d+)\/(\d+)$/u.exec(range);
    if (part && Number(part[1]) === session.data.length) session.data = Buffer.concat([session.data, record.body]);
    else if (!query) return reply(res, 400, { error: { code: 400, message: "bad range" } });
    if (session.data.length === session.total) {
      if (!session.videoId) {
        session.videoId = `video-${match[1]}`;
        // A new video: YouTube fills the properties that the upload did not give.
        videos.set(session.videoId, { snippet: { ...session.metadata.snippet }, status: { embeddable: true, license: "youtube", publicStatsViewable: true, ...session.metadata.status } });
      }
      return reply(res, 201, { id: session.videoId, status: { uploadStatus: "uploaded", privacyStatus: "private", publishAt: session.metadata.status.publishAt } });
    }
    res.writeHead(308, session.data.length ? { range: `bytes=0-${session.data.length - 1}` } : {});
    res.end();
  });
  return { ...yt, sessions, videos, thumbnails, captions,
    endpoints: { auth: `${yt.base}/auth`, token: `${yt.base}/token`, upload: `${yt.base}/upload`, thumbnails: `${yt.base}/thumbnails`, captionUpload: `${yt.base}/caption-upload`, api: `${yt.base}/api` } };
}

/** A TikTok that keeps inbox uploads. `faults`: { init, put, status } as for fakeYoutube; `processingPolls` is the number of status answers before the inbox. */
export async function fakeTiktok(faults = {}, { processingPolls = 1 } = {}) {
  const uploads = new Map();
  let next = 0, rotation = 0;
  const ok = (data) => ({ data, error: { code: "ok", message: "", log_id: "log" } });
  const tt = await fakeServer((record, res) => {
    if (record.path === "/token") {
      rotation++;
      return reply(res, 200, { access_token: `tt-access-${rotation}`, refresh_token: `tt-refresh-${rotation}`, open_id: "open-1", scope: "user.info.basic,video.upload", expires_in: 7200, refresh_expires_in: 15552000, token_type: "Bearer" });
    }
    if (record.path === "/init") {
      if (faults.init?.(record, res)) return;
      const id = `p${++next}`;
      const info = JSON.parse(record.body.toString()).source_info;
      uploads.set(id, { info, bytes: 0, polls: 0, status: "PROCESSING_UPLOAD" });
      return reply(res, 200, ok({ publish_id: id, upload_url: `${tt.base}/up/${id}` }));
    }
    if (record.path === "/status") {
      if (faults.status?.(record, res)) return;
      const upload = uploads.get(JSON.parse(record.body.toString()).publish_id);
      if (!upload) return reply(res, 400, { data: {}, error: { code: "invalid_publish_id", message: "no", log_id: "log" } });
      if (upload.bytes === upload.info.video_size && upload.status === "PROCESSING_UPLOAD" && ++upload.polls > processingPolls) upload.status = "SEND_TO_USER_INBOX";
      return reply(res, 200, ok({ status: upload.status, uploaded_bytes: upload.bytes }));
    }
    const match = /^\/up\/(\w+)$/u.exec(record.path);
    const upload = match && uploads.get(match[1]);
    if (!upload) return reply(res, 404, {});
    if (faults.put?.(record, res, upload)) return;
    const part = /^bytes (\d+)-(\d+)\/(\d+)$/u.exec(record.headers["content-range"] ?? "");
    if (!part || Number(part[1]) !== upload.bytes || Number(part[2]) - Number(part[1]) + 1 !== record.body.length) return reply(res, 416, {});
    upload.bytes += record.body.length;
    return reply(res, upload.bytes === upload.info.video_size ? 201 : 206, undefined);
  });
  return { ...tt, uploads, endpoints: { auth: `${tt.base}/auth`, token: `${tt.base}/token`, init: `${tt.base}/init`, status: `${tt.base}/status` } };
}
