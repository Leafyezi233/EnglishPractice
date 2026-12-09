//! Comprehensive integration and regression test suite for EnglishPractice.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use english_practice::ai_judge::{
    build_completions_url, judge_answer, match_local_alias, normalize_answer, parse_judge_content,
    render_user_prompt, JudgeSource,
};
use english_practice::config::{
    initialize_database, initialize_files, load_config, AppConfig, JudgeMode, RuntimePaths,
    DEFAULT_API_KEY_PLACEHOLDER,
};
use english_practice::gui::{FeedbackKind, PracticeApp};
use english_practice::history::{
    get_recent_attempts, get_recent_symbols, get_user_bias, load_scheduler_snapshot,
    load_scheduler_snapshot_with_conn, open_persistent_db, record_attempt_at,
    record_attempt_with_conn, set_user_bias, AttemptRecord, SchedulerSnapshot,
};
use english_practice::scheduler::{
    build_mastery_overview, calculate_normalized_weights, choose_symbol_from_conn_excluding,
    choose_symbol_from_db, choose_symbol_from_db_excluding, choose_symbol_with_rng,
    compute_symbol_probability_info, compute_symbol_raw_weight, MIN_SLOT_WEIGHT,
};
use english_practice::symbols::{canonical_name_for, SYMBOLS};
use rand::rngs::StdRng;
use rand::SeedableRng;
use tempfile::TempDir;

fn make_isolated_paths(dir: &TempDir) -> RuntimePaths {
    let base = dir.path().to_path_buf();
    let env_map = HashMap::from([("ENGLISHPRACTICE_HOME".to_string(), base.join("local"))]);
    RuntimePaths::resolve_with(|k| env_map.get(k).cloned(), &base)
}

// Use a separate test process for environment changes, so parallel tests and shell settings
// cannot race or cause a real API key to be used by a loopback fixture.
fn enter_test_with_api_key(test: &str, api_key: Option<&str>) -> bool {
    const CHILD: &str = "ENGLISHPRACTICE_TEST_REEXEC";
    const KEY: &str = "ENGLISHPRACTICE_API_KEY";
    if std::env::var(CHILD).as_deref() == Ok(test) {
        return true;
    }
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, test);
    if let Some(key) = api_key {
        child.env(KEY, key);
    } else {
        child.env_remove(KEY);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

fn accept_mock(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                // Windows can inherit the nonblocking listener's mode on accept.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                return stream;
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(err) => panic!("Mock judge received no connection: {err}"),
        }
    }
}

fn read_mock_request(stream: &mut TcpStream) -> (String, serde_json::Value) {
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        headers.push_str(&line);
    }
    let len = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("Content-Length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap();
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).unwrap();
    (headers, serde_json::from_slice(&bytes).unwrap())
}

