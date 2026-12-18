"""The channel's picture library: approved pictures that later episodes can use again instead of generating new ones.

<channel>/library/library.json lists them; each picture's file sits beside it in img/. A picture enters only through
`add`, which checks it like any pick (1920x1080, no readable text) and records where it came from, its prompt, kind, cast
and tags. `use` copies one into an episode as a pick, marked `from_library` in images.json, so the generator skips it.
"""
import fcntl
import json
import os
import re
import shutil
import sys
import time
from contextlib import contextmanager
from pathlib import Path

from PIL import Image

from . import episode as episode_mod
from . import imaging
from .episode import sha256_file

KIND = "deep-dive-picture-library"
SIZE = (1920, 1080)
ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{1,63}$")


class LibraryError(Exception):
    pass


def library_dir(channel):
    return Path(channel) / "library"


def load(channel):
    f = library_dir(channel) / "library.json"
    if not f.exists():
        return {"kind": KIND, "schemaVersion": 1, "pictures": []}
    doc = json.loads(f.read_text())
    if doc.get("kind") != KIND or doc.get("schemaVersion") != 1:
        raise LibraryError(f"{f} is not a {KIND} v1 document")
    return doc


def save(channel, doc):
    d = library_dir(channel)
    d.mkdir(parents=True, exist_ok=True)
    tmp = d / "library.json.tmp"
    tmp.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n")
    os.replace(tmp, d / "library.json")


@contextmanager
def locked_json(path, lock_path):
    """Read, change and atomically rewrite a JSON file under the same flock the episode's gen.py takes."""
    with open(lock_path, "w") as fh:
        fcntl.flock(fh, fcntl.LOCK_EX)
        try:
            data = json.loads(Path(path).read_text())
            yield data
            tmp = Path(str(path) + ".tmp")
            tmp.write_text(json.dumps(data, ensure_ascii=False, indent=1))
            os.replace(tmp, path)
        finally:
            fcntl.flock(fh, fcntl.LOCK_UN)


def description_of(entry):
    """The picture's plain description: the JSON caption's high_level_description up to its style sentence, or the prompt."""
    text = entry.get("caption") or entry.get("prompt") or ""
    try:
        text = json.loads(text).get("high_level_description", text)
    except (ValueError, AttributeError):
        pass
    return re.split(r"\s+Japanese anime manga illustration", str(text))[0].strip()


def words_of(text):
    return {w for w in re.split(r"[^0-9a-zぁ-んァ-ン一-龯ー]+", text.lower()) if len(w) > 1}


def intake_problems(path, ocr_cache, check_text=True):
    """Why a picture cannot enter the library (empty when it can)."""
    problems = []
    with Image.open(path) as im:
        if im.size != SIZE:
            problems.append(f"is {im.size[0]}x{im.size[1]}, not {SIZE[0]}x{SIZE[1]}")
    if check_text:
        texts = imaging.meaningful_text(imaging.ocr([str(path)], ocr_cache)[str(path)])
        if texts:
            problems.append("has readable text: " + ", ".join(repr(t["text"]) for t in texts[:5]))
    return problems


