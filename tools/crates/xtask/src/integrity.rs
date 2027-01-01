//! npm `dist.integrity` 解析与校验，以及 `--check` 摘要用的短 sha256。
//!
//! 只支持 `sha512-…` / `sha256-…`（base64 摘要），与 `npm dist.integrity` 的
//! 书写形式一致。校验失败必须视为致命错误：被篡改或被覆盖的缓存会让上游内容
//! 直接进入 `sass/vendor`。

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use sha2::{Digest, Sha256, Sha512};

/// 摘要算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Algorithm {
    /// SHA-512（npm 默认）。
    Sha512,
    /// SHA-256（较少使用，但受支持）。
    Sha256,
}

impl Algorithm {
    /// 算法在 `dist.integrity` 里的名字。
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Sha512 => "sha512",
            Self::Sha256 => "sha256",
        }
    }

    fn parse(name: &str) -> Result<Self> {
        match name {
            "sha512" => Ok(Self::Sha512),
            "sha256" => Ok(Self::Sha256),
            other => bail!("不支持的 integrity 算法 {other}（只支持 sha512 / sha256）"),
        }
    }
}

/// 一条 `algorithm-base64` 形式的期望摘要。
#[derive(Debug, Clone)]
pub(crate) struct Integrity {
    algorithm: Algorithm,
    expected: String,
}

impl Integrity {
    /// 解析 `sha512-<base64>`。
    pub(crate) fn parse(specified: &str) -> Result<Self> {
        let (algorithm, expected) = specified
            .split_once('-')
            .with_context(|| format!("integrity 缺少 `-` 分隔符：{specified}"))?;
        if expected.is_empty() {
            bail!("integrity 缺少摘要：{specified}");
        }
        Ok(Self {
            algorithm: Algorithm::parse(algorithm)?,
            expected: expected.to_string(),
        })
    }

    /// 重新拼回 `sha512-<base64>`（用于错误信息）。
    pub(crate) fn as_spec(&self) -> String {
        format!("{}-{}", self.algorithm.name(), self.expected)
    }

    /// 计算 `data` 的 base64 摘要。
    pub(crate) fn digest(&self, data: &[u8]) -> String {
        match self.algorithm {
            Algorithm::Sha512 => BASE64_STANDARD.encode(Sha512::digest(data)),
            Algorithm::Sha256 => BASE64_STANDARD.encode(Sha256::digest(data)),
        }
    }

    /// 校验 `data`，不匹配时返回错误（调用方负责清理缓存）。
    pub(crate) fn verify(&self, data: &[u8]) -> Result<()> {
        let actual = self.digest(data);
        if actual != self.expected {
            bail!(
                "integrity mismatch (expected {}, got {}-{})",
                self.as_spec(),
                self.algorithm.name(),
                actual
            );
        }
        Ok(())
    }
}

/// sha256 的十六进制表示（小写）。
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let bytes: &[u8] = digest.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(nibble(byte >> 4));
        out.push(nibble(byte & 0x0f));
    }
    out
}

/// sha256 十六进制的前 12 位，用于 `--check` 差异摘要。
pub(crate) fn sha256_short(data: &[u8]) -> String {
    sha256_hex(data).chars().take(12).collect()
}

fn nibble(value: u8) -> char {
    match value {
        0..=9 => char::from(b'0' + value),
        _ => char::from(b'a' + value - 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// vitepress 2.0.0-alpha.21 的 npm dist.integrity，顺带验证摘要实现。
    const VITEPRESS: &str = "sha512-b2PFPIw2mVfxDi490FhSq4AlkFi17b9lofLCqWfH4uPKz/dF4oy2C9vBpP2r7l7hl2hc5BG7OTRPvRFfRzF7MA==";

    #[test]
    fn parse_reports_algorithm_and_spec() {
        let integrity = Integrity::parse(VITEPRESS).expect("可解析");
        assert_eq!(integrity.algorithm, Algorithm::Sha512);
        assert_eq!(integrity.as_spec(), VITEPRESS);
    }

    #[test]
    fn parse_rejects_unknown_algorithm() {
        let err = Integrity::parse("md5-abc").expect_err("md5 不受支持");
        assert!(err.to_string().contains("不支持的 integrity 算法"));
    }

    #[test]
    fn parse_rejects_missing_separator() {
        assert!(Integrity::parse("sha512").is_err());
        assert!(Integrity::parse("sha512-").is_err());
    }

    #[test]
    fn verify_accepts_matching_digest() {
        let integrity = Integrity::parse(VITEPRESS).expect("可解析");
        // 用实现自身算出的摘要必然匹配；不匹配路径见下一个用例。
        let digest = integrity.digest(b"payload");
        let matching = Integrity::parse(&format!("sha512-{digest}")).expect("可解析");
        matching.verify(b"payload").expect("摘要应匹配");
    }

    #[test]
    fn verify_rejects_tampered_payload() {
        // 校验失败路径：内容被换掉时必须返回错误，而不是静默通过。
        let integrity = Integrity::parse(VITEPRESS).expect("可解析");
        let err = integrity
            .verify(b"tampered")
            .expect_err("篡改后的内容必须校验失败");
        let message = err.to_string();
        assert!(message.contains("integrity mismatch"), "{message}");
        assert!(message.contains("sha512-"), "{message}");
    }

    #[test]
    fn short_hash_is_twelve_hex_chars() {
        let short = sha256_short(b"payload");
        assert_eq!(short.len(), 12);
        assert!(short.chars().all(|c| c.is_ascii_hexdigit()));
        // 确定性：同输入两次结果相同。
        assert_eq!(short, sha256_short(b"payload"));
        // sha256("") 的已知前缀。
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
