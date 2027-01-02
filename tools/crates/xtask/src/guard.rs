//! `cargo xtask guard` — 防止 Node/Bun/Python 回潮的仓库门。
//!
//! ```text
//! cargo xtask guard --check            # 六项全查，任一失败退出 1
//! cargo xtask guard --self-test        # 六条篡改负例（六项各一条），证明 --check 真的会失败
//! cargo xtask guard --write-whitelist  # 按当前实际命中重写白名单（仅维护者）
//! ```
//!
//! 六项检查：
//!
//! 1. **白名单精确到文件**：全仓扫描命中运行时词的文件，必须与
//!    `scripts/no-node-whitelist.txt` **逐行相等**（排序后比较，多一条少一条都算漂移）。
//! 2. **工作流禁令**：`.github/workflows/*.yml` 不得出现 `setup-node|setup-bun|bun install|
//!    bun run|npm |npx `，`pages.yml` 另禁 `python3 -m pip`。
//! 3. **生成站点纯净**：统一的 `scripts/build-site.sh` 模板与可选的实际 `build.sh` 里，
//!    可执行命令只能是 `zola` / `pagefind` / `pagefind_extended`，且不得出现
//!    `node_modules`。
//! 4. **冻结哈希**：`package.json` 与 `bun.lock` 的 sha256 必须等于
//!    `.ci/no-node-frozen.sha256`；**一侧缺失也算漂移**（要么文件在、要么哈希行在，
//!    两边必须同时存在或同时消失——S5 删除时按同一提交改这两处）。
//! 5. **脚本清单**：`.ts/.mjs/.cjs/.py` 文件必须出现在白名单里；`static/js/` 是主题
//!    运行时资源（MathJax 等第三方 bundle），显式豁免，不参与词扫描也不受本条约束。
//! 6. **运行时调用（硬规则）**：Rust 源码不得通过 `Command::new` / `.arg` 调用
//!    Node/npm/npx/bun/Python（含 shell 包装串首词与版本化 python3.x 名称）。
//!
//! ## 为什么白名单要"逐行相等"而不是"子集"
//!
//! 只查"命中都在白名单里"不够：那样白名单会无限膨胀，删掉运行时依赖后也没人回收。
//! 要求相等后，白名单只能做减法——S5 删掉 `bin/*.ts`、`package.json` 时，必须同步
//! 删掉对应行，门禁才算真的干净。代价是任何新增的"提到 npm 的文档"都要维护者
//! 显式跑一次 `--write-whitelist` 并 review 差异，这正是"防回潮"想要的摩擦。
//!
//! ## 自测为什么不 `git checkout --` 复原
//!
//! 被测文件（例如 `sass/_custom.scss`）可能带着别人未提交的改动，`git checkout --`
//! 会把这些改动一起丢掉。自测改为**内存快照 + `Drop` 逐字节写回**：即使断言 panic，
//! 守卫对象也会在栈展开时把文件恢复成进入时的字节。结束时还会再比一次字节，只有
//! 完全一致才报"复原干净"。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;

use crate::integrity::sha256_hex;
use crate::paths::Repo;

/// 白名单文件（相对仓库根）。
pub(crate) const WHITELIST_PATH: &str = "scripts/no-node-whitelist.txt";
/// 冻结哈希文件（相对仓库根）。
pub(crate) const FROZEN_PATH: &str = ".ci/no-node-frozen.sha256";

/// 编译模块内的静态正则（字面量在测试里全部覆盖，编译失败属于编程错误）。
#[expect(clippy::expect_used, reason = "静态正则字面量固定有效，编译期无法表达校验")]
fn compile_regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("静态正则必然有效")
}

/// 判断路径字符串的扩展名是否等于 `ext`（大小写不敏感）。
fn has_extension(path: &str, ext: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|value| value.eq_ignore_ascii_case(ext))
}

/// 运行时词：命中任一个的文件就必须进白名单。
static RUNTIME_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    compile_regex(r"(?i)\b(?:bun|node|npm|npx|python3?|pip|fonttools|playwright)\b")
});

/// 工作流里禁止出现的写法。
static WORKFLOW_BANNED: LazyLock<Regex> = LazyLock::new(|| {
    compile_regex(
        r"(?i)(setup-node|setup-bun|bun\s+(?:install|run)|(?:npm|npx|pnpm|yarn|corepack)\s+)",
    )
});

/// 只在 `pages.yml` 额外禁止的写法。
static PAGES_BANNED: LazyLock<Regex> =
    LazyLock::new(|| compile_regex(r"python3?(?:\.\d+)?\s+-m\s+pip"));

/// `build.sh` 模板里不允许出现的词。
static BUILD_BANNED: LazyLock<Regex> = LazyLock::new(|| {
    compile_regex(r"(?i)\b(?:node|bun|npm|npx|yarn|pnpm|python3?)\b|node_modules")
});

/// 脚本类扩展名。
const SCRIPT_EXTS: [&str; 4] = [".ts", ".mjs", ".cjs", ".py"];

/// 扫描时跳过的目录名（任意层级）。
///
/// `public-check` 是本地备用构建目录（与 `public` 一样已在 `.gitignore`）；
/// `.mimosa` 是编辑器/代理钩子的状态目录，`.rumdl_cache` 是 Markdown 检查器
/// 的缓存，都不属于仓库内容。
const SKIP_DIRS: [&str; 12] = [
    ".git",
    "node_modules",
    "public",
    "public-check",
    "demo",
    ".cache",
    ".mimosa",
    ".rumdl_cache",
    "target",
    "tmp",
    "logs",
    "test-output",
];

/// 主题运行时资源目录：第三方 JS bundle，不参与扫描也不受脚本清单约束。
const RUNTIME_ASSET_PREFIX: &str = "static/js/";

