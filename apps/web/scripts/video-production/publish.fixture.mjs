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

/** A YouTube that keeps resumable sessions. `faults` changes one answer: { init(record, res) → bool, put(record, res, session) → bool }. */
export async function fakeYoutube(faults = {}) {
  const sessions = new Map();
  let next = 0;
  const yt = await fakeServer((record, res) => {
    if (record.path === "/token") return reply(res, 200, { access_token: "yt-access", expires_in: 3599, token_type: "Bearer", scope: "https://www.googleapis.com/auth/youtube.upload" });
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
      session.videoId ??= `video-${match[1]}`;
      return reply(res, 201, { id: session.videoId, status: { uploadStatus: "uploaded", privacyStatus: "private", publishAt: session.metadata.status.publishAt } });
    }
    res.writeHead(308, session.data.length ? { range: `bytes=0-${session.data.length - 1}` } : {});
    res.end();
  });
  return { ...yt, sessions, endpoints: { auth: `${yt.base}/auth`, token: `${yt.base}/token`, upload: `${yt.base}/upload` } };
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
