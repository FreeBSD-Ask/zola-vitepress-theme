#![forbid(unsafe_code)]

//! Site-level configuration read from `--site-config` (TOML).
//!
//! The theme repository stores no deployment-specific values: title,
//! description, navigation, analytics, social links, footer and the home page
//! body all come from the deploying repository. Missing keys fall back to the
//! generic defaults below, which is what the reference implementation does.

use std::path::Path;

use serde_json::Value as JsonValue;
use thiserror::Error;
use toml::Value as TomlValue;

/// One top-level navigation entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavItem {
    /// Link label shown in the top bar.
    pub text: String,
    /// Target URL or `@/` link.
    pub link: String,
}

/// One social link in the footer area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocialLink {
    /// Simple Icons slug (lowercase letters, digits, `-`).
    pub icon: String,
    /// Target URL or `@/` link.
    pub link: String,
    /// Accessible label; may be empty.
    pub label: String,
}

/// Footer text; at least one field is present.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Footer {
    /// Optional footer message line.
    pub message: Option<String>,
    /// Optional copyright line.
    pub copyright: Option<String>,
    /// Optional footer logo path under `static/`.
    pub logo: Option<String>,
    /// Optional alt text for the footer logo.
    pub logo_alt: Option<String>,
}

/// 404 page copy, mirroring the theme's `extra.not_found` table. Every field
/// is optional so a site can override just the parts it wants.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotFound {
    /// Optional large status code text.
    pub code: Option<String>,
    /// Optional heading text.
    pub title: Option<String>,
    /// Optional quotation shown under the heading.
    pub quote: Option<String>,
    /// Optional label for the recovery link.
    pub link_text: Option<String>,
    /// Optional recovery link target.
    pub link: Option<String>,
    /// Optional accessibility label for the link.
    pub link_label: Option<String>,
}

impl NotFound {
    /// `true` when no field was configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.code.is_none()
            && self.title.is_none()
            && self.quote.is_none()
            && self.link_text.is_none()
            && self.link.is_none()
            && self.link_label.is_none()
    }
}

/// Site-wide configuration used to emit `zola.toml`, the home page and
/// `toc.json`.
///
/// Only site identity and builder inputs are required. Theme-owned options are
/// optional: when absent they are not written to `zola.toml`, letting Zola
/// merge the defaults from the theme's `theme.toml`. This keeps the project
/// configuration file (site identity, docs groups, nav extras) separate from
/// the theme defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteConfig {
    /// Site title written to `zola.toml`.
    pub title: String,
    /// Site description written to `zola.toml`.
    pub description: String,
    /// Default language code written to `zola.toml`.
    pub default_language: String,
    /// Optional `extra.site_title` override.
    pub site_title: Option<String>,
    /// Optional `extra.show_site_title` override.
    pub show_site_title: Option<bool>,
    /// Optional logo path under `static/`.
    pub logo: Option<String>,
    /// Optional dark-mode logo path under `static/`.
    pub logo_dark: Option<String>,
    /// Optional logo alt text.
    pub logo_alt: Option<String>,
    /// Optional logo link target.
    pub logo_link: Option<String>,
    /// Optional logo width in pixels.
    pub logo_width: Option<f64>,
    /// Optional logo height in pixels.
    pub logo_height: Option<f64>,
    /// Optional favicon path or URL.
    pub favicon: Option<String>,
    /// Optional cache-busting version appended to the favicon URL.
    pub favicon_version: Option<String>,
    /// Optional Open Graph image path or URL.
    pub og_image: Option<String>,
    /// Optional Open Graph locale.
    pub og_locale: Option<String>,
    /// Optional extra stylesheet path under `static/`.
    pub custom_css: Option<String>,
    /// Google Analytics measurement ID.
    pub analytics_google: String,
    /// Optional second Google Analytics loader ID.
    pub analytics_google_loader: String,
    /// Optional feed URL override.
    pub feed_url: Option<String>,
    /// Optional `extra.outline_level` value passed through verbatim.
    pub outline_level: Option<TomlValue>,
    /// Optional `extra.pagefind` toggle.
    pub pagefind: Option<bool>,
    /// Optional `extra.math` toggle.
    pub math: Option<bool>,
    /// Optional `extra.lightbox` toggle.
    pub lightbox: Option<bool>,
    /// Optional `extra.copy_code` toggle.
    pub copy_code: Option<bool>,
    /// Optional `extra.integrity` toggle.
    pub integrity: Option<bool>,
    /// Optional `extra.last_updated_date_style` value.
    pub last_updated_date_style: Option<String>,
    /// Optional `extra.last_updated_time_style` value.
    pub last_updated_time_style: Option<String>,
    /// Optional `extra.last_updated_locale` value.
    pub last_updated_locale: Option<String>,
    /// 404 page copy (`extra.not_found`); `None` leaves the theme default.
    pub not_found: Option<NotFound>,
    /// Home page Markdown; `{{docs}}` expands to the document list.
    pub home: String,
    /// Title of the grouped fallback category / the "documents" menu.
    pub nav_docs_title: String,
    /// Extra top-level navigation entries.
    pub nav_extra: Vec<NavItem>,
    /// Optional footer social links; `Some([])` emits an empty array.
    pub social_links: Option<Vec<SocialLink>>,
    /// Optional footer text table.
    pub footer: Option<Footer>,
    /// `[extra]` 中原样透传的选项表（含未在 `SiteConfig` 里强类型的主题选项与
    /// 嵌套表，如 `i18n`、`language_names`、`font_preload`、`sidebar_offset`）。
    pub extra: toml::Table,
    /// `[zola]` 表：对生成 `zola.toml` 顶层设置的覆盖（`minify_html`、`feed_limit`、
    /// `markdown.highlighting` 等）。键在解析时按白名单校验。
    pub zola: toml::Table,
}

impl Default for SiteConfig {
    fn default() -> Self {
        Self {
            title: "Multi-document site".to_string(),
            description: String::new(),
            default_language: "en".to_string(),
            site_title: None,
            show_site_title: None,
            logo: None,
            logo_dark: None,
            logo_alt: None,
            logo_link: None,
            logo_width: None,
            logo_height: None,
            favicon: None,
            favicon_version: None,
            og_image: None,
            og_locale: None,
            custom_css: None,
            analytics_google: String::new(),
            analytics_google_loader: String::new(),
            feed_url: None,
            outline_level: None,
            pagefind: None,
            math: None,
            lightbox: None,
            copy_code: None,
            integrity: None,
            last_updated_date_style: None,
            last_updated_time_style: None,
            last_updated_locale: None,
            not_found: None,
            home: String::new(),
            nav_docs_title: "Documents".to_string(),
            nav_extra: Vec::new(),
            social_links: None,
            footer: None,
            extra: toml::Table::new(),
            zola: toml::Table::new(),
        }
    }
}

/// Errors raised while reading the site configuration.
#[derive(Debug, Error)]
pub enum SiteError {
    /// The site configuration file could not be read.
    #[error("无法读取 {path}: {source}")]
    Read {
        /// Path of the unreadable file.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The site configuration file is not valid TOML.
    #[error("{path}: 不是合法 TOML: {source}")]
    Toml {
        /// Path echoed in diagnostics.
        path: String,
        /// Underlying TOML parse error.
        #[source]
        source: toml::de::Error,
    },
    /// A field failed validation.
    #[error("{path}: {message}")]
    Invalid {
        /// Path or label echoed in diagnostics.
        path: String,
        /// Explanation of the rejected field.
        message: String,
    },
}

fn invalid(label: &str, message: impl Into<String>) -> SiteError {
    SiteError::Invalid {
        path: label.to_string(),
        message: message.into(),
    }
}

/// Control characters (C0/C1) except newline/tab, used for single-line config.
fn has_control(value: &str, allow_newlines: bool) -> bool {
    value.chars().any(|c| {
        let cp = u32::from(c);
        if allow_newlines && matches!(c, '\n' | '\r' | '\t') {
            false
        } else {
            cp <= 0x1f || (0x7f..=0x9f).contains(&cp)
        }
    })
}

/// Strip whitespace/control characters the way browsers do before parsing a
/// URL scheme.
fn link_probe(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}

/// Check whether `value` is a relative path, protocol-relative URL, or an
/// http(s) URL. Used for resource-like links (favicon, og:image, feed) where
/// `mailto:`/`tel:` make no sense.
fn is_http_or_relative(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let probe = link_probe(value);
    if probe.is_empty() {
        return false;
    }
    if probe.starts_with('/') {
        // `/path` and `//host/path` are safe.
        return true;
    }
    match probe.find(':') {
        Some(colon) => {
            let Some(scheme) = probe.get(..colon) else {
                return false;
            };
            let mut chars = scheme.chars();
            matches!(
                chars.next(),
                Some(first) if first.is_ascii_alphabetic()
                    && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            ) && matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
        }
        // A relative URL with no scheme (e.g. `brand/logo.svg`).
        None => true,
    }
}

/// Check a clickable configuration URL. Relative paths, protocol-relative
/// URLs, `http(s):`, `mailto:` and `tel:` are accepted; anything else is
/// rejected rather than matched against a blocklist.
fn is_safe_link(value: &str, allow_internal: bool) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let probe = link_probe(value);
    if probe.is_empty() {
        return false;
    }
    if probe.starts_with('/') || (allow_internal && probe.starts_with("@/")) {
        return true;
    }
    match probe.find(':') {
        Some(colon) => {
            let Some(scheme) = probe.get(..colon) else {
                return false;
            };
            let mut chars = scheme.chars();
            matches!(
                chars.next(),
                Some(first) if first.is_ascii_alphabetic()
                    && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            ) && matches!(
                scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "mailto" | "tel"
            )
        }
        // Relative path without a scheme.
        None => true,
    }
}

