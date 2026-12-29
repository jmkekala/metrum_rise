# SPDX-License-Identifier: GPL-3.0-or-later
# ================================================= CARGO BOX (run by truck.py)
B = Part("box"); R = Part("box_rivets"); Y0, Y1 = -2.05, 3.95; X_o = 1.2625
# rails along the bottom and the roof: extrusions with grooves
low = [(1.18, 1.150), (1.258, 1.150), (X_o, 1.1545), (X_o, 1.196), (1.2585, 1.199), (1.2585, 1.203), (X_o, 1.206), (X_o, 1.266), (1.2585, 1.269), (1.2585, 1.273), (X_o, 1.276), (X_o, 1.313), (1.2590, 1.320), (1.245, 1.320), (1.245, 1.19), (1.18, 1.19)]
top = [(1.243, 3.580), (1.2590, 3.580), (X_o, 3.587), (X_o, 3.618), (1.2585, 3.621), (1.2585, 3.625), (X_o, 3.628), (X_o, 3.668), (1.2580, 3.684), (1.248, 3.694), (1.232, 3.6985), (1.150, 3.6985), (1.150, 3.688), (1.243, 3.66)]
JY = [-1.962+i*(3.852+1.962)/5 for i in range(6)]
for g in (1, -1):
    S_ = Matrix.Scale(-1, 4, (1, 0, 0)) if g < 0 else None
    B.ext(low, "y", Y0, 3.852, alup, 0, 1, S_); B.ext(top, "y", Y0, 3.852, alup, 0, 1, S_)
    B.ext([(1.235, -1.962), (1.235, -2.036), (1.20, -2.036), (1.20, -2.049), (1.246, -2.049), (1.258, -2.045), (X_o, -2.034), (X_o, -1.962)], "z", 1.320, 3.580, alup, 0, 1, S_)              # front corner post
    for a, b in zip(JY, JY[1:]): B.box((g*1.235, a, 1.298), (g*1.2530, b, 3.588), paint, .002, 1)                     # sandwich panels
    for y in JY[1:-1]: B.box((g*1.250, y-.032, 1.321), (g*1.2560, y+.032, 3.579), paint, .0022, 1); [R.rivet((g*1.2560, y+q, 1.37+k*.1355), (g, 0, 0), .0062, alup) for q in (-.020, .020) for k in range(17)]
    for y in (-1.945, 3.835): B.box((g*1.250, y-.016, 1.321), (g*1.2555, y+.016, 3.579), alup, .002, 1); [R.rivet((g*1.2555, y, 1.37+k*.1355), (g, 0, 0), .0062, alu) for k in range(17)]
    for k in range(33):
        y = -1.99+k*.1807
        for z in (1.226, 3.604): R.rivet((g*X_o, y, z), (g, 0, 0), .0058, alu)
    for y in (-1.65, .65, 2.95):                                                     # amber side lamps in rubber
        B.box((g*1.2605, y-.062, 1.201), (g*1.2638, y+.062, 1.269), black, .002, 1); B.ext(rr(y-.050, 1.207, y+.050, 1.263, .012, 4), "x", g*1.2615, g*1.2652, tag(amber, MARK), .0015, 1)
    k = 0; y = -2.03
    while y < 3.75: e = min(y+.40, 3.84); B.box((g*1.2622, y, 1.279), (g*1.2632, e, 1.309), yel, 0); y += .45                        # contour tape low
    for q in range(4): B.box((g*1.2622, [-2.03, 3.44][q % 2], [3.634, 3.634][q % 2]), (g*1.2632, [-1.63, 3.84][q % 2], 3.664), yel, 0) if q < 2 else B.box((g*1.2622 if q > 5 else g*1.2550, [-1.957, 3.8205][q % 2], 3.30), (g*1.2560, [-1.933, 3.8495][q % 2], 3.57), yel, 0)
    for y in (-.55, 1.65):                                                          # lashing-rail bolt heads below, a hook for the hose
        B.box((g*1.20, y-.05, 1.128), (g*1.255, y+.05, 1.151), galv, .004, 1)
