//! iOS/host adapter over the same `librime` + Apache-2.0 dictionary used by
//! `chimein-rime`. Keyboard extensions open prebuilt artifacts read-only.

#[path = "rime_ffi.rs"]
mod ffi;

use anyhow::{bail, Context, Result};
#[cfg(chimein_rime_linked)]
use chimein_core::typing::{Candidate, CompositionState};
use chimein_core::typing::{
    KeyInput, TypingEngine, TypingMode, TypingOutcome, UserDictionaryConfig,
};
use sha2::{Digest, Sha256};
#[cfg(chimein_rime_linked)]
use std::ffi::{CStr, CString};
#[cfg(any(test, feature = "app"))]
use std::path::PathBuf;
use std::{fs, path::Path};
#[cfg(chimein_rime_linked)]
use std::{
    path::PathBuf as RuntimePathBuf,
    sync::{Condvar, Mutex, OnceLock},
    time::Duration,
};

pub const PINYIN_SIMP_DICT_SHA256: &str =
    "e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b";

#[cfg(any(test, feature = "app"))]
pub fn bundled_data_dir(bundle_resources: Option<&Path>) -> Result<PathBuf> {
    let is_valid = |dir: &Path| {
        dir.join("default.yaml").is_file()
            && dir.join("chimein_pinyin.schema.yaml").is_file()
            && dir.join("pinyin_simp.dict.yaml").is_file()
    };
    if let Some(res) = bundle_resources {
        let bundled = res.join("rime");
        if is_valid(&bundled) {
            return Ok(bundled);
        }
        if is_valid(res) {
            return Ok(res.to_path_buf());
        }
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/chimein-rime/data");
    if is_valid(&repo) {
        return Ok(repo);
    }
    bail!("Rime shared data directory not found")
}

pub fn verify_dictionary(dir: &Path) -> Result<()> {
    let path = dir.join("pinyin_simp.dict.yaml");
    let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let digest = hex(&Sha256::digest(&bytes));
    if digest != PINYIN_SIMP_DICT_SHA256 {
        bail!("pinyin_simp.dict.yaml SHA-256 mismatch: {digest}");
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg_attr(not(any(test, chimein_rime_linked)), allow(dead_code))]
fn caret_utf16(preedit: &str, cursor_pos: i32) -> usize {
    let cursor_bytes = (cursor_pos.max(0) as usize).min(preedit.len());
    let mut safe_boundary = cursor_bytes;
    while safe_boundary > 0 && !preedit.is_char_boundary(safe_boundary) {
        safe_boundary -= 1;
    }
    preedit[..safe_boundary].encode_utf16().count()
}

pub enum Engine {
    #[cfg(chimein_rime_linked)]
    Linked(LinkedEngine),
    #[cfg(not(chimein_rime_linked))]
    #[allow(dead_code)]
    Unavailable,
}

impl Engine {
    pub fn open(config: UserDictionaryConfig) -> Result<Self> {
        verify_dictionary(&config.shared_data_dir)?;
        #[cfg(chimein_rime_linked)]
        {
            Ok(Self::Linked(LinkedEngine::new(config)?))
        }
        #[cfg(not(chimein_rime_linked))]
        {
            let _ = config;
            bail!("librime is not linked in this build")
        }
    }
}

impl TypingEngine for Engine {
    fn process_key(&mut self, key: KeyInput) -> TypingOutcome {
        match self {
            #[cfg(chimein_rime_linked)]
            Self::Linked(engine) => engine.process_key(key),
            #[cfg(not(chimein_rime_linked))]
            Self::Unavailable => {
                let _ = key;
                TypingOutcome::PassThrough
            }
        }
    }

    fn select_candidate(&mut self, index: usize) -> TypingOutcome {
        match self {
            #[cfg(chimein_rime_linked)]
            Self::Linked(engine) => engine.select_candidate(index),
            #[cfg(not(chimein_rime_linked))]
            Self::Unavailable => {
                let _ = index;
                TypingOutcome::PassThrough
            }
        }
    }

    fn commit_raw(&mut self) -> Option<String> {
        match self {
            #[cfg(chimein_rime_linked)]
            Self::Linked(engine) => engine.commit_raw(),
            #[cfg(not(chimein_rime_linked))]
            Self::Unavailable => None,
        }
    }

    fn reset(&mut self) {
        match self {
            #[cfg(chimein_rime_linked)]
            Self::Linked(engine) => engine.reset(),
            #[cfg(not(chimein_rime_linked))]
            Self::Unavailable => {}
        }
    }

    fn mode(&self) -> TypingMode {
        match self {
            #[cfg(chimein_rime_linked)]
            Self::Linked(engine) => engine.mode(),
            #[cfg(not(chimein_rime_linked))]
            Self::Unavailable => TypingMode::Chinese,
        }
    }

    fn set_mode(&mut self, mode: TypingMode) {
        match self {
            #[cfg(chimein_rime_linked)]
            Self::Linked(engine) => engine.set_mode(mode),
            #[cfg(not(chimein_rime_linked))]
            Self::Unavailable => {
                let _ = mode;
            }
        }
    }
}

#[cfg(chimein_rime_linked)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct RuntimeDirs {
    shared_data_dir: RuntimePathBuf,
    user_data_dir: RuntimePathBuf,
    prebuilt_data_dir: Option<RuntimePathBuf>,
}

#[cfg(chimein_rime_linked)]
type DataFingerprint = Vec<(RuntimePathBuf, u64, Option<std::time::SystemTime>)>;

#[cfg(chimein_rime_linked)]
struct RuntimeState {
    setup_done: bool,
    active_dirs: Option<RuntimeDirs>,
    active_fingerprint: DataFingerprint,
    active_sessions: usize,
}

#[cfg(chimein_rime_linked)]
static RUNTIME: OnceLock<(Mutex<RuntimeState>, Condvar)> = OnceLock::new();

#[cfg(chimein_rime_linked)]
fn runtime_sync() -> &'static (Mutex<RuntimeState>, Condvar) {
    RUNTIME.get_or_init(|| {
        (
            Mutex::new(RuntimeState {
                setup_done: false,
                active_dirs: None,
                active_fingerprint: Vec::new(),
                active_sessions: 0,
            }),
            Condvar::new(),
        )
    })
}

