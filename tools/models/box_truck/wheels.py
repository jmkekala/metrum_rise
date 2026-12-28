# SPDX-License-Identifier: GPL-3.0-or-later
# WHEELS: four objects, the rear pair with twin tyres (run by truck.py)
PITCHES = 38


def tyre_shell(W, x0, half, g):
    """Side walls and the floor of the tread; the ribs stand on it."""
    wall = [(-half * .70, .292), (-half * .86, .300), (-half * .93, .330),
            (-half * 1.0, .405), (-half * .97, .465), (-half * .90, .492),
            (-half * .83, .500)]
    rows = [(x, r, wall_m) for x, r in wall[:-1]]
    rows.append((wall[-1][0], wall[-1][1], tyre))
    rows.append((-wall[-1][0], wall[-1][1], wall_m))
    rows += [(-x, r, wall_m) for x, r in reversed(wall[:-1])]
    W.turn(rows, (x0, 0, WR), (1, 0, 0), wall_m, 36)
    for x in (-1, 1):                              # raised ring on the wall
        W.turn([(x * half * .955, .352), (x * half * 1.012, .356),
                (x * half * 1.012, .362), (x * half * .97, .366)][::-x],
               (x0, 0, WR), (1, 0, 0), wall_m, 36)


def rib(W, x0, a, b, r=.52):
    W.turn([(a, .496), (a + .002, r - .003), (a + .006, r), (b - .006, r),
            (b - .002, r - .003), (b, .496)], (x0, 0, WR), (1, 0, 0),
           tyre, 52)


def blocks(W, x0, a, b, lean, shift):
    """A ring of separate tread blocks between two side positions."""
    index = W.mi(tyre)
    step_ = 2 * pi / PITCHES
    for k in range(PITCHES):
        t0 = (k + shift) * step_
        t1 = t0 + step_ * .82
        corners = []
        for r, trim in ((.496, 0), (.520, .0025)):
            for x, t, turn_ in ((a + trim, t0, 0), (b - trim, t0, lean),
                                (b - trim, t1, lean), (a + trim, t1, 0)):
                angle = t + turn_ * step_
                corners.append(W.bm.verts.new(
                    (x0 + x, r * math.cos(angle), WR + r * math.sin(angle))))
        faces = [(4, 5, 6, 7)] + [(i, (i + 1) % 4, 4 + (i + 1) % 4, 4 + i)
                                  for i in range(4)]
        centre = V((x0 + (a + b) / 2, 0, WR))
        for q in faces:
            f = W.bm.faces.new([corners[i] for i in q])
            f.material_index = index
            f.normal_update()
            mid = f.calc_center_median()
            block = sum((corners[i].co for i in range(8)), V((0, 0, 0))) / 8
            if f.normal.dot(mid - block) < 0:
                f.normal_flip()


def tread(W, x0, half, driven):
    h = half * .83
    if driven:
        blocks(W, x0, -h, -h * .42, .35, 0)
        blocks(W, x0, -h * .36, -h * .03, -.3, .5)
        blocks(W, x0, h * .03, h * .36, .3, 0)
        blocks(W, x0, h * .42, h, -.35, .5)
    else:
        edges = (-1, -.64, -.58, -.24, -.18, .18, .24, .58, .64, 1)
        for a, b in zip(edges[::2], edges[1::2]):
            rib(W, x0, a * h, b * h)