/// 扫描时按路径整文件跳过的文件。
///
/// * 白名单自身：它列出的路径会把自己也带进来；
/// * 冻结哈希清单：`bun.lock` 这样的行名本身就会命中词表，而它只是一份摘要。
const SCAN_SKIP_FILES: [&str; 2] = [WHITELIST_PATH, FROZEN_PATH];

/// 单个检查项的结果。
#[derive(Debug)]
pub(crate) struct Item {
    /// 检查项名字（日志用）。
    pub name: &'static str,
    /// 明细；为空表示通过。
    pub failures: Vec<String>,
    /// 失败时附一句提示（例如"这是 S5 待办"），避免被误判成配置错误。
    pub hint: Option<&'static str>,
}

impl Item {
    fn pass(name: &'static str) -> Self {
        Self {
            name,
            failures: Vec::new(),
            hint: None,
        }
    }

    fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }
}

/// 运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// 只检查。
    Check,
    /// 跑三条篡改负例。
    SelfTest,
    /// 重新生成白名单。
    WriteWhitelist,
}

/// 执行任务，返回进程退出码。
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
pub(crate) fn run(repo: &Repo, mode: Mode) -> Result<i32> {
    match mode {
        Mode::Check => {
            let items = check_all(repo)?;
            print_items(&items);
            if items.iter().all(Item::is_ok) {
                println!("guard: 全部通过");
                Ok(0)
            } else {
                eprintln!("guard: 有检查项失败（见上）");
                Ok(1)
            }
        }
        Mode::WriteWhitelist => write_whitelist(repo),
        Mode::SelfTest => self_test(repo),
    }
}

/// 跑全部检查。
pub(crate) fn check_all(repo: &Repo) -> Result<Vec<Item>> {
    let hits = scan_hits(repo);
    Ok(vec![
        check_whitelist(repo, &hits),
        check_workflows(repo)?,
        check_build_script(repo)?,
        check_frozen_hashes(repo),
        check_script_inventory(repo),
        check_runtime_invocations(repo),
    ])
}

#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
fn print_items(items: &[Item]) {
    for item in items {
        if item.is_ok() {
            println!("ok   {}", item.name);
        } else {
            println!("FAIL {}", item.name);
            for line in &item.failures {
                println!("       {line}");
            }
            if let Some(hint) = item.hint {
                println!("       ↳ {hint}");
            }
        }
    }
}

/// 1) 白名单与实际命中逐行相等。
fn check_whitelist(repo: &Repo, hits: &BTreeSet<String>) -> Item {
    let path = repo.join(WHITELIST_PATH);
    let Ok(text) = fs::read_to_string(&path) else {
        let mut item = Item::pass("白名单");
        item.failures.push(format!(
            "{WHITELIST_PATH}: 文件不存在；用 `cargo xtask guard --write-whitelist` 生成"
        ));
        return item;
    };
    let listed: BTreeSet<String> = parse_whitelist(&text);
    let mut item = Item::pass("白名单");

    for missing in hits.difference(&listed) {
        item.failures
            .push(format!("{missing}: 命中运行时词但不在白名单里"));
    }
    for extra in listed.difference(hits) {
        item.failures.push(format!(
            "{extra}: 白名单里有、但已不再命中（删除该行以收缩白名单）"
        ));
    }
    item
}

