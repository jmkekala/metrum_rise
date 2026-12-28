# SPDX-License-Identifier: GPL-3.0-or-later
# REAR LOADER: tailgate, hopper, packer and bin lift (run by truck.py)
# Origins for whoever moves them: the tailgate swings about HINGE, the lift about PIVOT.
HINGE, PIVOT = (2.36, 3.46), (3.80, 1.38)
IN, OUT = 1.095, 1.145                                   # faces of the side plates


import kit


def curve(points, n=5):
    return [(p.x, p.y) for p in kit.spline([(*p, 0) for p in points], n)]


BELLY = curve([(2.44, 1.02), (2.66, .80), (2.98, .69), (3.34, .70), (3.60, .86),
               (3.73, 1.10), (3.765, 1.38)])
SLOPE = lambda z: 3.58 - (z - 1.66) * (3.58 - 3.03) / (3.40 - 1.66)   # the plate's rear edge

A = Part("tailgate")
PLATE = [(2.36, 1.02)] + BELLY + [(3.735, 1.45), (3.66, 1.54), (3.59, 1.63), (SLOPE(3.40), 3.40),
                                  (2.95, 3.49), (2.36, 3.49)]
for g in (1, -1):
    A.ext(PLATE, "x", g * IN, g * OUT, green, .008, 2, ang=40)
    A.ext([(2.60, 1.00)] + [(y - .02 if y > 3.2 else y, z + .03) for y, z in BELLY[4:]] + [(3.60, 1.50), (3.50, 1.68),
          (SLOPE(2.66) - .06, 2.66), (2.60, 2.66)], "x", g * (IN - .006), g * (IN + .01), worn, 0)
    # frame of box sections on the outside
    A.bar((g * 1.185, 3.50, 1.70), (g * 1.185, SLOPE(3.34) - .07, 3.34), .085, .11, green, .012, 2, up=(0, 1, 0))
    A.box((g * OUT, 2.365, 1.05), (g * 1.235, 2.47, 3.46), green, .012, 2)
    A.bar((g * 1.180, 2.46, 1.62), (g * 1.180, 3.50, 1.62), .075, .10, green, .010, 2)
    A.bar((g * 1.180, 2.46, 2.52), (g * 1.180, 3.22, 2.52), .075, .08, green, .010, 2)
    A.bar((g * 1.175, 2.50, 1.66), (g * 1.175, 3.20, 2.48), .06, .07, green, .010, 2)
    A.bar((g * 1.175, 2.50, 1.10), (g * 1.175, 3.45, 1.58), .06, .07, green, .010, 2)
    # hinge at the roof and the cylinder that lifts the tailgate
    A.box((g * 1.00, 2.20, 3.44), (g * 1.10, 2.52, 3.56), green, .015, 2)
    A.cyl((g * .97, HINGE[0], 3.51), (g * 1.13, HINGE[0], 3.51), .035, galv, 18)
    lo, hi = V((g * 1.215, 2.74, 1.48)), V((g * 1.215, 2.56, 3.30))
    mid = lo.lerp(hi, .58)
    A.cyl(lo, mid, .042, green, 20)
    A.cyl(mid - (hi - lo).normalized() * .03, mid + (hi - lo).normalized() * .02, .048, black, 20)
    A.cyl(mid, hi, .024, chrome, 16)
    for q in (lo, hi):
        A.cyl((g * 1.15, q.y, q.z), (g * 1.262, q.y, q.z), .034, galv, 16)
    # hoses down the plate
    for k in range(3):
        d = k * .032
        A.tube([(g * 1.165, 2.42, 3.30 - d), (g * 1.215, 2.90 - d, 3.12 - d), (g * 1.225, 3.06 - d, 2.70),
                (g * 1.225, 3.24 - d, 2.05), (g * 1.215, 3.33 - d, 1.80), (g * 1.170, 3.37 - d, 1.64)],
               .0125, hose, 8, 5)
    A.box((g * OUT, 3.02, 2.66), (g * 1.245, 3.16, 2.74), galv, .006, 1)
    # buttons by the hopper: green, black, white and a red mushroom
    A.box((g * OUT, 3.28, 1.80), (g * 1.255, 3.46, 2.16), black, .014, 2)
    for k, m in enumerate((mat("button_green", (30, 120, 60), .4), whitep, yel)):
        A.cyl((g * 1.253, 3.37, 1.89 + k * .065), (g * 1.266, 3.37, 1.89 + k * .065), .017, m, 14)
    A.turn([(0, .016), (.010, .016), (.012, .030), (.022, .030), (.026, .022), (.027, 0)],
           (g * 1.250, 3.37, 2.10), (g, 0, 0), redm, 18)
    # reflectors in red and white down the rear edge
    for k in range(6):
        z0, z1 = 1.72 + k * .265, 1.72 + k * .265 + .255
        A.bar((g * 1.120, SLOPE(z0) + .006, z0), (g * 1.120, SLOPE(z1) + .006, z1), .044, .004,
              whitep if k % 2 else redm, 0, 1, up=(0, 1, 0))
    # grab handle, work lamp, high tail lamp
    A.tube([(g * 1.15, 3.60, 1.20), (g * 1.215, 3.61, 1.21), (g * 1.215, 3.63, 1.46), (g * 1.15, 3.62, 1.47)],
           .012, yel, 10, 3)
    A.box((g * .955, 3.055, 3.375), (g * 1.085, 3.115, 3.475), black, .010, 2)
    A.ext(rr(g * 1.02 - .053, 3.387, g * 1.02 + .053, 3.463, .012, 4), "y", 3.113, 3.121, tag(lred, MARK), .002, 1)
    # what the lift hangs from
    A.box((g * .985, 3.72, 1.30), (g * 1.085, 3.835, 1.455), frame_m, .012, 2)

