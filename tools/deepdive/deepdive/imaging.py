"""Picture measurements: WCAG contrast of text ink over a picture area, Kumiki's picture box, and OCR through macOS Vision."""
import json
import os
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image

from .episode import sha256_file

HERE = Path(__file__).resolve().parent


def hex_rgb(h):
    h = h.lstrip("#")
    return np.array([int(h[i:i + 2], 16) for i in (0, 2, 4)], dtype=np.float64) / 255


def luminance(rgb):
    """WCAG relative luminance of sRGB values in 0..1 (any shape ending in 3)."""
    c = np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)
    return c[..., 0] * 0.2126 + c[..., 1] * 0.7152 + c[..., 2] * 0.0722


def contrast(l1, l2):
    hi, lo = np.maximum(l1, l2), np.minimum(l1, l2)
    return (hi + 0.05) / (lo + 0.05)


def image_box(img_w, img_h, point, width=1920, height=1080):
    """Kumiki's mangaImageBox: the picture's box in frame pixels for a camera point (cover-fitted, pushed in, no edge showing)."""
    x0 = min(1, max(0, point.get("x", .5)))
    y0 = min(1, max(0, point.get("y", .5)))
    scale = min(1.4, max(1, point.get("scale", 1)))
    cover = max(width / img_w, height / img_h) * scale
    w, h = img_w * cover, img_h * cover
    x = min(0, max(width - w, width / 2 - x0 * w))
    y = min(0, max(height - h, height / 2 - y0 * h))
    return x, y, w, h


def picture_area(pixels, rect):
    """The picture's pixels under a rect given in fractions of the picture (how Kumiki places a board: it rides on the picture)."""
    ih, iw = pixels.shape[:2]
    x0, y0 = int(max(0, rect["x"] * iw)), int(max(0, rect["y"] * ih))
    x1, y1 = int(min(iw, np.ceil((rect["x"] + rect["width"]) * iw))), int(min(ih, np.ceil((rect["y"] + rect["height"]) * ih)))
    return pixels[y0:max(y0 + 1, y1), x0:max(x0 + 1, x1)]


def frame_rect(rect, img_w, img_h, point, width=1920, height=1080):
    """A rect in fractions of the picture, as fractions of the frame at a camera point."""
    bx, by, bw, bh = image_box(img_w, img_h, point, width, height)
    return {"x": (bx + rect["x"] * bw) / width, "y": (by + rect["y"] * bh) / height, "width": rect["width"] * bw / width, "height": rect["height"] * bh / height}


def area_under(pixels, rect, point, width=1920, height=1080):
    """The picture's pixels (H x W x 3, 0..1) under a frame rect (fractions) at a camera point."""
    ih, iw = pixels.shape[:2]
    bx, by, bw, bh = image_box(iw, ih, point, width, height)
    fx0, fy0 = rect["x"] * width, rect["y"] * height
    fx1, fy1 = fx0 + rect["width"] * width, fy0 + rect["height"] * height
    x0 = int(max(0, (fx0 - bx) / bw * iw)); x1 = int(min(iw, np.ceil((fx1 - bx) / bw * iw)))
    y0 = int(max(0, (fy0 - by) / bh * ih)); y1 = int(min(ih, np.ceil((fy1 - by) / bh * ih)))
    return pixels[y0:max(y0 + 1, y1), x0:max(x0 + 1, x1)]


def load_rgb(path):
    with Image.open(path) as im:
        return np.asarray(im.convert("RGB"), dtype=np.float64) / 255


def ink_contrast(pixels_area, ink_hex, percentile=20):
    """Contrast of the ink against the area: the given percentile of the per-pixel ratio, so a quarter-dark area still counts."""
    lum = luminance(pixels_area.reshape(-1, 3))
    return float(np.percentile(contrast(lum, luminance(hex_rgb(ink_hex))), percentile))


# ----------------------------------------------------------------------------------------------------------------------------
# OCR: Vision through a small Swift tool, compiled once into the cache folder. Results are cached by the picture's SHA-256.

def _ocr_binary(cache_dir):
    src = HERE / "ocr.swift"
    out = Path(cache_dir) / "ocr-bin" / f"ocr-{sha256_file(src)[:12]}"
    if not out.exists():
        out.parent.mkdir(parents=True, exist_ok=True)
        tmp = out.with_suffix(".partial")
        subprocess.run(["swiftc", "-O", str(src), "-o", str(tmp)], check=True, capture_output=True)
        os.replace(tmp, out)
    return out


def ocr(paths, cache_dir):
    """{path: [{"text", "confidence", "box"}]} for each picture. Raises if Vision is not available."""
    cache_dir = Path(cache_dir)
    cache_file = cache_dir / "ocr.json"
    cache = json.loads(cache_file.read_text()) if cache_file.exists() else {}
    keys = {str(p): sha256_file(p) for p in paths}
    todo = [p for p, k in keys.items() if k not in cache]
    if todo:
        binary = _ocr_binary(cache_dir)
        for i in range(0, len(todo), 40):
            r = subprocess.run([str(binary), *todo[i:i + 40]], capture_output=True, text=True, check=True)
            for row in r.stdout.splitlines():
                got = json.loads(row)
                if got.get("error"):
                    raise RuntimeError(f"OCR could not read {got['path']}: {got['error']}")
                cache[keys[got["path"]]] = got["texts"]
        cache_dir.mkdir(parents=True, exist_ok=True)
        tmp = cache_file.with_suffix(".tmp")
        tmp.write_text(json.dumps(cache, ensure_ascii=False))
        os.replace(tmp, cache_file)
    return {p: cache[k] for p, k in keys.items()}


def meaningful_text(texts, min_conf=0.5, min_chars=2):
    """OCR hits that are text a viewer would read, not a stray stroke: confident and at least two letters or digits."""
    out = []
    for t in texts:
        letters = sum(ch.isalnum() for ch in t["text"])
        if t["confidence"] >= min_conf and letters >= min_chars:
            out.append(t)
    return out
