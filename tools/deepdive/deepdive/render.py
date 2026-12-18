"""Renders a film through a shared part cache, so a fix round re-renders only the parts it changed.

A film is cut into parts at scene boundaries (about --part frames each). Each part is keyed by the SHA-256 of everything that can
change its pixels:
  - the film document without its scenes, caption cues and audio (style, palette, stamps, fonts, outputs)
  - the part's scenes and one scene either side (scene JSON carries no film time, so a scene that only moved keeps its key)
  - the caption cues that overlap the part, with their frames made relative to the part's start
  - the bytes of every file those name (pictures, clips, screenshots) and every file of the character packs they use
  - the renderer: the kumiki-ui commit, its uncommitted diff, and the render flags
A part whose key is in the cache (<channel>/.render-cache/parts/<key>/) is copied, not rendered. The film's mix is made once per
audio key. The join copies the parts' H.264 as tools/render_parts.py did (same encoder, so no frame is lost at a boundary) and checks
the frame count. Nothing in the cache is ever deleted here; `dd.py render --cache` reports its size.

--verify=N re-renders one frame of N reused parts with film:frame and compares it with the cached part's frame (PSNR). A cache
that disagrees stops the render: the key missed an input, and that is a bug to fix, not a part to trust.
"""
import hashlib
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

from .episode import sha256_file

FLAGS = ("--video-only", "--gl=gpu")
# A cached part's frame is H.264; the fresh frame from film:frame is a lossless PNG. Codec loss alone measured 41 dB over the frame and
# 27.7 dB in its worst 32x32 block; a real mismatch (caption icons blinking at another time) is local: 10.4 dB in its worst block.
PSNR_MIN = 35.0
BLOCK_MIN = 20.0


