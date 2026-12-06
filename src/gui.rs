//! eframe / egui desktop GUI for English punctuation-name practice.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use anyhow::Result;
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Key, Layout, RichText,
    Stroke, Vec2,
};

use crate::ai_judge::{judge_answer, JudgeOutcome};
use crate::config::{initialize_files, load_config, AppConfig, RuntimePaths};
use crate::history::{get_user_bias, record_attempt, set_user_bias};
use crate::scheduler::{choose_symbol_from_db, compute_symbol_probability_from_db};
use crate::symbols::canonical_name_for;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedbackKind {
    Neutral,
    Pending,
    Correct,
    Incorrect,
    Error,
}

#[derive(Debug)]
struct AsyncJudgement {
    request_id: u64,
    symbol: String,
    canonical_name: String,
    answer: String,
    outcome: Result<JudgeOutcome, String>,
}

pub struct PracticeApp {
    pub paths: RuntimePaths,
    pub config: AppConfig,
    pub current_symbol: Option<&'static str>,
    pub current_probability: Option<f64>,
    pub answer_input: String,
    pub user_bias: f64,
    pub feedback_text: String,
    pub feedback_kind: FeedbackKind,
    pub is_judging: bool,
    pub current_answered: bool,
    pub scheduler_exhausted: bool,
    request_counter: u64,
    active_request_id: Option<u64>,
    focus_answer_next_frame: bool,
    tx: Sender<AsyncJudgement>,
    rx: Receiver<AsyncJudgement>,
}