#[cfg(chimein_rime_linked)]
fn fingerprint_data_dirs(dirs: &RuntimeDirs) -> DataFingerprint {
    let mut entries = Vec::new();
    for root in [&dirs.shared_data_dir, &dirs.user_data_dir] {
        collect_fingerprint_files(root, &mut entries, false);
    }
    if let Some(prebuilt) = dirs.prebuilt_data_dir.as_ref() {
        collect_fingerprint_files(prebuilt, &mut entries, true);
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

#[cfg(chimein_rime_linked)]
fn collect_fingerprint_files(
    root: &RuntimePathBuf,
    entries: &mut DataFingerprint,
    include_compiled: bool,
) {
    let Ok(read_dir) = fs::read_dir(root) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_fingerprint_files(&path, entries, include_compiled);
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str());
        let tracked = matches!(ext, Some("yaml" | "yml" | "txt"))
            || (include_compiled && matches!(ext, Some("bin" | "prism" | "reverse")));
        if !tracked {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            entries.push((path, meta.len(), meta.modified().ok()));
        }
    }
}

#[cfg(chimein_rime_linked)]
fn acquire_runtime(config: &UserDictionaryConfig) -> Result<()> {
    let desired = RuntimeDirs {
        shared_data_dir: config.shared_data_dir.clone(),
        user_data_dir: config.user_data_dir.clone(),
        prebuilt_data_dir: config.prebuilt_data_dir.clone(),
    };
    fs::create_dir_all(&desired.user_data_dir)?;
    let desired_fingerprint = fingerprint_data_dirs(&desired);
    let (lock, cvar) = runtime_sync();
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());

    while state.active_sessions > 0 && state.active_dirs.as_ref() != Some(&desired) {
        let (next, timeout) = cvar
            .wait_timeout(state, Duration::from_secs(30))
            .unwrap_or_else(|e| e.into_inner());
        state = next;
        if timeout.timed_out() && state.active_sessions > 0 {
            bail!("timed out waiting for active librime session with different directories");
        }
    }

    // Live sessions may rewrite user files; reuse the running runtime for the same dirs.
    if state.active_sessions > 0 && state.active_dirs.as_ref() == Some(&desired) {
        state.active_sessions += 1;
        return Ok(());
    }

    if state.active_dirs.as_ref() == Some(&desired)
        && state.active_fingerprint == desired_fingerprint
    {
        state.active_sessions += 1;
        return Ok(());
    }

    let api = unsafe { rime_api()? };
    if state.active_dirs.is_some() {
        if let Some(finalize) = api.finalize {
            unsafe { finalize() };
        }
        state.active_dirs = None;
        state.setup_done = false;
    }

    let shared = path_to_cstring(&desired.shared_data_dir)?;
    let user = path_to_cstring(&desired.user_data_dir)?;
    let prebuilt = desired
        .prebuilt_data_dir
        .as_deref()
        .map(path_to_cstring)
        .transpose()?;
    let dist_name = CString::new("ChimeIn")?;
    let dist_code = CString::new("ChimeIn")?;
    let dist_ver = CString::new(env!("CARGO_PKG_VERSION"))?;
    let app_name = CString::new("rime.chimein.ios")?;
    let log_dir = CString::new("")?;
    let mut traits = ffi::RimeTraits::zeroed();
    traits.shared_data_dir = shared.as_ptr();
    traits.user_data_dir = user.as_ptr();
    traits.distribution_name = dist_name.as_ptr();
    traits.distribution_code_name = dist_code.as_ptr();
    traits.distribution_version = dist_ver.as_ptr();
    traits.app_name = app_name.as_ptr();
    traits.min_log_level = 3;
    traits.log_dir = log_dir.as_ptr();
    if let Some(ref prebuilt) = prebuilt {
        traits.prebuilt_data_dir = prebuilt.as_ptr();
    }
    unsafe {
        if !state.setup_done {
            ffi::RimeSetLogHandler(Some(quiet_log), std::ptr::null_mut());
            if let Some(setup) = api.setup {
                setup(&mut traits);
            }
            state.setup_done = true;
        }
        let initialize = api.initialize.context("librime missing initialize")?;
        initialize(&mut traits);
        if desired.prebuilt_data_dir.is_none() {
            if let Some(start) = api.start_maintenance {
                let _ = start(ffi::RIME_TRUE);
            }
            if let Some(join) = api.join_maintenance_thread {
                join();
            }
        }
    }
    state.active_dirs = Some(desired);
    state.active_fingerprint = desired_fingerprint;
    state.active_sessions = 1;
    Ok(())
}

