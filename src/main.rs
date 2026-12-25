mod config_patch;
use config_patch::{parse_fallbacks, patch_config, write_atomic};
use config_patch::FallbackEntry as FallbackEntry;
use eframe::egui;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Base dirs resolved from the Windows environment (no hardcoded user paths).
/// Falls back to `%USERPROFILE%\AppData\Local` / `...\Roaming` if the
/// dedicated variables are missing.
fn local_appdata() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| userprofile().join("AppData").join("Local"))
}

fn roaming_appdata() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| userprofile().join("AppData").join("Roaming"))
}

fn userprofile() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn state_db_path() -> PathBuf {
    local_appdata().join("hermes").join("state.db")
}

fn router_db_path() -> PathBuf {
    roaming_appdata().join("9router").join("db").join("data.sqlite")
}

fn config_yaml_path() -> PathBuf {
    local_appdata().join("hermes").join("config.yaml")
}

fn agent_log_path() -> PathBuf {
    local_appdata().join("hermes").join("logs").join("agent.log")
}

/// 9router gateway endpoint (loopback only, overridable via env).
fn models_url() -> String {
    std::env::var("ROUTER_MODELS_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:20128/v1/models".to_string())
}

/// Windows system font directory.
fn windows_fonts_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

fn font_ui_path() -> PathBuf {
    windows_fonts_dir().join("segoeui.ttf")
}

fn font_mono_path() -> PathBuf {
    windows_fonts_dir().join("consola.ttf")
}

const SCALE_MIN: f32 = 0.85;
const SCALE_MAX: f32 = 1.50;

#[derive(Debug, Clone, Default)]
struct ModelUsage {
    model: String,
    provider: String,
    input: i64,
    output: i64,
    cache_read: i64,
}

#[derive(Debug, Clone, Default)]
struct UsageRow {
    id: i64,
    timestamp: String,
    provider: String,
    model: String,
    endpoint: String,
    prompt_tokens: i64,
    completion_tokens: i64,
    status: String,
}

#[derive(Debug, Clone, Default)]
struct Snapshot {
    models: Vec<ModelUsage>,
    total_input: i64,
    total_output: i64,
    total_cache: i64,
    cache_hit_pct: f64,
    history: Vec<UsageRow>,
    fallbacks: Vec<FallbackEntry>,
    log_lines: Vec<String>,
    gateway_up: bool,
    gateway_count: usize,
    gateway_models: Vec<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct ConfigYaml {
    #[serde(default)]
    fallback_providers: Vec<serde_yaml::Value>,
}

fn open_ro(path: &str) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
}

fn read_state_db() -> Result<(Vec<ModelUsage>, i64, i64, i64, f64), String> {
    let conn = open_ro(state_db_path().to_str().unwrap_or_default()).map_err(|e| format!("state.db: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT model, billing_provider, COALESCE(SUM(input_tokens),0), \
             COALESCE(SUM(output_tokens),0), COALESCE(SUM(cache_read_tokens),0) \
             FROM session_model_usage GROUP BY model, billing_provider \
             ORDER BY SUM(input_tokens) DESC",
        )
        .map_err(|e| format!("state.db query: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ModelUsage {
                model: r.get(0)?,
                provider: r.get(1)?,
                input: r.get(2)?,
                output: r.get(3)?,
                cache_read: r.get(4)?,
            })
        })
        .map_err(|e| format!("state.db map: {e}"))?;
    let mut models = Vec::new();
    for m in rows.flatten() {
        models.push(m);
    }
    let total_input: i64 = models.iter().map(|m| m.input).sum();
    let total_output: i64 = models.iter().map(|m| m.output).sum();
    let total_cache: i64 = models.iter().map(|m| m.cache_read).sum();
    let denom = total_input + total_cache;
    let pct = if denom > 0 {
        total_cache as f64 / denom as f64 * 100.0
    } else {
        0.0
    };
    Ok((models, total_input, total_output, total_cache, pct))
}

fn read_router_db() -> Result<Vec<UsageRow>, String> {
    let conn = open_ro(router_db_path().to_str().unwrap_or_default()).map_err(|e| format!("data.sqlite: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT id, timestamp, provider, model, endpoint, promptTokens, \
             completionTokens, status FROM usageHistory ORDER BY id DESC LIMIT 50",
        )
        .map_err(|e| format!("usageHistory query: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(UsageRow {
                id: r.get(0)?,
                timestamp: r.get(1)?,
                provider: r.get(2)?,
                model: r.get(3)?,
                endpoint: r.get(4)?,
                prompt_tokens: r.get(5)?,
                completion_tokens: r.get(6)?,
                status: r.get(7)?,
            })
        })
        .map_err(|e| format!("usageHistory map: {e}"))?;
    Ok(rows.flatten().collect())
}

fn read_fallbacks() -> Result<Vec<FallbackEntry>, String> {
    let text = std::fs::read_to_string(config_yaml_path()).map_err(|e| format!("config.yaml: {e}"))?;
    // Struct-level parse only to confirm the file is valid YAML.
    let _cfg: ConfigYaml = serde_yaml::from_str(&text).map_err(|e| format!("yaml: {e}"))?;
    Ok(parse_fallbacks(&text))
}