/// 2) 工作流禁令。
fn check_workflows(repo: &Repo) -> Result<Item> {
    let dir = repo.join(".github/workflows");
    let mut item = Item::pass("工作流禁令");
    item.hint =
        Some("S5 待办：CI 重写后这些行会消失，届时本项自动转绿；见 docs/contracts/no-node.md");
    let mut files: Vec<PathBuf> = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(&dir).with_context(|| format!("无法读取 {}", dir.display()))?
        {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if has_extension(&name, "yml") || has_extension(&name, "yaml") {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    if files.is_empty() {
        item.failures
            .push(".github/workflows: 没有任何工作流文件".to_string());
        return Ok(item);
    }

    for file in &files {
        let label = repo.relative(file);
        let text = fs::read_to_string(file).unwrap_or_default();
        let is_pages = label.ends_with("pages.yml") || label.ends_with("pages.yaml");
        for (index, line) in text.lines().enumerate() {
            if WORKFLOW_BANNED.is_match(line) {
                item.failures.push(format!(
                    "{label}:{}: 命中禁用写法（setup-node/setup-bun/bun install/bun run/npm/npx）",
                    index.saturating_add(1)
                ));
            }
            if is_pages && PAGES_BANNED.is_match(line) {
                item.failures.push(format!(
                    "{label}:{}: pages.yml 不得用 python3 -m pip",
                    index.saturating_add(1)
                ));
            }
        }
    }
    Ok(item)
}

/// 3) 生成的站点构建脚本只调用 zola / pagefind。
fn check_build_script(repo: &Repo) -> Result<Item> {
    let mut item = Item::pass("生成站点纯净");

    // (路径, 起始标记, 结束标记)；`None` 表示整个文件就是脚本。
    // `scripts/build-site.sh` 是唯一模板来源：转换器把它 include_str! 进
    // 生成的 build.sh，聚合站与 librebsd 部署脚本也直接调用它。
    let candidates: [(&str, Option<&str>, Option<&str>); 2] = [
        ("scripts/build-site.sh", None, None),
        ("demo/build.sh", None, None),
    ];

    let mut checked = 0usize;
    for (relative, start, end) in candidates {
        let path = repo.join(relative);
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).with_context(|| format!("无法读取 {relative}"))?;
        let script = match (start, end) {
            (Some(start), Some(end)) => {
                if let Some(script) = extract(&text, start, end) {
                    script
                } else {
                    item.failures.push(format!(
                        "{relative}: 找不到脚本模板标记 `{start}` … `{end}`（模板被移动？）"
                    ));
                    continue;
                }
            }
            _ => text.as_str(),
        };
        checked = checked.saturating_add(1);
        if !script.contains("zola build") {
            item.failures
                .push(format!("{relative}: 构建脚本里没有 `zola build`"));
        }
        for (index, line) in script.lines().enumerate() {
            if BUILD_BANNED.is_match(line) {
                item.failures.push(format!(
                    "{relative}:{}: 构建脚本里出现禁用词（node/bun/npm/npx/yarn/pnpm/python/node_modules）",
                    index.saturating_add(1)
                ));
            }
        }
        // 允许的命令白名单：除 shell 内建、少量 POSIX 文本工具（find/grep/head 等，见 SHELL_KEYWORDS）与 pagefind 系列外不该再有别的可执行名。
        for command in shell_commands(script) {
            if !matches!(command.as_str(), "zola" | "pagefind" | "pagefind_extended") {
                item.failures.push(format!(
                    "{relative}: 构建脚本调用了非白名单命令 `{command}`（只允许 zola/pagefind/pagefind_extended）"
                ));
            }
        }
    }

    if checked == 0 {
        item.failures
            .push("没有找到任何 build.sh 模板（scripts/build-site.sh、demo/build.sh）".to_string());
    }
    Ok(item)
}

/// 4) `package.json` / `bun.lock` 的冻结哈希。
fn check_frozen_hashes(repo: &Repo) -> Item {
    let mut item = Item::pass("冻结哈希");
    let frozen = repo.join(FROZEN_PATH);
    let Ok(text) = fs::read_to_string(&frozen) else {
        // Nothing to freeze: the repository no longer has a JavaScript
        // runtime dependency file. Any new one has to come back with a
        // frozen hash in the same commit.
        if !["package.json", "bun.lock"]
            .iter()
            .any(|relative| repo.join(relative).is_file())
        {
            return item;
        }
        let present = ["package.json", "bun.lock"]
            .into_iter()
            .filter(|relative| repo.join(relative).is_file())
            .collect::<Vec<_>>()
            .join("、");
        item.failures.push(format!(
            "{FROZEN_PATH}: 文件不存在；用 sha256sum 格式写入 `<hash>  <path>`{present}"
        ));
        return item;
    };
    let expected = parse_frozen(&text);
    if expected.is_empty() {
        if ["package.json", "bun.lock"]
            .iter()
            .any(|relative| repo.join(relative).is_file())
        {
            item.failures
                .push(format!("{FROZEN_PATH}: 没有解析出任何哈希行"));
        }
        return item;
    }

    for (relative, hash) in &expected {
        let path = repo.join(relative);
        let Ok(bytes) = fs::read(&path) else {
            // 文件被删而哈希行还在：说明有人只删了一半。
            item.failures.push(format!(
                "{relative}: 冻结文件里有它的哈希，但文件已不存在（两处要一起删）"
            ));
            continue;
        };
        let actual = sha256_hex(&bytes);
        if &actual != hash {
            item.failures.push(format!(
                "{relative}: sha256 与冻结值不一致（冻结 {}…，实际 {}…）",
                short(hash),
                short(&actual)
            ));
        }
    }

    // 反向：文件在、但冻结文件里没有它 → 等于把门关掉了，也算漂移。
    for relative in ["package.json", "bun.lock"] {
        if repo.join(relative).is_file() && expected.iter().all(|(path, _)| path != relative) {
            item.failures.push(format!(
                "{relative}: 文件存在但它不在 {FROZEN_PATH} 里（冻结门被绕过）"
            ));
        }
    }
    item
}

/// 5) 脚本清单：白名单外的 `.ts/.mjs/.cjs/.py` 一律不允许。
fn check_script_inventory(repo: &Repo) -> Item {
    let mut item = Item::pass("脚本清单");
    let path = repo.join(WHITELIST_PATH);
    let listed: BTreeSet<String> =
        fs::read_to_string(&path).map_or_default(|text| parse_whitelist(&text));

    for relative in repo_files(repo) {
        if relative.starts_with(RUNTIME_ASSET_PREFIX) {
            continue;
        }
        let is_script = SCRIPT_EXTS
            .iter()
            .any(|extension| relative.ends_with(extension));
        if !is_script {
            continue;
        }
        if !listed.contains(&relative) {
            item.failures.push(format!(
                "{relative}: 脚本文件不在白名单里（要么删除它，要么说明为什么必须保留）"
            ));
        }
    }
    item
}

/// 6) 硬规则：Rust 代码里真的去启动运行时进程。
///
/// 这一项**不接受白名单豁免**：注释里写 "npm tarball" 不算问题（[`strip_rust_comments`]
/// 已经把注释排除），但 `Command::new("node")` 这种真调用一旦出现，门就必须红。
fn check_runtime_invocations(repo: &Repo) -> Item {
    let mut item = Item::pass("运行时调用（硬规则）");
    for relative in repo_files(repo) {
        if !has_extension(&relative, "rs") {
            continue;
        }
        // This file lists the forbidden program names by construction; scanning
        // it would always report itself.
        if relative == "tools/crates/xtask/src/guard.rs" {
            continue;
        }
        let Ok(text) = fs::read_to_string(repo.join(&relative)) else {
            continue;
        };
        for target in command_targets(&strip_rust_comments(&text)) {
            item.failures.push(format!(
                "{relative}: 代码里以 `{target}` 启动子进程（此条永不豁免）"
            ));
        }
    }
    item
}

/// 允许在代码里被当作"外部命令"直接启动的名字——出现即失败。
const FORBIDDEN_PROGRAMS: [&str; 6] = ["node", "npm", "npx", "bun", "python", "python3"];

/// 抽出 `Command::new("…")` 与 `.arg("…")` 的字面量参数，返回命中的禁用程序名。
///
/// 只管字面量：`Command::new(var)` 抓不到（无法静态求值），这是本规则的已知边界，
/// 由白名单 + 工作流禁令兜底。
fn command_targets(code: &str) -> Vec<String> {
    static CALL_RE: LazyLock<Regex> = LazyLock::new(|| {
        compile_regex(r#"Command::new\s*\(\s*"([^"]*)"|\.arg\s*\(\s*"([^"]*)""#)
    });
    let mut found = Vec::new();
    for caps in CALL_RE.captures_iter(code) {
        let value = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map_or_default(|matched| matched.as_str());
        // Shell 包装串（`sh -c "npm ci"`、`cmd /c npm ci`）的首个词也要检查；
        // 版本化解释器（`python3.12`）归一到受禁名前缀。
        for token in value.split_whitespace() {
            let raw = token
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(token)
                .trim_end_matches(".exe")
                .to_ascii_lowercase();
            let base = if raw.starts_with("python3.") {
                "python3".to_string()
            } else {
                raw
            };
            if FORBIDDEN_PROGRAMS.contains(&base.as_str()) {
                found.push(base.clone());
                break;
            }
        }
    }
    found
}

/// 去掉 Rust 源码里的注释，只留代码与字符串字面量。
///
/// 白名单按**代码**判定：注释里写 "从 npm tarball 解包" 不该把文件拉进白名单。
/// 字符串必须原样保留，否则 `Command::new("node")` 这类真调用会被一起抹掉。
///
/// 逐字节扫描（输出仍是合法 UTF-8）：行注释、可嵌套块注释、普通/原始/字节字符串、
/// 字符字面量与生命周期。注释区间一定以 ASCII 分隔，因此删掉它们不会切断多字节字符。
#[expect(
    clippy::too_many_lines,
    reason = "逐字节状态机需在同一循环维护注释、字符串与字符字面量状态，拆分反而遮蔽状态转移"
)]
pub(crate) fn strip_rust_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;

    while i < bytes.len() {
        // 行注释
        if bytes.get(i) == Some(&b'/') && bytes.get(i.saturating_add(1)) == Some(&b'/') {
            while i < bytes.len() && bytes.get(i) != Some(&b'\n') {
                i = i.saturating_add(1);
            }
            continue;
        }
        // 块注释（Rust 允许嵌套）
        if bytes.get(i) == Some(&b'/') && bytes.get(i.saturating_add(1)) == Some(&b'*') {
            let mut depth = 1usize;
            i = i.saturating_add(2);
            while i < bytes.len() && depth > 0 {
                if bytes.get(i) == Some(&b'/')
                    && bytes.get(i.saturating_add(1)) == Some(&b'*')
                {
                    depth = depth.saturating_add(1);
                    i = i.saturating_add(2);
                } else if bytes.get(i) == Some(&b'*')
                    && bytes.get(i.saturating_add(1)) == Some(&b'/')
                {
                    depth = depth.saturating_sub(1);
                    i = i.saturating_add(2);
                } else {
                    i = i.saturating_add(1);
                }
            }
            continue;
        }
        // 原始字符串：r"…" / r#"…"# / br"…" / br#"…"#
        let raw_prefix = if bytes.get(i) == Some(&b'r') {
            Some(i)
        } else if bytes.get(i) == Some(&b'b') && bytes.get(i.saturating_add(1)) == Some(&b'r') {
            Some(i.saturating_add(1))
        } else {
            None
        };
        if let Some(prefix) = raw_prefix {
            let mut cursor = prefix.saturating_add(1);
            let mut hashes = 0usize;
            while bytes.get(cursor) == Some(&b'#') {
                hashes = hashes.saturating_add(1);
                cursor = cursor.saturating_add(1);
            }
            if bytes.get(cursor) == Some(&b'"') {
                let start = i;
                cursor = cursor.saturating_add(1);
                loop {
                    if cursor >= bytes.len() {
                        break;
                    }
                    if bytes.get(cursor) == Some(&b'"') && hashes == 0 {
                        cursor = cursor.saturating_add(1);
                        break;
                    }
                    if bytes.get(cursor) == Some(&b'"') {
                        let mut follow = cursor.saturating_add(1);
                        let mut seen = 0usize;
                        while seen < hashes && bytes.get(follow) == Some(&b'#') {
                            seen = seen.saturating_add(1);
                            follow = follow.saturating_add(1);
                        }
                        if seen == hashes {
                            cursor = follow;
                            break;
                        }
                    }
                    cursor = cursor.saturating_add(1);
                }
                let end = cursor.min(bytes.len());
                if let Some(slice) = bytes.get(start..end) {
                    out.extend_from_slice(slice);
                }
                i = cursor;
                continue;
            }
        }
        // 普通字符串 / 字节字符串
        let quote_at = if bytes.get(i) == Some(&b'"') {
            Some(i)
        } else if bytes.get(i) == Some(&b'b') && bytes.get(i.saturating_add(1)) == Some(&b'"') {
            Some(i.saturating_add(1))
        } else {
            None
        };
        if let Some(open) = quote_at {
            let start = i;
            let mut cursor = open.saturating_add(1);
            while cursor < bytes.len() {
                match bytes.get(cursor).copied() {
                    Some(b'\\') => cursor = cursor.saturating_add(2),
                    Some(b'"') => {
                        cursor = cursor.saturating_add(1);
                        break;
                    }
                    _ => cursor = cursor.saturating_add(1),
                }
            }
            let end = cursor.min(bytes.len());
            if let Some(slice) = bytes.get(start..end) {
                out.extend_from_slice(slice);
            }
            i = cursor;
            continue;
        }
        // 字符字面量（`'a'`、`'\n'`）与生命周期（`'a`）区分：后者不消耗闭合引号
        if bytes.get(i) == Some(&b'\'') {
            let mut cursor = i.saturating_add(1);
            // 转义字符（'\n'）与单字符字面量（'a'）都跳过两个字节；
            // 生命周期（'a）没有闭合引号，落到 else 分支逐字符处理。
            let escaped = bytes.get(cursor) == Some(&b'\\');
            let closes = bytes.get(cursor.saturating_add(1)) == Some(&b'\'');
            let is_literal = if escaped || closes {
                cursor = cursor.saturating_add(2);
                true
            } else {
                false
            };
            if is_literal && bytes.get(cursor) == Some(&b'\'') {
                cursor = cursor.saturating_add(1);
                if let Some(slice) = bytes.get(i..cursor) {
                    out.extend_from_slice(slice);
                }
                i = cursor;
                continue;
            }
        }
        if let Some(&byte) = bytes.get(i) {
            out.push(byte);
        }
        i = i.saturating_add(1);
    }

    String::from_utf8_lossy(&out).into_owned()
}

