# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools[pathops]==4.63.0", "uharfbuzz==0.56.2"]
# ///
"""Turns the fonts of the menu into the outlines that `src/draw/font.rs` reads.

    uv run fonts/bake.py

A TrueType file is mostly tables that a menu has no use for. What's left here is the outline of
each character, how wide it is, and the pairs of ASCII characters that stand closer together or
further apart than their widths say. All numbers are little-endian:

    i16 ascent, i16 descent, i16 height of an x     in 1/1000 of the font's size
    u16 characters, u16 pairs
    characters x { u32 code, u16 width, u16 zero, u32 start of its outline }     sorted by code
    pairs x { u8 left, u8 right, i16 distance }                                  sorted
    outlines

An outline is its number of contours, and each contour its number of points and the points.
A point is two variable-length numbers, both the distance from the point before it (the first
one from 0, 0). The lowest bit of the first is set if the point is on the curve; the others
are the control points of quadratic curves, as in TrueType.
"""

import hashlib
import io
import itertools
import pathlib
import struct
import urllib.request
import zipfile

import uharfbuzz as hb
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import OverlapMode, instantiateVariableFont

ONEST = (
    "https://raw.githubusercontent.com/google/fonts/4c1db3aec83c67dd223dd82a68c039cab30917a9/ofl/onest/Onest%5Bwght%5D.ttf",
    "966c5c29b4755da84b6854d5c21dd4eaa2420225d0e9874de602de176d4a9f31",
)
COMMIT_MONO = (
    "https://github.com/eigilnikolajsen/commit-mono/releases/download/v1.143/CommitMono-1.143.zip",
    "f7d1f26a7c7554800a996f76f5d706bf0648b936ca2a66b5bc4d46e3a2c49ed0",
)

ASCII = range(0x20, 0x7F)
TEXT = [
    *ASCII,
    *range(0xA0, 0x180),  # Latin of nearly all of Europe
    *range(0x218, 0x21C),
    0x1E9E,
    *range(0x400, 0x460),  # Cyrillic
    *range(0x2010, 0x2027),
    0x2039,
    0x203A,
    0x20AC,
    0x2122,
    *range(0x2190, 0x2194),
    0x2212,
    0x25CF,
    0xFFFD,
]
# What pictures are made of, in `src/draw/marks.rs`.
MARKS = " .,:;'\"`^~-_=+*!|/\\()[]{}<>?#%xvo"
UNITS = 1000


def fetch(source):
    url, expected = source
    with urllib.request.urlopen(url) as answer:
        content = answer.read()
    found = hashlib.sha256(content).hexdigest()
    assert found == expected, f"{url} is {found}"
    return content


def number(value):
    """Seven bits a byte, the lowest first, with the sign in the lowest bit of all."""
    value = value << 1 if value >= 0 else (-value << 1) - 1
    encoded = bytearray()
    while value > 0x7F:
        encoded.append(value & 0x7F | 0x80)
        value >>= 7
    encoded.append(value)
    return bytes(encoded)


def outline(font, name):
    glyphs = font.getGlyphSet()
    recording = DecomposingRecordingPen(glyphs)
    glyphs[name].draw(recording)
    pen = TTGlyphPen(None)
    # Curves of the third degree become quadratic ones that are off by less than 1/1000.
    recording.replay(Cu2QuPen(pen, 1.0, reverse_direction="CFF " in font))
    glyph = pen.glyph(dropImpliedOnCurves=True)
    if glyph.numberOfContours <= 0:
        return bytes([0])
    scale = UNITS / font["head"].unitsPerEm
    encoded = bytearray([glyph.numberOfContours])
    start = 0
    for end in glyph.endPtsOfContours:
        encoded.append(end + 1 - start)
        last = (0, 0)
        for at in range(start, end + 1):
            point = tuple(round(value * scale) for value in glyph.coordinates[at])
            moved = (point[0] - last[0], point[1] - last[1])
            encoded += number(moved[0] * 2 + (glyph.flags[at] & 1)) + number(moved[1])
            last = point
        start = end + 1
    return bytes(encoded)


def pairs(font, content, codes):
    codes = [code for code in codes if code in ASCII]
    scale = UNITS / font["head"].unitsPerEm
    shaper = hb.Font(hb.Face(content))

    def width(text):
        buffer = hb.Buffer()
        buffer.add_str(text)
        buffer.guess_segment_properties()
        off = {"liga": False, "calt": False, "ccmp": False, "clig": False}
        hb.shape(shaper, buffer, off)
        return sum(position.x_advance for position in buffer.glyph_positions)

    alone = {code: width(chr(code)) for code in codes}
    for left, right in itertools.product(codes, repeat=2):
        distance = round((width(chr(left) + chr(right)) - alone[left] - alone[right]) * scale)
        if distance:
            yield struct.pack("<BBh", left, right, distance)


def bake(font, codes, name):
    content = io.BytesIO()
    font.save(content)
    characters = font.getBestCmap()
    codes = sorted(code for code in codes if code in characters)
    scale = UNITS / font["head"].unitsPerEm
    kerning = list(pairs(font, content.getvalue(), codes))
    metrics = font["hhea"].ascent, font["hhea"].descent, font["OS/2"].sxHeight
    table, outlines = bytearray(), bytearray()
    for code in codes:
        glyph = characters[code]
        width = round(font["hmtx"][glyph][0] * scale)
        table += struct.pack("<IHHI", code, width, 0, len(outlines))
        outlines += outline(font, glyph)
    head = struct.pack("<hhh", *(round(value * scale) for value in metrics))
    head += struct.pack("<HH", len(codes), len(kerning))
    baked = head + table + b"".join(kerning) + outlines
    pathlib.Path(__file__).with_name(f"{name}.font").write_bytes(baked)
    print(f"{name}: {len(codes)} characters, {len(kerning)} pairs, {len(baked)} bytes")


names = TTFont(io.BytesIO(fetch(ONEST)))
instantiateVariableFont(names, {"wght": 680}, inplace=True, overlap=OverlapMode.REMOVE)
bake(names, TEXT, "names")

archive = zipfile.ZipFile(io.BytesIO(fetch(COMMIT_MONO)))
for weight, codes, name in ((400, TEXT, "mono"), (700, map(ord, MARKS), "marks")):
    mono = archive.read(f"CommitMono-1.143/CommitMono-{weight}-Regular.otf")
    bake(TTFont(io.BytesIO(mono)), codes, name)
