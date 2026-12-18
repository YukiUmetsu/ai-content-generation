#!/usr/bin/env python3
"""Resumable local picture runner for a deep-dive episode (ComfyUI on 127.0.0.1:8189 only; nothing leaves the machine).

Generalised from ep 1's scenes/gen.py: the first argument is the episode's scenes folder (images.json, raw/, img/, comfy/).
Model: images.json defaults (Ideogram 4.6 int8 + qwen3vl text encoder; character references through ReferenceLatent).
One picture at a time. Never deletes anything.

  gen_images.py <scenes> serve
  gen_images.py <scenes> run [--ids a,b] [--until LINE] [--first-seed-only] [--attempt N] [--stop-server]
  gen_images.py <scenes> pick <id> <seed> [reason]   upscale raw/<id>-s<seed>.png -> img/<id>.png (1920x1080)
  gen_images.py <scenes> reject <id> <seed> <reason>
  gen_images.py <scenes> status
  gen_images.py <scenes> contact <out.png> [--until LINE] [--ids a,b]
  gen_images.py <scenes> stop

<scenes>/comfy/models.yaml points ComfyUI at the shared model folder; <scenes>/comfy/in holds the host references.
images.json is only ever rewritten under a lock with an atomic rename, so pick/reject can run while a run is going.
"""
import fcntl, json, os, shutil, subprocess, sys, time, uuid, urllib.request, urllib.error

HOST = 'http://127.0.0.1:8189'
COMFY = os.environ.get('COMFYUI_DIR', os.path.expanduser('~/ComfyUI-Installs/ComfyUI/ComfyUI'))
PY = os.path.join(COMFY, '.venv', 'bin', 'python')
HERE = IMAGES = LOCK = LOG = RAW = IMG = CIN = COUT = None


def use(scenes):
    """Point the runner at one episode's scenes folder."""
    global HERE, IMAGES, LOCK, LOG, RAW, IMG, CIN, COUT
    HERE = os.path.abspath(scenes)
    if not os.path.exists(os.path.join(HERE, 'images.json')):
        raise SystemExit('no images.json in ' + HERE)
    IMAGES = os.path.join(HERE, 'images.json')
    LOCK = os.path.join(HERE, '.images.lock')
    LOG = os.path.join(HERE, 'gen.log')
    RAW, IMG, CIN, COUT = (os.path.join(HERE, d) for d in ('raw', 'img', 'comfy/in', 'comfy/out'))
    for d in (RAW, IMG, CIN, COUT, os.path.join(HERE, 'comfy', 'user'), os.path.join(HERE, 'comfy', 'temp')):
        os.makedirs(d, exist_ok=True)


def log(msg):
    line = time.strftime('%Y-%m-%d %H:%M:%S ') + msg
    print(line, flush=True)
    with open(LOG, 'a') as fh:
        fh.write(line + '\n')


# ---------- images.json with a lock ----------
class Locked:
    def __enter__(self):
        self.fh = open(LOCK, 'w'); fcntl.flock(self.fh, fcntl.LOCK_EX)
        self.data = json.load(open(IMAGES)); return self.data
    def __exit__(self, et, ev, tb):
        if et is None:
            tmp = IMAGES + '.tmp'
            with open(tmp, 'w') as fh:
                json.dump(self.data, fh, ensure_ascii=False, indent=1)
            os.replace(tmp, IMAGES)
        fcntl.flock(self.fh, fcntl.LOCK_UN); self.fh.close()


def load():
    return json.load(open(IMAGES))


def entry(data, iid):
    for e in data['images']:
        if e['id'] == iid:
            return e
    raise SystemExit('no image ' + iid)


# ---------- server ----------
def alive():
    try:
        urllib.request.urlopen(HOST + '/system_stats', timeout=3); return True
    except Exception:
        return False