/// 生成白名单（维护者显式调用）。
#[expect(clippy::print_stdout, reason = "CLI 正常输出")]
fn write_whitelist(repo: &Repo) -> Result<i32> {
    let hits = scan_hits(repo);
    let mut text = String::new();
    text.push_str(WHITELIST_HEADER);
    for hit in &hits {
        text.push_str(hit);
        text.push('\n');
    }
    let path = repo.join(WHITELIST_PATH);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("无法创建 {}", parent.display()))?;
    }
    fs::write(&path, text.as_bytes()).with_context(|| format!("无法写入 {}", path.display()))?;
    println!("wrote {WHITELIST_PATH} ({} 条)", hits.len());
    Ok(0)
}

/// 白名单文件头。注意别在这里出现会被 [`RUNTIME_WORDS`] 命中的字面词，
/// 否则文件会自己进白名单（虽然扫描时已把它排除，但保持干净更省心）。
const WHITELIST_HEADER: &str = "\
# 允许出现脚本运行时依赖字样的文件清单（逐行精确匹配，排序后比较）。
#
# 规则：**只减不增**。这个列表是 S5“彻底去除脚本运行时依赖”的进度条——
# 删掉一个运行时依赖时，必须同时删掉这里的对应行，门禁才算真的往前走。
# 任何新增条目都需要维护者显式执行 `cargo xtask guard --write-whitelist` 并
# review diff，因此普通提交无法悄悄把运行时依赖加回来。
#
# 精确命中的词：bun / node / npm / npx / python / python3 / pip / fonttools /
# playwright（大小写不敏感、按词边界匹配；二进制文件与 >4 MiB 的文件不参与扫描）。
#
# 豁免：
#   * static/js/  主题运行时资源（MathJax 等第三方 bundle），不参与词扫描；
#   * 本文件自身不参与扫描（否则它列出的路径会把自己也带进来）。
#
# 由 `cargo xtask guard --write-whitelist` 生成；手改会被 --check 判为漂移。
";

