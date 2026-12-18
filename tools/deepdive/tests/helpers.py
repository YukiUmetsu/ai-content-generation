"""A small made-up episode on disk: episode.json, lines, a film with one picture, no Kumiki, no network."""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))


def picture(path, left=(20, 24, 50), right=(240, 238, 230), size=(192, 108)):
    """Dark left half, light right half."""
    a = np.zeros((size[1], size[0], 3), dtype=np.uint8)
    a[:, : size[0] // 2] = left
    a[:, size[0] // 2:] = right
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(a).save(path)
    return path


def scene(id_, frames=90, overlays=(), image="scenes/img/pic.png", cast=None, camera=None):
    s = {"id": id_, "recipeId": "manga-scene", "durationFrames": frames,
         "content": {"image": {"id": "pic", "src": image, "alt": "x", "licenseRef": "channel-owned-generated", "width": 192, "height": 108},
                     "overlays": list(overlays)}, "transition": {"kind": "cut"}}
    if camera:
        s["content"]["camera"] = camera
    if cast:
        s["cast"] = cast
    return s


def film(scenes, cues=(), lanes=()):
    return {"schemaVersion": 1, "id": "t", "fps": {"num": 30, "den": 1}, "outputs": [{"id": "landscape", "preset": "youtube"}],
            "manga": {"theme": "night"}, "scenes": list(scenes), "captions": {"cues": list(cues)}, "audio": {"lanes": list(lanes)}}


def make_episode(root, scenes=None, lines=None):
    ep = Path(root) / "reports" / "episodes" / "01-test"
    ep.mkdir(parents=True)
    (ep / "episode.json").write_text(json.dumps({"kind": "deep-dive-episode", "schemaVersion": 1, "id": "t", "film": "t.film.json", "script": "script.md"}))
    (ep / "script.md").write_text("| a01 | ヨル | こんにちは | こんにちわ | - |\n")
    picture(ep / "scenes" / "img" / "pic.png")
    (ep / "t.film.json").write_text(json.dumps(film(scenes or [scene("s001")])))
    (ep / "audio").mkdir()
    (ep / "audio" / "lines.json").write_text(json.dumps({"lines": lines or [{"id": "a01", "who": "ヨル", "subtitle": "こんにちは", "fish": "こんにちわ"}]}))
    return ep