def canon(x):
    return json.dumps(x, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def frames_of(film):
    return [s["durationFrames"] for s in film["scenes"]]


def plan_parts(film, size=1800):
    """[(first scene index, last scene index, start frame, frame count)], cut at scene boundaries."""
    parts, start, first, n = [], 0, 0, 0
    lengths = frames_of(film)
    for i, d in enumerate(lengths):
        n += d
        if n >= size or i == len(lengths) - 1:
            parts.append((first, i, start, n))
            start, first, n = start + n, i + 1, 0
    return parts


class Hasher:
    """File hashes memoised by (path, size, mtime) in the cache folder, so big clips are read once."""

    def __init__(self, memo_path):
        self.memo_path = Path(memo_path)
        try:
            self.memo = json.loads(self.memo_path.read_text()) if self.memo_path.exists() else {}
        except ValueError:   # half-written by a run that died: it is only a memo, start again
            self.memo = {}
        self.dirty = False

    def file(self, p):
        st = p.stat()
        k = f"{p}|{st.st_size}|{st.st_mtime_ns}"
        if k not in self.memo:
            self.memo[k] = sha256_file(p)
            self.dirty = True
        return self.memo[k]

    def save(self):
        if self.dirty:
            self.memo_path.parent.mkdir(parents=True, exist_ok=True)
            fd, tmp = tempfile.mkstemp(dir=self.memo_path.parent, prefix=".hashes-")   # its own name: other runs save too
            with os.fdopen(fd, "w") as fh:
                fh.write(json.dumps(self.memo))
            os.replace(tmp, self.memo_path)


def _strings(x):
    if isinstance(x, str):
        yield x
    elif isinstance(x, dict):
        for v in x.values():
            yield from _strings(v)
    elif isinstance(x, list):
        for v in x:
            yield from _strings(v)


def asset_hashes(objs, film_dir, hasher):
    """{relative path: sha256} for every string in objs that names a file beside the film, plus every file of the packs used."""
    out, packs = {}, set()
    for o in objs:
        for s in _strings(o):
            if 0 < len(s) < 300 and "/" in s and not s.startswith(("http:", "https:")):
                p = film_dir / s
                if p.is_file():
                    out[s] = hasher.file(p)
        for key in ("character", "speaker"):
            for s in _find_key(o, key):
                if isinstance(s, str):
                    packs.add(s)
    for c in sorted(packs):
        d = film_dir / "characters" / c
        if d.is_dir():
            for p in sorted(d.rglob("*")):
                if p.is_file():
                    out[str(p.relative_to(film_dir))] = hasher.file(p)
    return out


def _find_key(x, key):
    if isinstance(x, dict):
        for k, v in x.items():
            if k == key:
                yield v
            yield from _find_key(v, key)
    elif isinstance(x, list):
        for v in x:
            yield from _find_key(v, key)


def renderer_id(kumiki):
    head = subprocess.run(["git", "-C", str(kumiki), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    h = hashlib.sha256(subprocess.run(["git", "-C", str(kumiki), "diff", "HEAD"], capture_output=True).stdout)
    # Untracked files change the renderer too (a new module, a new pack); `git diff` does not show them.
    others = subprocess.run(["git", "-C", str(kumiki), "ls-files", "--others", "--exclude-standard", "-z"], capture_output=True).stdout
    for name in sorted(n for n in others.decode().split("\0") if n):
        f = Path(kumiki) / name
        if f.is_file():
            h.update(name.encode() + b"\0" + sha256_file(f).encode())
    dirty = h.hexdigest()[:16]
    return {"head": head or "unknown", "diff": "" if dirty == hashlib.sha256(b"").hexdigest()[:16] else dirty}


MARGIN = 60   # frames of caption state either side of a part that still count (an icon fading out, a cue just ending)


def windowed(x, start, n, margin=MARGIN):
    """x with every film-time range ({startFrame, endFrame} in a list, such as a speaker's `away` ranges) cut to the ones near the
    part and made relative to its start, so ranges elsewhere in the film do not change the part's key."""
    if isinstance(x, dict):
        return {k: windowed(v, start, n, margin) for k, v in x.items()}
    if isinstance(x, list):
        out = []
        for v in x:
            if isinstance(v, dict) and "startFrame" in v and "endFrame" in v:
                if v["endFrame"] > start - margin and v["startFrame"] < start + n + margin:
                    out.append(dict(windowed(v, start, n, margin), startFrame=v["startFrame"] - start, endFrame=v["endFrame"] - start))
            else:
                out.append(windowed(v, start, n, margin))
        return out
    return x


def global_part(film, start=0, n=0):
    g = {k: v for k, v in film.items() if k not in ("scenes", "captions", "audio")}
    g["captions"] = {k: v for k, v in (film.get("captions") or {}).items() if k != "cues"}
    return windowed(g, start, n)


def part_key(film, part, film_dir, hasher, renderer, flags=FLAGS):
    first, last, start, n = part
    scenes = film["scenes"][max(0, first - 1): last + 2]
    cues = windowed((film.get("captions") or {}).get("cues", []), start, n)
    g = global_part(film, start, n)
    # The caption icons show from the first cue's start to the last cue's end: where that range meets the part counts.
    all_cues = (film.get("captions") or {}).get("cues", [])
    clamp = lambda f: max(-MARGIN, min(n + MARGIN, f - start))
    icons = [clamp(min(c["startFrame"] for c in all_cues)), clamp(max(c["endFrame"] for c in all_cues))] if all_cues else None
    side = {p.name: hasher.file(p) for p in [film_dir / "cast-props.json"] if p.is_file()}   # Kumiki reads it beside the film
    # `start` is in the key because the caption icons blink on their own, at seeded intervals counted from film frame 0: the same
    # scenes moved later in the film draw different icon frames. (The film's total length alone changes nothing: tested.)
    doc = {"v": 2, "global": g, "scenes": scenes, "lead": first == 0, "tail": last == len(film["scenes"]) - 1,
           "start": start, "frames": n, "cues": cues, "icons": icons, "side": side, "assets": asset_hashes([g, scenes, cues], film_dir, hasher),
           "renderer": renderer, "flags": list(flags)}
    return hashlib.sha256(canon(doc).encode()).hexdigest()[:32]


def audio_key(film, film_dir, hasher, renderer):
    """The mix hears more than film.audio: clip sound (audioGainDb), scene sounds and accents, all timed by the scenes. So the key is
    the whole film but its captions, with every file it names. A mix takes under a minute, so remixing on any scene change is cheap."""
    sound = {k: v for k, v in film.items() if k != "captions"}
    doc = {"v": 2, "film": sound, "assets": asset_hashes([sound], film_dir, hasher), "renderer": renderer}
    return hashlib.sha256(canon(doc).encode()).hexdigest()[:32]


# ----------------------------------------------------------------------------------------------------------------------------

def frames_in(path):
    r = subprocess.run(["ffprobe", "-v", "error", "-count_packets", "-select_streams", "v", "-show_entries", "stream=nb_read_packets",
                        "-of", "csv=p=0", str(path)], capture_output=True, text=True)
    try:
        return int(r.stdout.strip()) if r.returncode == 0 else 0
    except ValueError:
        return 0


class Renderer:
    """Runs Kumiki. Tests replace it with a fake that writes small files."""

    def __init__(self, kumiki):
        self.kumiki = Path(kumiki)

    def _run(self, args, log):
        with open(log, "w") as lf:
            return subprocess.run(["npm", "--prefix", str(self.kumiki), "run", *args], stdout=lf, stderr=subprocess.STDOUT).returncode

    def part(self, film_path, start, n, out_dir, log):
        return self._run(["film:render", "--", str(film_path), f"--startFrame={start}", f"--frames={n}", f"--out={out_dir}", *FLAGS], log)

    def mix(self, film_path, out_dir, log):
        return self._run(["film:render", "--", str(film_path), "--audio-only", f"--out={out_dir}"], log)

    def frame(self, film_path, frame, out_dir, log):
        return self._run(["film:frame", "--", str(film_path), f"--frame={frame}", "--gl=gpu", f"--out={out_dir}"], log)

    def id(self):
        return renderer_id(self.kumiki)


class Cache:
    def __init__(self, root):
        self.root = Path(root)

    def part(self, key):
        return self.root / "parts" / key / "landscape.mp4"

    def mix(self, key):
        return self.root / "mix" / key / "mix.wav"

    def put(self, final, src, meta):
        final.parent.parent.mkdir(parents=True, exist_ok=True)
        tmp = Path(tempfile.mkdtemp(dir=final.parent.parent, prefix=".partial-"))
        shutil.move(str(src), tmp / final.name)
        (tmp / "meta.json").write_text(json.dumps(meta, ensure_ascii=False, indent=1) + "\n")
        try:
            if final.parent.exists():   # another run finished the same key first; keep that one
                raise FileExistsError
            os.replace(tmp, final.parent)
        except OSError:
            if not final.parent.exists():
                raise
            shutil.rmtree(tmp, ignore_errors=True)

    def usage(self):
        total = sum(p.stat().st_size for p in self.root.rglob("*") if p.is_file()) if self.root.exists() else 0
        parts = len(list((self.root / "parts").glob("*/landscape.mp4"))) if (self.root / "parts").exists() else 0
        return total, parts


def log_to(out):
    def log(msg):
        line = f"{time.strftime('%H:%M:%S')} {msg}"
        print(line, flush=True)
        with open(out / "render.log", "a") as f:
            f.write(line + "\n")
    return log


def render(film_path, out, cache, renderer, part_size=1800, jobs=3, frame_range=None, verify=0, log=None):
    """Renders (or reuses) the parts and joins them. Returns {"parts", "rendered", "reused", "film": mp4 path}."""
    film_path, out = Path(film_path).resolve(), Path(out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    log = log or log_to(out)
    film = json.loads(film_path.read_text())
    fps = film["fps"]["num"] / film["fps"]["den"]
    film_dir = film_path.parent
    hasher = Hasher(cache.root / "hashes.json")
    rid = renderer.id()
    parts = plan_parts(film, part_size)
    if frame_range:
        a, b = frame_range
        parts = [p for p in parts if p[2] < b and p[2] + p[3] > a]
        if b <= a or not parts:
            raise RuntimeError(f"the range {a}-{b} has no frames of this film (it has {sum(frames_of(film))})")
    keys = [part_key(film, p, film_dir, hasher, rid) for p in parts]
    akey = audio_key(film, film_dir, hasher, rid)
    hasher.save()
    have = {k for k in keys if frames_in(cache.part(k)) > 0}
    todo = [(p, k) for p, k in zip(parts, keys) if k not in have]
    log(f"{film_path.name}: {len(parts)} parts, {len(parts) - len(todo)} from the cache, {len(todo)} to render "
        f"({sum(p[3] for p, _ in todo)} of {sum(p[3] for p in parts)} frames)")

    if verify and have:
        _verify(film_path, parts, keys, have, cache, renderer, verify, out, fps, log)

    def one(item):
        (first, last, start, n), key = item
        work = Path(tempfile.mkdtemp(dir=out, prefix=f"part-{start}-"))
        t0 = time.time()
        code = renderer.part(film_path, start, n, work, work / "render.log")
        got = frames_in(work / "landscape.mp4") if (work / "landscape.mp4").exists() else 0
        if code != 0 or got != n:
            log(f"part {start}+{n}: FAILED (exit {code}, {got}/{n} frames); log kept in {work}/render.log")
            return False
        cache.put(cache.part(key), work / "landscape.mp4", {"film": str(film_path), "scenes": [film["scenes"][first]["id"], film["scenes"][last]["id"]],
                                                            "frames": n, "renderer": rid, "at": time.strftime("%Y-%m-%dT%H:%M:%S")})
        shutil.rmtree(work, ignore_errors=True)
        log(f"part {start}+{n} ({film['scenes'][first]['id']}–{film['scenes'][last]['id']}): rendered in {time.time() - t0:.0f} s")
        return True

    with ThreadPoolExecutor(max(1, jobs)) as ex:
        ok = list(ex.map(one, todo))
    if not all(ok):
        raise RuntimeError(f"{ok.count(False)} part(s) failed; rerun to retry them (finished parts are cached)")

    mix = cache.mix(akey)
    if not mix.exists():
        work = Path(tempfile.mkdtemp(dir=out, prefix="mix-"))
        log("mix: started")
        if renderer.mix(film_path, work, work / "mix.log") != 0 or not (work / "mix.wav").exists():
            raise RuntimeError(f"mix failed; see {work}/mix.log")
        cache.put(mix, work / "mix.wav", {"film": str(film_path), "renderer": rid})
        shutil.rmtree(work, ignore_errors=True)
        log("mix: done")

    start = parts[0][2]
    total = sum(p[3] for p in parts)
    name = "landscape.mp4" if not frame_range else f"range-{start}-{start + total}.mp4"
    final = join([cache.part(k) for k in keys], mix, out / name, total, start / fps, fps)
    log(f"joined {final}: {total} frames, {total / fps:.2f} s")
    return {"parts": len(parts), "rendered": len(todo), "reused": len(parts) - len(todo), "film": final, "keys": keys, "plan": parts}


def join(part_files, mix, final, total, audio_start, fps):
    final = Path(final)
    lst = final.with_suffix(".concat.txt")
    lst.write_text("".join(f"file '{Path(p).resolve()}'\n" for p in part_files))
    partial = final.with_name(final.stem + ".partial.mp4")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", str(lst), "-i", str(mix),
                    "-map", "0:v", "-map", "1:a", "-af", f"atrim={audio_start}:{audio_start + total / fps},asetpts=PTS-STARTPTS",
                    "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", str(partial)], check=True)
    n = frames_in(partial)
    lst.unlink()
    if n != total:
        raise RuntimeError(f"join: {n} frames, expected {total}; left {partial}")
    os.replace(partial, final)
    return final


def frame_png(mp4, index, out_png):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(mp4), "-vf", f"select=eq(n\\,{index})", "-frames:v", "1", str(out_png)], check=True)


