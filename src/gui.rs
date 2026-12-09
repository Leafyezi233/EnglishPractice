//! eframe / egui desktop GUI for English punctuation-name practice.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use anyhow::{Context, Result};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Key, Layout,
    RichText, Stroke, Vec2,
};
use rusqlite::Connection;

use crate::ai_judge::{judge_locally, judge_via_llm, JudgeOutcome};
use crate::config::{initialize_local_files, load_config, AppConfig, RuntimePaths};
use crate::history::{
    count_all_attempts, current_unix_seconds, load_scheduler_snapshot_with_conn,
    open_persistent_db, record_attempt_with_conn, set_user_bias_with_conn, SchedulerSnapshot,
};
use crate::scheduler::{
    build_mastery_overview, choose_symbol_from_snapshot_excluding, compute_symbol_probability_info,
    SymbolProbabilityInfo,
};
use crate::symbols::{canonical_name_for, symbol_entry_for, SYMBOLS};

mod overview;
use overview::{MasteryOverview, OverviewAction};

const PANEL: Color32 = Color32::from_rgb(248, 250, 252);
const PRIMARY: Color32 = Color32::from_rgb(15, 23, 42);
const SECONDARY: Color32 = Color32::from_rgb(80, 97, 120);
const CORRECT: Color32 = Color32::from_rgb(21, 128, 61);
const INCORRECT: Color32 = Color32::from_rgb(180, 35, 24);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedbackKind {
    Neutral,
    Pending,
    Correct,
    Incorrect,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppTab {
    Practice,
    Overview,
}

#[derive(Debug)]
struct AsyncJudgement {
    request_id: u64,
    symbol: &'static str,
    canonical_name: &'static str,
    answer: String,
    outcome: Result<JudgeOutcome, String>,
}

pub struct PracticeApp {
    pub paths: RuntimePaths,
    pub config: AppConfig,
    pub current_symbol: Option<&'static str>,
    pub current_probability: Option<f64>,
    pub current_projected_probability: Option<f64>,
    pub current_in_cooldown: bool,
    pub answer_input: String,
    pub user_bias: f64,
    pub feedback_text: String,
    pub feedback_kind: FeedbackKind,
    pub is_judging: bool,
    pub current_answered: bool,
    pub scheduler_exhausted: bool,
    db_conn: Connection,
    cached_snapshot: Option<SchedulerSnapshot>,
    cached_total_attempts: Option<u64>,
    request_counter: u64,
    active_request_id: Option<u64>,
    focus_answer_next_frame: bool,
    slider_drag_changed: bool,
    active_tab: AppTab,
    mastery_overview: MasteryOverview,
    overview_error: Option<String>,
    tx: Sender<AsyncJudgement>,
    rx: Receiver<AsyncJudgement>,
}

impl PracticeApp {
    pub fn new(paths: RuntimePaths) -> Result<Self> {
        initialize_local_files(&paths)?;
        let db_conn = open_persistent_db(&paths.database_path)?;
        let (config, config_error) = match load_config(&paths.config_path) {
            Ok(config) => (config, None),
            Err(err) => (AppConfig::default(), Some(format!("{err:#}"))),
        };
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            paths,
            config,
            current_symbol: None,
            current_probability: None,
            current_projected_probability: None,
            current_in_cooldown: false,
            answer_input: String::new(),
            user_bias: 0.0,
            feedback_text: String::new(),
            feedback_kind: FeedbackKind::Neutral,
            is_judging: false,
            current_answered: false,
            scheduler_exhausted: false,
            db_conn,
            cached_snapshot: None,
            cached_total_attempts: None,
            request_counter: 0,
            active_request_id: None,
            focus_answer_next_frame: true,
            slider_drag_changed: false,
            active_tab: AppTab::Practice,
            mastery_overview: MasteryOverview::default(),
            overview_error: None,
            tx,
            rx,
        };
        app.draw_random_question(None);
        if let Some(err) = config_error {
            app.show_error(err);
        }
        Ok(app)
    }

    fn show_error(&mut self, text: impl Into<String>) {
        self.feedback_kind = FeedbackKind::Error;
        self.feedback_text = text.into();
        self.focus_answer_next_frame = true;
    }

    fn reload_config(&mut self) -> Option<String> {
        match load_config(&self.paths.config_path) {
            Ok(config) => {
                self.config = config;
                None
            }
            Err(err) => Some(format!("{err:#}")),
        }
    }

    fn refresh_snapshot(&mut self) -> Result<()> {
        self.cached_total_attempts = None;
        self.cached_snapshot = None;
        self.cached_snapshot = Some(load_scheduler_snapshot_with_conn(
            &mut self.db_conn,
            SYMBOLS,
            self.config.history_limit.clamp(1, 10_000),
            self.config.recent_exclusion,
        )?);
        Ok(())
    }

    fn snapshot(&self) -> Result<&SchedulerSnapshot> {
        self.cached_snapshot.as_ref().context("练习数据暂不可用。")
    }

    fn saved_bias(&self, symbol: &str) -> f64 {
        let bias = self
            .cached_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.user_bias_by_symbol.get(symbol))
            .copied()
            .unwrap_or(0.0);
        self.config.clamp_user_bias(bias)
    }

    fn set_displayed_probability(&mut self, info: Option<SymbolProbabilityInfo>) {
        self.current_probability = info.map(|info| info.active_probability);
        self.current_projected_probability = info.map(|info| info.projected_probability);
        self.current_in_cooldown = info.is_some_and(|info| info.in_cooldown);
    }

    fn refresh_current_probability(&mut self) -> Result<()> {
        let Some(symbol) = self.current_symbol else {
            self.set_displayed_probability(None);
            return Ok(());
        };
        // Overlay the preview bias temporarily: the saved snapshot remains authoritative.
        let result = if let Some(snapshot) = self.cached_snapshot.as_mut() {
            let previous = snapshot
                .user_bias_by_symbol
                .insert(symbol.to_owned(), self.user_bias);
            let info = compute_symbol_probability_info(
                SYMBOLS,
                snapshot,
                &self.config,
                current_unix_seconds(),
                symbol,
            );
            if let Some(previous) = previous {
                snapshot
                    .user_bias_by_symbol
                    .insert(symbol.to_owned(), previous);
            } else {
                snapshot.user_bias_by_symbol.remove(symbol);
            }
            info.map(Some)
        } else {
            Ok(None)
        };
        self.set_displayed_probability(result.as_ref().ok().copied().flatten());
        result.map(|_| ())
    }

    fn reset_question(&mut self, symbol: Option<&'static str>) {
        // Requests that already reached the service may finish; they cannot mutate the new question.
        self.active_request_id = None;
        self.is_judging = false;
        self.current_answered = false;
        self.slider_drag_changed = false;
        self.current_symbol = symbol;
        self.set_displayed_probability(None);
        self.scheduler_exhausted = symbol.is_none();
        self.answer_input.clear();
        self.feedback_text.clear();
        self.feedback_kind = FeedbackKind::Neutral;
        self.user_bias = symbol.map_or(0.0, |symbol| self.saved_bias(symbol));
        self.focus_answer_next_frame = true;
    }

    fn draw_random_question(&mut self, exclude: Option<&str>) {
        let result = self.refresh_snapshot().and_then(|()| {
            choose_symbol_from_snapshot_excluding(self.snapshot()?, &self.config, exclude)
        });
        match result {
            Ok((symbol, probability)) => {
                self.reset_question(Some(symbol));
                self.set_displayed_probability(Some(SymbolProbabilityInfo {
                    active_probability: probability,
                    projected_probability: probability,
                    in_cooldown: false,
                }));
            }
            Err(err) => {
                self.reset_question(None);
                self.show_error(format!("{err:#}"));
            }
        }
    }

    pub fn next_question(&mut self) {
        if self.slider_drag_changed {
            self.apply_user_bias(self.user_bias);
        }
        let exclude = if self.current_answered {
            None
        } else {
            self.current_symbol
        };
        let config_error = self.reload_config();
        self.draw_random_question(exclude);
        if let Some(error) = config_error.filter(|_| !self.scheduler_exhausted) {
            self.show_error(error);
        }
    }

    /// Selects a specific catalog symbol, even if the random pool currently excludes it.
    pub fn practice_symbol(&mut self, symbol: &str) -> Result<()> {
        let entry = symbol_entry_for(symbol).context("符号不在练习题库中。")?;
        let config_error = self.reload_config();
        self.refresh_snapshot()?;
        self.reset_question(Some(entry.symbol));
        self.active_tab = AppTab::Practice;
        self.refresh_current_probability()?;
        if let Some(error) = config_error {
            self.show_error(error);
        }
        Ok(())
    }

    pub fn submit_current(&mut self, ctx: Option<egui::Context>) {
        if self.is_judging || self.current_answered || self.scheduler_exhausted {
            return;
        }
        let Some(symbol) = self.current_symbol else {
            return;
        };
        let answer = self.answer_input.trim().to_owned();
        if answer.is_empty() {
            self.show_error("请先输入符号英文名称。");
            return;
        }

        let canonical = canonical_name_for(symbol).unwrap_or("");
        let judge_config = match load_config(&self.paths.config_path) {
            Ok(config) => config,
            Err(err) => {
                self.show_error(format!("无法加载判题配置：{err:#}"));
                return;
            }
        };
        if let Some(outcome) = judge_locally(judge_config.judge_mode, symbol, &answer) {
            self.finish_answer(symbol, canonical, &answer, outcome);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
            return;
        }

        self.request_counter = self.request_counter.wrapping_add(1);
        let request_id = self.request_counter;
        self.active_request_id = Some(request_id);
        self.is_judging = true;
        self.feedback_text = "正在请求 AI 判定…".to_string();
        self.feedback_kind = FeedbackKind::Pending;

        let tx = self.tx.clone();
        let paths = self.paths.clone();
        thread::spawn(move || {
            let outcome = judge_via_llm(&paths, &judge_config, symbol, &answer, canonical)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(AsyncJudgement {
                request_id,
                symbol,
                canonical_name: canonical,
                answer,
                outcome,
            });
            if let Some(egui_ctx) = ctx {
                egui_ctx.request_repaint();
            }
        });
    }

    pub fn poll_judgements(&mut self) {
        self.apply_ready_judgements();
    }

    fn apply_ready_judgements(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            if self.active_request_id != Some(msg.request_id) {
                continue;
            }
            changed = true;
            self.active_request_id = None;
            self.is_judging = false;
            match msg.outcome {
                Ok(outcome) => {
                    self.finish_answer(msg.symbol, msg.canonical_name, &msg.answer, outcome)
                }
                Err(error) => self.show_error(format!("判定失败，未记录本题：{error}")),
            }
        }
        changed
    }

    fn finish_answer(
        &mut self,
        symbol: &str,
        canonical: &str,
        answer: &str,
        outcome: JudgeOutcome,
    ) {
        if let Err(err) = record_attempt_with_conn(
            &self.db_conn,
            symbol,
            answer,
            outcome.correct,
            current_unix_seconds(),
        ) {
            self.show_error(format!("记录练习结果失败：{err:#}"));
            return;
        }
        self.current_answered = true;
        let refresh = self
            .refresh_snapshot()
            .and_then(|()| self.refresh_current_probability());
        let prefix = if outcome.correct {
            "✓ 正确"
        } else {
            "✗ 不匹配"
        };
        let detail = if outcome.feedback.is_empty() {
            String::new()
        } else {
            format!(" · {}", outcome.feedback)
        };
        self.feedback_text = format!("{prefix}{detail}（标准答案：{canonical}）");
        self.feedback_kind = if outcome.correct {
            FeedbackKind::Correct
        } else {
            FeedbackKind::Incorrect
        };
        if let Err(err) = refresh {
            self.set_displayed_probability(None);
            self.feedback_text
                .push_str(&format!("\n结果已保存，刷新权重失败：{err:#}"));
            self.feedback_kind = FeedbackKind::Error;
        }
    }

    /// Updates the visible bias/probability without opening or writing to SQLite.
    pub fn preview_user_bias(&mut self, new_bias: f64) {
        self.user_bias = self.config.clamp_user_bias(new_bias);
        let _ = self.refresh_current_probability();
    }

    fn save_symbol_bias(&mut self, symbol: &str, new_bias: f64) -> Result<()> {
        let bias = self.config.clamp_user_bias(new_bias);
        set_user_bias_with_conn(&self.db_conn, symbol, bias)?;
        if let Some(snapshot) = self.cached_snapshot.as_mut() {
            snapshot.user_bias_by_symbol.insert(symbol.to_owned(), bias);
        } else {
            self.refresh_snapshot()?;
        }
        if self.current_symbol == Some(symbol) {
            self.preview_user_bias(bias);
        }
        Ok(())
    }

    /// Persists immediately; the practice slider calls this only when the user commits its value.
    pub fn apply_user_bias(&mut self, new_bias: f64) {
        self.slider_drag_changed = false;
        if let Some(symbol) = self.current_symbol {
            if let Err(err) = self.save_symbol_bias(symbol, new_bias) {
                self.preview_user_bias(self.saved_bias(symbol));
                self.show_error(format!("保存用户权重失败：{err:#}"));
            }
        } else {
            self.user_bias = self.config.clamp_user_bias(new_bias);
        }
    }

    fn select_tab(&mut self, tab: AppTab) {
        if self.active_tab == tab {
            return;
        }
        if tab == AppTab::Overview {
            if self.slider_drag_changed {
                self.apply_user_bias(self.user_bias);
            }
            self.overview_error = self
                .refresh_snapshot()
                .err()
                .map(|err| format!("读取练习记录失败：{err:#}"));
        } else {
            self.focus_answer_next_frame = true;
        }
        self.active_tab = tab;
    }

    fn show_practice(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("看标点符号，输入对应的英文名称")
                    .size(14.0)
                    .color(SECONDARY),
            );
            let label = if self.current_in_cooldown {
                self.current_projected_probability
                    .map(|p| format!("冷却中 · 解除后预计：{:.2}%", p * 100.0))
            } else {
                self.current_probability
                    .map(|p| format!("当前随机池权重：{:.2}%", p * 100.0))
            };
            if let Some(label) = label {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(label).size(12.5).color(SECONDARY));
                });
            }
        });

        let has_symbol = self.current_symbol.is_some();
        egui::Frame::default()
            .fill(Color32::from_rgb(238, 244, 251))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(203, 213, 225)))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(egui::Margin::symmetric(24, 22))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(self.current_symbol.unwrap_or("无"))
                            .size(if has_symbol { 64.0 } else { 28.0 })
                            .strong()
                            .color(if has_symbol {
                                Color32::from_rgb(23, 50, 77)
                            } else {
                                SECONDARY
                            }),
                    );
                });
            });

        let input_enabled = !self.is_judging && !self.current_answered && !self.scheduler_exhausted;
        let response = ui.add_enabled(
            input_enabled,
            egui::TextEdit::singleline(&mut self.answer_input)
                .id_salt("symbol_answer_input")
                .hint_text("例如：comma / question mark / left brace")
                .font(egui::FontId::proportional(17.5))
                .margin(egui::Margin::symmetric(12, 10))
                .desired_width(f32::INFINITY),
        );
        if self.focus_answer_next_frame && input_enabled {
            response.request_focus();
            self.focus_answer_next_frame = false;
        }

        let enter_pressed = ui.input(|input| input.key_pressed(Key::Enter));
        if response.lost_focus() && enter_pressed && input_enabled {
            self.submit_current(Some(ctx.clone()));
        } else if self.current_answered && enter_pressed {
            self.next_question();
            ctx.request_repaint();
        }

        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.is_judging && !self.current_answered && !self.scheduler_exhausted,
                    egui::Button::new(RichText::new("检查答案").size(15.0).color(Color32::WHITE))
                        .fill(Color32::from_rgb(37, 99, 235))
                        .min_size(Vec2::new(128.0, 38.0)),
                )
                .clicked()
            {
                self.submit_current(Some(ctx.clone()));
            }

            let next_label = if self.is_judging {
                "取消并跳过"
            } else if self.current_answered {
                "下一题"
            } else {
                "跳过"
            };
            if ui
                .add_enabled(
                    !self.scheduler_exhausted,
                    egui::Button::new(RichText::new(next_label).size(15.0))
                        .min_size(Vec2::new(110.0, 38.0)),
                )
                .clicked()
            {
                self.next_question();
                ctx.request_repaint();
            }
        });

        let fb_color = match self.feedback_kind {
            FeedbackKind::Neutral => SECONDARY,
            FeedbackKind::Pending => Color32::from_rgb(29, 78, 216),
            FeedbackKind::Correct => CORRECT,
            FeedbackKind::Incorrect | FeedbackKind::Error => INCORRECT,
        };
        let fb_display = if self.feedback_text.is_empty() {
            " "
        } else {
            &self.feedback_text
        };
        egui::ScrollArea::vertical()
            .id_salt("practice_feedback")
            .max_height(56.0)
            .show(ui, |ui| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 40.0),
                    egui::Label::new(RichText::new(fb_display).size(14.5).color(fb_color)).wrap(),
                );
            });
        ui.separator();

        let (low, high) = self.config.normalized_bias_bounds();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("用户训练倾向权重")
                    .size(14.0)
                    .strong()
                    .color(PRIMARY),
            );
            let mut slider_val = self.user_bias;
            let response = ui.add_enabled(
                self.current_symbol.is_some(),
                egui::Slider::new(&mut slider_val, low..=high)
                    .step_by(1.0)
                    .show_value(true),
            );
            if response.changed() {
                self.preview_user_bias(slider_val);
                self.slider_drag_changed = true;
            }
            if self.slider_drag_changed
                && (response.drag_stopped() || (response.changed() && !response.dragged()))
            {
                self.apply_user_bias(self.user_bias);
            }
            if ui
                .add_enabled(
                    self.current_symbol.is_some()
                        && self.user_bias != self.config.clamp_user_bias(0.0),
                    egui::Button::new(RichText::new("重置 0").size(12.5)),
                )
                .clicked()
            {
                self.apply_user_bias(0.0);
            }
        });
        ui.label(
            RichText::new("正数增加出现概率，负数减少出现概率，0 为默认。")
                .size(12.5)
                .color(SECONDARY),
        );
    }

    fn show_overview(&mut self, ui: &mut egui::Ui) {
        if let Some(error) = &self.overview_error {
            ui.colored_label(INCORRECT, error);
        }
        let rows = match self.snapshot().and_then(|snapshot| {
            build_mastery_overview(SYMBOLS, snapshot, &self.config, current_unix_seconds())
        }) {
            Ok(rows) => rows,
            Err(err) => {
                if self.overview_error.is_none() {
                    ui.colored_label(INCORRECT, err.to_string());
                }
                return;
            }
        };
        if self.cached_total_attempts.is_none() {
            match count_all_attempts(&self.db_conn) {
                Ok(total) => self.cached_total_attempts = Some(total),
                Err(err) => {
                    ui.colored_label(INCORRECT, format!("读取总作答次数失败：{err:#}"));
                }
            };
        }
        let action = self
            .mastery_overview
            .show(ui, &self.config, self.cached_total_attempts, rows);
        match action {
            Some(OverviewAction::Bias(symbol, bias)) => {
                self.overview_error = self
                    .save_symbol_bias(symbol, bias)
                    .err()
                    .map(|err| format!("保存用户权重失败：{err:#}"));
                ui.ctx().request_repaint();
            }
            Some(OverviewAction::Practice(symbol)) => {
                if let Err(err) = self.practice_symbol(symbol) {
                    let message = format!("无法打开指定题目：{err:#}");
                    if self.active_tab == AppTab::Practice {
                        self.show_error(message);
                    } else {
                        self.overview_error = Some(message);
                    }
                }
                ui.ctx().request_repaint();
            }
            None => {}
        }
    }
}

