# SPDX-License-Identifier: GPL-3.0-or-later
# COMPACTOR BODY: shell, posts, rails, hatch, hydraulics behind the cab (run by truck.py)
green = mat("body_green", (40, 80, 52), .40)
worn = mat("steel_worn", (112, 112, 104), .5, .45)
grime = mat("steel_grime", (72, 68, 58), .8, .15)
redm = mat("reflect_red", (168, 22, 20), .35)
BY0, BY1 = -1.95, 2.34

HALF = [(0, 3.500), (.55, 3.497), (.92, 3.484), (1.10, 3.445), (1.200, 3.350),
        (1.236, 3.20), (1.252, 2.90), (1.258, 2.30), (1.252, 1.72),
        (1.238, 1.36), (1.205, 1.20), (1.15, 1.13)]


def section(d=0.0):
    """The body's outline across, grown by d."""
    pts = [(p.x, p.y) for p in spline2(HALF)]
    loop = pts + [(-x, z) for x, z in reversed(pts) if x > 1e-6]
    return grow(loop, d) if d else loop


def spline2(points, n=4):
    P = [V((*p, 0)) for p in points]
    P = [V((-P[1].x, P[1].y, 0))] + P + [P[-1] * 2 - P[-2]]
    out = []
    for i in range(1, len(P) - 2):
        a, b, c, d = P[i - 1:i + 3]
        for j in range(n):
            t = j / n
            out.append(.5 * ((2 * b) + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t
                             + (-a + 3 * b - 3 * c + d) * t ** 3))
    return out + [P[-2]]


B = Part("body")
B.ext(section(), "y", BY0, BY1, green, 0)
for y0, y1, d in ((BY0 - .01, BY0 + .13, .014), (BY1 - .13, BY1 + .012, .014)):
    B.ext(section(d), "y", y0, y1, green, .006, 2, ang=50)
for x in (-.45, .45):                                   # roof runners
    B.box((x - .03, BY0 + .13, 3.480), (x + .03, BY1 - .13, 3.522), green, .008, 1)
for g in (1, -1):
    # sill rail, amber lamps, yellow contour tape
    B.box((g * 1.10, BY0, 1.085), (g * 1.262, BY1, 1.215), alup, .010, 2)
    for y in (-1.55, .30, 1.90):
        B.box((g * 1.258, y - .062, 1.115), (g * 1.2660, y + .062, 1.183), black, .002, 1)
        B.ext(rr(y - .050, 1.121, y + .050, 1.177, .012, 4), "x", g * 1.2640, g * 1.2690,
              tag(amber, MARK), .0015, 1)
    y = BY0 + .12
    while y < BY1 - .3:
        if all(abs(y + .14 - q) > .22 for q in (-1.55, .30, 1.90)):
            B.box((g * 1.2615, y, 1.126), (g * 1.2632, y + .28, 1.172), yel, 0)
        y += .36
    # name
    B.text("JÄTKÄ", .74, frame((g * 1.2595, .42, 2.33), (0, g, 0), UP), whitep, .010, .0012, 1, 1.04)

# inspection hatch low on the left, as wide as a shoulder
HX = 1.2585
B.ext(rr(-1.74, 1.42, -1.16, 2.28, .05, 4), "x", HX - .03, HX + .002, seal, .001, 1)
B.ext(rr(-1.728, 1.432, -1.172, 2.268, .045, 4), "x", HX - .03, HX + .0095, green, .004, 2)
for z in (1.58, 2.12):
    B.box((HX, -1.775, z - .035), (HX + .015, -1.690, z + .035), galv, .004, 1)
    B.cyl((HX + .010, -1.737, z - .045), (HX + .010, -1.737, z + .045), .011, galv, 12)
    B.box((HX + .006, -1.235, z - .022), (HX + .018, -1.150, z + .022), black, .004, 1)
B.done()

# ---------- in the gap: oil tank, valve block, a bundle of hoses over the top
Q = Part("hydraulics")
Q.box((-.98, -2.115, 1.16), (-.30, -1.975, 2.35), black, .025, 2)
Q.cyl((-.62, -2.045, 2.34), (-.62, -2.045, 2.42), .055, galv, 18)
Q.box((.42, -2.110, 1.20), (1.02, -1.980, 1.95), iron, .012, 2)
for i in range(5):
    Q.box((.47 + i * .105, -2.125, 1.30), (.53 + i * .105, -2.100, 1.80), galv, .004, 1)
for i in range(7):
    x = .30 + i * .075
    Q.tube([(x, -2.040, 1.90), (x, -2.055, 2.75), (x, -2.050, 3.30), (x, -1.990, 3.555),
            (x, -1.860, 3.600), (x, -1.70, 3.540), (x, -1.62, 3.47)], .021, hose, 10, 5)
Q.box((.26, -2.075, 2.92), (.79, -2.010, 2.97), galv, .006, 1)
Q.box((.26, -1.76, 3.49), (.79, -1.60, 3.545), black, .010, 2)
Q.box((-1.02, -1.985, 1.10), (1.02, -1.955, 3.30), frame_m, .004, 1)


def beacon(part, x, y, z):
    part.cyl((x, y, z), (x, y, z + .035), .075, black, 24)
    part.turn([(0, .062), (.06, .060), (.105, .050), (.125, .028), (.130, 0)],
              (x, y, z + .034), (0, 0, 1), tag(amber, 13), 24)


beacon(Q, -.80, -1.80, 3.485)
Q.done()
