//! 性能采样与火焰图：与验收门共用同一个无头 Chrome 与 CDP 客户端。
//!
//! 两种模式：
//!
//! * `--profile-dir DIR`：对 `--url`（线上）或 `--site`（本地构建，配合
//!   `--port`）的页面做冷加载 CPU 采样，采集 Web 指标与资源体积，写出
//!   `<label>-<mode>.cpuprofile`、`<label>-<mode>.json` 与同名 `.svg` 火焰图。
//!   采样模式由 `--profile-mode` 选择：`load`、`search`、`scroll` 或 `all`。
//! * `--flamegraph FILE --flamegraph-out SVG`：把已有的 V8 `.cpuprofile`
//!   转成可离线打开的交互式 SVG 火焰图。
//!
//! 火焰图不依赖第三方包：按 V8 CPU profile 的 `nodes`/`samples`/`timeDeltas`
//! 计算每个节点的自身时间与总时间，自底向上按调用栈排布，帧的宽度与总时间
//! 成正比；每个 `<rect>` 内嵌 `<title>`，悬停即可看到自身时间、总时间与源码
//! 位置。

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{json, Value};

use super::{Args, Cdp, Chrome};

/// 在文档开始解析前安装指标收集器：LCP、CLS、长任务、绘制与资源计时。
const METRICS_SCRIPT: &str = r#"
(() => {
  const data = { lcp: 0, cls: 0, longTasks: [] };
  try {
    new PerformanceObserver(list => {
      for (const e of list.getEntries()) data.lcp = e.startTime;
    }).observe({ type: 'largest-contentful-paint', buffered: true });
  } catch (e) {}
  try {
    new PerformanceObserver(list => {
      for (const e of list.getEntries()) if (!e.hadRecentInput) data.cls += e.value;
    }).observe({ type: 'layout-shift', buffered: true });
  } catch (e) {}
  try {
    new PerformanceObserver(list => {
      for (const e of list.getEntries()) data.longTasks.push({ start: e.startTime, duration: e.duration });
    }).observe({ type: 'longtask', buffered: true });
  } catch (e) {}
  window.__zvtMetrics = () => {
    const nav = performance.getEntriesByType('navigation')[0];
    const paints = {};
    for (const p of performance.getEntriesByType('paint')) paints[p.name] = p.startTime;
    const resources = performance.getEntriesByType('resource').map(r => ({
      name: r.name,
      initiatorType: r.initiatorType,
      transferSize: r.transferSize,
      encodedBodySize: r.encodedBodySize,
      decodedBodySize: r.decodedBodySize,
      duration: r.duration
    }));
    const heap = performance.memory ? performance.memory.usedJSHeapSize : null;
    return {
      lcp: data.lcp,
      cls: data.cls,
      longTasks: data.longTasks,
      paints,
      nav: nav ? {
        ttfb: nav.responseStart,
        domContentLoaded: nav.domContentLoadedEventEnd,
        load: nav.loadEventEnd,
        transferSize: nav.transferSize,
        encodedBodySize: nav.encodedBodySize,
        decodedBodySize: nav.decodedBodySize
      } : null,
      resources,
      heap
    };
  };
})();
"#;

