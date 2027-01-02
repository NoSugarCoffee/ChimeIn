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
    spacing::apply_cjk_spacing,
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

fn finish_output(
    text: String,
    original_raw: String,
    route_used: RouteUsed,
    auto_space_cjk: bool,
) -> PipelineOutput {
    let final_text = if auto_space_cjk {
        apply_cjk_spacing(&text)
    } else {
        text
    };
    let changed = final_text != original_raw;
    PipelineOutput {
        final_text,
        original_raw,
        changed,
        route_used,
    }
}

/// Runs the complete Milestone 1.1 text processing pipeline between ASR final and host delivery.
pub fn run_v11_pipeline(
    raw_text: &str,
    writing: &WritingConfig,
    auto_space_cjk: bool,
    dict: &PersonalDictionary,
    active_conn: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
    fetch_key: impl Fn(&str) -> Result<Option<String>>,
) -> PipelineOutput {
    run_v11_pipeline_inner(
        raw_text,
        writing,
        auto_space_cjk,
        dict,
        active_conn,
        consent,
        fetch_key,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_v11_pipeline_inner(
    raw_text: &str,
    writing: &WritingConfig,
    auto_space_cjk: bool,
    dict: &PersonalDictionary,
    active_conn: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
    fetch_key: impl Fn(&str) -> Result<Option<String>>,
    force_require_cloud_consent: bool,
) -> PipelineOutput {
    let original_raw = raw_text.to_owned();
    let dict_applied = dict.apply(raw_text);
    let dict_changed = dict_applied != original_raw;
    let passthrough_route = || {
        if dict_changed {
            RouteUsed::DictionaryOnly
        } else {
            RouteUsed::Raw
        }
    };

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
                        return finish_output(
                            dict_applied,
                            original_raw,
                            passthrough_route(),
                            auto_space_cjk,
                        );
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
                            return finish_output(translated, original_raw, route, auto_space_cjk);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            return finish_output(
                                dict_applied,
                                original_raw,
                                RouteUsed::FallbackRaw(e.to_string()),
                                auto_space_cjk,
                            );
                        }
                    }
                }
            }
            // No authorized connection for translation -> stay strictly local/original
            return finish_output(
                dict_applied,
                original_raw,
                passthrough_route(),
                auto_space_cjk,
            );
        }
    }

    // 2. Smart Organization and/or English Proofreading
    if !writing.smart_organization && !writing.english_proofread {
        return finish_output(
            dict_applied,
            original_raw,
            passthrough_route(),
            auto_space_cjk,
        );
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
                return finish_output(
                    dict_applied,
                    original_raw,
                    passthrough_route(),
                    auto_space_cjk,
                );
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
                    return finish_output(edited, original_raw, route, auto_space_cjk);
                }
                Ok(_) => {}
                Err(e) => {
                    // Fallback locally if Smart Organization is enabled, else untouched raw
                    if writing.smart_organization {
                        let local = LocalRuleOrganizer::organize(&dict_applied);
                        return finish_output(
                            local,
                            original_raw,
                            RouteUsed::FallbackRaw(e.to_string()),
                            auto_space_cjk,
                        );
                    }
                    return finish_output(
                        dict_applied,
                        original_raw,
                        RouteUsed::FallbackRaw(e.to_string()),
                        auto_space_cjk,
                    );
                }
            }
        }
    }

    // Offline fallback: deterministic Smart Organization runs locally without any LLM
    if writing.smart_organization {
        let organized = LocalRuleOrganizer::organize(&dict_applied);
        return finish_output(
            organized,
            original_raw,
            RouteUsed::LocalRules,
            auto_space_cjk,
        );
    }

    finish_output(
        dict_applied,
        original_raw,
        passthrough_route(),
        auto_space_cjk,
    )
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

fn build_endpoint_url(conn: &ConnectionProfile) -> String {
    let base = conn.normalized_base_url();
    match conn.kind {
        ProviderKind::OpenAiCompatible | ProviderKind::LocalOllama => {
            if base.ends_with("/chat/completions") {
                base
            } else {
                format!("{base}/chat/completions")
            }
        }
        ProviderKind::Anthropic => {
            if base.ends_with("/messages") {
                base
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            }
        }
    }
}

const MAX_ERROR_DETAIL_CHARS: usize = 160;

fn extract_provider_error_message(resp_body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(resp_body).ok()?;
    let raw = parsed
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| parsed.pointer("/0/error/message").and_then(Value::as_str))
        .or_else(|| parsed.get("error").and_then(Value::as_str))
        .or_else(|| parsed.get("message").and_then(Value::as_str))
        .or_else(|| parsed.get("detail").and_then(Value::as_str))?;
    Some(raw.to_owned())
}

