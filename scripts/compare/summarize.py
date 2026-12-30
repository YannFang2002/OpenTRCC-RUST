"""Recalculate OpenTRCC desktop and frame statistics from the comparison archive.
Run python summarize.py <folder containing data/>. Only the standard library is required.
"""
import csv
import json
import re
import sys
from pathlib import Path
from statistics import median

BASE = Path(sys.argv[1])
DATA = BASE / 'data'
PHASES = ['cold-tray', 'overview', 'editor', 'hidden']
RUST = PHASES + ['static', 'animation', 'live-window', 'restored-tray', 'stopped']
THEMES = ['overview', 'game', 'horizon', 'aurora']
ENGINES = ['csharp', 'rust']


def read(name):
    return json.loads((DATA / name).read_text(encoding='utf-8-sig'))


def rows(name):
    with (DATA / name).open(encoding='utf-8-sig', newline='') as stream:
        return list(csv.DictReader(stream))


def sample(values, key):
    return median(float(v[key]) for v in values)


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


manifest = read('run-1.json')
cores = manifest['logicalProcessors']
env = read('environment.json')
env['cpu'] = env['cpu'].strip()
package = read('package.json')
for id in ['client_sha256', 'probe_sha256']:
    require(package[id] in [x['sha256'] for x in manifest['binaries']], 'wrong package')
for n in [2, 3]:
    run = read(f'run-{n}.json')
    for key in ['binaries', 'logicalProcessors', 'phaseSeconds', 'animationSeconds', 'legacy', 'rust']:
        require(run[key] == manifest[key], 'inconsistent run ' + key)


def phases(name, names, previous=False, video=False):
    raw = rows(name)
    results = {}
    before = None
    for phase in names:
        samples = [x for x in raw if x['phase'] == phase]
        first, last = samples[0], samples[-1]
        end = float(last['seconds'])
        target = (120 if video else manifest['animationSeconds']) if phase == 'animation' else (4 if video else manifest['phaseSeconds'])
        require(end >= target - .01 and len(samples) > 5, name + phase)
        span = end - float(first['seconds'])
        tail = [x for x in samples if float(x['seconds']) >= end - 4]
        require(len(tail) > 5, 'missing tail ' + name)
        # Recover the synchronous cost of opening a page before its first sample.
        # No process age in 1.1.0, so no between-version comparison of this metric.
        start = before if before is not None and not previous else first
        wall = span * 1000 if previous else float(last['process_ms']) - float(start['process_ms'])
        delta = float(last['cpu_ms']) - float(start['cpu_ms'])
        r = {k: sample(tail, k) for k in ['ws_mib', 'private_mib', 'handles']}
        r.update(samples=len(samples), seconds=end, cpu_ms=delta, cpu_pct=100 * delta / (wall * cores),
                 ws_high=max(float(x['ws_mib']) for x in samples),
                 private_high=max(float(x['private_mib']) for x in samples))
        if phase == 'cold-tray' and not previous:
            r['first_ms'] = float(first['process_ms'])
        if 'rendered' in last:
            for key in ['rendered', 'sent']:
                r[key] = int(last[key]) - int(first[key])
                r[key + '_s'] = r[key] / span
            for key in ['frame_p95_ms', 'ui_p95_ms']:
                r[key] = float(last[key])
        if video and phase == 'animation':
            for prefix, items in [('start', [x for x in samples if float(x['seconds']) < 10]),
                                  ('end', [x for x in samples if float(x['seconds']) >= end - 10])]:
                r[prefix] = {k: sample(items, k) for k in ['ws_mib', 'private_mib', 'handles']}
            r['all_connected'] = all(x['connected'] == 'true' for x in samples)
        results[phase] = r
        before = last
    return results


desktop = {}
per_run = {}
for engine in ENGINES:
    names = PHASES if engine == 'csharp' else RUST
    per_run[engine] = data = [phases(f'{engine}-{n}.csv', names) for n in [1, 2, 3]]
    desktop[engine] = {}
    for phase in names:
        v = [x[phase] for x in data]
        entry = {k: sample(v, k) for k in v[0]}
        for k in ['ws_mib', 'private_mib']:
            entry[k + '_range'] = [min(x[k] for x in v), max(x[k] for x in v)]
        desktop[engine][phase] = entry


