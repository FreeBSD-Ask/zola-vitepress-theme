//! `cargo xtask build-fonts` — 从固定版本的 npm 源重建内嵌网页字体。
//!
//! 对应 `bin/build-fonts.ts`：
//!
//! ```text
//! cargo xtask build-fonts            # 重新生成 static/css/fonts.css + static/fonts/
//! cargo xtask build-fonts --check    # 提交的产物陈旧时退出 1（只读，不落盘）
//! ```
//!
//! 源（与参考站加载的包一致，均固定版本）：
//!
//! * 上游默认主题 —— Inter / Inter Core 字面 + woff2（SIL OFL 1.1）
//! * `lxgw-wenkai-screen-web` —— 霞鹜文楷屏幕阅读版 GB + 等宽 GB（SIL OFL 1.1）
//!
//! 只输出 `@font-face`；字体栈本身在 `sass/_custom.scss` 里，便于阅读和覆盖。
//!
//! 与原脚本的唯一行为差异：`--check` 严格只读。TS 版即使在 `--check` 下也会把
//! woff2 复制进 `static/fonts/`，这里把它改成先比较再决定，`--check` 不产生任何
//! 写入（并把缺失/被改动的字体文件也算作陈旧）。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;

use crate::check::diff_if_stale;
use crate::fetch::{Fetcher, Source};
use crate::js::{to_fixed_0, usize_to_f64, utf16_len};
use crate::paths::{Repo, read_optional, read_text};

/// 上游默认主题（同时提供 Inter 字面与 `fonts.css`）。
const UPSTREAM: Source = Source {
    spec: "vitepress@2.0.0-alpha.21",
    tarball: "https://registry.npmjs.org/vitepress/-/vitepress-2.0.0-alpha.21.tgz",
    integrity: "sha512-b2PFPIw2mVfxDi490FhSq4AlkFi17b9lofLCqWfH4uPKz/dF4oy2C9vBpP2r7l7hl2hc5BG7OTRPvRFfRzF7MA==",
};

/// 霞鹜文楷屏幕阅读版（GB + 等宽 GB）。
const LXGW: Source = Source {
    spec: "lxgw-wenkai-screen-web@1.530.0",
    tarball: "https://registry.npmjs.org/lxgw-wenkai-screen-web/-/lxgw-wenkai-screen-web-1.530.0.tgz",
    integrity: "sha512-E7gsH4/TpQpUtoRmjjQpKcHwELOW7zwnsC2cR+g1kSofCLb1qNEzcLmQckMb44NCiwEubDG8UpYGham9qr8U+g==",
};

/// 上游包内的主题目录。
const VP: &str = "dist/client/theme-default";
/// Inter 字体落盘子目录。
const INTER_DIR: &str = "inter";
/// 产物路径（相对仓库根目录）。
const OUTPUT: &str = "static/css/fonts.css";

/// 一个霞鹜文楷变体：源目录、字体家族名、落盘子目录。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wenkai {
    /// 包里包含 `result.css` 与 woff2 的目录名。
    pub dir: &'static str,
    /// `@font-face` 里的 `font-family`。
    pub family: &'static str,
    /// `static/fonts/` 下的落盘子目录。
    pub out: &'static str,
}

/// 需要处理的霞鹜文楷变体，顺序即产物顺序。
pub(crate) const WENKAI: [Wenkai; 2] = [
    Wenkai {
        dir: "lxgwwenkaigbscreen",
        family: "LXGW WenKai GB Screen",
        out: "lxgw-wenkai-gb-screen",
    },
    Wenkai {
        dir: "lxgwwenkaimonogbscreen",
        family: "LXGW WenKai Mono GB Screen",
        out: "lxgw-wenkai-mono-gb-screen",
    },
];

#[expect(clippy::expect_used, reason = "字面量正则固定有效，编译期无法表达校验")]
fn compile_regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("静态正则必然有效")
}

static FACE_RE: LazyLock<Regex> =
    LazyLock::new(|| compile_regex(r"@font-face\s*\{[^}]*\}"));