fn reply_with_mock_content(stream: &mut TcpStream, content: &str, connection: &str) {
    let body = serde_json::json!({"choices": [{"message": {"content": content}}]}).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: {connection}\r\n\r\n{body}",
        body.len()
    ).unwrap();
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
    assert_eq!(loaded.judge_mode, JudgeMode::Hybrid);
    assert_eq!(loaded.extra["mastery_range"], serde_json::json!([0, 10]));
    assert_eq!(
        serde_json::to_value(&loaded).unwrap()["mastery_range"],
        serde_json::json!([0, 10])
    );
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
    if !enter_test_with_api_key(
        "test_ai_judge_markdown_fences_and_mock_http_roundtrip",
        None,
    ) {
        return;
    }
    let fenced = "```json\n{\"correct\": true, \"feedback\": \"回答准确\"}\n```";
    let parsed = parse_judge_content(fenced).unwrap();
    assert!(parsed.correct);
    assert_eq!(parsed.feedback, "回答准确");
    assert_eq!(parsed.source, JudgeSource::Llm);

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
        let mut stream = accept_mock(&listener);
        let (headers, payload) = read_mock_request(&mut stream);
        assert!(headers.contains("POST /v1/chat/completions"));
        assert!(headers
            .to_ascii_lowercase()
            .contains("authorization: bearer test-secret-key"));
        assert_eq!(payload["model"], "deepseek-chat");
        reply_with_mock_content(
            &mut stream,
            "```json\n{\"correct\": true, \"feedback\": \"完全匹配\"}\n```",
            "close",
        );
    });

    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    initialize_files(&paths).unwrap();
    let cfg = serde_json::json!({
        "base_url": format!("http://{addr}/v1"),
        "api_key": "test-secret-key",
        "judge_mode": "llm",
        "model": "deepseek-chat",
        "timeout_seconds": 5
    });
    fs::write(
        &paths.config_path,
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();

    let outcome = judge_answer(&paths, "{", "left curly bracket", "left brace").unwrap();
    assert!(outcome.correct);
    assert_eq!(outcome.feedback, "完全匹配");
    assert_eq!(outcome.source, JudgeSource::Llm);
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

#[test]
fn test_initialize_files_does_not_persist_env_api_key() {
    const SENTINEL: &str = "synthetic-not-a-real-api-key";
    if !enter_test_with_api_key(
        "test_initialize_files_does_not_persist_env_api_key",
        Some(SENTINEL),
    ) {
        return;
    }
    assert_eq!(AppConfig::default().api_key, DEFAULT_API_KEY_PLACEHOLDER);
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    initialize_files(&paths).unwrap();
    let raw = fs::read_to_string(&paths.config_path).unwrap();
    assert!(!raw.contains(SENTINEL));
    let config = load_config(&paths.config_path).unwrap();
    assert_eq!(config.api_key, DEFAULT_API_KEY_PLACEHOLDER);
    assert_eq!(config.effective_api_key(), SENTINEL);

    let existing = r#"{"api_key":"previously-configured-key","old_field":true}"#;
    fs::write(&paths.config_path, existing).unwrap();
    initialize_files(&paths).unwrap();
    assert_eq!(fs::read_to_string(&paths.config_path).unwrap(), existing);
    assert_eq!(
        load_config(&paths.config_path).unwrap().effective_api_key(),
        SENTINEL
    );
}

#[test]
fn test_json_template_matches_default_config() {
    let template = include_str!("../config/config.example.json");
    let parsed: serde_json::Value = serde_json::from_str(template).unwrap();
    assert_eq!(parsed, serde_json::to_value(AppConfig::default()).unwrap());
}

#[test]
fn test_projected_probability_updates_during_cooldown() {
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    let config = AppConfig::default();
    let now = 15_000.0;
    record_attempt_at(&paths.database_path, "—", "em dash", true, now).unwrap();
    record_attempt_at(&paths.database_path, ",", "comma", true, now - 5.0).unwrap();
    let mut snapshot = load_scheduler_snapshot(&paths.database_path, SYMBOLS, 10, 10).unwrap();

    let before = compute_symbol_probability_info(SYMBOLS, &snapshot, &config, now, "—").unwrap();
    assert!(before.in_cooldown);
    assert_eq!(before.active_probability, 0.0);
    assert!(before.projected_probability > 0.0);

    let mut projected_snapshot = snapshot.clone();
    projected_snapshot.recent_excluded_symbols.remove("—");
    let projected_pool =
        calculate_normalized_weights(SYMBOLS, &projected_snapshot, &config, now).unwrap();
    assert_eq!(projected_pool[","], 0.0);
    assert!((projected_pool["—"] - before.projected_probability).abs() < 1e-12);

    snapshot.user_bias_by_symbol.insert("—".to_string(), 6.0);
    let after = compute_symbol_probability_info(SYMBOLS, &snapshot, &config, now, "—").unwrap();
    assert!(after.projected_probability > before.projected_probability);
    assert_eq!(after.active_probability, 0.0);
}

#[test]
fn test_gui_preview_does_not_persist_and_updates_projected_probability() {
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    let mut app = PracticeApp::new(paths.clone()).unwrap();
    app.practice_symbol("—").unwrap();
    app.answer_input = "Em_Dash".into();
    app.submit_current(None);
    assert!(app.current_answered && !app.is_judging);
    assert_eq!(app.feedback_kind, FeedbackKind::Correct);
    assert_eq!(
        get_recent_attempts(&paths.database_path, "—", 10)
            .unwrap()
            .len(),
        1
    );
    assert!(app.current_in_cooldown);
    assert_eq!(app.current_probability, Some(0.0));

    let before = app.current_projected_probability.unwrap();
    app.preview_user_bias(6.0);
    assert_eq!(get_user_bias(&paths.database_path, "—").unwrap(), 0.0);
    assert_eq!(app.user_bias, 6.0);
    assert!(app.current_projected_probability.unwrap() > before);
    app.apply_user_bias(6.0);
    assert_eq!(get_user_bias(&paths.database_path, "—").unwrap(), 6.0);
    assert!(app.current_projected_probability.unwrap() > before);
}

#[test]
fn test_skip_excludes_current_symbol_when_alternatives_exist() {
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    let mut app = PracticeApp::new(paths.clone()).unwrap();
    let original = app.current_symbol.unwrap();
    app.next_question();
    assert_ne!(app.current_symbol, Some(original));
    assert!(get_recent_symbols(&paths.database_path, 10)
        .unwrap()
        .is_empty());

    let config = AppConfig {
        recent_exclusion: SYMBOLS.len(),
        ..AppConfig::default()
    };
    let mut conn = open_persistent_db(&paths.database_path).unwrap();
    for _ in 0..60 {
        let (chosen, probability) =
            choose_symbol_from_conn_excluding(&mut conn, &config, Some(",")).unwrap();
        assert_ne!(chosen, ",");
        assert!((probability - 1.0 / SYMBOLS.len() as f64).abs() < 1e-12);
    }
    for entry in SYMBOLS.iter().filter(|entry| entry.symbol != ",") {
        record_attempt_with_conn(&conn, entry.symbol, entry.canonical_name, true, 1_000.0).unwrap();
    }
    assert_eq!(
        choose_symbol_from_db_excluding(&paths.database_path, &config, Some(",")).unwrap(),
        (",", 1.0)
    );
}

#[test]
fn test_build_completions_url_idempotent() {
    const EXPECTED: &str = "https://example.test/v1/chat/completions";
    for input in [
        "https://example.test/v1",
        " https://example.test/v1/ ",
        EXPECTED,
        "https://example.test/v1/chat/completions/",
    ] {
        assert_eq!(build_completions_url(input), EXPECTED);
    }
    assert_eq!(
        build_completions_url(" https://example.test/v1/Chat/Completions// "),
        "https://example.test/v1/Chat/Completions"
    );
}

#[test]
fn test_window_function_snapshot_matches_per_symbol_limit() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("legacy.db");
    // Simulate an older database that allowed NULL timestamps.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE attempts (
            id INTEGER PRIMARY KEY,
            symbol TEXT NOT NULL,
            answer TEXT NOT NULL,
            correct INTEGER NOT NULL,
            ts REAL
        );",
    )
    .unwrap();
    drop(conn);
    let mut conn = open_persistent_db(&path).unwrap();
    for index in 0..24 {
        for symbol in [";", ",", ".", "legacy-symbol"] {
            record_attempt_with_conn(&conn, symbol, "fixture", index % 2 == 0, (index / 3) as f64)
                .unwrap();
        }
    }
    conn.execute(
        "INSERT INTO attempts(symbol, answer, correct, ts) VALUES ('$', 'null', 0, NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO attempts(symbol, answer, correct, ts) VALUES ('$', 'inf', 1, ?1)",
        [f64::INFINITY],
    )
    .unwrap();
    let snapshot = load_scheduler_snapshot_with_conn(&mut conn, SYMBOLS, 10, 3).unwrap();
    assert!(!snapshot.attempts_by_symbol.contains_key("legacy-symbol"));
    for symbol in [";", ",", ".", "$"] {
        assert_eq!(
            snapshot.attempts_by_symbol[symbol],
            get_recent_attempts(&path, symbol, 10).unwrap()
        );
    }
    assert!(!snapshot.attempts_by_symbol[";"][0].correct);
    assert!(snapshot.attempts_by_symbol[";"][1].correct);
    assert!(snapshot.attempts_by_symbol["$"]
        .iter()
        .all(|record| record.timestamp == 0.0));
    let snapshot = load_scheduler_snapshot_with_conn(&mut conn, SYMBOLS, 0, 3).unwrap();
    assert!(snapshot.attempts_by_symbol.is_empty());
    assert!(!snapshot.recent_excluded_symbols.is_empty());
}

