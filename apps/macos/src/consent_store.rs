//! Atomic persistence, single-switch confirmation snapshots, and fail-closed
//! revocation handling for cloud text processing (`M118`).

use anyhow::{bail, Result};
use chimein_core::{
    connections::{ConnectionProfile, ConnectionsStore, ConsentFeature, ProviderKind},
    settings::Preferences,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Snapshot captured when the user initiates a single-switch cloud confirmation.
/// Every field is re-verified against the live active connection and authorization
/// version before any grant is committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingConsent {
    pub feature: ConsentFeature,
    pub connection_id: String,
    pub destination_fingerprint: String,
    pub connection_name: String,
    pub kind: ProviderKind,
    pub normalized_base_url: String,
    pub model: String,
    pub target_language: String,
    /// True when Clean Up Speech was toggled on from OFF (offers Turn On Locally alongside Allow).
    pub opened_from_off: bool,
    /// Monotonic generation bumped on any destination/revocation change.
    pub auth_version: u64,
}

impl PendingConsent {
    pub fn capture(
        feature: ConsentFeature,
        conn: &ConnectionProfile,
        target_language: String,
        opened_from_off: bool,
        auth_version: u64,
    ) -> Self {
        Self {
            feature,
            connection_id: conn.id.clone(),
            destination_fingerprint: conn.destination_fingerprint(),
            connection_name: conn.name.clone(),
            kind: conn.kind,
            normalized_base_url: conn.normalized_base_url(),
            model: conn.model.clone(),
            target_language,
            opened_from_off,
            auth_version,
        }
    }

    pub fn matches(&self, conn: &ConnectionProfile, current_auth_version: u64) -> bool {
        self.auth_version == current_auth_version
            && conn.requires_cloud_consent()
            && self.connection_id == conn.id
            && self.destination_fingerprint == conn.destination_fingerprint()
    }
}

/// Companion marker file written when `preferences.json` cannot be persisted after a
/// revocation so a restart still fails closed.
pub fn revocation_marker_path(prefs_path: &Path) -> PathBuf {
    prefs_path.with_extension("revocation.pending")
}

/// Checks for an unresolved revocation marker on startup and revokes all cloud access.
pub fn apply_pending_revocation_marker(prefs: &mut Preferences, prefs_path: &Path) -> bool {
    let marker = revocation_marker_path(prefs_path);
    if !marker.is_file() {
        return false;
    }
    revoke_all_in_memory(prefs);
    if prefs.save_atomic(prefs_path).is_ok() {
        let _ = fs::remove_file(&marker);
    }
    true
}

/// Revokes all cloud consent in memory, keeping Clean Up Speech active locally if it was on,
/// and turning off cloud-only features (`ProofreadEn`, `Translate`).
pub fn revoke_all_in_memory(prefs: &mut Preferences) {
    prefs.privacy_consent.revoke_all();
    prefs.writing.english_proofread = false;
    prefs.writing.explicit_translation = false;
}

/// Atomically persists a new cloud feature grant BEFORE publishing it to `prefs`.
/// If validation, version check, destination match, or disk write fails, `prefs` is unchanged.
pub fn commit_cloud_grant(
    prefs: &mut Preferences,
    prefs_path: Option<&Path>,
    active_conn: Option<&ConnectionProfile>,
    pending: &PendingConsent,
    current_auth_version: u64,
) -> Result<()> {
    let Some(conn) = active_conn else {
        bail!("No active connection");
    };
    conn.validate()?;
    if !pending.matches(conn, current_auth_version) {
        bail!("Destination changed before confirmation");
    }
    let Some(path) = prefs_path else {
        bail!("Preferences path unavailable");
    };

    let mut candidate = prefs.clone();
    match pending.feature {
        ConsentFeature::Organize => candidate.writing.smart_organization = true,
        ConsentFeature::ProofreadEn => candidate.writing.english_proofread = true,
        ConsentFeature::Translate => {
            candidate.writing.explicit_translation = true;
            candidate.writing.translation_target = pending.target_language.clone();
        }
    }
    candidate
        .privacy_consent
        .set_feature_consent(pending.feature, true, conn);
    candidate.save_atomic(path)?;
    *prefs = candidate;
    let _ = fs::remove_file(revocation_marker_path(path));
    Ok(())
}

