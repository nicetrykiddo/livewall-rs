(() => {
  "use strict";
  const canvas = document.getElementById("space");
  const ctx = canvas.getContext("2d", { alpha: false });
  if (!ctx) return;

  const sky = document.createElement("canvas");
  const backdrop = sky.getContext("2d", { alpha: false });
  if (!backdrop) return;

  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  const turn = 2 * Math.PI;
  const tilt = -.31;
  const cos = Math.cos(tilt), sin = Math.sin(tilt);
  const tracks = [
    { x: 1.68, y: .47, velocity: 1, offset: .14, color: "224, 172, 124", step: .052, dots: 33 },
    { x: 2.18, y: .59, velocity: -1, offset: 2.44, color: "137, 211, 225", step: .056, dots: 30 },
    { x: 2.74, y: .76, velocity: 2, offset: .53, color: "159, 145, 227", step: .031, dots: 27 }
  ];

  let w, h, cx, cy, radius, dpr, pending = 0;
  let seed = 227813;
  function random() {
    seed = (1664525 * seed + 1013904223) >>> 0;
    return seed / 4294967296;
  }
  const stars = Array.from({ length: 195 }, () => (
    [random(), random(), .45 + random() * .65, .12 + random() * .34]
  ));

  function glow(target, x, y, r, color, opacity) {
    const paint = target.createRadialGradient(x, y, 0, x, y, r);
    paint.addColorStop(0, `rgba(${color},${opacity})`);
    paint.addColorStop(1, `rgba(${color},0)`);
    target.fillStyle = paint;
    target.fillRect(x - r, y - r, r * 2, r * 2);
  }

  function paintSky() {
    backdrop.setTransform(dpr, 0, 0, dpr, 0, 0);
    backdrop.fillStyle = "#080a14";
    backdrop.fillRect(0, 0, w, h);
    glow(backdrop, cx, cy, Math.max(w, h) * .6, "82, 74, 143", .3);
    glow(backdrop, cx + radius, cy - radius, radius * 4, "42, 68, 121", .27);
    for (const [x, y, r, a] of stars) {
      backdrop.fillStyle = `rgba(204,224,248,${a})`;
      backdrop.beginPath();
      backdrop.arc(x * w, y * h, r, 0, turn);
      backdrop.fill();
    }
  }

  function resize() {
    dpr = Math.min(1.75, window.devicePixelRatio || 1);
    w = Math.max(1, window.innerWidth);
    h = Math.max(1, window.innerHeight);
    cx = w * (w > h ? .56 : .5);
    cy = h * .47;
    radius = Math.min(w * .154, h * .205);
    canvas.width = sky.width = Math.ceil(w * dpr);
    canvas.height = sky.height = Math.ceil(h * dpr);
    paintSky();
    draw(performance.now());
  }

  function position(track, a) {
    const ax = radius * track.x * Math.cos(a);
    const ay = radius * track.y * Math.sin(a);
    return [cx + ax * cos - ay * sin, cy + ax * sin + ay * cos];
  }

  function paintTracks(phase, front) {
    for (const t of tracks) {
      ctx.beginPath();
      ctx.ellipse(cx, cy, t.x * radius, t.y * radius, tilt, front ? 0 : Math.PI, front ? Math.PI : turn);
      ctx.strokeStyle = `rgba(${t.color},${front ? ".28" : ".18"})`;
      ctx.lineWidth = .9;
      ctx.stroke();
      const head = phase * t.velocity + t.offset;
      const sign = Math.sign(t.velocity);
      for (let n = t.dots; n >= 0; --n) {
        const a = head - t.step * n * sign;
        if ((Math.sin(a) >= 0) !== front) continue;
        const [x, y] = position(t, a);
        const power = (1 - n / (t.dots + 1)) ** 2.1;
        ctx.fillStyle = `rgba(${t.color},${power * (front ? .93 : .72)})`;
        ctx.beginPath();
        ctx.arc(x, y, Math.max(.75, power * Math.max(2.4, radius * .033)), 0, turn);
        ctx.fill();
        if (n === 0) glow(ctx, x, y, Math.max(14, radius * .29), t.color, .54);
      }
    }
  }

  function planet(phase) {
    ctx.save();
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, turn);
    ctx.clip();

    const dark = ctx.createRadialGradient(cx - radius * .61, cy - radius * .32, 0,
      cx + radius * .39, cy + radius * .15, radius * 1.34);
    dark.addColorStop(0, "#405582");
    dark.addColorStop(.34, "#243454");
    dark.addColorStop(.74, "#11192e");
    dark.addColorStop(1, "#0a0f20");
    ctx.fillStyle = dark;
    ctx.fillRect(cx - radius, cy - radius, radius * 2, radius * 2);
    ctx.translate(cx, cy);
    ctx.rotate(-.24);
    for (let j = -8; j <= 8; ++j) {
      const y = j * radius * .123 + Math.sin(phase + j * .37) * radius * .028;
      ctx.beginPath();
      ctx.moveTo(-radius * 1.24, y + radius * .06);
      ctx.bezierCurveTo(-radius * .42, y - radius * .37,
        radius * .45, y + radius * .21, radius * 1.26, y - radius * .09);
      ctx.strokeStyle = j % 3 === 0 ? "#c3d7eb31" : "#98aad121";
      ctx.lineWidth = Math.max(.6, radius * .019);
      ctx.stroke();
    }
    ctx.restore();

    const light = ctx.createLinearGradient(cx - radius, cy - radius, cx + radius, cy + radius);
    light.addColorStop(0, "#9dbbedc5");
    light.addColorStop(.55, "#354866");
    light.addColorStop(1, "#8c73ad1c");
    ctx.strokeStyle = light;
    ctx.lineWidth = Math.max(1.2, radius * .015);
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, turn);
    ctx.stroke();
  }

  function draw(now) {
    const phase = reduced.matches ? .8 : (now % 12000) / 12000 * turn;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.drawImage(sky, 0, 0, w, h);
    paintTracks(phase, false);
    planet(phase);
    paintTracks(phase, true);
  }

  function tick(now) {
    pending = 0;
    draw(now);
    if (!reduced.matches && !document.hidden) pending = requestAnimationFrame(tick);
  }

  function refresh() {
    if (pending) cancelAnimationFrame(pending);
    pending = 0;
    if (!document.hidden) tick(performance.now());
  }

  resize();
  refresh();
  window.addEventListener("resize", resize);
  document.addEventListener("visibilitychange", refresh);
  if (reduced.addEventListener) reduced.addEventListener("change", refresh);
  else reduced.addListener(refresh);
})();