/// A static asset path under `static/`: no scheme, no absolute path, no
/// parent-directory traversal, no backslash.
fn is_safe_asset_path(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    if value.is_empty() {
        return true;
    }
    !value.starts_with('/')
        && !value.starts_with('\\')
        && !value.contains('\\')
        && !value.contains(':')
        && !value.split('/').any(|part| part == "..")
}

/// Load the site configuration, falling back to [`SiteConfig::default`].
///
/// # Errors
///
/// Returns [`SiteError::Read`] when the file cannot be read,
/// [`SiteError::Toml`] when it is not valid TOML, and [`SiteError::Invalid`]
/// when a field fails validation.
pub fn load_site_config(path: Option<&Path>) -> Result<SiteConfig, SiteError> {
    let Some(path) = path else {
        return Ok(SiteConfig::default());
    };
    let text = std::fs::read_to_string(path).map_err(|source| SiteError::Read {
        path: path.display().to_string(),
        source,
    })?;
    parse_site_config(&text, &path.display().to_string())
}

/// [`load_site_config`] plus a type check of `[extra]` overrides against the
/// theme's own `theme.toml [extra]` defaults, so e.g. `logo = false` fails at
/// conversion time instead of during `zola build`.
///
/// # Errors
///
/// Returns any error from [`load_site_config`], or [`SiteError::Invalid`] when
/// an override's type disagrees with the matching `theme.toml` default or when
/// `extra.zvt` is not a table.
pub fn load_site_config_for_theme(
    path: Option<&Path>,
    theme_root: &Path,
) -> Result<SiteConfig, SiteError> {
    let site = load_site_config(path)?;
    let theme_path = theme_root.join("theme.toml");
    let Ok(text) = std::fs::read_to_string(&theme_path) else {
        return Ok(site);
    };
    let Ok(value) = toml::from_str::<TomlValue>(&text) else {
        return Ok(site);
    };
    let Some(defaults) = value.get("extra").and_then(TomlValue::as_table) else {
        return Ok(site);
    };
    check_extra_types_against_defaults(
        "extra",
        &site.extra,
        defaults,
        &theme_path.display().to_string(),
    )?;
    if let Some(zvt) = site.extra.get("zvt") {
        if let Some(zvt_table) = zvt.as_table() {
            check_extra_types_against_defaults(
                "extra.zvt",
                zvt_table,
                defaults,
                &theme_path.display().to_string(),
            )?;
        } else {
            return Err(invalid(
                &theme_path.display().to_string(),
                "extra.zvt 必须是表（[extra.zvt] 命名空间）",
            ));
        }
    }
    Ok(site)
}

fn check_extra_types_against_defaults(
    prefix: &str,
    overrides: &toml::value::Table,
    defaults: &toml::value::Table,
    label: &str,
) -> Result<(), SiteError> {
    for (key, override_value) in overrides {
        if key == "zvt" {
            continue;
        }
        let Some(default_value) = defaults.get(key) else {
            continue;
        };
        let expected = toml_type_name(default_value);
        let actual = toml_type_name(override_value);
        if expected != actual {
            return Err(invalid(
                label,
                format!(
                    "{prefix}.{key} 的类型与 theme.toml 默认值不一致：期望 {expected}，实际 {actual}"
                ),
            ));
        }
        if let (Some(override_table), Some(default_table)) =
            (override_value.as_table(), default_value.as_table())
        {
            check_extra_types_against_defaults(
                &format!("{prefix}.{key}"),
                override_table,
                default_table,
                label,
            )?;
        }
    }
    Ok(())
}

fn toml_type_name(value: &TomlValue) -> &'static str {
    match value {
        TomlValue::String(_) => "string",
        TomlValue::Integer(_) => "integer",
        TomlValue::Float(_) => "float",
        TomlValue::Boolean(_) => "boolean",
        TomlValue::Datetime(_) => "datetime",
        TomlValue::Array(_) => "array",
        TomlValue::Table(_) => "table",
    }
}

/// Parse `--site-config` text.
///
/// Canonical layout keeps site identity at the top level and theme-owned
/// overrides under `[extra]`; the legacy flat layout (all keys at top level)
/// remains accepted and normalized to the same [`SiteConfig`].
///
/// # Errors
///
/// Returns [`SiteError::Toml`] when the text is not valid TOML and
/// [`SiteError::Invalid`] when a field fails validation.
pub fn parse_site_config(text: &str, label: &str) -> Result<SiteConfig, SiteError> {
    let raw: TomlValue = toml::from_str(text).map_err(|source| SiteError::Toml {
        path: label.to_string(),
        source,
    })?;
    let table = match &raw {
        TomlValue::Table(table) => table.clone(),
        _ => toml::Table::new(),
    };
    let extra_table = table
        .get("extra")
        .and_then(TomlValue::as_table)
        .cloned()
        .unwrap_or_default();
    let passthrough = build_passthrough(&table, &extra_table, label)?;
    let default = SiteConfig::default();
    let parser = SiteParser {
        label,
        table: &table,
        extra: &extra_table,
        default: &default,
    };
    let mut site = SiteConfig {
        extra: passthrough,
        ..default.clone()
    };
    parse_branding(&parser, &mut site)?;
    parse_display_options(&parser, &mut site)?;
    parse_navigation(&parser, &mut site)?;
    parse_text_fields(&parser, &mut site)?;
    site.zola = parse_zola_section(&parser)?;
    Ok(site)
}

/// Parsing context: looks keys up in `[extra]` first, then at top level.
struct SiteParser<'a> {
    label: &'a str,
    table: &'a toml::Table,
    extra: &'a toml::Table,
    default: &'a SiteConfig,
}

impl SiteParser<'_> {
    fn lookup(&self, key: &str) -> Option<&TomlValue> {
        self.extra.get(key).or_else(|| self.table.get(key))
    }

    fn single_string(&self, key: &str) -> Result<Option<String>, SiteError> {
        match self.lookup(key) {
            None => Ok(None),
            Some(TomlValue::String(value)) => {
                if has_control(value, false) {
                    return Err(invalid(self.label, format!("{key} 不能包含控制字符")));
                }
                Ok(Some(value.clone()))
            }
            Some(_) => Err(invalid(self.label, format!("{key} 必须是字符串"))),
        }
    }

    fn text_string(
        &self,
        key: &str,
        fallback: &str,
        multiline: bool,
    ) -> Result<String, SiteError> {
        match self.lookup(key) {
            None => Ok(fallback.to_string()),
            Some(TomlValue::String(value)) => {
                if has_control(value, multiline) {
                    return Err(invalid(self.label, format!("{key} 不能包含控制字符")));
                }
                Ok(value.replace("\r\n", "\n"))
            }
            Some(_) => Err(invalid(self.label, format!("{key} 必须是字符串"))),
        }
    }

    fn opt_number(&self, key: &str) -> Result<Option<f64>, SiteError> {
        match self.lookup(key) {
            None => Ok(None),
            Some(TomlValue::Integer(value)) => {
                let parsed = value
                    .to_string()
                    .parse::<f64>()
                    .map_err(|_error| invalid(self.label, format!("{key} 必须是数字")))?;
                Ok(Some(parsed))
            }
            Some(TomlValue::Float(value)) => Ok(Some(*value)),
            Some(_) => Err(invalid(self.label, format!("{key} 必须是数字"))),
        }
    }

    fn opt_bool(&self, key: &str) -> Result<Option<bool>, SiteError> {
        match self.lookup(key) {
            None => Ok(None),
            Some(TomlValue::Boolean(value)) => Ok(Some(*value)),
            Some(_) => Err(invalid(self.label, format!("{key} 必须是布尔值"))),
        }
    }
}

/// Merge top-level passthrough keys and `[extra]` keys, then validate them.
fn build_passthrough(
    table: &toml::Table,
    extra_table: &toml::Table,
    label: &str,
) -> Result<toml::Table, SiteError> {
    // 透传表：`[extra]` 的键优先，旧版平铺布局中不属于顶层身份/构建输入的
    // 未知键（例如主题新增选项、`i18n`、`language_names`）也一并保留。
    const TOP_LEVEL_KEYS: &[&str] = &[
        "title",
        "description",
        "default_language",
        "analytics_google",
        "analytics_google_loader",
        "home",
        "nav_docs_title",
        "nav_extra",
        "social_links",
        "footer",
        "zola",
        "extra",
    ];
    let mut merged = toml::Table::new();
    for (key, value) in table {
        if TOP_LEVEL_KEYS.contains(&key.as_str()) {
            continue;
        }
        // 顶层显式写的 `title` 等不会被当作主题选项；其余键保留。
        merged.insert(key.clone(), value.clone());
    }
    for (key, value) in extra_table {
        merged.insert(key.clone(), value.clone());
    }
    validate_passthrough(label, &merged)?;
    Ok(merged)
}