/// Persists a non-cloud writing toggle (e.g. Local Clean Up Speech, loopback toggle, or
/// translation target language) atomically without mutating in-memory `prefs` on write failure.
pub fn commit_local_writing_change(
    prefs: &mut Preferences,
    prefs_path: Option<&Path>,
    mutate: impl FnOnce(&mut Preferences),
) -> Result<()> {
    let Some(path) = prefs_path else {
        bail!("Preferences path unavailable");
    };
    let mut candidate = prefs.clone();
    mutate(&mut candidate);
    candidate.save_atomic(path)?;
    *prefs = candidate;
    Ok(())
}

/// Result of a revocation operation (turning off a cloud feature, switching Clean Up to local,
/// or revoking all cloud access). In-memory sending is ALWAYS blocked immediately even when
/// disk persistence fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevocationOutcome {
    pub persisted: bool,
}

fn persist_revocation(prefs: &Preferences, prefs_path: Option<&Path>) -> RevocationOutcome {
    let Some(path) = prefs_path else {
        return RevocationOutcome { persisted: false };
    };
    match prefs.save_atomic(path) {
        Ok(()) => {
            let _ = fs::remove_file(revocation_marker_path(path));
            RevocationOutcome { persisted: true }
        }
        Err(_) => {
            let _ = fs::write(revocation_marker_path(path), b"revoked\n");
            RevocationOutcome { persisted: false }
        }
    }
}

/// Turns off a single feature (and revokes its consent bit immediately in memory), then persists.
/// On write failure, keeps the in-memory revocation active and returns `persisted = false`.
pub fn disable_feature_and_revoke(
    prefs: &mut Preferences,
    prefs_path: Option<&Path>,
    feature: ConsentFeature,
) -> RevocationOutcome {
    match feature {
        ConsentFeature::Organize => prefs.writing.smart_organization = false,
        ConsentFeature::ProofreadEn => prefs.writing.english_proofread = false,
        ConsentFeature::Translate => prefs.writing.explicit_translation = false,
    }
    prefs.privacy_consent.clear_feature_consent(feature);
    persist_revocation(prefs, prefs_path)
}

/// Switches Clean Up Speech from Cloud back to Local Rules immediately in memory, then persists.
pub fn switch_organize_to_local(
    prefs: &mut Preferences,
    prefs_path: Option<&Path>,
) -> RevocationOutcome {
    prefs.writing.smart_organization = true;
    prefs
        .privacy_consent
        .clear_feature_consent(ConsentFeature::Organize);
    persist_revocation(prefs, prefs_path)
}

/// Immediately revokes all cloud access in memory, then persists.
pub fn revoke_all_and_persist(
    prefs: &mut Preferences,
    prefs_path: Option<&Path>,
) -> RevocationOutcome {
    revoke_all_in_memory(prefs);
    persist_revocation(prefs, prefs_path)
}

