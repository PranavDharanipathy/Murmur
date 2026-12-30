// Reads the PNG files that browsers make of a page: 8 bits a channel, with or without alpha, not interlaced.
import { crc32, deflateSync, inflateSync } from "node:zlib";

export function pixels(file) {
  const parts = [];
  let width, height, channels;
  for (let at = 8; at < file.length;) {
    const size = file.readUInt32BE(at), kind = file.toString("latin1", at + 4, at + 8), data = file.subarray(at + 8, at + 8 + size);
    if (kind === "IHDR") {
      [width, height] = [data.readUInt32BE(0), data.readUInt32BE(4)];
      channels = { 2: 3, 6: 4 }[data[9]];
      if (data[8] !== 8 || !channels || data[12]) throw new Error("a kind of PNG that this program cannot read");
    }
    if (kind === "IDAT") parts.push(data);
    at += size + 12;
  }
  const raw = inflateSync(Buffer.concat(parts)), line = width * channels, all = Buffer.alloc(line * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (line + 1)], from = y * (line + 1) + 1, to = y * line;
    for (let x = 0; x < line; x++) {
      const a = x >= channels ? all[to + x - channels] : 0, b = y ? all[to + x - line] : 0, c = x >= channels && y ? all[to + x - line - channels] : 0;
      const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
      const guess = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter];
      all[to + x] = raw[from + x] + guess;
    }
  }
  // A part of the picture as a PNG file
  const cut = (left, top, w, h) => {
    const rows = Buffer.alloc((w * 3 + 1) * h);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) for (let c = 0; c < 3; c++) rows[y * (w * 3 + 1) + 1 + x * 3 + c] = all[((top + y) * width + left + x) * channels + c];
    const part = (kind, data) => { const b = Buffer.concat([Buffer.alloc(4), Buffer.from(kind), data, Buffer.alloc(4)]); b.writeUInt32BE(data.length, 0); b.writeUInt32BE(crc32(b.subarray(4, -4)), b.length - 4); return b; };
    const head = Buffer.alloc(13); head.writeUInt32BE(w, 0); head.writeUInt32BE(h, 4); head[8] = 8; head[9] = 2;
    return Buffer.concat([file.subarray(0, 8), part("IHDR", head), part("IDAT", deflateSync(rows)), part("IEND", Buffer.alloc(0))]);
  };
  return { width, height, cut, at: (x, y) => { const i = (y * width + x) * channels; return [all[i], all[i + 1], all[i + 2]]; } };
}
export function light([r, g, b]) {
  const [x, y, z] = [r, g, b].map(v => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4);
  return .2126 * x + .7152 * y + .0722 * z;
}
export const contrast = (a, b) => { const [x, y] = [light(a), light(b)].sort((m, n) => n - m); return (x + .05) / (y + .05); };
