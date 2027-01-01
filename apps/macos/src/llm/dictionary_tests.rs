use super::*;
use chimein_core::session::SessionEngine;
use std::sync::atomic::Ordering;

#[test]
fn accepted_habit_keeps_the_corrected_spelling_in_organization() {
    let mut dict = PersonalDictionary::default();
    dict.learn_voice_alias(
        "ChimeIn",
        "吃没",
        chimein_core::dictionary::EntrySource::TypingHabit,
        3,
    )
    .unwrap();
    let writing = WritingConfig {
        smart_organization: true,
        ..Default::default()
    };
    let result = run_v11_pipeline(
        "吃没",
        &writing,
        false,
        &dict,
        None,
        &PrivacyConsent::default(),
        |_| panic!("unexpected key request"),
    );
    assert_eq!(result.final_text, "ChimeIn");
}

#[test]
fn switching_the_pack_changes_only_the_final_submission() {
    let mut dict = PersonalDictionary::default();
    let raw = "用克劳德代码和claudecode，保留 Google Cloud Code。";
    for enabled in [false, true, false] {
        dict.developer_enabled = enabled;
        let mut session = SessionEngine::default();
        session.begin().unwrap();
        assert!(session.finishing(Instant::now()));
        let result = run_v11_pipeline(
            raw,
            &WritingConfig::default(),
            false,
            &dict,
            None,
            &PrivacyConsent::default(),
            |_| panic!("unexpected key request"),
        );
        assert_eq!(result.original_raw, raw);
        let expected = if enabled {
            "用Claude Code和Claude Code，保留 Google Cloud Code。"
        } else {
            raw
        };
        assert_eq!(session.submit(result.final_text), Some((expected, false)));
        assert!(session.submit("duplicate".into()).is_none());
    }
}

#[test]
fn only_current_corrected_text_reaches_both_providers() {
    use ConsentFeature::*;
    for kind in [ProviderKind::OpenAiCompatible, ProviderKind::Anthropic] {
        let (url, hits, requests) = tests::start_mock_server(
            200,
            json!({"content":[{"text":"edited"}],"choices":[{"message":{"content":"edited"}}]})
                .to_string(),
        );
        let conn = ConnectionProfile {
            id: "active".into(),
            name: "Test".into(),
            kind,
            base_url: url,
            model: "test".into(),
        };
        let mut dict = PersonalDictionary::default()
            .preview(b"preferred\taliases\nPrivateCanary\tUnrelatedAlias\nVisibleName\tHeardName")
            .unwrap()
            .merged;
        for feature in [Organize, ProofreadEn, Translate] {
            let cfg = WritingConfig {
                smart_organization: feature == Organize,
                english_proofread: feature == ProofreadEn,
                explicit_translation: feature == Translate,
                ..Default::default()
            };
            let mut consent = PrivacyConsent::default();
            let input = if feature == Translate {
                "HeardName translate this"
            } else {
                "HeardName"
            };
            let prior = hits.load(Ordering::SeqCst);
            let blocked = |profile: &ConnectionProfile, grant: &PrivacyConsent| {
                run_v11_pipeline_inner(
                    input,
                    &cfg,
                    true,
                    &dict,
                    Some(profile),
                    grant,
                    |_| panic!("unauthorized"),
                    true,
                );
            };
            blocked(&conn, &consent);
            consent.set_feature_consent(feature, true, &conn);
            let mut changed = conn.clone();
            changed.base_url.push_str("/other");
            blocked(&changed, &consent);
            changed = conn.clone();
            changed.id = "other".into();
            blocked(&changed, &consent);
            let mut revoked = consent.clone();
            revoked.revoke_all();
            blocked(&conn, &revoked);
            run_v11_pipeline_inner(
                input,
                &cfg,
                true,
                &dict,
                Some(&conn),
                &consent,
                |_| anyhow::bail!("revoked during lookup"),
                true,
            );
            assert_eq!(hits.load(Ordering::SeqCst), prior);
            let mut bodies = Vec::new();
            for enabled in [false, true] {
                dict.developer_enabled = enabled;
                let out = run_v11_pipeline_inner(
                    input,
                    &cfg,
                    true,
                    &dict,
                    Some(&conn),
                    &consent,
                    |_| Ok(Some("fixture".into())),
                    true,
                );
                assert_eq!(out.final_text, "edited");
                let request = requests.lock().unwrap().last().unwrap().clone();
                let (_, body) = request.split_once("\r\n\n").unwrap();
                for forbidden in [
                    "PrivateCanary",
                    "UnrelatedAlias",
                    "HeardName",
                    "Claude Code",
                    "preferred",
                    "aliases",
                    "fixture",
                ] {
                    assert!(!body.contains(forbidden));
                }
                let parsed: Value = serde_json::from_str(body).unwrap();
                let messages = parsed["messages"].as_array().unwrap();
                assert_eq!(
                    messages.last().unwrap()["content"],
                    "<dictated_text>\nVisibleName\n</dictated_text>"
                );
                bodies.push(parsed);
            }
            assert_eq!(bodies[0], bodies[1]);
            assert_eq!(hits.load(Ordering::SeqCst), prior + 2);
        }
    }
}

#[test]
fn failure_keeps_local_corrections_and_does_not_echo_a_provider_body() {
    let (base_url, _, _) = tests::start_mock_server(500, "private error detail".into());
    let conn = ConnectionProfile {
        id: "id".into(),
        name: "mock".into(),
        base_url,
        kind: ProviderKind::OpenAiCompatible,
        model: "test".into(),
    };
    let dict = PersonalDictionary {
        developer_enabled: true,
        ..Default::default()
    };
    let out = run_v11_pipeline(
        "克劳德代码",
        &WritingConfig {
            english_proofread: true,
            ..Default::default()
        },
        true,
        &dict,
        Some(&conn),
        &Default::default(),
        |_| Ok(None),
    );
    assert_eq!(out.final_text, "Claude Code");
    assert!(
        matches!(out.route_used,RouteUsed::FallbackRaw(ref reason) if reason=="Provider returned HTTP 500")
    );
}
