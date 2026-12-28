# SPDX-License-Identifier: GPL-3.0-or-later
"""The work paint's picture: colour and roughness of the container's sides, back and roof with road dirt.
Run with python3 grime.py (numpy, Pillow). Regions are shared with sweeper.py (REG)."""
import os, math
import numpy as np
from PIL import Image, ImageDraw, ImageFilter
H = os.path.dirname(os.path.abspath(__file__)); S = 1024; rng = np.random.default_rng(5)
#      left, top, width, height (px), low a, low b, px per metre along a and b. Row 0 is the top (high b).
REG = {"side": (4, 4, 960, 436, -.04, .93, 440, 440), "back": (4, 446, 582, 436, -.66, .93, 440, 440), "top": (592, 446, 424, 436, -.66, -.04, 321, 200)}
lin = lambda c: np.where(np.asarray(c, float)/255 <= .04045, np.asarray(c, float)/255/12.92, ((np.asarray(c, float)/255+.055)/1.055)**2.4)
def noise(w, h, sx, sy):
    """0 to 1, soft, with grains of sx by sy pixels."""
    g = rng.random((max(2, int(h/sy)+3), max(2, int(w/sx)+3))).astype(np.float32); im = Image.fromarray(g).resize((int(g.shape[1]*sx), int(g.shape[0]*sy)), Image.BICUBIC); return np.clip(np.asarray(im)[:h, :w], 0, 1)
def fbm(w, h, s): return (noise(w, h, s, s)*.5+noise(w, h, s/2.3, s/2.3)*.3+noise(w, h, s/6, s/6)*.2)
sm = lambda a, b, x: (lambda t: t*t*(3-2*t))(np.clip((x-a)/(b-a), 0, 1))
ORANGE, DUST, GRIME = lin((230, 108, 14)), lin((146, 120, 82)), lin((52, 44, 36))
out = np.zeros((S, S, 3)); out[:] = ORANGE; ro = np.full((S, S), .36)
class Panel:
    def __init__(s, name):
        s.n = name; s.x, s.y, s.w, s.h, s.a0, s.b0, s.ka, s.kb = REG[name]; s.A = s.a0+(np.arange(s.w)+.5)/s.ka; s.B = s.b0+(s.h-np.arange(s.h)-.5)/s.kb
        s.A, s.B = np.meshgrid(s.A, s.B); s.dust = np.zeros((s.h, s.w)); s.grime = np.zeros((s.h, s.w)); s.clean = np.zeros((s.h, s.w)); s.f = fbm(s.w, s.h, 90); s.m = fbm(s.w, s.h, 18)
    def px(s, p): return ((p[0]-s.a0)*s.ka, s.h-(p[1]-s.b0)*s.kb)
    def run(s, a, b, ln, wd, k, to="grime"):
        """Dirty water run down from (a, b): thin, wandering, fading."""
        t = (b-s.B)/ln; wob = .004*np.sin(s.B*23+a*70)+.002*np.sin(s.B*61+a*31); w = wd*(1-.45*np.clip(t, 0, 1)); prof = np.exp(-((s.A-a-wob)/w)**2)
        fade = sm(-.02, .03, t)*(1-np.clip(t, 0, 1))**1.3; q = getattr(s, to); np.maximum(q, k*prof*fade*(.65+.5*s.m), out=q)
    def line(s, pts, wd, k, closed=True):
        """Dirt caught along an edge."""
        im = Image.new("L", (s.w, s.h)); ImageDraw.Draw(im).line([s.px(p) for p in list(pts)+([pts[0]] if closed else [])], fill=255, width=max(1, int(wd*s.ka))); g = np.asarray(im.filter(ImageFilter.GaussianBlur(wd*s.ka*.45)))/255.; s.grime = np.maximum(s.grime, k*g*sm(.25, .75, s.f*.6+s.m*.5))
    def blot(s, a, b, ra, rb, k, to="grime"): g = np.exp(-((s.A-a)/ra)**2-((s.B-b)/rb)**2)*(.5+.8*s.m)*k; q = getattr(s, to); np.maximum(q, g, out=q)
    def lay(s):
        d = np.clip(s.dust*(1-s.clean), 0, .8); g = np.clip(1.4*s.grime*(1-.6*s.clean), 0, .88); fade = .93+.12*s.f; c = ORANGE*fade[..., None]; c = c*(1-d[..., None])+DUST*d[..., None]; c = c*(1-g[..., None])+GRIME*g[..., None]
        sl = np.s_[s.y:s.y+s.h, s.x:s.x+s.w]; out[sl] = c; ro[sl] = np.clip(.34+.06*s.m+.55*np.maximum(d, g), 0, 1)
    def foot(s, k, hi=.075): s.grime = np.maximum(s.grime, k*np.exp(-np.clip(s.B-.94, 0, 9)/(hi*(.45+1.1*s.f)))*(.55+.6*s.m)); s.dust = np.maximum(s.dust, .55*np.exp(-np.clip(s.B-.94, 0, 9)/.17)*(.4+.9*s.f))