K_ = Part("backing_box")                                          # closes the joints of the side panels from behind
for g in (1, -1): K_.box((g*1.224, -2.02, 1.17), (g*1.232, 3.84, 3.66), dark, 0)
K_.done()
# the hold, seen when the shutter is up: plywood walls with lashing rails, a white ceiling
H_ = Part("hold"); ply = mat("hold_ply", (196, 176, 146), .7); hold_w = mat("hold_white", (222, 224, 224), .6)
for g in (1, -1):
    H_.box((g*1.200, -2.00, 1.180), (g*1.222, 3.842, 3.598), ply, 0)
    for z in (1.72, 2.42): H_.box((g*1.186, -1.99, z-.045), (g*1.200, 3.60, z+.045), galv, .003, 1)
    H_.box((g*1.170, -1.99, 1.282), (g*1.200, 3.60, 1.420), galv, .004, 1)
H_.box((-1.222, -2.00, 1.181), (1.222, 3.842, 1.282), mat("hold_floor", (112, 88, 62), .8), 0)   # level with the sill, so that a cage rolls in
H_.box((-1.222, -2.022, 1.180), (1.222, -2.000, 3.598), ply, 0); H_.box((-1.222, -2.00, 3.584), (1.222, 3.842, 3.598), hold_w, 0)
H_.done()
# front wall behind the cab, with its lamps
B.panel([rr(-1.2025, 1.320, 1.2025, 3.580, .001, 1)], lambda a, b, d: V((a, -2.044-d, b)), paint, .01, cuts=[(0, -.6), (0, 0), (0, .6)])
B.box((-1.2470, -2.049, 1.151), (1.2470, -2.030, 1.3205), alup, .002, 1); B.box((-1.2470, -2.049, 3.579), (1.2470, -2.030, 3.688), alup, .002, 1)
for g in (1, -1): B.box((g*1.050, -2.0498, 3.592), (g*1.170, -2.045, 3.668), black, .002, 1); B.ext(rr(g*1.11-.050, 3.600, g*1.11+.050, 3.660, .012, 4), "y", -2.0500, -2.046, tag(lwhite, MARK), .001, 1)
# roof: one white sheet, slightly crowned, with the bows showing through
rf = lambda x, y: 3.6885+.010*(1-(x/1.16)**2)-.0016*(1-abs(math.sin((y-Y0)/.6*pi))**.35)
nx, ny = 10, 60; bm = bmesh.new(); G_ = [[bm.verts.new((-1.16+2.32*i/nx, -2.03+5.95*j/ny, rf(-1.16+2.32*i/nx, -2.03+5.95*j/ny))) for i in range(nx+1)] for j in range(ny+1)]
for j_ in range(ny):
    for i in range(nx): bm.faces.new([G_[j_][i], G_[j_][i+1], G_[j_+1][i+1], G_[j_+1][i]])
B.take(bm, white); B.box((-1.24, -2.03, 3.60), (1.24, 3.86, 3.684), dark, 0)
B.box((-1.235, -2.03, 1.152), (1.235, 3.86, 1.180), wood, 0)                          # the floor, seen from below
# ---- rear frame
P = Part("box_rear"); 
post = [(1.120, 3.850), (1.120, 3.934), (1.126, 3.940), (1.150, 3.940), (1.153, 3.937), (1.157, 3.937), (1.160, 3.940), (1.248, 3.940), (1.258, 3.936), (X_o, 3.925), (X_o, 3.850)]
for g in (1, -1): P.ext(post, "z", 1.150, 3.6985, alup, 0, 1, Matrix.Scale(-1, 4, (1, 0, 0)) if g < 0 else None)
P.ext([(3.850, 3.450), (3.934, 3.450), (3.940, 3.456), (3.940, 3.476), (3.937, 3.479), (3.937, 3.483), (3.940, 3.486), (3.940, 3.680), (3.930, 3.695), (3.920, 3.6985), (3.850, 3.6985)], "x", -1.1205, 1.1205, alup, 0)
P.ext([(3.60, 1.150), (3.920, 1.150), (3.926, 1.156), (3.926, 1.268), (3.916, 1.280), (3.60, 1.280)], "x", -1.1205, 1.1205, galv, 0)
P.box((-1.24, 3.840, 3.45), (1.24, 3.858, 3.69), dark, 0)
for g in (1, -1): P.box((g*1.115, 3.840, 1.15), (g*1.235, 3.856, 3.69), dark, 0)
P.box((-1.10, 3.60, 1.2795), (1.10, 3.918, 1.284), galv, .001, 1)                      # tread plate on the sill
for i in range(28):
    for q in (0, 1): P.box((-.012, -.002, 0), (.012, .002, .0016), galv, 0, 1, Matrix.Translation((-1.06+i*.0785, 3.880+q*.022, 1.2838)) @ Matrix.Rotation(rad(45 if (i+q) % 2 else -45), 4, "Z"))