impl PracticeApp {
    fn update_ui(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(22, 18)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(9.0, 12.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("符号名称专项练习")
                            .size(24.0)
                            .strong()
                            .color(PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .selectable_label(self.active_tab == AppTab::Overview, "掌握度总览")
                            .clicked()
                        {
                            self.select_tab(AppTab::Overview);
                        }
                        if ui
                            .selectable_label(self.active_tab == AppTab::Practice, "练习")
                            .clicked()
                        {
                            self.select_tab(AppTab::Practice);
                        }
                    });
                });
                match self.active_tab {
                    AppTab::Practice => self.show_practice(ui, ctx),
                    AppTab::Overview => self.show_overview(ui),
                }
            });

        // Give cancel/retarget clicks this frame priority over responses already in the channel.
        // A valid response applied after drawing needs another frame to show its feedback.
        if self.apply_ready_judgements() {
            ctx.request_repaint();
        }
    }
}

impl eframe::App for PracticeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_ui(ctx);
    }
}

fn candidate_cjk_font_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(windir) = env::var_os("WINDIR").or_else(|| env::var_os("SystemRoot")) {
        let fonts_dir = PathBuf::from(windir).join("Fonts");
        for name in ["msyh.ttc", "Deng.ttf", "simhei.ttf", "simsun.ttc"] {
            candidates.push(fonts_dir.join(name));
        }
    }
    for unix_path in [
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ] {
        candidates.push(PathBuf::from(unix_path));
    }
    candidates
}

