//! Milestone 1.1 Text Processing Pipeline & BYOK / Local LLM HTTP Adapters (`M115-M118`).
//!
//! Security & privacy invariants:
//! - API keys are passed to `/usr/bin/curl` exclusively via stdin (`-K -`),
//!   never on the command line or in logs.
//! - Cloud calls require active per-feature `PrivacyConsent` matching the exact
//!   destination fingerprint.
//! - Any provider error or 8 s timeout falls back cleanly to local/raw text and
//!   never fails over to another provider.

use anyhow::{bail, Context, Result};
use chimein_core::{
    connections::{ConnectionProfile, ConsentFeature, PrivacyConsent, ProviderKind},
    dictionary::PersonalDictionary,
    processor::TextTask,
    writing::{build_llm_prompts, detect_explicit_translation, LocalRuleOrganizer, WritingConfig},
};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
    time::Instant,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteUsed {
    Raw,
    DictionaryOnly,
    LocalRules,
    LocalLlm(String),
    ByokCloud(String),
    FallbackRaw(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineOutput {
    pub final_text: String,
    pub original_raw: String,
    pub changed: bool,
    pub route_used: RouteUsed,
}

#[derive(Clone, Debug)]
pub struct TestConnectionResult {
    pub elapsed_ms: u128,
    pub preview: String,
}

/// Runs the complete Milestone 1.1 text processing pipeline between ASR final and host delivery.
pub fn run_v11_pipeline(
    raw_text: &str,
    writing: &WritingConfig,
    dict: &PersonalDictionary,
    active_conn: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
    fetch_key: impl Fn(&str) -> Result<Option<String>>,
) -> PipelineOutput {
    run_v11_pipeline_inner(
        raw_text,
        writing,
        dict,
        active_conn,
        consent,
        fetch_key,
        false,
    )
}

fn run_v11_pipeline_inner(
    raw_text: &str,
    writing: &WritingConfig,
    dict: &PersonalDictionary,
    active_conn: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
    fetch_key: impl Fn(&str) -> Result<Option<String>>,
    force_require_cloud_consent: bool,
) -> PipelineOutput {
    let original_raw = raw_text.to_owned();
    let dict_applied = dict.apply(raw_text);
    let dict_changed = dict_applied != original_raw;

    // Translate the corrected source before any other writing tool.
    if writing.explicit_translation {
        if let Some(source) = detect_explicit_translation(&dict_applied) {
            if let Some(conn) = active_conn {
                let authorized = is_authorized_checked(
                    consent,
                    ConsentFeature::Translate,
                    conn,
                    force_require_cloud_consent,
                );
                if authorized {
                    let Ok(key) = fetch_key(&conn.id) else {
                        return PipelineOutput {
                            final_text: dict_applied,
                            original_raw,
                            changed: dict_changed,
                            route_used: if dict_changed {
                                RouteUsed::DictionaryOnly
                            } else {
                                RouteUsed::Raw
                            },
                        };
                    };
                    let task = TextTask::Translate {
                        target_lang: writing.translation_target.clone(),
                    };
                    match invoke_llm(conn, key.as_deref(), &task, &source, false) {
                        Ok(translated) if !translated.trim().is_empty() => {
                            let route = if conn.is_local_loopback() && !force_require_cloud_consent
                            {
                                RouteUsed::LocalLlm(conn.name.clone())
                            } else {
                                RouteUsed::ByokCloud(conn.name.clone())
                            };
                            return PipelineOutput {
                                changed: translated != original_raw,
                                final_text: translated,
                                original_raw,
                                route_used: route,
                            };
                        }
                        Ok(_) => {}
                        Err(e) => {
                            return PipelineOutput {
                                final_text: dict_applied,
                                original_raw,
                                changed: dict_changed,
                                route_used: RouteUsed::FallbackRaw(e.to_string()),
                            };
                        }
                    }
                }
            }
            // No authorized connection for translation -> stay strictly local/original
            return PipelineOutput {
                final_text: dict_applied,
                original_raw,
                changed: dict_changed,
                route_used: if dict_changed {
                    RouteUsed::DictionaryOnly
                } else {
                    RouteUsed::Raw
                },
            };
        }
    }

    // 2. Smart Organization and/or English Proofreading
    if !writing.smart_organization && !writing.english_proofread {
        return PipelineOutput {
            final_text: dict_applied,
            original_raw,
            changed: dict_changed,
            route_used: if dict_changed {
                RouteUsed::DictionaryOnly
            } else {
                RouteUsed::Raw
            },
        };
    }

    // Determine whether an authorized LLM connection can handle the requested mode(s)
    if let Some(conn) = active_conn {
        let org_ok = !writing.smart_organization
            || is_authorized_checked(
                consent,
                ConsentFeature::Organize,
                conn,
                force_require_cloud_consent,
            );
        let en_ok = !writing.english_proofread
            || is_authorized_checked(
                consent,
                ConsentFeature::ProofreadEn,
                conn,
                force_require_cloud_consent,
            );

        if org_ok && en_ok {
            let Ok(key) = fetch_key(&conn.id) else {
                return PipelineOutput {
                    final_text: dict_applied,
                    original_raw,
                    changed: dict_changed,
                    route_used: if dict_changed {
                        RouteUsed::DictionaryOnly
                    } else {
                        RouteUsed::Raw
                    },
                };
            };
            let (task, also_en) = if writing.smart_organization {
                (TextTask::Organize, writing.english_proofread)
            } else {
                (TextTask::ProofreadEn, false)
            };
            match invoke_llm(conn, key.as_deref(), &task, &dict_applied, also_en) {
                Ok(edited) if !edited.trim().is_empty() => {
                    let route = if conn.is_local_loopback() && !force_require_cloud_consent {
                        RouteUsed::LocalLlm(conn.name.clone())
                    } else {
                        RouteUsed::ByokCloud(conn.name.clone())
                    };
                    return PipelineOutput {
                        changed: edited != original_raw,
                        final_text: edited,
                        original_raw,
                        route_used: route,
                    };
                }
                Ok(_) => {}
                Err(e) => {
                    // Fallback locally if Smart Organization is enabled, else untouched raw
                    if writing.smart_organization {
                        let local = LocalRuleOrganizer::organize(&dict_applied);
                        return PipelineOutput {
                            changed: local != original_raw,
                            final_text: local,
                            original_raw,
                            route_used: RouteUsed::FallbackRaw(e.to_string()),
                        };
                    }
                    return PipelineOutput {
                        final_text: dict_applied,
                        original_raw,
                        changed: dict_changed,
                        route_used: RouteUsed::FallbackRaw(e.to_string()),
                    };
                }
            }
        }
    }

    // Offline fallback: deterministic Smart Organization runs locally without any LLM
    if writing.smart_organization {
        let organized = LocalRuleOrganizer::organize(&dict_applied);
        let changed = organized != original_raw;
        return PipelineOutput {
            final_text: organized,
            original_raw,
            changed,
            route_used: RouteUsed::LocalRules,
        };
    }

    PipelineOutput {
        final_text: dict_applied,
        original_raw,
        changed: dict_changed,
        route_used: if dict_changed {
            RouteUsed::DictionaryOnly
        } else {
            RouteUsed::Raw
        },
    }
}

fn is_authorized_checked(
    consent: &PrivacyConsent,
    feature: ConsentFeature,
    conn: &ConnectionProfile,
    force_require_cloud_consent: bool,
) -> bool {
    if !force_require_cloud_consent {
        return consent.is_authorized(feature, conn);
    }
    let id_ok = consent.authorized_connection_id.as_deref() == Some(conn.id.as_str());
    let fp_ok = consent.authorized_destination_fingerprint.as_deref()
        == Some(conn.destination_fingerprint().as_str());
    if !(id_ok && fp_ok) {
        return false;
    }
    match feature {
        ConsentFeature::Organize => consent.allow_organize,
        ConsentFeature::ProofreadEn => consent.allow_proofread_en,
        ConsentFeature::Translate => consent.allow_translate,
    }
}

/// Tests reachability of a connection using a fixed, non-personal sample (`M118`).
/// Never sends drafts, clipboard content, or dictionary entries, and grants zero consent.
pub fn test_connection(
    conn: &ConnectionProfile,
    api_key: Option<&str>,
) -> Result<TestConnectionResult> {
    conn.validate()?;
    let start = Instant::now();
    let reply = invoke_raw_chat(
        conn,
        api_key,
        "Connectivity check. Reply with the single word OK.",
        "OK",
    )?;
    let preview = reply.trim().chars().take(48).collect();
    Ok(TestConnectionResult {
        elapsed_ms: start.elapsed().as_millis(),
        preview,
    })
}

fn invoke_llm(
    conn: &ConnectionProfile,
    api_key: Option<&str>,
    task: &TextTask,
    input: &str,
    also_proofread_en: bool,
) -> Result<String> {
    let (system, user) = build_llm_prompts(task, input, also_proofread_en);
    let reply = invoke_raw_chat(conn, api_key, &system, &user)?;
    Ok(strip_wrapping_tags(&reply))
}

fn strip_wrapping_tags(s: &str) -> String {
    let trimmed = s.trim();
    trimmed
        .strip_prefix("<dictated_text>")
        .and_then(|rest| rest.strip_suffix("</dictated_text>"))
        .map(|inner| inner.trim().to_owned())
        .unwrap_or_else(|| trimmed.to_owned())
}

fn invoke_raw_chat(
    conn: &ConnectionProfile,
    api_key: Option<&str>,
    system: &str,
    user: &str,
) -> Result<String> {
    conn.validate()?;
    let base = conn.normalized_base_url();
    let (endpoint, body, headers) = match conn.kind {
        ProviderKind::OpenAiCompatible | ProviderKind::LocalOllama => {
            let endpoint = if base.ends_with("/chat/completions") {
                base
            } else {
                format!("{base}/chat/completions")
            };
            let payload = json!({
                "model": conn.model.trim(),
                "temperature": 0.0,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user}
                ]
            });
            let mut hdrs = vec!["Content-Type: application/json".to_owned()];
            if let Some(k) = api_key.filter(|k| !k.trim().is_empty()) {
                hdrs.push(format!("Authorization: Bearer {}", k.trim()));
            }
            (endpoint, payload.to_string(), hdrs)
        }
        ProviderKind::Anthropic => {
            let endpoint = if base.ends_with("/messages") {
                base
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            };
            let key = api_key
                .filter(|k| !k.trim().is_empty())
                .context("Anthropic API key missing in Keychain")?;
            let payload = json!({
                "model": conn.model.trim(),
                "max_tokens": 1024,
                "temperature": 0.0,
                "system": system,
                "messages": [
                    {"role": "user", "content": user}
                ]
            });
            let hdrs = vec![
                "Content-Type: application/json".to_owned(),
                format!("x-api-key: {}", key.trim()),
                "anthropic-version: 2023-06-01".to_owned(),
            ];
            (endpoint, payload.to_string(), hdrs)
        }
    };

    // Pass URL, headers, and JSON body via curl stdin config (-K -) so API keys
    // never appear in command-line argv (`ps`) or log files.
    let mut cfg = String::new();
    cfg.push_str(&format!("url = \"{}\"\n", escape_curl(&endpoint)));
    cfg.push_str("request = \"POST\"\n");
    cfg.push_str("max-time = 8\n");
    cfg.push_str("silent\n");
    cfg.push_str("show-error\n");
    cfg.push_str("write-out = \"\\n%{http_code}\"\n");
    for h in headers {
        cfg.push_str(&format!("header = \"{}\"\n", escape_curl(&h)));
    }
    cfg.push_str(&format!("data-raw = \"{}\"\n", escape_curl(&body)));

    let mut command = Command::new("/usr/bin/curl");
    command.args(["-q", "--globoff"]);
    if conn.is_local_loopback() {
        command.args(["--noproxy", "*"]);
    }
    let mut child = command
        .args(["-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to spawn curl")?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(cfg.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("Provider request failed");
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let (resp_body, status_line) = stdout
        .rsplit_once('\n')
        .context("Malformed curl response")?;
    let status: u16 = status_line.trim().parse().unwrap_or(0);
    if !(200..300).contains(&status) {
        bail!("Provider returned HTTP {status}");
    }

    let parsed: Value = serde_json::from_str(resp_body).context("Invalid provider JSON")?;
    let text = match conn.kind {
        ProviderKind::OpenAiCompatible | ProviderKind::LocalOllama => parsed
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .context("Missing choices[0].message.content")?
            .to_owned(),
        ProviderKind::Anthropic => parsed
            .pointer("/content/0/text")
            .and_then(|v| v.as_str())
            .context("Missing content[0].text")?
            .to_owned(),
    };
    Ok(text)
}

fn escape_curl(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        },
        thread,
    };

    pub(super) fn start_mock_server(
        response_status: u16,
        response_json: String,
    ) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let hits_c = hits.clone();
        let bodies_c = bodies.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                hits_c.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut content_len = 0usize;
                let mut req_headers = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                    req_headers.push_str(&line);
                }
                let mut body = vec![0u8; content_len];
                let _ = reader.read_exact(&mut body);
                let combined = format!("{req_headers}\n{}", String::from_utf8_lossy(&body));
                bodies_c.lock().unwrap().push(combined);

                let mut w = stream;
                let reply = format!(
                    "HTTP/1.1 {response_status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_json.len(),
                    response_json
                );
                let _ = w.write_all(reply.as_bytes());
                let _ = w.flush();
            }
        });
        (format!("http://127.0.0.1:{}/v1", addr.port()), hits, bodies)
    }

    /// M118: End-to-end mock HTTP verification of fail-closed per-feature consent,
    /// destination-change revocation, selective translation routing, and HTTP 500 fallback.
    #[test]
    fn m118_consent_gating_with_real_mock_http_server() {
        let resp = json!({
            "choices": [{
                "message": { "content": "Confirm the API at 3 PM tomorrow." }
            }]
        })
        .to_string();
        let (base_url, hits, bodies) = start_mock_server(200, resp);

        let mut conn = ConnectionProfile {
            id: "mock-openai".into(),
            name: "Mock OpenAI".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "gpt-4o-mini".into(),
        };
        let mut consent = PrivacyConsent::default();
        let dict = PersonalDictionary::default();
        let writing = WritingConfig {
            smart_organization: true,
            english_proofread: false,
            explicit_translation: true,
            translation_target: "English".into(),
        };

        // 1. Test connection works with fixed sample and grants ZERO consent
        let test_res = test_connection(&conn, Some("sk-mock-secret")).unwrap();
        assert!(!test_res.preview.is_empty());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(bodies.lock().unwrap()[0].contains("Authorization: Bearer sk-mock-secret"));
        let request = bodies.lock().unwrap()[0].clone();
        let (_, body) = request.split_once("\n\n").unwrap();
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["messages"], json!([
            {"role":"system", "content":"Connectivity check. Reply with the single word OK."},
            {"role":"user", "content":"OK"}
        ]));
        assert!(!consent.any_cloud_enabled());

        // 2. With all consent OFF, translation request makes ZERO cloud HTTP calls
        let out_no_consent = run_v11_pipeline_inner(
            "明天三点确认一下 API，翻译一下。",
            &writing,
            &dict,
            Some(&conn),
            &consent,
            |_| Ok(Some("sk-mock-secret".into())),
            true,
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "Zero user text sent while consent off"
        );
        assert_eq!(
            out_no_consent.final_text,
            "明天三点确认一下 API，翻译一下。"
        );

        // 3. Authorize TRANSLATE ONLY -> Smart Organization stays strictly local!
        consent.set_feature_consent(ConsentFeature::Translate, true, &conn);
        let org_out = run_v11_pipeline_inner(
            "嗯，明天三点，不，四点开会。",
            &writing,
            &dict,
            Some(&conn),
            &consent,
            |_| Ok(Some("sk-mock-secret".into())),
            true,
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "Organize must stay local when only Translate is authorized"
        );
        assert_eq!(org_out.final_text, "明天四点开会。");
        assert_eq!(org_out.route_used, RouteUsed::LocalRules);

        // 4. Explicit translation DOES call mock server and preserves original_raw
        let trans_out = run_v11_pipeline_inner(
            "明天三点确认一下 API，翻译一下。",
            &writing,
            &dict,
            Some(&conn),
            &consent,
            |_| Ok(Some("sk-mock-secret".into())),
            true,
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(trans_out.final_text, "Confirm the API at 3 PM tomorrow.");
        assert_eq!(trans_out.original_raw, "明天三点确认一下 API，翻译一下。");
        assert!(trans_out.changed);

        // 5. Changing model invalidates fingerprint -> zero calls until re-authorized
        conn.model = "gpt-4.1-mini".into();
        let blocked = run_v11_pipeline_inner(
            "明天三点确认一下 API，翻译一下。",
            &writing,
            &dict,
            Some(&conn),
            &consent,
            |_| Ok(Some("sk-mock-secret".into())),
            true,
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "Destination change must revoke consent"
        );
        assert_eq!(blocked.final_text, "明天三点确认一下 API，翻译一下。");
    }

    #[test]
    fn m118_anthropic_protocol_and_http_500_fallback_to_raw() {
        let resp = json!({
            "content": [{ "type": "text", "text": "OK" }]
        })
        .to_string();
        let (base_url, _hits, bodies) = start_mock_server(200, resp);
        let conn = ConnectionProfile {
            id: "mock-claude".into(),
            name: "Mock Claude".into(),
            kind: ProviderKind::Anthropic,
            base_url,
            model: "claude-3-5-haiku".into(),
        };
        let res = test_connection(&conn, Some("sk-ant-test")).unwrap();
        assert_eq!(res.preview, "OK");
        let captured = &bodies.lock().unwrap()[0];
        assert!(captured.contains("x-api-key: sk-ant-test"));
        assert!(captured.contains("anthropic-version: 2023-06-01"));

        // HTTP 500 -> graceful fallback to raw text
        let (err_url, _, _) = start_mock_server(500, r#"{"error":"boom"}"#.into());
        let err_conn = ConnectionProfile {
            id: "err-1".into(),
            name: "Err Provider".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: err_url,
            model: "gpt-4o-mini".into(),
        };
        let mut consent = PrivacyConsent::default();
        consent.set_feature_consent(ConsentFeature::Translate, true, &err_conn);
        let writing = WritingConfig {
            smart_organization: false,
            english_proofread: false,
            explicit_translation: true,
            translation_target: "English".into(),
        };
        let out = run_v11_pipeline_inner(
            "保留原文，翻译一下",
            &writing,
            &PersonalDictionary::default(),
            Some(&err_conn),
            &consent,
            |_| Ok(Some("sk-err".into())),
            true,
        );
        assert_eq!(out.final_text, "保留原文，翻译一下");
        assert!(matches!(out.route_used, RouteUsed::FallbackRaw(_)));
    }

    #[test]
    fn offline_dictionary_then_organizer_preserves_original_and_never_reads_a_key() {
        let mut dict = PersonalDictionary::default();
        dict.upsert("1".into(), "Cedar".into(), vec!["Lisa".into()])
            .unwrap();
        let writing = WritingConfig {
            smart_organization: true,
            ..Default::default()
        };
        let raw = "嗯，Lisa and LisaJane";
        let run = |dict: &PersonalDictionary| {
            run_v11_pipeline(raw, &writing, dict, None, &PrivacyConsent::default(), |_| {
                panic!("offline processing requested a key")
            })
        };
        let edited = run(&dict);
        assert_eq!(edited.original_raw, raw);
        assert!(edited.changed);
        assert_eq!(edited.route_used, RouteUsed::LocalRules);
        assert_eq!(edited.final_text, "Cedar and LisaJane");
        assert!(dict.remove("1"));
        assert_eq!(run(&dict).final_text, "Lisa and LisaJane");
    }
}

#[cfg(test)]
mod dictionary_tests;
