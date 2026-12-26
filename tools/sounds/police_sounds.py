#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthesizes the police officer's shouts: a small formant voice that speaks Finnish very low.

    python3 tools/sounds/police_sounds.py godot/assets/sounds/world/police_shout

Needs numpy and scipy. No recording is read. A line is groups of `pitch/sound+ms/...`; `_` is a pause.
"""
import sys
from pathlib import Path
import numpy as np
from scipy import signal
from scipy.io import wavfile

R = 48000
# Unscaled resonances and relative levels in dB.
phones = {
 'a': (760,1250,2520,0,-4,-12), 'ä':(700,1740,2550,0,-5,-11),
 'e': (485,1960,2600,0,-6,-12), 'i':(280,2260,3100,0,-7,-13),
 'o': (480,870,2480,0,-5,-16), 'u':(310,720,2350,0,-8,-20),
 'y': (290,1710,2180,0,-7,-10), 'j':(245,2380,3100,-4,-8,-15),
 'l': (355,1270,2770,-3,-10,-14), 'n':(245,1850,2650,-3,-18,-24),
 'm': (240,960,2320,-5,-19,-22), 'v':(300,1060,2430,-6,-14,-20),
 'r': (420,1450,2250,-3,-8,-13)
}
loci = {'p':(350,800,2300),'t':(330,1770,2800),'d':(330,1770,2800),
        'k':(345,1510,1940),'s':(350,1800,2750)}

def rms(x):
    return np.sqrt(np.mean(x*x)+1e-14)

def noise(rng,n,lo,hi):
    x=signal.sosfilt(signal.butter(2,[lo,hi],fs=R,btype='band',output='sos'),rng.normal(size=n))
    return x/rms(x)

def speak(score,seed,higher=1.0):
    """`higher` scales the resonances: 1 is the officer, a smaller head is above it."""
    rng=np.random.default_rng(seed)
    parts=[]
    for group in score.split():
        hz,*tokens=group.split('/')
        for token in tokens:
            parts.append((token[0],int(token[1:])*48,int(hz)))
    size=sum(n for _,n,_ in parts)
    f=np.zeros((size,3))
    amp=np.zeros_like(f)
    pitch=np.zeros(size)
    direct=np.zeros(size)
    breath=np.zeros(size)
    pos=0
    for i,(p,n,hz) in enumerate(parts):
        sl=slice(pos,pos+n)
        pitch[sl]=hz
        env=signal.windows.tukey(n,min(1,600/n))
        nxt=parts[i+1][0] if i+1<len(parts) else '_'
        if p in phones or p=='h':
            spec=phones[nxt if p=='h' else p]
            f[sl]=spec[:3]
            amp[sl]=10**(np.array(spec[3:])/20)
            if p=='h':
                breath[sl]=env
                direct[sl]=.29*env*noise(rng,n,650,3650)
            if p=='r':
                amp[sl]*=(.08+.92*(np.cos(2*np.pi*27*np.arange(n)/R)>-.2))[:,None]
            if p=='v':
                direct[sl]=.14*env*noise(rng,n,900,4500)
        elif p=='s':
            f[sl]=loci[p]
            direct[sl]=.38*env*noise(rng,n,3600,7900)
        elif p in loci:
            f[sl]=loci[p]
            lo,hi,level={'k':(1050,2650,.80),'p':(310,1500,.36),
                         't':(3300,7500,.69),'d':(2400,5200,.34)}[p]
            b=min(n,48*(29 if p=='k' else 19))
            burst=noise(rng,b,lo,hi)*np.exp(-np.arange(b)/(.36*b))
            direct[pos+n-b:pos+n]=level*burst*signal.windows.tukey(b,.16)
            if p=='d':
                amp[sl,0]=.23
        else:
            assert p=='_'
            f[sl]=f[pos-1] if pos else phones['a'][:3]
        pos+=n

    # Smooth articulator motion across boundaries while retaining stop closures.
    def smooth(x,ms):
        w=np.hanning(48*ms+1)
        return signal.fftconvolve(np.pad(x,((len(w)//2,)*2,(0,0)),mode='edge'),
                                  (w/w.sum())[:,None],mode='valid')
    f=.83*higher*smooth(f,76)
    amp=smooth(amp,14)
    phase=np.cumsum(pitch/R)
    pulse=np.diff(np.floor(phase),prepend=0)*np.sqrt(R/pitch)
    source=pulse*(breath==0)+rng.normal(size=size)*(.035+.67*breath)
    x=direct.copy()
    # Complex single-pole resonators with continuously changing centre frequency.
    for j,bw in enumerate((85,115,155)):
        radius=np.exp(-np.pi*bw/R)
        angle=np.cumsum(2*np.pi*f[:,j]/R)
        osc=np.exp(1j*angle)
        z=signal.lfilter([np.sqrt(2*(1-radius**2))],[1,-radius],source*osc.conj())
        x+=amp[:,j]*(osc*z).imag
    return x*signal.windows.tukey(size,960/size)

lines={
 'hop_1':'72/h83/o117/p85/_40 59/h76/o110/p90',
 'hop_2':'68/h70/o100/p81/_48 72/h68/o100/p84/_48 57/h76/o123/p90',
 'hei_1':'72/h108/e154 61/i119',
 'no_niin_1':'65/n76/o116/_63 71/n87/i190 56/n94',
 'liikkeelle_1':'72/l79/i170/k154 64/e174/l137 59/e83/_58 71/s118/i171/t83 57/ä131',
 'kotiin_1':'72/k69/o109/t89 61/i174/n89/_60 70/s120/i172/t83 56/ä134',
 'virallinen_1':'72/k68/o110/t86 59/i172/n76/_137 68/o112/l73/k145 62/a175/_56 70/h94/y124/v92 56/ä141',
 'oleskelu_1':'72/o110 64/l65/e94/s102 67/k85/e91 60/l67/u100/_54 72/j67/a102/t79/k90 61/u177/_60 70/k72/o102 63/t74/o92 56/n66/a134'
}
def render(lines,out,higher=1.0):
    for seed,(key,score) in enumerate(lines.items()):
        x=speak(score,seed,higher)
        x=np.pad(x,(240,720))
        x/=np.max(abs(x))
        # Smoothly round the pulse peaks to match crest factors.
        low,high=0.,10.
        for _ in range(22):
            drive=(low+high)/2
            y=np.tanh(drive*x)/np.tanh(drive)
            if rms(y)<.25:
                low=drive
            else:
                high=drive
        pcm=np.rint(y*32768*10**(-3/20)).astype(np.int16)
        assert len(pcm)<=2.2*R and max(abs(pcm))==23198
        print(key,len(pcm)/R,round(20*np.log10(rms(pcm/32768)),2))
        wavfile.write(out/(key+'.wav'),R,pcm)

if __name__=='__main__':
    render(lines,Path(sys.argv[1]))