/// 性能采样入口：由 `main` 在 `--profile-dir` / `--flamegraph` 给出时调用。
pub fn run(args: &Args) -> Result<i32> {
    if let Some(input) = &args.flamegraph {
        let out = args
            .flamegraph_out
            .as_deref()
            .context("--flamegraph 需要同时给出 --flamegraph-out")?;
        let profile: Value = serde_json::from_str(
            &fs::read_to_string(input).with_context(|| format!("读取 {}", input.display()))?,
        )
        .with_context(|| format!("解析 {}", input.display()))?;
        let svg = flamegraph_svg(&profile, &args.flamegraph_title)?;
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(out, svg).with_context(|| format!("写入 {}", out.display()))?;
        println!("flamegraph: {}", out.display());
        return Ok(0);
    }

    let dir = args
        .profile_dir
        .as_deref()
        .context("需要 --profile-dir 或 --flamegraph")?;
    fs::create_dir_all(dir)?;

    let (target, default_label) = match (&args.site, args.url.as_deref()) {
        (Some(_), Some(_)) => anyhow::bail!("--site 与 --url 只能给一个"),
        (None, None) => anyhow::bail!("需要 --site 或 --url"),
        (Some(site), None) => {
            let site = site
                .canonicalize()
                .map_err(|e| anyhow::anyhow!("站点目录 {} 不存在: {e}", site.display()))?;
            let server = super::Server::start(&site, args.port)?;
            (server.url(&args.profile_path), "local")
        }
        (None, Some(origin)) => {
            let origin = origin.trim_end_matches('/');
            (format!("{origin}{}", args.profile_path), "deploy")
        }
    };
    let label = if args.profile_label.is_empty() {
        default_label.to_string()
    } else {
        args.profile_label.clone()
    };

    let mut modes: Vec<String> = Vec::new();
    for mode in &args.profile_modes {
        for part in mode.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if part == "all" {
                for m in ["load", "search", "scroll"] {
                    if !modes.iter().any(|x| x == m) {
                        modes.push(m.to_string());
                    }
                }
            } else if ["load", "search", "scroll"].contains(&part) {
                if !modes.iter().any(|x| x == part) {
                    modes.push(part.to_string());
                }
            } else {
                anyhow::bail!("未知采样模式: {part}（可选 load、search、scroll、all）");
            }
        }
    }
    if modes.is_empty() {
        modes.push("load".to_string());
    }

    let chrome = Chrome::launch(
        args.chrome.as_deref(),
        args.user_agent.as_deref(),
        args.headed,
    )?;
    let mut cdp = Cdp::connect(&chrome.ws_url())?;

    for mode in &modes {
        let mut attempts = 0u32;
        let outcome = loop {
            match profile_once(&mut cdp, &target, mode, args) {
                Ok(outcome) => break outcome,
                Err(error) if attempts < 2 && error.to_string().contains("挑战页") => {
                    attempts += 1;
                    println!("profile {mode}: {error}，2 秒后重试（{attempts}/2）");
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(error) => return Err(error),
            }
        };
        let stem = format!("{label}-{mode}");
        let profile_path = dir.join(format!("{stem}.cpuprofile"));
        let metrics_path = dir.join(format!("{stem}.json"));
        let svg_path = dir.join(format!("{stem}.svg"));
        fs::write(&profile_path, serde_json::to_vec(&outcome.profile)?)?;
        fs::write(&metrics_path, serde_json::to_vec_pretty(&outcome.metrics)?)?;
        let title = format!("{label} · {mode}");
        let svg = flamegraph_svg(&outcome.profile, &title)?;
        fs::write(&svg_path, svg)?;

        let total_ms = outcome.total_us / 1000.0;
        let top = top_self_frames(&outcome.profile, 5);
        println!(
            "profile {stem}: 主线程采样 {:.0} ms，{} 个帧；产物 {}/{}/{}",
            total_ms,
            outcome.frame_count,
            profile_path.display(),
            metrics_path.display(),
            svg_path.display()
        );
        for (name, self_ms) in top {
            println!("    {self_ms:7.1} ms  {name}");
        }
    }
    Ok(0)
}

struct Outcome {
    profile: Value,
    metrics: Value,
    total_us: f64,
    frame_count: usize,
}

fn call(cdp: &Cdp, session: &str, method: &str, params: Value, deadline: Instant) -> Result<Value> {
    let id = cdp.send(Some(session), method, params)?;
    cdp.wait_for(id, deadline)
}

fn eval(cdp: &Cdp, session: &str, expression: &str, deadline: Instant) -> Result<Value> {
    let response = call(
        cdp,
        session,
        "Runtime.evaluate",
        json!({
            "expression": expression,
            "returnByValue": true,
            "awaitPromise": true,
        }),
        deadline,
    )?;
    if let Some(exception) = response.pointer("/exceptionDetails") {
        anyhow::bail!("页面脚本异常: {exception}");
    }
    Ok(response
        .pointer("/result/value")
        .cloned()
        .unwrap_or(Value::Null))
}