impl PracticeApp {
    pub fn new(paths: RuntimePaths) -> Result<Self> {
        initialize_files(&paths)?;
        let (config, init_cfg_err) = match load_config(&paths.config_path) {
            Ok(c) => (c, None),
            Err(e) => (AppConfig::default(), Some(format!("{e:#}"))),
        };
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            paths,
            config,
            current_symbol: None,
            current_probability: None,
            answer_input: String::new(),
            user_bias: 0.0,
            feedback_text: String::new(),
            feedback_kind: FeedbackKind::Neutral,
            is_judging: false,
            current_answered: false,
            scheduler_exhausted: false,
            request_counter: 0,
            active_request_id: None,
            focus_answer_next_frame: true,
            tx,
            rx,
        };
        app.next_question();
        if let Some(err) = init_cfg_err {
            app.feedback_text = err;
            app.feedback_kind = FeedbackKind::Error;
        }
        Ok(app)
    }

    pub fn next_question(&mut self) {
        let cfg_err = match load_config(&self.paths.config_path) {
            Ok(fresh_cfg) => {
                self.config = fresh_cfg;
                None
            }
            Err(e) => Some(format!("{e:#}")),
        };
        self.active_request_id = None;
        self.is_judging = false;
        self.current_answered = false;

        match choose_symbol_from_db(&self.paths.database_path, &self.config) {
            Ok((sym, prob)) => {
                self.current_symbol = Some(sym);
                self.current_probability = Some(prob);
                self.scheduler_exhausted = false;
                self.answer_input.clear();
                if let Some(err) = cfg_err {
                    self.feedback_text = err;
                    self.feedback_kind = FeedbackKind::Error;
                } else {
                    self.feedback_text.clear();
                    self.feedback_kind = FeedbackKind::Neutral;
                }
                let saved_bias = get_user_bias(&self.paths.database_path, sym).unwrap_or(0.0);
                self.user_bias = self.config.clamp_user_bias(saved_bias);
                self.focus_answer_next_frame = true;
            }
            Err(err) => {
                self.current_symbol = None;
                self.current_probability = None;
                self.scheduler_exhausted = true;
                self.feedback_text = format!("{err}\n请检查最近出题排除配置或重启练习。");
                self.feedback_kind = FeedbackKind::Error;
            }
        }
    }

    pub fn submit_current(&mut self, ctx: Option<egui::Context>) {
        if self.is_judging || self.current_answered || self.scheduler_exhausted {
            return;
        }
        let Some(symbol) = self.current_symbol else {
            return;
        };
        let trimmed = self.answer_input.trim().to_string();
        if trimmed.is_empty() {
            self.feedback_text = "请先输入符号英文名称。".to_string();
            self.feedback_kind = FeedbackKind::Error;
            self.focus_answer_next_frame = true;
            return;
        }

        let canonical = canonical_name_for(symbol).unwrap_or("").to_string();
        self.request_counter += 1;
        let req_id = self.request_counter;
        self.active_request_id = Some(req_id);
        self.is_judging = true;
        self.feedback_text = "正在请求 AI 判定…".to_string();
        self.feedback_kind = FeedbackKind::Pending;

        let tx = self.tx.clone();
        let paths = self.paths.clone();
        let sym_owned = symbol.to_string();
        let canonical_clone = canonical.clone();
        let answer_clone = trimmed.clone();

        thread::spawn(move || {
            let outcome = judge_answer(&paths, &sym_owned, &answer_clone, &canonical_clone)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(AsyncJudgement {
                request_id: req_id,
                symbol: sym_owned,
                canonical_name: canonical_clone,
                answer: answer_clone,
                outcome,
            });
            if let Some(egui_ctx) = ctx {
                egui_ctx.request_repaint();
            }
        });
    }

    pub fn poll_judgements(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            if self.active_request_id != Some(msg.request_id) {
                continue;
            }
            self.active_request_id = None;
            self.is_judging = false;

            match msg.outcome {
                Ok(res) => {
                    if let Err(db_err) = record_attempt(
                        &self.paths.database_path,
                        &msg.symbol,
                        &msg.answer,
                        res.correct,
                    ) {
                        self.feedback_kind = FeedbackKind::Error;
                        self.feedback_text = format!("记录练习结果失败：{db_err}");
                        self.focus_answer_next_frame = true;
                        continue;
                    }
                    self.current_answered = true;
                    if let Ok(new_prob) = compute_symbol_probability_from_db(
                        &self.paths.database_path,
                        &self.config,
                        &msg.symbol,
                    ) {
                        self.current_probability = Some(new_prob);
                    }
                    let prefix = if res.correct { "✓ 正确" } else { "✗ 不匹配" };
                    let detail = if res.feedback.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", res.feedback)
                    };
                    self.feedback_text = format!(
                        "{prefix}{detail}（标准答案：{}）",
                        msg.canonical_name
                    );
                    self.feedback_kind = if res.correct {
                        FeedbackKind::Correct
                    } else {
                        FeedbackKind::Incorrect
                    };
                }
                Err(err_text) => {
                    self.feedback_kind = FeedbackKind::Error;
                    self.feedback_text = format!("判定失败，未记录本题：{err_text}");
                    self.focus_answer_next_frame = true;
                }
            }
        }
    }

    pub fn apply_user_bias(&mut self, new_bias: f64) {
        let clamped = self.config.clamp_user_bias(new_bias);
        self.user_bias = clamped;
        if let Some(sym) = self.current_symbol {
            if let Err(err) = set_user_bias(&self.paths.database_path, sym, clamped) {
                self.feedback_kind = FeedbackKind::Error;
                self.feedback_text = format!("保存用户权重失败：{err}");
            } else if let Ok(prob) = compute_symbol_probability_from_db(
                &self.paths.database_path,
                &self.config,
                sym,
            ) {
                self.current_probability = Some(prob);
            }
        }
    }
}

