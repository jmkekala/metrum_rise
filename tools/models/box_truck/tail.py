# SPDX-License-Identifier: GPL-3.0-or-later
# TAIL: underrun beam, lamp clusters, plate, step (run by truck.py)
U = Part("underrun")

# beam across the back, hung from the frame
U.ext([(3.707, .408), (3.846, .408), (3.846, .548), (3.707, .548)], "x",
      -1.150, 1.150, frame_m, .014, 2)
for g in (1, -1):
    U.box((g * 1.148, 3.701, .402), (g * 1.182, 3.852, .554), black, .014, 2)
    U.box((g * .355, 3.62, .430), (g * .420, 3.72, .800), frame_m, .008, 1)
    U.bar((g * .388, 3.30, .80), (g * .388, 3.66, .47), .05, .035,
          frame_m, .006, 1)
    for z in (.62, .72):
        U.bolt((g * .420, 3.67, z), (g, 0, 0), .014, galv, .010)
    for y0, y1 in ((.46, .72), (.76, 1.02)):       # red and white boards
        U.box((g * y0, 3.8455, .440), (g * y1, 3.8475, .516), yel, 0)

# ---------- one cluster each side: tub, cells, a clear cover over all
CELLS = ((1.080, 1.160), (.960, 1.076), (.872, .956), (.780, .868))
LAMP_Z0, LAMP_Z1 = .572, .718
for g in (1, -1):
    U.panel([rr(.766, .555, 1.174, .735, .022, 4),
             rr(.776, .565, 1.164, .725, .016, 4)],
            lambda a, b, d, g=g: V((g * a, 3.884 + d, b)), black, .100,
            flip=g > 0)
    U.box((g * .770, 3.780, .558), (g * 1.170, 3.800, .732), black, .006, 1)
    U.box((g * .72, 3.70, .60), (g * 1.10, 3.785, .69), frame_m, .008, 1)
    U.bar((g * .42, 3.70, .66), (g * .78, 3.74, .645), .05, .04,
          frame_m, .005, 1)
    U.tube([(g * .80, 3.79, .60), (g * .70, 3.70, .56), (g * .52, 3.60, .66),
            (g * .40, 3.45, .90)], .009, hose, 8, 5)
    materials = (AMB[0 if g > 0 else 1], tag(lred, 3),
                 tag(lred, 11) if g > 0 else reflex, tag(lwhite, 6))
    for (x0, x1), m in zip(CELLS, materials):
        # a reflector dish with the coloured lens in front of it
        U.box((g * x0, 3.800, LAMP_Z0), (g * x1, 3.838, LAMP_Z1), bowl,
              .003, 1)
        U.ext(rr(x0 + .003, LAMP_Z0 + .002, x1 - .003, LAMP_Z1 - .002,
                 .010, 3), "y", 3.838, 3.870, m, .005, 2, side(g))
        for k in range(1, 7):                      # ribs moulded in the lens
            z = LAMP_Z0 + (LAMP_Z1 - LAMP_Z0) * k / 7
            U.box((g * (x0 + .010), 3.868, z - .0025),
                  (g * (x1 - .010), 3.8725, z + .0025), m, 0)
    for x in (.784, 1.156):
        for z in (.572, .718):
            U.cyl((g * x, 3.874, z), (g * x, 3.8835, z), .005, galv, 8)
    # round reflector on the beam's end
    U.cyl((g * 1.085, 3.846, .478), (g * 1.085, 3.853, .478), .040, black, 20)
    U.cyl((g * 1.085, 3.852, .478), (g * 1.085, 3.857, .478), .034, reflex,
          20)

COVER = Part("glass_tail")
for g in (1, -1):
    COVER.panel([rr(.777, .566, 1.163, .724, .015, 4)],
                lambda a, b, d, g=g: V((g * a, 3.8805 + d, b)), clear, .003,
                flip=g > 0)
COVER.done()

# ---------- number plate and its two lamps
plate(U, (0, 3.860, .478), (0, 1, 0))
for x in (-.19, .19):
    U.box((x - .035, 3.842, .548), (x + .035, 3.890, .572), black, .006, 1)
    U.box((x - .026, 3.856, .5455), (x + .026, 3.884, .550), whitep,
          .001, 1)

# ---------- folding step under the sill, right-hand side
for x in (-.78, -.42):
    U.box((x - .014, 3.80, .70), (x + .014, 3.845, 1.150), galv, .004, 1)
U.box((-.79, 3.795, .690), (-.41, 3.900, .716), galv, .004, 1)
for i in range(8):
    U.box((-.77 + i * .046, 3.805, .7155), (-.745 + i * .046, 3.890, .7195),
          galv, .001, 1)
U.box((-.42, 3.80, 1.085), (-.78, 3.835, 1.115), galv, .004, 1)
U.done()
