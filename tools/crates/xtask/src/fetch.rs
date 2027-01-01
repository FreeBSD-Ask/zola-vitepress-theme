//! npm 固定源 tarball 的下载、缓存与校验，以及最小化的 tar.gz 解包。
//!
//! 缓存约定沿用原脚本：`<缓存目录>/package.tgz` 与解包目录
//! `<缓存目录>/package/`。每次运行都会重新校验 tarball 的 integrity 并重新
//! 解包——解包出来的文件可以被任何写缓存的人替换，标记文件无法证明它们没被改过。

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::integrity::Integrity;
use crate::paths::Repo;

/// 一个固定版本的 npm 源。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source {
    /// 日志里打印的 `name@version`。
    pub spec: &'static str,
    /// tarball 的完整 URL。
    pub tarball: &'static str,
    /// `npm dist.integrity`，形如 `sha512-<base64>`。
    pub integrity: &'static str,
}

/// 缓存根目录（`<仓库>/.cache`）的句柄。
#[derive(Debug)]
pub(crate) struct Fetcher {
    cache_root: PathBuf,
}

impl Fetcher {
    /// 以 `<仓库>/.cache` 为缓存根。
    pub(crate) fn new(repo: &Repo) -> Self {
        Self {
            cache_root: repo.join(".cache"),
        }
    }

    /// 缓存子目录（如 `vendor-css`、`fonts/upstream`）。
    pub(crate) fn cache_dir(&self, rel: &str) -> PathBuf {
        self.cache_root
            .join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// 确保缓存里存在通过 integrity 校验的 `package.tgz`，返回其路径。
    ///
    /// 两种失败情形都致命，但提示不同：
    /// * 无缓存且下载失败 → 报告 URL 与网络错误；
    /// * 有缓存但校验失败 → 删除缓存并提示原因（上游换版本或缓存被篡改）。
    pub(crate) fn ensure_tarball(&self, dir: &Path, source: &Source) -> Result<PathBuf> {
        fs::create_dir_all(dir).with_context(|| format!("无法创建缓存目录 {}", dir.display()))?;
        let tgz = dir.join("package.tgz");
        let integrity = Integrity::parse(source.integrity)
            .with_context(|| format!("{}: integrity 声明无效", source.spec))?;

        if !tgz.is_file() {
            self.download_to(&tgz, source)?;
        }

        let data = fs::read(&tgz).with_context(|| format!("无法读取 {}", tgz.display()))?;
        if let Err(first_err) = integrity.verify(&data) {
            // A stale/corrupted cache is deleted and re-downloaded once in the
            // same run instead of forcing the user to run the command again.
            let _ = fs::remove_file(&tgz);
            println!(
                "{}: 缓存校验失败（{first_err}），已删除并重新下载",
                source.spec
            );
            if let Err(error) = self.download_to(&tgz, source) {
                bail!(
                    "{}: {first_err} — 已删除旧的缓存文件 {}，重新下载也失败：{error:#}",
                    file_name(&tgz),
                    tgz.display()
                );
            }
            let data = fs::read(&tgz).with_context(|| format!("无法读取 {}", tgz.display()))?;
            if let Err(second_err) = integrity.verify(&data) {
                let _ = fs::remove_file(&tgz);
                bail!(
                    "{}: {second_err} — 重新下载后仍无法通过校验，已删除缓存文件 {}；若上游确实换了版本，请同步更新 xtask 里的 integrity",
                    file_name(&tgz),
                    tgz.display()
                );
            }
        }
        Ok(tgz)
    }

    fn download_to(&self, tgz: &Path, source: &Source) -> Result<()> {
        println!("download {}", source.spec);
        let bytes = download(source.tarball).with_context(|| {
            format!(
                "{}: 无本地缓存且下载失败（缓存路径 {}）",
                source.tarball,
                tgz.display()
            )
        })?;
        fs::write(tgz, &bytes).with_context(|| format!("无法写入 {}", tgz.display()))
    }

    /// 把 `tgz` 中路径（含 `package/` 前缀）匹配 `prefixes` 的文件解到
    /// `<dir>/package/`，返回该目录。
    ///
    /// 解包前先删除旧目录，保证不会残留上一版本的过期文件。
    pub(crate) fn extract(&self, tgz: &Path, dir: &Path, prefixes: &[&str]) -> Result<PathBuf> {
        let package = dir.join("package");
        if package.exists() {
            fs::remove_dir_all(&package)
                .with_context(|| format!("无法清理解包目录 {}", package.display()))?;
        }
        fs::create_dir_all(&package)
            .with_context(|| format!("无法创建解包目录 {}", package.display()))?;

        unpack(tgz, &package, prefixes).with_context(|| format!("无法解包 {}", tgz.display()))?;
        Ok(package)
    }
}

/// Upper bound for a downloaded npm tarball (256 MiB); the font package is
/// currently ~50 MB, so this leaves headroom without allowing unbounded reads.
const MAX_TARBALL_BYTES: u64 = 256 * 1024 * 1024;

/// 下载 URL 到内存。
fn download(url: &str) -> Result<Vec<u8>> {
    let mut response = match ureq::get(url).call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(code)) => bail!("{url}: HTTP {code}"),
        Err(err) => {
            return Err(anyhow::Error::new(err).context(format!("{url}: 请求失败")));
        }
    };

    let status = response.status();
    if !status.is_success() {
        bail!("{url}: HTTP {}", status.as_u16());
    }

    // 字体包有 50 MB 以上，必须放开 ureq 3 默认的响应体上限；同时设一个
    // 硬上限，避免被异常上游或无限流拖垮内存。
    let body = response.body_mut().with_config();
    body.limit(MAX_TARBALL_BYTES)
        .read_to_vec()
        .map_err(|err| anyhow::anyhow!("{url}: 读取响应体失败: {err}"))
}

