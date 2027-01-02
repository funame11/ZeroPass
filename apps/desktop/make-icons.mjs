// Draws every icon file from src-tauri/icons/icon.svg (icon-small.svg up to
// 32 pixels), for the desktop application, the setup and the browser
// extension. Run by hand after changing a drawing; uses the Edge of Windows.
//
//   cd apps/desktop && node make-icons.mjs

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { chromium } from "playwright-core";

const icons = join(import.meta.dirname, "src-tauri", "icons");
const extension = join(import.meta.dirname, "..", "extension", "public", "icon");

const browser = await chromium.launch({ channel: "msedge", headless: true });
const page = await browser.newPage();

/** The icon as a PNG of `size` pixels. */
async function draw(size) {
  const svg = readFileSync(join(icons, size <= 32 ? "icon-small.svg" : "icon.svg"), "utf8");
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(`<style>body{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>${svg}`);
  return page.screenshot({ omitBackground: true });
}

const sizes = [16, 24, 32, 48, 64, 128, 256, 512, 1024];
const png = new Map();
for (const size of sizes) png.set(size, await draw(size));
await browser.close();

/** A Windows icon: a directory of PNG pictures. */
function ico(of) {
  const head = Buffer.alloc(6 + 16 * of.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(of.length, 4);
  let offset = head.length;
  of.forEach((size, index) => {
    const at = 6 + 16 * index;
    const data = png.get(size);
    head[at] = head[at + 1] = size % 256; // 256 is written as 0
    head.writeUInt16LE(1, at + 4);
    head.writeUInt16LE(32, at + 6);
    head.writeUInt32LE(data.length, at + 8);
    head.writeUInt32LE(offset, at + 12);
    offset += data.length;
  });
  return Buffer.concat([head, ...of.map((size) => png.get(size))]);
}

/** A macOS icon: PNG pictures, each under the name of its size. */
function icns(of) {
  const parts = of.map(([name, size]) => {
    const head = Buffer.alloc(8);
    head.write(name, "latin1");
    head.writeUInt32BE(8 + png.get(size).length, 4);
    return Buffer.concat([head, png.get(size)]);
  });
  const body = Buffer.concat(parts);
  const head = Buffer.alloc(8);
  head.write("icns", "latin1");
  head.writeUInt32BE(8 + body.length, 4);
  return Buffer.concat([head, body]);
}

writeFileSync(join(icons, "32x32.png"), png.get(32));
writeFileSync(join(icons, "128x128.png"), png.get(128));
writeFileSync(join(icons, "icon.png"), png.get(512));
writeFileSync(join(icons, "icon.ico"), ico([16, 24, 32, 48, 64, 256]));
writeFileSync(
  join(icons, "icon.icns"),
  icns([["ic11", 32], ["ic12", 64], ["ic07", 128], ["ic13", 256], ["ic08", 256], ["ic14", 512], ["ic09", 512], ["ic10", 1024]]),
);
mkdirSync(extension, { recursive: true });
for (const size of [16, 32, 48, 128]) writeFileSync(join(extension, `${size}.png`), png.get(size));