def disc(W, g, x0, dish, m):
    """Pressed steel disc with ten hand holes; dish is its depth outward."""
    n = 60
    prof = [(.285, 0), (.262, .10), (.205, .72), (.168, 1), (.080, 1)]
    index = W.mi(m)

    def at(r, share, k, back):
        a = 2 * pi * k / n
        return V((g * (x0 + dish * share - (.010 if back else 0)),
                  r * math.cos(a), WR + r * math.sin(a)))

    bm = bmesh.new()
    front_ = [[bm.verts.new(at(r, s, k, 0)) for k in range(n)]
              for r, s in prof]
    back_ = [[bm.verts.new(at(r, s, k, 1)) for k in range(n)]
             for r, s in prof]
    hole = {(1, k) for k in range(n) if k % 6 in (1, 2, 3)}
    for i in range(len(prof) - 1):
        for k in range(n):
            j = (k + 1) % n
            if (i, k) in hole:
                edges = [((i, k), (i, j)), ((i + 1, j), (i + 1, k))]
                if (i, (k - 1) % n) not in hole:
                    edges.append(((i + 1, k), (i, k)))
                if (i, j) not in hole:
                    edges.append(((i, j), (i + 1, j)))
                for (p, q), (r, s) in edges:
                    bm.faces.new([front_[p][q], front_[r][s],
                                  back_[r][s], back_[p][q]])
                continue
            bm.faces.new([front_[i][k], front_[i][j], front_[i + 1][j],
                          front_[i + 1][k]])
            bm.faces.new([back_[i][k], back_[i + 1][k], back_[i + 1][j],
                          back_[i][j]])
    for i in (0, len(prof) - 1):
        for k in range(n):
            j = (k + 1) % n
            bm.faces.new([front_[i][k], front_[i][j], back_[i][j],
                          back_[i][k]])
    for f in bm.faces:
        f.material_index = index
    W.take(bm)


def rim_barrel(W, x0, half):
    lip = half * .80
    rows = [(-lip, .306), (-lip - .008, .300), (-lip, .290),
            (-lip + .020, .286), (-lip + .035, .280), (lip - .035, .280),
            (lip - .020, .286), (lip, .290), (lip + .008, .300), (lip, .306),
            (lip - .014, .304), (-lip + .014, .304), (-lip, .306)]
    W.turn(rows[::-1], (x0, 0, WR), (1, 0, 0), rim, 44)


def wheel(name, g, y, track, twin):
    W = Part(name)
    W.M = Matrix.Translation((0, 0, 0))
    centres = (.1825, -.1825) if twin else (0,)
    half = .1375 if twin else .148
    for c in centres:
        x0 = g * (track + c)
        tyre_shell(W, x0, half, g)
        tread(W, x0, half, twin)
        rim_barrel(W, x0, half)
    if twin:
        face = track + .045
        disc(W, g, track + .185, -.140, rim)
        W.turn([(-.16, 0), (-.16, .19), (-.02, .19), (-.02, .168), (0, .168),
                (0, .098), (.075, .094), (.090, .084), (.095, .060),
                (.095, 0)], (g * (face - .004), 0, WR), (g, 0, 0), iron, 28)
        for k in range(8):
            a = 2 * pi * (k + .5) / 8
            W.bolt((g * (face + .088), .074 * math.cos(a),
                    WR + .074 * math.sin(a)), (g, 0, 0), .009, galv, .008)
    else:
        face = track + .128
        disc(W, g, track + .040, .088, rim)
        W.turn([(-.24, 0), (-.24, .20), (-.14, .20), (-.12, .110),
                (0, .092), (.022, .088), (.032, .076), (.034, 0)],
               (g * (face - .002), 0, WR), (g, 0, 0), iron, 28)
        W.cyl((g * (face + .030), 0, WR), (g * (face + .038), 0, WR), .045,
              galv, 20)
    for k in range(10):                            # nuts, studs, washers
        a = 2 * pi * k / 10
        q = V((g * face, .128 * math.cos(a), WR + .128 * math.sin(a)))
        out = V((g, 0, 0))
        W.turn([(-.002, .021), (.004, .021), (.004, 0)], q, out, galv, 10)
        W.bolt(q + out * .003, out, .0165, chrome, .020)
        W.turn([(.020, .009), (.032, .009), (.032, 0)], q, out, galv, 7)
    a = rad(72)                                    # the valve
    W.cyl((g * (face + .005), .235 * math.cos(a), WR + .235 * math.sin(a)),
          (g * (face + .050), .245 * math.cos(a), WR + .245 * math.sin(a)),
          .005, galv, 8)
    bmesh.ops.translate(W.bm, verts=W.bm.verts, vec=(0, y, 0))
    return W.done(35)


wheel("wheel_front_left", 1, FW, 1.025, False)
wheel("wheel_front_right", -1, FW, 1.025, False)
wheel("wheel_rear_left", 1, RW, .92, True)
wheel("wheel_rear_right", -1, RW, .92, True)