# belly, its floor and the lip
shell = BELLY + [(y - .028 * (1 if y > 3.0 else -.3), z + .030) for y, z in reversed(BELLY)]
A.ext(shell, "x", -1.10, 1.10, green, 0)
lift_in = [(y - .034, z + .036) for y, z in BELLY]
A.ext(lift_in + [(y - .006, z + .006) for y, z in reversed(lift_in)], "x", -1.094, 1.094, worn, 0)
A.box((-1.095, 3.69, 1.365), (1.095, 3.785, 1.425), galv, .012, 2)
A.box((-1.02, 3.762, 1.20), (1.02, 3.775, 1.33), green, .003, 1)
for k in range(7):                                       # stiffeners under the belly
    x = -.96 + k * .32
    A.ext([(y + (.028 if y > 3.0 else 0), z - .028) for y, z in BELLY[3:-3]] + list(reversed(BELLY[3:-3])),
          "x", x - .018, x + .018, green, 0)
# hood over the opening
HOOD = [(2.36, 3.485), (2.92, 3.485), (SLOPE(3.40) - .01, 3.40), (SLOPE(2.80) - .01, 2.80), (SLOPE(2.70) - .06, 2.70),
        (2.99, 2.70), (2.90, 3.12), (2.36, 3.20)]
A.ext(HOOD, "x", -1.10, 1.10, green, .012, 2, ang=35)
n = V((0, 3.40 - 2.80, SLOPE(2.80) - SLOPE(3.40))).normalized()
along = V((0, SLOPE(3.40) - SLOPE(2.80), .60)).normalized()
sign = frame((0, SLOPE(3.10) - .008, 3.10), (-1, 0, 0), along)
A.ext(rr(-.42, -.075, .42, .075, .012, 3), "z", 0, .004, yel, .001, 1, sign)
for k in range(4):                                       # hazard bars on it
    A.ext([(-.36 + k * .20, -.074), (-.27 + k * .20, -.074), (-.21 + k * .20, .074), (-.30 + k * .20, .074)],
          "z", .0035, .0050, redm, 0, 1, sign)
for x in (-.72, .72):                                    # lamps that light the hopper
    A.box((x - .075, 3.12, 2.640), (x + .075, 3.21, 2.705), black, .010, 2)
    A.box((x - .062, 3.13, 2.635), (x + .062, 3.20, 2.645), tag(lwhite, 9), .002, 1)
