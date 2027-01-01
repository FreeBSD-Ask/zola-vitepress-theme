//! 引用解析：`splitRef` / `decodeURIComponent` / `isUnsafeScheme`，以及
//! "大小写精确、且不得越出站点目录"的存在性判断（`existsExact`）。
//!
//! 路径在内部统一表示成"相对站点根的分量序列"（`Vec<String>`，只用 `/` 语义），
//! 这样既不用复刻 Node 的 `path.relative`，也天然满足两条安全约束：
//!
//! * 任何 `..` 只要越过站点根，整条引用判为不存在（TS 的 `insideSite`）；
//! * 绝对路径（盘符、UNC、前导 `\`）直接判为不存在，避免审计去读宿主文件。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// 一条引用的拆分结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Splitted {
    /// 去掉 `?query` 与 `#hash` 后的部分。
    pub pathname: String,
    /// `#` 之后的内容（不含 `#`）；没有则为空串。
    pub hash: String,
    /// 小写的协议名；没有则为空串。
    pub scheme: String,
}

/// 按 `#` → `?` → 协议 的顺序拆分引用，顺序与 TS 版一致。
pub(crate) fn split_ref(reference: &str) -> Splitted {
    let (without_hash, hash) = reference.split_once('#').unwrap_or((reference, ""));
    let (pathname, _query) = without_hash.split_once('?').unwrap_or((without_hash, ""));
    let scheme = scheme_of(pathname).to_ascii_lowercase();
    Splitted {
        pathname: pathname.to_string(),
        hash: hash.to_string(),
        scheme,
    }
}

/// `^([a-z][a-z0-9+.-]*):`（大小写不敏感）。
fn scheme_of(pathname: &str) -> &str {
    let bytes = pathname.as_bytes();
    let Some(first) = bytes.first() else {
        return "";
    };
    if !first.is_ascii_alphabetic() {
        return "";
    }
    let mut end = 1usize;
    for (offset, byte) in bytes.iter().enumerate().skip(1) {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-') {
            end = offset.saturating_add(1);
        } else {
            break;
        }
    }
    if bytes.get(end) == Some(&b':') {
        pathname.get(..end).unwrap_or("")
    } else {
        ""
    }
}

/// `decodeURIComponent(value)` 的等价实现；任何非法转义或非法 UTF-8 都退回原文。
pub(crate) fn decode_uri_component(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while let Some(byte) = bytes.get(index).copied() {
        if byte == b'%' {
            // JS 要求 %XX 恰好两位十六进制，否则整个解码抛错 → 调用方用原文。
            let high = index
                .checked_add(1)
                .and_then(|at| bytes.get(at))
                .copied()
                .and_then(hex_value);
            let low = index
                .checked_add(2)
                .and_then(|at| bytes.get(at))
                .copied()
                .and_then(hex_value);
            let (Some(high), Some(low)) = (high, low) else {
                return value.to_string();
            };
            out.push(high.saturating_mul(16).saturating_add(low));
            index = index.saturating_add(3);
            continue;
        }
        out.push(byte);
        index = index.saturating_add(1);
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.wrapping_sub(b'0')),
        b'a'..=b'f' => Some(byte.wrapping_sub(b'a').wrapping_add(10)),
        b'A'..=b'F' => Some(byte.wrapping_sub(b'A').wrapping_add(10)),
        _ => None,
    }
}

/// `isUnsafeScheme`：先删掉 `U+0000..U+0020`，再按 allowlist 判断协议。
///
/// 浏览器会忽略 URL 里的空白与控制字符，所以 `java\tscript:` 依然会执行；
/// 只看原始属性前缀会漏报。只允许明确的协议与无协议的站内路径/协议相对
/// 路径：`http`、`https`、`mailto`、`tel`，以及书稿内容里常见的良性协议
/// （`ftp`、`ftps`、`sftp`、`rsync`、`ssh`、`git`、`irc`、`ircs`、`news`、
/// `nntp`、`magnet`、`xmpp`、`webcal`）。脚本执行、本地文件与未注册协议
/// （`javascript:`、`vbscript:`、`data:`、`blob:`、`file:`、`intent:` 等）
/// 一律视为不安全。
pub(crate) fn is_unsafe_scheme(value: &str) -> bool {
    let cleaned: String = value.chars().filter(|c| u32::from(*c) > 0x20).collect();
    let lower = cleaned.to_ascii_lowercase();
    if lower.starts_with("//")
        || lower.starts_with('/')
        || lower.starts_with('#')
        || lower.starts_with('?')
    {
        return false;
    }
    let Some((scheme, _)) = lower.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return false;
    }
    !matches!(
        scheme,
        "http"
            | "https"
            | "mailto"
            | "tel"
            | "ftp"
            | "ftps"
            | "sftp"
            | "rsync"
            | "ssh"
            | "git"
            | "svn"
            | "irc"
            | "ircs"
            | "news"
            | "nntp"
            | "magnet"
            | "xmpp"
            | "webcal"
    )
}