fn read_log_tail() -> Vec<String> {
    match std::fs::read_to_string(agent_log_path()) {
        Ok(text) => {
            let all: Vec<&str> = text.lines().collect();
            let start = all.len().saturating_sub(200);
            all[start..].iter().map(|s| s.to_string()).collect()
        }
        Err(_) => vec!["(agent.log tidak terbaca)".to_string()],
    }
}

fn fetch_gateway() -> (bool, Vec<String>) {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(2))
        .build();
    match agent.get(&models_url()).call() {
        Ok(resp) => match resp.into_json::<serde_json::Value>() {
            Ok(v) => {
                let ids: Vec<String> = v
                    .get("data")
                    .and_then(|d| d.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                (true, ids)
            }
            Err(_) => (true, Vec::new()),
        },
        Err(_) => (false, Vec::new()),
    }
}

fn load_snapshot() -> Snapshot {
    let mut snap = Snapshot::default();
    let mut errors = Vec::new();
    match read_state_db() {
        Ok((m, i, o, c, p)) => {
            snap.models = m;
            snap.total_input = i;
            snap.total_output = o;
            snap.total_cache = c;
            snap.cache_hit_pct = p;
        }
        Err(e) => errors.push(e),
    }
    match read_router_db() {
        Ok(h) => snap.history = h,
        Err(e) => errors.push(e),
    }
    match read_fallbacks() {
        Ok(f) => snap.fallbacks = f,
        Err(e) => errors.push(e),
    }
    snap.log_lines = read_log_tail();
    let (up, ids) = fetch_gateway();
    snap.gateway_up = up;
    snap.gateway_count = ids.len();
    snap.gateway_models = ids;
    if !errors.is_empty() {
        snap.error = Some(errors.join("; "));
    }
    snap
}

#[derive(Clone, Copy, PartialEq)]
enum LogFilter {
    All,
    Error,
    Fallback,
}

#[derive(Clone, Copy, PartialEq)]
enum AddMode {
    Dropdown,
    Manual,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Overview,
    FallbackEditor,
    LiveLog,
}

/// Single source of truth for the current theme palette.
#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    canvas: egui::Color32,
    card: egui::Color32,
    border: egui::Color32,
    text: egui::Color32,
    dim: egui::Color32,
    accent: egui::Color32,
    ok: egui::Color32,
    err: egui::Color32,
    track: egui::Color32,
    hover: egui::Color32,
    // Semantic destructive button colors (IMK)
    danger_bg: egui::Color32,
    danger_text: egui::Color32,
    danger_border: egui::Color32,
}

const ACCENT: egui::Color32 = egui::Color32::from_rgb(10, 102, 255); // #0A66FF
const SUCCESS: egui::Color32 = egui::Color32::from_rgb(22, 163, 74); // #16A34A
const ERROR: egui::Color32 = egui::Color32::from_rgb(239, 68, 68); // #EF4444

fn light_palette() -> Palette {
    Palette {
        dark: false,
        canvas: egui::Color32::from_rgb(243, 244, 246), // #F3F4F6
        card: egui::Color32::from_rgb(255, 255, 255),   // #FFFFFF
        border: egui::Color32::from_rgb(229, 231, 235), // #E5E7EB
        text: egui::Color32::from_rgb(17, 24, 39),      // #111827
        dim: egui::Color32::from_rgb(107, 114, 128),    // #6B7280
        accent: ACCENT,
        ok: SUCCESS,
        err: ERROR,
        track: egui::Color32::from_rgb(229, 231, 235),
        hover: egui::Color32::from_rgb(243, 244, 246),
        danger_bg: egui::Color32::from_rgb(254, 226, 226),    // #FEE2E2
        danger_text: egui::Color32::from_rgb(220, 38, 38),   // #DC2626
        danger_border: egui::Color32::from_rgb(252, 165, 165), // #FCA5A5
    }
}

fn dark_palette() -> Palette {
    Palette {
        dark: true,
        canvas: egui::Color32::from_rgb(15, 17, 21),   // #0F1115
        card: egui::Color32::from_rgb(24, 27, 34),     // #181B22
        border: egui::Color32::from_rgb(38, 42, 52),   // #262A34
        text: egui::Color32::from_rgb(243, 244, 246),
        dim: egui::Color32::from_rgb(148, 155, 168),
        accent: ACCENT,
        ok: SUCCESS,
        err: ERROR,
        track: egui::Color32::from_rgb(38, 42, 52),
        hover: egui::Color32::from_rgb(32, 36, 45),
        danger_bg: egui::Color32::from_rgb(59, 26, 31),      // #3B1A1F
        danger_text: egui::Color32::from_rgb(248, 113, 113), // #F87171
        danger_border: egui::Color32::from_rgb(127, 29, 29), // #7F1D1D
    }
}

impl Palette {
    fn of(dark: bool) -> Self {
        if dark { dark_palette() } else { light_palette() }
    }
}

fn apply_style(ctx: &egui::Context, p: Palette) {
    let mut v = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.canvas;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card;
    v.faint_bg_color = p.hover;
    v.override_text_color = Some(p.text);
    v.widgets.noninteractive.bg_fill = p.card;
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, p.border);
    v.widgets.inactive.bg_fill = p.card;
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, p.dim);
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, p.border);
    v.widgets.hovered.bg_fill = p.hover;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    v.widgets.active.bg_fill = p.hover;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, p.accent);
    ctx.set_visuals(v);
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(font_ui_path()) {
        fonts
            .font_data
            .insert("SegoeUI".into(), egui::FontData::from_owned(bytes));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "SegoeUI".into());
    }
    if let Ok(bytes) = std::fs::read(font_mono_path()) {
        fonts
            .font_data
            .insert("Consolas".into(), egui::FontData::from_owned(bytes));
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "Consolas".into());
    }
    ctx.set_fonts(fonts);
}