#[cfg(chimein_rime_linked)]
fn release_runtime() {
    let (lock, cvar) = runtime_sync();
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    state.active_sessions = state.active_sessions.saturating_sub(1);
    if state.active_sessions == 0 {
        // Finalize immediately so LevelDB does not keep LOCK across extension suspend.
        if let Ok(api) = unsafe { rime_api() } {
            if let Some(finalize) = api.finalize {
                unsafe { finalize() };
            }
        }
        state.active_dirs = None;
        state.setup_done = false;
        state.active_fingerprint.clear();
        cvar.notify_all();
    }
}

#[cfg(chimein_rime_linked)]
pub(crate) struct LinkedEngine {
    session_id: ffi::RimeSessionId,
    mode: TypingMode,
    was_composing: bool,
}

#[cfg(chimein_rime_linked)]
impl LinkedEngine {
    fn new(config: UserDictionaryConfig) -> Result<Self> {
        acquire_runtime(&config)?;
        match Self::open_session(config) {
            Ok(engine) => Ok(engine),
            Err(err) => {
                release_runtime();
                Err(err)
            }
        }
    }

    fn open_session(config: UserDictionaryConfig) -> Result<Self> {
        let api = unsafe { rime_api()? };
        let create = api
            .create_session
            .context("librime missing create_session")?;
        let session_id = unsafe { create() };
        if session_id == 0 {
            bail!("librime create_session failed");
        }
        let schema = CString::new(config.schema_id)?;
        if let Some(select) = api.select_schema {
            let ok = unsafe { select(session_id, schema.as_ptr()) };
            if ok == ffi::RIME_FALSE {
                if let Some(destroy) = api.destroy_session {
                    unsafe { destroy(session_id) };
                }
                bail!("librime failed to select schema");
            }
        }
        let mut engine = Self {
            session_id,
            mode: TypingMode::Chinese,
            was_composing: false,
        };
        engine.sync_ascii_mode();
        Ok(engine)
    }

