import os
# Подгонка штрихов значка под эталонные пиксели. Топологию задаёт человек, числа подбирает поиск.
import numpy as np, sys, json, copy
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ico

SS = 5  # подвыборок на пиксель по каждой оси


def sample_grid(x0, y0, w, h):
    xs = x0 + (np.arange(w * SS) + 0.5) / SS
    ys = y0 + (np.arange(h * SS) + 0.5) / SS
    gx, gy = np.meshgrid(xs, ys)
    return gx, gy


def seg_cov(gx, gy, a, b, half):
    """Покрытие отрезка с плоскими концами."""
    ax, ay = a; bx, by = b
    dx, dy = bx - ax, by - ay
    ln2 = dx * dx + dy * dy
    if ln2 < 1e-9:
        return (gx - ax) ** 2 + (gy - ay) ** 2 <= half * half
    t = ((gx - ax) * dx + (gy - ay) * dy) / ln2
    px, py = gx - ax, gy - ay
    perp = np.abs(px * dy - py * dx) / np.sqrt(ln2)
    return (t >= 0) & (t <= 1) & (perp <= half)


def disc_cov(gx, gy, c, r):
    return (gx - c[0]) ** 2 + (gy - c[1]) ** 2 <= r * r


def poly_cov(gx, gy, pts):
    inside = np.zeros(gx.shape, bool)
    n = len(pts)
    for i in range(n):
        x1, y1 = pts[i]; x2, y2 = pts[(i + 1) % n]
        cond = ((y1 > gy) != (y2 > gy)) & (gx < (x2 - x1) * (gy - y1) / ((y2 - y1) or 1e-9) + x1)
        inside ^= cond
    return inside


def arc_pts(c, r, a0, a1):
    sweep = a1 - a0
    n = max(6, int(abs(sweep) / 6))
    return [(c[0] + r * np.cos(np.radians(a0 + sweep * i / n)), c[1] + r * np.sin(np.radians(a0 + sweep * i / n))) for i in range(n + 1)]


def path_cov(gx, gy, pts, half, closed=False, joins=True):
    m = np.zeros(gx.shape, bool)
    n = len(pts)
    last = n if closed else n - 1
    for i in range(last):
        m |= seg_cov(gx, gy, pts[i], pts[(i + 1) % n], half)
    if joins:
        for i in range(0 if closed else 1, n if closed else n - 1):
            m |= disc_cov(gx, gy, pts[i], half)
    return m


def render(parts, region, stroke):
    """parts: список dict(kind, args.., alpha). Возвращает покрытие региона 0..1."""
    x0, y0, w, h = region
    gx, gy = sample_grid(x0, y0, w, h)
    total = np.zeros(gx.shape)
    for p in parts:
        half = p.get('w', stroke) / 2
        k = p['k']
        if k == 'line':
            m = seg_cov(gx, gy, p['a'], p['b'], half)
        elif k == 'path':
            m = path_cov(gx, gy, p['pts'], half)
        elif k == 'loop':
            m = path_cov(gx, gy, p['pts'], half, closed=True)
        elif k == 'arc':
            m = path_cov(gx, gy, arc_pts(p['c'], p['r'], p['a0'], p['a1']), half, joins=False)
        elif k == 'ring':
            m = path_cov(gx, gy, arc_pts(p['c'], p['r'], 0, 360), half, closed=True, joins=False)
        elif k == 'disc':
            m = disc_cov(gx, gy, p['c'], p['r'])
        elif k == 'block':
            (ax, ay), (bx, by) = p['a'], p['b']
            m = (gx >= ax) & (gx <= bx) & (gy >= ay) & (gy <= by)
            rad = min(p.get('rad', 0.0), (bx - ax) / 2, (by - ay) / 2)
            if rad > 1e-3:
                cx = np.clip(gx, ax + rad, bx - rad); cy = np.clip(gy, ay + rad, by - rad)
                m &= (gx - cx) ** 2 + (gy - cy) ** 2 <= rad * rad
        elif k == 'fill':
            m = poly_cov(gx, gy, p['pts'])
        else:
            raise ValueError(k)
        if p.get('cut'):
            total = total * (1 - m)
        else:
            total = np.maximum(total, m * p.get('alpha', 1.0))
    cov = total.reshape(h, SS, w, SS).mean(axis=(1, 3))
    return cov