static FAMILY_RE: LazyLock<Regex> =
    LazyLock::new(|| compile_regex(r#"font-family:\s*['"]?([^;'"]+)['"]?\s*;"#));
static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| compile_regex(r#"url\(\s*['"]?(?:\./|\.\./fonts/)([^'")]+)['"]?\s*\)"#));
static RANGE_RE: LazyLock<Regex> =
    LazyLock::new(|| compile_regex(r"unicode-range:\s*([^;]+);"));

/// 抽取 `css` 中所有 `@font-face` 块（保持出现顺序）。
pub(crate) fn font_faces(css: &str) -> Vec<String> {
    FACE_RE
        .find_iter(css)
        .map(|m| m.as_str().to_string())
        .collect()
}

/// 抽取字面里的 `font-family` 值；找不到时返回空串（对齐 `?? ""`）。
pub(crate) fn family_of(face: &str) -> String {
    FAMILY_RE
        .captures(face)
        .map_or_default(|caps| caps[1].to_string())
}

/// 把 `url(…)` 里的相对字体路径改写成 `url("<prefix><name>")`。
///
/// 返回改写后的字面，以及它引用到的文件名（按出现顺序，可能重复）。
pub(crate) fn rewrite_urls(face: &str, prefix: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(face.len());
    let mut names = Vec::new();
    let mut last = 0usize;
    for caps in URL_RE.captures_iter(face) {
        let Some(whole) = caps.get(0) else { continue };
        let Some(name) = caps.get(1) else { continue };
        let Some(prefix_part) = face.get(last..whole.start()) else {
            continue;
        };
        out.push_str(prefix_part);
        out.push_str("url(\"");
        out.push_str(prefix);
        out.push_str(name.as_str());
        out.push_str("\")");
        last = whole.end();
        names.push(name.as_str().to_string());
    }
    out.push_str(face.get(last..).unwrap_or_default());
    (out, names)
}

/// 解析 `unicode-range` 的码点列表（支持 `U+XXXX`、`U+XXXX-YYYY`、`U+XX??`）。
///
/// 仅用于校验上游数据格式合法；不参与产物生成，因此不会改变逐字节结果。
pub(crate) fn parse_unicode_ranges(text: &str) -> Result<Vec<(u32, u32)>> {
    let mut ranges = Vec::new();
    for token in text.split(',') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let body = token
            .strip_prefix("U+")
            .or_else(|| token.strip_prefix("u+"))
            .with_context(|| format!("unicode-range 缺少 U+ 前缀：{token}"))?;
        let (start, end) = if let Some((start, end)) = body.split_once('-') {
            (parse_codepoint(start, false)?, parse_codepoint(end, true)?)
        } else {
            let start = parse_codepoint(body, false)?;
            let end = if body.contains('?') {
                parse_codepoint(body, true)?
            } else {
                start
            };
            (start, end)
        };
        if start > end {
            bail!("unicode-range 区间颠倒：{token}");
        }
        ranges.push((start, end));
    }
    Ok(ranges)
}

fn parse_codepoint(text: &str, wildcard_high: bool) -> Result<u32> {
    let token = text.trim();
    if token.is_empty() {
        bail!("unicode-range 码点为空");
    }
    let digits = match token.find('?') {
        Some(index) => {
            if token.get(index..).is_some_and(|tail| tail.chars().any(|c| c != '?')) {
                bail!("unicode-range 通配符位置非法：{token}");
            }
            let filler = if wildcard_high { 'F' } else { '0' };
            let mut expanded = String::from(token.get(..index).unwrap_or_default());
            expanded.extend(std::iter::repeat_n(
                filler,
                token.len().saturating_sub(index),
            ));
            expanded
        }
        None => token.to_string(),
    };
    u32::from_str_radix(&digits, 16).with_context(|| format!("unicode-range 码点非法：{token}"))
}

/// 字面里声明的码点区间数；没有 `unicode-range` 时返回 `None`。
pub(crate) fn unicode_range_of(face: &str) -> Result<Option<usize>> {
    let Some(caps) = RANGE_RE.captures(face) else {
        return Ok(None);
    };
    let ranges = parse_unicode_ranges(&caps[1])?;
    Ok(Some(ranges.len()))
}

/// 一组字面的搬移结果。
#[derive(Debug, Clone, Default)]
pub(crate) struct Relocated {
    /// 改写后的字面。
    pub faces: Vec<String>,
    /// `(源文件, 目标文件)`，按首次出现顺序且目标不重复。
    pub copies: Vec<(PathBuf, PathBuf)>,
}

/// 改写字面里的字体引用，并记录需要复制的文件。
pub(crate) fn relocate(
    faces: &[String],
    from_dir: &Path,
    to_dir: &Path,
    prefix: &str,
) -> Relocated {
    let mut relocated = Relocated::default();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    for face in faces {
        let (rewritten, names) = rewrite_urls(face, prefix);
        relocated.faces.push(rewritten);
        for name in names {
            let source = from_dir.join(&name);
            let target = to_dir.join(&name);
            if seen.insert(target.clone()) {
                relocated.copies.push((source, target));
            }
        }
    }
    relocated
}

/// 组装 `fonts.css` 文本（纯函数，不触碰文件系统）。
pub(crate) fn compose(
    lxgw_spec: &str,
    inter: &Relocated,
    wenkai: &[(Wenkai, Relocated)],
) -> String {
    let inter_faces = inter.faces.len();
    let families = inter
        .faces
        .iter()
        .map(|face| family_of(face))
        .collect::<BTreeSet<_>>()
        .len();

    let mut parts: Vec<String> =
        Vec::with_capacity(wenkai.len().saturating_mul(2).saturating_add(2));
    parts.push(format!(
        "/* Vendored web fonts. Generated by bin/build-fonts.ts — do not edit by hand.\n \
         *\n \
         *   Inter / Inter Core   upstream default-theme package   SIL Open Font License 1.1\n \
         *   霞鹜文楷屏幕阅读版     {lxgw_spec}   SIL Open Font License 1.1\n \
         *\n \
         * Licenses: licenses/INTER-OFL.txt, licenses/LXGW-OFL.txt\n \
         */\n"
    ));
    parts.push(format!(
        "/* Inter — {inter_faces} faces ({families} families). */\n"
    ));
    parts.push(format!("{}\n", inter.faces.join("\n\n")));

    for (variant, moved) in wenkai {
        parts.push(format!(
            "/* {} — {} faces. */\n",
            variant.family,
            moved.faces.len()
        ));
        parts.push(format!("{}\n", moved.faces.join("\n")));
    }

    parts.join("\n")
}

/// 执行任务，返回进程退出码。
#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(repo: &Repo, check: bool) -> Result<i32> {
    let fetcher = Fetcher::new(repo);

    let upstream_cache = fetcher.cache_dir("fonts/upstream");
    let upstream_tgz = Fetcher::ensure_tarball(&upstream_cache, &UPSTREAM)?;
    let upstream = Fetcher::extract(
        &upstream_tgz,
        &upstream_cache,
        &[
            &format!("package/{VP}/styles/fonts.css"),
            &format!("package/{VP}/fonts/"),
        ],
    )?;

    let lxgw_cache = fetcher.cache_dir("fonts/lxgw");
    let lxgw_tgz = Fetcher::ensure_tarball(&lxgw_cache, &LXGW)?;
    let lxgw = Fetcher::extract(
        &lxgw_tgz,
        &lxgw_cache,
        &[
            "package/lxgwwenkaigbscreen/",
            "package/lxgwwenkaimonogbscreen/",
        ],
    )?;

    let out_fonts = repo.join("static/fonts");

    let vp_css = read_text(&upstream.join(VP).join("styles").join("fonts.css"))?;
    let inter_faces = font_faces(&vp_css);
    if inter_faces.is_empty() {
        bail!("{} 里没有找到任何 @font-face", UPSTREAM.spec);
    }
    validate_faces(&inter_faces, "Inter")?;
    let inter = relocate(
        &inter_faces,
        &upstream.join(VP).join("fonts"),
        &out_fonts.join(INTER_DIR),
        &format!("../fonts/{INTER_DIR}/"),
    );

    let mut wenkai: Vec<(Wenkai, Relocated)> = Vec::with_capacity(WENKAI.len());
    for variant in WENKAI {
        let css_path = lxgw.join(variant.dir).join("result.css");
        let css = read_text(&css_path)
            .with_context(|| format!("{} 中缺少 {}/result.css", LXGW.spec, variant.dir))?;
        let faces = font_faces(&css);
        if faces.is_empty() {
            bail!(
                "{} 的 {}/result.css 里没有 @font-face",
                LXGW.spec,
                variant.dir
            );
        }
        validate_faces(&faces, variant.family)?;
        let moved = relocate(
            &faces,
            &lxgw.join(variant.dir),
            &out_fonts.join(variant.out),
            &format!("../fonts/{}/", variant.out),
        );
        println!("{}: {} faces", variant.out, faces.len());
        wenkai.push((variant, moved));
    }
    println!("{INTER_DIR}: {} faces", inter_faces.len());

    let css = compose(LXGW.spec, &inter, &wenkai);

    let mut copies: Vec<(PathBuf, PathBuf)> = inter.copies.clone();
    for (_, moved) in &wenkai {
        copies.extend(moved.copies.iter().cloned());
    }

    if check {
        return check_all(repo, &copies, &css);
    }
    write_all(repo, &copies, &css)
}

/// `--check`：只读比较，返回退出码。
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
fn check_all(repo: &Repo, copies: &[(PathBuf, PathBuf)], css: &str) -> Result<i32> {
    let mut stale = 0usize;

    let css_target = repo.join(OUTPUT);
    let current = read_optional(&css_target)?;
    if let Some(diff) = diff_if_stale(OUTPUT, css.as_bytes(), current.as_deref()) {
        stale = stale.saturating_add(1);
        println!("{diff}");
    }

    for (source, target) in copies {
        let expected =
            fs::read(source).with_context(|| format!("无法读取 {}", source.display()))?;
        let actual = read_optional(target)?;
        let label = repo.relative(target);
        if let Some(diff) = diff_if_stale(&label, &expected, actual.as_deref()) {
            stale = stale.saturating_add(1);
            println!("{diff}");
        }
    }

    if stale > 0 {
        eprintln!("{OUTPUT} is stale — run: cargo xtask build-fonts");
        return Ok(1);
    }
    println!("fonts.css is up to date");
    Ok(0)
}

/// 写入模式：先落字体文件，再落 `fonts.css`。
#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
fn write_all(repo: &Repo, copies: &[(PathBuf, PathBuf)], css: &str) -> Result<i32> {
    for (source, target) in copies {
        let expected =
            fs::read(source).with_context(|| format!("无法读取 {}", source.display()))?;
        // 内容一致时不动文件：保持 mtime，避免无意义的写入。
        if let Some(actual) = read_optional(target)?
            && actual == expected
        {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).with_context(|| format!("无法创建 {}", parent.display()))?;
        }
        fs::write(target, &expected).with_context(|| format!("无法写入 {}", target.display()))?;
    }

    let css_target = repo.join(OUTPUT);
    if let Some(parent) = css_target.parent() {
        fs::create_dir_all(parent).with_context(|| format!("无法创建 {}", parent.display()))?;
    }
    fs::write(&css_target, css.as_bytes())
        .with_context(|| format!("无法写入 {}", css_target.display()))?;
    println!(
        "wrote {OUTPUT} ({} KB)",
        to_fixed_0(usize_to_f64(utf16_len(css)) / 1024.0)
    );
    Ok(0)
}

