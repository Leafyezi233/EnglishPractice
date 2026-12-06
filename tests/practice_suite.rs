//! Comprehensive integration and regression test suite for EnglishPractice.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::thread;

use english_practice::ai_judge::{
    build_completions_url, judge_answer, parse_judge_content, render_user_prompt,
};
use english_practice::config::{
    initialize_database, initialize_files, load_config, AppConfig, RuntimePaths,
};
use english_practice::gui::{FeedbackKind, PracticeApp};
use english_practice::history::{
    get_recent_attempts, get_recent_symbols, get_user_bias, load_scheduler_snapshot,
    record_attempt_at, set_user_bias, AttemptRecord, SchedulerSnapshot,
};
use english_practice::scheduler::{
    calculate_normalized_weights, choose_symbol_from_db, choose_symbol_with_rng,
    compute_symbol_raw_weight, MIN_SLOT_WEIGHT,
};
use english_practice::symbols::{canonical_name_for, SYMBOLS};
use rand::rngs::StdRng;
use rand::SeedableRng;
use tempfile::TempDir;

fn make_isolated_paths(dir: &TempDir) -> RuntimePaths {
    let base = dir.path().to_path_buf();
    let env_map = HashMap::from([(
        "ENGLISHPRACTICE_HOME".to_string(),
        base.join("local"),
    )]);
    RuntimePaths::resolve_with(|k| env_map.get(k).cloned(), &base)
}

#[test]
fn test_symbols_count_unique_and_lookup() {
    assert_eq!(SYMBOLS.len(), 34);
    let mut seen = std::collections::HashSet::new();
    for s in SYMBOLS {
        assert!(seen.insert(s.symbol), "duplicate symbol {}", s.symbol);
        assert!(!s.canonical_name.is_empty());
        assert_eq!(canonical_name_for(s.symbol), Some(s.canonical_name));
    }
    assert_eq!(canonical_name_for("{"), Some("left brace"));
    assert_eq!(canonical_name_for("—"), Some("em dash"));
    assert_eq!(canonical_name_for("unknown"), None);
}

#[test]
fn test_scheduler_10_slots_decay_toward_unseen_weight() {
    let cfg = AppConfig::default(); // N=10, half_life=14.0, u=3.0
    let now = 1_000_000.0;

    // 1. Unseen symbol (0 attempts => 10 empty slots of weight u=3.0 => base=3.0)
    let w_unseen = compute_symbol_raw_weight(&[], 0.0, &cfg, now);
    assert!((w_unseen - 3.0).abs() < 1e-9);

    // 2. 10 fresh wrong answers (elapsed=0 => d=1 => s_k=1.0 => base=1.0 < u)
    let fresh_wrongs: Vec<AttemptRecord> = (0..10)
        .map(|_| AttemptRecord {
            correct: false,
            timestamp: now,
        })
        .collect();
    let w_fresh_wrong = compute_symbol_raw_weight(&fresh_wrongs, 0.0, &cfg, now);
    assert!((w_fresh_wrong - 1.0).abs() < 1e-9);

    // 3. 10 fresh right answers (elapsed=0 => d=1 => s_k=0.0 => clamped to floor 0.02)
    let fresh_rights: Vec<AttemptRecord> = (0..10)
        .map(|_| AttemptRecord {
            correct: true,
            timestamp: now,
        })
        .collect();
    let w_fresh_right = compute_symbol_raw_weight(&fresh_rights, 0.0, &cfg, now);
    assert!((w_fresh_right - MIN_SLOT_WEIGHT).abs() < 1e-9);

    assert!(w_unseen > w_fresh_wrong);
    assert!(w_fresh_wrong > w_fresh_right);

    // 4. Regression check vs old Python bug:
    // Even when all 10 slots are filled with right answers, after 1 half-life (14 days),
    // d_k = 0.5, so s_k = 0.5*0 + 0.5*3.0 = 1.5 (NOT stuck at 0.02!).
    let one_half_life_secs = cfg.forgetting_half_life_days * 86_400.0;
    let week_old_rights: Vec<AttemptRecord> = (0..10)
        .map(|_| AttemptRecord {
            correct: true,
            timestamp: now - one_half_life_secs,
        })
        .collect();
    let w_week_old_right = compute_symbol_raw_weight(&week_old_rights, 0.0, &cfg, now);
    assert!((w_week_old_right - 1.5).abs() < 1e-9);

    // After very long time (365 days), 10 right slots approach u=3.0 (an empty/unseen state)
    let year_old_rights: Vec<AttemptRecord> = (0..10)
        .map(|_| AttemptRecord {
            correct: true,
            timestamp: now - 365.0 * 86_400.0,
        })
        .collect();
    let w_year_old_right = compute_symbol_raw_weight(&year_old_rights, 0.0, &cfg, now);
    assert!((w_year_old_right - 3.0).abs() < 1e-6);
}