fn unpack(tgz: &Path, package: &Path, prefixes: &[&str]) -> Result<()> {
    let file = fs::File::open(tgz)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    for entry in archive.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let raw: PathBuf = entry.path()?.into_owned();
        let relative = sanitise(&raw)?;
        // npm tarball 的所有条目都在 `package/` 之下；去掉这一层，让它落在
        // `<缓存目录>/package/` 里面，得到与原脚本 `tar -xzf` 相同的布局。
        let Ok(rest) = relative.strip_prefix("package") else {
            continue;
        };
        let name = rest.to_string_lossy().replace('\\', "/");
        if !prefixes.iter().any(|prefix| name_matches(prefix, &name)) {
            continue;
        }
        let target = package.join(rest);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        entry.unpack(&target)?;
    }
    Ok(())
}

/// 前缀匹配：目录前缀以 `/` 结尾，单文件前缀则要求完全相等。
///
/// 后者避免 `icons.json` 意外命中 `icons.json.bak` 之类的条目。
fn name_matches(prefix: &str, name: &str) -> bool {
    let prefix = prefix.strip_prefix("package/").unwrap_or(prefix);
    if prefix.is_empty() {
        return true;
    }
    if prefix.ends_with('/') {
        name.starts_with(prefix)
    } else {
        name == prefix
    }
}