    fn sync_ascii_mode(&mut self) {
        if let Ok(api) = unsafe { rime_api() } {
            if let Some(set_option) = api.set_option {
                let ascii = match self.mode {
                    TypingMode::Chinese => ffi::RIME_FALSE,
                    TypingMode::English => ffi::RIME_TRUE,
                };
                unsafe { set_option(self.session_id, c"ascii_mode".as_ptr(), ascii) };
            }
        }
    }

    fn read_raw_input(&self) -> String {
        let Ok(api) = (unsafe { rime_api() }) else {
            return String::new();
        };
        let Some(get_input) = api.get_input else {
            return String::new();
        };
        let ptr = unsafe { get_input(self.session_id) };
        if ptr.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }

    fn read_commit(&self) -> Option<String> {
        let api = unsafe { rime_api().ok()? };
        let get_commit = api.get_commit?;
        let free_commit = api.free_commit?;
        let mut commit = ffi::RimeCommit::zeroed();
        if unsafe { get_commit(self.session_id, &mut commit) } == ffi::RIME_FALSE {
            return None;
        }
        let text = if commit.text.is_null() {
            None
        } else {
            Some(
                unsafe { CStr::from_ptr(commit.text) }
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        unsafe { free_commit(&mut commit) };
        text.filter(|text| !text.is_empty())
    }

    fn read_composition(&self) -> Option<CompositionState> {
        let api = unsafe { rime_api().ok()? };
        let get_context = api.get_context?;
        let free_context = api.free_context?;
        let mut ctx = ffi::RimeContext::zeroed();
        if unsafe { get_context(self.session_id, &mut ctx) } == ffi::RIME_FALSE {
            return None;
        }
        let preedit = if ctx.composition.preedit.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ctx.composition.preedit) }
                .to_string_lossy()
                .into_owned()
        };
        let raw_input = self.read_raw_input();
        let state = if ctx.composition.length > 0 || !preedit.is_empty() || !raw_input.is_empty() {
            let count = ctx.menu.num_candidates.max(0) as usize;
            let mut candidates = Vec::with_capacity(count);
            if count > 0 && !ctx.menu.candidates.is_null() {
                let slice = unsafe { std::slice::from_raw_parts(ctx.menu.candidates, count) };
                for cand in slice {
                    let text = if cand.text.is_null() {
                        String::new()
                    } else {
                        unsafe { CStr::from_ptr(cand.text) }
                            .to_string_lossy()
                            .into_owned()
                    };
                    let comment = if cand.comment.is_null() {
                        None
                    } else {
                        Some(
                            unsafe { CStr::from_ptr(cand.comment) }
                                .to_string_lossy()
                                .into_owned(),
                        )
                    };
                    candidates.push(Candidate::engine(text, comment));
                }
            }
            Some(CompositionState {
                caret_utf16: caret_utf16(&preedit, ctx.composition.cursor_pos),
                preedit,
                raw_input,
                candidates,
                highlighted_index: ctx.menu.highlighted_candidate_index.max(0) as usize,
                page_no: ctx.menu.page_no.max(0) as usize,
                has_more: ctx.menu.is_last_page == ffi::RIME_FALSE,
            })
        } else {
            None
        };
        unsafe { free_context(&mut ctx) };
        state
    }

    fn outcome_after_action(&mut self, handled: bool) -> TypingOutcome {
        let prev = self.was_composing;
        if let Some(text) = self.read_commit() {
            let next = self.read_composition();
            self.was_composing = next.is_some();
            return TypingOutcome::Commit { text, next };
        }
        if let Some(state) = self.read_composition() {
            self.was_composing = true;
            return TypingOutcome::Composing(state);
        }
        self.was_composing = false;
        if prev && handled {
            TypingOutcome::Cancelled
        } else {
            TypingOutcome::PassThrough
        }
    }
}

