//! 行号索引：把字节偏移映射成 1 起的行号，供 `--json` 报告定位。

/// 预先算好的换行位置表。
#[derive(Debug, Clone)]
pub(crate) struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    /// 扫描一遍文本，记录每行的起始字节偏移。
    pub(crate) fn new(text: &str) -> Self {
        let mut starts = vec![0usize];
        for (offset, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(offset.saturating_add(1));
            }
        }
        Self { starts }
    }

    /// 偏移所在的行号（1 起）；偏移超出文本时返回最后一行。
    pub(crate) fn line_of(&self, offset: usize) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(index) => index.saturating_add(1),
            Err(index) => index.max(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_numbers_are_one_based() {
        let text = "abc\ndef\n\nghi";
        let index = LineIndex::new(text);
        assert_eq!(index.line_of(0), 1);
        assert_eq!(index.line_of(2), 1);
        assert_eq!(index.line_of(4), 2);
        assert_eq!(index.line_of(8), 3);
        assert_eq!(index.line_of(9), 4);
    }

    #[test]
    fn crlf_text_counts_lines_by_newline() {
        let text = "a\r\nb\r\nc";
        let index = LineIndex::new(text);
        assert_eq!(index.line_of(0), 1);
        // `b` 在第 2 行（偏移 3）。
        assert_eq!(index.line_of(3), 2);
        // `c` 在第 3 行（偏移 6）。
        assert_eq!(index.line_of(6), 3);
    }

    #[test]
    fn offset_past_the_end_clamps_to_the_last_line() {
        let index = LineIndex::new("a\nb");
        assert_eq!(index.line_of(999), 2);
    }
}