/// 拒绝绝对路径、`..` 与盘符前缀，只接受普通路径分量。
fn sanitise(path: &Path) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => bail!("拒绝不安全的归档路径：{}", path.display()),
        }
    }
    if out.as_os_str().is_empty() {
        bail!("归档条目路径为空");
    }
    Ok(out)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitise_strips_leading_dot_slash() {
        let path = sanitise(Path::new("./package/icons.json")).expect("可接受");
        assert_eq!(path, PathBuf::from("package").join("icons.json"));
    }

    #[test]
    fn sanitise_rejects_parent_traversal() {
        assert!(sanitise(Path::new("../etc/passwd")).is_err());
        assert!(sanitise(Path::new("package/../../evil")).is_err());
    }

    #[test]
    fn prefix_matching_distinguishes_files_from_directories() {
        assert!(name_matches("package/icons.json", "icons.json"));
        assert!(!name_matches("package/icons.json", "icons.json.bak"));
        assert!(name_matches(
            "package/dist/client/theme-default/fonts/",
            "dist/client/theme-default/fonts/a.woff2"
        ));
        assert!(!name_matches(
            "package/dist/client/theme-default/fonts/",
            "dist/client/theme-default/styles/fonts.css"
        ));
    }

    #[test]
    fn unpack_strips_the_leading_package_directory() {
        use std::io::Write as _;

        let temp = tempfile::tempdir().expect("tempdir");
        let tgz = temp.path().join("package.tgz");
        {
            let file = fs::File::create(&tgz).expect("create");
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);
            for (path, data) in [
                ("package/icons.json", &b"{\"icons\":{}}"[..]),
                ("package/noise.txt", &b"skip me"[..]),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                builder
                    .append_data(&mut header, path, data)
                    .expect("append");
            }
            let encoder = builder.into_inner().expect("finish tar");
            encoder
                .finish()
                .expect("finish gzip")
                .flush()
                .expect("flush");
        }

        let dir = temp.path().join("icons");
        fs::create_dir_all(&dir).expect("mkdir");
        let fetcher = Fetcher {
            cache_root: temp.path().to_path_buf(),
        };
        let package = fetcher
            .extract(&tgz, &dir, &["package/icons.json"])
            .expect("解包成功");
        assert!(package.join("icons.json").is_file(), "只解出请求的文件");
        assert!(!package.join("noise.txt").exists(), "未请求的文件不应解出");
        // 关键回归：不得出现 package/package 这种重复层级。
        assert!(
            !package.join("package").exists(),
            "不应出现嵌套的 package 目录"
        );
        assert_eq!(
            fs::read(package.join("icons.json")).expect("read"),
            b"{\"icons\":{}}"
        );
    }

    #[test]
    fn ensure_tarball_rejects_wrong_integrity_and_deletes_cache() {
        // The retry path performs a real HTTPS request setup; ureq/rustls
        // needs the process-level provider that `main` normally installs.
        crate::install_crypto_provider();
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path().join("vendor-css");
        fs::create_dir_all(&dir).expect("mkdir");
        let tgz = dir.join("package.tgz");
        fs::write(&tgz, b"not a tarball").expect("write");

        let source = Source {
            spec: "demo@1.0.0",
            tarball: "https://example.invalid/demo-1.0.0.tgz",
            // 空字符串的 sha512，与被写入的内容必然不匹配。
            integrity: "sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==",
        };
        let fetcher = Fetcher {
            cache_root: temp.path().to_path_buf(),
        };
        let err = fetcher
            .ensure_tarball(&dir, &source)
            .expect_err("integrity 不匹配必须失败");
        let message = err.to_string();
        assert!(message.contains("integrity mismatch"), "{message}");
        assert!(message.contains("已删除旧的缓存文件"), "{message}");
        // 坏缓存必须被删掉，否则下次运行还会读到它。
        assert!(!tgz.exists(), "校验失败后应删除缓存 tarball");
    }

    #[test]
    fn ensure_tarball_accepts_matching_digest() {
        let temp = tempfile::tempdir().expect("tempdir");
        let dir = temp.path().join("demo");
        fs::create_dir_all(&dir).expect("mkdir");
        let payload: &[u8] = b"cached tarball bytes";
        fs::write(dir.join("package.tgz"), payload).expect("write");

        let digest = crate::integrity::Integrity::parse(
            "sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==",
        )
        .expect("parse");
        let spec = format!("sha512-{}", digest.digest(payload));
        let source = Source {
            spec: "demo@1.0.0",
            tarball: "https://example.invalid/demo-1.0.0.tgz",
            integrity: Box::leak(spec.into_boxed_str()),
        };
        let fetcher = Fetcher {
            cache_root: temp.path().to_path_buf(),
        };
        let tgz = fetcher.ensure_tarball(&dir, &source).expect("校验通过");
        assert!(tgz.is_file());
        assert!(dir.join("package.tgz").is_file(), "命中缓存不应重新下载");
    }
}