def reduction(a, b):
    return 100 * (1 - b / a)


change = {p: {k: reduction(desktop['csharp'][p][k], desktop['rust'][p][k])
              for k in ['ws_mib', 'private_mib', 'handles']} for p in PHASES}
frames = rows('frames.csv')
pixels = rows('pixels.csv')
bench = {}
for key in THEMES:
    group = [f for f in frames if f['theme'] == key + '-320x240']
    require(len({x['sha256'] for x in group}) == 1, 'theme mismatch ' + key)
    item = {}
    for engine in ENGINES:
        series = sorted([x for x in group if x['engine'] == engine], key=lambda x: int(x['round']))
        require([int(x['round']) for x in series] == list(range(1, manifest['rounds'] + 1)), 'missing round')
        require(all(int(x['frames']) == manifest['frames'] and int(x['warmup']) == manifest['warmup'] and
                    int(x['packet_bytes']) == 154112 for x in series), 'bad frames')
        item[engine] = {k: sample(series, k) for k in ['mean_ms', 'p95_ms']}
        item[engine]['means'] = [float(x['mean_ms']) for x in series]
    for k in ['mean_ms', 'p95_ms']:
        item[k + '_pct'] = reduction(item['csharp'][k], item['rust'][k])
    px, = [x for x in pixels if x['theme'] == group[0]['theme']]
    item['mae'] = float(px['mae'])
    item['changed_pct'] = int(px['changed']) * 100 / int(px['pixels'])
    item['over16_pct'] = int(px['over16']) * 100 / int(px['pixels'])
    item['equal'] = px['equal'].lower() == 'true'
    bench[key] = item


sensors = {}
for engine in ENGINES:
    inv = read(engine + '-ids.json')
    ids = set(inv['ids'])
    available = set(inv['available'])
    require(available <= ids, 'unknown IDs')
    sensors[engine] = dict(total=len(ids), available=len(available), lhm=sum(i.startswith('lhm.') for i in ids),
        nonfps=sum(not i.startswith('fps.') for i in ids), read=sum(not i.startswith('fps.') for i in available),
        disk_io=sum(bool(re.fullmatch(r'disk\.[a-z]\.(busy|queue|(read|write)\.(mib|ms|iops))', i)) for i in available))
for key in ['ids', 'available']:
    common = set(read('rust-ids.json')[key]) & set(read('csharp-ids.json')[key])
    sensors[key] = sorted(x for x in common if not x.startswith('fps.'))
inv = read('rust-ids.json')
bindings = package['migration']['bindings']
sensors['missing'] = [s for s in bindings if s not in ['time', 'date'] and s not in inv['available']]
sensors['unknown'] = [s for s in bindings if s not in ['time', 'date'] and s not in inv['ids']]
tests = (DATA / 'tests.txt').read_text(encoding='utf-8-sig')
checks = rows('migration-check.csv')
require(len(checks) == package['migration']['total'] and all(int(x['bytes']) == 154112 and x['success'] == 'True' for x in checks), 'migration check failed')
reference = read('reference-package.json')
require(reference['version'] == manifest['legacy'], 'wrong reference archive')
result = dict(desktop=desktop, runs=per_run, reductions=change, frames=bench, sensors=sensors,
              previous=phases('rust-v110.csv', RUST, previous=True), video=phases('video.csv', RUST, video=True)['animation'],
              package=package, reference=reference, env=env, manifest=manifest,
              tests=sum(map(int, re.findall(r'(\d+) passed', tests))))
(BASE / 'summary.json').write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
for k in PHASES:
    print(k, *[[round(desktop[e][k][v], 3) for v in ['ws_mib', 'private_mib', 'handles', 'cpu_pct']] for e in ENGINES],
          [round(x, 1) for x in change[k].values()])
for k in THEMES:
    print(k, *[[round(bench[k][e][v], 5) for v in ['mean_ms', 'p95_ms']] for e in ENGINES], round(bench[k]['mean_ms_pct'], 1))
print('video', result['video'])
print('sensors', sensors)
print('tests', result['tests'])
