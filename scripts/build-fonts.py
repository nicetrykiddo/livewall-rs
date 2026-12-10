#!/usr/bin/env python3
"""Rebuild the app-only 500 and 700 Manrope faces from a pinned upstream TTF.

Manual asset maintenance only; the app and Rust build never run this script.
Usage: python3 scripts/build-fonts.py '/path/to/Manrope[wght].ttf'
Requires FontTools 4.61.1. See src/gui/fonts/README.md for the exact source.
"""
import hashlib
from pathlib import Path
import sys

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont


FAMILY = "LiveWall UI"
SOURCE_SHA256 = "3ae11c49db0455a3cc33e37d380f20fdb8c7f8b41dc07625c177e3d87a9d6ae6"


def main():
    source = Path(sys.argv[1])
    if hashlib.sha256(source.read_bytes()).hexdigest() != SOURCE_SHA256:
        raise SystemExit("Unexpected Manrope source file. Use the pinned source in the README.")
    output = Path(__file__).resolve().parents[1] / "src/gui/fonts"
    for weight, style in ((500, "Medium"), (700, "Bold")):
        font = TTFont(source, recalcTimestamp=False)
        face = instantiateVariableFont(font, {"wght": weight}, inplace=True,
                                       updateFontNames=True, static=True)
        # A private family name prevents a user-installed Manrope from changing
        # the shipped face; retain the original copyright, terms and character set.
        renamed = {
            1: FAMILY, 2: style, 3: f"{FAMILY};Manrope-b31870a;{style}",
            4: f"{FAMILY} {style}", 6: f"LiveWallUI-{style}", 16: FAMILY,
            17: style, 21: FAMILY, 22: style,
        }
        table = face["name"]
        platforms = {(r.platformID, r.platEncID, r.langID) for r in table.names if r.nameID == 1}
        table.names = [r for r in table.names if r.nameID not in renamed and r.nameID != 25]
        for platform, encoding, lang in sorted(platforms):
            for key, value in renamed.items():
                table.setName(value, key, platform, encoding, lang)
        face.save(output / f"LiveWallUI-{style}.ttf")


if __name__ == "__main__":
    main()
