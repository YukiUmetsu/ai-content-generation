"""The part cache, with a fake renderer that writes tiny H.264 files (ffmpeg, no Kumiki)."""
import copy
import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from helpers import film, picture, scene

from deepdive import render


class FakeRenderer:
    def __init__(self, rid="r1"):
        self.calls, self.rid = [], rid

    def id(self):
        return {"head": self.rid, "diff": ""}

    def part(self, film_path, start, n, out_dir, log):
        self.calls.append(("part", start, n))
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=gray:s=64x36:r=30", "-frames:v", str(n),
                        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", str(Path(out_dir) / "landscape.mp4")], check=True)
        return 0

    def mix(self, film_path, out_dir, log):
        self.calls.append(("mix",))
        frames = sum(s["durationFrames"] for s in json.loads(Path(film_path).read_text())["scenes"])
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t", str(frames / 30),
                        str(Path(out_dir) / "mix.wav")], check=True)
        return 0


def five_scenes():
    return [scene(f"s{i:03d}", frames=30, overlays=[{"id": f"board-a0{i}-0", "kind": "board", "rect": {"x": .1, "y": .1, "width": .2, "height": .2},
                                                    "lines": [f"line {i}"], "at": 2}]) for i in range(1, 6)]


class Parts(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        picture(self.root / "scenes" / "img" / "pic.png")
        self.cache = render.Cache(self.root / "cache")
        self.quiet = lambda msg: None

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, doc, name="f.film.json"):
        p = self.root / name
        p.write_text(json.dumps(doc))
        return p

    def run_film(self, doc, fake, **kw):
        return render.render(self.write(doc), self.root / "out", self.cache, fake, part_size=60, jobs=2, log=self.quiet, **kw)

    def test_parts_are_cut_at_scene_boundaries(self):
        f = film([scene("a", 50), scene("b", 20), scene("c", 70), scene("d", 10)])
        self.assertEqual(render.plan_parts(f, 60), [(0, 1, 0, 70), (2, 2, 70, 70), (3, 3, 140, 10)])

    def test_a_second_render_reuses_every_part_and_the_mix(self):
        doc, fake = film(five_scenes()), FakeRenderer()
        first = self.run_film(doc, fake)
        self.assertEqual((first["rendered"], first["reused"]), (3, 0))
        self.assertEqual(render.frames_in(first["film"]), 150)
        fake.calls.clear()
        again = self.run_film(doc, fake)
        self.assertEqual((again["rendered"], again["reused"], fake.calls), (0, 3, []))

    def test_a_changed_scene_renders_only_the_parts_near_it(self):
        doc, fake = film(five_scenes()), FakeRenderer()
        self.run_film(doc, fake)
        changed = copy.deepcopy(doc)
        changed["scenes"][4]["content"]["overlays"][0]["lines"] = ["new words"]
        fake.calls.clear()
        got = self.run_film(changed, fake)
        # parts: (s1,s2) (s3,s4) (s5); s5 changed, so its part and its neighbour's part (which keys s5 as a neighbour) render.
        self.assertEqual([c[1] for c in fake.calls if c[0] == "part"], [60, 120])
        self.assertEqual(got["reused"], 1)

    def eight_scenes(self):
        return [scene(f"s{i:03d}", frames=30, overlays=[{"id": f"b{i}", "kind": "board", "rect": {"x": .1, "y": .1, "width": .2, "height": .2}, "lines": [str(i)], "at": 2}]) for i in range(1, 9)]

    def test_a_part_that_moves_later_renders_again(self):
        doc, fake = film(self.eight_scenes()), FakeRenderer()
        self.run_film(doc, fake)
        longer = copy.deepcopy(doc)
        longer["scenes"][0]["durationFrames"] = 45    # an earlier line got longer: everything after it moves 15 frames
        fake.calls.clear()
        got = self.run_film(longer, fake)
        # Caption icons blink at intervals counted from film frame 0, so a moved part draws different icon frames.
        self.assertEqual([c[1] for c in fake.calls if c[0] == "part"], [0, 75, 135, 195])
        self.assertEqual(got["reused"], 0)

    def test_a_longer_ending_keeps_earlier_parts_cached(self):
        doc, fake = film(self.eight_scenes()), FakeRenderer()
        self.run_film(doc, fake)
        longer = copy.deepcopy(doc)
        longer["scenes"][7]["durationFrames"] = 60    # the film's total length changes, but nothing before s8 moves
        fake.calls.clear()
        got = self.run_film(longer, fake)
        # Only (s7,s8) renders: (s5,s6) keys s4..s7 and its own start, none of which changed.
        self.assertEqual([c[1] for c in fake.calls if c[0] == "part"], [180])
        self.assertEqual(got["reused"], 3)

    def test_caption_ranges_count_only_near_the_part(self):
        doc = film(five_scenes())
        doc["captions"]["style"] = {"speakers": [{"character": "yoru45", "away": [{"startFrame": 10, "endFrame": 20}]}]}
        fake = FakeRenderer()
        self.run_film(doc, fake)
        far = copy.deepcopy(doc)
        far["captions"]["style"]["speakers"][0]["away"][0]["endFrame"] = 25
        fake.calls.clear()
        self.run_film(far, fake)
        self.assertEqual([c[1] for c in fake.calls if c[0] == "part"], [0, 60])   # 25 is within MARGIN of the second part

    def test_a_cue_moving_far_away_does_not_touch_other_parts(self):
        doc = film(five_scenes(), cues=[{"id": "c1", "startFrame": 125, "endFrame": 140, "text": "x", "speaker": "yoru45"}])
        fake = FakeRenderer()
        self.run_film(doc, fake)
        moved = copy.deepcopy(doc)
        moved["captions"]["cues"][0]["text"] = "y"
        fake.calls.clear()
        self.run_film(moved, fake)
        # The cue sits in the last part and within MARGIN of the middle one; the first part is untouched.
        self.assertEqual([c[1] for c in fake.calls if c[0] == "part"], [60, 120])

    def test_new_picture_bytes_or_a_new_renderer_invalidate(self):
        doc, fake = film(five_scenes()), FakeRenderer()
        self.run_film(doc, fake)
        picture(self.root / "scenes" / "img" / "pic.png", left=(200, 0, 0))
        fake.calls.clear()
        self.assertEqual(self.run_film(doc, fake)["rendered"], 3)
        other = FakeRenderer("r2")
        self.assertEqual(self.run_film(doc, other)["rendered"], 3)

    def test_a_range_renders_only_its_parts(self):
        doc, fake = film(five_scenes()), FakeRenderer()
        got = self.run_film(doc, fake, frame_range=(65, 100))
        self.assertEqual((got["parts"], render.frames_in(got["film"])), (1, 60))
        self.assertTrue(got["film"].name.startswith("range-60-120"))

    def test_the_mix_key_hears_clip_moves_but_not_caption_text(self):
        h = render.Hasher(self.root / "h.json")
        doc = film(five_scenes(), cues=[{"id": "c1", "startFrame": 5, "endFrame": 20, "text": "x", "speaker": "yoru45"}])
        key = lambda d: render.audio_key(d, self.root, h, {"head": "r1"})
        base = key(doc)
        words = copy.deepcopy(doc)
        words["captions"]["cues"][0]["text"] = "y"
        self.assertEqual(key(words), base)
        moved = copy.deepcopy(doc)
        moved["scenes"][0]["durationFrames"] = 45     # every clip sound and accent after it plays later
        self.assertNotEqual(key(moved), base)

    def test_the_icon_range_and_cast_props_reach_the_part_key(self):
        h = render.Hasher(self.root / "h.json")
        cues = [{"id": "c1", "startFrame": 5, "endFrame": 20, "text": "x", "speaker": "yoru45"},
                {"id": "c2", "startFrame": 125, "endFrame": 140, "text": "y", "speaker": "yoru45"}]
        doc = film(five_scenes(), cues=cues)
        part = render.plan_parts(doc, 60)[0]
        key = lambda d: render.part_key(d, part, self.root, h, {"head": "r1"})
        base = key(doc)
        later = copy.deepcopy(doc)
        later["captions"]["cues"][1]["endFrame"] = 148   # far past the first part, but it moves where the icons stop... clamped
        self.assertEqual(key(later), base)
        earlier = copy.deepcopy(doc)
        earlier["captions"]["cues"][1].update(startFrame=40, endFrame=50)   # the icons now stop inside the first part's margin
        self.assertNotEqual(key(earlier), base)
        (self.root / "cast-props.json").write_text("{}")
        self.assertNotEqual(key(doc), base)

    def test_an_empty_range_is_refused(self):
        with self.assertRaises(RuntimeError):
            self.run_film(film(five_scenes()), FakeRenderer(), frame_range=(400, 500))

    def test_saving_hashes_leaves_no_temp_files(self):
        h = render.Hasher(self.root / "memo" / "hashes.json")
        h.file(self.root / "scenes" / "img" / "pic.png")
        h.save()
        self.assertEqual([p.name for p in (self.root / "memo").iterdir()], ["hashes.json"])
        (self.root / "memo" / "hashes.json").write_text('{"half')   # a run that died mid-write
        self.assertEqual(render.Hasher(self.root / "memo" / "hashes.json").memo, {})

    def test_a_failed_part_stops_before_the_join(self):
        class Broken(FakeRenderer):
            def part(self, *a):
                return 1
        with self.assertRaises(RuntimeError):
            self.run_film(film(five_scenes()), Broken())
        self.assertFalse((self.root / "out" / "landscape.mp4").exists())

    def test_verify_scores_catch_a_small_local_difference(self):
        import numpy as np
        from PIL import Image
        rng = np.random.default_rng(0)
        base = rng.integers(0, 256, (108, 192, 3), dtype=np.uint8)
        noisy = np.clip(base.astype(int) + rng.integers(-3, 4, base.shape), 0, 255).astype(np.uint8)   # codec-like, everywhere
        patched = base.copy()
        patched[10:42, 10:42] = 255 - patched[10:42, 10:42]                                            # an icon drawn differently
        for name, a in (("base", base), ("noisy", noisy), ("patched", patched)):
            Image.fromarray(a).save(self.root / f"{name}.png")
        self.assertEqual(render.psnr(self.root / "base.png", self.root / "base.png"), (99.0, 99.0))
        whole, worst = render.psnr(self.root / "base.png", self.root / "noisy.png")
        self.assertTrue(whole >= render.PSNR_MIN and worst >= render.BLOCK_MIN, (whole, worst))
        whole, worst = render.psnr(self.root / "base.png", self.root / "patched.png")
        self.assertLess(worst, render.BLOCK_MIN)

    def test_parse_range(self):
        self.assertEqual(render.parse_range("100-200", 30), (100, 200))
        self.assertEqual(render.parse_range("1:00-1:30.5", 30), (1800, 2715))


if __name__ == "__main__":
    unittest.main()