/// 是否是需要直接拒绝的绝对路径（镜像 Node 在 Windows 上的 `path.isAbsolute`）。
fn is_absolute_reference(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && bytes.get(1) == Some(&b':')
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
    {
        // `C:\x`、`C:/x`、`C:x`（Node 视 `C:x` 为绝对路径的相对驱动器形式）。
        return true;
    }
    value.starts_with("\\\\") || value.starts_with('\\')
}

/// 按 `/` 与 `\` 切分，丢弃空段与 `.`。
pub(crate) fn components_of(value: &str) -> Vec<String> {
    value
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_string)
        .collect()
}

/// 在 `base` 分量之上解析相对路径；`..` 越过根时返回 `None`。
pub(crate) fn join_from(base: &[String], relative: &str) -> Option<Vec<String>> {
    let mut parts = base.to_vec();
    for part in relative.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other.to_string()),
        }
    }
    Some(parts)
}

/// 站点目录句柄：目录项缓存 + 大小写精确的存在性判断。
///
/// Windows 的文件系统不区分大小写，`Path::exists` 会放过 Linux 上 404 的路径。
/// 构建机与部署机 OS 不同，因此必须逐段比对目录项。
///
/// 缓存用 `HashSet` 而不是 `Vec`：多书产物里 `articles/` 这类目录有两千多个条目，
/// 线性扫描会把审计拖到分钟级。这里只做成员判定、从不遍历集合，因此不影响输出的
/// 确定性。
pub(crate) struct SiteFs {
    root: PathBuf,
    dirs: RefCell<HashMap<PathBuf, HashSet<String>>>,
}

impl SiteFs {
    /// 以 `root` 为站点根构造。
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            dirs: RefCell::new(HashMap::new()),
        }
    }

    /// 把分量序列还原成磁盘路径。
    pub(crate) fn path_of(&self, parts: &[String]) -> PathBuf {
        let mut path = self.root.clone();
        for part in parts {
            path.push(part);
        }
        path
    }

    /// 目录项是否包含 `name`（缓存，逐段精确匹配大小写）。
    fn has_entry(&self, dir: &Path, name: &str) -> bool {
        let mut cache = self.dirs.borrow_mut();
        let entries = cache.entry(dir.to_path_buf()).or_insert_with(|| {
            let mut names = HashSet::new();
            if let Ok(read) = fs::read_dir(dir) {
                for entry in read.flatten() {
                    names.insert(entry.file_name().to_string_lossy().into_owned());
                }
            }
            names
        });
        entries.contains(name)
    }

    /// `existsExact(rel)`：逐段大小写精确匹配，最后要求是普通文件。
    ///
    /// 任何 `..` 分量直接返回 `false`（不跟随、不越出站点根）。
    pub(crate) fn exists_exact(&self, parts: &[String]) -> bool {
        let mut current = self.root.clone();
        for part in parts {
            if part == ".." || part.is_empty() {
                return false;
            }
            if !self.has_entry(&current, part) {
                return false;
            }
            current.push(part);
        }
        fs::metadata(&current).is_ok_and(|meta| meta.is_file())
    }
}

/// 把引用解析成站点内的真实文件；失败返回 `None`。
///
/// 成功时返回的是"相对站点根的路径分量"，最后一段是真实存在的文件。
pub(crate) struct Resolver<'a> {
    /// 站点目录句柄。
    pub site: &'a SiteFs,
    /// `base_url` 的 pathname（通常以 `/` 结尾）。
    pub base_path: &'a str,
}