/// Appends a CJK system font as a fallback after egui's built-in Western proportional/monospace fonts
/// so English punctuation glyphs (`–`, `—`, quotes, braces) keep crisp Latin proportions while
/// all Simplified Chinese UI text renders natively without tofu.
pub fn configure_cjk_fonts(ctx: &egui::Context) {
    for path in candidate_cjk_font_paths() {
        if let Ok(bytes) = fs::read(&path) {
            let mut fonts = FontDefinitions::default();
            fonts.font_data.insert(
                "system_cjk".to_owned(),
                Arc::from(FontData::from_owned(bytes)),
            );
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.push("system_cjk".to_owned());
            }
            if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                family.push("system_cjk".to_owned());
            }
            ctx.set_fonts(fonts);
            break;
        }
    }
}

pub fn run_gui() -> Result<()> {
    let paths = RuntimePaths::from_env();
    let app_state = PracticeApp::new(paths)?;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("EnglishPractice — 符号名称练习")
            .with_inner_size([660.0, 520.0])
            .with_min_inner_size([540.0, 440.0]),
        ..Default::default()
    };

    eframe::run_native(
        "EnglishPractice — 符号名称练习",
        options,
        Box::new(|cc| {
            configure_cjk_fonts(&cc.egui_ctx);
            let mut visuals = egui::Visuals::light();
            visuals.panel_fill = PANEL;
            cc.egui_ctx.set_visuals(visuals);
            Ok(Box::new(app_state))
        }),
    )
    .map_err(|e| anyhow::anyhow!("启动桌面窗口失败：{e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_ui_frame(
        app: &mut PracticeApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(660.0, 520.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.update_ui(ctx),
        )
    }

    fn start_simulated_judgement(app: &mut PracticeApp) {
        app.active_request_id = Some(1);
        app.is_judging = true;
        app.feedback_kind = FeedbackKind::Pending;
    }

    fn enqueue_simulated_reply(app: &PracticeApp) {
        let symbol = app.current_symbol.unwrap();
        let canonical_name = canonical_name_for(symbol).unwrap();
        app.tx
            .send(AsyncJudgement {
                request_id: app.active_request_id.unwrap(),
                symbol,
                canonical_name,
                answer: canonical_name.into(),
                outcome: Ok(JudgeOutcome::new(true, "mock reply")),
            })
            .unwrap();
    }

    fn click_button(output: egui::FullOutput, label: &str) -> egui::Event {
        use egui::accesskit::{Action, ActionRequest, Role};

        let (target, _) = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter_map(|(id, node)| {
                let y = node.bounds()?.y0;
                // Exclude the header's "练习" tab and pick the top visible matching row.
                (y >= 100.0
                    && node.role() == Role::Button
                    && node.label() == Some(label)
                    && node.supports_action(Action::Click))
                .then_some((id, y))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap_or_else(|| panic!("missing button: {label}"));
        egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target,
            data: None,
        })
    }

    #[test]
    fn test_cancel_click_wins_over_reply_in_the_same_ui_frame() {
        let dir = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::resolve_with(|_| None, dir.path());
        let mut app = PracticeApp::new(paths).unwrap();
        let old_symbol = app.current_symbol;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        start_simulated_judgement(&mut app);

        let frame = run_ui_frame(&mut app, &ctx, vec![]);
        let cancel = click_button(frame, "取消并跳过");
        enqueue_simulated_reply(&app);
        run_ui_frame(&mut app, &ctx, vec![cancel]);

        assert_eq!(count_all_attempts(&app.db_conn).unwrap(), 0);
        assert_ne!(app.current_symbol, old_symbol);
        assert!(!app.is_judging);
        assert!(!app.current_answered);
        assert_eq!(app.feedback_kind, FeedbackKind::Neutral);
    }

    #[test]
    fn test_targeted_practice_click_wins_over_reply_in_the_same_ui_frame() {
        let dir = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::resolve_with(|_| None, dir.path());
        let mut app = PracticeApp::new(paths).unwrap();
        app.practice_symbol("—").unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        start_simulated_judgement(&mut app);
        app.select_tab(AppTab::Overview);

        let frame = run_ui_frame(&mut app, &ctx, vec![]);
        let target = click_button(frame, "练习");
        enqueue_simulated_reply(&app);
        run_ui_frame(&mut app, &ctx, vec![target]);

        assert_eq!(count_all_attempts(&app.db_conn).unwrap(), 0);
        assert_eq!(app.active_tab, AppTab::Practice);
        assert_eq!(app.current_symbol, Some(","));
        assert!(!app.is_judging);
        assert!(!app.current_answered);
    }

    #[test]
    fn test_cancel_during_judging_ignores_late_response() {
        let dir = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::resolve_with(|_| None, dir.path());
        let mut app = PracticeApp::new(paths).unwrap();
        let old_symbol = app.current_symbol.unwrap();
        let old_name = canonical_name_for(old_symbol).unwrap();
        app.active_request_id = Some(1);
        app.is_judging = true;
        app.feedback_kind = FeedbackKind::Pending;

        app.next_question();
        let next_symbol = app.current_symbol.unwrap();
        assert_ne!(old_symbol, next_symbol);
        assert!(!app.is_judging);

        // Simulate both an obsolete reply and a new, still in-flight request.
        app.active_request_id = Some(2);
        app.is_judging = true;
        app.answer_input = "new answer".into();
        app.tx
            .send(AsyncJudgement {
                request_id: 1,
                symbol: old_symbol,
                canonical_name: old_name,
                answer: old_name.into(),
                outcome: Ok(JudgeOutcome::new(true, "old feedback")),
            })
            .unwrap();
        app.poll_judgements();
        assert!(app.is_judging);
        assert_eq!(app.active_request_id, Some(2));
        assert_eq!(app.current_symbol, Some(next_symbol));
        assert_eq!(app.answer_input, "new answer");
        assert_eq!(app.feedback_kind, FeedbackKind::Neutral);
        assert!(!app.current_answered);
        assert_eq!(count_all_attempts(&app.db_conn).unwrap(), 0);

        let name = canonical_name_for(next_symbol).unwrap();
        app.tx
            .send(AsyncJudgement {
                request_id: 2,
                symbol: next_symbol,
                canonical_name: name,
                answer: name.into(),
                outcome: Ok(JudgeOutcome::new(true, "current feedback")),
            })
            .unwrap();
        app.poll_judgements();
        assert_eq!(app.feedback_kind, FeedbackKind::Correct);
        assert!(!app.is_judging);
        assert_eq!(count_all_attempts(&app.db_conn).unwrap(), 1);
    }

    #[test]
    fn test_overview_sort_and_targeting_when_pool_is_exhausted() {
        let dir = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::resolve_with(|_| None, dir.path());
        initialize_local_files(&paths).unwrap();
        let config = AppConfig {
            recent_exclusion: SYMBOLS.len(),
            ..AppConfig::default()
        };
        fs::write(&paths.config_path, serde_json::to_vec(&config).unwrap()).unwrap();
        let conn = open_persistent_db(&paths.database_path).unwrap();
        for entry in SYMBOLS {
            for _ in 0..2 {
                record_attempt_with_conn(
                    &conn,
                    entry.symbol,
                    "fixture",
                    entry.symbol != ".",
                    1_000.0,
                )
                .unwrap();
            }
        }
        // Recent-exclusion counts attempts, not distinct symbols; ensure the last 34 cover all 34.
        for entry in SYMBOLS {
            record_attempt_with_conn(&conn, entry.symbol, "fixture", entry.symbol != ".", 2_000.0)
                .unwrap();
        }
        let mut app = PracticeApp::new(paths).unwrap();
        assert!(app.scheduler_exhausted);
        assert_eq!(
            count_all_attempts(&app.db_conn).unwrap(),
            (SYMBOLS.len() * 3) as u64
        );

        let mut rows =
            build_mastery_overview(SYMBOLS, app.snapshot().unwrap(), &app.config, 2_000.0).unwrap();
        overview::MasterySort::Accuracy.sort(&mut rows);
        assert_eq!(rows[0].symbol, ".");
        assert_eq!(rows[0].recent_accuracy, Some(0.0));

        app.select_tab(AppTab::Overview);
        app.save_symbol_bias("—", 2.0).unwrap();
        app.practice_symbol("—").unwrap();
        assert_eq!(app.active_tab, AppTab::Practice);
        assert_eq!(app.current_symbol, Some("—"));
        assert_eq!(app.user_bias, 2.0);
        assert!(app.current_in_cooldown);
        assert_eq!(app.current_projected_probability, Some(1.0));
        assert!(!app.scheduler_exhausted);
    }
}