fn parse_branding(parser: &SiteParser<'_>, site: &mut SiteConfig) -> Result<(), SiteError> {
    site.site_title = parser.single_string("site_title")?;
    site.show_site_title = parser.opt_bool("show_site_title")?;
    let logo = parser.single_string("logo")?;
    if let Some(value) = &logo
        && !is_safe_asset_path(value)
    {
        return Err(invalid(parser.label, "logo 必须是站内资源路径"));
    }
    site.logo = logo;
    let logo_dark = parser.single_string("logo_dark")?;
    if let Some(value) = &logo_dark
        && !is_safe_asset_path(value)
    {
        return Err(invalid(parser.label, "logo_dark 必须是站内资源路径"));
    }
    site.logo_dark = logo_dark;
    site.logo_alt = parser.single_string("logo_alt")?;
    let logo_link = parser.single_string("logo_link")?;
    if let Some(value) = &logo_link
        && !is_safe_link(value, true)
    {
        return Err(invalid(
            parser.label,
            "logo_link 使用了不允许的协议或控制字符",
        ));
    }
    site.logo_link = logo_link;
    site.logo_width = parser.opt_number("logo_width")?;
    site.logo_height = parser.opt_number("logo_height")?;
    let favicon = parser.single_string("favicon")?;
    if let Some(value) = &favicon
        && !(is_safe_asset_path(value) || is_http_or_relative(value))
    {
        return Err(invalid(parser.label, "favicon 路径或 URL 不合法"));
    }
    site.favicon = favicon;
    site.favicon_version = parser.single_string("favicon_version")?;
    let og_image = parser.single_string("og_image")?;
    if let Some(value) = &og_image
        && !is_safe_asset_path(value)
        && !is_http_or_relative(value)
    {
        return Err(invalid(parser.label, "og_image 路径或 URL 不合法"));
    }
    site.og_image = og_image;
    site.og_locale = parser.single_string("og_locale")?;
    let custom_css = parser.single_string("custom_css")?;
    if let Some(value) = &custom_css
        && !is_safe_asset_path(value)
    {
        return Err(invalid(parser.label, "custom_css 必须是站内资源路径"));
    }
    site.custom_css = custom_css;
    Ok(())
}

fn parse_display_options(
    parser: &SiteParser<'_>,
    site: &mut SiteConfig,
) -> Result<(), SiteError> {
    let outline_level = match parser.lookup("outline_level") {
        None => None,
        Some(value @ TomlValue::Boolean(false)) => Some(value.clone()),
        Some(value @ TomlValue::String(text)) if text == "deep" => Some(value.clone()),
        Some(value @ TomlValue::Integer(level)) if (2..=6).contains(level) => Some(value.clone()),
        Some(value @ TomlValue::Array(items))
            if matches!(
                items.as_slice(),
                [TomlValue::Integer(min), TomlValue::Integer(max)]
                    if (2..=6).contains(min) && (2..=6).contains(max) && min <= max
            ) =>
        {
            Some(value.clone())
        }
        Some(_) => {
            return Err(invalid(
                parser.label,
                "outline_level 必须是 deep、2–6 的层级、[min, max] 或 false",
            ));
        }
    };
    site.outline_level = outline_level;
    site.pagefind = parser.opt_bool("pagefind")?;
    site.math = parser.opt_bool("math")?;
    site.lightbox = parser.opt_bool("lightbox")?;
    site.copy_code = parser.opt_bool("copy_code")?;
    site.integrity = parser.opt_bool("integrity")?;
    let date_style = parser.single_string("last_updated_date_style")?;
    if let Some(value) = &date_style
        && !matches!(
            value.as_str(),
            "full" | "long" | "medium" | "short" | "none" | "relative"
        )
    {
        return Err(invalid(
            parser.label,
            "last_updated_date_style 必须是 full、long、medium、short、none 或 relative",
        ));
    }
    site.last_updated_date_style = date_style;
    let time_style = parser.single_string("last_updated_time_style")?;
    if let Some(value) = &time_style
        && !matches!(
            value.as_str(),
            "full" | "long" | "medium" | "short" | "none"
        )
    {
        return Err(invalid(
            parser.label,
            "last_updated_time_style 必须是 full、long、medium、short 或 none",
        ));
    }
    site.last_updated_time_style = time_style;
    let locale = parser.single_string("last_updated_locale")?;
    if let Some(value) = &locale
        && !value.is_empty()
        && !is_valid_bcp47_locale(value)
    {
        return Err(invalid(
            parser.label,
            "last_updated_locale 不是合法的语言区域代码",
        ));
    }
    site.last_updated_locale = locale;
    Ok(())
}

fn parse_navigation(parser: &SiteParser<'_>, site: &mut SiteConfig) -> Result<(), SiteError> {
    site.nav_extra = parse_nav_extra(parser)?;
    site.social_links = parse_social_links(parser)?;
    site.footer = parse_footer(parser)?;
    site.not_found = parse_not_found(parser)?;
    Ok(())
}

fn parse_text_fields(parser: &SiteParser<'_>, site: &mut SiteConfig) -> Result<(), SiteError> {
    site.title = parser.text_string("title", &parser.default.title, false)?;
    site.description = parser.text_string("description", &parser.default.description, false)?;
    site.default_language =
        parser.text_string("default_language", &parser.default.default_language, false)?;
    site.analytics_google = parser
        .single_string("analytics_google")?
        .unwrap_or_default();
    site.analytics_google_loader = parser
        .single_string("analytics_google_loader")?
        .unwrap_or_default();
    let feed_url = parser.single_string("feed_url")?;
    if let Some(value) = &feed_url
        && !value.is_empty()
        && !is_http_or_relative(value)
    {
        return Err(invalid(
            parser.label,
            "feed_url 使用了不允许的协议或控制字符",
        ));
    }
    site.feed_url = feed_url;
    site.home = parser.text_string("home", "", true)?;
    site.nav_docs_title =
        parser.text_string("nav_docs_title", &parser.default.nav_docs_title, false)?;
    Ok(())
}

fn parse_nav_extra(parser: &SiteParser<'_>) -> Result<Vec<NavItem>, SiteError> {
    match parser.lookup("nav_extra") {
        None => Ok(parser.default.nav_extra.clone()),
        Some(TomlValue::Array(items)) => {
            let mut parsed = Vec::new();
            for (index, item) in items.iter().enumerate() {
                let Some(table) = item.as_table() else {
                    return Err(invalid(
                        parser.label,
                        format!("nav_extra[{index}] 必须是表"),
                    ));
                };
                let (Some(text), Some(link)) = (
                    table.get("text").and_then(TomlValue::as_str),
                    table.get("link").and_then(TomlValue::as_str),
                ) else {
                    // Keep the legacy behaviour of dropping incomplete
                    // entries instead of failing an otherwise valid config.
                    continue;
                };
                if has_control(text, false) || has_control(link, false) {
                    return Err(invalid(
                        parser.label,
                        format!("nav_extra[{index}] 不能包含控制字符"),
                    ));
                }
                if !is_safe_link(link, true) {
                    return Err(invalid(
                        parser.label,
                        format!("nav_extra[{index}].link 使用了不允许的协议"),
                    ));
                }
                parsed.push(NavItem {
                    text: text.to_string(),
                    link: link.to_string(),
                });
            }
            Ok(parsed)
        }
        Some(_) => Err(invalid(parser.label, "nav_extra 必须是数组")),
    }
}

fn parse_social_links(parser: &SiteParser<'_>) -> Result<Option<Vec<SocialLink>>, SiteError> {
    match parser.lookup("social_links") {
        None => Ok(None),
        Some(TomlValue::Array(items)) => {
            let mut parsed = Vec::new();
            for (index, item) in items.iter().enumerate() {
                let Some(table) = item.as_table() else {
                    return Err(invalid(
                        parser.label,
                        format!("social_links[{index}] 必须是表"),
                    ));
                };
                let icon = table
                    .get("icon")
                    .and_then(TomlValue::as_str)
                    .ok_or_else(|| {
                        invalid(
                            parser.label,
                            format!("social_links[{index}].icon 必须是字符串"),
                        )
                    })?;
                let link = table
                    .get("link")
                    .and_then(TomlValue::as_str)
                    .ok_or_else(|| {
                        invalid(
                            parser.label,
                            format!("social_links[{index}].link 必须是字符串"),
                        )
                    })?;
                let label_text = match table.get("label") {
                    None => "",
                    Some(TomlValue::String(value)) => value,
                    Some(_) => {
                        return Err(invalid(
                            parser.label,
                            format!("social_links[{index}].label 必须是字符串"),
                        ));
                    }
                };
                if icon.is_empty()
                    || !icon
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                {
                    return Err(invalid(
                        parser.label,
                        format!("social_links[{index}].icon 必须是 Simple Icons 名称"),
                    ));
                }
                if has_control(link, false) || has_control(label_text, false) {
                    return Err(invalid(
                        parser.label,
                        format!("social_links[{index}] 不能包含控制字符"),
                    ));
                }
                if !is_safe_link(link, true) {
                    return Err(invalid(
                        parser.label,
                        format!("social_links[{index}].link 使用了不允许的协议"),
                    ));
                }
                parsed.push(SocialLink {
                    icon: icon.to_string(),
                    link: link.to_string(),
                    label: label_text.to_string(),
                });
            }
            Ok(Some(parsed))
        }
        Some(_) => Err(invalid(parser.label, "social_links 必须是数组")),
    }
}