/// 扫描仓库，返回命中运行时词的文件（相对路径，`/` 分隔，已排序）。
pub(crate) fn scan_hits(repo: &Repo) -> BTreeSet<String> {
    let mut hits = BTreeSet::new();
    for relative in repo_files(repo) {
        if SCAN_SKIP_FILES.contains(&relative.as_str())
            || relative.starts_with(RUNTIME_ASSET_PREFIX)
        {
            continue;
        }
        let Ok(bytes) = fs::read(repo.join(&relative)) else {
            continue;
        };
        // 二进制（woff2/图片）里偶然出现 `pip`/`node` 字节序列不算命中。
        if bytes.contains(&0) || bytes.len() > 4 * 1024 * 1024 {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        // `.rs` 只看代码：注释/文档注释里的 "npm tarball" 之类不该把文件拉进白名单。
        let haystack = if has_extension(&relative, "rs") {
            strip_rust_comments(&text)
        } else {
            text
        };
        if RUNTIME_WORDS.is_match(&haystack) {
            hits.insert(relative);
        }
    }
    hits
}

/// 遍历仓库，返回所有普通文件的相对路径（`/` 分隔，已排序）。
pub(crate) fn repo_files(repo: &Repo) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![repo.root().to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                stack.push(entry.path());
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let relative = repo.relative(&entry.path());
            if SKIP_DIRS
                .iter()
                .any(|skip| relative.starts_with(&format!("{skip}/")))
            {
                continue;
            }
            out.push(relative);
        }
    }
    out.sort();
    out
}

fn parse_whitelist(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.replace('\\', "/"))
        .collect()
}

/// 解析 `sha256sum` 格式：`<hash>  <path>`（路径可带 `*` 前缀）。
fn parse_frozen(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else { continue };
        let Some(path) = parts.next() else { continue };
        let path = path.trim().trim_start_matches('*').replace('\\', "/");
        if hash.len() == 64 && !path.is_empty() {
            out.push((path, hash.to_ascii_lowercase()));
        }
    }
    out
}

fn short(hash: &str) -> String {
    hash.chars().take(12).collect()
}

/// 取 `start` 与 `end` 之间的文本。
fn extract<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, after_start) = text.split_once(start)?;
    let (body, _) = after_start.split_once(end)?;
    Some(body)
}

