#!/usr/bin/env python3
"""Generate the Mode 7 character table from Bedstead's SAA5050 bitmaps.

What it does
------------
Mode 7 needs the 96 printable glyphs of the SAA5050 teletext character
generator. This script reads their 5x9 bitmaps out of
`vendor/bedstead.c` and writes the 96 x 10 table that `video_mode7.rs`
compiles in, as `assets/mode7_font.bin`. The glyphs come from Bedstead
rather than from the SAA5050's own character ROM, because the contents
of that ROM are Mullard's, and no licence allows them to be
redistributed.

Licence and provenance
----------------------
  * Bedstead is by Ben Harris, Simon Tatham and Marnanel Thurman, who
    dedicated it to the public domain under CC0 1.0. The full text is in
    `vendor/bedstead-COPYING`. CC0 needs no attribution and allows
    commercial use; the authors are credited anyway.
  * Bedstead's bitmaps follow the character tables in the Mullard
    SAA5050 datasheet (July 1982).
  * The typeface is Mullard's design. Section 55 of the UK Copyright,
    Designs and Patents Act 1988 means that copyright is no longer
    infringed by articles for producing material in the typeface, 25
    years after such articles were first marketed. Bedstead's own
    header sets this out.

The table's SHA-256 is asserted below, so a change to this script or to
`vendor/bedstead.c` that alters a glyph is caught.

Usage
-----
    python tools/gen_mode7_font.py            # write assets/mode7_font.bin
    python tools/gen_mode7_font.py --check    # verify without writing
"""

from __future__ import annotations

import argparse
import hashlib
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = HERE / "vendor" / "bedstead.c"
OUTPUT = HERE.parent / "assets" / "mode7_font.bin"

# SHA-256 of the generated table: the bytes of assets/mode7_font.bin.
EXPECTED_SHA256 = \
    "9706945b02dd0e30823186ff0d73a49c0d98ed573499a057bab471add7ee28fb"

GLYPH_ROWS = 9           # rows per glyph in Bedstead's tables
GLYPH_BYTES = 10         # rows per glyph in our table (1 blank + 9)
FIRST_CODE = 0x20
LAST_CODE = 0x7F

# The BBC drives the UK SAA5050, whose set deviates from ASCII at a
# dozen code points. Bedstead is indexed by Unicode, so map those.
# $7F is the solid block, which Bedstead names "filledbox" (U+25A0) —
# not U+2588, which is the mosaic-graphics block and a different shape.
UK_DEVIATIONS = {
    0x23: 0x00A3,  # £
    0x5B: 0x2190,  # <-
    0x5C: 0x00BD,  # 1/2
    0x5D: 0x2192,  # ->
    0x5E: 0x2191,  # up arrow
    0x5F: 0x0023,  # #
    0x60: 0x2014,  # em dash
    0x7B: 0x00BC,  # 1/4
    0x7C: 0x2016,  # double vertical bar
    0x7D: 0x00BE,  # 3/4
    0x7E: 0x00F7,  # division sign
    0x7F: 0x25A0,  # filled box
}

GLYPH_RE = re.compile(
    r"\{\{([0-7,\s]+)\}\s*,\s*(0x[0-9a-fA-F]+)\s*,\s*\"([^\"]*)\"")


def parse_bedstead(path: Path) -> dict[int, list[int]]:
    """Map Unicode code point -> 9 rows of 5-bit pixel data.

    Bedstead lists alternates for some characters; the first entry is
    the default and the one we want, so later duplicates are ignored.
    """
    glyphs: dict[int, list[int]] = {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        match = GLYPH_RE.search(line)
        if match is None:
            continue
        rows = [int(v, 8) for v in match.group(1).split(",") if v.strip()]
        if len(rows) != GLYPH_ROWS:
            continue           # mosaic entries use a different encoding
        glyphs.setdefault(int(match.group(2), 16), rows)
    return glyphs


def build_table(glyphs: dict[int, list[int]]) -> bytes:
    """Emit 96 glyphs x 10 bytes: one blank row, then Bedstead's nine.

    The blank leading row is the layout `video_mode7.rs` indexes
    against. Each byte holds five pixels in its low bits, MSB leftmost.
    """
    table = bytearray()
    missing = []
    for code in range(FIRST_CODE, LAST_CODE + 1):
        codepoint = UK_DEVIATIONS.get(code, code)
        rows = glyphs.get(codepoint)
        if rows is None:
            missing.append((code, codepoint))
            rows = [0] * GLYPH_ROWS
        table.append(0x00)
        table.extend(rows)
    if missing:
        detail = ", ".join(f"${c:02X}->U+{u:04X}" for c, u in missing)
        raise SystemExit(f"error: no Bedstead glyph for: {detail}")
    assert len(table) == 96 * GLYPH_BYTES
    return bytes(table)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true",
                        help="verify the digest without writing the file")
    args = parser.parse_args()

    if not SOURCE.exists():
        raise SystemExit(f"error: missing {SOURCE}")

    table = build_table(parse_bedstead(SOURCE))
    digest = hashlib.sha256(table).hexdigest()

    if EXPECTED_SHA256 != "PLACEHOLDER" and digest != EXPECTED_SHA256:
        print(f"MISMATCH\n  expected {EXPECTED_SHA256}\n  got      {digest}",
              file=sys.stderr)
        return 1

    if args.check:
        print(f"ok: {len(table)} bytes, sha256 {digest}")
        return 0

    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_bytes(table)
    print(f"wrote {OUTPUT} ({len(table)} bytes)\nsha256 {digest}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
