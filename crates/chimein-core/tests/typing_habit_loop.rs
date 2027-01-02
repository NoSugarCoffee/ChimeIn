//! Bidirectional personal-dictionary loop under an isolated data directory.

use chimein_core::{
    dictionary::{EntrySource, PersonalDictionary},
    edit_learning::EditLearningStore,
    settings::Preferences,
    typing::{Candidate, PersonalDictionaryRanker},
    typing_habit::{record_inline_commit, InlineCommit, TypingHabitStore, HABIT_THRESHOLD},
};
use std::{path::Path, process::Command};

fn data_dir() -> std::path::PathBuf {
    chimein_core::app_data_dir().expect("CHIMEIN_DATA_DIR")
}

fn run_child_proof() {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let dict_path = dir.join("dictionary.json");
    let learn_path = dir.join("edit_suggestions.json");

    // Forward path: two post-dictation edits promote a suggestion, then one accept.
    let mut dict = PersonalDictionary::default();
    let mut learn = EditLearningStore::default();
    assert!(learn.observe("科瑟", "Cursor", &dict));
    assert!(learn.pending.is_empty());
    assert!(learn.observe("科瑟", "Cursor", &dict));
    learn
        .accept_suggestion("科瑟", "Cursor", &mut dict)
        .unwrap();
    dict.save_atomic(&dict_path).unwrap();
    learn.save_atomic(&learn_path).unwrap();

    let loaded = PersonalDictionary::load(&dict_path).unwrap();
    let entry = loaded
        .entries
        .iter()
        .find(|entry| entry.preferred == "Cursor")
        .unwrap();
    assert_eq!(entry.source, EntrySource::VoiceEdit);
    assert!(entry.voice_aliases.iter().any(|alias| alias == "科瑟"));
    assert!(entry.aliases.is_empty());
    assert_eq!(loaded.apply("请打开科瑟"), "请打开Cursor");

    let ranker = PersonalDictionaryRanker::new(loaded.clone());
    let fused = ranker.fuse(
        "kese",
        vec![
            Candidate::engine("科瑟", None),
            Candidate::engine("可瑟", None),
        ],
    );
    assert_eq!(fused[0].text, "科瑟");
    let boosted = ranker.fuse(
        "cursor",
        vec![
            Candidate::engine("cursor", None),
            Candidate::engine("curses", None),
        ],
    );
    assert_eq!(boosted[0].text, "Cursor");

    // Reverse path: three non-default Inline commits enqueue one suggestion.
    for _ in 0..HABIT_THRESHOLD {
        record_inline_commit(&InlineCommit {
            spelling: "ChimeIn".into(),
            displaced: "吃没".into(),
            secure: false,
        })
        .unwrap();
    }
    let habits = TypingHabitStore::load(&dir.join("typing_habits.json")).unwrap();
    assert_eq!(habits.habits[0].count, HABIT_THRESHOLD);
    let queued = EditLearningStore::load(&learn_path).unwrap();
    assert!(queued
        .pending
        .iter()
        .any(|item| item.wrong == "吃没" && item.right == "ChimeIn"));

    let mut dict = PersonalDictionary::load(&dict_path).unwrap();
    let mut queued = queued;
    queued
        .accept_suggestion("吃没", "ChimeIn", &mut dict)
        .unwrap();
    dict.save_atomic(&dict_path).unwrap();
    queued.save_atomic(&learn_path).unwrap();
    let dict = PersonalDictionary::load(&dict_path).unwrap();
    assert_eq!(dict.apply("吃没"), "ChimeIn");
    let habit = dict
        .entries
        .iter()
        .find(|entry| entry.preferred == "ChimeIn")
        .unwrap();
    assert_eq!(habit.source, EntrySource::TypingHabit);
    let ranker = PersonalDictionaryRanker::new(dict);
    let fused = ranker.fuse("chimein", vec![Candidate::engine("chimein", None)]);
    assert_eq!(fused[0].text, "ChimeIn");
}

fn assert_no_files(dir: &Path) {
    for name in [
        "dictionary.json",
        "edit_suggestions.json",
        "typing_habits.json",
    ] {
        assert!(!dir.join(name).exists(), "{name} must stay absent");
    }
}

