// 寒蝉 Hancic 品牌标志「蝉形 H」—— 唯一定义源
//
// 造型（512 画布，全部透明底，只画图形本体）：
//   · 两翼 = H 的两竖：竖椭圆 rx=64 / ry=170，圆心 (174,279) 与 (338,279)
//   · 蝉眼 = 顶部两圆：r=65（直径 130），圆心 (206,88) 与 (306,88)
//   · 中缝 = x 238..274 贯穿；圆与中缝重叠处镂空（月牙）
//   · 圆洞 = r=66（翼外侧竖线高 200 × 2/3 ÷ 2），圆心 (256,274)，纯透明无描边
//
// 颜色（单色纯色，眼与翼同色，无渐变/无双色）：
//   亮色 墨灰 #3A3A3F   深色 墨灰提亮 #9BA3AE
//   对比：亮色对暖白 #F7F7F5 = 10.54:1；深色对深底 #101114 = 7.41:1
//
// 无接缝实现：两翼 + 两月牙是同一层实心填充；圆洞用单层 mask 挖空。
// 不要改成多层 mask/clip 叠加——每层各做一次抗锯齿，相交处会留下半透明细线。
const INK = '#3A3A3F';
const INK_DARK = '#9BA3AE';
const PAPER = '#F7F7F5';
const PAPER_DARK = '#101114';
const BG = '#FAFAFA';

const BOX = { x: 0, y: 0, w: 512, h: 512 };

// 几何
const EYE = { lx: 206, rx: 306, y: 88, r: 65 };
const HOLE = { cx: 256, cy: 274, r: 66 };
const SLIT = { left: 238, right: 274 };
const WING = { cx: 174, cy: 279, rx: 64, ry: 170 };

function crescentLeft(cx, cy, r, cutX) {
  const h = Math.sqrt(r * r - (cx - cutX) ** 2);
  return `M${cutX} ${cy - h} A${r} ${r} 0 1 0 ${cutX} ${cy + h} Z`;
}
function crescentRight(cx, cy, r, cutX) {
  const h = Math.sqrt(r * r - (cutX - cx) ** 2);
  return `M${cutX} ${cy - h} A${r} ${r} 0 1 1 ${cutX} ${cy + h} Z`;
}
function holePath() {
  const { cx, cy, r } = HOLE;
  return `M${cx - r} ${cy} A${r} ${r} 0 1 0 ${cx + r} ${cy} A${r} ${r} 0 1 0 ${cx - r} ${cy} Z`;
}

/** 标志图形本体（不含 svg 外壳与 mask），供内联复用 */
function markBody({ ink = INK } = {}) {
  const { lx, rx, y, r } = EYE;
  const { cx: wcx, cy: wcy, rx: wrx, ry: wry } = WING;
  return `<defs>
    <mask id="hole" maskUnits="userSpaceOnUse" x="0" y="0" width="512" height="512">
      <rect width="512" height="512" fill="white"/>
      <path d="${holePath()}" fill="black"/>
    </mask>
  </defs>
  <g mask="url(#hole)" fill="${ink}">
    <ellipse cx="${wcx}" cy="${wcy}" rx="${wrx}" ry="${wry}"/>
    <ellipse cx="${512 - wcx}" cy="${wcy}" rx="${wrx}" ry="${wry}"/>
    <path d="${crescentLeft(lx, y, r, SLIT.left)}"/>
    <path d="${crescentRight(rx, y, r, SLIT.right)}"/>
  </g>`;
}

/** 标准标志 SVG（透明底，无边框） */
function markSvg({ ink = INK, uid = 'hancic', size = 0 } = {}) {
  const dims = size ? ` width="${size}" height="${size}"` : '';
  const body = markBody({ ink }).replace(/id="hole"/g, `id="hole-${uid}"`).replace(/url\(#hole\)/g, `url(#hole-${uid})`);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"${dims} role="img" aria-label="寒蝉 Hancic">
  ${body}
</svg>`;
}

/** 图标底板（圆角方块 + 标志） */
function tileSvg({ ink = INK, bg = PAPER, radius = 0.225, pad = 0.10, size = 0 } = {}) {
  const S = 512;
  const dims = size ? ` width="${size}" height="${size}"` : '';
  const r = S * radius;
  const body = markBody({ ink }).replace(/id="hole"/g, `id="hole-t"`).replace(/url\(#hole\)/g, `url(#hole-t)`);
  // 标志覆盖范围 x 110..402 / y 23..449 —— 用 viewBox 平移让它居中
  const bboxX = 110, bboxY = 23, bboxW = 292, bboxH = 426;
  const sc = (S * (1 - pad * 2)) / Math.max(bboxW, bboxH);
  const offX = (S - bboxW * sc) / 2;
  const offY = (S - bboxH * sc) / 2;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${S} ${S}"${dims} role="img" aria-label="寒蝉 Hancic">
  ${radius > 0 ? `<rect width="${S}" height="${S}" rx="${r}" fill="${bg}"/>` : `<rect width="${S}" height="${S}" fill="${bg}"/>`}
  <g transform="translate(${offX - bboxX * sc} ${offY - bboxY * sc}) scale(${sc})">${body}</g>
</svg>`;
}

module.exports = {
  INK, INK_DARK, PAPER, PAPER_DARK, BG, BOX,
  EYE, HOLE, SLIT, WING,
  markBody, markSvg, tileSvg,
  crescentLeft, crescentRight, holePath,
};
