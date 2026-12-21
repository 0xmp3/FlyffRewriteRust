// Ours: exact picture comparison in Node (no image library): decodes the PNGs Playwright takes (8 bit, RGB or RGBA, not interlaced).

import { inflateSync } from 'node:zlib';

/** `{ width, height, channels, data }` of a Playwright screenshot. */
export function decodePng(buf) {
  let off = 8;
  let width = 0;
  let height = 0;
  let channels = 0;
  const idat = [];
  while (off < buf.length) {
    const len = buf.readUInt32BE(off);
    const type = buf.toString('latin1', off + 4, off + 8);
    const body = buf.subarray(off + 8, off + 8 + len);
    if (type === 'IHDR') {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      const [depth, colour, , , interlace] = body.subarray(8);
      channels = colour === 2 ? 3 : colour === 6 ? 4 : 0;
      if (depth !== 8 || !channels || interlace) throw new Error(`png: depth ${depth} colour ${colour} interlace ${interlace}`);
    } else if (type === 'IDAT') idat.push(body);
    off += 12 + len;
  }
  const raw = inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const data = new Uint8Array(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const src = y * (stride + 1) + 1;
    const dst = y * stride;
    for (let x = 0; x < stride; x++) {
      const a = x >= channels ? data[dst + x - channels] : 0;
      const b = y > 0 ? data[dst + x - stride] : 0;
      let p = 0;
      if (filter === 1) p = a;
      else if (filter === 2) p = b;
      else if (filter === 3) p = (a + b) >> 1;
      else if (filter === 4) {
        const c = x >= channels && y > 0 ? data[dst + x - stride - channels] : 0;
        const pa = Math.abs(b - c);
        const pb = Math.abs(a - c);
        const pc = Math.abs(a + b - 2 * c);
        p = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      data[dst + x] = (raw[src + x] + p) & 255;
    }
  }
  return { width, height, channels, data };
}

/** Every picture the same size: else every pixel would read as "left out" and a comparison could pass on nothing. */
function sameSize(imgs) {
  const [a] = imgs;
  for (const b of imgs) if (b.width !== a.width || b.height !== a.height) throw new Error(`pictures of different sizes: ${a.width}x${a.height} and ${b.width}x${b.height}`);
}

/** How two screenshots differ: the pixels whose largest channel difference is over `tolerance`, and the largest difference anywhere. */
export function diffPng(a, b, tolerance = 0) {
  if (a.equals(b)) return { changed: 0, max: 0 };
  const p = decodePng(a);
  const q = decodePng(b);
  if (p.width !== q.width || p.height !== q.height) throw new Error('pictures of different sizes');
  let changed = 0;
  let max = 0;
  for (let i = 0, j = 0; i < p.data.length; i += p.channels, j += q.channels) {
    const d = Math.max(Math.abs(p.data[i] - q.data[j]), Math.abs(p.data[i + 1] - q.data[j + 1]), Math.abs(p.data[i + 2] - q.data[j + 2]));
    if (d > max) max = d;
    if (d > tolerance) changed++;
  }
  return { changed, max };
}

/**
 * How two settled states differ, from several pictures of each: a pixel counts only where the pictures of each side agree with each
 * other (so a sparkle or an eye blink that runs without the clock is left out) and the two sides differ. `unstable`: the pixels left out.
 * `rects` (`[x, y, w, h]`, picture pixels) are left out too: characters, whose place the server decides even on a stopped clock.
 */
export function stableDiff(as, bs, tolerance = 0, rects = []) {
  const p = as.map(decodePng);
  const q = bs.map(decodePng);
  sameSize([...p, ...q]);
  const { width, height, channels: ca } = p[0];
  const cb = q[0].channels;
  const near = (x, y) => Math.max(Math.abs(x[0] - y[0]), Math.abs(x[1] - y[1]), Math.abs(x[2] - y[2])) <= tolerance;
  const skip = new Uint8Array(width * height);
  for (const [rx, ry, rw, rh] of rects)
    for (let y = Math.max(0, Math.floor(ry)); y < Math.min(height, Math.ceil(ry + rh)); y++)
      for (let x = Math.max(0, Math.floor(rx)); x < Math.min(width, Math.ceil(rx + rw)); x++) skip[y * width + x] = 1;
  let changed = 0;
  let unstable = 0;
  let max = 0;
  for (let i = 0; i < width * height; i++) {
    if (skip[i]) {
      unstable++;
      continue;
    }
    const pa = p.map((img) => img.data.subarray(i * ca, i * ca + 3));
    const pb = q.map((img) => img.data.subarray(i * cb, i * cb + 3));
    if (!pa.every((x) => near(x, pa[0])) || !pb.every((x) => near(x, pb[0]))) {
      unstable++;
      continue;
    }
    if (!near(pa[0], pb[0])) {
      changed++;
      max = Math.max(max, Math.abs(pa[0][0] - pb[0][0]), Math.abs(pa[0][1] - pb[0][1]), Math.abs(pa[0][2] - pb[0][2]));
    }
  }
  return { changed, unstable, max };
}

/**
 * Pictures of another client against references that move between visits (upstream's water, its animated models): `refs` are pictures
 * of the reference in two or more visits. Every pixel where the references disagree, and every pixel within `radius` of one, is left
 * out (`masked`): an animation is a region, and inside it the references agree now and then by chance. `rects` (`[x, y, w, h]`, in
 * picture pixels) are left out too: characters, whose place the server decides. The rest must match.
 */
export function maskedDiff(refs, others, tolerance = 0, radius = 8, rects = []) {
  const p = refs.map(decodePng);
  const q = others.map(decodePng);
  sameSize([...p, ...q]);
  const { width, height, channels: cp } = p[0];
  const cq = q[0].channels;
  const px = (img, c, i) => img.data.subarray(i * c, i * c + 3);
  const near = (x, y) => Math.max(Math.abs(x[0] - y[0]), Math.abs(x[1] - y[1]), Math.abs(x[2] - y[2])) <= tolerance;
  // the pixels the references (or the other client's own pictures) disagree on
  const moving = new Uint8Array(width * height);
  for (let i = 0; i < width * height; i++) {
    const a = px(p[0], cp, i);
    if (!p.every((img) => near(px(img, cp, i), a)) || !q.every((img) => near(px(img, cq, i), px(q[0], cq, i)))) moving[i] = 1;
  }
  for (const [rx, ry, rw, rh] of rects)
    for (let y = Math.max(0, Math.floor(ry)); y < Math.min(height, Math.ceil(ry + rh)); y++)
      for (let x = Math.max(0, Math.floor(rx)); x < Math.min(width, Math.ceil(rx + rw)); x++) moving[y * width + x] = 1;
  // grown by `radius` (a square, rows then columns)
  const rows = new Uint8Array(width * height);
  for (let y = 0; y < height; y++) {
    let last = -Infinity;
    for (let x = 0; x < width; x++) {
      if (moving[y * width + x]) last = x;
      if (x - last <= radius) rows[y * width + x] = 1;
    }
    last = Infinity;
    for (let x = width - 1; x >= 0; x--) {
      if (moving[y * width + x]) last = x;
      if (last - x <= radius) rows[y * width + x] = 1;
    }
  }
  const mask = new Uint8Array(width * height);
  for (let x = 0; x < width; x++) {
    let last = -Infinity;
    for (let y = 0; y < height; y++) {
      if (rows[y * width + x]) last = y;
      if (y - last <= radius) mask[y * width + x] = 1;
    }
    last = Infinity;
    for (let y = height - 1; y >= 0; y--) {
      if (rows[y * width + x]) last = y;
      if (last - y <= radius) mask[y * width + x] = 1;
    }
  }
  let changed = 0;
  let masked = 0;
  let max = 0;
  for (let i = 0; i < width * height; i++) {
    if (mask[i]) {
      masked++;
      continue;
    }
    const a = px(p[0], cp, i);
    const b = px(q[0], cq, i);
    if (!near(a, b)) {
      changed++;
      max = Math.max(max, Math.abs(a[0] - b[0]), Math.abs(a[1] - b[1]), Math.abs(a[2] - b[2]));
    }
  }
  return { changed, masked, max };
}
