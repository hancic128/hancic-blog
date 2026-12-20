// 寒蝉 Hancic 品牌物料 —— 锁定组合 / OG 卡片 / 社媒 / 办公
// 全部从 mark.js 的几何导出；文字用 Noto Serif SC（衬线，品牌气质）
const sharp = require('sharp');
const fs = require('fs');
const path = require('path');
const M = require('./mark.js');

const OUT = '/root/repos/hancic-artifacts/brand/materials';
const DEST = '/root/repos/hancic-blog/themes/modern/static/brand';
fs.mkdirSync(OUT, { recursive: true });
fs.mkdirSync(DEST, { recursive: true });

const { INK, INK_DARK, PAPER, PAPER_DARK } = M;
const FONTS = [
  '/root/repos/hancic-blog/scripts/raster/fonts/NotoSerifSC_400Regular.ttf',
  '/root/repos/hancic-blog/scripts/raster/fonts/NotoSerifSC_700Bold.ttf',
  '/root/repos/hancic-blog/scripts/raster/fonts/NotoSansSC_400Regular.ttf',
  '/root/repos/hancic-blog/scripts/raster/fonts/NotoSansSC_600SemiBold.ttf',
];

// 标志在 512 画布上的紧包围盒
const BB = { x: 110, y: 23, w: 292, h: 426 };

function render(svg, out, w, h) {
  return sharp(Buffer.from(svg), { density: 300 }).resize(w, h, { fit: 'fill' }).png({ compressionLevel: 9 }).toFile(out);
}