fn split_edge_punct(token: &str) -> (&str, &str, &str) {
    let leading_len = token
        .bytes()
        .take_while(|b| matches!(b, b'"' | b'\'' | b'(' | b'[' | b'{' | b'`'))
        .count();
    let rest = &token[leading_len..];
    let trailing_len = rest
        .bytes()
        .rev()
        .take_while(|b| {
            matches!(
                b,
                b'"' | b'\'' | b')' | b']' | b'}' | b',' | b';' | b'.' | b'`'
            )
        })
        .count();
    let core_end = rest.len().saturating_sub(trailing_len);
    (&token[..leading_len], &rest[..core_end], &rest[core_end..])
}

fn looks_like_api_key(token: &str) -> bool {
    if token.len() < 6 {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    lower.starts_with("sk-")
        || token.starts_with("AIza")
        || lower.starts_with("rk-")
        || lower.starts_with("pk-")
}

fn redact_inline_secret(core: &str) -> Option<String> {
    let idx = core.find(['=', ':'])?;
    let sep = &core[idx..idx + 1];
    let lhs = &core[..idx];
    let rhs = &core[idx + 1..];
    if rhs.is_empty() {
        return None;
    }
    let lhs_lower = lhs.to_ascii_lowercase();
    let sensitive_lhs = matches!(
        lhs_lower.as_str(),
        "authorization"
            | "x-api-key"
            | "api_key"
            | "apikey"
            | "api-key"
            | "token"
            | "access_token"
            | "secret"
            | "key"
    );
    if sensitive_lhs || looks_like_api_key(rhs) {
        Some(format!("{lhs}{sep}[redacted]"))
    } else {
        None
    }
}

fn sanitize_error_detail(raw: &str, api_key: Option<&str>) -> Option<String> {
    let scrubbed = match api_key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(key) => raw.replace(key, "[redacted]"),
        None => raw.to_owned(),
    };

    let mut collapsed = String::with_capacity(scrubbed.len());
    let mut prev_space = true;
    for ch in scrubbed.chars() {
        if ch.is_whitespace() || ch.is_control() {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    let collapsed = collapsed.trim();
    if collapsed.is_empty() {
        return None;
    }

    let mut out = Vec::new();
    let mut redact_next = false;
    for token in collapsed.split(' ') {
        if token.is_empty() {
            continue;
        }
        let (prefix, core, suffix) = split_edge_punct(token);
        let lower = core.to_ascii_lowercase();
        let lower_no_colon = lower.trim_end_matches(':');
        if redact_next {
            if lower_no_colon == "bearer" {
                out.push(token.to_owned());
                continue;
            }
            if !core.is_empty() {
                out.push(format!("{prefix}[redacted]{suffix}"));
            } else {
                out.push(token.to_owned());
            }
            redact_next = false;
            continue;
        }
        if matches!(lower_no_colon, "bearer" | "authorization" | "x-api-key") {
            out.push(token.to_owned());
            redact_next = true;
            continue;
        }
        if let Some(redacted) = redact_inline_secret(core) {
            out.push(format!("{prefix}{redacted}{suffix}"));
            continue;
        }
        if looks_like_api_key(core) {
            out.push(format!("{prefix}[redacted]{suffix}"));
            continue;
        }
        out.push(token.to_owned());
    }

    let mut cleaned = out.join(" ");
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.chars().count() > MAX_ERROR_DETAIL_CHARS {
        let mut truncated: String = cleaned.chars().take(MAX_ERROR_DETAIL_CHARS - 1).collect();
        while truncated.ends_with(' ') {
            truncated.pop();
        }
        truncated.push('…');
        cleaned = truncated;
    }
    Some(cleaned)
}

fn format_http_error(status: u16, resp_body: &str, api_key: Option<&str>) -> String {
    match extract_provider_error_message(resp_body)
        .and_then(|msg| sanitize_error_detail(&msg, api_key))
    {
        Some(detail) => format!("Provider returned HTTP {status}: {detail}"),
        None => format!("Provider returned HTTP {status}"),
    }
}

fn invoke_raw_chat(
    conn: &ConnectionProfile,
    api_key: Option<&str>,
    system: &str,
    user: &str,
) -> Result<String> {
    conn.validate()?;
    let endpoint = build_endpoint_url(conn);
    let (body, headers) = match conn.kind {
        ProviderKind::OpenAiCompatible | ProviderKind::LocalOllama => {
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
            (payload.to_string(), hdrs)
        }
        ProviderKind::Anthropic => {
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
            (payload.to_string(), hdrs)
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
        bail!("{}", format_http_error(status, resp_body, api_key));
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
        assert_eq!(
            body["messages"],
            json!([
                {"role":"system", "content":"Connectivity check. Reply with the single word OK."},
                {"role":"user", "content":"OK"}
            ])
        );
        assert!(!consent.any_cloud_enabled());

        // 2. With all consent OFF, translation request makes ZERO cloud HTTP calls
        let out_no_consent = run_v11_pipeline_inner(
            "明天三点确认一下 API，翻译一下。",
            &writing,
            true,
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
            true,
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
            true,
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
            true,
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
            true,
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
            run_v11_pipeline(
                raw,
                &writing,
                true,
                dict,
                None,
                &PrivacyConsent::default(),
                |_| panic!("offline processing requested a key"),
            )
        };
        let edited = run(&dict);
        assert_eq!(edited.original_raw, raw);
        assert!(edited.changed);
        assert_eq!(edited.route_used, RouteUsed::LocalRules);
        assert_eq!(edited.final_text, "Cedar and LisaJane");
        assert!(dict.remove("1"));
        assert_eq!(run(&dict).final_text, "Lisa and LisaJane");
    }

    #[test]
    fn auto_space_cjk_applies_offline_with_dictionary_local_rules_and_llm_output() {
        let dict = PersonalDictionary {
            developer_enabled: true,
            ..PersonalDictionary::default()
        };

        // 1. Ordinary offline dictation (Smart Organization OFF) + dictionary
        let raw = "用克劳德代码核对20条API日志";
        let spaced = run_v11_pipeline(
            raw,
            &WritingConfig::default(),
            true,
            &dict,
            None,
            &PrivacyConsent::default(),
            |_| panic!("unexpected key lookup"),
        );
        assert_eq!(spaced.final_text, "用 Claude Code 核对 20 条 API 日志");
        assert_eq!(spaced.original_raw, raw);
        assert!(spaced.changed);

        // Toggle OFF preserves dictionary-only output without adding CJK spaces
        let unspaced = run_v11_pipeline(
            raw,
            &WritingConfig::default(),
            false,
            &dict,
            None,
            &PrivacyConsent::default(),
            |_| panic!("unexpected key lookup"),
        );
        assert_eq!(unspaced.final_text, "用Claude Code核对20条API日志");

        // Toggle OFF with no dictionary preserves raw verbatim
        let verbatim = run_v11_pipeline(
            "明天3点核对API",
            &WritingConfig::default(),
            false,
            &PersonalDictionary::default(),
            None,
            &PrivacyConsent::default(),
            |_| panic!("unexpected key lookup"),
        );
        assert_eq!(verbatim.final_text, "明天3点核对API");
        assert!(!verbatim.changed);

        // 2. Offline Smart Organization (LocalRuleOrganizer) + auto-spacing
        let org_cfg = WritingConfig {
            smart_organization: true,
            ..Default::default()
        };
        let org_spaced = run_v11_pipeline(
            "嗯，明天3点，不，4点核对API。",
            &org_cfg,
            true,
            &PersonalDictionary::default(),
            None,
            &PrivacyConsent::default(),
            |_| panic!("unexpected key lookup"),
        );
        assert_eq!(org_spaced.final_text, "明天 4 点核对 API。");

        // 3. LLM output that omits spaces still gets spaced when toggle is ON
        let resp = json!({
            "choices": [{
                "message": { "content": "明天3点核对API" }
            }]
        })
        .to_string();
        let (base_url, _, _) = start_mock_server(200, resp);
        let conn = ConnectionProfile {
            id: "mock-space".into(),
            name: "Mock".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "editor".into(),
        };
        let mut consent = PrivacyConsent::default();
        consent.set_feature_consent(ConsentFeature::Organize, true, &conn);
        let llm_spaced = run_v11_pipeline_inner(
            "嗯，明天3点核对API",
            &org_cfg,
            true,
            &PersonalDictionary::default(),
            Some(&conn),
            &consent,
            |_| Ok(Some("sk-test".into())),
            true,
        );
        assert_eq!(llm_spaced.final_text, "明天 3 点核对 API");

        let llm_unspaced = run_v11_pipeline_inner(
            "嗯，明天3点核对API",
            &org_cfg,
            false,
            &PersonalDictionary::default(),
            Some(&conn),
            &consent,
            |_| Ok(Some("sk-test".into())),
            true,
        );
        assert_eq!(llm_unspaced.final_text, "明天3点核对API");
    }

    #[test]
    fn endpoint_url_preserves_version_path_with_and_without_trailing_slash() {
        let cases = [
            (
                ProviderKind::OpenAiCompatible,
                "https://openrouter.ai/api/v1",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                ProviderKind::OpenAiCompatible,
                "https://openrouter.ai/api/v1/",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                ProviderKind::OpenAiCompatible,
                "https://openrouter.ai/api/v1/chat/completions",
                "https://openrouter.ai/api/v1/chat/completions",
            ),
            (
                ProviderKind::OpenAiCompatible,
                "https://api.openai.com/v1",
                "https://api.openai.com/v1/chat/completions",
            ),
            (
                ProviderKind::OpenAiCompatible,
                "https://api.openai.com/v1/",
                "https://api.openai.com/v1/chat/completions",
            ),
            (
                ProviderKind::OpenAiCompatible,
                "https://generativelanguage.googleapis.com/v1beta/openai",
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            ),
            (
                ProviderKind::OpenAiCompatible,
                "https://generativelanguage.googleapis.com/v1beta/openai/",
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            ),
            (
                ProviderKind::Anthropic,
                "https://api.anthropic.com",
                "https://api.anthropic.com/v1/messages",
            ),
            (
                ProviderKind::Anthropic,
                "https://api.anthropic.com/v1/",
                "https://api.anthropic.com/v1/messages",
            ),
            (
                ProviderKind::Anthropic,
                "https://api.anthropic.com/v1/messages",
                "https://api.anthropic.com/v1/messages",
            ),
        ];

        for (kind, base_url, expected) in cases {
            let conn = ConnectionProfile {
                id: "url-test".into(),
                name: "Test".into(),
                kind,
                base_url: base_url.into(),
                model: "google/gemini-3.8-flash".into(),
            };
            assert_eq!(build_endpoint_url(&conn), expected, "{base_url}");
        }
    }

    #[test]
    fn curl_request_preserves_api_v1_path_with_and_without_trailing_slash() {
        let resp = json!({
            "choices": [{
                "message": { "content": "OK" }
            }]
        })
        .to_string();
        let (v1_url, _, bodies) = start_mock_server(200, resp);
        let origin = v1_url.trim_end_matches("/v1");
        for suffix in ["/api/v1", "/api/v1/"] {
            let conn = ConnectionProfile {
                id: "path-check".into(),
                name: "OpenRouter Mock".into(),
                kind: ProviderKind::OpenAiCompatible,
                base_url: format!("{origin}{suffix}"),
                model: "google/gemini-3.8-flash".into(),
            };
            let res = test_connection(&conn, Some("sk-or-v1-test")).unwrap();
            assert_eq!(res.preview, "OK");
        }
        let captured = bodies.lock().unwrap();
        assert_eq!(captured.len(), 2);
        for req in captured.iter() {
            assert!(
                req.starts_with("POST /api/v1/chat/completions HTTP/"),
                "unexpected request line: {req}"
            );
        }
    }

    #[test]
    fn http_error_surfaces_sanitized_json_message_and_redacts_secrets() {
        let openrouter_404 = json!({
            "error": {
                "message": "No endpoints found for google/gemini-2.5-flash.",
                "code": 404
            }
        })
        .to_string();
        let (err_url, _, _) = start_mock_server(404, openrouter_404);
        let conn = ConnectionProfile {
            id: "or-404".into(),
            name: "OpenRouter".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: err_url,
            model: "google/gemini-2.5-flash".into(),
        };
        let err = test_connection(&conn, Some("sk-or-v1-live-secret"))
            .unwrap_err()
            .to_string();
        assert_eq!(
            err,
            "Provider returned HTTP 404: No endpoints found for google/gemini-2.5-flash."
        );

        let leaked_key_body = json!({
            "error": {
                "message": "Incorrect API key provided: sk-or-v1-secret123456\nAuthorization: Bearer topsecret999 x-api-key: sk-ant-999999 custom=my-custom-secret"
            }
        })
        .to_string();
        let redacted = format_http_error(401, &leaked_key_body, Some("my-custom-secret"));
        assert!(redacted.starts_with("Provider returned HTTP 401: "));
        assert!(!redacted.contains("sk-or-v1-secret123456"));
        assert!(!redacted.contains("topsecret999"));
        assert!(!redacted.contains("sk-ant-999999"));
        assert!(!redacted.contains("my-custom-secret"));
        assert!(redacted.contains("[redacted]"));
        assert!(!redacted.contains('\n'));

        let long_msg = "模型不可用：".repeat(60);
        let long_body = json!({ "error": { "message": long_msg } }).to_string();
        let truncated = format_http_error(400, &long_body, None);
        let detail = truncated
            .strip_prefix("Provider returned HTTP 400: ")
            .unwrap();
        assert!(detail.chars().count() <= MAX_ERROR_DETAIL_CHARS);
        assert!(detail.ends_with('…'));

        assert_eq!(
            format_http_error(502, "<html>Bad Gateway</html>", None),
            "Provider returned HTTP 502"
        );
    }
}

#[cfg(test)]
mod dictionary_tests;