def serve():
    if alive():
        log('ComfyUI already running on ' + HOST); return
    cmd = [PY, os.path.join(COMFY, 'main.py'), '--listen', '127.0.0.1', '--port', '8189',
           '--extra-model-paths-config', os.path.join(HERE, 'comfy', 'models.yaml'),
           '--output-directory', COUT, '--input-directory', CIN,
           '--user-directory', os.path.join(HERE, 'comfy', 'user'),
           '--temp-directory', os.path.join(HERE, 'comfy', 'temp'), '--disable-api-nodes']
    out = open(os.path.join(HERE, 'comfy', 'server.log'), 'a')
    p = subprocess.Popen(cmd, cwd=COMFY, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                         start_new_session=True)
    open(os.path.join(HERE, 'comfy', 'comfy.pid'), 'w').write(str(p.pid))
    log('started ComfyUI pid %d' % p.pid)
    for _ in range(120):
        if alive():
            log('ComfyUI up'); return
        if p.poll() is not None:
            raise SystemExit('ComfyUI exited; see comfy/server.log')
        time.sleep(2)
    raise SystemExit('ComfyUI did not come up in 240 s')


def stop_server():
    pf = os.path.join(HERE, 'comfy', 'comfy.pid')
    if os.path.exists(pf):
        pid = int(open(pf).read().strip())
        try:
            os.kill(pid, 15); log('stopped ComfyUI pid %d' % pid)
        except ProcessLookupError:
            pass


def wait_idle(limit=900):
    """Wait until ComfyUI's queue is empty (e.g. a job left by a stopped runner), so jobs never pile up."""
    t0 = time.time()
    while time.time() - t0 < limit:
        try:
            q = json.load(urllib.request.urlopen(HOST + '/queue', timeout=5))
            if not q.get('queue_running') and not q.get('queue_pending'):
                return
        except Exception:
            return
        time.sleep(3)


def submit(graph, out_node, timeout=1800):
    body = json.dumps({'prompt': graph, 'client_id': str(uuid.uuid4())}).encode()
    r = json.load(urllib.request.urlopen(urllib.request.Request(HOST + '/prompt', body, {'Content-Type': 'application/json'})))
    pid = r['prompt_id']; t0 = time.time()
    while True:
        h = json.load(urllib.request.urlopen(HOST + '/history/' + pid))
        if pid in h:
            st = h[pid].get('status', {})
            if st.get('status_str') == 'error':
                raise RuntimeError(json.dumps(st.get('messages'))[:2000])
            im = h[pid]['outputs'][out_node]['images'][0]
            return os.path.join(COUT, im.get('subfolder', ''), im['filename']), time.time() - t0
        if time.time() - t0 > timeout:
            raise TimeoutError(pid)
        time.sleep(2)


# ---------- workflows (same graph as manga-test-v1) ----------
def gen_graph(text, refs, seed, w, h, steps, ref_mp, prefix):
    g = {
        '1': {'class_type': 'UNETLoader', 'inputs': {'unet_name': 'flux-2-klein-4b.safetensors', 'weight_dtype': 'default'}},
        '2': {'class_type': 'CLIPLoader', 'inputs': {'clip_name': 'qwen_3_4b.safetensors', 'type': 'flux2'}},
        '3': {'class_type': 'VAELoader', 'inputs': {'vae_name': 'flux2-vae.safetensors'}},
        '8': {'class_type': 'CLIPTextEncode', 'inputs': {'clip': ['2', 0], 'text': text}},
        '9': {'class_type': 'ConditioningZeroOut', 'inputs': {'conditioning': ['8', 0]}},
    }
    pos, neg = ['8', 0], ['9', 0]
    for i, r in enumerate(refs):
        b = 100 + 10 * i
        g[str(b)] = {'class_type': 'LoadImage', 'inputs': {'image': r}}
        g[str(b + 1)] = {'class_type': 'ImageScaleToTotalPixels', 'inputs': {'image': [str(b), 0], 'upscale_method': 'lanczos', 'megapixels': ref_mp, 'resolution_steps': 16}}
        g[str(b + 2)] = {'class_type': 'VAEEncode', 'inputs': {'pixels': [str(b + 1), 0], 'vae': ['3', 0]}}
        g[str(b + 3)] = {'class_type': 'ReferenceLatent', 'inputs': {'conditioning': pos, 'latent': [str(b + 2), 0]}}
        g[str(b + 4)] = {'class_type': 'ReferenceLatent', 'inputs': {'conditioning': neg, 'latent': [str(b + 2), 0]}}
        pos, neg = [str(b + 3), 0], [str(b + 4), 0]
    g.update({
        '13': {'class_type': 'CFGGuider', 'inputs': {'model': ['1', 0], 'positive': pos, 'negative': neg, 'cfg': 1.0}},
        '14': {'class_type': 'EmptyFlux2LatentImage', 'inputs': {'width': w, 'height': h, 'batch_size': 1}},
        '15': {'class_type': 'RandomNoise', 'inputs': {'noise_seed': seed}},
        '16': {'class_type': 'KSamplerSelect', 'inputs': {'sampler_name': 'euler'}},
        '17': {'class_type': 'Flux2Scheduler', 'inputs': {'steps': steps, 'width': w, 'height': h}},
        '19': {'class_type': 'SamplerCustomAdvanced', 'inputs': {'noise': ['15', 0], 'guider': ['13', 0], 'sampler': ['16', 0], 'sigmas': ['17', 0], 'latent_image': ['14', 0]}},
        '20': {'class_type': 'VAEDecode', 'inputs': {'samples': ['19', 0], 'vae': ['3', 0]}},
        '22': {'class_type': 'SaveImage', 'inputs': {'images': ['20', 0], 'filename_prefix': prefix}},
    })
    return g


