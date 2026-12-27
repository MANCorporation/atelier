#!/usr/bin/env python3
"""Draws data/icons: one small picture for each thing in Atelier's library, all with the
same line. Filled shapes only, so that every GTK can give them the text's colour."""
import pathlib

def r(x, y, w, h, c):
    c = min(c, w / 2, h / 2)
    return f"M{x+c:g} {y:g}h{w-2*c:g}a{c:g} {c:g} 0 0 1 {c:g} {c:g}v{h-2*c:g}a{c:g} {c:g} 0 0 1 {-c:g} {c:g}h{-(w-2*c):g}a{c:g} {c:g} 0 0 1 {-c:g} {-c:g}v{-(h-2*c):g}a{c:g} {c:g} 0 0 1 {c:g} {-c:g}z"
def o(x, y, c): return r(x - c, y - c, 2 * c, 2 * c, c)
def ring(x, y, w, h, c, t=1.5): return r(x, y, w, h, c) + r(x + t, y + t, w - 2 * t, h - 2 * t, max(c - t, .4))
def p(d, a=1): return f'<path fill="#2e3436" fill-rule="evenodd"{"" if a == 1 else f" fill-opacity=\"{a}\""} d="{d}"/>'
wide = ring(.5, 3.5, 15, 9, 2.5)
square = ring(1, 1, 14, 14, 3)
ICONS = {
    "frost": p(square) + p(r(2.5, 2.5, 11, 11, 1.5), .25) + p(o(5.5, 6, 1) + o(10, 5.5, 1) + o(8, 9, 1) + o(5, 11.2, .8) + o(11, 11, .9)),
    "tile": p(square) + p(r(2.5, 2.5, 11, 11, 1.5), .3) + p(r(4, 4, 8, 1.5, .75)),
    "glass-button": p(ring(.5, 3.5, 15, 9, 4.5)) + p(r(2, 5, 12, 6, 3), .3) + p(r(4.5, 5.6, 7, 1.3, .65)),
    "pill": p(ring(0, 5, 16, 6, 3, 1.3)) + p(o(4, 8, 1.2) + r(6.5, 7.3, 6, 1.4, .7)),
    "title": p("M2 2h12v3.500h-2V4.200H9.200v8.600H11V15H5v-2.200h1.800V4.200H4v1.300H2z"),
    "text": p(r(1, 3, 14, 1.6, .8) + r(1, 7.2, 14, 1.6, .8) + r(1, 11.4, 8, 1.6, .8)),
    "button": p(wide + r(4.5, 7.2, 7, 1.6, .8)),
    "main-button": p(r(0, 3, 16, 10, 5) + r(4.5, 7.2, 7, 1.6, .8)),
    "icon-button": p(ring(1, 1, 14, 14, 7) + r(7.25, 4.5, 1.5, 7, .75)) + p(r(4.5, 7.25, 2.75, 1.5, .5) + r(8.75, 7.25, 2.75, 1.5, .5)),
    "switch": p(r(0, 3, 16, 10, 5) + o(11, 8, 3.4)),
    "check": p(r(1, 1, 14, 14, 3.5) + "M4.200 8.200l1.200-1.200 1.900 1.900 3.800-3.900 1.200 1.200-5 5.100z"),
    "field": p(wide + r(3.5, 5.8, 1.4, 4.4, .6)),
    "password": p(wide + o(4.6, 8, 1.1) + o(8, 8, 1.1) + o(11.4, 8, 1.1)),
    "search": p(ring(1, 1, 11, 11, 5.5, 1.7) + "M10.100 11.300l1.200-1.200 3.700 3.700-1.200 1.200z"),
    "area": p(square + r(4, 4.5, 8, 1.4, .7) + r(4, 7.3, 8, 1.4, .7) + r(4, 10.1, 4.5, 1.4, .7)),
    "slider": p(r(0, 7.2, 5.6, 1.6, .8)) + p(r(11.8, 7.2, 4.2, 1.6, .8), .4) + p(ring(5.2, 4.5, 7, 7, 3.5, 1.7)),
    "number": p(wide + r(3.2, 7.3, 3.6, 1.4, .5) + r(9.200, 7.3, 3.6, 1.4, .5)) + p(r(10.3, 6.2, 1.4, 1.1, .1) + r(10.3, 8.7, 1.4, 1.1, .1)),
    "choice": p(wide + r(3.3, 7.3, 4.2, 1.4, .7) + "M9.300 6.800h4.200l-2.100 2.500z"),
    "calendar": p(ring(1, 2, 14, 13, 3)) + p(r(2, 3, 12, 3.4, .6) + r(4, .5, 1.6, 2, .7) + r(10.4, .5, 1.6, 2, .7) + o(5, 9, 1) + o(8, 9, 1) + o(11, 9, 1) + o(5, 12, 1) + o(8, 12, 1)),
    "picture": p(ring(.5, 2, 15, 12, 3) + o(5, 6, 1.3) + "M3.200 12.500l3-3.200 1.600 1.500 2.700-3.300 2.800 5z"),
    "icon": p(ring(1, 1, 14, 14, 7) + o(5.6, 6.4, 1) + o(10.4, 6.4, 1) + "M4.600 9.200h6.800a3.400 3 0 0 1-6.800 0z"),
    "progress": p(ring(0, 5.5, 16, 5, 2.5, 1.2)) + p(r(1.2, 6.7, 8, 2.6, 1.3)),
    "busy": "".join(p(o(8 + 5.6 * x, 8 + 5.6 * y, 1.5), a) for x, y, a in [(0, -1, 1), (.707, -.707, .88), (1, 0, .76), (.707, .707, .64), (0, 1, .52), (-.707, .707, .4), (-1, 0, .3), (-.707, -.707, .2)]),
    "list": p(square) + p(r(2.500, 5.6, 11, 1, .1) + r(2.500, 9.4, 11, 1, .1), .5) + p(r(4, 3.6, 5, 1.100, .5) + r(4, 7.4, 6.5, 1.100, .5) + r(4, 11.300, 4, 1.100, .5)),
    "line": p(r(0, 7.2, 16, 1.6, .8)),
    "window": p(ring(.5, 1.5, 15, 13, 3)) + p(r(2, 3, 12, 2.6, .8) + r(4, 7.6, 5, 1.4, .7) + r(8.5, 10.6, 4, 1.8, .9)),
    "code": p("M5.200 3.600l1.200 1.200L3.200 8l3.200 3.200-1.200 1.200L.8 8zM10.800 3.600L9.600 4.800 12.800 8l-3.200 3.200 1.200 1.200L15.200 8z"),
}
here = pathlib.Path(__file__).parent / "icons/hicolor/scalable/actions"
here.mkdir(parents=True, exist_ok=True)
for name, body in ICONS.items():
    (here / f"atelier-{name}-symbolic.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">{body}</svg>\n')