#[cfg(chimein_rime_linked)]
impl Drop for LinkedEngine {
    fn drop(&mut self) {
        if let Ok(api) = unsafe { rime_api() } {
            if let Some(destroy) = api.destroy_session {
                unsafe { destroy(self.session_id) };
            }
        }
        release_runtime();
    }
}

#[cfg(chimein_rime_linked)]
impl TypingEngine for LinkedEngine {
    fn process_key(&mut self, key: KeyInput) -> TypingOutcome {
        if key == KeyInput::Shift {
            let raw = self.commit_raw();
            self.mode = self.mode.toggle();
            self.sync_ascii_mode();
            return match raw {
                Some(text) => TypingOutcome::Commit { text, next: None },
                None => TypingOutcome::PassThrough,
            };
        }
        if self.mode == TypingMode::English {
            return TypingOutcome::PassThrough;
        }
        let Some(keysym) = key_to_keysym(key) else {
            return TypingOutcome::PassThrough;
        };
        let Ok(api) = (unsafe { rime_api() }) else {
            return TypingOutcome::PassThrough;
        };
        let Some(process_key) = api.process_key else {
            return TypingOutcome::PassThrough;
        };
        let handled = unsafe { process_key(self.session_id, keysym, 0) } != ffi::RIME_FALSE;
        self.outcome_after_action(handled)
    }

    fn select_candidate(&mut self, index: usize) -> TypingOutcome {
        let Ok(api) = (unsafe { rime_api() }) else {
            return TypingOutcome::PassThrough;
        };
        let Some(select) = api.select_candidate_on_current_page else {
            return TypingOutcome::PassThrough;
        };
        let handled = unsafe { select(self.session_id, index) } != ffi::RIME_FALSE;
        self.outcome_after_action(handled)
    }

    fn commit_raw(&mut self) -> Option<String> {
        let raw = self.read_raw_input();
        if raw.is_empty() {
            self.was_composing = false;
            return None;
        }
        self.reset();
        Some(raw)
    }

    fn reset(&mut self) {
        if let Ok(api) = unsafe { rime_api() } {
            if let Some(clear) = api.clear_composition {
                unsafe { clear(self.session_id) };
            }
        }
        self.was_composing = false;
    }

    fn mode(&self) -> TypingMode {
        self.mode
    }

    fn set_mode(&mut self, mode: TypingMode) {
        if mode == TypingMode::English {
            self.reset();
        }
        self.mode = mode;
        self.sync_ascii_mode();
    }
}

#[cfg(chimein_rime_linked)]
fn key_to_keysym(key: KeyInput) -> Option<libc::c_int> {
    match key {
        KeyInput::Char(c) if c.is_ascii() && !c.is_ascii_control() => Some(c as libc::c_int),
        KeyInput::Digit(d @ 1..=9) => Some(libc::c_int::from(b'0' + d)),
        KeyInput::Space => Some(ffi::XK_SPACE),
        KeyInput::Backspace => Some(ffi::XK_BACKSPACE),
        KeyInput::Tab => Some(ffi::XK_TAB),
        KeyInput::Enter => Some(ffi::XK_RETURN),
        KeyInput::Escape => Some(ffi::XK_ESCAPE),
        KeyInput::ArrowLeft => Some(ffi::XK_LEFT),
        KeyInput::ArrowUp => Some(ffi::XK_UP),
        KeyInput::ArrowRight => Some(ffi::XK_RIGHT),
        KeyInput::ArrowDown => Some(ffi::XK_DOWN),
        KeyInput::PageUp => Some(ffi::XK_PAGE_UP),
        KeyInput::PageDown => Some(ffi::XK_PAGE_DOWN),
        _ => None,
    }
}