def ideo_graph(text, refs, seed, d, prefix):
    """Ideogram 4.6 (int8 convrot) text-to-image, with optional character references.

    Built from blueprints/"Text to Image (Ideogram v4).json" with the 4.6 schedule the
    Ideogram4Scheduler tooltips give (12 steps, mu 1.25, std 2.25, alpha 0.25). 4.6 reads VAE-latent
    references through ReferenceLatent (comfy/ldm/ideogram4: ref_latent_proj). No unconditional model
    ships for 4.6 here, so cfg > 1 runs the same model image-only for the negative (DualModelGuider).
    """
    w, h = d['width'], d['height']
    g = {
        '1': {'class_type': 'UNETLoader', 'inputs': {'unet_name': d['model'], 'weight_dtype': 'default'}},
        '2': {'class_type': 'CLIPLoader', 'inputs': {'clip_name': d['text_encoder'], 'type': 'ideogram4', 'device': 'default'}},
        '3': {'class_type': 'VAELoader', 'inputs': {'vae_name': d['vae']}},
        '8': {'class_type': 'CLIPTextEncode', 'inputs': {'clip': ['2', 0], 'text': text}},
    }
    pos = ['8', 0]
    for i, r in enumerate(refs):
        b = 100 + 10 * i
        g[str(b)] = {'class_type': 'LoadImage', 'inputs': {'image': r}}
        g[str(b + 1)] = {'class_type': 'ImageScaleToTotalPixels', 'inputs': {'image': [str(b), 0], 'upscale_method': 'lanczos', 'megapixels': d['ref_mp'], 'resolution_steps': 16}}
        g[str(b + 2)] = {'class_type': 'VAEEncode', 'inputs': {'pixels': [str(b + 1), 0], 'vae': ['3', 0]}}
        g[str(b + 3)] = {'class_type': 'ReferenceLatent', 'inputs': {'conditioning': pos, 'latent': [str(b + 2), 0]}}
        pos = [str(b + 3), 0]
    guider = {'model': ['1', 0], 'positive': pos, 'cfg': d['cfg']}
    if d['cfg'] > 1.0:
        guider['model_negative'] = ['1', 0]
    g.update({
        '13': {'class_type': 'DualModelGuider', 'inputs': guider},
        '14': {'class_type': 'EmptyFlux2LatentImage', 'inputs': {'width': w, 'height': h, 'batch_size': 1}},
        '15': {'class_type': 'RandomNoise', 'inputs': {'noise_seed': seed}},
        '16': {'class_type': 'KSamplerSelect', 'inputs': {'sampler_name': d['sampler']}},
        '17': {'class_type': 'Ideogram4Scheduler', 'inputs': {'steps': d['steps'], 'width': w, 'height': h, 'mu': d['mu'], 'std': d['std'], 'alpha': d['alpha']}},
        '19': {'class_type': 'SamplerCustomAdvanced', 'inputs': {'noise': ['15', 0], 'guider': ['13', 0], 'sampler': ['16', 0], 'sigmas': ['17', 0], 'latent_image': ['14', 0]}},
        '20': {'class_type': 'VAEDecode', 'inputs': {'samples': ['19', 0], 'vae': ['3', 0]}},
        '22': {'class_type': 'SaveImage', 'inputs': {'images': ['20', 0], 'filename_prefix': prefix}},
    })
    return g