impl Resolver<'_> {
    /// 镜像 TS 的 `resolveLocal(ref, pageFile)`。
    pub(crate) fn resolve(&self, reference: &str, page: &[String]) -> Option<Vec<String>> {
        let pathname = split_ref(reference).pathname;
        if pathname.is_empty() {
            return None;
        }
        let decoded = decode_uri_component(&pathname);
        if is_absolute_reference(&decoded) {
            return None;
        }

        let parts = if let Some(rooted) = decoded.strip_prefix('/') {
            // 站点根相对：部署在子路径（base_path 非 `/`）时必须以 base_path 开头。
            // 剥不掉前缀说明浏览器会请求域名根下的文件（例如 /logo.svg 落到域名根
            // 而不是 /zola-vitepress-theme/logo.svg）——按缺失处理，不得回退按站点根
            // 解析，否则子路径部署的真实 404 会被漏报。
            let rest = if self.base_path == "/" {
                rooted
            } else if let Some(tail) = decoded.strip_prefix(self.base_path) {
                tail
            } else if decoded == self.base_path.trim_end_matches('/') {
                // 不含尾斜杠的站点根 URL（真实托管会 301 到带斜杠形式）按站点根解析。
                ""
            } else {
                return None;
            };
            components_of(rest)
        } else {
            let dirname = page.get(..page.len().saturating_sub(1)).unwrap_or(&[]);
            join_from(dirname, &decoded)?
        };

        candidates(&parts)
            .into_iter()
            .find(|candidate| self.site.exists_exact(candidate))
    }
}