#[test]
fn test_symbol_aliases_normalized_and_disjoint() {
    let mut by_alias = HashMap::new();
    for entry in SYMBOLS {
        for name in std::iter::once(&entry.canonical_name).chain(entry.aliases) {
            let normalized = normalize_answer(name);
            assert!(!normalized.is_empty());
            if let Some(previous) = by_alias.insert(normalized.clone(), entry.symbol) {
                assert_eq!(previous, entry.symbol, "Ambiguous name {normalized:?}");
            }
            assert_eq!(
                match_local_alias(entry.symbol, name),
                Some(entry.canonical_name)
            );
        }
    }
    for dash in ["-", "–", "—"] {
        assert_eq!(match_local_alias(dash, "dash"), None);
    }
    assert_eq!(match_local_alias("—", "en dash"), None);
    assert_eq!(match_local_alias("–", "em dash"), None);
}

#[test]
fn test_normalize_answer_whitespace_case_hyphens_and_articles() {
    for (input, output) in [
        ("  THE  LESS_than---SIGN  ", "less than sign"),
        ("a\tQUESTION\nMARK", "question mark"),
        ("AN OPEN_PAREN", "open paren"),
        ("  THE  ", "the"),
        ("A", "a"),
        ("An", "an"),
        ("theory", "theory"),
        ("_\t- ", ""),
        ("  ÉM DASH ", "Ém dash"),
    ] {
        assert_eq!(normalize_answer(input), output);
    }
}

