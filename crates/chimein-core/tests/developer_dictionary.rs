use chimein_core::dictionary::{
    PersonalDictionary as Dict, RowStatus::*, DEVELOPER_TSV, MAX_ALIASES, MAX_CHARS, MAX_ENTRIES,
    MAX_FILE_BYTES,
};
use std::collections::HashSet;
use std::fs;
use std::time::Instant;

#[test]
fn legacy_restart_priority_and_atomic_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let legacy = r#"{"entries":[{"id":"old","preferred":"MyTool","aliases":["claudecode"]}]}"#;
    fs::write(&path, legacy).unwrap();
    let mut dict = Dict::load(&path).unwrap();
    assert!(!dict.developer_enabled);
    let mut next = dict.clone();
    next.developer_enabled = true;
    dict.commit(&path, next).unwrap();
    assert_eq!(dict.apply("claudecode rust"), "MyTool Rust");
    assert_eq!(Dict::load(&path).unwrap(), dict);
    let old = dict.clone();
    let preview = dict.preview(b"new term").unwrap();
    fs::write(&path, legacy).unwrap();
    assert!(dict.commit(&path, preview.merged).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
    fs::write(&path, "bad json").unwrap();
    assert!(dict.commit(&path, Dict::default()).is_err());
    assert_eq!(dict, old);
    assert_eq!(fs::read_to_string(path).unwrap(), "bad json");
}

#[test]
fn pack_and_import_use_same_original_spelling_rules() {
    let mut d = Dict::default();
    let p = d.preview(DEVELOPER_TSV.as_bytes()).unwrap();
    assert_eq!(p.count(New), 281);
    assert_eq!(p.count(Duplicate), 0);
    assert_eq!(p.count(Conflict), 0);
    assert_eq!(p.count(Invalid), 0);
    assert_eq!(
        p.merged
            .entries
            .iter()
            .map(|e| e.aliases.len())
            .sum::<usize>(),
        155
    );
    let raw="请用克劳德代码和claudecode看git hub与vsCode的rust api，别改Google Cloud Code、cloud code、capital、my_api。";
    let expected="请用Claude Code和Claude Code看GitHub与VS Code的Rust API，别改Google Cloud Code、cloud code、capital、my_api。";
    assert_eq!(d.apply(raw), raw);
    d.developer_enabled = true;
    assert_eq!(d.apply(raw), expected);
    assert_eq!(p.merged.apply(raw), expected);
    for e in &p.merged.entries {
        for form in e.aliases.iter().chain([&e.preferred]) {
            assert_eq!(d.apply(&form.to_lowercase()), e.preferred);
        }
    }
    d.upsert("mine".into(), "Custom".into(), vec!["Code".into()])
        .unwrap();
    assert_eq!(d.apply("ClaudeCode"), "Claude Code");
    d.developer_enabled = false;
    assert_eq!(d.apply("code rust"), "Custom rust");
}

#[test]
fn expanded_developer_pack_hits_all_four_domains() {
    let d = Dict {
        developer_enabled: true,
        ..Default::default()
    };

    // 1. AI / LLM & Speech
    assert_eq!(
        d.apply("用 claude、gemini、cursor 和 deep seek 跑 mcp 与 rag，本地用 ollama、v llm、lora、gguf、mlx、fun asr、qwen 3 asr、hugging face 和 lang chain 做 finetune。"),
        "用 Claude、Gemini、Cursor 和 DeepSeek 跑 MCP 与 RAG，本地用 Ollama、vLLM、LoRA、GGUF、MLX、FunASR、Qwen3-ASR、Hugging Face 和 LangChain 做 fine-tune。"
    );

    // 2. Programming Languages & Frameworks
    assert_eq!(
        d.apply("后端用 rust、clippy、tokio、axum、golang 和 python，前端用 泰普斯克里普特、next js、vue、vite、tailwind css 和 wasm，数据层用 py torch、num py、g rpc、graph ql 和 web socket。"),
        "后端用 Rust、Clippy、Tokio、Axum、Golang 和 Python，前端用 TypeScript、Next.js、Vue、Vite、Tailwind CSS 和 Wasm，数据层用 PyTorch、NumPy、gRPC、GraphQL 和 WebSocket。"
    );

    // 3. Cloud-Native / DevOps / Git / CI / Databases / Protocols
    assert_eq!(
        d.apply("在 git lab 开 merge request，建一个 work tree 后 cherry pick，ci cd 构建 docker file 部署到 库伯内提斯 和 k 8 s，监控用 prometheus、grafana、click house、postgres sql、redis、kafka、nginx、o auth、jwt、ssh、toml 和 web hook。"),
        "在 GitLab 开 Merge Request，建一个 worktree 后 cherry-pick，CI/CD 构建 Dockerfile 部署到 Kubernetes 和 K8s，监控用 Prometheus、Grafana、ClickHouse、PostgreSQL、Redis、Kafka、Nginx、OAuth、JWT、SSH、TOML 和 webhook。"
    );

    // 4. Apple / Cross-Platform Development
    assert_eq!(
        d.apply("在 apple silicon 的 mac os 上用 x-code 编译 ios 的 swift ui、app kit、ui kit、core audio、keychain、ns panel、imk 和 xc framework，打包 dmg 或上传 test flight 和 appstore，检查 bundleid。"),
        "在 Apple Silicon 的 macOS 上用 Xcode 编译 iOS 的 SwiftUI、AppKit、UIKit、CoreAudio、Keychain、NSPanel、IMK 和 XCFramework，打包 DMG 或上传 TestFlight 和 App Store，检查 Bundle ID。"
    );
}