/** 把 mark body 放进指定矩形 (x,y,w,h)，保持比例居中 */
function placeMark({ ink, x, y, w, h, uid }) {
  const sc = Math.min(w / BB.w, h / BB.h);
  const dw = BB.w * sc, dh = BB.h * sc;
  const ox = x + (w - dw) / 2, oy = y + (h - dh) / 2;
  const body = M.markBody({ ink }).replace(/id="hole"/g, `id="hole-${uid}"`).replace(/url\(#hole\)/g, `url(#hole-${uid})`);
  return `<g transform="translate(${ox - BB.x * sc} ${oy - BB.y * sc}) scale(${sc})">${body}</g>`;
}

// ---------- 1. 横版锁定组合（中文：寒蝉 Hancic / 英文：Hancic） ----------
function lockupHorizontal({ dark = false, lang = 'zh' } = {}) {
  const fg = dark ? PAPER : INK;
  const sub = dark ? '#8F8D89' : '#6B6A66';
  const bg = dark ? PAPER_DARK : PAPER;
  const W = 1200, H = 300;
  const mark = placeMark({ ink: fg, x: 60, y: 60, w: 180, h: 180, uid: 'lh' });
  if (lang === 'zh') {
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${bg}"/>
  ${mark}
  <text x="280" y="160" font-family="Noto Serif SC" font-size="84" font-weight="700" fill="${fg}" letter-spacing="2">寒蝉</text>
  <text x="282" y="206" font-family="Noto Serif SC" font-size="26" fill="${sub}" letter-spacing="9">HANCIC</text>
</svg>`;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${bg}"/>
  ${mark}
  <text x="280" y="180" font-family="Noto Serif SC" font-size="96" font-weight="700" fill="${fg}" letter-spacing="4">HANCIC</text>
</svg>`;
}

// ---------- 2. 竖版锁定组合 ----------
function lockupVertical({ dark = false } = {}) {
  const fg = dark ? PAPER : INK;
  const sub = dark ? '#8F8D89' : '#6B6A66';
  const bg = dark ? PAPER_DARK : PAPER;
  const W = 800, H = 900;
  const mark = placeMark({ ink: fg, x: 250, y: 70, w: 300, h: 440, uid: 'lv' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${bg}"/>
  ${mark}
  <text x="400" y="640" font-family="Noto Serif SC" font-size="112" font-weight="700" fill="${fg}" text-anchor="middle" letter-spacing="6">寒蝉</text>
  <text x="400" y="700" font-family="Noto Serif SC" font-size="30" fill="${sub}" text-anchor="middle" letter-spacing="14">HANCIC</text>
</svg>`;
}

// ---------- 3. OG 分享卡片 1200×630 ----------
function ogCard({ dark = false } = {}) {
  const fg = dark ? PAPER : INK;
  const muted = dark ? '#8F8D89' : '#6B6A66';
  const bg = dark ? PAPER_DARK : PAPER;
  const rule = dark ? INK_DARK : INK;
  const W = 1200, H = 630;
  const mark = placeMark({ ink: fg, x: 72, y: 56, w: 66, h: 66, uid: 'og' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${bg}"/>
  <rect width="10" height="${H}" fill="${rule}"/>
  ${mark}
  <text x="156" y="100" font-family="Noto Serif SC" font-size="18" fill="${muted}" letter-spacing="6">HANCIC</text>
  <text x="72" y="298" font-family="Noto Serif SC" font-size="130" font-weight="700" fill="${fg}" letter-spacing="4">寒蝉</text>
  <rect x="72" y="332" width="118" height="5" fill="${rule}"/>
  <text x="72" y="406" font-family="Noto Serif SC" font-size="30" fill="${muted}">文明其精神，野蛮其体魄</text>
  <text x="72" y="454" font-family="Noto Serif SC" font-size="30" fill="${muted}">抛弃幻想，实事求是</text>
  <text x="72" y="566" font-family="Noto Serif SC" font-size="20" fill="${muted}">blog.hancic.site</text>
  <rect x="952" y="526" width="176" height="48" rx="24" fill="none" stroke="${dark ? '#27272B' : '#E7E5E0'}"/>
  <text x="1040" y="556" font-family="Noto Serif SC" font-size="18" fill="${muted}" text-anchor="middle">记录 · 思考 · 行走</text>
</svg>`;
}

// ---------- 4. 社媒封面 1500×500 ----------
function cover({ dark = false } = {}) {
  const fg = dark ? PAPER : INK;
  const muted = dark ? '#8F8D89' : '#6B6A66';
  const bg = dark ? PAPER_DARK : PAPER;
  const rule = dark ? INK_DARK : INK;
  const W = 1500, H = 500;
  const mark = placeMark({ ink: fg, x: 110, y: 120, w: 260, h: 300, uid: 'cv' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${bg}"/>
  <rect x="0" y="0" width="${W}" height="8" fill="${rule}"/>
  ${mark}
  <text x="440" y="270" font-family="Noto Serif SC" font-size="128" font-weight="700" fill="${fg}" letter-spacing="6">寒蝉</text>
  <text x="444" y="330" font-family="Noto Serif SC" font-size="34" fill="${muted}" letter-spacing="16">HANCIC</text>
  <text x="444" y="398" font-family="Noto Serif SC" font-size="24" fill="${muted}">文明其精神，野蛮其体魄</text>
</svg>`;
}

// ---------- 5. 社媒头像 1024×1024 ----------
function socialAvatar() {
  const W = 1024;
  const mark = placeMark({ ink: PAPER, x: 240, y: 240, w: 544, h: 544, uid: 'sa' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${W}" viewBox="0 0 ${W} ${W}">
  <rect width="${W}" height="${W}" fill="${INK}"/>
  ${mark}
</svg>`;
}

// ---------- 6. 名片 90×54mm（在 300dpi 下 1063×638） ----------
function businessCard({ front = true } = {}) {
  const W = 1063, H = 638;
  if (front) {
    const mark = placeMark({ ink: PAPER, x: 420, y: 190, w: 230, h: 260, uid: 'bc' });
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${INK}"/>
  ${mark}
  <text x="531" y="520" font-family="Noto Serif SC" font-size="44" font-weight="700" fill="${PAPER}" text-anchor="middle" letter-spacing="4">寒蝉</text>
  <text x="531" y="560" font-family="Noto Serif SC" font-size="16" fill="${INK_DARK}" text-anchor="middle" letter-spacing="8">HANCIC</text>
</svg>`;
  }
  const mark = placeMark({ ink: INK, x: 70, y: 60, w: 60, h: 60, uid: 'bcb' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${PAPER}"/>
  ${mark}
  <text x="146" y="98" font-family="Noto Serif SC" font-size="34" font-weight="700" fill="${INK}" letter-spacing="2">寒蝉 Hancic</text>
  <line x1="70" y1="160" x2="993" y2="160" stroke="#E7E5E0"/>
  <text x="70" y="240" font-family="Noto Serif SC" font-size="30" fill="${INK}">寒蝉 Hancic</text>
  <text x="70" y="292" font-family="Noto Serif SC" font-size="20" fill="#6B6A66">文明其精神，野蛮其体魄</text>
  <text x="70" y="330" font-family="Noto Serif SC" font-size="20" fill="#6B6A66">抛弃幻想，实事求是</text>
  <text x="70" y="540" font-family="Noto Serif SC" font-size="20" fill="${INK}">hancic.site</text>
  <text x="70" y="578" font-family="Noto Serif SC" font-size="18" fill="#6B6A66">blog.hancic.site</text>
</svg>`;
}

// ---------- 7. 信纸 A4 ----------
function letterhead() {
  const W = 1240, H = 1754;
  const mark = placeMark({ ink: INK, x: 120, y: 100, w: 70, h: 80, uid: 'lh2' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="#FFFFFF"/>
  ${mark}
  <text x="210" y="150" font-family="Noto Serif SC" font-size="30" font-weight="700" fill="${INK}" letter-spacing="2">寒蝉 Hancic</text>
  <text x="210" y="182" font-family="Noto Serif SC" font-size="16" fill="#6B6A66" letter-spacing="4">HANCIC</text>
  <line x1="120" y1="220" x2="1120" y2="220" stroke="#E7E5E0"/>
  <line x1="120" y1="1520" x2="1120" y2="1520" stroke="#E7E5E0"/>
  <text x="120" y="1580" font-family="Noto Serif SC" font-size="16" fill="#6B6A66">blog.hancic.site</text>
  <text x="1120" y="1580" font-family="Noto Serif SC" font-size="16" fill="#6B6A66" text-anchor="end">文明其精神，野蛮其体魄</text>
</svg>`;
}

// ---------- 8. 海报 / 封面 1080×1440 ----------
function poster() {
  const W = 1080, H = 1440;
  const mark = placeMark({ ink: INK, x: 320, y: 300, w: 440, h: 560, uid: 'po' });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <rect width="${W}" height="${H}" fill="${PAPER}"/>
  ${mark}
  <text x="540" y="1030" font-family="Noto Serif SC" font-size="150" font-weight="700" fill="${INK}" text-anchor="middle" letter-spacing="10">寒蝉</text>
  <text x="540" y="1100" font-family="Noto Serif SC" font-size="34" fill="#6B6A66" text-anchor="middle" letter-spacing="18">HANCIC</text>
  <text x="540" y="1240" font-family="Noto Serif SC" font-size="30" fill="#6B6A66" text-anchor="middle">文明其精神，野蛮其体魄</text>
</svg>`;
}

(async () => {
  const jobs = [
    ['lockup-horizontal-zh.png', lockupHorizontal()],
    ['lockup-horizontal-en.png', lockupHorizontal({ lang: 'en' })],
    ['lockup-horizontal-dark.png', lockupHorizontal({ dark: true })],
    ['lockup-vertical.png', lockupVertical()],
    ['lockup-vertical-dark.png', lockupVertical({ dark: true })],
    ['og-default.png', ogCard()],
    ['og-default-dark.png', ogCard({ dark: true })],
    ['social-cover.png', cover()],
    ['social-cover-dark.png', cover({ dark: true })],
    ['social-avatar.png', socialAvatar()],
    ['business-card-front.png', businessCard()],
    ['business-card-back.png', businessCard({ front: false })],
    ['letterhead-a4.png', letterhead()],
    ['poster.png', poster()],
  ];
  for (const [name, svg] of jobs) {
    await render(svg, path.join(OUT, name), ...(name.includes('a4') ? [1240, 1754] : name.includes('poster') ? [1080, 1440] : name.includes('og') ? [1200, 630] : name.includes('cover') ? [1500, 500] : name.includes('avatar') ? [1024, 1024] : name.includes('business') ? [1063, 638] : name.includes('vertical') ? [800, 900] : [1200, 300]));
    fs.copyFileSync(path.join(OUT, name), path.join(DEST, name));
    console.log('->', name);
  }
  // SVG 源文件也存一份
  fs.writeFileSync(path.join(OUT, 'lockup-horizontal-zh.svg'), lockupHorizontal());
  fs.writeFileSync(path.join(OUT, 'lockup-vertical.svg'), lockupVertical());
  fs.writeFileSync(path.join(OUT, 'og-default.svg'), ogCard());
  fs.writeFileSync(path.join(OUT, 'social-cover.svg'), cover());
})();
