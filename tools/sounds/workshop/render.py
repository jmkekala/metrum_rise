"""Renders sound events from their Csound sources into the current folder.

From godot/assets/sounds or a sound workshop: python3 .../render.py ui/click, or --all.
"""
from pathlib import Path
import json
import math
import re
import subprocess as sp
import sys
import tempfile
import wave

ROOT = Path(__file__).resolve().parent
LOOP_SECONDS = {
    Path('world/car'): 12, Path('world/truck'): 12,
    Path('ambience/homes/near'): 17, Path('ambience/shops/near'): 19,
    Path('ambience/industry/near'): 23,
}
FOOTSTEP = Path('world/footstep')
EVENTS = [p.parent.relative_to(ROOT) for p in sorted(ROOT.rglob('*.csd'))
          if p.stem == p.parent.name]


def run(*args):
    p = sp.run(list(map(str, args)), stdout=sp.PIPE, stderr=sp.PIPE)
    if p.returncode:
        raise RuntimeError(p.stderr.decode())
    return p


def peak(f):
    log = run('ffmpeg', '-hide_banner', '-i', f, '-af', 'volumedetect',
              '-f', 'null', '-').stderr.decode()
    return float(re.search(r'max_volume: ([-.0-9]+)', log)[1])


def verify(f, event):
    ui = event.parts[0] == 'ui'
    # ffprobe reports pcm_s24le for both legacy PCM and WAVE_FORMAT_EXTENSIBLE.
    # Godot AudioStreamWAV.load_from_buffer rejects the latter (tag 0xfffe).
    header = f.read_bytes()[:44]
    if (header[12:22] != b'fmt \x10\x00\x00\x00\x01\x00'
            or header[36:40] != b'data'):
        raise ValueError(f'Expected a standard PCM WAV header: {f}')
    s = json.loads(run('ffprobe', '-v', 'error', '-show_streams',
                       '-of', 'json', f).stdout)['streams'][0]
    ch = 1 if event.parts[0] == 'world' else 2
    duration = float(s['duration'])
    low, high = (.030, .120) if ui else (.080, .600)
    if event == FOOTSTEP:
        low, high = .040, .100
    elif event in LOOP_SECONDS:
        low = high = LOOP_SECONDS[event]
    if (s['codec_name'], s['sample_rate'], s['channels']) != ('pcm_s24le', '48000', ch):
        raise ValueError(f'Bad format: {f}')
    data = run('ffmpeg', '-i', f, '-f', 'f32le', '-').stdout
    samples = memoryview(data).cast('f')
    level = peak(f)
    target = -10 if event in LOOP_SECONDS else -6
    if not (low <= duration <= high and abs(level-target) < .3):
        raise ValueError(f'Bad duration or peak: {f}')
    if event in LOOP_SECONDS:
        # A wrap must look like an ordinary adjacent sample, including at the
        # start of the blend. Check for noticeable level changes as well.
        delta = max(abs(samples[c-ch] - samples[c]) for c in range(ch))
        rms_diff = math.sqrt(sum((a-b)**2 for a,b in zip(samples, samples[ch:])) / len(samples))
        window = 24000 * ch
        levels = [10*math.log10(sum(x*x for x in samples[i:i+window])/window)
                  for i in range(0, len(samples), window)]
        spread = max(levels) - min(levels)
        print(f.name, duration, level, f'wrap {delta/rms_diff:.2f}x RMS step, range {spread:.2f} dB')
        if delta > 4*rms_diff or spread > 2:
            raise ValueError(f'Check loop seam or level: {f}')
    else:
        onset = next(j for j, x in enumerate(samples) if abs(x) > .003) // ch
        print(f.name, duration, level, onset, flush=True)
        if onset >= 96 or max(map(abs, samples[-ch:])) >= .001:
            raise ValueError(f'Bad onset or tail: {f}')


def render(event, tmp):
    src = ROOT/event/(event.name+'.csd')
    loop = event in LOOP_SECONDS
    count = 1 if loop else (8 if event == FOOTSTEP else 4)
    target = -10 if loop else -6
    for i in range(1, count+1):
        raw = tmp/'raw.wav'
        name = '_'.join(event.parts[1:])
        out = tmp/f'birch_{name}_{i}.wav'
        run('csound', '-d', '-m0', '--format=wav:float', f'--env:INCDIR={ROOT}', '-o', raw, f'--smacro:V={i}', src)
        if loop:
            # Each loop ends with a blend into the last part of the 2s preroll.
            trimmed = tmp/'loop.wav'
            run('ffmpeg', '-y', '-i', raw, '-af', 'atrim=start_sample=96000',
                '-c:a', 'pcm_f32le', trimmed)
            raw = trimmed
        db = peak(raw)
        if not -50 < db < -1:
            raise ValueError(f'{event} variant {i} raw level {db}')
        channels = 1 if event.parts[0] == 'world' else 2
        # Use FFmpeg for the samples only. Python wave writes format tag 1.
        pcm = run('ffmpeg', '-i', raw, '-af', f'volume={target-db}dB',
                  '-c:a', 'pcm_s24le', '-f', 's24le', '-').stdout
        with wave.open(str(out), 'wb') as wav:
            wav.setparams((channels, 3, 48000, 0, 'NONE', 'not compressed'))
            wav.writeframes(pcm)
        verify(out, event)
        yield out


if __name__ == '__main__':
    args = sys.argv[1:]
    events = EVENTS if args == ['--all'] else list(dict.fromkeys(map(Path, args)))
    if not events or any(e not in EVENTS for e in events):
        sys.exit('From the sounds folder: python3 .../render.py --all | ui/click ...')
    with tempfile.TemporaryDirectory(prefix='_tmp', dir='.') as tmp:
        staged = [(f, event) for event in events for f in render(event, Path(tmp))]
        for f, event in staged:
            event.mkdir(parents=True, exist_ok=True)
            f.replace(event/f.name)
