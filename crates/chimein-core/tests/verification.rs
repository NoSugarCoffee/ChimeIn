use chimein_core::{
    connections::{
        ConnectionProfile, ConnectionsStore, ConsentFeature, PrivacyConsent, ProviderKind,
    },
    dictionary::PersonalDictionary,
    recovery::{DraftReason, RecoverySlotKind::*, RecoveryStore},
};
use std::{
    fs,
    io::Read,
    time::{Duration, Instant},
};

#[test]
fn each_grant_is_independent_and_all_destination_changes_revoke() {
    use ConsentFeature::*;
    let a = ConnectionProfile {
        id: "a".into(),
        name: "Cedar".into(),
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://cedar.invalid/v1".into(),
        model: "cedar-1".into(),
    };
    let all = [Organize, ProofreadEn, Translate];
    for task in all {
        let mut consent = PrivacyConsent::default();
        consent.set_feature_consent(task, true, &a);
        for other in all {
            assert_eq!(consent.is_authorized(other, &a), task == other);
        }
        for other in all {
            consent.set_feature_consent(other, true, &a);
        }
        consent.set_feature_consent(task, false, &a);
        for other in all {
            assert_eq!(consent.is_authorized(other, &a), task != other);
        }
    }
    for changed in [
        ConnectionProfile {
            kind: ProviderKind::Anthropic,
            ..a.clone()
        },
        ConnectionProfile {
            base_url: "https://cedar.invalid/v2".into(),
            ..a.clone()
        },
        ConnectionProfile {
            model: "cedar-2".into(),
            ..a.clone()
        },
        ConnectionProfile {
            id: "b".into(),
            ..a.clone()
        },
    ] {
        let mut store = ConnectionsStore::default();
        let mut consent = PrivacyConsent::default();
        store.upsert(a.clone(), &mut consent).unwrap();
        for task in all {
            consent.set_feature_consent(task, true, &a);
            assert!(!consent.is_authorized(task, &changed));
        }
        let mut renamed = a.clone();
        renamed.name = "Renamed".into();
        store.upsert(renamed, &mut consent).unwrap();
        assert!(all
            .iter()
            .all(|&task| consent.is_authorized(task, store.active().unwrap())));
        store.upsert(changed.clone(), &mut consent).unwrap();
        if changed.id != a.id {
            store.set_active(Some(changed.id.clone()), &mut consent);
        }
        assert_eq!(consent, PrivacyConsent::default());
        assert_eq!(store.active(), Some(&changed));
        consent.set_feature_consent(Translate, true, &changed);
        store.set_active(None, &mut consent);
        assert_eq!(consent, PrivacyConsent::default());
    }
}

#[test]
fn slot_actions_respect_generation_and_exact_deadlines() {
    let at = Instant::now();
    let mut store = RecoveryStore::default();
    let old = store.record_failed(1, "A".into(), DraftReason::NotInserted, at);
    let recent = store.record_succeeded(2, "B".into(), at);
    let new = store.record_failed(3, "C".into(), DraftReason::Uncertain, at);
    assert!(!store.dismiss(FailedDraft, old));
    assert_eq!(store.text_for_copy(FailedDraft, old, at), None);
    assert_eq!(store.text_for_copy(RecentSuccess, new, at), None);
    for (slot, generation, expected, seconds) in [
        (RecentSuccess, recent, "B", 60),
        (FailedDraft, new, "C", 300),
    ] {
        let end = at + Duration::from_secs(seconds);
        assert_eq!(
            store.text_for_copy(slot, generation, end - Duration::from_millis(1)),
            Some(expected)
        );
        assert_eq!(store.text_for_copy(slot, generation, end), None);
        assert!(store.dismiss(slot, generation));
        assert!(!store.dismiss(slot, generation));
    }
}

#[test]
fn interrupted_dictionary_save_preserves_previous_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("dictionary.json");
    let mut saved = PersonalDictionary::default();
    saved
        .upsert("1".into(), "Cedar".into(), vec!["Lisa".into()])
        .unwrap();
    saved.save_atomic(&path).unwrap();
    let mut edited = saved.clone();
    assert!(edited.remove("1"));
    let mut original = fs::File::open(&path).unwrap();
    let blocked = temp.path().join("blocked");
    fs::create_dir(&blocked).unwrap();
    assert!(edited.save_atomic(&blocked).is_err());
    assert_eq!(PersonalDictionary::load(&path).unwrap(), saved);

    edited.save_atomic(&path).unwrap();
    let mut bytes = Vec::new();
    original.read_to_end(&mut bytes).unwrap();
    assert_eq!(
        serde_json::from_slice::<PersonalDictionary>(&bytes).unwrap(),
        saved
    );
    assert_eq!(PersonalDictionary::load(&path).unwrap(), edited);
}