P = Panel("side"); P.dust += .05+.10*sm(.45, .8, P.f); P.foot(.62)
P.dust = np.maximum(P.dust, .50*np.exp(-((P.A-1.45)/.50)**2-((P.B-.93)/.26)**2)*(.45+.8*P.m))                                                # thrown up by the rear wheel
ST = [(.475, 1.00), (1.985, 1.00), (1.93, 1.84), (.372, 1.84)]; DL = [(.03, .985), (.345, .985), (.235, 1.80), (.03, 1.80)]
P.line(ST, .012, .55); P.line(DL, .010, .7); P.line([(.44, .94), (.302, 1.905)], .022, .7, False); P.line([(.405, .94), (.275, 1.865)], .02, .7, False); P.line([(2.045, .94), (2.045, 1.05), (1.975, 1.905)], .022, .6, False)
for z in (1.05, 1.70): c = .300-(z-1.05)*.12; [P.run(c+q, z-.012, .16, .006, .55) for q in (-.028, -.004, .020)]
for z in (1.05, 1.40, 1.74): P.run(.012, z-.02, .14, .007, .6); P.run(.034, z-.02, .10, .005, .5)
for a in np.linspace(.075, .215, 8): P.run(a, 1.125, rng.uniform(.06, .16), .005, rng.uniform(.3, .65))
P.blot(.145, 1.10, .09, .05, .40); [P.run(1.79+q, 1.195, .20+.1*abs(q), .007, .5) for q in (-.035, .0, .03)]; P.blot(1.86, .975, .07, .045, .6)
for _ in range(34): P.run(rng.uniform(.33, 1.98), rng.choice([1.835, 1.835, rng.uniform(1.2, 1.8)]), rng.uniform(.15, .60), rng.uniform(.003, .008), rng.uniform(.12, .34))
P.lay()
P = Panel("back"); z_ = lambda v: 1.05+v*.9966                                                                                          # the hatch drags its own dust along
P.dust += .10+.20*sm(.35, .8, P.f)+.16*np.clip((1.5-P.B)/.5, 0, 1); P.foot(.72, .085)
fr = [(-.555, z_(.115)), (.555, z_(.115)), (.555, z_(.735)), (-.555, z_(.735))]; P.line(fr, .016, .65); P.line([(-.525, z_(.145)), (.525, z_(.145))], .02, .6, False)
for u in (-.50, .36):
    P.blot(-u, z_(.125), .06, .075, .55)
    for q in (-.026, -.010, .012, .027): P.run(-u+q, z_(.075), .20, .006, .7)
for u in (-.40, .40):
    for q in (-.032, -.008, .018, .033): P.run(-u+q, z_(.61), rng.uniform(.12, .34), .006, rng.uniform(.45, .7))
for u in (-.16, .16): P.run(-u, z_(.225), .13, .007, .6)
P.blot(0, z_(.26), .20, .055, .75, "clean")                                                                                            # hands keep the handle's plate cleaner
for v in (.46, .245): [P.run(-.455+q, z_(v)-.012, .16, .006, .55) for q in (-.07, .07)]
P.blot(-.455, z_(.06), .10, .10, .55)
for _ in range(30): P.run(rng.uniform(-.60, .60), rng.choice([1.86, 1.76, rng.uniform(1.25, 1.8)]), rng.uniform(.15, .55), rng.uniform(.003, .008), rng.uniform(.14, .38))
P.lay()
P = Panel("top"); P.dust += .16+.38*sm(.35, .75, P.f)*(.6+.6*P.m); P.line([(-.645, .30), (.645, .30), (.645, 2.0), (-.645, 2.0)], .03, .5); P.blot(-.47, 1.3, .10, .9, .45); P.lay()
srgb = np.where(out <= .0031308, out*12.92, 1.055*np.clip(out, 0, 1)**(1/2.4)-.055); Image.fromarray((np.clip(srgb, 0, 1)*255+.5).astype(np.uint8)).save(H+"/work_albedo.png")
Image.fromarray(np.stack([np.full((S, S), 255), np.clip(ro, 0, 1)*255, np.zeros((S, S))], 2).astype(np.uint8)).save(H+"/work_orm.png")