for g in (1, -1):
    for k in range(17): R.rivet((g*1.138, 3.940, 1.36+k*.128), (0, 1, 0), .0058, alu)
    for z in (1.46, 1.985, 2.51, 3.035): P.box((g*1.180, 3.9392, z-.19), (g*1.232, 3.9406, z+.19), yel, 0)                                      # contour tape
    P.box((g*1.050, 3.939, 3.548), (g*1.170, 3.944, 3.652), black, .002, 1); P.ext(rr(g*1.11-.050, 3.560, g*1.11+.050, 3.640, .012, 4), "y", 3.942, 3.950, tag(lred, MARK), .003, 2)       # red lamps up high
    P.box((g*1.030, 3.924, 1.160), (g*1.205, 3.950, 1.268), seal, .008, 2); [P.cyl((g*(1.1175+s*.055), 3.945, 1.214), (g*(1.1175+s*.055), 3.9502, 1.214), .012, galv, 12, .001) for s in (1, -1)]    # dock buffers
    # guide rails of the shutter with a rubber lip, pivots of the frame
    P.ext([(1.072, 3.905), (1.1205, 3.905), (1.1205, 3.848), (1.112, 3.848), (1.112, 3.896), (1.072, 3.896)], "z", 1.284, 3.452, galv, 0, 1, Matrix.Scale(-1, 4, (1, 0, 0)) if g < 0 else None)
    P.ext([(1.050, 3.893), (1.078, 3.9035), (1.082, 3.8985), (1.054, 3.889)], "z", 1.290, 3.450, seal, 0, 1, Matrix.Scale(-1, 4, (1, 0, 0)) if g < 0 else None)
    for k in range(7): P.bolt((g*1.098, 3.905, 1.40+k*.32), (0, 1, 0), .009, galv, .005)
for x in (-.79, -.263, .263, .79): P.box((x-.225, 3.9392, 3.500), (x+.225, 3.9406, 3.540), yel, 0)
for k in range(17): R.rivet((-1.04+k*.13, 3.940, 3.5855) if abs(-1.04+k*.13) < 1.03 else (0, 3.940, 3.5855), (0, 1, 0), .0058, alu)
P.ext([(3.896, 3.452), (3.906, 3.452), (3.899, 3.418), (3.893, 3.418)], "x", -1.09, 1.09, seal, 0)     # lip over the shutter
P.box((-.20, 3.939, 3.600), (.20, 3.943, 3.6605), black, .003, 1); 
P.tube([(-1.205, 3.93, 1.66), (-1.205, 3.945, 1.665), (-1.205, 3.945, 1.90), (-1.205, 3.93, 1.905)], .0055, black, 8) if 0 else None
P.done(); 
# ---- roller shutter: its own object, slats that hook into each other, bottom rail, lock, handles, strap
S = Part("shutter"); z0, z1 = 1.408, 3.452; n = 24; h = (z1-z0)/n; SYO = 3.878
prof = [(0, -.0075), (.03, -.0095), (.055, -.0030), (.10, .0012), (.22, .0040), (.34, .0046), (.44, .0034), (.475, .0004), (.525, .0004), (.56, .0034), (.66, .0046), (.78, .0040), (.90, .0012), (.945, -.0030), (.97, -.0095), (1, -.0095)]
X_ = [-1.092, 1.092]; bm = bmesh.new(); prev = None
for i in range(n):
    zz = z0+i*h; sag = lambda t: SYO+t
    for (a, da), (b, db) in zip(prof, prof[1:]+[(1.0001, prof[0][1])]):
        q = [bm.verts.new((x, SYO+d, zz+h*t)) for x, t, d in ((X_[0], a, da), (X_[1], a, da), (X_[1], b, db), (X_[0], b, db))]
        if b > a+1e-3: bm.faces.new(q[::-1])