struct App {
    snap: Snapshot,
    rx: mpsc::Receiver<Snapshot>,
    tx: mpsc::Sender<Snapshot>,
    loading: bool,
    last_refresh: std::time::Instant,
    auto_refresh: bool,
    log_filter: LogFilter,
    tab: Tab,
    dark: bool,
    scale: f32,

    // Fallback editor state
    edit_fallbacks: Vec<FallbackEntry>,
    dirty: bool,
    add_mode: AddMode,
    add_model: String,
    add_filter: String,
    save_status: Option<String>,
    save_is_error: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            snap: Snapshot::default(),
            rx,
            tx,
            loading: false,
            last_refresh: std::time::Instant::now() - Duration::from_secs(10),
            auto_refresh: true,
            log_filter: LogFilter::All,
            tab: Tab::Overview,
            dark: false,
            scale: 1.0,
            edit_fallbacks: Vec::new(),
            dirty: false,
            add_mode: AddMode::Dropdown,
            add_model: String::new(),
            add_filter: String::new(),
            save_status: None,
            save_is_error: false,
        };
        apply_style(&cc.egui_ctx, Palette::of(app.dark));
        cc.egui_ctx.set_pixels_per_point(app.scale);
        app.start_refresh();
        app
    }

    fn start_refresh(&mut self) {
        if self.loading {
            return;
        }
        self.loading = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(load_snapshot());
        });
    }

    fn drain(&mut self, ctx: &egui::Context) {
        while let Ok(s) = self.rx.try_recv() {
            // Do not clobber pending edits: only absorb disk fallbacks when clean.
            if !self.dirty {
                self.edit_fallbacks = s.fallbacks.clone();
            }
            self.snap = s;
            self.loading = false;
            self.last_refresh = std::time::Instant::now();
        }
        if self.auto_refresh && self.last_refresh.elapsed() >= Duration::from_secs(5) {
            self.start_refresh();
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn reload_from_disk(&mut self) {
        match read_fallbacks() {
            Ok(f) => {
                self.edit_fallbacks = f;
                self.dirty = false;
                self.save_status = Some("Reloaded from disk.".to_string());
                self.save_is_error = false;
            }
            Err(e) => {
                self.save_status = Some(format!("Reload gagal: {e}"));
                self.save_is_error = true;
            }
        }
    }

    fn save_changes(&mut self) {
        let path = config_yaml_path();
        match std::fs::read_to_string(&path) {
            Ok(original) => match patch_config(&original, &self.edit_fallbacks) {
                Ok(new_text) => match write_atomic(&path, &new_text) {
                    Ok(()) => {
                        self.dirty = false;
                        self.snap.fallbacks = self.edit_fallbacks.clone();
                        self.save_status = Some(
                            "Tersimpan + backup dibuat. Ketik /new di Hermes agar sesi aktif memakai urutan baru."
                                .to_string(),
                        );
                        self.save_is_error = false;
                    }
                    Err(e) => {
                        self.save_status = Some(format!("Simpan gagal: {e}"));
                        self.save_is_error = true;
                    }
                },
                Err(e) => {
                    self.save_status = Some(format!("Validasi YAML gagal: {e}"));
                    self.save_is_error = true;
                }
            },
            Err(e) => {
                self.save_status = Some(format!("Baca config.yaml gagal: {e}"));
                self.save_is_error = true;
            }
        }
    }
}

fn fmt_big(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Shorten a provider UUID like `openai-compatible-chat-<uuid>` -> last 8 chars,
/// keeping the prefix kind if present.
fn short_provider(p: &str) -> String {
    if p.len() <= 16 {
        return p.to_string();
    }
    let tail: String = p.chars().rev().take(8).collect::<String>().chars().rev().collect();
    if p.starts_with("openai-compatible-chat-") {
        format!("openai-chat…{tail}")
    } else if p.starts_with("openai-compatible") {
        format!("openai-compat…{tail}")
    } else {
        format!("…{tail}")
    }
}

/// Very short provider alias for narrow table cells (6-8 chars + tooltip full).
fn provider_alias(p: &str) -> String {
    let chars: Vec<char> = p.chars().collect();
    if chars.len() <= 8 {
        p.to_string()
    } else {
        format!("…{}", chars[chars.len() - 7..].iter().collect::<String>())
    }
}

/// trim long model ids for table display (full id via tooltip)
fn short_model(m: &str) -> String {
    if m.chars().count() <= 26 {
        m.to_string()
    } else {
        let tail: String = m.chars().rev().take(22).collect::<String>().chars().rev().collect();
        format!("…{tail}")
    }
}

/// "2026-12-25T16:03:00.441Z" -> "12-25 16:03:00"
fn short_ts(ts: &str) -> String {
    if ts.len() >= 19 {
        format!("{} {}", &ts[5..10], &ts[11..19])
    } else {
        ts.to_string()
    }
}

/// Port of a base_url, or "" when absent/unparsable.
fn port_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split('/').next().unwrap_or("");
    match host.rsplit_once(':') {
        Some((_, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => p.to_string(),
        _ => String::new(),
    }
}

/// Paint one table cell's text inside a fixed rect, vertically centered,
/// aligned left/right/center, clipped to the rect so it can never spill.
fn paint_cell(
    painter: &egui::Painter,
    rect: egui::Rect,
    txt: &str,
    col: egui::Color32,
    size: f32,
    align: egui::Align,
    strong: bool,
) {
    let _ = strong;
    let galley = painter.layout_no_wrap(txt.to_string(), egui::FontId::proportional(size), col);
    let pos = match align {
        egui::Align::Min => egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        egui::Align::Max => egui::pos2(
            rect.right() - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        ),
        egui::Align::Center => egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
    };
    painter.with_clip_rect(rect).galley(pos, galley, col);
}

/// Roll the whole budget into the stripes? No — just derive the zebra tint from the palette.
fn stripe_of(p: Palette) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(p.text.r(), p.text.g(), p.text.b(), 6)
}

/// Soft bento card.
fn card_frame(p: Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.card)
        .rounding(16.0)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .inner_margin(egui::Margin::same(16.0))
}

fn soft_frame(p: Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.canvas)
        .rounding(12.0)
        .stroke(egui::Stroke::new(1.0_f32, p.border))
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
}