impl eframe::App for PracticeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_judgements();

        let mut visuals = egui::Visuals::light();
        visuals.panel_fill = Color32::from_rgb(248, 250, 252);
        ctx.set_visuals(visuals);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::default()
                    .fill(Color32::from_rgb(248, 250, 252))
                    .inner_margin(egui::Margin::symmetric(32, 26)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(12.0, 14.0);

                ui.label(
                    RichText::new("符号名称专项练习")
                        .size(24.0)
                        .strong()
                        .color(Color32::from_rgb(15, 23, 42)),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("看标点符号，输入对应的英文名称")
                            .size(14.0)
                            .color(Color32::from_rgb(100, 116, 139)),
                    );
                    if let Some(prob) = self.current_probability {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("当前随机池权重：{:.2}%", prob * 100.0))
                                    .size(12.5)
                                    .color(Color32::from_rgb(100, 116, 139)),
                            );
                        });
                    }
                });

                // Symbol display card
                let display_sym = self.current_symbol.unwrap_or("—");
                egui::Frame::default()
                    .fill(Color32::from_rgb(238, 244, 251))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(203, 213, 225)))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(egui::Margin::symmetric(24, 22))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(display_sym)
                                    .size(64.0)
                                    .strong()
                                    .color(Color32::from_rgb(23, 50, 77)),
                            );
                        });
                    });

                // Answer input
                let input_enabled =
                    !self.is_judging && !self.current_answered && !self.scheduler_exhausted;
                let answer_id = ui.make_persistent_id("symbol_answer_input");
                let response = ui.add_enabled(
                    input_enabled,
                    egui::TextEdit::singleline(&mut self.answer_input)
                        .id(answer_id)
                        .hint_text("例如：comma / question mark / left brace")
                        .font(egui::FontId::proportional(17.5))
                        .margin(egui::Margin::symmetric(12, 10))
                        .desired_width(f32::INFINITY),
                );

                if self.focus_answer_next_frame && input_enabled {
                    response.request_focus();
                    self.focus_answer_next_frame = false;
                }

                let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                if response.lost_focus() && enter_pressed && input_enabled {
                    self.submit_current(Some(ctx.clone()));
                } else if self.current_answered && !self.is_judging && enter_pressed {
                    self.next_question();
                }

                // Action buttons
                ui.horizontal(|ui| {
                    let submit_btn = ui.add_enabled(
                        input_enabled,
                        egui::Button::new(
                            RichText::new("检查答案").size(15.0).color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(37, 99, 235))
                        .min_size(Vec2::new(128.0, 38.0)),
                    );
                    if submit_btn.clicked() {
                        self.submit_current(Some(ctx.clone()));
                    }

                    let next_label = if matches!(
                        self.feedback_kind,
                        FeedbackKind::Correct | FeedbackKind::Incorrect
                    ) {
                        "下一题"
                    } else {
                        "跳过"
                    };
                    let next_btn = ui.add_enabled(
                        !self.is_judging && !self.scheduler_exhausted,
                        egui::Button::new(RichText::new(next_label).size(15.0))
                            .min_size(Vec2::new(110.0, 38.0)),
                    );
                    if next_btn.clicked() {
                        self.next_question();
                    }
                });

                // Feedback area
                let fb_color = match self.feedback_kind {
                    FeedbackKind::Neutral => Color32::from_rgb(100, 116, 139),
                    FeedbackKind::Pending => Color32::from_rgb(29, 78, 216),
                    FeedbackKind::Correct => Color32::from_rgb(21, 128, 61),
                    FeedbackKind::Incorrect | FeedbackKind::Error => {
                        Color32::from_rgb(180, 35, 24)
                    }
                };
                let fb_display = if self.feedback_text.is_empty() {
                    " "
                } else {
                    &self.feedback_text
                };
                ui.add_sized(
                    Vec2::new(ui.available_width(), 42.0),
                    egui::Label::new(RichText::new(fb_display).size(14.5).color(fb_color)).wrap(),
                );

                ui.separator();

                // Signed user tendency weight slider
                let (low, high) = self.config.normalized_bias_bounds();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("用户训练倾向权重")
                            .size(14.0)
                            .strong()
                            .color(Color32::from_rgb(30, 41, 59)),
                    );
                    let mut slider_val = self.user_bias;
                    let slider_resp = ui.add_enabled(
                        self.current_symbol.is_some(),
                        egui::Slider::new(&mut slider_val, low..=high)
                            .step_by(1.0)
                            .show_value(true),
                    );
                    if slider_resp.changed() {
                        self.apply_user_bias(slider_val);
                    }
                    if ui
                        .add_enabled(
                            self.current_symbol.is_some() && self.user_bias.abs() > f64::EPSILON,
                            egui::Button::new(RichText::new("重置 0").size(12.5)),
                        )
                        .clicked()
                    {
                        self.apply_user_bias(0.0);
                    }
                });
                ui.label(
                    RichText::new("默认 0 表示无倾向；正数越大越优先训练，负数越小越减少出现")
                        .size(12.5)
                        .color(Color32::from_rgb(100, 116, 139)),
                );
            });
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
            .with_inner_size([580.0, 460.0])
            .with_min_inner_size([520.0, 420.0]),
        ..Default::default()
    };

    eframe::run_native(
        "EnglishPractice — 符号名称练习",
        options,
        Box::new(|cc| {
            configure_cjk_fonts(&cc.egui_ctx);
            Ok(Box::new(app_state))
        }),
    )
    .map_err(|e| anyhow::anyhow!("启动桌面窗口失败：{e}"))?;

    Ok(())
}
