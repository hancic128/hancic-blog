// 寒蝉 Hancic 品牌资产 —— 全套生成器（v3 · 蝉形 H · 墨灰）
// 输出到 hancic-blog 主题静态目录 themes/modern/static/brand/
const sharp = require('sharp');
const fs = require('fs');
const path = require('path');
const M = require('./mark.js');

const REPO = '/root/repos/hancic-blog';
const DEST = path.join(REPO, 'themes/modern/static/brand');
fs.mkdirSync(path.join(DEST, 'legacy'), { recursive: true });

const { INK, INK_DARK, PAPER, PAPER_DARK } = M;

// ---------- 图标底板 ----------
// 圆角方块：暖白底 + 墨灰标志（对浅色 UI 可读）
const TILE = { bg: PAPER, ink: INK, radius: 0.225, pad: 0.12 };
const tile = M.tileSvg({ ...TILE, size: 0 });
const tileDark = M.tileSvg({ bg: PAPER_DARK, ink: INK_DARK, radius: 0.225, pad: 0.12, size: 0 });

async function main() {

async function png(svg, size, file) {
  const buf = await sharp(Buffer.from(svg), { density: 384 }).resize(size, size, { fit: 'contain' }).png({ compressionLevel: 9 }).toBuffer();
  fs.writeFileSync(path.join(DEST, file), buf);
}

// ---------- 矢量 ----------
fs.writeFileSync(path.join(DEST, 'mark.svg'), M.markSvg() + '\n');
fs.writeFileSync(path.join(DEST, 'mark-dark.svg'), M.markSvg({ ink: INK_DARK }) + '\n');
// 单色版（currentColor），供主题内联使用
fs.writeFileSync(path.join(DEST, 'mark-mono.svg'), M.markSvg({ ink: 'currentColor' }) + '\n');
fs.writeFileSync(path.join(DEST, 'favicon.svg'), tile + '\n');

// ---------- 光栅图标 ----------
await png(tile, 16, 'favicon-16.png');
await png(tile, 32, 'favicon-32.png');
await png(tile, 48, 'favicon-48.png');
await png(tile, 96, 'favicon-96.png');
await png(tile, 192, 'icon-192.png');
await png(tile, 512, 'icon-512.png');
// iOS 主屏：满幅不透明（系统切圆角）
await png(M.tileSvg({ bg: PAPER, ink: INK, radius: 0, pad: 0.12 }), 180, 'apple-touch-icon.png');
// maskable：标志缩进安全圆（直径 80%）
{
  const S = 512;
  const bbox = { x: 110, y: 23, w: 292, h: 426 };
  const sc = (S * 0.80 * 0.90) / Math.max(bbox.w, bbox.h);
  const offX = (S - bbox.w * sc) / 2, offY = (S - bbox.h * sc) / 2;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${S} ${S}">
  <rect width="${S}" height="${S}" fill="${PAPER}"/>
  <g transform="translate(${offX - bbox.x * sc} ${offY - bbox.y * sc}) scale(${sc})">${M.markBody({ ink: INK })}</g>
</svg>`;
  await png(svg, 512, 'icon-maskable-512.png');
}
// 头像：社交账号 / 作者卡片
await png(tile, 512, 'avatar.png');

// ---------- favicon.ico：16/32/48 PNG 内嵌 ----------
{
  const sizes = [16, 32, 48];
  const frames = [];
  for (const s of sizes) {
    const b = await sharp(Buffer.from(tile), { density: 384 }).resize(s, s).png({ compressionLevel: 9 }).toBuffer();
    frames.push({ size: s, data: b });
  }
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); header.writeUInt16LE(1, 2); header.writeUInt16LE(frames.length, 4);
  const dir = Buffer.alloc(16 * frames.length);
  let off = 6 + 16 * frames.length;
  frames.forEach((f, i) => {
    const o = i * 16;
    dir[o] = f.size >= 256 ? 0 : f.size;
    dir[o + 1] = f.size >= 256 ? 0 : f.size;
    dir.writeUInt16LE(1, o + 4); dir.writeUInt16LE(32, o + 6);
    dir.writeUInt32LE(f.data.length, o + 8); dir.writeUInt32LE(off, o + 12);
    off += f.data.length;
  });
  fs.writeFileSync(path.join(DEST, 'favicon.ico'), Buffer.concat([header, dir, ...frames.map(f => f.data)]));
}

// ---------- PWA manifest（相对路径） ----------
fs.writeFileSync(path.join(DEST, 'site.webmanifest'), JSON.stringify({
  name: '寒蝉 Hancic', short_name: '寒蝉',
  description: '文明其精神，野蛮其体魄，抛弃幻想，实事求是',
  start_url: './', scope: './', display: 'standalone',
  background_color: PAPER, theme_color: INK,
  icons: [
    { src: './favicon-96.png', sizes: '96x96', type: 'image/png' },
    { src: './icon-192.png', sizes: '192x192', type: 'image/png', purpose: 'any' },
    { src: './icon-512.png', sizes: '512x512', type: 'image/png', purpose: 'any' },
    { src: './icon-maskable-512.png', sizes: '512x512', type: 'image/png', purpose: 'maskable' },
  ],
}, null, 2) + '\n');

// 移除旧的 favicon.ico（根路径的旧文件，避免残留）
const legacyIco = path.join(REPO, 'themes/modern/static/favicon.ico');
if (fs.existsSync(legacyIco)) { fs.unlinkSync(legacyIco); console.log('removed old static/favicon.ico'); }

console.log('favicon.ico bytes:', fs.statSync(path.join(DEST, 'favicon.ico')).size);
console.log('assets ->', DEST);
}

main().catch(e => { console.error(e); process.exit(1); });
