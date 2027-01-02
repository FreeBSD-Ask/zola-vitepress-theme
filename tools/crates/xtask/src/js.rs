//! JavaScript 语义的少量移植：`encodeURIComponent` 与 UTF-16 长度。
//!
//! 产物必须与 TypeScript 版逐字节一致，因此这里不做"等价改写"，而是照抄
//! ECMAScript `encodeURIComponent` 的转义集合，以及 `build-icons.ts` 在其结果
//! 之上做的四个反向替换。

/// `encodeURIComponent` 保留不转义的 ASCII 字符集合：
/// `A-Z a-z 0-9 - _ . ! ~ * ' ( )`。
fn is_unreserved(byte: u8) -> bool {
    matches!(byte,
        b'A'..=b'Z'
        | b'a'..=b'z'
        | b'0'..=b'9'
        | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')')
}

/// `encodeURIComponent(input)` 的等价实现。
///
/// 非 ASCII 字符按 UTF-8 字节逐字节转义，与 ECMAScript 的行为一致；十六进制
/// 字母大写（`%2F` 而不是 `%2f`）。
pub(crate) fn encode_uri_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &byte in bytes {
        if is_unreserved(byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            let high =
                char::from_digit(u32::from(byte >> 4), 16).map(|digit| digit.to_ascii_uppercase());
            out.push(high.unwrap_or('0'));
            let low = char::from_digit(u32::from(byte & 0x0f), 16)
                .map(|digit| digit.to_ascii_uppercase());
            out.push(low.unwrap_or('0'));
        }
    }
    out
}

/// `build-icons.ts` 里的 SVG data URI 编码：
/// `encodeURIComponent(svg)` 之后把 `%20 %2F %3D %3A` 还原为字面字符。
pub(crate) fn svg_data_uri(svg: &str) -> String {
    encode_uri_component(svg)
        .replace("%20", " ")
        .replace("%2F", "/")
        .replace("%3D", "=")
        .replace("%3A", ":")
}

/// 把 `usize` 按 JS 数值语义转成 `f64`。
///
/// 标准库没有 `From<usize> for f64`；十进制解析与 `as f64` 同样按最近舍入，
/// 且不触发 `as_conversions`。
pub(crate) fn usize_to_f64(value: usize) -> f64 {
    value.to_string().parse().unwrap_or(f64::INFINITY)
}

/// 把 `u64` 按数值语义转成 `f64`（标准库没有 `From<u64> for f64`）。
pub(crate) fn u64_to_f64(value: u64) -> f64 {
    value.to_string().parse().unwrap_or(f64::INFINITY)
}

/// 字符串的 UTF-16 码元数量，对齐 JavaScript 的 `String.prototype.length`。
///
/// 用于复现 `(css.length / 1024).toFixed(0)` 这类日志里的数字。
pub(crate) fn utf16_len(input: &str) -> usize {
    input.chars().map(char::len_utf16).sum()
}

/// 复现 `number.toFixed(0)`：按"四舍五入、半数进位"取整。
///
/// Rust 的 `{:.0}` 用银行家舍入（半数取偶），与 JavaScript 不同，因此这里显式
/// 实现，保证 `fonts.css` 的 KB 日志与 TS 版一致。
pub(crate) fn to_fixed_0(value: f64) -> i64 {
    let floor = value.floor();
    let fraction = value - floor;
    let rounded = if fraction >= 0.5 { floor + 1.0 } else { floor };
    // f64 已经过 floor/加一得到整数，十进制表示可直接还原成 i64；超出 i64 的
    // 极端值按饱和处理，与 Rust 的 `as` 转换一致。
    rounded
        .to_string()
        .parse()
        .unwrap_or(if rounded.is_sign_negative() {
            i64::MIN
        } else {
            i64::MAX
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_uri_component_keeps_unreserved_ascii() {
        assert_eq!(
            encode_uri_component("abcXYZ0189-_.!~*'()"),
            "abcXYZ0189-_.!~*'()"
        );
    }

    #[test]
    fn encode_uri_component_escapes_uppercase_hex() {
        assert_eq!(encode_uri_component("/:= \"<>"), "%2F%3A%3D%20%22%3C%3E");
    }

    #[test]
    fn encode_uri_component_escapes_utf8_bytes() {
        // 非 ASCII 按 UTF-8 字节转义，与 ECMAScript 一致。
        assert_eq!(encode_uri_component("霞"), "%E9%9C%9E");
        // 字面 `%` 必须先被转义，保证反向替换不会命中原始内容。
        assert_eq!(encode_uri_component("%20"), "%2520");
    }

    #[test]
    fn svg_data_uri_restores_four_sequences() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' width='24' height='24'><path d='M0 0'/></svg>";
        let uri = svg_data_uri(svg);
        assert_eq!(
            uri,
            "%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' width='24' height='24'%3E%3Cpath d='M0 0'/%3E%3C/svg%3E"
        );
        assert!(!uri.contains("%20"));
        assert!(!uri.contains("%2F"));
        assert!(!uri.contains("%3D"));
        assert!(!uri.contains("%3A"));
        // 确定性：同输入两次结果相同。
        assert_eq!(uri, svg_data_uri(svg));
    }

    #[test]
    fn utf16_len_counts_code_units() {
        assert_eq!(utf16_len("abc"), 3);
        // 汉字一个 UTF-16 码元，而 UTF-8 占 3 字节。
        assert_eq!(utf16_len("霞鹜"), 2);
        // 增补平面字符占两个码元。
        assert_eq!(utf16_len("😀"), 2);
    }

    #[test]
    fn to_fixed_0_matches_js_rounding() {
        assert_eq!(to_fixed_0(451.604_492_187_5), 452);
        assert_eq!(to_fixed_0(1.5), 2);
        assert_eq!(to_fixed_0(2.5), 3);
        assert_eq!(to_fixed_0(1.4), 1);
    }
}
