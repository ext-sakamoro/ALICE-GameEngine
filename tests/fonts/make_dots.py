"""dots.ttf: a font made of square dots, drawn here (no third-party font data).

    uv run -q --no-project --with fonttools python3 tests/fonts/make_dots.py

A dot is 62 of 1000 units wide. Every glyph has its own offset from the origin, so its dots lie
between pixels at 16 pixels per em unless they are moved. tests/font_text.rs holds the same table.
quad.ttf (a triangle A, a round O, an empty space) comes from alice-sfnt's test fonts.
"""
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

PITCH = 62
# char: (x offset, y offset, rows from the top)
GLYPHS = {
    "a": (10, 5, ["#..#", ".##.", "#..#"]),
    "b": (31, -40, ["###", "#.#", "###", "#.."]),
    "c": (47, 24, [".#.", "#.#", ".#."]),
    "d": (150, 100, ["#"]),
}


def main():
    order = [".notdef", *GLYPHS]
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(order)
    glyphs = {".notdef": TTGlyphPen(None).glyph()}
    for name, (ox, oy, rows) in GLYPHS.items():
        pen = TTGlyphPen(None)
        for r, row in enumerate(reversed(rows)):
            for c, dot in enumerate(row):
                if dot == "#":
                    x, y = ox + c * PITCH, oy + r * PITCH
                    pen.moveTo((x, y))
                    for p in ((x, y + PITCH), (x + PITCH, y + PITCH), (x + PITCH, y)):
                        pen.lineTo(p)
                    pen.closePath()
        glyphs[name] = pen.glyph()
    fb.setupGlyf(glyphs)
    fb.setupCharacterMap({ord(c): c for c in GLYPHS})
    fb.setupHorizontalMetrics({g: (400, 0) for g in order})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupNameTable({"familyName": "DotsTest", "styleName": "Regular"})
    fb.setupOS2()
    fb.setupPost()
    fb.font.recalcTimestamp = False
    fb.font["head"].created = fb.font["head"].modified = 0
    fb.save(Path(__file__).resolve().parent / "dots.ttf")


if __name__ == "__main__":
    main()