fn profile_once(cdp: &mut Cdp, url: &str, mode: &str, args: &Args) -> Result<Outcome> {
    let deadline = Instant::now() + Duration::from_millis(args.timeout_ms);
    // Target.createTarget 是浏览器级命令，不带 session。
    let target = {
        let id = cdp.send(None, "Target.createTarget", json!({ "url": "about:blank" }))?;
        cdp.wait_for(id, deadline)?
    };
    let target_id = target
        .get("targetId")
        .and_then(Value::as_str)
        .context("createTarget 未返回 targetId")?
        .to_string();
    let attached = {
        let id = cdp.send(
            None,
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
        )?;
        cdp.wait_for(id, deadline)?
    };
    let session = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .context("attachToTarget 未返回 sessionId")?
        .to_string();

    for method in [
        "Page.enable",
        "Runtime.enable",
        "Log.enable",
        "Network.enable",
        "Audits.enable",
    ] {
        call(cdp, &session, method, json!({}), deadline)?;
    }
    if let Some(ua) = args.user_agent.as_deref() {
        super::apply_user_agent(cdp, &session, ua, deadline)?;
    }
    call(
        cdp,
        &session,
        "Network.setCacheDisabled",
        json!({ "cacheDisabled": true }),
        deadline,
    )?;
    call(
        cdp,
        &session,
        "Emulation.setDeviceMetricsOverride",
        json!({
            "width": 1440,
            "height": 900,
            "deviceScaleFactor": 1,
            "mobile": false,
        }),
        deadline,
    )?;
    call(
        cdp,
        &session,
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": METRICS_SCRIPT }),
        deadline,
    )?;

    call(cdp, &session, "Profiler.enable", json!({}), deadline)?;
    call(
        cdp,
        &session,
        "Profiler.setSamplingInterval",
        json!({ "interval": 250 }),
        deadline,
    )?;
    cdp.drain();
    call(cdp, &session, "Profiler.start", json!({}), deadline)?;

    let id = cdp.send(Some(&session), "Page.navigate", json!({ "url": url }))?;
    cdp.wait_for(id, deadline)?;
    wait_ready(cdp, &session, url, deadline)?;
    wait_quiet(cdp, Duration::from_millis(args.settle_ms), deadline)?;

    if super::is_challenge_page(cdp, &session, deadline) {
        // Wait for a managed challenge to clear and reload the target page.
        let clear_by = Instant::now() + Duration::from_secs(20);
        while super::is_challenge_page(cdp, &session, deadline) && Instant::now() < clear_by {
            std::thread::sleep(Duration::from_millis(500));
        }
        if !super::is_challenge_page(cdp, &session, deadline) {
            wait_quiet(cdp, Duration::from_millis(args.settle_ms), deadline)?;
        } else {
            let close = cdp.send(None, "Target.closeTarget", json!({ "targetId": target_id }))?;
            let _ = cdp.wait_for(close, deadline);
            anyhow::bail!("代理返回了挑战页而不是目标页面：{url}");
        }
    }

    match mode {
        "load" => {}
        "search" => {
            eval(
                cdp,
                &session,
                "document.querySelector('[data-search-open]').click()",
                deadline,
            )?;
            wait_quiet(cdp, Duration::from_millis(400), deadline)?;
            eval(
                cdp,
                &session,
                "document.querySelector('#VPSearchInput').focus()",
                deadline,
            )?;
            call(
                cdp,
                &session,
                "Input.insertText",
                json!({ "text": "部署" }),
                deadline,
            )?;
            // 等待 Pagefind 加载并渲染出结果（最多 15 秒）。
            let wait_until = Instant::now() + Duration::from_secs(15);
            loop {
                let count = eval(
                    cdp,
                    &session,
                    "document.querySelectorAll('[command-item]').length",
                    deadline,
                )?;
                if count.as_u64().unwrap_or(0) > 0 || Instant::now() >= wait_until {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            wait_quiet(cdp, Duration::from_millis(800), deadline)?;
        }
        "scroll" => {
            eval(
                cdp,
                &session,
                "(async () => { for (let i = 0; i < 80; i++) { window.scrollBy(0, 300); await new Promise(r => requestAnimationFrame(() => r())); } })()",
                deadline,
            )?;
            wait_quiet(cdp, Duration::from_millis(400), deadline)?;
        }
        other => anyhow::bail!("未知采样模式: {other}"),
    }

    let stopped = call(cdp, &session, "Profiler.stop", json!({}), deadline)?;
    let profile = stopped
        .get("profile")
        .cloned()
        .context("Profiler.stop 未返回 profile")?;
    let metrics_raw = eval(
        cdp,
        &session,
        "JSON.stringify(window.__zvtMetrics())",
        deadline,
    )?;
    let metrics_text = metrics_raw.as_str().unwrap_or("{}");
    let metrics: Value = serde_json::from_str(metrics_text).unwrap_or_else(|_| json!({}));

    let close = cdp.send(None, "Target.closeTarget", json!({ "targetId": target_id }))?;
    let _ = cdp.wait_for(close, deadline);

    let (total_us, frame_count) = profile_stats(&profile);
    let top = top_self_frames(&profile, 20);
    Ok(Outcome {
        profile,
        metrics: json!({
            "url": url,
            "mode": mode,
            "viewport": { "width": 1440, "height": 900 },
            "totalCpuMs": total_us / 1000.0,
            "frameCount": frame_count,
            "page": metrics,
            "topSelfFrames": top,
        }),
        total_us,
        frame_count,
    })
}

fn wait_ready(cdp: &Cdp, session: &str, url: &str, deadline: Instant) -> Result<()> {
    let mut loaded = false;
    let mut probe_at = Instant::now();
    while !loaded {
        anyhow::ensure!(Instant::now() < deadline, "页面加载超时: {url}");
        if probe_at.elapsed() >= Duration::from_millis(500) {
            probe_at = Instant::now();
            let id = cdp.send(
                Some(session),
                "Runtime.evaluate",
                json!({ "expression": "document.readyState", "returnByValue": true }),
            )?;
            let state = cdp.wait_for(id, deadline)?;
            if state.pointer("/result/value") == Some(&json!("complete")) {
                break;
            }
        }
        if let Some((method, _)) = cdp.recv_timeout(Duration::from_millis(150)) {
            if method == "Page.loadEventFired" {
                loaded = true;
            }
        }
    }
    Ok(())
}

fn wait_quiet(cdp: &Cdp, settle: Duration, deadline: Instant) -> Result<()> {
    let mut quiet = Instant::now();
    while quiet.elapsed() < settle {
        anyhow::ensure!(Instant::now() < deadline, "静默期超时");
        if let Some((method, _)) = cdp.recv_timeout(Duration::from_millis(100)) {
            if method.starts_with("Network.") {
                quiet = Instant::now();
            }
        }
    }
    Ok(())
}

/// 解析 V8 CPU profile 的帧树：返回（总时长微秒，帧数）。
fn profile_stats(profile: &Value) -> (f64, usize) {
    let nodes = profile
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let samples = profile
        .get("samples")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let deltas = profile
        .get("timeDeltas")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut self_us: HashMap<u64, f64> = HashMap::new();
    for (sample, delta) in samples.iter().zip(deltas.iter()) {
        if let Some(id) = sample.as_u64() {
            let us = delta.as_f64().unwrap_or(0.0).max(0.0);
            *self_us.entry(id).or_insert(0.0) += us;
        }
    }
    let total: f64 = self_us.values().sum();
    (total, nodes.len())
}

/// 自身时间最高的若干帧（函数名, 毫秒），按降序。
fn top_self_frames(profile: &Value, limit: usize) -> Vec<(String, f64)> {
    let nodes = profile
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let samples = profile
        .get("samples")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let deltas = profile
        .get("timeDeltas")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut self_us: HashMap<u64, f64> = HashMap::new();
    for (sample, delta) in samples.iter().zip(deltas.iter()) {
        if let Some(id) = sample.as_u64() {
            *self_us.entry(id).or_insert(0.0) += delta.as_f64().unwrap_or(0.0).max(0.0);
        }
    }
    let mut names: HashMap<u64, String> = HashMap::new();
    for entry in &nodes {
        let id = entry.get("id").and_then(Value::as_u64).unwrap_or(0);
        names.insert(id, frame_name(entry));
    }
    let mut rows: Vec<(String, f64)> = self_us
        .iter()
        .map(|(id, us)| {
            (
                names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| "(unknown)".to_string()),
                *us / 1000.0,
            )
        })
        .collect();
    rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    rows.truncate(limit);
    rows
}

fn frame_name(entry: &Value) -> String {
    let name = entry
        .pointer("/callFrame/functionName")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !name.is_empty() {
        return name.to_string();
    }
    let url = entry
        .pointer("/callFrame/url")
        .and_then(Value::as_str)
        .unwrap_or("");
    if url.is_empty() {
        "(anonymous)".to_string()
    } else {
        format!("(anonymous @ {})", short_url(url))
    }
}

fn short_url(url: &str) -> String {
    let trimmed = url
        .split('?')
        .next()
        .unwrap_or(url)
        .split('#')
        .next()
        .unwrap_or(url);
    trimmed
        .rsplit('/')
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("/")
}

/// 从 CPU profile 生成可离线打开的 SVG 火焰图。
pub fn flamegraph_svg(profile: &Value, title: &str) -> Result<String> {
    let nodes = profile
        .get("nodes")
        .and_then(Value::as_array)
        .context("cpuprofile 缺少 nodes")?;
    let samples = profile
        .get("samples")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let deltas = profile
        .get("timeDeltas")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut self_us: HashMap<u64, f64> = HashMap::new();
    for (sample, delta) in samples.iter().zip(deltas.iter()) {
        if let Some(id) = sample.as_u64() {
            *self_us.entry(id).or_insert(0.0) += delta.as_f64().unwrap_or(0.0).max(0.0);
        }
    }
    if self_us.is_empty() {
        anyhow::bail!("cpuprofile 没有任何采样（samples 为空）");
    }

    struct Frame {
        name: String,
        location: String,
        self_us: f64,
        total_us: f64,
        children: Vec<usize>,
        depth: usize,
    }
    let mut index_by_id: HashMap<u64, usize> = HashMap::new();
    let mut list: Vec<Frame> = Vec::new();
    for entry in nodes {
        let id = entry.get("id").and_then(Value::as_u64).unwrap_or(0);
        let name = frame_name(entry);
        let url = entry
            .pointer("/callFrame/url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let line = entry
            .pointer("/callFrame/lineNumber")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            + 1;
        let location = if url.is_empty() {
            "(native)".to_string()
        } else {
            format!("{url}:{line}")
        };
        let children: Vec<usize> = entry
            .get("children")
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|id| index_by_id.get(&id).copied())
                    .collect()
            })
            .unwrap_or_default();
        let index = list.len();
        index_by_id.insert(id, index);
        list.push(Frame {
            name,
            location,
            self_us: *self_us.get(&id).unwrap_or(&0.0),
            total_us: 0.0,
            children,
            depth: 0,
        });
    }

    // 重建父子关系：children 里可能引用尚未插入的节点，所以第二遍再解析。
    let mut parent: Vec<Option<usize>> = vec![None; list.len()];
    for (index, entry) in list.iter_mut().enumerate() {
        let ids: Vec<u64> = nodes
            .get(index)
            .and_then(|n| n.get("children"))
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        entry.children = ids
            .iter()
            .filter_map(|id| index_by_id.get(id).copied())
            .collect();
        for child in &entry.children {
            parent[*child] = Some(index);
        }
    }
    let root_index = parent
        .iter()
        .position(Option::is_none)
        .or_else(|| {
            list.iter()
                .enumerate()
                .max_by(|a, b| {
                    a.1.self_us
                        .partial_cmp(&b.1.self_us)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
        })
        .context("无法确定火焰图根节点")?;

    fn total(index: usize, list: &mut Vec<Frame>, seen: &mut Vec<bool>) -> f64 {
        if seen[index] {
            return list[index].total_us;
        }
        seen[index] = true;
        let children = list[index].children.clone();
        let mut sum = list[index].self_us;
        for child in children {
            sum += total(child, list, seen);
        }
        list[index].total_us = sum;
        sum
    }
    let mut seen = vec![false; list.len()];
    let grand_total = total(root_index, &mut list, &mut seen);
    if grand_total <= 0.0 {
        anyhow::bail!("cpuprofile 采样总时长为 0");
    }

    // 深度优先确定层级与最大深度。
    fn assign_depth(index: usize, depth: usize, list: &mut Vec<Frame>, max: &mut usize) {
        list[index].depth = depth;
        if depth > *max {
            *max = depth;
        }
        let children = list[index].children.clone();
        for child in children {
            assign_depth(child, depth + 1, list, max);
        }
    }
    let mut max_depth = 0usize;
    assign_depth(root_index, 0, &mut list, &mut max_depth);

    // 布局：宽度与总时间成正比，子帧按总时间降序从左到右排列。
    let width = 1200.0_f64;
    let row_height = 18.0_f64;
    let header = 46.0_f64;
    let footer = 22.0_f64;
    let rows = (max_depth + 1).min(96) as f64;
    let height = header + rows * row_height + footer;
    let mut rects: Vec<String> = Vec::new();
    let mut stack: Vec<(usize, f64, f64)> = vec![(root_index, 0.0, width)];
    while let Some((index, x, w)) = stack.pop() {
        let depth = list[index].depth;
        if depth > 0 && w >= 0.4 {
            let total_ms = list[index].total_us / 1000.0;
            let self_ms = list[index].self_us / 1000.0;
            let pct = list[index].total_us / grand_total * 100.0;
            let y = header + (rows - 1.0 - depth as f64) * row_height;
            let fill = color_for(&list[index].name);
            let tooltip = format!(
                "{} — 自身 {:.1} ms · 总 {:.1} ms（{:.1}%）\n{}",
                list[index].name, self_ms, total_ms, pct, list[index].location
            );
            let label = if w > 34.0 {
                let max_chars = ((w - 6.0) / 6.6).floor() as usize;
                truncate(&list[index].name, max_chars.max(1))
            } else {
                String::new()
            };
            let mut rect = String::new();
            let _ = write!(
                rect,
                "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.1}\" rx=\"2\" fill=\"{}\"><title>{}</title></rect>",
                x,
                y,
                (w - 1.0).max(0.5),
                row_height - 1.0,
                fill,
                escape_xml(&tooltip)
            );
            if !label.is_empty() {
                let _ = write!(
                    rect,
                    "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"11\" fill=\"{}\">{}</text>",
                    x + 3.0,
                    y + 12.5,
                    text_color(fill),
                    escape_xml(&label)
                );
            }
            rects.push(rect);
        }
        let mut children: Vec<(usize, f64)> = list[index]
            .children
            .iter()
            .map(|c| (*c, list[*c].total_us))
            .filter(|(_, t)| *t > 0.0)
            .collect();
        children.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut cursor = x;
        let mut pushed: Vec<(usize, f64, f64)> = Vec::new();
        for (child, child_total) in children {
            let child_w = w * (child_total / list[index].total_us.max(1.0));
            if child_w <= 0.0 {
                continue;
            }
            pushed.push((child, cursor, child_w));
            cursor += child_w;
        }
        // 逆序入栈，保证按降序从左到右渲染。
        for item in pushed.into_iter().rev() {
            stack.push(item);
        }
    }
    let total_ms = grand_total / 1000.0;
    let mut svg = String::new();
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.0} {height:.0}\" role=\"img\" aria-label=\"{}\">",
        escape_xml(title)
    );
    let _ = write!(
        svg,
        "<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>"
    );
    let _ = write!(
        svg,
        "<text x=\"12\" y=\"24\" font-family=\"system-ui, -apple-system, 'Segoe UI', sans-serif\" font-size=\"15\" font-weight=\"600\" fill=\"#1f2328\">{}</text>",
        escape_xml(title)
    );
    let _ = write!(
        svg,
        "<text x=\"12\" y=\"40\" font-family=\"system-ui, -apple-system, 'Segoe UI', sans-serif\" font-size=\"11\" fill=\"#59636e\">主线程采样 {:.1} ms · 宽度 = 时间占比 · 悬停查看自身/总时间与源码位置</text>",
        total_ms
    );
    svg.push_str(&rects.join(""));
    let _ = write!(
        svg,
        "<text x=\"12\" y=\"{:.1}\" font-family=\"system-ui, -apple-system, 'Segoe UI', sans-serif\" font-size=\"11\" fill=\"#59636e\">底行是调用栈根部，向上是调用者 → 被调用者；矩形越宽，耗时越长。</text>",
        height - 8.0
    );
    svg.push_str("</svg>");
    Ok(svg)
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 由函数名散列出稳定的暖色，避免相邻帧同色。
fn color_for(name: &str) -> &'static str {
    const PALETTE: [&str; 8] = [
        "#f6b26b", "#f4a261", "#e9c46a", "#f28482", "#e5989b", "#ffb4a2", "#ffd166", "#ef8354",
    ];
    let mut hash: u64 = 1469598103934665603;
    for byte in name.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    PALETTE[(hash % PALETTE.len() as u64) as usize]
}