def psnr(a_png, b_png, block=32):
    """(PSNR over the whole frame, PSNR of its worst block x block square), in dB; 99 for no difference."""
    from PIL import Image
    with Image.open(a_png) as a, Image.open(b_png) as b:
        x = np.asarray(a.convert("RGB"), dtype=np.float64)
        y = np.asarray(b.convert("RGB").resize(a.size), dtype=np.float64)
    err = ((x - y) ** 2).mean(axis=2)
    h, w = err.shape[0] // block * block, err.shape[1] // block * block
    worst = float(err[:h, :w].reshape(h // block, block, w // block, block).mean(axis=(1, 3)).max()) if h and w else float(err.max())
    db = lambda mse: 99.0 if mse == 0 else float(10 * np.log10(255 ** 2 / mse))
    return db(float(err.mean())), db(worst)


def _verify(film_path, parts, keys, have, cache, renderer, n, out, fps, log):
    reused = [(p, k) for p, k in zip(parts, keys) if k in have]
    for (first, last, start, frames), key in random.Random(0).sample(reused, min(n, len(reused))):
        at = frames // 2
        work = Path(tempfile.mkdtemp(dir=out, prefix="verify-"))
        if renderer.frame(film_path, start + at, work, work / "frame.log") != 0:
            raise RuntimeError(f"verify: film:frame failed; see {work}/frame.log")
        fresh = next(work.rglob("*.png"), None)
        if fresh is None:
            raise RuntimeError(f"verify: film:frame wrote no PNG in {work}")
        frame_png(cache.part(key), at, work / "cached.png")
        score, worst = psnr(fresh, work / "cached.png")
        if score < PSNR_MIN or worst < BLOCK_MIN:
            raise RuntimeError(f"verify: cached part {key} differs from a fresh render at frame {start + at} ({score:.1f} dB over the frame, "
                               f"{worst:.1f} dB in its worst block; needs {PSNR_MIN} and {BLOCK_MIN}); the cache key misses an input. Frames kept in {work}")
        log(f"verify: frame {start + at} matches its cached part ({score:.1f} dB, worst block {worst:.1f} dB)")
        shutil.rmtree(work, ignore_errors=True)


# ----------------------------------------------------------------------------------------------------------------------------

def parse_range(text, fps):
    """'A-B' in frames, or 'm:ss-m:ss' in film time."""
    a, b = text.split("-", 1)

    def one(t):
        if ":" in t:
            m, s = t.split(":")
            return round((int(m) * 60 + float(s)) * fps)
        return int(t)
    return one(a), one(b)


def cli(ep, kumiki, opts):
    cache = Cache(ep.channel / ".render-cache")
    if "cache" in opts:
        size, n = cache.usage()
        print(f"{cache.root}: {n} parts, {size / 1e9:.2f} GB (never pruned automatically; delete old part folders by hand if needed)")
        return 0
    film_path = Path(opts["film"]).resolve() if "film" in opts else ep.path("film")
    out = Path(opts["out"]).resolve() if "out" in opts else ep.dir / "renders" / film_path.name.replace(".film.json", "")
    film = json.loads(film_path.read_text())
    fps = film["fps"]["num"] / film["fps"]["den"]
    rng = parse_range(opts["range"], fps) if "range" in opts else None
    try:
        got = render(film_path, out, cache, Renderer(kumiki), int(opts.get("part", 1800)), int(opts.get("jobs", 3)), rng, int(opts.get("verify", 0)))
    except RuntimeError as e:
        sys.exit(f"render: {e}")
    size, n = cache.usage()
    print(f"{got['film']}  ({got['rendered']} parts rendered, {got['reused']} reused; cache {size / 1e9:.1f} GB in {n} parts)")
    return 0
