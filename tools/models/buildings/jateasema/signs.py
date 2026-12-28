# SPDX-License-Identifier: GPL-2.0-only

"""Own sans capitals as closed outlines: height 1, stroke S. Change NAME in build.py to change the sign."""
import math
S = .19


def arc(cx, cy, r, a0, a1, n, sx=1.0):
    return [(cx + sx * r * math.cos(math.radians(a0 + (a1 - a0) * i / n)), cy + r * math.sin(math.radians(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


def glyph(ch, n=5):
    """(width, [loops], ...) as a list of shapes; a shape is an outer loop followed by its holes."""
    s = S
    if ch == "I": return s, [[[(0, 0), (s, 0), (s, 1), (0, 1)]]]
    if ch == "L": return .56, [[[(0, 0), (.56, 0), (.56, s), (s, s), (s, 1), (0, 1)]]]
    if ch == "E": return .60, [[[(0, 0), (.60, 0), (.60, s), (s, s), (s, .41), (.55, .41), (.55, .59), (s, .59), (s, 1 - s), (.60, 1 - s), (.60, 1), (0, 1)]]]
    if ch == "T": return .68, [[[(.34 - s / 2, 0), (.34 + s / 2, 0), (.34 + s / 2, 1 - s), (.68, .803), (.68, 1), (0, 1), (0, .803), (.34 - s / 2, 1 - s)]]]
    if ch == "H": return .74, [[[(0, 0), (s, 0), (s, .41), (.74 - s, .41), (.74 - s, 0), (.74, 0), (.74, 1), (.74 - s, 1), (.74 - s, .59), (s, .59), (s, 1), (0, 1)]]]
    if ch == "N": return .78, [[[(0, 0), (s, 0), (s, .66), (.78 - s, 0), (.78, 0), (.78, 1), (.78 - s, 1), (.78 - s, .34), (s, 1), (0, 1)]]]
    if ch == "U":
        m, r, q = .37, .37, .37 - s
        return .74, [[[(0, 1), (0, r)] + arc(m, r, r, 180, 360, 2 * n)[1:-1] + [(.74, r), (.74, 1), (.74 - s, 1), (.74 - s, r)] + arc(m, r, q, 360, 180, 2 * n)[1:-1] + [(s, r), (s, 1)]]]
    if ch == "O":
        k = 4 * n; out = [(.42 + .42 * math.cos(2 * math.pi * i / k), .5 + .52 * math.sin(2 * math.pi * i / k)) for i in range(k)]
        return .84, [[out, [(.42 + (.42 - s) * math.cos(2 * math.pi * i / k), .5 + (.52 - s) * math.sin(2 * math.pi * i / k)) for i in range(k)]]]
    if ch == "V": return .84, [[[(.32, 0), (.52, 0), (.84, 1), (.63, 1), (.42, .30), (.21, 1), (0, 1)]]]
    if ch == "Y": return .80, [[[(.40 - s / 2, 0), (.40 + s / 2, 0), (.40 + s / 2, .40), (.80, 1), (.58, 1), (.40, .62), (.22, 1), (0, 1), (.40 - s / 2, .40)]]]
    if ch in "AÄ":
        out = [[[(0, 0), (.205, 0), (.27, .2), (.59, .2), (.655, 0), (.86, 0), (.54, 1), (.32, 1)], [(.325, .37), (.43, .72), (.535, .37)]]]
        if ch == "Ä":
            for x in (.265, .595): out.append([arc(x, 1.19, .115, 0, 360 - 360 / (n * 2), n * 2 - 1)])
        return .86, out
    if ch in "PR":
        bowl = arc(.36, .69, .31, -90, 90, n); inner = [(s, .56), (.36, .56)] + arc(.36, .69, .13, -90, 90, max(2, n - 1))[1:-1] + [(.36, .82), (s, .82)]
        if ch == "P": return .67, [[[(0, 0), (s, 0), (s, .38)] + bowl + [(0, 1)], inner]]
        return .70, [[[(0, 0), (s, 0), (s, .38), (.30, .38), (.48, 0), (.70, 0), (.50, .41)] + arc(.36, .69, .31, -62, 90, n) + [(0, 1)], inner]]
    if ch == "J":
        return .56, [[[(.56, 1), (.56 - s, 1), (.56 - s, .30)] + arc(.27, .30, .10, 0, -150, n)[1:] + arc(.27, .30, .29, -150, 0, 2 * n)]]
    if ch == "K": return .76, [[[(0, 0), (s, 0), (s, .30), (.29, .42), (.53, 0), (.76, 0), (.43, .57), (.74, 1), (.51, 1), (s, .56), (s, 1), (0, 1)]]]
    if ch == "M": return .92, [[[(0, 0), (s, 0), (s, .62), (.39, .16), (.53, .16), (.92 - s, .62), (.92 - s, 0), (.92, 0), (.92, 1), (.92 - s, 1), (.46, .42), (s, 1), (0, 1)]]]
    if ch == "S":
        r = (1 - s) / 4; sx = 1.22; line = arc(.33, 1 - s / 2 - r, r, 25, 270, n + 2, sx)[:-1] + arc(.33, s / 2 + r, r, 90, -155, n + 2, sx)
        a, b = [], []
        for i, p in enumerate(line):
            q0, q1 = line[max(0, i - 1)], line[min(len(line) - 1, i + 1)]; dx, dy = q1[0] - q0[0], q1[1] - q0[1]; d = math.hypot(dx, dy)
            a.append((p[0] - dy / d * s / 2, p[1] + dx / d * s / 2)); b.append((p[0] + dy / d * s / 2, p[1] - dx / d * s / 2))
        return .67, [[a + b[::-1]]]
    raise KeyError(ch)


def word(text, n=5, gap=.17):
    """Shapes of a whole word, starting at x = 0, and its width."""
    x, out = 0.0, []
    for ch in text:
        w, shapes = glyph(ch, n)
        out += [[[(px + x, py) for px, py in loop] for loop in sh] for sh in shapes]; x += w + gap
    return x - gap, out