fn text_color(_fill: &str) -> &'static str {
    "#1f2328"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile() -> Value {
        json!({
            "nodes": [
                { "id": 1, "callFrame": { "functionName": "(root)", "url": "", "lineNumber": 0 }, "children": [2, 3] },
                { "id": 2, "callFrame": { "functionName": "render", "url": "https://example.com/js/app.js", "lineNumber": 9 }, "children": [4] },
                { "id": 3, "callFrame": { "functionName": "gc", "url": "", "lineNumber": 0 }, "children": [] },
                { "id": 4, "callFrame": { "functionName": "", "url": "https://example.com/js/app.js", "lineNumber": 41 }, "children": [] }
            ],
            "samples": [2, 4, 4, 3],
            "timeDeltas": [1000, 2000, 3000, 4000]
        })
    }

    #[test]
    fn stats_sum_the_sampling_window() {
        let (total, frames) = profile_stats(&sample_profile());
        assert_eq!(frames, 4);
        assert!((total - 10_000.0).abs() < 0.001);
    }

    #[test]
    fn top_self_frames_sorts_descending() {
        let top = top_self_frames(&sample_profile(), 3);
        assert_eq!(top[0].0, "(anonymous @ js/app.js)");
        assert!((top[0].1 - 5.0).abs() < 0.001);
        assert_eq!(top[1].0, "gc");
        assert!((top[1].1 - 4.0).abs() < 0.001);
        assert_eq!(top[2].0, "render");
        assert!((top[2].1 - 1.0).abs() < 0.001);
    }

    #[test]
    fn flamegraph_contains_frames_and_tooltips() {
        let svg = flamegraph_svg(&sample_profile(), "测试 <标题>").expect("生成火焰图");
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("render"));
        assert!(svg.contains("测试 &lt;标题&gt;"));
        assert!(svg.contains("自身 1.0 ms"));
        assert!(svg.contains("https://example.com/js/app.js:10"));
    }

    #[test]
    fn empty_profile_is_rejected() {
        let profile = json!({ "nodes": [], "samples": [], "timeDeltas": [] });
        assert!(flamegraph_svg(&profile, "empty").is_err());
    }
}
