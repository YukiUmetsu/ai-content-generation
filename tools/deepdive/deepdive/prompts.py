"""The show's picture prompt: one Ideogram 4.6 JSON caption per picture, shared by every deep-dive episode.

Lifted from ep 1's scenes/build_plan.py (the wording its approved pictures were made with), so a later episode draws the
same hosts in the same style. A picture is a dict: kind (plate | scene | prop), cast (None | 'yoru' | 'haruto' | 'both'),
high, bg, el (element strings with {Y} / {H} placeholders for the hosts) and optional calm, day (daylight palette
instead of the show's night palette), people_ok (a prop that may show people) and border_ok.
"""
import json

STYLE = ('Japanese anime manga illustration, one wide 16:9 frame from a manga explainer video, clean thin black line art, '
         'soft anime cel shading, warm muted colours with a calm night palette of deep blue and violet and warm lamp light.')
DAY = 'warm muted colours with a bright daytime palette of warm sunlight, soft blue sky and gentle shadows.'
NIGHT = 'warm muted colours with a calm night palette of deep blue and violet and warm lamp light.'
STYLE_BG = (' Detailed, richly rendered anime background art like a high-budget anime film: painterly lighting, soft gradients, '
            'depth and atmosphere, matching the polished character scenes of the same show.')
STYLE_REF = ' The characters are drawn exactly like the character reference images: same face, hair, outfit and art style.'
YORU_D = ('ヨル先生, a young woman teacher: long straight black hair with violet streaks, blunt straight bangs, a small gold crescent '
          'moon hair pin on her left side of the head, pointed elf-like ears, red eyes, thin round gold-rimmed glasses, calm half-lidded '
          'eyes, an oversized cream cable-knit cardigan over a white collared blouse with every button fastened up to a closed collar, a plum pleated skirt')
HARUTO_D = ('ハルト, a 23-year-old young office worker, a fresh graduate with a round youthful boyish face, big warm brown eyes and a soft '
            'short jaw, messy dark brown hair, a white dress shirt with the sleeves rolled up to the elbows, a loose orange-mustard necktie, '
            'a navy lanyard with a plain blank white ID card, a silver wristwatch on his left wrist, charcoal grey slacks')
NOTEXT = (' There is no text anywhere: no letters, numbers, writing, symbols, logos, icons or speech bubbles; every board, screen, '
          'card, sign and paper is blank. Walls have no framed pictures, notices, menus or posters.')
NOBORDER = ' The picture runs to all four edges with no border, frame line or letterbox band.'
CALM_BOTTOM = ' The foreground along the bottom edge is a plain, uncluttered continuation of the floor, desk or ground of the same scene.'
PIN_TURNED = ('she stands in the right part of the frame with her body turned toward the left, so the left side of her head with the '
              'crescent pin faces the viewer')
FIVE = ' Every visible hand has five fingers.'
NO_PEOPLE = (' There are no people anywhere in the picture: no human figures, faces or human hands; only the objects described '
             '(robot parts only where described).')

CAST = {  # cast -> (reference image files, {placeholder: element prefix})
    'yoru': (['ref_yoru_upper.png', 'ref_yoru_full.png'], {'Y': 'The teacher from reference images 1 and 2, ' + YORU_D}),
    'haruto': (['ref_haruto_upper.png', 'ref_haruto_full.png'], {'H': 'The young man from reference images 1 and 2, ' + HARUTO_D}),
    'both': (['ref_yoru_upper.png', 'ref_haruto_upper.png'], {'Y': 'The teacher from reference image 1, ' + YORU_D,
                                                              'H': 'The young man from reference image 2, ' + HARUTO_D}),
    None: ([], {}),
}
CAST_IDS = {'yoru': ['yoru'], 'haruto': ['haruto'], 'both': ['yoru', 'haruto'], None: []}


def calm(side):
    return (' The %s third of the frame shows only the softly lit background of the same scene (wall, sky or an out-of-focus room) '
            'with no objects in it.' % side)


def caption_for(pic):
    """(caption JSON string, reference files, flat prompt text) for one picture dict."""
    if pic.get('cast') not in CAST:
        raise ValueError('unknown cast %r' % pic.get('cast'))
    if pic.get('kind') not in ('plate', 'scene', 'prop'):
        raise ValueError('unknown kind %r' % pic.get('kind'))
    refs, sub = CAST[pic['cast']]
    style = STYLE.replace(NIGHT, DAY) if pic.get('day') else STYLE
    high = pic['high'] + ' ' + style + (STYLE_REF if refs else STYLE_BG)
    bg = pic['bg'] + pic.get('calm', '')
    el = [x.format(**sub) for x in pic['el']]
    if pic['kind'] == 'plate':
        high += ' An empty room or place: there are no people, no figures and no silhouettes anywhere in the picture.'
    if pic['kind'] == 'prop' and not pic.get('people_ok'):
        high += NO_PEOPLE
    if pic['kind'] in ('plate', 'prop') or pic['cast'] is None:
        high += ' The two main characters are not in this picture.'
    high += NOTEXT + ('' if pic.get('border_ok') else NOBORDER)
    cap = {'high_level_description': high,
           'compositional_deconstruction': {'background': bg, 'elements': [{'type': 'obj', 'desc': x} for x in el]}}
    flat = ' | '.join([high, 'background: ' + bg] + el)
    return json.dumps(cap, ensure_ascii=False, separators=(',', ':')), list(refs), flat
