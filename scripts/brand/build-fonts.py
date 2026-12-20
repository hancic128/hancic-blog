#!/usr/bin/env python3
"""寒蝉 Hancic 品牌字体子集化与分片生成器。

目标：给站点自托管「思源宋体 + Playfair Display」，但不把 11MB 的完整字体塞进仓库。

做法：
  1) 中文用 Noto Serif SC（思源宋体）子集，覆盖 GB2312 一级/二级汉字 + 常用标点 + ASCII。
  2) 英文字体用 Playfair Display，只取 ASCII 与常用符号。
  3) 输出 woff2 + 一份 fonts.css（@font-face 声明 + unicode-range 分片）。

用法：python3 build-fonts.py <输出目录>
依赖：fonttools、brotli（pip install --break-system-packages fonttools brotli）
"""
import os
import sys
import urllib.request

FONT_SRC = "/tmp/fontcand"  # 原始字体目录（NotoSerifSC-*.otf / PlayfairDisplay[wght].ttf）

# 常用标点 + ASCII + 数字
PUNCT = "，。！？、；：（）《》〈〉【】—…·「」『』〔〕～－%#@&*+=/\\|<>[]{}():;,.!?\"'`~^$_"
ASCII = "".join(chr(c) for c in range(0x20, 0x7F))


def gb2312_chars():
    out = []
    for b1 in range(0xB0, 0xF8):
        for b2 in range(0xA1, 0xFF):
            try:
                out.append(bytes([b1, b2]).decode("gb2312"))
            except UnicodeDecodeError:
                continue
    return "".join(out)


def cjk_charset():
    # 汉字区（GB2312 一级+二级）+ 标点 + ASCII
    return gb2312_chars() + PUNCT + ASCII



# ---------- unicode-range 分片 ----------
# 目的：GB2312 全量子集单个字重 ~1.8MB 太重。参考 Google Fonts 的做法：
# 把字符集按区段切成若干片（每片 ~100-200 字），浏览器只下载页面实际用到的片。
# 分片键：按 Unicode 码点连续区间切，每片目标 ~180 字。
CHUNK_TARGET = 180


def chunk_charset(chars):
    """按码点排序后切成若干片，每片 ~CHUNK_TARGET 字。返回 [(chunk_chars, unicode_range)]"""
    # 去重排序
    cp = sorted(set(chars))
    chunks = []
    cur = []
    for ch in cp:
        cur.append(ch)
        if len(cur) >= CHUNK_TARGET:
            chunks.append(cur); cur = []
    if cur:
        chunks.append(cur)
    out = []
    for c in chunks:
        cps = sorted(ord(x) for x in c)
        # 压缩成 range 表达式
        parts = []
        start = prev = cps[0]
        for v in cps[1:]:
            if v == prev + 1:
                prev = v; continue
            parts.append((start, prev)); start = prev = v
        parts.append((start, prev))
        rng = ", ".join(f"U+{a:X}" if a == b else f"U+{a:X}-{b:X}" for a, b in parts)
        out.append(("".join(c), rng))
    return out


def subset(src, chars, dst):
    """调用 fontTools.subset 生成 woff2。"""
    import subprocess
    txt = dst + ".txt"
    with open(txt, "w", encoding="utf-8") as f:
        f.write(chars)
    cmd = [
        sys.executable, "-m", "fontTools.subset", src,
        f"--text-file={txt}",
        f"--output-file={dst}",
        "--flavor=woff2",
        "--layout-features=*",
        "--drop-tables+=DSIG",
    ]
    subprocess.run(cmd, check=True, capture_output=True)
    os.remove(txt)
    return os.path.getsize(dst)


def main():
    outdir = sys.argv[1] if len(sys.argv) > 1 else "fonts"
    os.makedirs(outdir, exist_ok=True)

    cjk = cjk_charset()
    latin = ASCII + PUNCT
    chunks = chunk_charset(cjk)

    print(f"中文字符集: {len(cjk)} 字 → {len(chunks)} 片；英文字符集: {len(latin)} 字")

    # 中文：分片 × 字重
    # 片文件名：noto-serif-sc-{weight}-{idx}.woff2，idx 从 0 开始
    weights = [
        ("400", "NotoSerifSC-Regular.otf"),
        ("600", "NotoSerifSC-SemiBold.otf"),
        ("700", "NotoSerifSC-Bold.otf"),
    ]
    n_files = 0
    total = 0
    css_blocks = []

    for w, otf in weights:
        src_path = os.path.join(FONT_SRC, otf)
        if not os.path.exists(src_path):
            print(f"  跳过 {otf}: 不存在")
            continue
        for idx, (chars, rng) in enumerate(chunks):
            name = f"noto-serif-sc-{w}-{idx}.woff2"
            n = subset(src_path, chars, os.path.join(outdir, name))
            total += n
            n_files += 1
            css_blocks.append(f"""@font-face {{
  font-family: 'Hancic Serif SC';
  font-style: normal;
  font-weight: {w};
  font-display: swap;
  src: url('./{name}') format('woff2');
  unicode-range: {rng};
}}""")
        print(f"  字重 {w}: {len(chunks)} 片")

    # 英文：Playfair Display
    pf = os.path.join(FONT_SRC, "PlayfairDisplay[wght].ttf")
    if os.path.exists(pf):
        n = subset(pf, latin, os.path.join(outdir, "playfair-display.woff2"))
        total += n
        n_files += 1
        css_blocks.append("""@font-face {
  font-family: 'Hancic Display';
  font-style: normal;
  font-weight: 400 700;
  font-display: swap;
  src: url('./playfair-display.woff2') format('woff2');
}""")

    css = ["/* 寒蝉 Hancic 品牌字体（自托管子集）。由 scripts/brand/build-fonts.py 生成，勿手改。",
           "   字体：思源宋体 Noto Serif SC（中文）+ Playfair Display（英文）。",
           "   中文按 unicode-range 分片：浏览器只下载页面实际用到的片，不整包加载。 */", ""]
    css.extend(css_blocks)
    css.append("")
    with open(os.path.join(outdir, "fonts.css"), "w", encoding="utf-8") as f:
        f.write("\n".join(css))

    print(f"总计: {n_files} 个文件, {total/1024/1024:.2f} MB；fonts.css 已生成")


if __name__ == "__main__":
    main()
