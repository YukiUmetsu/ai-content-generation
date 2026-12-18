import json
import tempfile
import unittest
from pathlib import Path

from helpers import make_episode, picture

from deepdive import episode, library, storyboard


def images_doc(entries):
    return {"version": 1, "images": entries}


def picked(id_, kind="plate", cast=(), desc="A quiet night office with a desk lamp", file=None):
    return {"id": id_, "kind": kind, "cast": list(cast), "status": "picked", "pick": 7, "chosen_file": file or f"img/{id_}.png",
            "caption": json.dumps({"high_level_description": desc + ". Japanese anime manga illustration, one wide frame."})}


class LibraryTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.ep_dir = make_episode(self.root)
        self.ep = episode.load(self.ep_dir)
        self.channel = self.root / "reports"

    def tearDown(self):
        self.tmp.cleanup()

    def write_images(self, entries, pictures=()):
        for i, (name, size) in enumerate(pictures):   # each its own colour, so no two have the same bytes
            picture(self.ep_dir / "scenes" / "img" / f"{name}.png", left=(20 + 40 * i, 24, 50), size=size)
        (self.ep_dir / "scenes" / "images.json").write_text(json.dumps(images_doc(entries)))

    def test_add_copies_a_pick_with_its_description_once(self):
        self.write_images([picked("pl_office")], [("pl_office", (1920, 1080))])
        got = library.add(self.ep, ["pl_office"], tags=["office", "night"], check_text=False, now="2026-12-16")
        self.assertEqual(got, [("pl_office", "added")])
        lib = library.load(self.channel)
        pic = lib["pictures"][0]
        self.assertEqual((pic["kind"], pic["description"], pic["source"]), ("plate", "A quiet night office with a desk lamp.", {"episode": "t", "image": "pl_office", "seed": 7}))
        self.assertTrue((self.channel / "library" / "img" / "pl_office.png").exists())
        self.assertEqual(library.add(self.ep, ["pl_office"], check_text=False), [("pl_office", "already in")])
        self.assertEqual(len(library.load(self.channel)["pictures"]), 1)

    def test_add_refuses_wrong_size_and_unpicked_pictures(self):
        self.write_images([picked("small"), {"id": "todo", "kind": "scene", "status": "todo"}], [("small", (192, 108))])
        with self.assertRaisesRegex(library.LibraryError, "192x108"):
            library.add(self.ep, ["small"], check_text=False)
        with self.assertRaisesRegex(library.LibraryError, "no picked picture"):
            library.add(self.ep, ["todo"], check_text=False)
        self.assertEqual(library.load(self.channel)["pictures"], [])

    def test_a_bad_picture_stops_the_batch_before_anything_is_copied(self):
        self.write_images([picked("pl_office"), picked("small")], [("pl_office", (1920, 1080)), ("small", (192, 108))])
        with self.assertRaisesRegex(library.LibraryError, "nothing was added: small is 192x108"):
            library.add(self.ep, ["pl_office", "small"], check_text=False)
        self.assertFalse((self.channel / "library" / "img").exists())
        got = library.add(self.ep, ["pl_office", "small"], check_text=False, skip_bad=True)
        self.assertEqual(got, [("pl_office", "added"), ("small", "skipped: is 192x108, not 1920x1080")])
        self.assertEqual([p["id"] for p in library.load(self.channel)["pictures"]], ["pl_office"])

    def test_an_unusable_id_is_refused(self):
        self.write_images([picked("Bad.Name")], [("Bad.Name", (1920, 1080))])
        with self.assertRaisesRegex(library.LibraryError, "not a usable library id"):
            library.add(self.ep, ["Bad.Name"], check_text=False)
        self.write_images([picked("pl_office")], [("pl_office", (1920, 1080))])
        library.add(self.ep, ["pl_office"], check_text=False)
        with self.assertRaisesRegex(library.LibraryError, "not a usable image id"):
            library.use(self.ep, "pl_office", "../escape")

    def test_find_ranks_tag_and_description_words(self):
        self.write_images([picked("pl_office"), picked("pl_cafe", desc="A small cafe at dusk"), picked("sc_two", kind="scene", cast=["yoru"], desc="The teacher points at an office board")],
                          [("pl_office", (1920, 1080)), ("pl_cafe", (1920, 1080)), ("sc_two", (1920, 1080))])
        library.add(self.ep, ["pl_office"], tags=["office"], check_text=False)
        library.add(self.ep, ["pl_cafe"], check_text=False)
        library.add(self.ep, ["sc_two"], check_text=False)
        self.assertEqual([p["id"] for p in library.find(self.channel, "office")], ["pl_office", "sc_two"])
        self.assertEqual([p["id"] for p in library.find(self.channel, "office", cast=[])], ["pl_office"])
        self.assertEqual([p["id"] for p in library.find(self.channel, "cafe dusk")], ["pl_cafe"])

    def test_use_places_a_pick_that_the_generator_and_storyboard_skip(self):
        self.write_images([picked("pl_office")], [("pl_office", (1920, 1080))])
        library.add(self.ep, ["pl_office"], check_text=False)
        other = make_episode(self.root / "two")
        ep2 = episode.load(other)
        # The second episode shares the first one's channel folder through its own episode.json.
        doc = json.loads((other / "episode.json").read_text())
        doc["channel"] = str(self.channel)
        (other / "episode.json").write_text(json.dumps(doc))
        ep2 = episode.load(other)
        (other / "scenes" / "images.json").write_text(json.dumps(images_doc([{"id": "sc_new", "kind": "scene", "status": "todo", "pick": None, "caption": "{}"}])))
        self.assertEqual(library.use(ep2, "pl_office", "bg_office"), "bg_office")
        data = json.loads((other / "scenes" / "images.json").read_text())
        e = next(x for x in data["images"] if x["id"] == "bg_office")
        self.assertEqual((e["status"], e["from_library"], e["chosen_file"]), ("picked", "pl_office", "img/bg_office.png"))
        self.assertTrue((other / "scenes" / "img" / "bg_office.png").exists())
        self.assertEqual(list(storyboard.prompts_for(data)), ["sc_new"])
        # Using it again under the same id is fine; over another picked picture is not.
        library.use(ep2, "pl_office", "bg_office")
        data["images"].append(picked("mine"))
        (other / "scenes" / "images.json").write_text(json.dumps(data))
        with self.assertRaisesRegex(library.LibraryError, "already has a picked picture"):
            library.use(ep2, "pl_office", "mine")

    def test_use_refuses_a_library_file_changed_after_adding(self):
        self.write_images([picked("pl_office")], [("pl_office", (1920, 1080))])
        library.add(self.ep, ["pl_office"], check_text=False)
        picture(self.channel / "library" / "img" / "pl_office.png", left=(9, 9, 9), size=(1920, 1080))
        with self.assertRaisesRegex(library.LibraryError, "no longer matches"):
            library.use(self.ep, "pl_office", "again")


if __name__ == "__main__":
    unittest.main()