/// 抽取 shell 脚本里"行首可执行命令"的词。
///
/// 只取每行第一个词，跳过注释、shebang、变量展开与 shell 关键字——生成脚本里
/// 每条命令都独占一行，按行取词已经足够；**不按 `;` 切分**，否则
/// `echo "…; the standard pagefind…"` 这种引号内的分号会被误当成新命令。
/// 链式写法（`a && b`）由 [`BUILD_BANNED`] 的关键词兜底。
fn shell_commands(script: &str) -> Vec<String> {
    const SHELL_KEYWORDS: [&str; 27] = [
        "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "case", "esac", "in",
        "set", "cd", "echo", "exit", "cp", "mv", "rm", "command", "shift", "find", "grep", "head",
        "return", "break", "continue",
    ];
    let mut commands = Vec::new();
    for line in script.lines() {
        let line = line.trim_start();
        // `#!/bin/sh` 是 shebang，注释不产生命令。
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let Some(word) = line.split_whitespace().next() else {
            continue;
        };
        if word.contains('/') || word.contains('$') || word.contains('(') {
            continue;
        }
        if SHELL_KEYWORDS.contains(&word) {
            continue;
        }
        // 变量赋值（`x=y`）含 `=`，会被这条过滤掉。
        let looks_like_command = word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            && word.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        if looks_like_command {
            commands.push(word.to_string());
        }
    }
    commands
}

/// 自测：六条篡改负例（覆盖全部六项检查），每条都必须让对应检查项的失败条数
/// **严格增加**，且结束后逐字节复原。
///
/// 用"失败条数增加"而不是"--check 变红"来判定：仓库本身此刻就可能带着待办的红项
/// （例如 S5 之前的 `工作流禁令`），那样"--check 变红"会被已经红着的项蒙混过关。
#[expect(
    clippy::too_many_lines,
    reason = "自测用例表与篡改/复原断言写在同一函数，便于逐条对照六项检查"
)]
#[expect(clippy::print_stderr, clippy::print_stdout, reason = "CLI 正常输出")]
fn self_test(repo: &Repo) -> Result<i32> {
    let cases: [Tamper; 6] = [
        Tamper {
            label: "白名单外命中（sass/_custom.scss 追加一行 bun run test）",
            path: "sass/_custom.scss",
            create: false,
            append: "\n/* bun run test */\n",
            expect: "白名单",
        },
        Tamper {
            // The JavaScript dependency files are gone, so the gate now has to
            // catch their *reintroduction*: a new `package.json` without a
            // frozen hash is exactly the drift the rule is there for.
            label: "重新引入 package.json（冻结门必须拦住）",
            path: "package.json",
            create: true,
            append: "{}\n",
            expect: "冻结哈希",
        },
        Tamper {
            label: "工作流禁令（.github/workflows/ci.yml 插入一行 bun install）",
            path: ".github/workflows/ci.yml",
            create: false,
            append: "\n# tamper: run: bun install\n",
            expect: "工作流禁令",
        },
        Tamper {
            label: "生成站点纯净（scripts/build-site.sh 追加一行 node build.js）",
            path: "scripts/build-site.sh",
            create: false,
            append: "\nnode build.js\n",
            expect: "生成站点纯净",
        },
        Tamper {
            // A stray script that is not listed in the whitelist must trip the
            // inventory check; the file is created and removed again.
            label: "脚本清单（新增未登记的 tools/tamper-probe.ts）",
            path: "tools/tamper-probe.ts",
            create: true,
            append: "// tamper\n",
            expect: "脚本清单",
        },
        Tamper {
            label: "运行时调用（xtask/src/lib.rs 追加 Command::new(\"npm\")）",
            path: "tools/crates/xtask/src/lib.rs",
            create: false,
            append: "\nfn __tamper() { let _ = std::process::Command::new(\"npm\"); }\n",
            expect: "运行时调用（硬规则）",
        },
    ];

    let before = failure_counts(repo)?;
    let mut failed = 0usize;

    for case in cases {
        let path = repo.join(case.path);
        let guard = if case.create {
            FileGuard::new_creating(&path)
        } else {
            FileGuard::new(&path)?
        };
        let original = guard.original.clone();
        guard.append(case.append)?;

        let during = failure_counts(repo)?;
        drop(guard); // 复原

        let restored = fs::read(&path).ok();
        if !case.create && restored.as_deref() != Some(original.as_slice()) {
            eprintln!(
                "FAIL 自测 {}：复原失败（{} 内容与进入时不一致）",
                case.label, case.path
            );
            failed = failed.saturating_add(1);
            continue;
        }

        let was = before.get(case.expect).copied().unwrap_or(0);
        let now = during.get(case.expect).copied().unwrap_or(0);
        if now <= was {
            eprintln!(
                "FAIL 自测 {}：篡改后“{}”的失败条数没有增加（{} → {}）",
                case.label, case.expect, was, now
            );
            failed = failed.saturating_add(1);
            continue;
        }
        println!(
            "ok   {} → “{}”失败条数 {was} → {now}（已复原，逐字节一致）",
            case.label, case.expect
        );
    }

    // 复原后再比一次：失败集合必须**逐项等于**进入自测前的状态。
    let after = failure_counts(repo)?;
    if after == before {
        println!(
            "ok   复原后与自测前逐项一致（当前失败项：{}）",
            if before.is_empty() {
                "无".to_string()
            } else {
                before.keys().cloned().collect::<Vec<_>>().join("、")
            }
        );
    } else {
        eprintln!("FAIL 复原后状态与自测前不同：{before:?} → {after:?}");
        failed = failed.saturating_add(1);
    }

    if failed == 0 {
        println!("guard --self-test: 6 条负例全部被拦住，工作区无残留");
        Ok(0)
    } else {
        eprintln!("guard --self-test: {failed} 条不符合预期");
        Ok(1)
    }
}

/// 每个检查项的失败条数（只保留失败项）。
fn failure_counts(repo: &Repo) -> Result<BTreeMap<String, usize>> {
    let mut counts = BTreeMap::new();
    for item in check_all(repo)? {
        if !item.is_ok() {
            counts.insert(item.name.to_string(), item.failures.len());
        }
    }
    Ok(counts)
}

/// 一次篡改的配方。
struct Tamper {
    label: &'static str,
    path: &'static str,
    /// 目标文件本来不存在：篡改时创建，复原时删除。
    create: bool,
    append: &'static str,
    /// 应该因此变红的检查项。
    expect: &'static str,
}