/// Tinted pill label (status / provider / port).
fn badge(ui: &mut egui::Ui, text: &str, tint: egui::Color32) {
    let fill = egui::Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 28);
    egui::Frame::none()
        .fill(fill)
        .rounding(8.0)
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).color(tint).strong());
        });
}

/// Clickable pill button. `accent` paints the blue CTA; `danger` the soft red CTA;
/// `enabled = false` greys it out and swallows clicks (IMK error prevention).
fn pill_button_ex(
    ui: &mut egui::Ui,
    label: &str,
    p: Palette,
    accent: bool,
    danger: bool,
    enabled: bool,
) -> bool {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(12.0),
        p.text,
    );
    let size = egui::vec2(galley.size().x + 22.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let (bg, border, col) = if !enabled {
        (
            p.card,
            Some(p.border),
            egui::Color32::from_rgba_unmultiplied(
                p.dim.r(),
                p.dim.g(),
                p.dim.b(),
                110,
            ),
        )
    } else if accent {
        (ACCENT, None, egui::Color32::WHITE)
    } else if danger {
        (p.danger_bg, Some(p.danger_border), p.danger_text)
    } else if resp.hovered() {
        (p.hover, Some(p.border), p.text)
    } else {
        (p.card, Some(p.border), p.text)
    };
    ui.painter().rect_filled(rect, 14.0, bg);
    if let Some(b) = border {
        ui.painter().rect_stroke(rect, 14.0, egui::Stroke::new(1.0_f32, b));
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, col);
    if enabled && resp.clicked() {
        return true;
    }
    false
}

fn pill_button(ui: &mut egui::Ui, label: &str, p: Palette, accent: bool) -> bool {
    pill_button_ex(ui, label, p, accent, false, true)
}

fn pill_danger(ui: &mut egui::Ui, label: &str, p: Palette) -> bool {
    pill_button_ex(ui, label, p, false, true, true)
}

