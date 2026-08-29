import fs from 'fs';
import path from 'path';
import zlib from 'zlib';

function createAqroPng(size = 256) {
  // Create uncompressed RGBA pixel data
  const raw = Buffer.alloc(size * (size * 4 + 1));
  const bg = [10, 13, 20, 255]; // #0a0d14
  const border = [0, 245, 212, 255]; // #00f5d4
  const cyan = [0, 245, 212, 255];
  const purple = [139, 92, 246, 255];

  for (let y = 0; y < size; y++) {
    const rowOffset = y * (size * 4 + 1);
    raw[rowOffset] = 0; // Filter byte: None

    for (let x = 0; x < size; x++) {
      const pxOffset = rowOffset + 1 + x * 4;
      const dx = x - size / 2;
      const dy = y - size / 2;
      const dist = Math.sqrt(dx * dx + dy * dy);
      const margin = 20;

      // Rounded rectangle container
      const inBox = x >= margin && x <= size - margin && y >= margin && y <= size - margin;
      const onBorder = inBox && (x < margin + 6 || x > size - margin - 6 || y < margin + 6 || y > size - margin - 6);

      // Terminal prompt '>' symbol
      const inPrompt = (x >= 60 && x <= 110 && Math.abs(y - 128) <= (x - 60) && Math.abs(y - 128) >= (x - 76));
      // Cursor '_'
      const inCursor = (x >= 125 && x <= 185 && y >= 155 && y <= 170);
      // Top status dot
      const inDot = Math.sqrt((x - 55) * (x - 55) + (y - 45) * (y - 45)) <= 8;
      const inDot2 = Math.sqrt((x - 80) * (x - 80) + (y - 45) * (y - 45)) <= 8;

      if (inDot) {
        raw[pxOffset] = 244; raw[pxOffset+1] = 63; raw[pxOffset+2] = 94; raw[pxOffset+3] = 255;
      } else if (inDot2) {
        raw[pxOffset] = 245; raw[pxOffset+1] = 158; raw[pxOffset+2] = 11; raw[pxOffset+3] = 255;
      } else if (inPrompt) {
        raw[pxOffset] = cyan[0]; raw[pxOffset+1] = cyan[1]; raw[pxOffset+2] = cyan[2]; raw[pxOffset+3] = cyan[3];
      } else if (inCursor) {
        raw[pxOffset] = purple[0]; raw[pxOffset+1] = purple[1]; raw[pxOffset+2] = purple[2]; raw[pxOffset+3] = purple[3];
      } else if (onBorder) {
        raw[pxOffset] = border[0]; raw[pxOffset+1] = border[1]; raw[pxOffset+2] = border[2]; raw[pxOffset+3] = border[3];
      } else if (inBox) {
        raw[pxOffset] = bg[0]; raw[pxOffset+1] = bg[1]; raw[pxOffset+2] = bg[2]; raw[pxOffset+3] = bg[3];
      } else {
        raw[pxOffset] = 0; raw[pxOffset+1] = 0; raw[pxOffset+2] = 0; raw[pxOffset+3] = 0;
      }
    }
  }

  // PNG Signature
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

  // IHDR
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // 8 bits per channel
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0; // Deflate
  ihdr[11] = 0; // Filter
  ihdr[12] = 0; // Interlace
  const ihdrChunk = makeChunk('IHDR', ihdr);

  // IDAT
  const compressed = zlib.deflateSync(raw);
  const idatChunk = makeChunk('IDAT', compressed);

  // IEND
  const iendChunk = makeChunk('IEND', Buffer.alloc(0));

  return Buffer.concat([sig, ihdrChunk, idatChunk, iendChunk]);
}

function makeChunk(type, data) {
  const len = data.length;
  const chunk = Buffer.alloc(len + 12);
  chunk.writeUInt32BE(len, 0);
  chunk.write(type, 4, 4, 'ascii');
  data.copy(chunk, 8);
  const crc = crc32(chunk.subarray(4, len + 8));
  chunk.writeUInt32BE(crc >>> 0, len + 8);
  return chunk;
}

function crc32(buf) {
  let crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    crc ^= buf[i];
    for (let j = 0; j < 8; j++) {
      crc = (crc >>> 1) ^ (-(crc & 1) & 0xedb88320);
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function createIco(pngBuffer) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // Reserved
  header.writeUInt16LE(1, 2); // Icon
  header.writeUInt16LE(1, 4); // 1 Image

  const entry = Buffer.alloc(16);
  entry.writeUInt8(0, 0); // Width 256
  entry.writeUInt8(0, 1); // Height 256
  entry.writeUInt8(0, 2); // Palette
  entry.writeUInt8(0, 3); // Reserved
  entry.writeUInt16LE(1, 4); // Color planes
  entry.writeUInt16LE(32, 6); // Bits per pixel
  entry.writeUInt32LE(pngBuffer.length, 8); // Size
  entry.writeUInt32LE(22, 12); // Offset (6 + 16 = 22)

  return Buffer.concat([header, entry, pngBuffer]);
}

const png = createAqroPng(256);
const ico = createIco(png);

fs.writeFileSync('public/icon.png', png);
fs.writeFileSync('public/icon.ico', ico);
console.log('Successfully created public/icon.png and public/icon.ico');
