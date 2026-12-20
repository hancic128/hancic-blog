// 寒蝉 Hancic 品牌资产生成器（唯一定义源：scripts/brand/mark.js）。
//
// 为什么要有这个脚本：favicon / app icon 等资产一旦靠手工导出，换个尺寸就要重画一遍，
// 久了必然走形。所有光栅资产都从 mark.js 的同一份 SVG 导出。
//
// 依赖：scripts/raster 里现成的 @resvg/resvg-js（不引入 sharp，避免多一个带平台二进制的依赖）。
// 用法：node scripts/brand/build.mjs
// 输出：themes/modern/static/brand/
//
// 注意：SVG 根节点自带 width/height（512），resvg 用 zoom 缩放；不要删掉宽高——
// 删了 resvg 会按 viewBox 的默认 1:1 处理，渲染出来是错的。
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';

const require = createRequire(import.meta.url);
const { Resvg } = require('../raster/node_modules/@resvg/resvg-js');
const M = require('./mark.js');

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const DEST = join(ROOT, 'themes', 'modern', 'static', 'brand');
mkdirSync(join(DEST, 'legacy'), { recursive: true });

const INK = M.INK;
const PAPER = M.PAPER;
const BRAND = M.BRAND;
const BASE = 512; // tileSvg / favicon 渲染基准尺寸

/** SVG → PNG：按目标像素宽与基准 512 的比值缩放 */
function png(svg, size, file) {
  const resvg = new Resvg(svg, { fitTo: { mode: 'zoom', value: size / BASE } });
  writeFileSync(join(DEST, file), resvg.render().asPng());
}

// ---- 矢量资产 ----
writeFileSync(join(DEST, 'mark.svg'), M.markSvg({ ink: INK, accent: BRAND }) + '\n');
writeFileSync(join(DEST, 'mark-mono.svg'), M.markSvg({ ink: 'currentColor', accent: null }) + '\n');

const TILE_PAD = 0.16; // 图形占底板宽度的比例
const tile = M.tileSvg({ bg: INK, fg: PAPER, accent: BRAND, pad: TILE_PAD, size: BASE });
writeFileSync(join(DEST, 'favicon.svg'), tile + '\n');

// 页头回退用的内联 SVG：由 mark.js 生成并**直接写入模板**（两个标记注释之间），
// 这样改图形只需改 mark.js 一个地方，重跑本脚本即可同步，不会忘记手抄。
const inline = M.markSvg({ ink: 'currentColor', accent: 'var(--accent)' })
  .match(/\s*<path[^>]*\/>/g).map((s) => '        ' + s.trim()).join('\n');
const inlineBlock = `<span class="site-mark" aria-hidden="true">\n`
  + `      {# 内联路径：currentColor 跟随明暗，var(--accent) 跟随主题强调色 #}\n`
  + `      <svg xmlns="http://www.w3.org/2000/svg" viewBox="116 76 280 352" width="30" height="30">\n`
  + inline + `\n      </svg>\n`
  + `    </span>`;
const TPL = join(ROOT, 'themes', 'modern', 'templates', 'partials', 'header.html');
{
  const src = readFileSync(TPL, 'utf8');
  const START = '{# brand:mark:start #}', END = '{# brand:mark:end #}';
  const re = new RegExp(`${START}[\\s\\S]*?${END}`);
  if (!re.test(src)) throw new Error(`模板缺少标记注释：${START} … ${END}`);
  writeFileSync(TPL, src.replace(re, `${START}\n    ${inlineBlock}\n    ${END}`));
}
writeFileSync(join(DEST, 'mark-inline.html'), inlineBlock + '\n');

// ---- 光栅图标 ----
// 圆角底板：浏览器标签页 / PWA any
png(tile, 16, 'favicon-16.png');
png(tile, 32, 'favicon-32.png');
png(tile, 48, 'favicon-48.png');
png(tile, 96, 'favicon-96.png');
png(tile, 192, 'icon-192.png');
png(tile, 512, 'icon-512.png');
// 满幅方图：iOS 主屏图标要求不透明，由系统自己切圆角
png(M.tileSvg({ bg: INK, fg: PAPER, accent: BRAND, pad: TILE_PAD, radius: 0, size: BASE }),
  180, 'apple-touch-icon.png');