def get_params(parts, stroke):
    vec, setters = [], []
    def add(getter, setter, lo=None, hi=None):
        vec.append(getter()); setters.append((setter, lo, hi))
    for p in parts:
        for key in ('a', 'b', 'c'):
            if key in p:
                for idx in (0, 1):
                    add(lambda p=p, key=key, idx=idx: p[key][idx], lambda v, p=p, key=key, idx=idx: p.__setitem__(key, tuple(v if i == idx else p[key][i] for i in (0, 1))))
        if 'pts' in p:
            for j in range(len(p['pts'])):
                for idx in (0, 1):
                    add(lambda p=p, j=j, idx=idx: p['pts'][j][idx], lambda v, p=p, j=j, idx=idx: p['pts'].__setitem__(j, tuple(v if i == idx else p['pts'][j][i] for i in (0, 1))))
        for key in ('r', 'a0', 'a1', 'rad'):
            if key in p and not p.get('lock_' + key):
                add(lambda p=p, key=key: p[key], lambda v, p=p, key=key: p.__setitem__(key, v))
        if 'alpha' in p and p.get('free_alpha'):
            add(lambda p=p: p['alpha'], lambda v, p=p: p.__setitem__('alpha', v), 0.05, 1.0)
        if 'w' in p and p.get('free_w', True):
            add(lambda p=p: p['w'], lambda v, p=p: p.__setitem__('w', v), 0.4, 4.0)
    return vec, setters


def _climb(parts, st, region, ref, free_stroke, iters, steps=(1.0, 0.5, 0.25, 0.12, 0.06, 0.03)):
    vec, setters = get_params(parts, st[0])
    def loss():
        return float(((render(parts, region, st[0]) - ref) ** 2).sum())
    best = loss()
    for step in steps:
        improved = True
        rounds = 0
        while improved and rounds < iters:
            improved = False; rounds += 1
            order = list(range(len(setters)))
            if free_stroke:
                order.append(-1)
            for i in order:
                if i == -1:
                    base = st[0]
                    for d in (step * 0.3, -step * 0.3):
                        st[0] = float(np.clip(base + d, 0.6, 3.0))
                        l = loss()
                        if l < best - 1e-7:
                            best = l; base = st[0]; improved = True
                        else:
                            st[0] = base
                    continue
                setter, lo, hi = setters[i]
                cur = vec[i]
                for d in (step, -step):
                    v = cur + d * (30 if (hi is not None and hi <= 1.0) else 1) * (0.02 if (hi is not None and hi <= 1.0) else 1)
                    if lo is not None: v = max(lo, v)
                    if hi is not None: v = min(hi, v)
                    setter(v)
                    l = loss()
                    if l < best - 1e-7:
                        best = l; cur = v; improved = True
                    else:
                        setter(cur)
                vec[i] = cur
    return best