def up_graph(name, prefix):
    return {'1': {'class_type': 'LoadImage', 'inputs': {'image': name}},
            '2': {'class_type': 'UpscaleModelLoader', 'inputs': {'model_name': 'RealESRGAN_x4plus_anime_6B.pth'}},
            '3': {'class_type': 'ImageUpscaleWithModel', 'inputs': {'upscale_model': ['2', 0], 'image': ['1', 0]}},
            '4': {'class_type': 'ImageScale', 'inputs': {'image': ['3', 0], 'upscale_method': 'lanczos', 'width': 1920, 'height': 1080, 'crop': 'disabled'}},
            '5': {'class_type': 'SaveImage', 'inputs': {'images': ['4', 0], 'filename_prefix': prefix}}}


def raw_path(iid, seed):
    return os.path.join(RAW, '%s-s%d.png' % (iid, seed))


def seed_for(e, attempt):
    return e['seed_base'] + attempt


def generate(e, attempt, d):
    seed = seed_for(e, attempt)
    dst = raw_path(e['id'], seed)
    if os.path.exists(dst):
        return None
    prefix = 'gen_%s_s%d' % (e['id'], seed)
    wait_idle()
    done = sorted(f for f in os.listdir(COUT) if f.startswith(prefix + '_') and f.endswith('.png'))
    if done:  # finished by an earlier runner that was stopped before it could move the file
        f, secs = os.path.join(COUT, done[-1]), 0
        log('ADOPT %s seed %d from comfy/out' % (e['id'], seed))
    else:
        if d['model'].startswith('ideogram'):
            graph = ideo_graph(e['caption'], e.get('refs', []), seed, d, prefix)
        else:
            graph = gen_graph(e['prompt'], e.get('refs', []), seed, d['width'], d['height'], d['steps'], d['ref_mp'], prefix)
        log('GEN %s seed %d (attempt %d, prompt rev %d)' % (e['id'], seed, attempt, e.get('prompt_rev', 1)))
        f, secs = submit(graph, '22')
    shutil.move(f, dst)
    log('OK  %s seed %d %.0fs -> raw/%s' % (e['id'], seed, secs, os.path.basename(dst)))
    with Locked() as data:
        x = entry(data, e['id'])
        x.setdefault('attempts', []).append({'seed': seed, 'attempt': attempt, 'prompt_rev': x.get('prompt_rev', 1), 'model': d['model'],
                                             'file': 'raw/' + os.path.basename(dst), 'secs': round(secs), 'at': time.strftime('%Y-%m-%d %H:%M')})
        if x.get('status') in (None, 'todo'):
            x['status'] = 'generated'
    return secs


def cmd_run(args):
    ids = until = None; first_only = False; attempt = None; stop = False
    i = 0
    while i < len(args):
        a = args[i]
        if a == '--ids': ids = args[i + 1].split(','); i += 1
        elif a == '--until': until = args[i + 1]; i += 1
        elif a == '--first-seed-only': first_only = True
        elif a == '--attempt': attempt = int(args[i + 1]); i += 1
        elif a == '--stop-server': stop = True
        i += 1
    serve()
    data = load(); d = data['defaults']
    queue = sorted(data['images'], key=lambda e: e['order'])
    if until:
        queue = [e for e in queue if e['order'] <= data['line_index'][until]]
    if ids:
        queue = [e for e in queue if e['id'] in ids]
    log('RUN %d images (first_only=%s attempt=%s)' % (len(queue), first_only, attempt))
    n = 0
    for e in queue:
        e = entry(load(), e['id'])  # fresh copy: prompts may be edited between images
        if e.get('status') == 'picked' and attempt is None:
            continue
        a = 0 if (first_only or attempt is None) else attempt
        try:
            if generate(e, a, d) is not None:
                n += 1
        except Exception as ex:
            log('ERR %s attempt %d: %r' % (e['id'], a, ex)[:1500])
            if not alive():
                log('server down; restarting'); serve()
    log('RUN done, %d new images' % n)
    if stop:
        stop_server()