fn pill_tab(ui: &mut egui::Ui, label: &str, active: bool, p: Palette) -> bool {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(13.0),
        p.text,
    );
    let size = egui::vec2(galley.size().x + 28.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if active {
        ui.painter().rect_filled(rect, 15.0, p.accent);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 15.0, p.hover);
    }
    let col = if active { egui::Color32::WHITE } else { p.dim };
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, col);
    resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn kpi_card(
    ui: &mut egui::Ui,
    p: Palette,
    title: &str,
    value: String,
    sub: &str,
    badge_text: &str,
    badge_tint: egui::Color32,
    pct: Option<f32>,
    width: f32,
    height: f32,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            card_frame(p).show(ui, |ui| {
                ui.set_width((width - 34.0).max(60.0));
                ui.set_min_height((height - 34.0).max(40.0));
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(title).size(12.0).color(p.dim));
                    ui.label(egui::RichText::new(value).size(28.0).strong().color(p.text));
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        badge(ui, badge_text, badge_tint);
                        ui.label(egui::RichText::new(sub).size(11.0).color(p.dim));
                    });
                    if let Some(pc) = pct {
                        ui.add_space(6.0);
                        let w = ui.available_width();
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(w, 6.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 3.0, p.track);
                        let mut fill = rect;
                        fill.set_width(rect.width() * (pc.clamp(0.0, 100.0) / 100.0));
                        ui.painter().rect_filled(fill, 3.0, p.accent);
                    }
                });
            });
        },
    );
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain(ctx);
        let s = self.snap.clone();
        let p = Palette::of(self.dark);

        // Flat canvas — no glow, no gradient.
        apply_style(ctx, p);
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(screen, 0.0, p.canvas);

        // ---- top bar ----
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(p.card)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(20.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Agents AI Monitoring")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.add_space(8.0);
                    let (dot_rect, _) =
                        ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    let stcol = if s.gateway_up { p.ok } else { p.err };
                    ui.painter().circle_filled(dot_rect.center(), 4.0, stcol);
                    ui.label(
                        egui::RichText::new(if s.gateway_up { "ONLINE" } else { "OFFLINE" })
                            .size(11.0)
                            .strong()
                            .color(stcol),
                    );
                    badge(ui, &format!("{} models", s.gateway_count), p.accent);
                    ui.label(
                        egui::RichText::new(if self.loading {
                            "loading...".to_string()
                        } else {
                            format!(
                                "updated {:.0}s ago",
                                self.last_refresh.elapsed().as_secs_f64()
                            )
                        })
                        .size(11.0)
                        .color(p.dim),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pill_button(ui, "Refresh", p, false) {
                            self.start_refresh();
                        }
                        // zoom control
                        if pill_button(ui, "+", p, false) {
                            self.scale = (self.scale + 0.05).min(SCALE_MAX);
                        }
                        ui.label(
                            egui::RichText::new(format!("{:.0}%", self.scale * 100.0))
                                .size(12.0)
                                .color(p.dim),
                        );
                        if pill_button(ui, "-", p, false) {
                            self.scale = (self.scale - 0.05).max(SCALE_MIN);
                        }
                        ui.add_space(8.0);
                        // theme toggle
                        let tl = if self.dark { "Dark" } else { "Light" };
                        if pill_button(ui, tl, p, false) {
                            self.dark = !self.dark;
                        }
                    });
                });
            });
        ctx.set_pixels_per_point(self.scale);

        if let Some(err) = &s.error {
            egui::TopBottomPanel::top("err")
                .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(20.0, 6.0)))
                .show(ctx, |ui| {
                    ui.colored_label(p.err, err);
                });
        }

        // ---- tabs ----
        egui::TopBottomPanel::top("tabs")
            .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(20.0, 10.0)))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(p.card)
                    .rounding(17.0)
                    .stroke(egui::Stroke::new(1.0_f32, p.border))
                    .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if pill_tab(ui, "Overview", self.tab == Tab::Overview, p) {
                                self.tab = Tab::Overview;
                            }
                            if pill_tab(ui, "Fallback Editor", self.tab == Tab::FallbackEditor, p) {
                                self.tab = Tab::FallbackEditor;
                            }
                            if pill_tab(ui, "Live Log", self.tab == Tab::LiveLog, p) {
                                self.tab = Tab::LiveLog;
                            }
                        });
                    });
            });

        // ---- content ----
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.canvas)
                    .inner_margin(egui::Margin::symmetric(20.0, 14.0)),
            )
            .show(ctx, |ui| match self.tab {
                Tab::Overview => self.ui_overview(ui, &s, p),
                Tab::FallbackEditor => self.ui_fallback_editor(ui, &s, p),
                Tab::LiveLog => self.ui_live_log(ui, &s, p),
            });
    }
}

impl App {
    fn ui_overview(&mut self, ui: &mut egui::Ui, s: &Snapshot, p: Palette) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // ---- responsive KPI row ----
                let avail = ui.available_width();
                let gap = 12.0;
                let n = 4.0;
                let card_w = ((avail - gap * (n - 1.0)) / n - 2.0).max(150.0);
                ui.spacing_mut().item_spacing = egui::vec2(gap, 0.0);
                ui.horizontal(|ui| {
                    kpi_card(
                        ui,
                        p,
                        "INPUT TOKENS",
                        fmt_big(s.total_input),
                        "total masukan",
                        &format!("{} model", s.models.len()),
                        p.accent,
                        None,
                        card_w,
                        132.0,
                    );
                    kpi_card(
                        ui,
                        p,
                        "OUTPUT TOKENS",
                        fmt_big(s.total_output),
                        "total keluaran",
                        "completion",
                        p.ok,
                        None,
                        card_w,
                        132.0,
                    );
                    kpi_card(
                        ui,
                        p,
                        "CACHE READ",
                        fmt_big(s.total_cache),
                        "token dari cache",
                        "cached",
                        p.accent,
                        None,
                        card_w,
                        132.0,
                    );
                    kpi_card(
                        ui,
                        p,
                        "CACHE HIT %",
                        format!("{:.1}%", s.cache_hit_pct),
                        "efisiensi cache",
                        if s.cache_hit_pct >= 50.0 { "sehat" } else { "rendah" },
                        if s.cache_hit_pct >= 50.0 { p.ok } else { p.err },
                        Some(s.cache_hit_pct as f32),
                        card_w,
                        132.0,
                    );
                });
                ui.add_space(gap);