/// `[p, p/index.html, p + ".html"]`，顺序与 TS 版一致。
fn candidates(parts: &[String]) -> Vec<Vec<String>> {
    let mut list = vec![parts.to_vec()];

    let mut with_index = parts.to_vec();
    with_index.push("index.html".to_string());
    list.push(with_index);

    let mut with_html = parts.to_vec();
    match with_html.last_mut() {
        Some(tail) => tail.push_str(".html"),
        None => with_html.push(".html".to_string()),
    }
    list.push(with_html);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_ref_mirrors_the_typescript_order() {
        let parsed = split_ref("https://x.example/a/b?q=1#frag");
        assert_eq!(parsed.pathname, "https://x.example/a/b");
        assert_eq!(parsed.scheme, "https");
        assert_eq!(parsed.hash, "frag");

        let parsed = split_ref("../x.html#a?b");
        assert_eq!(parsed.pathname, "../x.html");
        assert_eq!(parsed.hash, "a?b");
        assert_eq!(parsed.scheme, "");

        let parsed = split_ref("#only");
        assert_eq!(parsed.pathname, "");
        assert_eq!(parsed.hash, "only");
    }

    #[test]
    fn scheme_detection_requires_a_valid_prefix() {
        assert_eq!(split_ref("mailto:a@b").scheme, "mailto");
        assert_eq!(split_ref("HtTp://x/").scheme, "http");
        assert_eq!(split_ref("1abc://x/").scheme, "");
        assert_eq!(split_ref("/a/b:c").scheme, "");
        assert_eq!(split_ref("//cdn.example/x.js").scheme, "");
    }

    #[test]
    fn decode_handles_percent_escapes_and_rejects_malformed_input() {
        assert_eq!(decode_uri_component("a%20b"), "a b");
        // 多字节 UTF-8 序列要按字节拼回字符。
        assert_eq!(decode_uri_component("%E9%9C%9E"), "霞");
        // 非法转义整体退回原文（与 decodeURIComponent 抛错后的兜底一致）。
        assert_eq!(decode_uri_component("a%zz"), "a%zz");
        assert_eq!(decode_uri_component("a%4"), "a%4");
        assert_eq!(decode_uri_component("a%41%zz"), "a%41%zz");
        // 非法 UTF-8 字节序列同样退回原文。
        assert_eq!(decode_uri_component("%FF"), "%FF");
    }

    #[test]
    fn unsafe_scheme_ignores_control_characters() {
        assert!(is_unsafe_scheme("javascript:alert(1)"));
        assert!(is_unsafe_scheme("JaVaScRiPt:alert(1)"));
        // 浏览器会忽略空白/控制字符，`java\tscript:` 依然可执行。
        assert!(is_unsafe_scheme("java\tscript:alert(1)"));
        assert!(is_unsafe_scheme("java\u{0}script:alert(1)"));
        assert!(is_unsafe_scheme("vbscript:x"));
        assert!(is_unsafe_scheme("file:///etc/passwd"));
        assert!(is_unsafe_scheme("blob:https://example.com/x"));
        assert!(is_unsafe_scheme("data:text/html,<script>x</script>"));
        assert!(is_unsafe_scheme("intent://scan/#Intent;scheme=zxing;end"));
        assert!(is_unsafe_scheme("custom-handler:x"));
        assert!(!is_unsafe_scheme("https://x/"));
        assert!(!is_unsafe_scheme("http://x/"));
        assert!(!is_unsafe_scheme("mailto:a@example.com"));
        assert!(!is_unsafe_scheme("tel:+123"));
        // Legacy content protocols are not script execution vectors and appear
        // in the FreeBSD handbook mirror lists.
        assert!(!is_unsafe_scheme("ftp://example.com/x"));
        assert!(!is_unsafe_scheme("rsync://ftp.example.com/x"));
        assert!(!is_unsafe_scheme("irc://irc.example.com/x"));
        assert!(!is_unsafe_scheme("//cdn.example.com/x.js"));
        assert!(!is_unsafe_scheme("/js/x.js"));
        assert!(!is_unsafe_scheme("guide/page:name.html"));
    }

    fn site() -> (tempfile::TempDir, SiteFs) {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("public");
        fs::create_dir_all(root.join("guide")).expect("mkdir");
        fs::write(root.join("index.html"), b"<html></html>").expect("write");
        fs::write(root.join("guide").join("Index.html"), b"<html></html>").expect("write");
        fs::create_dir_all(root.join("css")).expect("mkdir");
        fs::write(root.join("css").join("main.css"), b"body{}").expect("write");
        let site = SiteFs::new(root);
        (temp, site)
    }

    fn parts(values: &[&str]) -> Vec<String> {
        values.iter().copied().map(str::to_string).collect()
    }

    #[test]
    fn exists_exact_is_case_sensitive() {
        let (_temp, site) = site();
        assert!(site.exists_exact(&parts(&["index.html"])));
        // 磁盘上是 Index.html，Linux 上 `index.html` 会 404。
        assert!(!site.exists_exact(&parts(&["guide", "index.html"])));
        assert!(site.exists_exact(&parts(&["guide", "Index.html"])));
        assert!(!site.exists_exact(&parts(&["Guide", "Index.html"])));
    }

    #[test]
    fn exists_exact_refuses_to_escape_the_site_directory() {
        let (_temp, site) = site();
        // 上一轮安全审计的回归点：`..` 不得爬到站点目录之外。
        assert!(!site.exists_exact(&parts(&["..", "zola.toml"])));
        assert!(!site.exists_exact(&parts(&["guide", "..", "index.html"])));
        // 空路径不算文件（对应 TS 里 statSync(siteDir).isFile() === false）。
        assert!(!site.exists_exact(&[]));
    }

    #[test]
    fn resolver_handles_root_relative_and_site_relative_refs() {
        let (_temp, site) = site();
        let resolver = Resolver {
            site: &site,
            base_path: "/",
        };
        let page = parts(&["guide", "Index.html"]);

        // 站点根相对。
        assert_eq!(
            resolver.resolve("/css/main.css", &page),
            Some(parts(&["css", "main.css"]))
        );
        // 同目录相对。
        assert_eq!(
            resolver.resolve("Index.html", &page),
            Some(parts(&["guide", "Index.html"]))
        );
        // 目录 → index.html 兜底（站点根下有 index.html）。
        assert_eq!(resolver.resolve("/", &page), Some(parts(&["index.html"])));
        // 省略 .html。
        assert_eq!(
            resolver.resolve("../index", &page),
            Some(parts(&["index.html"]))
        );
        // 越界、缺失、空引用。
        assert_eq!(resolver.resolve("../../etc/passwd", &page), None);
        assert_eq!(resolver.resolve("/nope.css", &page), None);
        assert_eq!(resolver.resolve("#frag", &page), None);
    }

    #[test]
    fn resolver_strips_the_base_path_prefix() {
        let (_temp, site) = site();
        let resolver = Resolver {
            site: &site,
            base_path: "/zola-vitepress-theme/",
        };
        let page = parts(&["index.html"]);
        assert_eq!(
            resolver.resolve("/zola-vitepress-theme/css/main.css", &page),
            Some(parts(&["css", "main.css"]))
        );
        // base 前缀不匹配时不得回退按站点根解析（与 TS 的行为有意不同：
        // 子路径部署下 /x 会请求域名根，真实结果是 404）。
        assert_eq!(
            resolver.resolve("/zola-vitepress-theme-other/css/main.css", &page),
            None
        );
        assert_eq!(resolver.resolve("/css/main.css", &page), None);
        assert_eq!(resolver.resolve("/logo.svg", &page), None);
    }

    #[test]
    fn resolver_rejects_absolute_host_paths() {
        let (_temp, site) = site();
        let resolver = Resolver {
            site: &site,
            base_path: "/",
        };
        let page = parts(&["index.html"]);
        assert_eq!(resolver.resolve("C:/Windows/win.ini", &page), None);
        assert_eq!(resolver.resolve("\\\\server\\share\\x", &page), None);
        assert_eq!(resolver.resolve("\\index.html", &page), None);
    }

    #[test]
    fn candidates_append_index_and_html_suffixes() {
        let list = candidates(&parts(&["a"]));
        assert_eq!(
            list,
            vec![
                parts(&["a"]),
                parts(&["a", "index.html"]),
                parts(&["a.html"])
            ]
        );
    }
}
