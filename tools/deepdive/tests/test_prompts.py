import json
import unittest

import helpers  # noqa: F401  (puts the toolkit on sys.path)

from deepdive.prompts import DAY, HARUTO_D, NIGHT, NOTEXT, caption_for


class CaptionTest(unittest.TestCase):
    def test_a_host_scene_fills_the_host_and_passes_both_references(self):
        cap, refs, flat = caption_for(dict(kind='scene', cast='haruto', high='He reads.', bg='An office.', el=['{H}. Seated.']))
        c = json.loads(cap)
        self.assertEqual(refs, ['ref_haruto_upper.png', 'ref_haruto_full.png'])
        self.assertIn(HARUTO_D, c['compositional_deconstruction']['elements'][0]['desc'])
        self.assertIn('same face, hair, outfit', c['high_level_description'])
        self.assertTrue(c['high_level_description'].endswith('letterbox band.'))
        self.assertIn('He reads.', flat)

    def test_a_prop_says_no_people_and_no_hosts_unless_people_are_allowed(self):
        cap, refs, _ = caption_for(dict(kind='prop', cast=None, high='A key.', bg='Velvet.', el=['A key.']))
        high = json.loads(cap)['high_level_description']
        self.assertEqual(refs, [])
        self.assertIn('There are no people anywhere', high)
        self.assertIn('The two main characters are not in this picture.', high)
        self.assertIn(NOTEXT, high)
        cap2, _, _ = caption_for(dict(kind='prop', cast=None, high='A key.', bg='Velvet.', el=['A key.'], people_ok=True))
        self.assertNotIn('There are no people anywhere', json.loads(cap2)['high_level_description'])

    def test_a_plate_is_empty_and_a_border_can_be_allowed(self):
        cap, _, _ = caption_for(dict(kind='plate', cast=None, high='A hall.', bg='Rows.', el=[], border_ok=True))
        high = json.loads(cap)['high_level_description']
        self.assertIn('there are no people, no figures and no silhouettes', high)
        self.assertNotIn('letterbox', high)

    def test_day_swaps_only_the_palette(self):
        night = json.loads(caption_for(dict(kind='prop', cast=None, high='A town.', bg='Street.', el=[]))[0])['high_level_description']
        day = json.loads(caption_for(dict(kind='prop', cast=None, high='A town.', bg='Street.', el=[], day=True))[0])['high_level_description']
        self.assertIn('calm night palette', night)
        self.assertIn('bright daytime palette', day)
        self.assertNotIn('night palette', day)
        self.assertEqual(night.replace(NIGHT, DAY), day)

    def test_unknown_cast_or_kind_is_refused(self):
        with self.assertRaises(ValueError):
            caption_for(dict(kind='scene', cast='someone', high='', bg='', el=[]))
        with self.assertRaises(ValueError):
            caption_for(dict(kind='poster', cast=None, high='', bg='', el=[]))


if __name__ == '__main__':
    unittest.main()
