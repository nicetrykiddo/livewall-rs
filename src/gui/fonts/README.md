# LiveWall UI typeface

LiveWall UI is derived from **Manrope** by the Manrope Project Authors, under
the [SIL Open Font License 1.1](OFL-Manrope.txt). The app bundles only the
Medium (500) and Bold (700) static instances. The family is renamed so GTK
won't accidentally use a different Manrope installed on the system.

Source: [Google Fonts, pinned revision b31870a](https://github.com/google/fonts/tree/b31870aff700ab7a1d74fa0c6887d95beb9e0037/ofl/manrope).
Download the [exact variable source](https://raw.githubusercontent.com/google/fonts/b31870aff700ab7a1d74fa0c6887d95beb9e0037/ofl/manrope/Manrope%5Bwght%5D.ttf)
and run `python3 scripts/build-fonts.py '/path/to/Manrope[wght].ttf'` with
FontTools 4.61.1. No Python, downloading, or system font install is needed
to build or run LiveWall. The font license is also available with
`livewall --font-license`.