S.take(bm, slatm); S.box((-1.092, SYO-.030, z0-.01), (1.092, SYO-.012, z1), dark, 0)
for g in (1, -1):                                               # end clips on every slat
    for i in range(n): S.box((g*1.048, SYO-.002, z0+h*(i+.16)), (g*1.068, SYO+.0062, z0+h*(i+.84)), galv, .002, 1)
rail = [(SYO-.012, 1.300), (SYO+.004, 1.300), (SYO+.010, 1.306), (SYO+.010, 1.318), (SYO+.006, 1.322), (SYO+.006, 1.388), (SYO+.010, 1.392), (SYO+.010, 1.404), (SYO+.004, 1.410), (SYO-.012, 1.410)]
S.ext(rail, "x", -1.092, 1.092, alup, 0); S.ext([(SYO-.008, 1.302), (SYO+.004, 1.302), (SYO+.008, 1.292), (SYO+.002, 1.2845), (SYO-.006, 1.2845)], "x", -1.09, 1.09, seal, .001, 1)
# lock in the middle: plate, turning handle in its recess, bolt down into the sill
S.ext(rr(-.150, 1.312, .150, 1.500, .018, 4), "y", SYO+.004, SYO+.012, galv, .002, 1); S.panel([rr(-.115, 1.335, .115, 1.470, .012, 4), rr(-.108, 1.342, .108, 1.463, .010, 4)], lambda a, b, d: V((-a, SYO+.0145+d, b)), galv, .004)
S.ext(rr(-.108, 1.342, .108, 1.463, .010, 4), "y", SYO+.0115, SYO+.0126, black, 0); S.cyl((.055, SYO+.010, 1.403), (.055, SYO+.026, 1.403), .026, galv, 24, .003); S.cyl((.055, SYO+.024, 1.403), (.055, SYO+.030, 1.403), .012, chrome, 16, .002)
S.rings([[V((x, SYO+.024+a*k, 1.403+b*k+dz)) for a, b in rr(-.006, -.013, .008, .013, .005, 3)] for x, k, dz in ((.058, .9, 0), (.03, 1, 0), (-.03, .85, 0), (-.075, .85, .001), (-.092, .7, .001))], chrome); S.cyl((-.060, SYO+.010, 1.360), (-.060, SYO+.018, 1.360), .010, chrome, 14, .001)
S.box((-.020, SYO+.006, 1.285), (.020, SYO+.018, 1.345), chrome, .004, 2); S.cyl((0, SYO+.012, 1.268), (0, SYO+.012, 1.300), .009, chrome, 12)
for x in (-.115, .115):
    for z in (1.322, 1.490): S.bolt((x, SYO+.012, z), (0, 1, 0), .0075, galv, .004)
for x in (-.62, .62):                                           # lifting handles on the bottom rail
    S.tube([(x-.075, SYO+.004, 1.355), (x-.072, SYO+.036, 1.355), (x-.045, SYO+.045, 1.355), (x+.045, SYO+.045, 1.355), (x+.072, SYO+.036, 1.355), (x+.075, SYO+.004, 1.355)], .0075, black, 10, 3)
    for q in (-.075, .075): S.box((x+q-.018, SYO+.004, 1.335), (x+q+.018, SYO+.012, 1.375), black, .003, 1)
strap = mat("cloth_strap", (170, 40, 30), .85); S.rings([[V((.40+a, SYO+.0135+.004*math.sin(k*1.9)+b, 1.395-k*.0195)) for a, b in ((-.016, 0), (.016, 0), (.016, .003), (-.016, .003))] for k in range(5)], strap); S.box((.378, SYO+.008, 1.385), (.422, SYO+.021, 1.402), galv, .003, 1)     # pull strap
for x in (-.93, .93): S.box((x-.045, SYO+.0055, 1.330), (x+.045, SYO+.0068, 1.380), yel, 0)
S.done()
for g in (1, -1): R.rivet((g*.98, 3.926, 1.24), (0, 1, 0), .006, galv)
B.done(); R.done(30, wn=False)
