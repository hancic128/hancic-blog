// 寒蝉 Hancic 品牌标志 —— 唯一定义源。
// 所有衍生资产（favicon / app icon / OG / 锁定组合）都从这里生成，避免各处手抄路径导致走形。
//
// 设计：「折翼 H」
//   两竖 = 蝉之双翅立身（笔锋收于下端，出锋）
//   一横 = 两翅合拢之折，取 V 形，中点是翅缝相合之处
//   H = Hancic 首字母，兼顾中英双语
// 画布 512×512，图形实体占 x116–396 / y76–428。

const INK = '#1C1B1A';   // 暖墨：modern 主题 --fg
const INK_DARK = '#0F0F11';
const BRAND = '#4F46E5'; // 靛蓝：modern 主题 --accent（默认品牌色）
const PAPER = '#F7F7F5'; // 暖白：modern 主题 --bg

// 出锋竖笔：上端平齐，下端收笔
function stroke(x, w, yTop, yBot, taper) {
  const r = w / 2;
  return `M${x} ${yTop} H${x + w} V${yBot - taper}`
    + ` C${x + w} ${yBot - taper * 0.35} ${x + w - r * 0.35} ${yBot} ${x + r} ${yBot}`
    + ` C${x + r * 0.35} ${yBot} ${x} ${yBot - taper * 0.35} ${x} ${yBot - taper} Z`;
}

const LEFT = stroke(116, 78, 76, 428, 54);
const RIGHT = stroke(318, 78, 76, 428, 54);
// 横笔：上缘浅 V、下缘深 V，整体是一条 V 形带
const CROSS = 'M116 220 L256 268 L396 220 V288 L256 336 L116 288 Z';
// 折点：两翅相合处的一颗菱形
const FOLD = 'M256 268 L277 289 L256 321 L235 289 Z';

// 图形实体紧包围盒（用于生成资产时精确控制留白）
const BOX = { x: 116, y: 76, w: 280, h: 352 };

/**
 * @param {object} o
 * @param {string} o.ink   主体色
 * @param {string|null} o.accent 折点色；null 表示不画折点（纯墨）
 * @param {boolean} o.foldOnly false 时整体用 ink 单色
 */
function markBody({ ink = INK, accent = null, foldOnly = false } = {}) {
  const main = foldOnly ? (accent || ink) : ink;
  const fold = foldOnly ? null : accent;
  return [
    `<path d="${LEFT}" fill="${main}"/>`,
    `<path d="${RIGHT}" fill="${main}"/>`,
    `<path d="${CROSS}" fill="${main}"/>`,
    fold ? `<path d="${FOLD}" fill="${fold}"/>` : '',
  ].join('\n    ');
}

/** 完整 SVG 文档。size=0 表示不写死宽高（便于内联或 CSS 缩放） */
function markSvg({
  ink = INK, accent = null, foldOnly = false, size = 0, box = BOX, bg = null,
} = {}) {
  const vb = `${box.x} ${box.y} ${box.w} ${box.h}`;
  const dims = size ? ` width="${size}" height="${size}"` : '';
  const bgRect = bg ? `<rect x="${box.x}" y="${box.y}" width="${box.w}" height="${box.h}" fill="${bg}"/>` : '';
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${vb}"${dims} role="img" aria-label="寒蝉 Hancic">
  ${bgRect}
  ${markBody({ ink, accent, foldOnly })}
</svg>`;
}

/** 圆角方块（squircle）底板 + 标志，用于 app icon / favicon */
function tileSvg({ ink = INK, accent = null, foldOnly = false, bg = INK, fg = PAPER, size = 0, pad = 0.22, radius = 0.225 } = {}) {
  const S = 512;
  const r = S * radius;
  const inner = S * (1 - pad * 2);
  const off = S * pad;
  const vb = `0 0 ${S} ${S}`;
  const dims = size ? ` width="${size}" height="${size}"` : '';
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${vb}"${dims} role="img" aria-label="寒蝉 Hancic">
  <rect width="${S}" height="${S}" rx="${r}" fill="${bg}"/>
  <g transform="translate(${off} ${off}) scale(${inner / BOX.w}) translate(${-BOX.x} ${-BOX.y})">
    ${markBody({ ink: fg, accent: foldOnly ? null : accent, foldOnly })}
  </g>
</svg>`;
}

module.exports = { INK, INK_DARK, BRAND, PAPER, BOX, markBody, markSvg, tileSvg };
