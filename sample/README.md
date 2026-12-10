# LiveWall samples

- **Asterline** (`asterline.mp4`): a silent looping video.
- **Orbit** (`orbit.html`): a local Canvas animation with moving elliptical trails. Keep `orbit.css` and `orbit.js` beside it. It makes no network requests or external asset loads and also opens in a regular browser. With reduced motion it shows a still composition.

See the [project README](../README.md) for how to launch each wallpaper mode. Both samples use the project’s [MIT license](../LICENSE).

## Asterline

An eight-second nocturnal wallpaper loop for LiveWall. A moving highlight circles an eclipse above a mountain lake, with a shifting reflection below. The dark upper-left area leaves room for desktop icons.

- 1280 × 720 (16:9), 24 frames/s, 192 frames
- H.264 MP4, YUV 4:2:0, no audio track
- No downloads, fonts, stock imagery, or music are used to create the artwork

### Rebuild

Run with Python 3, NumPy, and FFmpeg with its `libx264` encoder available. These are rebuild dependencies only; the MP4 is ready to play.

```sh
python3 generate-asterline.py asterline.mp4
```

The generator uses a fixed seed and periodic movement. It writes frames 0–191 rather than writing the opening frame again at the end. Visual content is deterministic; encoder versions can produce different MP4 bytes. No third-party assets or libraries are bundled in this directory.

### Verify

```sh
ffprobe -v error -show_entries stream=codec_name,codec_type,width,height,pix_fmt,avg_frame_rate,nb_frames:format=duration,size -of json asterline.mp4
```

The source produces identical pixels at 0 and 8 seconds. In the shipped lossy encode, the last-to-first change averages under one gray level on a 320 × 180 decode. No duplicate end frame is included.