#[test]
fn test_local_judge_mode_works_offline_without_api_key() {
    if !enter_test_with_api_key("test_local_judge_mode_works_offline_without_api_key", None) {
        return;
    }
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let app_config = AppConfig {
        judge_mode: JudgeMode::Local,
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        ..AppConfig::default()
    };
    initialize_files(&paths).unwrap();
    fs::write(&paths.config_path, serde_json::to_vec(&app_config).unwrap()).unwrap();
    fs::remove_file(&paths.system_prompt_path).unwrap();
    fs::remove_file(&paths.user_prompt_path).unwrap();

    let correct = judge_answer(&paths, "?", "The interrogation mark", "question mark").unwrap();
    assert!(correct.correct);
    assert_eq!(correct.source, JudgeSource::LocalExact);
    assert_eq!(correct.feedback, "本地别名匹配");
    let wrong = judge_answer(&paths, "?", "exclamation point", "question mark").unwrap();
    assert!(!wrong.correct);
    assert_eq!(wrong.source, JudgeSource::LocalExact);
    assert_eq!(wrong.feedback, "未命中本地别名表");
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn test_hybrid_judge_mode_short_circuits_local_and_falls_back_to_llm() {
    if !enter_test_with_api_key(
        "test_hybrid_judge_mode_short_circuits_local_and_falls_back_to_llm",
        None,
    ) {
        return;
    }
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    initialize_files(&paths).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let config = AppConfig {
        base_url: format!("http://{address}/v1/chat/completions/"),
        api_key: "synthetic-test-key".into(),
        timeout_seconds: 3.0,
        ..AppConfig::default()
    };
    fs::write(&paths.config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let hit = judge_answer(&paths, ".", "full stop", "period").unwrap();
    assert_eq!(hit.source, JudgeSource::LocalExact);
    assert!(hit.correct);
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);

    let server = thread::spawn(move || {
        let mut stream = accept_mock(&listener);
        let (headers, payload) = read_mock_request(&mut stream);
        assert!(headers.starts_with("POST /v1/chat/completions "));
        assert!(payload["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("punctuation ending a sentence"));
        reply_with_mock_content(
            &mut stream,
            r#"{"correct":true,"feedback":"Mock fallback"}"#,
            "close",
        );
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    });
    let fallback = judge_answer(&paths, ".", "punctuation ending a sentence", "period").unwrap();
    assert_eq!(fallback.source, JudgeSource::Llm);
    assert_eq!(fallback.feedback, "Mock fallback");
    assert!(fallback.correct);
    server.join().unwrap();
}

#[test]
fn test_llm_judge_reuses_connection() {
    if !enter_test_with_api_key("test_llm_judge_reuses_connection", None) {
        return;
    }
    let dir = TempDir::new().unwrap();
    let paths = make_isolated_paths(&dir);
    initialize_files(&paths).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = AppConfig {
        base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        api_key: "synthetic-test-key".into(),
        judge_mode: JudgeMode::Llm,
        timeout_seconds: 3.0,
        ..AppConfig::default()
    };
    fs::write(&paths.config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let server = thread::spawn(move || {
        let mut stream = accept_mock(&listener);
        for (answer, connection) in [("comma", "keep-alive"), ("period", "close")] {
            let (_, payload) = read_mock_request(&mut stream);
            assert!(payload["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains(answer));
            reply_with_mock_content(&mut stream, r#"{"correct":true}"#, connection);
        }
    });
    assert!(judge_answer(&paths, ",", "comma", "comma").unwrap().correct);
    assert!(
        judge_answer(&paths, ".", "period", "period")
            .unwrap()
            .correct
    );
    server.join().unwrap();
}

#[test]
fn test_mastery_overview_slots_and_sorting() {
    let config = AppConfig::default();
    let now = 10_000.0;
    let records = |correct| {
        vec![
            AttemptRecord {
                correct,
                timestamp: now
            };
            10
        ]
    };
    let mut snapshot = SchedulerSnapshot {
        attempts_by_symbol: HashMap::from([
            (",".into(), records(true)),
            (".".into(), records(false)),
            (
                "!".into(),
                vec![
                    AttemptRecord {
                        correct: true,
                        timestamp: now,
                    },
                    AttemptRecord {
                        correct: false,
                        timestamp: now - 1.0,
                    },
                    AttemptRecord {
                        correct: true,
                        timestamp: now - 2.0,
                    },
                ],
            ),
        ]),
        ..SchedulerSnapshot::default()
    };
    snapshot.recent_excluded_symbols.insert("!".into());
    let mut rows = build_mastery_overview(SYMBOLS, &snapshot, &config, now).unwrap();
    assert_eq!(rows.len(), 34);
    assert!(rows.iter().all(|row| row.slots.len() == 10));
    let exclamation = rows.iter().find(|row| row.symbol == "!").unwrap();
    assert_eq!(
        exclamation.slots[0..3],
        [Some(true), Some(false), Some(true)]
    );
    assert_eq!(exclamation.slots[3..], [None; 7]);
    assert_eq!(exclamation.recent_accuracy, Some(2.0 / 3.0));
    assert!(exclamation.probability.in_cooldown);
    assert!(exclamation.probability.projected_probability > 0.0);
    assert_eq!(rows[2].recent_accuracy, None);

    rows.sort_by(|left, right| {
        right
            .probability
            .projected_probability
            .total_cmp(&left.probability.projected_probability)
    });
    let position = |symbol| rows.iter().position(|row| row.symbol == symbol).unwrap();
    assert!(position("?") < position("."));
    assert!(position(".") < position(","));

    // All rows remain available as diagnostics, even when no random question can be drawn.
    snapshot.recent_excluded_symbols = SYMBOLS
        .iter()
        .map(|entry| entry.symbol.to_owned())
        .collect();
    assert!(calculate_normalized_weights(SYMBOLS, &snapshot, &config, now).is_err());
    let rows = build_mastery_overview(SYMBOLS, &snapshot, &config, now).unwrap();
    assert!(rows.iter().all(|row| {
        row.probability.in_cooldown
            && row.probability.active_probability == 0.0
            && row.probability.projected_probability == 1.0
    }));
}