// maskable：图形缩进安全圆（直径 80%），供 Android 自适应图标裁切
{
  const S = BASE;
  const half = Math.hypot(M.BOX.w / 2, M.BOX.h / 2);
  const sc = (S * 0.8 / 2 * 0.92) / half;
  const off = (S - M.BOX.w * sc) / 2;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${S}" height="${S}" viewBox="0 0 ${S} ${S}">
  <rect width="${S}" height="${S}" fill="${INK}"/>
  <g transform="translate(${off} ${off}) scale(${sc}) translate(${-M.BOX.x} ${-M.BOX.y})">
    ${M.markBody({ ink: PAPER, accent: BRAND })}
  </g>
</svg>`;
  png(svg, 512, 'icon-maskable-512.png');
}
// 头像：与 icon-512 同源，供社交账号/作者卡片
png(tile, 512, 'avatar.png');

// ---- favicon.ico：16/32/48 三档 PNG 内嵌 ----
// 现代浏览器都直接吃 PNG 内嵌帧；不嵌 BMP 以免体积翻倍且要自己压 1-bit 透明。
{
  const sizes = [16, 32, 48];
  const frames = sizes.map((s) => {
    const resvg = new Resvg(tile, { fitTo: { mode: 'zoom', value: s / BASE } });
    return { size: s, data: resvg.render().asPng() };
  });
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(frames.length, 4);
  const dir = Buffer.alloc(16 * frames.length);
  let offset = 6 + 16 * frames.length;
  frames.forEach((f, i) => {
    const o = i * 16;
    dir[o] = f.size >= 256 ? 0 : f.size;
    dir[o + 1] = f.size >= 256 ? 0 : f.size;
    dir.writeUInt16LE(1, o + 4);
    dir.writeUInt16LE(32, o + 6);
    dir.writeUInt32LE(f.data.length, o + 8);
    dir.writeUInt32LE(offset, o + 12);
    offset += f.data.length;
  });
  writeFileSync(join(DEST, 'favicon.ico'), Buffer.concat([header, dir, ...frames.map((f) => f.data)]));
}

// ---- PWA manifest（相对路径：随主题目录移动 / 子路径部署都不失效）----
writeFileSync(join(DEST, 'site.webmanifest'), JSON.stringify({
  name: '寒蝉 Hancic',
  short_name: '寒蝉',
  description: '文明其精神，野蛮其体魄，抛弃幻想，实事求是',
  start_url: './',
  scope: './',
  display: 'standalone',
  background_color: PAPER,
  theme_color: INK,
  icons: [
    { src: './favicon-96.png', sizes: '96x96', type: 'image/png' },
    { src: './icon-192.png', sizes: '192x192', type: 'image/png', purpose: 'any' },
    { src: './icon-512.png', sizes: '512x512', type: 'image/png', purpose: 'any' },
    { src: './icon-maskable-512.png', sizes: '512x512', type: 'image/png', purpose: 'maskable' },
  ],
}, null, 2) + '\n');

// ---- 分享卡片（OG 1200×630）与横版锁定组合 ----
// 用 resvg 直接画 SVG（不用浏览器）：OG 卡是「定稿的静态图」，不是网页，
// SVG 排版可控、结果可复现，也不引入 playwright 依赖。
// 中文字体：Noto Serif SC 衬线（标题的 editorial 气质），首次运行自动下载到
// scripts/raster/fonts/ 并缓存（该目录不入库，与 bake_diagrams.py 同一约定）。
const FONT_DIR = join(ROOT, 'scripts', 'raster', 'fonts');
const SERIF = [
  join(FONT_DIR, 'NotoSerifSC_400Regular.ttf'),
  join(FONT_DIR, 'NotoSerifSC_700Bold.ttf'),
];
const FONT_URL = 'https://cdn.jsdelivr.net/npm/@expo-google-fonts/noto-serif-sc@0.2.3/';
const FONT_NAMES = ['NotoSerifSC_400Regular.ttf', 'NotoSerifSC_700Bold.ttf'];

async function ensureFonts() {
  mkdirSync(FONT_DIR, { recursive: true });
  for (const name of FONT_NAMES) {
    const path = join(FONT_DIR, name);
    try {
      if (readFileSync(path).subarray(0, 4).toString('latin1') === 'OTTO') continue;
    } catch { /* 不存在，下面下载 */ }
    process.stdout.write(`下载字体 ${name} … `);
    const res = await fetch(FONT_URL + name);
    if (!res.ok) throw new Error(`字体下载失败 ${name}: HTTP ${res.status}`);
    writeFileSync(path, Buffer.from(await res.arrayBuffer()));
    console.log('完成');
  }
}

/** 带字体的 SVG 渲染 */
function renderWithFont(svg, file) {
  const resvg = new Resvg(svg, { font: { fontFiles: SERIF, loadSystemFonts: false } });
  writeFileSync(join(DEST, file), resvg.render().asPng());
}

function ogSvg({ dark }) {
  const fg = dark ? PAPER : INK;
  const muted = dark ? '#8F8D89' : '#6B6A66';
  const bg = dark ? '#101114' : PAPER;
  const accent = dark ? '#818CF8' : BRAND;
  const line = dark ? '#27272B' : '#E7E5E0';
  const mark = dark
    ? M.markSvg({ ink: PAPER, accent: accent })
    : M.markSvg({ ink: INK, accent: BRAND });
  const markInner = mark.match(/<path[^>]*\/>/g).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
  <rect width="1200" height="630" fill="${bg}"/>
  <rect width="12" height="630" fill="${accent}"/>
  <g transform="translate(72 62) scale(${58 / M.BOX.w}) translate(${-M.BOX.x} ${-M.BOX.y})">${markInner}</g>
  <text x="150" y="100" font-family="Noto Serif SC" font-size="18" letter-spacing="6.5" fill="${muted}">HANCIC</text>
  <text x="72" y="298" font-family="Noto Serif SC" font-size="132" font-weight="700" letter-spacing="4" fill="${fg}">寒蝉</text>
  <rect x="72" y="332" width="120" height="5" fill="${accent}"/>
  <text x="72" y="404" font-family="Noto Serif SC" font-size="31" fill="${muted}">文明其精神，野蛮其体魄</text>
  <text x="72" y="454" font-family="Noto Serif SC" font-size="31" fill="${muted}">抛弃幻想，实事求是</text>
  <text x="72" y="566" font-family="Noto Serif SC" font-size="20" letter-spacing="1" fill="${muted}">blog.hancic.site</text>
  <rect x="952" y="526" width="176" height="48" rx="24" fill="none" stroke="${line}"/>
  <text x="1040" y="556" font-family="Noto Serif SC" font-size="18" text-anchor="middle" fill="${muted}">记录 · 思考 · 行走</text>
</svg>`;
}

function lockupSvg() {
  const markInner = M.markSvg({ ink: INK, accent: BRAND }).match(/<path[^>]*\/>/g).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="260" viewBox="0 0 1200 260">
  <rect width="1200" height="260" fill="${PAPER}"/>
  <g transform="translate(40 64) scale(${132 / M.BOX.h}) translate(${-M.BOX.x} ${-M.BOX.y})">${markInner}</g>
  <text x="202" y="118" font-family="Noto Serif SC" font-size="86" font-weight="700" letter-spacing="3" fill="${INK}">寒蝉</text>
  <text x="204" y="160" font-family="Noto Serif SC" font-size="22" letter-spacing="9" fill="#6B6A66">HANCIC</text>
</svg>`;
}

await ensureFonts();
renderWithFont(ogSvg({ dark: false }), 'og-default.png');
renderWithFont(ogSvg({ dark: true }), 'og-default-dark.png');
renderWithFont(lockupSvg(), 'lockup-horizontal.png');

console.log('brand assets ->', DEST);