fn parse_footer(parser: &SiteParser<'_>) -> Result<Option<Footer>, SiteError> {
    // Both footer texts are optional; blank counts as unset, and when none of
    // the fields is set the generated `zola.toml` has no `footer` field at all.
    let footer_table = match parser.lookup("footer") {
        None => None,
        Some(TomlValue::Table(table)) => Some(table.clone()),
        Some(_) => return Err(invalid(parser.label, "footer 必须是表")),
    }
    .unwrap_or_default();
    let footer_text = |key: &str| -> Result<Option<String>, SiteError> {
        match footer_table.get(key) {
            None => Ok(None),
            Some(TomlValue::String(value)) => {
                if has_control(value, false) {
                    return Err(invalid(
                        parser.label,
                        format!("footer.{key} 不能包含控制字符"),
                    ));
                }
                Ok(Some(value.trim().to_string()).filter(|value| !value.is_empty()))
            }
            Some(_) => Err(invalid(parser.label, format!("footer.{key} 必须是字符串"))),
        }
    };
    let footer_message = footer_text("message")?;
    let footer_copyright = footer_text("copyright")?;
    let footer_logo = footer_text("logo")?;
    if let Some(value) = &footer_logo
        && !is_safe_asset_path(value)
    {
        return Err(invalid(parser.label, "footer.logo 必须是站内资源路径"));
    }
    let footer_logo_alt = footer_text("logo_alt")?;
    if footer_message.is_some()
        || footer_copyright.is_some()
        || footer_logo.is_some()
        || footer_logo_alt.is_some()
    {
        Ok(Some(Footer {
            message: footer_message,
            copyright: footer_copyright,
            logo: footer_logo,
            logo_alt: footer_logo_alt,
        }))
    } else {
        Ok(None)
    }
}

fn parse_not_found(parser: &SiteParser<'_>) -> Result<Option<NotFound>, SiteError> {
    match parser.lookup("not_found") {
        None => Ok(None),
        Some(TomlValue::Table(table)) => {
            let field = |key: &str| -> Result<Option<String>, SiteError> {
                match table.get(key) {
                    None => Ok(None),
                    Some(TomlValue::String(value)) => {
                        if has_control(value, false) {
                            return Err(invalid(
                                parser.label,
                                format!("not_found.{key} 不能包含控制字符"),
                            ));
                        }
                        Ok(Some(value.clone()))
                    }
                    Some(_) => Err(invalid(
                        parser.label,
                        format!("not_found.{key} 必须是字符串"),
                    )),
                }
            };
            let parsed = NotFound {
                code: field("code")?,
                title: field("title")?,
                quote: field("quote")?,
                link_text: field("link_text")?,
                link: field("link")?,
                link_label: field("link_label")?,
            };
            if let Some(link) = &parsed.link
                && !link.is_empty()
                && !is_safe_link(link, true)
            {
                return Err(invalid(
                    parser.label,
                    "not_found.link 使用了不允许的协议或控制字符",
                ));
            }
            if parsed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(parsed))
            }
        }
        Some(_) => Err(invalid(parser.label, "not_found 必须是表")),
    }
}

fn parse_zola_section(parser: &SiteParser<'_>) -> Result<toml::Table, SiteError> {
    match parser.table.get("zola") {
        None => Ok(toml::Table::new()),
        Some(TomlValue::Table(table)) => validate_zola_table(parser.label, table),
        Some(_) => Err(invalid(parser.label, "[zola] 必须是表")),
    }
}

/// 允许在 `[zola]` 中覆盖的顶层标量键。
const ZOLA_TOP_BOOL: &[&str] = &[
    "compile_sass",
    "minify_html",
    "build_search_index",
    "generate_feeds",
    "generate_sitemap",
    "generate_robots_txt",
    "hard_link_static",
];

const ZOLA_TOP_ARRAY: &[&str] = &["feed_filenames", "skip_content_templating"];

/// 通用透传表的安全校验：键名与字符串值拒绝控制字符（含 C1），嵌套表与数组
/// 递归检查。未知键仍按站点配置信任边界原样透传，但不能夹带控制字符。
fn validate_passthrough(label: &str, table: &toml::Table) -> Result<(), SiteError> {
    for (key, value) in table {
        if key.is_empty() || has_control(key, false) {
            return Err(invalid(label, "extra 的键名不能为空或包含控制字符"));
        }
        validate_passthrough_value(label, &format!("extra.{key}"), value)?;
    }
    Ok(())
}

fn validate_passthrough_value(label: &str, path: &str, value: &TomlValue) -> Result<(), SiteError> {
    match value {
        TomlValue::String(text) => {
            if has_control(text, false) {
                return Err(invalid(label, format!("{path} 不能包含控制字符")));
            }
        }
        TomlValue::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                validate_passthrough_value(label, &format!("{path}[{index}]"), item)?;
            }
        }
        TomlValue::Table(table) => {
            for (key, item) in table {
                if key.is_empty() || has_control(key, false) {
                    return Err(invalid(
                        label,
                        format!("{path} 的键名不能为空或包含控制字符"),
                    ));
                }
                validate_passthrough_value(label, &format!("{path}.{key}"), item)?;
            }
        }
        TomlValue::Integer(_)
        | TomlValue::Float(_)
        | TomlValue::Boolean(_)
        | TomlValue::Datetime(_) => {}
    }
    Ok(())
}

fn is_safe_feed_file_name(text: &str) -> bool {
    let Some(stem) = text
        .strip_suffix(".xml")
        .or_else(|| text.strip_suffix(".json"))
    else {
        return false;
    };
    !text.starts_with('.')
        && !stem.is_empty()
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && stem
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
}

fn is_safe_content_glob(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('/')
        && !text.starts_with('\\')
        && !text.contains("..")
        && !text.contains('\\')
        && !text.contains(':')
        && !has_control(text, false)
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '*' | '?' | '.' | '/' | '_' | '-'))
}

/// 校验 `[zola]` 表：只允许安全的顶层设置与已知子表，拒绝构建器负责的键
/// （`base_url`、`title`、`description`、`default_language`、`theme`、`extra`）。
fn validate_zola_table(label: &str, table: &toml::Table) -> Result<toml::Table, SiteError> {
    for (key, value) in table {
        match key.as_str() {
            key if ZOLA_TOP_BOOL.contains(&key) => {
                if value.as_bool().is_none() {
                    return Err(invalid(label, format!("zola.{key} 必须是布尔值")));
                }
            }
            "feed_limit" => {
                if !matches!(value.as_integer(), Some(limit) if limit >= 0) {
                    return Err(invalid(label, "zola.feed_limit 必须是非负整数"));
                }
            }
            "author" => match value.as_str() {
                Some(text) if !text.is_empty() && !has_control(text, false) => {}
                _ => {
                    return Err(invalid(label, "zola.author 必须是非空且无控制字符的字符串"));
                }
            },
            "feed_filenames" => {
                let Some(items) = value.as_array() else {
                    return Err(invalid(label, "zola.feed_filenames 必须是字符串数组"));
                };
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err(invalid(
                            label,
                            "zola.feed_filenames 的每一项都必须是无控制字符的字符串",
                        ));
                    };
                    if !is_safe_feed_file_name(text) {
                        return Err(invalid(
                            label,
                            "zola.feed_filenames 只接受单段 .xml 或 .json 文件名（无路径分隔符、不以点开头、不以 .rss 等扩展结尾）",
                        ));
                    }
                }
            }
            "skip_content_templating" => {
                let Some(items) = value.as_array() else {
                    return Err(invalid(
                        label,
                        "zola.skip_content_templating 必须是字符串数组",
                    ));
                };
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err(invalid(
                            label,
                            "zola.skip_content_templating 的每一项都必须是无控制字符的字符串",
                        ));
                    };
                    if !is_safe_content_glob(text) {
                        return Err(invalid(
                            label,
                            "zola.skip_content_templating 只接受站内相对 glob（拒绝绝对路径、反斜杠、冒号与 ..）",
                        ));
                    }
                }
            }
            "slugify" => validate_zola_slugify(label, value)?,
            "link_checker" => validate_zola_link_checker(label, value)?,
            "markdown" => validate_zola_markdown(label, value)?,
            "search" => validate_zola_search(label, value)?,
            "base_url" | "title" | "description" | "default_language" | "theme" | "extra" => {
                return Err(invalid(
                    label,
                    format!("zola.{key} 由构建器或 site.toml 顶层负责，不能在 [zola] 中覆盖"),
                ));
            }
            other => {
                return Err(invalid(
                    label,
                    format!(
                        "不支持的 [zola] 键：{other}（可用：{ZOLA_TOP_BOOL:?}、feed_limit、{ZOLA_TOP_ARRAY:?}、slugify、markdown、link_checker、search）"
                    ),
                ));
            }
        }
    }
    Ok(table.clone())
}