def cmd_pick(iid, seed, reason=''):
    seed = int(seed); src = raw_path(iid, seed)
    if not os.path.exists(src):
        raise SystemExit('missing ' + src)
    if seed not in [a['seed'] for a in entry(load(), iid).get('attempts', [])]:
        raise SystemExit('seed %d is not a current-model attempt of %s (FLUX history cannot be picked)' % (seed, iid))
    serve()
    name = 'pick_%s_s%d.png' % (iid, seed)
    shutil.copyfile(src, os.path.join(CIN, name))
    f, secs = submit(up_graph(name, 'up_%s_s%d' % (iid, seed)), '5', timeout=2400)
    shutil.move(f, os.path.join(IMG, iid + '.png'))
    log('PICK %s seed %d -> img/%s.png (%.0fs)' % (iid, seed, iid, secs))
    brp = os.path.join(HERE, 'board_rects.json')
    if os.path.exists(brp):
        m = json.load(open(brp))['images'].get(iid)
        if m and m.get('seed') != seed:
            log('BOARD %s: board_rects.json was measured on s%s; re-measure the board on s%d and rerun the picture planner' % (iid, m.get('seed'), seed))
    with Locked() as data:
        x = entry(data, iid)
        x['status'] = 'picked'; x['pick'] = seed; x['chosen_file'] = 'img/%s.png' % iid
        x['pick_reason'] = reason


def cmd_reject(iid, seed, reason):
    with Locked() as data:
        x = entry(data, iid)
        x.setdefault('rejects', {})[str(seed)] = reason
        if x.get('status') != 'picked':
            x['status'] = 'needs-reroll'
    log('REJECT %s seed %s: %s' % (iid, seed, reason))


def cmd_status():
    data = load()
    for e in sorted(data['images'], key=lambda e: e['order']):
        print('%-26s %-6s %-12s attempts=%s pick=%s' % (e['id'], e['kind'], e.get('status', 'todo'),
              [a['seed'] for a in e.get('attempts', [])], e.get('pick')))


def cmd_contact(out, args):
    from PIL import Image, ImageDraw, ImageFont
    data = load(); ids = until = None
    if '--ids' in args: ids = args[args.index('--ids') + 1].split(',')
    if '--until' in args: until = args[args.index('--until') + 1]
    q = sorted(data['images'], key=lambda e: e['order'])
    if until: q = [e for e in q if e['order'] <= data['line_index'][until]]
    if ids: q = [e for e in q if e['id'] in ids]
    tw, th, cols = 480, 270, 4
    rows = (len(q) + cols - 1) // cols
    sheet = Image.new('RGB', (cols * tw, rows * (th + 30)), (24, 24, 28))
    dr = ImageDraw.Draw(sheet)
    try:
        font = ImageFont.truetype('/System/Library/Fonts/Hiragino Sans GB.ttc', 18)
    except Exception:
        font = ImageFont.load_default()
    for k, e in enumerate(q):
        x, y = (k % cols) * tw, (k // cols) * (th + 30)
        if e.get('chosen_file') and os.path.exists(os.path.join(HERE, e['chosen_file'])):
            f = os.path.join(HERE, e['chosen_file']); tag = 'pick s%s' % e['pick']
        elif e.get('attempts'):
            f = os.path.join(HERE, e['attempts'][-1]['file']); tag = 'UNPICKED s%s' % e['attempts'][-1]['seed']
        else:
            f = None; tag = 'not generated'
        if f:
            sheet.paste(Image.open(f).convert('RGB').resize((tw, th), Image.LANCZOS), (x, y + 30))
        dr.text((x + 6, y + 5), '%s  (%s)' % (e['id'], tag), fill=(235, 235, 235), font=font)
    sheet.save(out)
    print('wrote', out, len(q), 'images')


if __name__ == '__main__':
    a = sys.argv[1:]
    if len(a) < 2:
        print(__doc__); sys.exit(0)
    use(a.pop(0))
    c = a[0]
    if c == 'serve': serve()
    elif c == 'stop': stop_server()
    elif c == 'run': cmd_run(a[1:])
    elif c == 'pick': cmd_pick(a[1], a[2], ' '.join(a[3:]))
    elif c == 'reject': cmd_reject(a[1], a[2], ' '.join(a[3:]))
    elif c == 'status': cmd_status()
    elif c == 'contact': cmd_contact(a[1], a[2:])
    else: print(__doc__)
