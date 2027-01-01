use anyhow::Result;
use chimein_core::registry::{verify_file, QWEN_MODEL_ID, V1_CATALOG};
use std::path::Path;
use transcribe_cpp::{Backend, Model, ModelOptions, Session, SessionOptions};

use super::Phase;

pub fn load() -> Result<Session> {
    let desc = V1_CATALOG.iter().find(|m| m.id == QWEN_MODEL_ID).unwrap();
    let executable = std::env::current_exe()?;
    let path = executable.with_file_name(desc.filename);
    verify_file(&path, desc.bytes, desc.sha256, true)?;
    transcribe_cpp::init_backends_with(None::<&Path>, transcribe_cpp::BackendMask::CPU)?;
    let model = Model::load_with(
        path,
        &ModelOptions {
            backend: Backend::Cpu,
            ..Default::default()
        },
    )?;
    Ok(model.session_with(&SessionOptions {
        n_threads: 4,
        n_ctx: 1024,
        ..Default::default()
    })?)
}

pub fn recognize(session: &mut Session, pcm: &[f32]) -> Result<String, Phase> {
    if !super::has_signal(pcm) {
        return Err(Phase::Quiet);
    }
    let result = session
        .run(pcm, &Default::default())
        .map_err(|_| Phase::Failed)?;
    let text = result.text.trim();
    if text.is_empty() {
        Err(Phase::Quiet)
    } else {
        Ok(text.to_owned())
    }
}

#[cfg(test)]
#[test]
#[ignore = "run with tests/offline.sh and packaged model"]
fn cold_and_warm_offline() {
    let mut session = load().unwrap();
    for (file, words) in [
        ("Chinese.pcm", ["三点", "公园"]),
        ("Mixed.pcm", ["Lisa", "API"]),
    ] {
        let pcm: Vec<_> = std::fs::read(file)
            .unwrap()
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
            .collect();
        let text = recognize(&mut session, &pcm).unwrap();
        assert!(words.iter().all(|word| text.contains(word)));
    }
}