#[test]
fn test_signed_user_bias_direction_and_bounds() {
    let cfg = AppConfig::default();
    let now = 1_000_000.0;

    let w_neutral = compute_symbol_raw_weight(&[], 0.0, &cfg, now);
    let w_plus_3 = compute_symbol_raw_weight(&[], 3.0, &cfg, now);
    let w_minus_3 = compute_symbol_raw_weight(&[], -3.0, &cfg, now);

    // Positive bias => higher weight (2^(3/3) = 2x); negative bias => lower weight (2^(-3/3) = 0.5x)
    assert!((w_plus_3 - w_neutral * 2.0).abs() < 1e-9);
    assert!((w_minus_3 - w_neutral * 0.5).abs() < 1e-9);

    // Out-of-range biases clamp to [-10, 10]
    let w_plus_10 = compute_symbol_raw_weight(&[], 10.0, &cfg, now);
    let w_plus_999 = compute_symbol_raw_weight(&[], 999.0, &cfg, now);
    assert!((w_plus_10 - w_plus_999).abs() < 1e-9);
}

#[test]
fn test_normalized_pool_sums_to_one_and_excludes_recent() {
    let cfg = AppConfig::default();
    let now = 2_000_000.0;
    let mut snap = SchedulerSnapshot::default();
    snap.recent_excluded_symbols.insert(",".to_string());
    snap.recent_excluded_symbols.insert(".".to_string());
    snap.user_bias_by_symbol.insert("?".to_string(), 6.0);
    snap.user_bias_by_symbol.insert("!".to_string(), -6.0);

    let pool = calculate_normalized_weights(SYMBOLS, &snap, &cfg, now).expect("valid pool");
    assert_eq!(pool.len(), 34);

    let total: f64 = pool.values().copied().sum();
    assert!((total - 1.0).abs() < 1e-12);

    assert_eq!(pool[","], 0.0);
    assert_eq!(pool["."], 0.0);
    assert!(pool["?"] > pool[";"]);
    assert!(pool["!"] < pool[";"]);

    let mut rng = StdRng::seed_from_u64(42);
    for _ in 0..200 {
        let picked = choose_symbol_with_rng(SYMBOLS, &snap, &cfg, now, &mut rng).unwrap();
        assert_ne!(picked, ",");
        assert_ne!(picked, ".");
        assert!(pool[picked] > 0.0);
    }
}

#[test]
fn test_history_limit_10_and_sqlite_persistence() {
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    initialize_files(&paths).unwrap();

    let base_ts = 5_000_000.0;
    // Insert 2 old wrong attempts, followed by 10 fresh right attempts
    record_attempt_at(&paths.database_path, ";", "wrong1", false, base_ts - 100.0).unwrap();
    record_attempt_at(&paths.database_path, ";", "wrong2", false, base_ts - 90.0).unwrap();
    for idx in 0..10 {
        record_attempt_at(
            &paths.database_path,
            ";",
            "semicolon",
            true,
            base_ts + idx as f64,
        )
        .unwrap();
    }

    let recent = get_recent_attempts(&paths.database_path, ";", 10).unwrap();
    assert_eq!(recent.len(), 10);
    assert!(recent.iter().all(|r| r.correct));

    // Only the latest 10 slots count, so raw weight at base_ts + 9.0 is MIN_SLOT_WEIGHT (0.02)
    let cfg = AppConfig::default();
    let snap = load_scheduler_snapshot(&paths.database_path, SYMBOLS, 10, 0).unwrap();
    let w = compute_symbol_raw_weight(&snap.attempts_by_symbol[";"], 0.0, &cfg, base_ts + 9.0);
    assert!((w - MIN_SLOT_WEIGHT).abs() < 1e-9);

    // User bias persists and returns 0.0 when set to 0
    assert_eq!(get_user_bias(&paths.database_path, ";").unwrap(), 0.0);
    set_user_bias(&paths.database_path, ";", 4.0).unwrap();
    assert_eq!(get_user_bias(&paths.database_path, ";").unwrap(), 4.0);
    set_user_bias(&paths.database_path, ";", -5.0).unwrap();
    assert_eq!(get_user_bias(&paths.database_path, ";").unwrap(), -5.0);
    set_user_bias(&paths.database_path, ";", 0.0).unwrap();
    assert_eq!(get_user_bias(&paths.database_path, ";").unwrap(), 0.0);

    let rec_syms = get_recent_symbols(&paths.database_path, 5).unwrap();
    assert_eq!(rec_syms.len(), 5);
    assert!(rec_syms.iter().all(|s| s == ";"));
}