/// Zola 0.23.6 `SlugifyStrategy` 的取值（`#[serde(rename_all = "lowercase")]`）。
const ZOLA_SLUGIFY_STRATEGIES: &[&str] = &["on", "safe", "off"];
/// Zola 0.23.6 `LinkCheckerLevel` 的取值。
const ZOLA_LINK_CHECKER_LEVELS: &[&str] = &["error", "warn"];
/// Zola 0.23.6 `InsertAnchor` 的取值。
const ZOLA_INSERT_ANCHORS: &[&str] = &["left", "right", "heading", "none"];
/// Zola 0.23.6 `IndexFormat`（`snake_case`）的取值。
const ZOLA_SEARCH_INDEX_FORMATS: &[&str] = &[
    "elasticlunr_json",
    "elasticlunr_javascript",
    "fuse_json",
    "fuse_javascript",
];
/// Zola 0.23.6 锁定的 giallo 0.5.2 `DataAttrPosition` 取值。
const ZOLA_DATA_ATTR_POSITIONS: &[&str] = &["pre", "code", "both", "none"];
/// Zola 0.23.6 `HighlightStyle` 的取值。
const ZOLA_HIGHLIGHT_STYLES: &[&str] = &["inline", "class"];

fn validate_zola_enum(
    label: &str,
    name: &str,
    value: &TomlValue,
    allowed: &[&str],
) -> Result<(), SiteError> {
    match value.as_str() {
        Some(text) if allowed.contains(&text) => Ok(()),
        _ => Err(invalid(
            label,
            format!("{name} 的取值必须是 {allowed:?} 之一"),
        )),
    }
}