def fit(spec, iters=40, verbose=True, restarts=0, seed=1):
    import random
    rnd = random.Random(seed)
    parts = copy.deepcopy(spec['parts'])
    region = spec['region']
    stroke = spec.get('stroke', 1.5)
    bg, fg = spec.get('bg', 38), spec.get('fg', 200)
    x0, y0, w, h = region
    px = ico.load(spec['file'], f'{w}x{h}+{x0}+{y0}')
    if fg == 'auto':
        fg = max(ico.lum(v) for v in px.values())
    ref = np.array([[(ico.lum(px[(x0 + i, y0 + j)]) - bg) / (fg - bg) for i in range(w)] for j in range(h)])
    ref = np.clip(ref, 0, 1.2)
    free_stroke = spec.get('free_stroke', True)
    st = [stroke]
    best = _climb(parts, st, region, ref, free_stroke, iters)
    best_parts, best_st = copy.deepcopy(parts), st[0]
    for r in range(restarts):
        trial = copy.deepcopy(best_parts); tst = [best_st]
        vec, setters = get_params(trial, tst[0])
        for (setter, lo, hi), cur in zip(setters, vec):
            if hi is not None and hi <= 1.0: continue
            setter(cur + rnd.gauss(0, 0.35))
        tst[0] = float(np.clip(best_st + rnd.gauss(0, 0.15), 0.8, 2.6))
        l = _climb(trial, tst, region, ref, free_stroke, iters)
        if l < best - 1e-6:
            best, best_parts, best_st = l, trial, tst[0]
            if verbose: print(f'  restart {r}: loss {best:.3f}')
    parts, st = best_parts, [best_st]
    cov = render(parts, region, st[0])
    rmse = float(np.sqrt(((cov - ref) ** 2).mean()))
    return parts, st[0], best, rmse, ref, cov


def show(ref, cov, region):
    x0, y0, w, h = region
    print('       ref' + ' ' * (w * 2 - 3) + 'ours')
    for j in range(h):
        a = ''.join(' .' if round(ref[j, i] * 9) <= 0 else f' {min(9, round(ref[j, i] * 9))}' for i in range(w))
        b = ''.join(' .' if round(cov[j, i] * 9) <= 0 else f' {min(9, round(cov[j, i] * 9))}' for i in range(w))
        print(f'{y0 + j:4d} {a}   {b}')


def rust_part(p, bbox, stroke=None):
    bx, by, bw, bh = bbox
    def r(q): return f'({q[0] - bx:.2f}, {q[1] - by:.2f})'
    k = p['k']
    if k == 'line': body = f'Part::Line({r(p["a"])}, {r(p["b"])})'
    elif k == 'path': body = 'Part::Path(&[' + ', '.join(r(q) for q in p['pts']) + '])'
    elif k == 'loop': body = 'Part::Outline(&[' + ', '.join(r(q) for q in p['pts']) + '])'
    elif k == 'arc': body = f'Part::Arc {{ center: {r(p["c"])}, radius: {p["r"]:.2f}, from_deg: {p["a0"]:.1f}, to_deg: {p["a1"]:.1f} }}'
    elif k == 'ring': body = f'Part::Ring {{ center: {r(p["c"])}, radius: {p["r"]:.2f} }}'
    elif k == 'disc': body = f'Part::Disc {{ center: {r(p["c"])}, radius: {p["r"]:.2f} }}'
    elif k == 'block': body = f'Part::Block {{ min: {r(p["a"])}, max: {r(p["b"])}, radius: {p.get("rad", 0.0):.2f} }}'
    elif k == 'fill': body = 'Part::Fill(&[' + ', '.join(r(q) for q in p['pts']) + '])'
    else: raise ValueError(k)
    if stroke is not None and 'w' in p and k in ('line','path','loop','arc','ring') and abs(p['w'] - stroke) > 0.04:
        body = f'Part::Thick {{ width: {p["w"]:.2f}, part: &{body} }}'
    if p.get('cut'):
        return f'Part::Cut(&{body})'
    alpha = p.get('alpha', 1.0)
    if alpha < 0.98:
        return f'Part::Faded {{ alpha: {alpha:.2f}, part: &{body} }}'
    return body


def rust(const, doc, parts, stroke, bbox):
    bx, by, bw, bh = bbox
    body = ",\n        ".join(rust_part(p, bbox, stroke) for p in parts)
    head = f"/// {doc}\npub const {const}: Glyph = Glyph {{\n    name: \"{const.lower()}\",\n    width: {bw:.1f},\n    height: {bh:.1f},\n"
    return head + f"    stroke: {stroke:.2f},\n    parts: &[\n        {body},\n    ],\n}};\n"