/// Retries saving the current in-memory revoked preferences state to disk.
pub fn retry_save_revocation(prefs: &Preferences, prefs_path: Option<&Path>) -> RevocationOutcome {
    persist_revocation(prefs, prefs_path)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionSaveOutcome {
    pub had_consent: bool,
    pub has_consent: bool,
    pub revoked_due_to_change: bool,
    pub prefs_saved: bool,
    pub conns_saved: bool,
}

/// Saves an added/edited connection. If the active destination changed, revokes cloud access
/// in memory first, persists revocation, and persists connections.
pub fn save_connection_and_reconcile(
    conns: &mut ConnectionsStore,
    prefs: &mut Preferences,
    conns_path: Option<&Path>,
    prefs_path: Option<&Path>,
    profile: ConnectionProfile,
) -> Result<ConnectionSaveOutcome> {
    let had_consent = prefs.privacy_consent.any_cloud_enabled();
    let mut candidate_conns = conns.clone();
    let mut candidate_consent = prefs.privacy_consent.clone();
    candidate_conns.upsert(profile, &mut candidate_consent)?;

    let has_consent = candidate_consent.any_cloud_enabled();
    let revoked_due_to_change = had_consent && !has_consent;

    if revoked_due_to_change {
        // Block in-memory sending FIRST before any disk I/O
        revoke_all_in_memory(prefs);
        let rev = persist_revocation(prefs, prefs_path);
        if !rev.persisted {
            // Keep revocation blocked in memory; do NOT commit the new connection ahead of
            // persisting the revocation.
            return Ok(ConnectionSaveOutcome {
                had_consent,
                has_consent: false,
                revoked_due_to_change: true,
                prefs_saved: false,
                conns_saved: false,
            });
        }
    }

    let conns_saved = conns_path.is_some_and(|p| candidate_conns.save_atomic(p).is_ok());
    if conns_saved {
        *conns = candidate_conns;
    }

    Ok(ConnectionSaveOutcome {
        had_consent,
        has_consent,
        revoked_due_to_change,
        prefs_saved: true,
        conns_saved,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveConnectionOutcome {
    pub revoked: bool,
    pub prefs_saved: bool,
    pub conns_saved: bool,
}

/// Switches the active connection (or selects `None`), revoking cloud access whenever the
/// active destination changes.
pub fn set_active_connection_and_reconcile(
    conns: &mut ConnectionsStore,
    prefs: &mut Preferences,
    conns_path: Option<&Path>,
    prefs_path: Option<&Path>,
    next_id: Option<String>,
) -> ActiveConnectionOutcome {
    if conns.active_connection_id == next_id {
        return ActiveConnectionOutcome {
            revoked: false,
            prefs_saved: true,
            conns_saved: true,
        };
    }

    let had_consent = prefs.privacy_consent.any_cloud_enabled();
    let had_cloud_features = prefs.writing.english_proofread || prefs.writing.explicit_translation;
    let mut candidate_conns = conns.clone();
    let mut candidate_consent = prefs.privacy_consent.clone();
    candidate_conns.set_active(next_id, &mut candidate_consent);

    let revoked = had_consent || had_cloud_features;
    if revoked {
        revoke_all_in_memory(prefs);
        let rev = persist_revocation(prefs, prefs_path);
        if !rev.persisted {
            return ActiveConnectionOutcome {
                revoked: true,
                prefs_saved: false,
                conns_saved: false,
            };
        }
    }

    let conns_saved = conns_path.is_some_and(|p| candidate_conns.save_atomic(p).is_ok());
    if conns_saved {
        *conns = candidate_conns;
    }

    ActiveConnectionOutcome {
        revoked,
        prefs_saved: true,
        conns_saved,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeleteConnectionOutcome {
    pub removed: bool,
    pub revoked: bool,
    pub prefs_saved: bool,
    pub conns_saved: bool,
    pub keychain_result: Result<(), i32>,
}

/// Deletes a connection, revoking dependent cloud consent and propagating real Keychain errors.
pub fn delete_connection_and_key(
    conns: &mut ConnectionsStore,
    prefs: &mut Preferences,
    conns_path: Option<&Path>,
    prefs_path: Option<&Path>,
    conn_id: &str,
    delete_key: impl FnOnce(&str) -> Result<(), i32>,
) -> DeleteConnectionOutcome {
    let mut candidate_conns = conns.clone();
    let mut candidate_consent = prefs.privacy_consent.clone();
    if !candidate_conns.remove(conn_id, &mut candidate_consent) {
        return DeleteConnectionOutcome {
            removed: false,
            revoked: false,
            prefs_saved: true,
            conns_saved: true,
            keychain_result: Ok(()),
        };
    }

    let was_active = conns.active_connection_id.as_deref() == Some(conn_id);
    let revoked =
        prefs.privacy_consent.authorized_connection_id.as_deref() == Some(conn_id) || was_active;

    let mut prefs_saved = true;
    if revoked {
        revoke_all_in_memory(prefs);
        prefs_saved = persist_revocation(prefs, prefs_path).persisted;
    }

    let conns_saved = conns_path.is_some_and(|p| candidate_conns.save_atomic(p).is_ok());
    if conns_saved {
        *conns = candidate_conns;
    }

    let keychain_result = delete_key(conn_id);
    DeleteConnectionOutcome {
        removed: true,
        revoked,
        prefs_saved,
        conns_saved,
        keychain_result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_conn(id: &str, model: &str) -> ConnectionProfile {
        ConnectionProfile {
            id: id.into(),
            name: "OpenRouter".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://openrouter.ai/api/v1".into(),
            model: model.into(),
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "chimein-consent-store-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn grant_requires_atomic_disk_write_and_matching_snapshot() {
        let dir = temp_dir("grant");
        let prefs_path = dir.join("preferences.json");
        let conn = sample_conn("or-1", "openai/gpt-4.1-mini");
        let mut prefs = Preferences::default();
        prefs.save_atomic(&prefs_path).unwrap();

        let pending =
            PendingConsent::capture(ConsentFeature::Translate, &conn, "Japanese".into(), true, 1);

        // Stale auth version is rejected without mutating prefs
        assert!(
            commit_cloud_grant(&mut prefs, Some(&prefs_path), Some(&conn), &pending, 2).is_err()
        );
        assert!(!prefs.writing.explicit_translation);
        assert!(!prefs.privacy_consent.allow_translate);

        // Changed model is rejected without mutating prefs
        let changed = sample_conn("or-1", "openai/gpt-4o-mini");
        assert!(
            commit_cloud_grant(&mut prefs, Some(&prefs_path), Some(&changed), &pending, 1).is_err()
        );
        assert!(!prefs.writing.explicit_translation);

        // Simulated disk failure keeps in-memory prefs and UI strictly OFF
        fs::create_dir(prefs_path.with_extension("json.tmp")).unwrap();
        assert!(
            commit_cloud_grant(&mut prefs, Some(&prefs_path), Some(&conn), &pending, 1).is_err()
        );
        assert!(!prefs.writing.explicit_translation);
        assert!(!prefs.privacy_consent.allow_translate);
        assert!(
            !Preferences::load(&prefs_path)
                .unwrap()
                .privacy_consent
                .allow_translate
        );

        // Once writable, atomic save commits both feature and bound consent
        fs::remove_dir(prefs_path.with_extension("json.tmp")).unwrap();
        commit_cloud_grant(&mut prefs, Some(&prefs_path), Some(&conn), &pending, 1).unwrap();
        assert!(prefs.writing.explicit_translation);
        assert_eq!(prefs.writing.translation_target, "Japanese");
        assert!(prefs
            .privacy_consent
            .is_authorized(ConsentFeature::Translate, &conn));
        let reloaded = Preferences::load(&prefs_path).unwrap();
        assert!(reloaded.writing.explicit_translation);
        assert!(reloaded
            .privacy_consent
            .is_authorized(ConsentFeature::Translate, &conn));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn revocation_blocks_in_memory_first_and_persists_failure_marker_for_retry_and_restart() {
        let dir = temp_dir("revoke");
        let prefs_path = dir.join("preferences.json");
        let conn = sample_conn("or-1", "openai/gpt-4.1-mini");
        let mut prefs = Preferences::default();
        prefs.writing.smart_organization = true;
        prefs.writing.english_proofread = true;
        prefs.writing.explicit_translation = true;
        prefs
            .privacy_consent
            .set_feature_consent(ConsentFeature::Organize, true, &conn);
        prefs
            .privacy_consent
            .set_feature_consent(ConsentFeature::ProofreadEn, true, &conn);
        prefs
            .privacy_consent
            .set_feature_consent(ConsentFeature::Translate, true, &conn);
        prefs.save_atomic(&prefs_path).unwrap();

        // Block preferences.json atomic write via existing .tmp directory
        fs::create_dir(prefs_path.with_extension("json.tmp")).unwrap();
        let outcome = revoke_all_and_persist(&mut prefs, Some(&prefs_path));
        assert!(!outcome.persisted, "Must report revocation save failure");

        // In-memory sending MUST stay blocked immediately, keeping local Clean Up intact
        assert!(!prefs.privacy_consent.any_cloud_enabled());
        assert!(prefs.writing.smart_organization);
        assert!(!prefs.writing.english_proofread);
        assert!(!prefs.writing.explicit_translation);
        assert!(revocation_marker_path(&prefs_path).is_file());

        // Simulate restart while preferences.json still had old grants on disk:
        // startup marker forces fail-closed revocation!
        fs::remove_dir(prefs_path.with_extension("json.tmp")).unwrap();
        let mut restarted = Preferences::load(&prefs_path).unwrap();
        assert!(restarted.privacy_consent.any_cloud_enabled());
        assert!(apply_pending_revocation_marker(&mut restarted, &prefs_path));
        assert!(!restarted.privacy_consent.any_cloud_enabled());
        assert!(restarted.writing.smart_organization);
        assert!(!restarted.writing.english_proofread);
        assert!(!restarted.writing.explicit_translation);
        assert!(!revocation_marker_path(&prefs_path).is_file());
        assert!(!Preferences::load(&prefs_path)
            .unwrap()
            .privacy_consent
            .any_cloud_enabled());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_connection_propagates_keychain_error_while_keeping_consent_revoked() {
        let dir = temp_dir("delete");
        let prefs_path = dir.join("preferences.json");
        let conns_path = dir.join("connections.json");
        let conn = sample_conn("or-1", "openai/gpt-4.1-mini");

        let mut conns = ConnectionsStore::default();
        let mut prefs = Preferences::default();
        conns
            .upsert(conn.clone(), &mut prefs.privacy_consent)
            .unwrap();
        prefs.writing.explicit_translation = true;
        prefs
            .privacy_consent
            .set_feature_consent(ConsentFeature::Translate, true, &conn);
        conns.save_atomic(&conns_path).unwrap();
        prefs.save_atomic(&prefs_path).unwrap();

        let outcome = delete_connection_and_key(
            &mut conns,
            &mut prefs,
            Some(&conns_path),
            Some(&prefs_path),
            "or-1",
            |_| Err(-25293), // errSecAuthFailed
        );

        assert!(outcome.removed);
        assert!(outcome.revoked);
        assert!(outcome.prefs_saved);
        assert!(outcome.conns_saved);
        assert_eq!(outcome.keychain_result, Err(-25293));
        assert!(!prefs.privacy_consent.any_cloud_enabled());
        assert!(!prefs.writing.explicit_translation);
        assert!(conns.connections.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn destination_change_revokes_consent_and_blocks_ahead_of_saving_new_destination() {
        let dir = temp_dir("dest");
        let prefs_path = dir.join("preferences.json");
        let conns_path = dir.join("connections.json");
        let conn = sample_conn("or-1", "openai/gpt-4.1-mini");

        let mut conns = ConnectionsStore::default();
        let mut prefs = Preferences::default();
        conns
            .upsert(conn.clone(), &mut prefs.privacy_consent)
            .unwrap();
        prefs.writing.smart_organization = true;
        prefs.writing.english_proofread = true;
        prefs
            .privacy_consent
            .set_feature_consent(ConsentFeature::Organize, true, &conn);
        prefs
            .privacy_consent
            .set_feature_consent(ConsentFeature::ProofreadEn, true, &conn);
        conns.save_atomic(&conns_path).unwrap();
        prefs.save_atomic(&prefs_path).unwrap();

        // Changing model revokes consent, keeps Clean Up local, turns off Proofread
        let edited = sample_conn("or-1", "google/gemini-3.8-flash");
        let outcome = save_connection_and_reconcile(
            &mut conns,
            &mut prefs,
            Some(&conns_path),
            Some(&prefs_path),
            edited,
        )
        .unwrap();
        assert!(outcome.had_consent);
        assert!(!outcome.has_consent);
        assert!(outcome.revoked_due_to_change);
        assert!(outcome.prefs_saved);
        assert!(outcome.conns_saved);
        assert!(!prefs.privacy_consent.any_cloud_enabled());
        assert!(prefs.writing.smart_organization);
        assert!(!prefs.writing.english_proofread);

        let _ = fs::remove_dir_all(&dir);
    }
}