fn validate_zola_string_array(label: &str, name: &str, value: &TomlValue) -> Result<(), SiteError> {
    let Some(items) = value.as_array() else {
        return Err(invalid(label, format!("{name} 必须是字符串数组")));
    };
    for item in items {
        match item.as_str() {
            Some(text) if !text.is_empty() && !has_control(text, false) => {}
            _ => {
                return Err(invalid(
                    label,
                    format!("{name} 的每一项都必须是非空且无控制字符的字符串"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_zola_slugify(label: &str, value: &TomlValue) -> Result<(), SiteError> {
    let Some(table) = value.as_table() else {
        return Err(invalid(label, "zola.slugify 必须是表"));
    };
    for (key, item) in table {
        match key.as_str() {
            "paths" | "taxonomies" | "anchors" => {
                validate_zola_enum(
                    label,
                    &format!("zola.slugify.{key}"),
                    item,
                    ZOLA_SLUGIFY_STRATEGIES,
                )?;
            }
            "paths_keep_dates" => {
                if item.as_bool().is_none() {
                    return Err(invalid(label, "zola.slugify.paths_keep_dates 必须是布尔值"));
                }
            }
            other => {
                return Err(invalid(
                    label,
                    format!("不支持的 [zola.slugify] 键：{other}"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_zola_link_checker(label: &str, value: &TomlValue) -> Result<(), SiteError> {
    let Some(table) = value.as_table() else {
        return Err(invalid(label, "zola.link_checker 必须是表"));
    };
    for (key, item) in table {
        match key.as_str() {
            "internal_level" | "external_level" => {
                validate_zola_enum(
                    label,
                    &format!("zola.link_checker.{key}"),
                    item,
                    ZOLA_LINK_CHECKER_LEVELS,
                )?;
            }
            "skip_prefixes" | "skip_anchor_prefixes" | "ignored_files" => {
                validate_zola_string_array(label, &format!("zola.link_checker.{key}"), item)?;
            }
            other => {
                return Err(invalid(
                    label,
                    format!("不支持的 [zola.link_checker] 键：{other}"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_zola_search(label: &str, value: &TomlValue) -> Result<(), SiteError> {
    let Some(table) = value.as_table() else {
        return Err(invalid(label, "zola.search 必须是表"));
    };
    for (key, item) in table {
        match key.as_str() {
            "include_title"
            | "include_content"
            | "include_description"
            | "include_date"
            | "include_path" => {
                if item.as_bool().is_none() {
                    return Err(invalid(label, format!("zola.search.{key} 必须是布尔值")));
                }
            }
            "truncate_content_length" => match item.as_integer() {
                Some(length) if length >= 0 => {}
                _ => {
                    return Err(invalid(
                        label,
                        "zola.search.truncate_content_length 必须是非负整数",
                    ));
                }
            },
            "index_format" => {
                validate_zola_enum(
                    label,
                    "zola.search.index_format",
                    item,
                    ZOLA_SEARCH_INDEX_FORMATS,
                )?;
            }
            other => {
                return Err(invalid(
                    label,
                    format!("不支持的 [zola.search] 键：{other}"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_zola_markdown(label: &str, value: &TomlValue) -> Result<(), SiteError> {
    // 精确对齐 Zola 0.23.6 `Markdown`（`#[serde(deny_unknown_fields)]`）：
    // 不认识或类型不符的键都会让 Zola 读取配置时直接报错退出。
    const BOOLS: &[&str] = &[
        "render_emoji",
        "external_links_target_blank",
        "external_links_no_follow",
        "external_links_no_referrer",
        "external_links_external",
        "smart_punctuation",
        "definition_list",
        "bottom_footnotes",
        "lazy_async_image",
        "github_alerts",
    ];
    let Some(table) = value.as_table() else {
        return Err(invalid(label, "zola.markdown 必须是表"));
    };
    for (key, item) in table {
        match key.as_str() {
            k if BOOLS.contains(&k) => {
                if item.as_bool().is_none() {
                    return Err(invalid(label, format!("zola.markdown.{k} 必须是布尔值")));
                }
            }
            "external_links_class" => match item.as_str() {
                Some(text) if !has_control(text, false) => {}
                _ => {
                    return Err(invalid(
                        label,
                        "zola.markdown.external_links_class 必须是无控制字符的字符串",
                    ));
                }
            },
            "insert_anchor_links" => {
                validate_zola_enum(
                    label,
                    "zola.markdown.insert_anchor_links",
                    item,
                    ZOLA_INSERT_ANCHORS,
                )?;
            }
            "highlighting" => validate_zola_highlighting(label, item)?,
            other => {
                return Err(invalid(
                    label,
                    format!("不支持的 [zola.markdown] 键：{other}"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_zola_highlighting(label: &str, value: &TomlValue) -> Result<(), SiteError> {
    let Some(table) = value.as_table() else {
        return Err(invalid(label, "zola.markdown.highlighting 必须是表"));
    };
    // 同样对齐 Zola 0.23.6 `Highlighting`（`deny_unknown_fields`）。
    let mut has_theme = false;
    let mut has_dual_theme = false;
    for (key, item) in table {
        match key.as_str() {
            "theme" => {
                match item.as_str() {
                    Some(text) if !text.is_empty() && !has_control(text, false) => {}
                    _ => {
                        return Err(invalid(
                            label,
                            "zola.markdown.highlighting.theme 必须是非空且无控制字符的字符串",
                        ));
                    }
                }
                has_theme = true;
            }
            "light_theme" | "dark_theme" => {
                match item.as_str() {
                    Some(text) if !text.is_empty() && !has_control(text, false) => {}
                    _ => {
                        return Err(invalid(
                            label,
                            format!(
                                "zola.markdown.highlighting.{key} 必须是非空且无控制字符的字符串"
                            ),
                        ));
                    }
                }
                has_dual_theme = true;
            }
            "error_on_missing_language" | "add_color_scheme" => {
                if item.as_bool().is_none() {
                    return Err(invalid(
                        label,
                        format!("zola.markdown.highlighting.{key} 必须是布尔值"),
                    ));
                }
            }
            "style" => {
                validate_zola_enum(
                    label,
                    "zola.markdown.highlighting.style",
                    item,
                    ZOLA_HIGHLIGHT_STYLES,
                )?;
            }
            "data_attr_position" => {
                validate_zola_enum(
                    label,
                    "zola.markdown.highlighting.data_attr_position",
                    item,
                    ZOLA_DATA_ATTR_POSITIONS,
                )?;
            }
            "extra_grammars" | "extra_themes" => {
                validate_zola_string_array(
                    label,
                    &format!("zola.markdown.highlighting.{key}"),
                    item,
                )?;
            }
            other => {
                return Err(invalid(
                    label,
                    format!("不支持的 [zola.markdown.highlighting] 键：{other}"),
                ));
            }
        }
    }
    if has_theme && has_dual_theme {
        return Err(invalid(
            label,
            "zola.markdown.highlighting.theme 与 light_theme/dark_theme 互斥（Zola 初始化时会直接报错）",
        ));
    }
    Ok(())
}

/// 主题目录名必须是安全的单段名称，不能用于路径遍历。
#[must_use]
pub fn is_safe_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// 读取主题仓库 `theme.toml` 中的 `name`，用于生成 `theme = "..."` 与
/// `themes/<name>` 挂载点；没有可读的 `theme.toml` 时使用兼容默认名
/// `zola-vitepress-theme`。存在 `name` 但不是安全单段名称时返回错误，防止
/// 路径遍历到输出目录之外。
///
/// # Errors
///
/// 当 `theme.toml` 的 `name` 不是安全的单段目录名时返回
/// [`SiteError::Invalid`]。
pub fn theme_name(theme_root: &Path) -> Result<String, SiteError> {
    let path = theme_root.join("theme.toml");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok("zola-vitepress-theme".to_string());
    };
    let Ok(value) = toml::from_str::<TomlValue>(&text) else {
        return Ok("zola-vitepress-theme".to_string());
    };
    let Some(name) = value.get("name").and_then(TomlValue::as_str) else {
        return Ok("zola-vitepress-theme".to_string());
    };
    if name.is_empty() {
        return Ok("zola-vitepress-theme".to_string());
    }
    if !is_safe_theme_name(name) {
        return Err(invalid(
            &path.display().to_string(),
            "theme.toml 的 name 必须是安全的单段目录名（仅允许字母、数字、.、_、-，且不能是 . 或 ..）",
        ));
    }
    Ok(name.to_string())
}

/// Render a number the way JavaScript's `String(number)` does.
///
/// TOML only accepts lowercase `nan`/`inf`, so non-finite values are rendered
/// in TOML form instead of Rust's `NaN`/`inf` spelling.
#[must_use]
pub fn format_js_number(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        // Match Rust's saturating `f64 -> i64` cast without the `as` operator:
        // values at or beyond 2^63 clamp to the integer bounds, values inside
        // the i64 range are printed from their exact integral decimal digits.
        const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;
        if value >= TWO_POW_63 {
            return i64::MAX.to_string();
        }
        if value <= -TWO_POW_63 {
            return i64::MIN.to_string();
        }
        if let Ok(converted) = value.to_string().parse::<i64>() {
            return converted.to_string();
        }
        return format!("{value}");
    }
    format!("{value}")
}

/// Structural BCP 47 check: `language[-subtag]*`, ASCII letters for the
/// language (2–8) and 1–8 ASCII alphanumerics per trailing subtag. Underscores
/// and digit-leading languages (`zh_CN`, `123`) are rejected.
#[must_use]
pub fn is_valid_bcp47_locale(value: &str) -> bool {
    if value.is_empty() || value.len() > 35 {
        return false;
    }
    let mut parts = value.split('-');
    let Some(language) = parts.next() else {
        return false;
    };
    if !(2..=8).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|part| {
        (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Read `site_title` out of a converter preset (`--preset`).
///
/// The multi-book pipeline discards the per-book `zola.toml`, so the only
/// preset value it needs is the fallback title for a book without a root
/// README. Unknown or missing presets keep the empty default.
pub fn preset_site_title(preset: Option<&Path>) -> String {
    let Some(path) = preset else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let Ok(JsonValue::Object(map)) = serde_json::from_str::<JsonValue>(&text) else {
        return String::new();
    };
    map.get("site_title")
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_reference() {
        let site = SiteConfig::default();
        assert_eq!(site.title, "Multi-document site");
        assert_eq!(site.default_language, "en");
        assert_eq!(site.nav_docs_title, "Documents");
        // Theme-owned options stay unset so the theme's `theme.toml` applies.
        assert!(site.logo.is_none());
        assert!(site.logo_width.is_none());
        assert!(site.favicon.is_none());
        assert!(site.pagefind.is_none());
        assert!(site.social_links.is_none());
        assert!(site.last_updated_date_style.is_none());
        assert!(site.footer.is_none());
    }

    #[test]
    fn loads_every_field_from_toml() {
        let text = r##"
title = "站点"
description = "描述"
default_language = "zh-CN"
analytics_google = "G-1"
analytics_google_loader = "G-2"
home = "# 首页\n"
nav_docs_title = "书籍"

[extra]
site_title = "社区"
show_site_title = false
logo = "brand.svg"
logo_dark = "brand-dark.svg"
logo_alt = "站点"
logo_link = "https://example.com/"
logo_width = 48
logo_height = 40
favicon = "icon.ico"
favicon_version = "4"
og_image = "og.png"
og_locale = "zh_CN"
custom_css = "css/site.css"
feed_url = "/feed.rss"
outline_level = [2, 4]
pagefind = true
math = true
lightbox = true
copy_code = true
integrity = false
last_updated_date_style = "long"
last_updated_time_style = "short"
last_updated_locale = "zh-CN"

[[nav_extra]]
text = "社区"
link = "https://example.com"

[[nav_extra]]
text = "缺少链接"

[[social_links]]
icon = "rss"
link = "/feed.rss"

[footer]
message = "  页脚  "
copyright = "© 2026"
logo = "footer-logo.svg"
logo_alt = "页脚标志"
"##;
        let site = parse_site_config(text, "theme.toml").expect("site");
        assert_eq!(site.title, "站点");
        assert_eq!(site.site_title.as_deref(), Some("社区"));
        assert_eq!(site.show_site_title, Some(false));
        assert_eq!(site.logo.as_deref(), Some("brand.svg"));
        assert_eq!(site.logo_dark.as_deref(), Some("brand-dark.svg"));
        assert_eq!(site.logo_alt.as_deref(), Some("站点"));
        assert_eq!(site.logo_link.as_deref(), Some("https://example.com/"));
        assert_eq!(site.logo_width, Some(48.0));
        assert_eq!(site.logo_height, Some(40.0));
        assert_eq!(site.favicon.as_deref(), Some("icon.ico"));
        assert_eq!(site.favicon_version.as_deref(), Some("4"));
        assert_eq!(site.og_image.as_deref(), Some("og.png"));
        assert_eq!(site.og_locale.as_deref(), Some("zh_CN"));
        assert_eq!(site.custom_css.as_deref(), Some("css/site.css"));
        assert_eq!(site.feed_url.as_deref(), Some("/feed.rss"));
        assert_eq!(
            site.outline_level,
            Some(TomlValue::Array(vec![
                TomlValue::Integer(2),
                TomlValue::Integer(4),
            ]))
        );
        assert_eq!(site.pagefind, Some(true));
        assert_eq!(site.math, Some(true));
        assert_eq!(site.lightbox, Some(true));
        assert_eq!(site.copy_code, Some(true));
        assert_eq!(site.integrity, Some(false));
        assert_eq!(site.last_updated_date_style.as_deref(), Some("long"));
        assert_eq!(site.last_updated_time_style.as_deref(), Some("short"));
        assert_eq!(site.last_updated_locale.as_deref(), Some("zh-CN"));
        assert_eq!(site.home, "# 首页\n");
        // An entry without a link is dropped, not defaulted.
        assert_eq!(site.nav_extra.len(), 1);
        assert_eq!(
            site.nav_extra.first().map(|item| item.text.as_str()),
            Some("社区")
        );
        // A social link without a label keeps an empty label.
        let links = site.social_links.expect("social links");
        assert_eq!(links.first().map(|link| link.label.as_str()), Some(""));
        let footer = site.footer.expect("footer");
        assert_eq!(footer.message.as_deref(), Some("页脚"));
        assert_eq!(footer.copyright.as_deref(), Some("© 2026"));
        assert_eq!(footer.logo.as_deref(), Some("footer-logo.svg"));
        assert_eq!(footer.logo_alt.as_deref(), Some("页脚标志"));
    }

    #[test]
    fn legacy_flat_layout_is_still_accepted() {
        let text = r#"
title = "站点"
site_title = "社区"
logo = "brand.svg"
logo_width = 48
pagefind = true
last_updated_date_style = "medium"

[[social_links]]
icon = "github"
link = "https://github.com/example"
label = "GitHub"
"#;
        let site = parse_site_config(text, "theme.toml").expect("site");
        assert_eq!(site.site_title.as_deref(), Some("社区"));
        assert_eq!(site.logo.as_deref(), Some("brand.svg"));
        assert_eq!(site.logo_width, Some(48.0));
        assert_eq!(site.pagefind, Some(true));
        assert_eq!(site.last_updated_date_style.as_deref(), Some("medium"));
        assert_eq!(
            site.social_links
                .expect("links")
                .first()
                .map(|link| link.icon.as_str()),
            Some("github")
        );
    }

    #[test]
    fn extra_overrides_the_flat_layout() {
        let text = "logo = \"old.svg\"\n[extra]\nlogo = \"new.svg\"\n";
        let site = parse_site_config(text, "theme.toml").expect("site");
        assert_eq!(site.logo.as_deref(), Some("new.svg"));
    }

    #[test]
    fn keeps_unknown_extra_keys_and_nested_tables_for_passthrough() {
        let text = r#"
title = "站点"
outline_strip_numbering = false

[extra]
font_preload = ["fonts/x.woff2"]
sidebar_offset = "content"

[extra.i18n.zh-CN]
outline_label = "本页"
"#;
        let site = parse_site_config(text, "theme.toml").expect("site");
        assert_eq!(
            site.extra.get("sidebar_offset").and_then(TomlValue::as_str),
            Some("content")
        );
        assert_eq!(
            site.extra
                .get("outline_strip_numbering")
                .and_then(TomlValue::as_bool),
            Some(false)
        );
        assert_eq!(
            site.extra
                .get("i18n")
                .and_then(TomlValue::as_table)
                .and_then(|table| table.get("zh-CN"))
                .and_then(TomlValue::as_table)
                .and_then(|table| table.get("outline_label"))
                .and_then(TomlValue::as_str),
            Some("本页")
        );
    }

    #[test]
    fn parses_and_validates_zola_overrides() {
        let text = r#"
[zola]
minify_html = true
feed_limit = 50
generate_sitemap = true
skip_content_templating = ["**/*.md", "**/feed*"]
[zola.markdown.highlighting]
light_theme = "github-light-high-contrast"
"#;
        let site = parse_site_config(text, "site.toml").expect("zola");
        assert_eq!(
            site.zola.get("minify_html").and_then(TomlValue::as_bool),
            Some(true)
        );
        assert_eq!(
            site.zola.get("feed_limit").and_then(TomlValue::as_integer),
            Some(50)
        );
        assert_eq!(
            site.zola
                .get("markdown")
                .and_then(TomlValue::as_table)
                .and_then(|table| table.get("highlighting"))
                .and_then(TomlValue::as_table)
                .and_then(|table| table.get("light_theme"))
                .and_then(TomlValue::as_str),
            Some("github-light-high-contrast")
        );
        for text in [
            "[zola]\nbase_url = \"https://example.com\"\n",
            "[zola]\ntheme = \"x\"\n",
            "[zola]\ntitle = \"x\"\n",
            "[zola]\ndescription = \"x\"\n",
            "[zola]\ndefault_language = \"en\"\n",
            "[zola]\nextra = {}\n",
            "[zola]\nauthor = \"\"\n",
            "[zola]\nauthor = \"a\\u0001b\"\n",
            "[zola]\nminify_html = \"yes\"\n",
            "[zola]\nfeed_limit = -1\n",
            "[zola]\nfeed_filenames = [\"../x.xml\"]\n",
            "[zola]\nfeed_filenames = [\"a/b.xml\"]\n",
            "[zola]\nfeed_filenames = [\"\"]\n",
            "[zola]\nfeed_filenames = [\".hidden\"]\n",
            "[zola]\nskip_content_templating = [\"/abs\"]\n",
            "[zola]\nskip_content_templating = [\"../x\"]\n",
            "[zola]\nskip_content_templating = [\"a\\\\b\"]\n",
            "[zola.markdown]\ninsert_anchor_links = \"a\\u0001b\"\n",
            "[zola]\nunknown_option = true\n",
            "[zola.markdown]\nunknown_option = true\n",
        ] {
            assert!(
                parse_site_config(text, "site.toml").is_err(),
                "expected rejection for {text:?}"
            );
        }
    }

    #[test]
    fn zola_config_whitelist_matches_zola_023_fields() {
        // Positive: every documented field, matching LibreBSD's site.json.
        let text = r#"
[zola]
minify_html = true
generate_sitemap = true
skip_content_templating = ["**/*.md"]
[zola.slugify]
paths = "safe"
taxonomies = "on"
anchors = "on"
paths_keep_dates = false
[zola.markdown]
insert_anchor_links = "right"
render_emoji = false
external_links_class = "external"
external_links_target_blank = true
external_links_no_follow = false
external_links_no_referrer = true
external_links_external = false
smart_punctuation = true
definition_list = true
bottom_footnotes = true
lazy_async_image = false
github_alerts = true
[zola.markdown.highlighting]
light_theme = "github-light-high-contrast"
dark_theme = "github-dark-high-contrast"
error_on_missing_language = false
data_attr_position = "pre"
style = "inline"
add_color_scheme = true
extra_grammars = ["grammars/x.sublime-syntax"]
extra_themes = ["themes/x.tmTheme"]
[zola.link_checker]
internal_level = "error"
external_level = "warn"
skip_prefixes = ["https://example.com"]
skip_anchor_prefixes = ["https://example.com"]
ignored_files = ["**/*.md"]
[zola.search]
include_title = true
include_content = true
truncate_content_length = 100
include_description = true
include_date = true
include_path = true
index_format = "fuse_json"
"#;
        parse_site_config(text, "site.toml").expect("full zola config accepted");

        // A single highlight theme is valid on its own.
        parse_site_config(
            "[zola.markdown.highlighting]\ntheme = \"github-dark\"\n",
            "site.toml",
        )
        .expect("single highlight theme accepted");

        for bad in [
            // Fields that do not exist in Zola 0.23.6 `Markdown`.
            "[zola.markdown]\ndefinition_lists = true\n",
            "[zola.markdown]\nemoji = true\n",
            "[zola.markdown]\nstrikethrough = true\n",
            "[zola.markdown]\nfootnotes = true\n",
            "[zola.markdown]\nrender_emoji = \"yes\"\n",
            "[zola.markdown]\nexternal_links_class = 3\n",
            "[zola.markdown]\ninsert_anchor_links = \"top\"\n",
            // Highlighting: unknown key, wrong type, bad enum, mutual exclusion.
            "[zola.markdown.highlighting]\nunknown = true\n",
            "[zola.markdown.highlighting]\nstyle = \"fancy\"\n",
            "[zola.markdown.highlighting]\ndata_attr_position = \"line\"\n",
            "[zola.markdown.highlighting]\nadd_color_scheme = \"true\"\n",
            "[zola.markdown.highlighting]\ntheme = \"github-dark\"\nlight_theme = \"github-light\"\n",
            "[zola.markdown.highlighting]\ntheme = \"github-dark\"\ndark_theme = \"github-dark\"\n",
            "[zola.markdown.highlighting]\ntheme = \"\"\n",
            "[zola.markdown.highlighting]\nextra_grammars = \"x\"\n",
            // Slugify / link_checker / search enum and type checks.
            "[zola.slugify]\npaths = \"strict\"\n",
            "[zola.slugify]\npaths_keep_dates = \"no\"\n",
            "[zola.slugify]\nunknown = \"on\"\n",
            "[zola.link_checker]\ninternal_level = \"warning\"\n",
            "[zola.link_checker]\nexternal_level = \"off\"\n",
            "[zola.link_checker]\nskip_prefixes = [1]\n",
            "[zola.link_checker]\nunknown = []\n",
            "[zola.search]\ninclude_title = \"yes\"\n",
            "[zola.search]\ntruncate_content_length = -1\n",
            "[zola.search]\nindex_format = \"json\"\n",
            "[zola.search]\nunknown = true\n",
        ] {
            assert!(
                parse_site_config(bad, "site.toml").is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn reads_theme_name_from_theme_toml() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            theme_name(dir.path()).expect("default theme name"),
            "zola-vitepress-theme"
        );
        std::fs::write(
            dir.path().join("theme.toml"),
            "name = \"my-theme\"\nother = true\n",
        )
        .expect("write");
        assert_eq!(theme_name(dir.path()).expect("theme name"), "my-theme");
        std::fs::write(dir.path().join("theme.toml"), "name = \"\"\n").expect("write");
        assert_eq!(
            theme_name(dir.path()).expect("empty name fallback"),
            "zola-vitepress-theme"
        );
        for bad in ["../escape", "a/b", "..", ".", "bad:name", "spa ce"] {
            std::fs::write(dir.path().join("theme.toml"), format!("name = \"{bad}\"\n"))
                .expect("write");
            assert!(
                theme_name(dir.path()).is_err(),
                "expected rejection for theme name {bad:?}"
            );
        }
    }

    #[test]
    fn blank_footer_texts_disable_the_table() {
        let site = parse_site_config("[footer]\nmessage = \"   \"\n", "theme.toml").expect("site");
        assert!(site.footer.is_none());
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        let site = parse_site_config("", "theme.toml").expect("site");
        assert_eq!(site.title, SiteConfig::default().title);
        assert_eq!(site.analytics_google, "");
        assert_eq!(site.home, "");
        assert!(site.social_links.is_none());
        assert!(site.pagefind.is_none());
    }

    #[test]
    fn rejects_control_characters_in_single_line_values() {
        for text in [
            "title = \"a\\u0000b\"",
            "description = \"a\\bb\"",
            "site_title = \"a\\u007fb\"",
            "logo = \"a\\tb\"",
            "last_updated_locale = \"zh\\u0007CN\"",
            "[extra]\nunknown_option = \"a\\u0085b\"",
            "[extra.i18n.zh-CN]\noutline_label = \"a\\u0001b\"",
            "[footer]\nlogo = \"a\\u0085b\"",
        ] {
            assert!(
                parse_site_config(text, "theme.toml").is_err(),
                "expected rejection for {text:?}"
            );
        }
        // Multi-line home text keeps newlines and tabs.
        let site = parse_site_config("home = \"# 标题\\n\\n正文\\t\\n\"", "theme.toml")
            .expect("multi-line home");
        assert_eq!(site.home, "# 标题\n\n正文\t\n");
    }

    #[test]
    fn rejects_unsafe_links() {
        for (key, value) in [
            ("logo_link", "javascript:alert(1)"),
            ("logo_link", "java\tscript:alert(1)"),
            ("logo_link", "data:text/html,x"),
            ("feed_url", "mailto:a@example.com"),
            ("og_image", "javascript:alert(1)"),
            ("favicon", "data:image/svg+xml,x"),
        ] {
            let text = format!("[extra]\n{key} = \"{value}\"\n");
            assert!(
                parse_site_config(&text, "theme.toml").is_err(),
                "expected rejection for {key} = {value:?}"
            );
        }
        let nav = parse_site_config(
            "[[nav_extra]]\ntext = \"x\"\nlink = \"javascript:alert(1)\"\n",
            "theme.toml",
        );
        assert!(nav.is_err());
        let social = parse_site_config(
            "[[social_links]]\nicon = \"rss\"\nlink = \"vbscript:x\"\n",
            "theme.toml",
        );
        assert!(social.is_err());
    }

    #[test]
    fn accepts_relative_and_safe_scheme_links() {
        let safe_links = [
            "https://example.com/x",
            "http://example.com/x",
            "//cdn.example.com/x.js",
            "/feed.rss",
            "brand/logo.svg",
            "mailto:a@example.com",
            "tel:+123",
            "@/guide/_index.md",
        ];
        for value in safe_links {
            let text = format!("[[nav_extra]]\ntext = \"x\"\nlink = \"{value}\"\n");
            assert!(
                parse_site_config(&text, "theme.toml").is_ok(),
                "expected acceptance for {value:?}"
            );
        }
        for value in ["https://example.com/x", "//cdn.example.com/x", "/x.svg"] {
            let text = format!("[extra]\nfeed_url = \"{value}\"\n");
            assert!(
                parse_site_config(&text, "theme.toml").is_ok(),
                "expected acceptance for feed_url {value:?}"
            );
        }
    }

    #[test]
    fn rejects_unsafe_asset_paths() {
        for value in [
            "../secret",
            "a/../b",
            "/absolute",
            "a\\\\b",
            "C:\\\\x",
            "http://x/y",
        ] {
            let text = format!("[extra]\nlogo = \"{value}\"\n");
            assert!(
                parse_site_config(&text, "theme.toml").is_err(),
                "expected rejection for logo {value:?}"
            );
        }
        let custom = parse_site_config("[extra]\ncustom_css = \"../x.css\"\n", "theme.toml");
        assert!(custom.is_err());
        let footer_logo = parse_site_config("[footer]\nlogo = \"../x.svg\"\n", "theme.toml");
        assert!(footer_logo.is_err());
    }

    #[test]
    fn validates_outline_level_and_date_styles() {
        for value in ["\"deep\"", "2", "6", "[2, 5]", "false"] {
            let text = format!("[extra]\noutline_level = {value}\n");
            assert!(
                parse_site_config(&text, "theme.toml").is_ok(),
                "expected acceptance for outline_level = {value}"
            );
        }
        for value in [
            "\"2\"", "\"6\"", "\"1\"", "\"7\"", "1", "7", "[5, 2]", "[2]", "\"x\"", "true",
        ] {
            let text = format!("[extra]\noutline_level = {value}\n");
            assert!(
                parse_site_config(&text, "theme.toml").is_err(),
                "expected rejection for outline_level = {value}"
            );
        }
        for value in ["full", "long", "medium", "short", "none", "relative"] {
            let text = format!("[extra]\nlast_updated_date_style = \"{value}\"\n");
            assert!(parse_site_config(&text, "theme.toml").is_ok());
        }
        assert!(
            parse_site_config(
                "[extra]\nlast_updated_date_style = \"tiny\"\n",
                "theme.toml"
            )
            .is_err()
        );
        assert!(
            parse_site_config(
                "[extra]\nlast_updated_time_style = \"relative\"\n",
                "theme.toml"
            )
            .is_err()
        );
        assert!(
            parse_site_config("[extra]\nlast_updated_locale = \"zh CN\"\n", "theme.toml").is_err()
        );
    }

    #[test]
    fn rejects_wrong_types() {
        for text in [
            "title = 1",
            "[extra]\npagefind = \"yes\"",
            "[extra]\nlogo_width = \"32\"",
            "[extra]\nsocial_links = \"rss\"",
            "footer = \"none\"",
            "[[social_links]]\nicon = \"<svg>\"\nlink = \"/\"\n",
            "[[social_links]]\nicon = \"rss\"\nlink = \"/\"\nlabel = 1\n",
        ] {
            assert!(
                parse_site_config(text, "theme.toml").is_err(),
                "expected rejection for {text:?}"
            );
        }
    }

    #[test]
    fn parses_not_found_and_rejects_unsafe_links() {
        let site = parse_site_config(
            "[extra]\nnot_found = { code = \"404\", quote = \"哎呀\", link = \"\", link_label = \"返回首页\" }\n",
            "site.toml",
        )
        .expect("site");
        assert_eq!(
            site.not_found,
            Some(NotFound {
                code: Some("404".to_string()),
                quote: Some("哎呀".to_string()),
                link: Some(String::new()),
                link_label: Some("返回首页".to_string()),
                ..NotFound::default()
            })
        );
        let bad = parse_site_config(
            "[extra]\nnot_found = { link = \"javascript:alert(1)\" }\n",
            "site.toml",
        );
        assert!(bad.is_err());
        let wrong = parse_site_config("[extra]\nnot_found = \"404\"\n", "site.toml");
        assert!(wrong.is_err());
    }

    #[test]
    fn formats_numbers_like_javascript() {
        assert_eq!(format_js_number(32.0), "32");
        assert_eq!(format_js_number(0.0), "0");
        assert_eq!(format_js_number(32.5), "32.5");
    }

    #[test]
    fn rejects_broken_toml() {
        assert!(parse_site_config("title = ", "theme.toml").is_err());
    }

    #[test]
    fn preset_site_title_is_optional() {
        assert_eq!(preset_site_title(None), "");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("preset.json");
        std::fs::write(&path, r#"{"site_title":"FreeBSD 中文社区"}"#).expect("write");
        assert_eq!(preset_site_title(Some(&path)), "FreeBSD 中文社区");
        let missing = dir.path().join("missing.json");
        assert_eq!(preset_site_title(Some(&missing)), "");
    }

    #[test]
    fn extra_nested_and_zvt_types_are_checked_against_theme_defaults() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("theme.toml"),
            "[extra]\nlogo = \"logo.svg\"\ncopy_code = true\n[extra.i18n]\nx = true\n",
        )
        .expect("theme.toml");
        let bad_flat = dir.path().join("bad-flat.toml");
        std::fs::write(&bad_flat, "[extra.i18n]\nx = \"not-bool\"\n").expect("write");
        assert!(load_site_config_for_theme(Some(&bad_flat), dir.path()).is_err());

        let bad_zvt = dir.path().join("bad-zvt.toml");
        std::fs::write(&bad_zvt, "[extra.zvt]\nlogo = { text = \"x\" }\n").expect("write");
        assert!(load_site_config_for_theme(Some(&bad_zvt), dir.path()).is_err());

        let good_zvt = dir.path().join("good-zvt.toml");
        std::fs::write(&good_zvt, "[extra.zvt]\ncopy_code = false\n").expect("write");
        assert!(load_site_config_for_theme(Some(&good_zvt), dir.path()).is_ok());
    }

    #[test]
    fn feed_filenames_reject_non_xml_extension() {
        let err = parse_site_config("[zola]\nfeed_filenames = [\"feed.rss\"]\n", "site.toml");
        assert!(err.is_err());
        let ok = parse_site_config(
            "[zola]\nfeed_filenames = [\"rss.xml\", \"atom.xml\", \"feed.json\"]\n",
            "site.toml",
        );
        assert!(ok.is_ok());
    }

    #[test]
    fn zola_author_is_accepted_when_non_empty() {
        let site = parse_site_config("[zola]\nauthor = \"FreeBSD 中文社区\"\n", "site.toml")
            .expect("author accepted");
        assert_eq!(
            site.zola.get("author").and_then(TomlValue::as_str),
            Some("FreeBSD 中文社区")
        );
    }
}