@contextmanager
def library_lock(channel):
    d = library_dir(channel)
    d.mkdir(parents=True, exist_ok=True)
    with open(d / ".library.lock", "w") as fh:
        fcntl.flock(fh, fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(fh, fcntl.LOCK_UN)


def add(ep, image_ids, tags=(), check_text=True, now=None, skip_bad=False):
    """Copy picked pictures of an episode into the library. Every picture is checked before any is copied: a bad one stops the
    whole batch, or with skip_bad is left out. Returns [(id, "added" | "already in" | "skipped: why")]."""
    with library_lock(ep.channel):
        return _add(ep, image_ids, tags, check_text, now, skip_bad)


def _add(ep, image_ids, tags, check_text, now, skip_bad):
    images = ep.json("images")
    by_id = {e["id"]: e for e in images["images"]}
    lib = load(ep.channel)
    by_sha = {p["sha256"]: p for p in lib["pictures"]}
    taken = {p["id"] for p in lib["pictures"]}
    ocr_cache = ep.channel / ".cache" / "deepdive"
    out, todo, bad = [], [], []
    for iid in image_ids:
        e = by_id.get(iid)
        if e is None:
            bad.append((iid, f"is not in {ep.path('images')}"))
            continue
        if e.get("from_library"):
            out.append((e["from_library"], "already in"))
            continue
        if e.get("status") != "picked" or not e.get("chosen_file"):
            bad.append((iid, "has no picked picture yet"))
            continue
        src = (ep.path("images").parent / e["chosen_file"]).resolve()
        sha = sha256_file(src)
        if sha in by_sha:
            out.append((by_sha[sha]["id"], "already in"))
            continue
        problems = intake_problems(src, ocr_cache, check_text)
        lid = iid if iid not in taken else f"{ep.id}-{iid}"
        if not ID_RE.match(lid):
            problems.append(f"{lid!r} is not a usable library id (a-z, 0-9, _ and -, up to 64)")
        elif lid in taken:
            problems.append(f"the library already has a different picture called {lid}")
        if problems:
            bad.append((iid, "; ".join(problems)))
            continue
        pic = {"id": lid, "file": f"img/{lid}.png", "sha256": sha, "width": SIZE[0], "height": SIZE[1],
               "kind": e.get("kind", "scene"), "cast": list(e.get("cast", [])), "tags": sorted(set(tags)),
               "description": description_of(e), "caption": e.get("caption") or e.get("prompt") or "",
               "source": {"episode": ep.id, "image": iid, "seed": e.get("pick")},
               "textChecked": bool(check_text), "added": now or time.strftime("%Y-%m-%d")}
        todo.append((src, pic))
        by_sha[sha], taken = pic, taken | {lid}
    if bad and not skip_bad:
        raise LibraryError("nothing was added: " + "; ".join(f"{iid} {why}" for iid, why in bad))
    for src, pic in todo:
        dest = library_dir(ep.channel) / pic["file"]
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(".tmp")
        shutil.copyfile(src, tmp)
        os.replace(tmp, dest)
        lib["pictures"].append(pic)
        out.append((pic["id"], "added"))
    if todo:
        save(ep.channel, lib)
    return out + [(iid, f"skipped: {why}") for iid, why in bad]


def find(channel, query, kind=None, cast=None, limit=10):
    """Library pictures ranked by how many query words their id, tags, kind, cast and description hold."""
    q = words_of(query)
    scored = []
    for p in load(channel)["pictures"]:
        if kind and p["kind"] != kind:
            continue
        if cast is not None and sorted(p["cast"]) != sorted(cast):
            continue
        hay = words_of(" ".join([p["id"].replace("_", " "), " ".join(p["tags"]), p["kind"], " ".join(p["cast"]), p["description"]]))
        tagset = words_of(" ".join(p["tags"]) + " " + p["id"].replace("_", " "))
        score = sum(2 if w in tagset else 1 for w in q if w in hay)
        if score or not q:
            scored.append((score, p))
    scored.sort(key=lambda sp: (-sp[0], sp[1]["id"]))
    return [p for _, p in scored[:limit]]


def use(ep, library_id, image_id=None):
    """Place a library picture in an episode as a picked picture. Returns the image id."""
    lib = load(ep.channel)
    pic = next((p for p in lib["pictures"] if p["id"] == library_id), None)
    if pic is None:
        raise LibraryError(f"no library picture {library_id}")
    iid = image_id or library_id
    if not ID_RE.match(iid):
        raise LibraryError(f"{iid!r} is not a usable image id (a-z, 0-9, _ and -)")
    src = library_dir(ep.channel) / pic["file"]
    if sha256_file(src) != pic["sha256"]:
        raise LibraryError(f"{src} no longer matches the library's SHA-256; it was changed after it was added")
    images_path = ep.path("images")
    dest = ep.path("imageDir") / f"{iid}.png"
    with locked_json(images_path, images_path.parent / ".images.lock") as data:
        existing = next((e for e in data["images"] if e["id"] == iid), None)
        if existing and existing.get("status") == "picked" and existing.get("from_library") != library_id:
            raise LibraryError(f"{iid} already has a picked picture; choose another image id")
        if dest.exists() and sha256_file(dest) != pic["sha256"] and not (existing and existing.get("from_library") == library_id):
            raise LibraryError(f"{dest} exists and is a different picture; choose another image id")
        dest.parent.mkdir(parents=True, exist_ok=True)
        # A fresh file time (not the library's): the film builder remakes a plate's dimmed copy only when the picture is newer.
        shutil.copyfile(src, dest)
        rel = os.path.relpath(dest, images_path.parent)
        fields = {"kind": pic["kind"], "cast": pic["cast"], "status": "picked", "pick": None, "from_library": library_id,
                  "chosen_file": rel, "pick_reason": f"library picture {library_id} (from {pic['source']['episode']} {pic['source']['image']})",
                  "caption": pic["caption"], "sha256": pic["sha256"]}
        if existing:
            existing.update(fields)
        else:
            data["images"].append({"id": iid, "order": len(data["images"]), "used_in_shots": [], **fields})
    return iid


def cli(args, opts):
    if not args:
        sys.exit("library: add <ep> <image id>... | find <words> | use <ep> <library id> [<image id>] | list")
    cmd, rest = args[0], args[1:]
    try:
        if cmd == "add":
            if len(rest) < 1:
                sys.exit("library add <ep> <image id>... [--all-picked] [--tags=a,b] [--no-text-check]")
            ep = episode_mod.load(rest[0])
            ids = rest[1:]
            if "all-picked" in opts:
                ids = [e["id"] for e in ep.json("images")["images"] if e.get("status") == "picked" and not e.get("from_library")]
            tags = [t.strip() for t in opts.get("tags", "").split(",") if t.strip()]
            for lid, what in add(ep, ids, tags, check_text="no-text-check" not in opts, skip_bad="all-picked" in opts):
                print(f"{lid:28s} {what}")
        elif cmd in ("find", "list"):
            channel = Path(opts.get("channel", Path(__file__).resolve().parents[3] / "reports"))
            cast = opts["cast"].split(",") if "cast" in opts else None
            if opts.get("cast") == "none":
                cast = []
            hits = find(channel, " ".join(rest) if cmd == "find" else "", opts.get("kind"), cast, int(opts.get("limit", 10 if cmd == "find" else 1000)))
            for p in hits:
                print(f"{p['id']:28s} {p['kind']:6s} {','.join(p['cast']) or '-':12s} {library_dir(channel) / p['file']}\n    {p['description'][:150]}")
            if not hits:
                print("nothing found")
        elif cmd == "use":
            if len(rest) < 2:
                sys.exit("library use <ep> <library id> [<image id>]")
            ep = episode_mod.load(rest[0])
            iid = use(ep, rest[1], rest[2] if len(rest) > 2 else None)
            print(f"{iid} is now a pick in {ep.path('images')} (from_library {rest[1]})")
        else:
            sys.exit(f"library: unknown command {cmd}")
    except (LibraryError, episode_mod.EpisodeError) as e:
        sys.exit(f"library: {e}")
    return 0