/// RAII 守卫：进入时记下原始字节，`Drop` 时写回。
///
/// 用内存快照而不是 `git checkout --`：被测文件可能带未提交改动，`git checkout`
/// 会连带丢掉它们。`Drop` 在 panic 展开时同样会执行，因此中途断言失败也不会
/// 留下被篡改的文件。
struct FileGuard {
    path: PathBuf,
    original: Vec<u8>,
    /// The file did not exist before the tamper; the guard removes it again.
    created: bool,
}

impl FileGuard {
    fn new(path: &Path) -> Result<Self> {
        let original =
            fs::read(path).with_context(|| format!("自测目标不存在：{}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            original,
            created: false,
        })
    }

    /// Guard for a file that must not exist: the tamper creates it and the
    /// guard deletes it again.
    fn new_creating(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            original: Vec::new(),
            created: true,
        }
    }

    fn append(&self, suffix: &str) -> Result<()> {
        let mut bytes = self.original.clone();
        bytes.extend_from_slice(suffix.as_bytes());
        fs::write(&self.path, &bytes)
            .with_context(|| format!("无法篡改 {}", self.path.display()))?;
        Ok(())
    }
}

impl Drop for FileGuard {
    fn drop(&mut self) {
        // 复原失败也不会 panic：panic 里再 panic 会 abort 整个进程。
        if self.created {
            let _ = fs::remove_file(&self.path);
        } else {
            let _ = fs::write(&self.path, &self.original);
        }
    }
}

#[cfg(test)]
mod frozen_gate_tests {
    use super::*;
    use std::fs;

