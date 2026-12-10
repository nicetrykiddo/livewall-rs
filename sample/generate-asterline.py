#!/usr/bin/env python3
"""Render Asterline, an original procedural eight-second desktop loop."""
import argparse
import math
from pathlib import Path
import shlex
import subprocess

import numpy as np

WIDTH, HEIGHT, FPS, FRAMES = 1280, 720, 24, 192
TAU = math.tau
HORIZON = 447


def smoothstep(a, b, x):
    u = np.clip((x - a) / (b - a), 0, 1)
    return u * u * (3 - 2 * u)


def mix(rgb1, rgb2, progress):
    return np.array(rgb1, np.float32) + (np.array(rgb2, np.float32) - rgb1) * progress[..., None]


class Asterline:
    """A night eclipse, three mountain silhouettes, and a lake reflecting the rim."""

    def __init__(self):
        self.x, self.y = np.meshgrid(np.arange(WIDTH, dtype=np.float32), np.arange(HEIGHT, dtype=np.float32))
        self.x0, self.y0, self.r = 753, 259, 146
        self.dx, self.dy = self.x - self.x0, self.y - self.y0
        distance = np.sqrt(self.dx ** 2 + self.dy ** 2)
        self.distance = distance
        self.azimuth = np.arctan2(self.dy, self.dx)
        edge = self.distance - self.r
        self.rim_breadth = np.exp(-np.abs(edge) / 4.5)
        self.rim_core = np.exp(-0.5 * (edge / 1.07) ** 2)
        self.rim_air = np.exp(-np.abs(edge) / 27.0)
        self.earth_shadow = smoothstep(-1.6, 1.6, edge)
        self.terrain_cover = np.ones((HEIGHT, WIDTH), dtype=np.float32)
        t_edge = smoothstep(255, HORIZON + 60, self.y)
        sky = mix((5, 9, 17), (22, 40, 54), t_edge)
        twilight = np.exp(-0.5 * (((self.x - 764) / 488) ** 2 + ((self.y - 399) / 129) ** 2))
        sky += twilight[..., None] * np.array((8, 13, 18), np.float32)
        sky += self.airlight(self.x, self.y, self.x0, self.y0, 245, 134)[..., None] * np.array((6, 8, 11), np.float32)

        rng = np.random.default_rng(2048)
        print_grain = rng.standard_normal((HEIGHT, WIDTH), dtype=np.float32) * .62
        self.grain = print_grain
        self.sky = sky
        for _ in range(230):
            sx, sy = int(rng.uniform(80, WIDTH - 28)), int(rng.uniform(15, HORIZON - 40))
            if distance[sy, sx] < self.r + 10:
                continue
            sz = int(rng.integers(1, 3)); star = rng.uniform(11, 44) * (1 - .55 * (sy / HORIZON))
            sky[sy, sx] += star * np.array((.8, .96, 1.1))
            if sz == 2 and star > 28:
                sky[sy - 1:sy + 2, sx - 1:sx + 2] += star * .08

        crest = [
            [(0, 440), (105, 430), (195, 412), (271, 428), (340, 400), (400, 412), (484, 435), (548, 442), (639, 450), (720, 454), (810, 454), (908, 449), (963, 440), (1021, 413), (1098, 415), (1160, 387), (1280, 418)],
            [(0, 407), (89, 401), (154, 378), (224, 395), (261, 405), (318, 389), (357, 398), (429, 420), (499, 447), (565, 453), (690, 462), (781, 465), (903, 461), (986, 453), (1030, 453), (1106, 433), (1162, 423), (1280, 446)],
            [(0, 419), (114, 429), (173, 439), (250, 435), (302, 449), (381, 457), (425, 461), (511, 472), (608, 472), (690, 473), (774, 473), (887, 476), (958, 465), (1019, 462), (1079, 446), (1176, 458), (1280, 445)],
        ]
        for i, profile in enumerate(crest):
            xx, yy = np.array(profile).T
            ridge = np.interp(np.arange(WIDTH), xx, yy)
            jagged = rng.uniform(-1, 1, 81)
            ridge += np.interp(np.arange(WIDTH), np.linspace(0, WIDTH, 81), jagged) * (5.5 - i * 1.5)
            ridge += np.sin(np.arange(WIDTH) * (.105 + .031 * i)) * (1.75 - i * .18)
            dy = self.y - ridge[None, :]
            mountain = smoothstep(-.64, .64, dy)
            tint = np.array(((19, 32, 42), (14, 25, 34), (8, 15, 24))[i], np.float32)
            flank = np.exp(-np.maximum(dy, 0) / (15 + i * 8))
            tint = tint[None, None, :] + flank[..., None] * np.array((.7, 1.9, 2.4), np.float32)
            sky += (tint - sky) * mountain[..., None]
            self.terrain_cover *= 1 - mountain

        self.water_top = 475
        self.w_x = self.x[self.water_top:]
        self.w_y = self.y[self.water_top:] - self.water_top
        self.w_dist = self.w_y / (HEIGHT - self.water_top - 1)
        self.water = mix((10, 22, 31), (4, 10, 18), self.w_dist ** .65)
        self.water_edge = smoothstep(0, 13, self.w_y)
        self.water_domain = np.exp(-((self.w_x - self.x0) / (144.0 + self.w_y * .9)) ** 2)
        self.water += self.water_domain[..., None] * np.exp(-self.w_y / 172)[..., None] * np.array((2, 9, 12), np.float32)
        xv = (self.x - WIDTH * .54) / (WIDTH * .66)
        yv = (self.y - HEIGHT * .49) / (HEIGHT * .77)
        self.vignette = np.clip(1.03 - .36 * (xv ** 2 + yv ** 2), .39, 1)
        # Reflection from the descending light column. Darker undertones keep
        # the watermark area readable without adding any actual label.
        self.band = np.sin(self.w_y * .42 - np.sqrt(self.w_y + 11) * 11.7)

    @staticmethod
    def airlight(x, y, x0, y0, sx, sy):
        return np.exp(-.5 * (((x - x0) / sx) ** 2 + ((y - y0) / sy) ** 2))

    def frame(self, index):
        phase = (index % FRAMES) * TAU / FRAMES
        a = self.azimuth
        # Everything varies with integer multiples of phase; t=8 returns t=0.
        apparent = .28 + .55 * (.5 + .5 * np.cos(a - .48 + .32 * np.sin(phase))) ** 1.1
        facets = .82 + .18 * np.sin(a * 11.0 + .85 * np.sin(phase * 2 - a))
        spark = np.maximum(0, np.cos(a - phase + .7)) ** 48
        companion = np.maximum(0, np.cos(a - phase - 2.05)) ** 29
        energy = (apparent * facets + spark * 1.09 + companion * .53) * self.terrain_cover
        glow = (self.rim_core * 1.0 + self.rim_breadth * .37 + self.rim_air * .12)
        hue = .5 + .5 * np.cos(a - .65 + .35 * np.sin(phase))
        color = mix((74, 162, 199), (238, 166, 89), hue ** 1.2)
        dark_orb = mix((5, 11, 22), (15, 24, 34), np.clip((self.dy + 132) / 280, 0, 1))
        lateral = np.clip((self.dx + self.r) / (self.r * 2), 0, 1)
        dark_orb += np.maximum(0, lateral - .36)[..., None] * np.array((.5, 2, 3.8), np.float32)
        sky = self.sky * self.earth_shadow[..., None] + dark_orb * (1 - self.earth_shadow[..., None])
        sky += (glow * energy)[..., None] * color
        sky += (spark * self.rim_air)[..., None] * np.array((11, 6, 3), np.float32)

        waves = .52 + .48 * np.cos(.20 * self.w_y - 2 * phase + .006 * self.w_x +
                                    .88 * np.sin(.012 * self.w_x + phase))
        curved = .5 + .5 * np.sin(.34 * self.w_y + 3 * phase + .005 * self.w_x +
                                 np.sin(self.w_x * .010 - phase * 2))
        shimmer = np.maximum(0, .40 * self.band + waves * .66 + curved * .20 - .25) ** 2
        light_x = self.x0 + 46 * np.sin(phase - .65)
        projection = np.exp(-((self.w_x - light_x - 13 * np.sin(self.w_y * .034 + phase)) /
                              (28 + .54 * self.w_y)) ** 2)
        amber_column = shimmer * projection * (1 - .50 * self.w_dist)
        silver_air = (np.maximum(0, curved - .57) + .11 * waves) * self.water_domain
        lit = self.water + amber_column[..., None] * np.array((80, 68, 39), np.float32)
        lit += silver_air[..., None] * np.array((15, 23, 37), np.float32)
        lit += (waves ** 5 * .9 * self.w_dist)[..., None] * np.array((5, 9, 13), np.float32)
        sky[self.water_top:] += (lit - sky[self.water_top:]) * self.water_edge[..., None]
        sky *= self.vignette[..., None]
        sky += self.grain[..., None]
        return np.clip(np.rint(sky), 0, 255).astype(np.uint8)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, nargs="?", default=Path("asterline.mp4"))
    args = parser.parse_args()
    command = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
               "-f", "rawvideo", "-pix_fmt", "rgb24", "-video_size", f"{WIDTH}x{HEIGHT}",
               "-framerate", str(FPS), "-i", "pipe:0", "-an", "-c:v", "libx264",
               "-preset", "medium", "-crf", "20", "-maxrate", "2M", "-bufsize", "4M",
               "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709",
               "-color_trc", "bt709", "-movflags", "+faststart", str(args.output)]
    print(shlex.join(command), flush=True)
    artwork = Asterline()
    with subprocess.Popen(command, stdin=subprocess.PIPE) as ffmpeg:
        for n in range(FRAMES):
            ffmpeg.stdin.write(artwork.frame(n).tobytes())
        ffmpeg.stdin.close()
        if ffmpeg.wait() != 0:
            raise SystemExit("FFmpeg encode failed")
    print(f"Wrote {args.output}: {args.output.stat().st_size:,} bytes")


if __name__ == "__main__":
    main()