A.box((-.035, SLOPE(2.86) - .02, 2.83), (.035, SLOPE(2.86) + .055, 2.89), black, .010, 2)     # camera
beacon(A, .80, 2.70, 3.485)
A.box((-1.095, 2.37, 1.05), (1.095, 2.40, 3.20), grime, 0)
# roller across the opening that bins are tipped against
ROLL = (3.47, 2.62)
A.cyl((-1.06, *ROLL), (1.06, *ROLL), .042, black, 20)
for g in (1, -1):
    A.bar((g * 1.075, SLOPE(2.98) - .05, 2.98), (g * 1.075, *ROLL), .03, .075, green, .008, 2)
    A.cyl((g * 1.05, *ROLL), (g * 1.10, *ROLL), .052, galv, 18)
A.done()

# ---------- packer: the plate that slides and the blade that sweeps the hopper
K = Part("packer_slide")
S0, S1 = V((0, 2.66, 3.14)), V((0, 3.02, 1.86))
K.bar(S0, S1, 2.15, .05, worn, .008, 2, up=(0, 1, 0))
w = (S1 - S0).normalized()
face = V((0, -w.z, w.y))
face = face if face.y > 0 else -face
for x in (-.98, -.32, .32, .98):
    K.bar(S0 + V((x, 0, 0)) + face * .045, S1 + V((x, 0, 0)) + face * .045, .06, .05, green, .008, 2, up=(0, 1, 0))
for x in (-.66, .66):
    a, b = S0 + V((x, 0, 0)) + face * .12, S1 + V((x, 0, 0)) + face * .10
    c = a.lerp(b, .66)
    K.cyl(a, c, .062, green, 22)
    K.cyl(c - w * .04, c + w * .015, .070, black, 22)
    K.cyl(c, b, .034, chrome, 16)
    K.box((x - .07, b.y - .08, b.z - .05), (x + .07, b.y + .05, b.z + .05), iron, .012, 2)
K.done()

D = Part("packer_blade")
BLADE = curve([(2.98, 1.88), (3.09, 1.90), (3.20, 1.66), (3.31, 1.36), (3.37, 1.08), (3.36, .93)], 4) + \
    curve([(3.32, .92), (3.29, 1.08), (3.22, 1.34), (3.10, 1.62), (2.98, 1.80)], 4)
D.ext(BLADE, "x", -1.075, 1.075, worn, 0)
for x in (-1.0, -.5, 0, .5, 1.0):
    D.ext(curve([(3.09, 1.88), (3.24, 1.68), (3.36, 1.36), (3.405, 1.10)], 4) +
          curve([(3.36, 1.10), (3.31, 1.34), (3.20, 1.64), (3.08, 1.86)], 4), "x", x - .022, x + .022, green, 0)
D.box((-1.075, 3.318, .895), (1.075, 3.372, .985), galv, .006, 1)
D.cyl((-1.08, 3.02, 1.86), (1.08, 3.02, 1.86), .048, iron, 20)
D.done()

# ---------- the lift: turns about PIVOT, teeth catch under a bin's rim
E = Part("lifter")
E.cyl((-.985, *PIVOT), (.985, *PIVOT), .050, frame_m, 24)
for g in (1, -1):
    E.cyl((g * .90, *PIVOT), (g * .98, *PIVOT), .070, galv, 24)
for x in (-.78, -.26, .26, .78):
    E.ext([(3.77, 1.42), (3.85, 1.42), (3.905, 1.30), (3.935, 1.05), (3.935, .80), (3.905, .80), (3.88, 1.04), (3.83, 1.26)],
          "x", x - .030, x + .030, green, .008, 2)
E.box((-.92, 3.918, .775), (.92, 3.942, .985), green, .006, 2)
E.box((-.92, 3.940, .775), (.92, 3.972, .835), hose, .010, 2)       # rubber the bins rest against
E.box((-.92, 3.930, .905), (.92, 3.962, .985), galv, .006, 1)
for k in range(10):
    x = -.855 + k * .19
    E.ext([(3.955, .925), (3.990, .955), (4.008, 1.020), (4.000, 1.034), (3.985, 1.034), (3.955, 1.000)],
          "x", x - .036, x + .036, galv, .005, 1)
for k in range(8):
    E.box((-.92 + k * .23 + .004, 3.9415, .845), (-.92 + k * .23 + .226, 3.9432, .893), whitep if k % 2 else redm, 0)
E.done()