#[test]
fn expanded_developer_pack_avoids_false_positives_on_everyday_speech() {
    let d = Dict {
        developer_enabled: true,
        ..Default::default()
    };

    let safe_sentences = [
        // Everyday Chinese including person names and Chinese product names
        "今天下午我们一起去吃火锅，顺便聊聊周末安排。",
        "克劳德·莫奈是法国印象派画家，不是编程工具。",
        "通义千问的中文回答非常自然，不需要强制改成英文。",
        "明天开会前请确认会议室和投影仪都准备好了。",
        // Everyday English words that must NEVER be mangled by short or overly broad aliases
        "Let's go home after Mr. Zhang finishes his prompt reply.",
        "Please contact the travel agent with a token of thanks.",
        "We will commit to the plan and squash any remaining issues.",
        "A, B, and C make up the core team for this quarter.",
        "Open the windows before checking the spring schedule.",
        "This design looks much prettier than the old flask layout.",
        "Run cargo test and check example.net plus utf8mb4 encoding.",
        "Preserve capital, my_api, cloud code, abc++, and sonnet or haiku.",
        "Please do not touch ai, pr, mr, go, ci, cd, gui, tui, or bun.",
        "We need a fast API and an open API for the public portal.",
    ];

    for sentence in safe_sentences {
        assert_eq!(
            d.apply(sentence),
            sentence,
            "Unexpected modification for everyday sentence: {sentence}"
        );
    }
}

#[test]
fn bundled_developer_pack_enforces_hygiene_and_safety_invariants() {
    let terms = Dict::developer_terms();
    assert!(terms.len() <= MAX_ENTRIES);

    // Terms that must never appear as standalone forms because they collide with
    // common English prose, honorifics, or Chinese Pinyin syllables.
    let forbidden: HashSet<&str> = [
        "go",
        "pr",
        "mr",
        "ai",
        "ci",
        "cd",
        "ui",
        "os",
        "gui",
        "tui",
        "bun",
        "rest",
        "agent",
        "prompt",
        "token",
        "commit",
        "squash",
        "rebase",
        "cargo",
        "windows",
        "spring",
        "prettier",
        "sonnet",
        "opus",
        "haiku",
        "克劳德",
        "千问",
    ]
    .into_iter()
    .collect();

    let mut seen_forms = HashSet::new();
    for entry in terms {
        assert!(
            !entry.preferred.starts_with('.'),
            "Leading dot breaks word boundaries: {}",
            entry.preferred
        );
        let pref_lower = entry.preferred.to_lowercase();
        assert!(
            entry.preferred.chars().count() >= 3,
            "Short term risks false positives: {}",
            entry.preferred
        );
        assert!(
            !forbidden.contains(pref_lower.as_str()),
            "Forbidden ambiguous term in pack: {}",
            entry.preferred
        );
        assert!(
            seen_forms.insert(pref_lower.clone()),
            "Duplicate form across entries: {}",
            entry.preferred
        );
        for alias in &entry.aliases {
            assert!(
                !alias.starts_with('.'),
                "Leading dot alias breaks word boundaries: {alias}"
            );
            let alias_lower = alias.to_lowercase();
            assert_ne!(
                alias_lower, pref_lower,
                "Redundant case-only alias `{alias}` for `{}`",
                entry.preferred
            );
            assert!(
                alias.chars().count() >= 3,
                "Short alias risks false positives: {alias}"
            );
            assert!(
                !forbidden.contains(alias_lower.as_str()),
                "Forbidden ambiguous alias in pack: {alias}"
            );
            assert!(
                seen_forms.insert(alias_lower),
                "Duplicate alias across entries: {alias}"
            );
        }
    }
}

