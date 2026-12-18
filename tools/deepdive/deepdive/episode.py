"""An episode folder and its episode.json.

episode.json names the episode's files (every path is relative to the episode folder) and what the film builder needs to know
about the episode. A missing key takes the default below, so an episode only writes what differs.
"""
import hashlib
import json
from dataclasses import dataclass
from pathlib import Path

KIND = "deep-dive-episode"

DEFAULTS = {
    "script": "script.md",
    "plan": "episode-plan.md",
    "captions": "captions.json",
    "film": "film.json",
    "buildLog": "build-log.json",
    "lines": "audio/lines.json",
    "timing": "audio/timing.json",
    "shots": "scenes/shots.json",
    "images": "scenes/images.json",
    "imageDir": "scenes/img",
    "sources": "sources/sources.json",
    "boardRects": "scenes/board_rects.json",
    "review": "review",
    # The channel folder holds what episodes share: the glossary, the picture library and the render cache.
    "channel": "../..",
}


class EpisodeError(Exception):
    pass


@dataclass
class Episode:
    dir: Path
    doc: dict

    def path(self, key):
        """The file an episode.json key names, as an absolute path."""
        value = self.doc.get(key, DEFAULTS.get(key))
        if value is None:
            raise EpisodeError(f"episode.json has no {key!r} and there is no default")
        return (self.dir / value).resolve()

    @property
    def id(self):
        return self.doc["id"]

    @property
    def channel(self):
        return self.path("channel")

    @property
    def review_dir(self):
        return self.path("review")

    def json(self, key, missing=None):
        p = self.path(key)
        if not p.exists():
            if missing is not None:
                return missing
            raise EpisodeError(f"{p} does not exist (episode.json {key!r})")
        return json.loads(p.read_text())


def load(dir_):
    d = Path(dir_).resolve()
    f = d / "episode.json"
    if not f.exists():
        raise EpisodeError(f"{d} has no episode.json")
    doc = json.loads(f.read_text())
    if doc.get("kind") != KIND or doc.get("schemaVersion") != 1:
        raise EpisodeError(f"{f} is not a {KIND} v1 document")
    if not isinstance(doc.get("id"), str) or not doc["id"].strip():
        raise EpisodeError(f"{f} needs an id")
    return Episode(d, doc)


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()