/// 校验每个字面的 `unicode-range` 可解析（上游数据质量门，不改变产物）。
fn validate_faces(faces: &[String], family: &str) -> Result<()> {
    for face in faces {
        unicode_range_of(face).with_context(|| format!("{family}: unicode-range 无法解析"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r"@font-face {
  font-family: Inter;
  font-style: italic;
  font-weight: 100 900;
  font-display: swap;
  src: url('../fonts/inter-italic-cyrillic-ext.woff2') format('woff2');
  unicode-range: U+0460-052F, U+1C80-1C8A, U+20B4, U+2DE0-2DFF;
}

@font-face {
  font-family: 'Inter Core';
  font-style: normal;
  font-display: swap;
  src: url(./0.woff2) format('woff2');
  unicode-range: U+0-FF, U+4E??;
}";

    #[test]
    fn font_faces_extracts_blocks_in_order() {
        let faces = font_faces(SAMPLE);
        assert_eq!(faces.len(), 2);
        assert!(
            faces
                .first()
                .expect("至少一个字面")
                .contains("inter-italic-cyrillic-ext.woff2")
        );
        assert!(faces.get(1).expect("两个字面").contains("0.woff2"));
    }

    #[test]
    fn family_of_handles_quoted_and_bare_values() {
        let faces = font_faces(SAMPLE);
        assert_eq!(
            family_of(faces.first().expect("至少一个字面")),
            "Inter"
        );
        assert_eq!(
            family_of(faces.get(1).expect("两个字面")),
            "Inter Core"
        );
        assert_eq!(family_of("color: red;"), "");
    }

    #[test]
    fn rewrite_urls_relocates_both_prefix_forms() {
        let faces = font_faces(SAMPLE);
        let (first, names) = rewrite_urls(
            faces.first().expect("至少一个字面"),
            "../fonts/inter/",
        );
        assert!(first.contains("url(\"../fonts/inter/inter-italic-cyrillic-ext.woff2\")"));
        assert_eq!(names, vec!["inter-italic-cyrillic-ext.woff2".to_string()]);

        // `./0.woff2` 也必须被改写。
        let (second, names) = rewrite_urls(
            faces.get(1).expect("两个字面"),
            "../fonts/lxgw-wenkai-gb-screen/",
        );
        assert!(second.contains("url(\"../fonts/lxgw-wenkai-gb-screen/0.woff2\")"));
        assert_eq!(names, vec!["0.woff2".to_string()]);
    }

    #[test]
    fn parse_unicode_ranges_handles_ranges_and_wildcards() {
        let ranges =
            parse_unicode_ranges("U+0460-052F, U+1C80-1C8A, U+20B4, U+4E??").expect("可解析");
        assert_eq!(
            ranges,
            vec![
                (0x0460, 0x052f),
                (0x1c80, 0x1c8a),
                (0x20b4, 0x20b4),
                (0x4e00, 0x4eff),
            ]
        );
    }

    #[test]
    fn parse_unicode_ranges_rejects_malformed_input() {
        assert!(parse_unicode_ranges("U+ZZZZ").is_err());
        assert!(parse_unicode_ranges("0460-052F").is_err());
        assert!(parse_unicode_ranges("U+0500-0400").is_err());
        assert!(parse_unicode_ranges("U+4?E0").is_err());
    }

    #[test]
    fn unicode_range_of_reports_none_without_declaration() {
        assert_eq!(
            unicode_range_of("@font-face { src: url(a.woff2); }").expect("ok"),
            None
        );
        assert_eq!(
            unicode_range_of(
                font_faces(SAMPLE)
                    .first()
                    .expect("至少一个字面")
                    .as_str()
            )
            .expect("ok"),
            Some(4)
        );
    }

    #[test]
    fn relocate_deduplicates_targets_and_keeps_order() {
        // 同一个字面出现两次时，目标文件只应被记录一次。
        let face = font_faces(SAMPLE)
            .first()
            .expect("至少一个字面")
            .clone();
        let faces = vec![face.clone(), face];
        let moved = relocate(
            &faces,
            Path::new("/src/fonts"),
            Path::new("/out/inter"),
            "../fonts/inter/",
        );
        assert_eq!(moved.faces.len(), 2);
        assert_eq!(moved.copies.len(), 1, "同一目标只复制一次");
        assert_eq!(
            moved
                .copies
                .first()
                .expect("一个复制项")
                .1,
            Path::new("/out/inter").join("inter-italic-cyrillic-ext.woff2")
        );
    }

    #[test]
    fn compose_matches_expected_layout_and_is_deterministic() {
        let inter_faces = font_faces(SAMPLE);
        let inter = relocate(
            &inter_faces,
            Path::new("/vp/fonts"),
            Path::new("/out/inter"),
            "../fonts/inter/",
        );
        let moved = relocate(
            &inter_faces,
            Path::new("/lx"),
            Path::new("/out/gb"),
            "../fonts/gb/",
        );
        let wenkai = [(*WENKAI.first().expect("存在文楷变体"), moved)];

        let css = compose("lxgw-wenkai-screen-web@1.530.0", &inter, &wenkai);
        assert!(css.starts_with("/* Vendored web fonts. Generated by bin/build-fonts.ts"));
        assert!(css.contains("霞鹜文楷屏幕阅读版     lxgw-wenkai-screen-web@1.530.0"));
        assert!(css.contains("/* Inter — 2 faces (2 families). */"));
        assert!(css.contains("/* LXGW WenKai GB Screen — 2 faces. */"));
        // 两个 Inter 字面之间是空行，霞鹜文楷的字面之间是单换行。
        assert!(css.contains("}\n\n@font-face"));
        assert_eq!(
            css,
            compose("lxgw-wenkai-screen-web@1.530.0", &inter, &wenkai)
        );
    }
}