                // ---- responsive two-column tables, height follows the window ----
                let avail = ui.available_width();
                let gap = 12.0;
                let half = ((avail - gap) / 2.0).max(260.0);
                let card_h = (ui.available_height() - 16.0).max(240.0);
                ui.spacing_mut().item_spacing = egui::vec2(gap, 0.0);
                ui.horizontal_top(|ui| {
                    // LEFT: breakdown per model
                    ui.allocate_ui_with_layout(
                        egui::vec2(half, card_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    egui::RichText::new("Breakdown per Model")
                                        .size(15.0)
                                        .strong()
                                        .color(p.text),
                                );
                                ui.label(
                                    egui::RichText::new("pemakaian token per model")
                                        .size(11.0)
                                        .color(p.dim),
                                );
                                ui.add_space(6.0);
                                let table_w = ui.available_width();
                                let scroll_h = (card_h - 34.0 - 62.0).max(120.0);
                                const ROW_H: f32 = 24.0;
                                egui::ScrollArea::vertical()
                                    .id_source("breakdown_scroll")
                                    .max_height(scroll_h)
                                    .min_scrolled_height(scroll_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_min_width(table_w);
                                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                                        let w_model = table_w * 0.44;
                                        let w_prov = table_w * 0.14;
                                        let w_num = table_w * 0.14;
                                        // header row — same exact widths as data rows
                                        {
                                            let (hdr_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(table_w, ROW_H),
                                                egui::Sense::hover(),
                                            );
                                            let mut x = hdr_rect.left();
                                            let mut cx = |w: f32| {
                                                let r = egui::Rect::from_min_size(
                                                    egui::pos2(x, hdr_rect.top()),
                                                    egui::vec2(w, ROW_H),
                                                );
                                                x += w;
                                                r
                                            };
                                            let r_model = cx(w_model);
                                            let r_prov = cx(w_prov);
                                            let r_in = cx(w_num);
                                            let r_out = cx(w_num);
                                            let r_cache = cx(w_num);
                                            let painter = ui.painter().clone();
                                            {
                                                paint_cell(&painter, r_model, "Model", p.dim, 11.0, egui::Align::Min, true);
                                                paint_cell(&painter, r_prov, "Provider", p.dim, 11.0, egui::Align::Min, true);
                                                paint_cell(&painter, r_in, "In", p.dim, 11.0, egui::Align::Max, true);
                                                paint_cell(&painter, r_out, "Out", p.dim, 11.0, egui::Align::Max, true);
                                                paint_cell(&painter, r_cache, "Cache", p.dim, 11.0, egui::Align::Max, true);
                                            }
                                        }
                                        ui.separator();
                                        for (i, m) in s.models.iter().enumerate() {
                                            let (row_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(table_w, ROW_H),
                                                egui::Sense::hover(),
                                            );
                                            if i % 2 == 1 {
                                                ui.painter().rect_filled(row_rect, 0.0, stripe_of(p));
                                            }
                                            let mut x = row_rect.left();
                                            let mut cx = |w: f32| {
                                                let r = egui::Rect::from_min_size(
                                                    egui::pos2(x, row_rect.top()),
                                                    egui::vec2(w, ROW_H),
                                                );
                                                x += w;
                                                r
                                            };
                                            let r_model = cx(w_model);
                                            let r_prov = cx(w_prov);
                                            let r_in = cx(w_num);
                                            let r_out = cx(w_num);
                                            let r_cache = cx(w_num);
                                            let painter = ui.painter().clone();
                                            {
                                                paint_cell(&painter, r_model, &m.model, p.text, 13.0, egui::Align::Min, false);
                                                paint_cell(&painter, r_prov, &short_provider(&m.provider), p.dim, 12.0, egui::Align::Min, false);
                                                paint_cell(&painter, r_in, &fmt_big(m.input), p.text, 13.0, egui::Align::Max, false);
                                                paint_cell(&painter, r_out, &fmt_big(m.output), p.text, 13.0, egui::Align::Max, false);
                                                paint_cell(&painter, r_cache, &fmt_big(m.cache_read), p.text, 13.0, egui::Align::Max, false);
                                            }
                                        }
                                        if s.models.is_empty() {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new("(belum ada data)")
                                                        .size(12.0)
                                                        .color(p.dim),
                                                );
                                            });
                                        }
                                    });
                            });
                        },
                    );

                    // RIGHT: request history
                    ui.allocate_ui_with_layout(
                        egui::vec2(half, card_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "Riwayat Request 9router ({})",
                                            s.history.len()
                                        ))
                                        .size(15.0)
                                        .strong()
                                        .color(p.text),
                                    )
                                    .truncate(true),
                                );
                                ui.label(
                                    egui::RichText::new("50 request terakhir")
                                        .size(11.0)
                                        .color(p.dim),
                                );
                                ui.add_space(6.0);
                                let table_w = ui.available_width();
                                let scroll_h = (card_h - 34.0 - 62.0).max(120.0);
                                const ROW_H: f32 = 24.0;
                                egui::ScrollArea::both()
                                    .id_source("history_scroll")
                                    .max_height(scroll_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_min_width(table_w);
                                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                                        let w_time = table_w * 0.19;
                                        let w_prov = table_w * 0.15;
                                        let w_model = table_w * 0.40;
                                        let w_num = table_w * 0.10;
                                        let w_st = table_w * 0.06;
                                        // header row — same exact widths as data rows
                                        {
                                            let (hdr_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(table_w, ROW_H),
                                                egui::Sense::hover(),
                                            );
                                            let mut x = hdr_rect.left();
                                            let mut cx = |w: f32| {
                                                let r = egui::Rect::from_min_size(
                                                    egui::pos2(x, hdr_rect.top()),
                                                    egui::vec2(w, ROW_H),
                                                );
                                                x += w;
                                                r
                                            };
                                            let r_time = cx(w_time);
                                            let r_prov = cx(w_prov);
                                            let r_model = cx(w_model);
                                            let r_in = cx(w_num);
                                            let r_out = cx(w_num);
                                            let r_st = cx(w_st);
                                            let painter = ui.painter().clone();
                                            {
                                                paint_cell(&painter, r_time, "Time", p.dim, 11.0, egui::Align::Min, true);
                                                paint_cell(&painter, r_prov, "Provider", p.dim, 11.0, egui::Align::Min, true);
                                                paint_cell(&painter, r_model, "Model", p.dim, 11.0, egui::Align::Min, true);
                                                paint_cell(&painter, r_in, "In", p.dim, 11.0, egui::Align::Max, true);
                                                paint_cell(&painter, r_out, "Out", p.dim, 11.0, egui::Align::Max, true);
                                                paint_cell(&painter, r_st, "St", p.dim, 11.0, egui::Align::Center, true);
                                            }
                                        }
                                        ui.separator();
                                        for (i, r) in s.history.iter().enumerate() {
                                            let (row_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(table_w, ROW_H),
                                                egui::Sense::hover(),
                                            );
                                            if i % 2 == 1 {
                                                ui.painter().rect_filled(row_rect, 0.0, stripe_of(p));
                                            }
                                            let (scol, stxt) = if r.status == "ok" {
                                                (p.ok, "ok".to_string())
                                            } else {
                                                (p.err, r.status.clone())
                                            };
                                            let mut x = row_rect.left();
                                            let mut cx = |w: f32| {
                                                let rr = egui::Rect::from_min_size(
                                                    egui::pos2(x, row_rect.top()),
                                                    egui::vec2(w, ROW_H),
                                                );
                                                x += w;
                                                rr
                                            };
                                            let r_time = cx(w_time);
                                            let r_prov = cx(w_prov);
                                            let r_model = cx(w_model);
                                            let r_in = cx(w_num);
                                            let r_out = cx(w_num);
                                            let r_st = cx(w_st);
                                            let painter = ui.painter().clone();
                                            {
                                                paint_cell(&painter, r_time, &short_ts(&r.timestamp), p.dim, 11.0, egui::Align::Min, false);
                                                paint_cell(&painter, r_prov, &provider_alias(&r.provider), p.text, 12.0, egui::Align::Min, false);
                                                paint_cell(&painter, r_model, &r.model, p.text, 12.0, egui::Align::Min, false);
                                                paint_cell(&painter, r_in, &fmt_big(r.prompt_tokens), p.text, 12.0, egui::Align::Max, false);
                                                paint_cell(&painter, r_out, &fmt_big(r.completion_tokens), p.text, 12.0, egui::Align::Max, false);
                                                paint_cell(&painter, r_st, &stxt, scol, 12.0, egui::Align::Center, true);
                                            }
                                        }
                                        if s.history.is_empty() {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new("(belum ada data)")
                                                        .size(12.0)
                                                        .color(p.dim),
                                                );
                                            });
                                        }
                                    });
                            });
                        },
                    );
                });
            });
    }

    fn ui_fallback_editor(&mut self, ui: &mut egui::Ui, s: &Snapshot, p: Palette) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let avail = ui.available_width();
            let card_w = avail.min(860.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(card_w);
                ui.add_space(4.0);
                card_frame(p).show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("Fallback Providers")
                            .size(16.0)
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        egui::RichText::new("config.yaml — urutan dicoba dari atas ke bawah")
                            .size(12.0)
                            .color(p.dim),
                    );
                    ui.add_space(12.0);

                    let gate_models = s.gateway_models.clone();
                    let mut changed = false;
                    let mut remove_idx: Option<usize> = None;
                    let mut swap: Option<(usize, usize)> = None;

                    let last = self.edit_fallbacks.len().saturating_sub(1);
                    for i in 0..self.edit_fallbacks.len() {
                        let e = &self.edit_fallbacks[i];
                        soft_frame(p).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                // Escape the row's own alignment and center every column.
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                // number badge
                                let (nn, _) = ui.allocate_exact_size(
                                    egui::vec2(28.0, 28.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(nn.center(), 14.0, p.accent);
                                ui.painter().text(
                                    nn.center(),
                                    egui::Align2::CENTER_CENTER,
                                    format!("{}", i + 1),
                                    egui::FontId::proportional(13.0),
                                    egui::Color32::WHITE,
                                );
                                ui.add_space(10.0);

                                let btns_w = 200.0;
                                let text_w = (ui.available_width() - btns_w).max(120.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(text_w, 0.0),
                                    egui::Layout::top_down(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&e.model)
                                                    .size(13.5)
                                                    .strong()
                                                    .color(p.text),
                                            )
                                            .truncate(true),
                                        );
                                        ui.horizontal(|ui| {
                                            let prov = if e.provider.is_empty() {
                                                "custom"
                                            } else {
                                                e.provider.as_str()
                                            };
                                            badge(ui, prov, p.accent);
                                            let port = port_of(&e.base_url);
                                            if !port.is_empty() {
                                                badge(ui, &format!("port {port}"), p.dim);
                                            }
                                        });
                                    },
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if pill_danger(ui, "Hapus", p) {
                                            remove_idx = Some(i);
                                        }
                                        let can_down = i < last;
                                        if pill_button_ex(ui, "Turun", p, false, false, can_down)
                                            && can_down
                                        {
                                            swap = Some((i, i + 1));
                                        }
                                        let can_up = i > 0;
                                        if pill_button_ex(ui, "Naik", p, false, false, can_up)
                                            && can_up
                                        {
                                            swap = Some((i, i - 1));
                                        }
                                    },
                                );
                                });
                            });
                        });
                        ui.add_space(8.0);
                    }
                    if let Some((a, b)) = swap {
                        self.edit_fallbacks.swap(a, b);
                        changed = true;
                    }
                    if let Some(idx) = remove_idx {
                        self.edit_fallbacks.remove(idx);
                        changed = true;
                    }
                    if self.edit_fallbacks.is_empty() {
                        ui.label(
                            egui::RichText::new("(tidak ada fallback_providers)")
                                .size(12.0)
                                .color(p.dim),
                        );
                    }

                    ui.add_space(6.0);
                    // ---- add form ----
                    soft_frame(p).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Tambah Fallback")
                                    .size(13.0)
                                    .strong()
                                    .color(p.text),
                            );
                            ui.add_space(8.0);
                            if pill_button(
                                ui,
                                "Dropdown 9router",
                                p,
                                self.add_mode == AddMode::Dropdown,
                            ) {
                                self.add_mode = AddMode::Dropdown;
                            }
                            if pill_button(ui, "Manual", p, self.add_mode == AddMode::Manual) {
                                self.add_mode = AddMode::Manual;
                            }
                        });
                        ui.add_space(6.0);
                        match self.add_mode {
                            AddMode::Dropdown => {
                                if s.gateway_up && !gate_models.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Filter").size(12.0).color(p.dim),
                                        );
                                        ui.text_edit_singleline(&mut self.add_filter);
                                    });
                                    let q = self.add_filter.to_lowercase();
                                    let filtered: Vec<&String> = gate_models
                                        .iter()
                                        .filter(|m| q.is_empty() || m.to_lowercase().contains(&q))
                                        .collect();
                                    egui::ComboBox::from_id_source("add-model-combo")
                                        .selected_text(if self.add_model.is_empty() {
                                            "(pilih model)".to_string()
                                        } else {
                                            self.add_model.clone()
                                        })
                                        .show_ui(ui, |ui| {
                                            for m in filtered.iter().take(200) {
                                                ui.selectable_value(
                                                    &mut self.add_model,
                                                    (*m).clone(),
                                                    *m,
                                                );
                                            }
                                        });
                                } else {
                                    ui.label(
                                        egui::RichText::new(
                                            "9router OFFLINE — pakai mode Manual untuk mengetik model.",
                                        )
                                        .size(12.0)
                                        .color(p.dim),
                                    );
                                }
                            }
                            AddMode::Manual => {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("Model").size(12.0).color(p.dim));
                                    ui.text_edit_singleline(&mut self.add_model);
                                });
                            }
                        }
                        ui.add_space(6.0);
                        let ready = !self.add_model.trim().is_empty();
                        if pill_button(ui, "+ Tambah", p, ready) && ready {
                            let mut e = FallbackEntry::new(self.add_model.trim());
                            if let Some(last) = self.edit_fallbacks.last() {
                                e.provider = last.provider.clone();
                                e.base_url = last.base_url.clone();
                                e.key_env = last.key_env.clone();
                            }
                            self.edit_fallbacks.push(e);
                            self.add_model.clear();
                            changed = true;
                        }
                    });
                    if changed {
                        self.dirty = true;
                    }

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let can_save = self.dirty;
                        if pill_button(ui, "Save Changes", p, can_save) {
                            self.save_changes();
                        }
                        if pill_button(ui, "Reload from Disk", p, false) {
                            self.reload_from_disk();
                        }
                        if self.dirty {
                            ui.colored_label(
                                p.accent,
                                egui::RichText::new("● ada perubahan belum disimpan").size(12.0),
                            );
                        }
                    });
                    if let Some(msg) = &self.save_status {
                        ui.colored_label(
                            if self.save_is_error { p.err } else { p.ok },
                            egui::RichText::new(msg).size(12.0),
                        );
                    }
                });
                ui.add_space(12.0);
            });
        });
    }

    fn ui_live_log(&mut self, ui: &mut egui::Ui, s: &Snapshot, p: Palette) {
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Live Log")
                        .size(15.0)
                        .strong()
                        .color(p.text),
                );
                ui.add_space(10.0);
                if pill_button(ui, "All", p, self.log_filter == LogFilter::All) {
                    self.log_filter = LogFilter::All;
                }
                if pill_button(ui, "Error", p, self.log_filter == LogFilter::Error) {
                    self.log_filter = LogFilter::Error;
                }
                if pill_button(ui, "Fallback", p, self.log_filter == LogFilter::Fallback) {
                    self.log_filter = LogFilter::Fallback;
                }
            });
            ui.add_space(8.0);
            ui.separator();
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let mut shown = 0usize;
                    for line in s.log_lines.iter().rev() {
                        let up = line.to_uppercase();
                        let keep = match self.log_filter {
                            LogFilter::All => true,
                            LogFilter::Error => up.contains("ERROR") || up.contains("TRACEBACK"),
                            LogFilter::Fallback => up.contains("FALLBACK"),
                        };
                        if !keep {
                            continue;
                        }
                        let color = if up.contains("ERROR") {
                            p.err
                        } else if up.contains("FALLBACK") {
                            egui::Color32::from_rgb(200, 150, 30)
                        } else {
                            p.text
                        };
                        ui.colored_label(
                            color,
                            egui::RichText::new(line).monospace().size(12.0),
                        );
                        shown += 1;
                        if shown >= 400 {
                            break;
                        }
                    }
                    if shown == 0 {
                        ui.label(
                            egui::RichText::new("Tidak ada baris yang match filter.")
                                .size(12.0)
                                .color(p.dim),
                        );
                    }
                });
        });
    }
}

fn main() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Agents AI Monitoring Real-Time")
            .with_inner_size([1360.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Agents AI Monitoring Real-Time",
        options,
        Box::new(|cc| Box::new(App::new(cc))),
    )
}
