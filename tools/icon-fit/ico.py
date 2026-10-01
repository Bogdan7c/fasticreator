import os
# Инструмент разбора иконок: найти боксы в полосе и напечатать пиксели ASCII-матрицей.
import subprocess, sys, re
def load(path, geo):
    m0 = re.match(r'(\d+)x(\d+)\+(\d+)\+(\d+)', geo); ox, oy = int(m0[3]), int(m0[4])
    out = subprocess.run(['magick', f'{path}[{geo}]', '+repage', '-colorspace', 'sRGB', 'txt:-'], capture_output=True, text=True, check=True).stdout
    px = {}
    for line in out.splitlines()[1:]:
        m = re.match(r'(\d+),(\d+):.*#([0-9A-Fa-f]{6})', line)
        x, y, h = int(m[1])+ox, int(m[2])+oy, m[3]
        px[(x, y)] = tuple(int(h[i:i+2], 16) for i in (0, 2, 4))
    return px
def lum(c): return 0.299*c[0]+0.587*c[1]+0.114*c[2]
def boxes(path, x0, y0, w, h, bg, tol=10, gap=3):
    px = load(path, f'{w}x{h}+{x0}+{y0}')
    cols = [any(abs(lum(px[(x0+i, y0+j)]) - bg) > tol for j in range(h)) for i in range(w)]
    res = []; start = None; last = None
    for i, on in enumerate(cols):
        if on:
            if start is None: start = i
            last = i
        elif start is not None and i - last > gap:
            res.append((start, last)); start = None
    if start is not None: res.append((start, last))
    out = []
    for a, b in res:
        rows = [j for j in range(h) if any(abs(lum(px[(x0+i, y0+j)]) - bg) > tol for i in range(a, b+1))]
        out.append((x0+a, y0+rows[0], b-a+1, rows[-1]-rows[0]+1))
    return out
def ascii_art(path, x, y, w, h, bg):
    px = load(path, f'{w}x{h}+{x}+{y}')
    chars = ' .:-=+*#%@'
    top = max(abs(lum(v) - bg) for v in px.values()) or 1
    for j in range(h):
        row = ''
        for i in range(w):
            d = abs(lum(px[(x+i, y+j)]) - bg)
            row += chars[min(9, int(d / top * 9.99))] * 2
        print(f'{y+j:4d} {row}')
if __name__ == '__main__':
    cmd = sys.argv[1]
    if cmd == 'boxes':
        p, x0, y0, w, h, bg = sys.argv[2], *map(int, sys.argv[3:8])
        for b in boxes(p, x0, y0, w, h, bg): print(b)
    else:
        p, x, y, w, h, bg = sys.argv[2], *map(int, sys.argv[3:8])
        ascii_art(p, x, y, w, h, bg)

def grid(path, x, y, w, h, bg):
    """Цифры 0-9 = яркость пикселя относительно максимума в кропе; сверху и слева абсолютные координаты."""
    px = load(path, f'{w}x{h}+{x}+{y}')
    top = max(abs(lum(v) - bg) for v in px.values()) or 1
    print('     ' + ' '.join(f'{(x+i)%100:02d}' for i in range(w)))
    for j in range(h):
        row = ' '.join((' .' if round(abs(lum(px[(x+i, y+j)]) - bg)/top*9) == 0 else f' {round(abs(lum(px[(x+i, y+j)]) - bg)/top*9)}') for i in range(w))
        print(f'{y+j:4d} {row}')