#[test]
fn developer_dictionary_load_and_apply_stay_sub_millisecond() {
    // Warm the OnceLock and confirm repeated parsing stays fast as well.
    let terms = Dict::developer_terms();
    assert!(!terms.is_empty());

    let mut dict = Dict {
        developer_enabled: true,
        ..Default::default()
    };
    let utterance = "今天我们用 claude code 和 cursor 重构了 rust、tokio、type script 与 swift ui 模块，并把 docker file 部署到 库伯内提斯 和 k 8 s，确认 postgres sql、click house、o auth 与 web hook 指标正常。";

    // Warm up once, then measure average latency over 200 iterations (preset-only fast path).
    let expected = dict.apply(utterance);
    assert!(expected.contains("Claude Code") && expected.contains("Kubernetes"));
    let iterations = 200u32;
    let start = Instant::now();
    for _ in 0..iterations {
        std::hint::black_box(dict.apply(utterance));
    }
    let avg_preset_only = start.elapsed() / iterations;
    assert!(
        avg_preset_only.as_micros() < 1000,
        "Expected sub-millisecond preset-only apply, got {:?}",
        avg_preset_only
    );

    // Measure with personal entries overriding presets as well.
    dict.upsert("p1".into(), "CustomLang".into(), vec!["rust".into()])
        .unwrap();
    dict.upsert("p2".into(), "ChimeIn".into(), vec!["菜明".into()])
        .unwrap();
    let overridden = dict.apply(utterance);
    assert!(overridden.contains("CustomLang") && !overridden.contains("Rust"));
    let start_mixed = Instant::now();
    for _ in 0..iterations {
        std::hint::black_box(dict.apply(utterance));
    }
    let avg_mixed = start_mixed.elapsed() / iterations;
    assert!(
        avg_mixed.as_micros() < 1000,
        "Expected sub-millisecond mixed apply, got {:?}",
        avg_mixed
    );
}

#[test]
fn staged_import_is_repeatable_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let mut d = Dict::default();
    let input="\u{feff}preferred\taliases\r\nOne\tone1，one2\r\n\nTwo\nOne\nONE1\nOther\tone2\n\tbad\nX\tx1\tx2\nBad\ta,A\nClaude Code\tCloud Code";
    let p = d.preview(input.as_bytes()).unwrap();
    assert_eq!(
        [New, Duplicate, Conflict, Invalid].map(|s| p.count(s)),
        [2, 1, 2, 4]
    );
    drop(p);
    assert!(d.entries.is_empty() && !path.exists());
    d.commit(&path, d.preview(input.as_bytes()).unwrap().merged)
        .unwrap();
    let saved = Dict::load(&path).unwrap();
    assert_eq!(saved.apply("ONE1 one2 two"), "One One Two");
    assert_eq!(saved.preview(input.as_bytes()).unwrap().count(New), 0);
    assert!(d.preview(&[0xff]).is_err());
    assert!(d.preview(&vec![b'a'; MAX_FILE_BYTES + 1]).is_err());
    assert!(d.preview(b"\n").is_err());
    assert_eq!(
        d.preview("文".repeat(MAX_CHARS + 1).as_bytes())
            .unwrap()
            .count(Invalid),
        1
    );
    assert!(d
        .upsert(
            "limit".into(),
            "More".into(),
            (0..=MAX_ALIASES).map(|n| n.to_string()).collect()
        )
        .is_err());
    let too_many = (0..MAX_ENTRIES)
        .map(|n| format!("item{n}\n"))
        .collect::<String>();
    assert!(d.preview(too_many.as_bytes()).is_err());
    assert_eq!(saved, d);
}

#[test]
fn only_exact_loopback_hosts_bypass_remote_consent() {
    use chimein_core::connections::{
        ConnectionProfile, ConsentFeature, PrivacyConsent, ProviderKind,
    };
    for base_url in [
        "http://localhost.example/v1",
        "http://127.0.0.10/v1",
        "http://localhost@other.invalid/",
        "http://[::1].invalid",
    ] {
        let conn = ConnectionProfile {
            id: "id".into(),
            name: "name".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: base_url.into(),
            model: "model".into(),
        };
        assert!(!PrivacyConsent::default().is_authorized(ConsentFeature::Translate, &conn));
    }
}