#[test]
fn test_config_legacy_mastery_range_and_utf8_bom_compatibility() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.json");
    let legacy_json_with_bom = "\u{feff}{\n  \"api_key\": \"sk-test\",\n  \"mastery_range\": [0, 10],\n  \"unseen_prior\": 0.5\n}";
    fs::write(&cfg_path, legacy_json_with_bom).unwrap();

    let loaded = load_config(&cfg_path).unwrap();
    assert_eq!(loaded.api_key, "sk-test");
    // unseen_prior <= 1.0 is sanitized to default 3.0 so unseen remains strictly above wrong (1.0)
    assert!((loaded.unseen_prior - 3.0).abs() < 1e-9);
    assert_eq!(loaded.normalized_bias_bounds(), (-10.0, 10.0));
}

#[test]
fn test_prompt_rendering_handles_curly_braces_safely() {
    let template = "Symbol: {symbol}\nCanonical: {canonical_name}\nAnswer: {answer}";
    let rendered_open = render_user_prompt(template, "{", "left brace", "{answer}");
    assert_eq!(
        rendered_open,
        "Symbol: {\nCanonical: left brace\nAnswer: {answer}"
    );
    let rendered_close = render_user_prompt(template, "}", "right brace", "curly }");
    assert_eq!(
        rendered_close,
        "Symbol: }\nCanonical: right brace\nAnswer: curly }"
    );
}

#[test]
fn test_ai_judge_markdown_fences_and_mock_http_roundtrip() {
    let fenced = "```json\n{\"correct\": true, \"feedback\": \"回答准确\"}\n```";
    let parsed = parse_judge_content(fenced).unwrap();
    assert!(parsed.correct);
    assert_eq!(parsed.feedback, "回答准确");

    // Reject stringly-typed boolean
    assert!(parse_judge_content("{\"correct\": \"false\", \"feedback\": \"no\"}").is_err());

    assert_eq!(
        build_completions_url("https://api.deepseek.com/v1/"),
        "https://api.deepseek.com/v1/chat/completions"
    );

    // Spin up local single-request mock OpenAI server
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap();
        let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
        assert!(req_str.contains("POST /v1/chat/completions"));
        assert!(req_str.to_ascii_lowercase().contains("authorization: bearer test-secret-key"));

        let body = serde_json::json!({
            "choices": [{
                "message": {
                    "content": "```json\n{\"correct\": true, \"feedback\": \"完全匹配\"}\n```"
                }
            }]
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(resp.as_bytes()).unwrap();
    });

    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    initialize_files(&paths).unwrap();
    let cfg = serde_json::json!({
        "base_url": format!("http://{addr}/v1"),
        "api_key": "test-secret-key",
        "model": "deepseek-chat",
        "timeout_seconds": 5
    });
    fs::write(&paths.config_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let outcome = judge_answer(&paths, "{", "left curly bracket", "left brace").unwrap();
    assert!(outcome.correct);
    assert_eq!(outcome.feedback, "完全匹配");
    server_handle.join().unwrap();
}

#[test]
fn test_gui_state_machine_headless_workflow() {
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    let mut app = PracticeApp::new(paths.clone()).unwrap();
    assert!(app.current_symbol.is_some());
    assert_eq!(app.user_bias, 0.0);

    // Empty submission shows Chinese prompt without recording attempt
    app.answer_input = "   ".to_string();
    app.submit_current(None);
    assert_eq!(app.feedback_kind, FeedbackKind::Error);
    assert!(app.feedback_text.contains("请先输入"));

    // Adjust signed user bias and ensure live probability updates immediately
    let first_sym = app.current_symbol.unwrap();
    let prob_before = app.current_probability.unwrap();
    app.apply_user_bias(6.0);
    assert_eq!(get_user_bias(&paths.database_path, first_sym).unwrap(), 6.0);
    let prob_after = app.current_probability.unwrap();
    assert!(prob_after > prob_before);

    // Verify choose_symbol_from_db works seamlessly with updated bias
    let (_next, prob) = choose_symbol_from_db(&paths.database_path, &app.config).unwrap();
    assert!(prob > 0.0 && prob <= 1.0);

    // Ensure database initialization also preserves legacy tables harmlessly
    initialize_database(&paths.database_path).unwrap();
}

#[test]
fn test_git_privacy_ignores_local_secrets_and_target() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for private_rel in [
        "local/config.json",
        "local/practice.db",
        "run_local.bat",
        "run_local.bat.example",
        ".venv/Scripts/python.exe",
        "target/debug/english_practice.exe",
    ] {
        let status = Command::new("git")
            .args(["check-ignore", "-q", private_rel])
            .current_dir(&repo_root)
            .status()
            .expect("git check-ignore failed to spawn");
        assert!(
            status.success(),
            "Expected {private_rel} to be ignored by .gitignore"
        );
    }
}