#[cfg(chimein_rime_linked)]
unsafe fn rime_api() -> Result<&'static ffi::RimeApi> {
    let ptr = ffi::rime_get_api();
    if ptr.is_null() {
        bail!("rime_get_api() returned null");
    }
    Ok(&*ptr)
}

#[cfg(chimein_rime_linked)]
fn path_to_cstring(path: &Path) -> Result<CString> {
    CString::new(path.to_str().context("non-UTF-8 path")?).context("path contains NUL")
}

#[cfg(chimein_rime_linked)]
unsafe extern "C" fn quiet_log(
    _user_data: *mut libc::c_void,
    _level: libc::c_int,
    _file: *const libc::c_char,
    _line: libc::c_int,
    _message: *const libc::c_char,
) {
}

#[cfg(test)]
pub(crate) fn test_runtime_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|err| err.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_dictionary_matches_the_apache_pinyin_simp_digest() {
        let dir = bundled_data_dir(None).unwrap();
        verify_dictionary(&dir).unwrap();
    }

    #[test]
    fn caret_uses_rime_cursor_through_utf16() {
        assert_eq!(caret_utf16("nihao", 2), 2);
        assert_eq!(caret_utf16("你好", 3), 1);
        assert_eq!(caret_utf16("你好", 99), 2);
    }

    #[cfg(chimein_rime_linked)]
    #[test]
    fn opening_a_second_session_keeps_the_first_session_alive() {
        use chimein_core::typing::UserDictionaryConfig;
        let _lock = test_runtime_lock();
        let shared = bundled_data_dir(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = UserDictionaryConfig::new(shared, dir.path().join("rime"));
        let mut first = Engine::open(config.clone()).unwrap();
        let outcome = first.process_key(chimein_core::typing::KeyInput::Char('n'));
        assert!(
            matches!(outcome, chimein_core::typing::TypingOutcome::Composing(_)),
            "first session should compose, got {outcome:?}"
        );
        let _second = Engine::open(config).unwrap();
        let still = first.process_key(chimein_core::typing::KeyInput::Char('i'));
        match still {
            chimein_core::typing::TypingOutcome::Composing(state) => {
                assert_eq!(state.raw_input, "ni");
            }
            other => panic!("first session was torn down by the second open: {other:?}"),
        }
    }

    #[cfg(chimein_rime_linked)]
    #[test]
    fn dropping_the_last_engine_releases_the_leveldb_lock() {
        use chimein_core::typing::UserDictionaryConfig;
        use std::os::unix::io::AsRawFd;
        let _lock = test_runtime_lock();
        let shared = bundled_data_dir(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("rime");
        let engine = Engine::open(UserDictionaryConfig::new(shared, user.clone())).unwrap();
        let lock_path = user.join("pinyin_simp.userdb/LOCK");
        assert!(
            lock_path.is_file(),
            "opening Rime should create the userdb lock file"
        );
        drop(engine);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .unwrap();
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        assert_eq!(
            rc, 0,
            "the last Rime session must release the userdb lock before the process can suspend"
        );
        unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_UN);
        }
    }

    #[cfg(chimein_rime_linked)]
    #[test]
    fn fingerprint_changes_when_prebuilt_artifacts_are_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        let user = dir.path().join("user");
        let prebuilt = dir.path().join("prebuilt");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(&prebuilt).unwrap();
        fs::write(prebuilt.join("chimein_pinyin.table.bin"), b"old").unwrap();
        let dirs = RuntimeDirs {
            shared_data_dir: shared,
            user_data_dir: user,
            prebuilt_data_dir: Some(prebuilt.clone()),
        };
        let before = fingerprint_data_dirs(&dirs);
        fs::write(prebuilt.join("chimein_pinyin.table.bin"), b"replaced-bytes").unwrap();
        let after = fingerprint_data_dirs(&dirs);
        assert_ne!(before, after);
        assert!(before
            .iter()
            .any(|(path, _, _)| path.ends_with("chimein_pinyin.table.bin")));
    }
}