    /// 仓库里没有 package.json / bun.lock 时，冻结哈希文件缺失不算漂移。
    #[test]
    fn missing_frozen_file_passes_without_runtime_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = Repo::at(dir.path());
        let item = check_frozen_hashes(&repo);
        assert!(item.failures.is_empty(), "{:?}", item.failures);
    }

    /// 重新引入 package.json 而没有冻结哈希行 → 必须红。
    #[test]
    fn reintroduced_package_json_without_hash_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("package.json"), "{}\n").expect("write");
        let repo = Repo::at(dir.path());
        let item = check_frozen_hashes(&repo);
        assert!(
            item.failures.iter().any(|f| f.contains("package.json")),
            "{:?}",
            item.failures
        );
    }

    /// 文件在而冻结行不在 → 等于把门关掉，必须红。
    #[test]
    fn present_file_without_hash_line_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join(".ci")).expect("mkdir .ci");
        fs::write(dir.path().join("package.json"), "{}\n").expect("write");
        fs::write(
            dir.path().join(".ci/no-node-frozen.sha256"),
            "deadbeef  package.json\n",
        )
        .expect("write");
        let repo = Repo::at(dir.path());
        let item = check_frozen_hashes(&repo);
        assert!(!item.failures.is_empty(), "{:?}", item.failures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_words_match_tool_names_only() {
        assert!(RUNTIME_WORDS.is_match("run bun install"));
        assert!(RUNTIME_WORDS.is_match("Node.js 18"));
        assert!(RUNTIME_WORDS.is_match("npm ci"));
        assert!(RUNTIME_WORDS.is_match("python3 -m pip"));
        assert!(RUNTIME_WORDS.is_match("fonttools"));
        assert!(RUNTIME_WORDS.is_match("playwright-core"));
        // 不该误伤常见词。
        assert!(!RUNTIME_WORDS.is_match("pipe"));
        assert!(!RUNTIME_WORDS.is_match("denominator"));
        assert!(!RUNTIME_WORDS.is_match("nodes_count"));
    }

    #[test]
    fn workflow_banned_covers_the_ci_phrases() {
        assert!(WORKFLOW_BANNED.is_match("uses: actions/setup-node@v4"));
        assert!(WORKFLOW_BANNED.is_match("run: bun install"));
        assert!(WORKFLOW_BANNED.is_match("run: npm test"));
        assert!(WORKFLOW_BANNED.is_match("run: npx something"));
        assert!(!WORKFLOW_BANNED.is_match("run: cargo test"));
        assert!(!WORKFLOW_BANNED.is_match("run: cargo test --release"));
    }

    #[test]
    fn pages_banned_only_matches_pip_installs() {
        assert!(PAGES_BANNED.is_match("run: python3 -m pip install --user fonttools"));
        assert!(PAGES_BANNED.is_match("run: python -m pip install x"));
        assert!(!PAGES_BANNED.is_match("run: cargo install cargo-deny"));
    }

    #[test]
    fn build_banned_flags_runtime_commands() {
        assert!(BUILD_BANNED.is_match("bun run build.ts"));
        assert!(BUILD_BANNED.is_match("./node_modules/.bin/pagefind"));
        assert!(BUILD_BANNED.is_match("npm ci"));
        // 纯 shell 的构建脚本不该命中。
        assert!(!BUILD_BANNED.is_match("zola build"));
        assert!(!BUILD_BANNED.is_match("  pagefind_extended --site public"));
        assert!(!BUILD_BANNED.is_match("cp public/feed.xml public/feed.rss"));
    }

    #[test]
    fn shell_commands_extracts_only_real_invocations() {
        let script = "#!/bin/sh\nset -eu\ncd \"$(dirname \"$0\")\"\nzola build\nif [ -f x ]; then\n  pagefind --site public\nfi\n";
        let commands = shell_commands(script);
        assert!(commands.contains(&"zola".to_string()));
        assert!(commands.contains(&"pagefind".to_string()));
        // shebang / set / cd / if / fi 都不算。
        assert!(!commands.iter().any(|c| c == "bin/sh"));
        assert!(
            !commands
                .iter()
                .any(|c| c == "set" || c == "if" || c == "fi")
        );
    }

    #[test]
    fn extract_pulls_the_template_body() {
        let text = "before GENERATED_BUILD_SH = `hello\nworld`;\nafter";
        assert_eq!(
            extract(text, "GENERATED_BUILD_SH = `", "`;\n"),
            Some("hello\nworld")
        );
        assert!(extract(text, "nope", "x").is_none());
    }

    #[test]
    fn frozen_parser_accepts_sha256sum_format() {
        let text = "# comment\nabc123  package.json\n";
        // 长度不是 64 的行会被忽略。
        assert_eq!(parse_frozen(text), Vec::new());
        let hash = "a".repeat(64);
        let parsed = parse_frozen(&format!("{hash}  package.json\n{hash} *bun.lock\n"));
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed.first().expect("第一条"),
            &("package.json".to_string(), hash.clone())
        );
        assert_eq!(parsed.get(1).expect("第二条").0, "bun.lock");
    }

    #[test]
    fn parse_whitelist_skips_comments_and_normalises_separators() {
        let text = "# header\n\na/b.ts\nc\\d.mjs\n";
        let set = parse_whitelist(text);
        assert_eq!(set.len(), 2);
        assert!(set.contains("a/b.ts"));
        assert!(set.contains("c/d.mjs"));
    }

    #[test]
    fn script_inventory_uses_the_documented_extensions() {
        assert!(SCRIPT_EXTS.iter().any(|ext| "bin/x.ts".ends_with(ext)));
        assert!(SCRIPT_EXTS.iter().any(|ext| "bin/x.mjs".ends_with(ext)));
        assert!(SCRIPT_EXTS.iter().any(|ext| "bin/x.py".ends_with(ext)));
        assert!(!SCRIPT_EXTS.iter().any(|ext| "bin/x.js".ends_with(ext)));
    }

    #[test]
    fn strip_rust_comments_removes_every_comment_form() {
        let text = concat!(
            "//! 文档注释 npm\n",
            "fn main() {\n",
            "    // 行注释 bun\n",
            "    let a = 1; /* 块注释 node */\n",
            "    /* 嵌套 /* 内层 pip */ 外层 */ let b = 2;\n",
            "    let c = \"字符串里的 // 不是注释 npm\";\n",
            "}\n"
        );
        let code = strip_rust_comments(text);
        assert!(!code.contains("文档注释"), "{code}");
        assert!(!code.contains("行注释"), "{code}");
        assert!(!code.contains("块注释"), "{code}");
        assert!(!code.contains("内层"), "{code}");
        // 字符串原样保留：真调用不能被抹掉。
        assert!(code.contains("\"字符串里的 // 不是注释 npm\""), "{code}");
        // 代码本身保留。
        assert!(code.contains("let a = 1;"), "{code}");
        assert!(code.contains("let b = 2;"), "{code}");
    }

    #[test]
    fn strip_rust_comments_handles_raw_strings_and_char_literals() {
        let text = concat!(
            "let re = r\"a//b\";\n",
            "let raw = r#\"含 \" 与 // 的原文\"#;\n",
            "let ch = '/'; let life = 'a;\n",
            "// 真注释\n"
        );
        let code = strip_rust_comments(text);
        assert!(code.contains("r\"a//b\""), "{code}");
        assert!(code.contains("r#\"含 \" 与 // 的原文\"#"), "{code}");
        assert!(code.contains("let ch = '/';"), "{code}");
        assert!(!code.contains("真注释"), "{code}");
    }

    #[test]
    fn strip_rust_comments_keeps_multibyte_text_intact() {
        // 注释区间是 ASCII 分隔，删注释不能切断多字节字符。
        let code = strip_rust_comments("// 中文注释\nlet s = \"霞鹜文楷\";\n");
        assert!(code.contains("\"霞鹜文楷\""), "{code}");
    }

    #[test]
    fn command_targets_finds_runtime_spawns() {
        assert_eq!(
            command_targets("let out = Command::new(\"node\").arg(\"--version\");"),
            vec!["node".to_string()]
        );
        // 绝对路径按 basename 判定：`/usr/bin/python3` 一样会被拦。
        assert_eq!(
            command_targets(r#"Command::new("/usr/bin/python3")"#),
            vec!["python3".to_string()]
        );
        assert_eq!(
            command_targets("Command::new(\"/usr/local/bin/npm\").arg(\"ci\");"),
            vec!["npm".to_string()]
        );
        assert_eq!(
            command_targets("Command::new(\"cmd.exe\").arg(\"bun\")"),
            vec!["bun".to_string()]
        );
        // Shell 包装串与版本化解释器同样要拦住。
        assert_eq!(
            command_targets("Command::new(\"sh\").arg(\"-c\").arg(\"npm ci\")"),
            vec!["npm".to_string()]
        );
        assert_eq!(
            command_targets("Command::new(\"python3.12\").arg(\"-m\")"),
            vec!["python3".to_string()]
        );
        // 变量参数抓不到（已知边界，由白名单兜底）。
        assert_eq!(
            command_targets("Command::new(program)"),
            Vec::<String>::new()
        );
        // 正常命令不误报。
        assert_eq!(
            command_targets("Command::new(\"zola\").arg(\"build\")"),
            Vec::<String>::new()
        );
        assert_eq!(
            command_targets("Command::new(\"git\").arg(\"status\")"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn file_guard_restores_bytes_even_when_dropped_after_tampering() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("victim.txt");
        fs::write(&path, b"original\n").expect("write");
        {
            let guard = FileGuard::new(&path).expect("open");
            guard.append("tampered").expect("append");
            assert!(
                fs::read_to_string(&path)
                    .expect("read")
                    .contains("tampered")
            );
        }
        assert_eq!(fs::read(&path).expect("read"), b"original\n");
    }
}