#[test]
fn bidirectional_habit_loop_in_isolated_data_dir() {
    if std::env::var_os("CHIMEIN_HABIT_PROOF").is_some() {
        run_child_proof();
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "bidirectional_habit_loop_in_isolated_data_dir",
            "--nocapture",
        ])
        .env("CHIMEIN_DATA_DIR", tmp.path())
        .env("CHIMEIN_HABIT_PROOF", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "child proof failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let dict = PersonalDictionary::load(&tmp.path().join("dictionary.json")).unwrap();
    assert_eq!(dict.apply("科瑟"), "Cursor");
    assert_eq!(dict.apply("吃没"), "ChimeIn");
}

#[test]
fn negative_habit_guards_in_isolated_data_dir() {
    if std::env::var_os("CHIMEIN_HABIT_NEGATIVE").is_some() {
        let dir = data_dir();
        std::fs::create_dir_all(&dir).unwrap();
        record_inline_commit(&InlineCommit {
            spelling: "科瑟".into(),
            displaced: "可瑟".into(),
            secure: true,
        })
        .unwrap();
        assert_no_files(&dir);

        record_inline_commit(&InlineCommit {
            spelling: "可瑟".into(),
            displaced: "科瑟".into(),
            secure: false,
        })
        .unwrap();
        let habits = TypingHabitStore::load(&dir.join("typing_habits.json")).unwrap();
        assert_eq!(habits.habits[0].count, 1);
        assert!(!dir.join("edit_suggestions.json").exists());
        assert!(!dir.join("dictionary.json").exists());

        // Single-char CJK and high-frequency everyday homophones must never count or queue.
        for (displaced, spelling) in [("是", "事"), ("时间", "事件"), ("已经", "意境")] {
            for _ in 0..HABIT_THRESHOLD {
                assert!(!record_inline_commit(&InlineCommit {
                    spelling: spelling.into(),
                    displaced: displaced.into(),
                    secure: false,
                })
                .unwrap());
            }
        }
        assert!(!dir.join("edit_suggestions.json").exists());

        let mut learn = EditLearningStore::default();
        let dict = PersonalDictionary::default();
        assert!(!learn.observe("周二", "周三", &dict));
        assert!(learn.pending.is_empty());
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "negative_habit_guards_in_isolated_data_dir",
            "--nocapture",
        ])
        .env("CHIMEIN_DATA_DIR", tmp.path())
        .env("CHIMEIN_HABIT_NEGATIVE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "negative proof failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!tmp.path().join("dictionary.json").exists());
}

#[test]
fn learning_off_and_pair_counts_in_isolated_data_dir() {
    if std::env::var_os("CHIMEIN_HABIT_PAIRS").is_some() {
        let dir = data_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let mut prefs = Preferences {
            learn_from_post_dictation_edits: false,
            ..Preferences::default()
        };
        prefs.save_atomic(&dir.join("preferences.json")).unwrap();
        record_inline_commit(&InlineCommit {
            spelling: "Cursor".into(),
            displaced: "科瑟".into(),
            secure: false,
        })
        .unwrap();
        assert_no_files(&dir);

        prefs.learn_from_post_dictation_edits = true;
        prefs.save_atomic(&dir.join("preferences.json")).unwrap();
        for _ in 0..2 {
            record_inline_commit(&InlineCommit {
                spelling: "Cursor".into(),
                displaced: "科瑟".into(),
                secure: false,
            })
            .unwrap();
            record_inline_commit(&InlineCommit {
                spelling: "Cursor".into(),
                displaced: "可瑟".into(),
                secure: false,
            })
            .unwrap();
        }
        let habits = TypingHabitStore::load(&dir.join("typing_habits.json")).unwrap();
        assert_eq!(habits.habits.len(), 2);
        assert!(habits.habits.iter().all(|habit| habit.count == 2));
        assert!(!dir.join("edit_suggestions.json").exists());

        record_inline_commit(&InlineCommit {
            spelling: "Cursor".into(),
            displaced: "科瑟".into(),
            secure: false,
        })
        .unwrap();
        let queued = EditLearningStore::load(&dir.join("edit_suggestions.json")).unwrap();
        assert_eq!(queued.pending.len(), 1);
        assert_eq!(queued.pending[0].wrong, "科瑟");
        assert_eq!(queued.pending[0].right, "Cursor");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "learning_off_and_pair_counts_in_isolated_data_dir",
            "--nocapture",
        ])
        .env("CHIMEIN_DATA_DIR", tmp.path())
        .env("CHIMEIN_HABIT_PAIRS", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "pair proof failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
