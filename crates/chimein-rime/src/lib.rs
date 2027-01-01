//! `librime` (BSD-3-Clause) adapter implementing `chimein_core::typing::TypingEngine`
//! backed by ChimeIn's MIT schema and Apache-2.0 `rime-pinyin-simp` dictionary.

mod ffi;
mod import;

pub use import::{
    activate_imported_overlay, current_status, import_generation, import_user_dictionary,
    open_typing_engine, resolve_shared_data_dir_for_app, restore_bundled_dictionary,
    ImportGeneration, OpenedTypingEngine,
};

use anyhow::{bail, Context, Result};
use chimein_core::typing::{
    Candidate, CompositionState, KeyInput, TypingEngine, TypingMode, TypingOutcome,
    UserDictionaryConfig,
};
use libc::{c_char, c_int, c_void};
use std::{
    ffi::{CStr, CString},
    fs,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, OnceLock},
    time::Duration,
};

/// SHA-256 of the bundled Apache-2.0 `pinyin_simp.dict.yaml` from `rime/rime-pinyin-simp`
/// commit `615f87326eb3a03bc529c1e0c63b2f6bd30fa456`.
pub const PINYIN_SIMP_DICT_SHA256: &str =
    "e341598343a0f0f2035bb1aafc34a7f3bb7887deeecb3f60796262aaa2983e6b";

/// Resolves the read-only shared Rime data directory containing ChimeIn's
/// MIT-licensed schema/config and Apache-2.0 `pinyin_simp.dict.yaml`.
///
/// Resolution order:
/// 1. `<bundle_resources_dir>/rime` when provided by a packaged macOS/iOS app bundle.
/// 2. `CHIMEIN_RIME_DATA_DIR` environment variable when set and non-empty.
/// 3. Crate source checkout `<CARGO_MANIFEST_DIR>/data` during local development/tests
///    (only if that directory exists and contains the schema and dictionary).
pub fn resolve_shared_data_dir(bundle_resources_dir: Option<&Path>) -> Result<PathBuf> {
    let is_valid = |dir: &Path| {
        dir.join("default.yaml").is_file()
            && dir.join("chimein_pinyin.schema.yaml").is_file()
            && dir.join("pinyin_simp.dict.yaml").is_file()
    };

    if let Some(res) = bundle_resources_dir {
        let bundled = res.join("rime");
        if is_valid(&bundled) {
            return Ok(bundled);
        }
    }

    if let Some(env_dir) = std::env::var_os("CHIMEIN_RIME_DATA_DIR") {
        if !env_dir.is_empty() {
            let candidate = PathBuf::from(env_dir);
            if is_valid(&candidate) {
                return Ok(candidate);
            }
            bail!(
                "CHIMEIN_RIME_DATA_DIR does not contain ChimeIn Rime data files: {}",
                candidate.display()
            );
        }
    }

    let dev_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    if is_valid(&dev_dir) {
        return Ok(dev_dir);
    }

    bail!(
        "Rime shared data directory not found; bundle `rime/` inside app Resources \
         or set CHIMEIN_RIME_DATA_DIR"
    )
}

/// Returns the runtime `librime` version string reported by `rime_get_api()->get_version()`.
///
/// Safe to call before or after `RimeTypingEngine::new()` because upstream `RimeGetVersion`
/// returns a compile-time version literal, and `rime_api()` verifies ABI struct size first.
pub fn librime_version() -> Result<String> {
    let api = unsafe { rime_api()? };
    let get_version = api
        .get_version
        .context("librime missing get_version symbol")?;
    let ptr = unsafe { get_version() };
    if ptr.is_null() {
        bail!("librime get_version returned null");
    }
    Ok(unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RuntimeDirs {
    shared_data_dir: PathBuf,
    user_data_dir: PathBuf,
    prebuilt_data_dir: Option<PathBuf>,
}

type DataFingerprint = Vec<(PathBuf, u64, Option<std::time::SystemTime>)>;

struct RuntimeState {
    setup_done: bool,
    active_dirs: Option<RuntimeDirs>,
    active_fingerprint: DataFingerprint,
    active_sessions: usize,
}

static RUNTIME: OnceLock<(Mutex<RuntimeState>, Condvar)> = OnceLock::new();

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

fn fingerprint_data_dirs(dirs: &RuntimeDirs) -> DataFingerprint {
    let mut entries = Vec::new();
    collect_fingerprint(&dirs.shared_data_dir, false, &mut entries);
    collect_fingerprint(&dirs.user_data_dir, true, &mut entries);
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn collect_fingerprint(root: &Path, recursive: bool, entries: &mut DataFingerprint) {
    let Ok(read_dir) = fs::read_dir(root) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if recursive && meta.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "build" || name.starts_with('.') {
                continue;
            }
            collect_fingerprint(&path, true, entries);
            continue;
        }
        let is_rime_source = meta.is_file()
            && matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("yaml" | "yml" | "txt" | "json")
            );
        if is_rime_source {
            entries.push((path, meta.len(), meta.modified().ok()));
        }
    }
}

unsafe extern "C" fn quiet_log_handler(
    _user_data: *mut c_void,
    _level: c_int,
    _file: *const c_char,
    _line: c_int,
    _message: *const c_char,
) {
}

unsafe fn rime_api() -> Result<&'static ffi::RimeApi> {
    let ptr = ffi::rime_get_api();
    if ptr.is_null() {
        bail!("rime_get_api() returned null");
    }
    // Validate `data_size` via raw pointer before creating a `&RimeApi` reference,
    // matching librime's `RIME_STRUCT_HAS_MEMBER` / `RIME_API_AVAILABLE` ABI contract.
    let reported_data_size = std::ptr::addr_of!((*ptr).data_size).read();
    let expected_data_size =
        (std::mem::size_of::<ffi::RimeApi>() - std::mem::size_of::<c_int>()) as c_int;
    if reported_data_size < expected_data_size {
        bail!(
            "incompatible librime ABI: reported RimeApi.data_size={reported_data_size}, \
             expected at least {expected_data_size} (librime >= 1.19.2)"
        );
    }
    Ok(&*ptr)
}

fn path_to_cstring(path: &Path) -> Result<CString> {
    let s = path
        .to_str()
        .with_context(|| format!("non-UTF-8 path: {}", path.display()))?;
    CString::new(s).with_context(|| format!("path contains NUL byte: {s}"))
}

fn acquire_runtime(config: &UserDictionaryConfig) -> Result<()> {
    let desired = RuntimeDirs {
        shared_data_dir: config.shared_data_dir.clone(),
        user_data_dir: config.user_data_dir.clone(),
        prebuilt_data_dir: config.prebuilt_data_dir.clone(),
    };
    fs::create_dir_all(&desired.user_data_dir).with_context(|| {
        format!(
            "failed to create Rime user data dir: {}",
            desired.user_data_dir.display()
        )
    })?;
    if !desired.shared_data_dir.is_dir() {
        bail!(
            "Rime shared data dir does not exist: {}",
            desired.shared_data_dir.display()
        );
    }

    let desired_fingerprint = fingerprint_data_dirs(&desired);
    let (lock, cvar) = runtime_sync();
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());

    // Wait if another session is currently using different directories or stale data.
    while state.active_sessions > 0
        && (state.active_dirs.as_ref() != Some(&desired)
            || state.active_fingerprint != desired_fingerprint)
    {
        let (next, timeout) = cvar
            .wait_timeout(state, Duration::from_secs(30))
            .unwrap_or_else(|e| e.into_inner());
        state = next;
        if timeout.timed_out() && state.active_sessions > 0 {
            bail!("timed out waiting for active librime session with different directories");
        }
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
    }

    let shared_c = path_to_cstring(&desired.shared_data_dir)?;
    let user_c = path_to_cstring(&desired.user_data_dir)?;
    let prebuilt_c = desired
        .prebuilt_data_dir
        .as_deref()
        .map(path_to_cstring)
        .transpose()?;
    let dist_name = CString::new("ChimeIn")?;
    let dist_code = CString::new("ChimeIn")?;
    let dist_ver = CString::new(env!("CARGO_PKG_VERSION"))?;
    let app_name = CString::new("rime.chimein")?;
    let log_dir_c = CString::new("")?;

    let mut traits = ffi::RimeTraits::zeroed();
    traits.shared_data_dir = shared_c.as_ptr();
    traits.user_data_dir = user_c.as_ptr();
    traits.distribution_name = dist_name.as_ptr();
    traits.distribution_code_name = dist_code.as_ptr();
    traits.distribution_version = dist_ver.as_ptr();
    traits.app_name = app_name.as_ptr();
    traits.min_log_level = 3; // FATAL only; quiet handler drops routine logs
    traits.log_dir = log_dir_c.as_ptr();
    if let Some(ref prebuilt) = prebuilt_c {
        traits.prebuilt_data_dir = prebuilt.as_ptr();
    }

    if !state.setup_done {
        unsafe {
            ffi::RimeSetLogHandler(Some(quiet_log_handler), std::ptr::null_mut());
            if let Some(setup) = api.setup {
                setup(&mut traits);
            }
        }
        state.setup_done = true;
    }

    let initialize = api.initialize.context("librime missing initialize")?;
    unsafe { initialize(&mut traits) };

    if let Some(start_maintenance) = api.start_maintenance {
        let _ = unsafe { start_maintenance(ffi::RIME_TRUE) };
    }
    if let Some(join) = api.join_maintenance_thread {
        unsafe { join() };
    }

    state.active_dirs = Some(desired);
    state.active_fingerprint = desired_fingerprint;
    state.active_sessions = 1;
    Ok(())
}

fn release_runtime() {
    let (lock, cvar) = runtime_sync();
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    state.active_sessions = state.active_sessions.saturating_sub(1);
    if state.active_sessions == 0 {
        cvar.notify_all();
    }
}

/// `TypingEngine` implementation backed by `librime` (BSD-3-Clause) and the
/// bundled Apache-2.0 `rime-pinyin-simp` dictionary.
pub struct RimeTypingEngine {
    session_id: ffi::RimeSessionId,
    mode: TypingMode,
    was_composing: bool,
    config: UserDictionaryConfig,
}

impl RimeTypingEngine {
    /// Initializes `librime` against `config` (strictly local shared + user
    /// directories), deploys any pending schema/dictionary changes, and opens a
    /// typing session on `config.schema_id`.
    pub fn new(config: UserDictionaryConfig) -> Result<Self> {
        acquire_runtime(&config)?;
        let api = match unsafe { rime_api() } {
            Ok(api) => api,
            Err(err) => {
                release_runtime();
                return Err(err);
            }
        };

        let create_session = match api.create_session {
            Some(f) => f,
            None => {
                release_runtime();
                bail!("librime missing create_session");
            }
        };
        let session_id = unsafe { create_session() };
        if session_id == 0 {
            release_runtime();
            bail!("librime create_session failed");
        }

        let schema_c = CString::new(config.schema_id.as_str()).map_err(|e| {
            if let Some(destroy) = api.destroy_session {
                unsafe { destroy(session_id) };
            }
            release_runtime();
            anyhow::anyhow!("invalid schema_id: {e}")
        })?;
        if let Some(select_schema) = api.select_schema {
            let ok = unsafe { select_schema(session_id, schema_c.as_ptr()) };
            if ok == ffi::RIME_FALSE {
                if let Some(destroy) = api.destroy_session {
                    unsafe { destroy(session_id) };
                }
                release_runtime();
                bail!("librime failed to select schema `{}`", config.schema_id);
            }
        }

        let mut engine = Self {
            session_id,
            mode: TypingMode::Chinese,
            was_composing: false,
            config,
        };
        engine.sync_ascii_mode();
        Ok(engine)
    }

    #[must_use]
    pub fn config(&self) -> &UserDictionaryConfig {
        &self.config
    }

    /// Returns the active Rime schema ID reported by `librime`.
    #[must_use]
    pub fn active_schema_id(&self) -> Option<String> {
        let api = unsafe { rime_api().ok()? };
        let get_schema = api.get_current_schema?;
        let mut buf = [0u8; 128];
        let ok = unsafe { get_schema(self.session_id, buf.as_mut_ptr().cast(), buf.len()) };
        if ok == ffi::RIME_FALSE {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Some(String::from_utf8_lossy(&buf[..end]).into_owned())
    }

    fn sync_ascii_mode(&mut self) {
        if let Ok(api) = unsafe { rime_api() } {
            if let Some(set_option) = api.set_option {
                let ascii = match self.mode {
                    TypingMode::Chinese => ffi::RIME_FALSE,
                    TypingMode::English => ffi::RIME_TRUE,
                };
                unsafe {
                    set_option(self.session_id, c"ascii_mode".as_ptr(), ascii);
                }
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
        let has_commit = unsafe { get_commit(self.session_id, &mut commit) };
        if has_commit == ffi::RIME_FALSE {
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
        text.filter(|t| !t.is_empty())
    }

    fn read_composition(&self) -> Option<CompositionState> {
        let api = unsafe { rime_api().ok()? };
        let get_context = api.get_context?;
        let free_context = api.free_context?;
        let mut ctx = ffi::RimeContext::zeroed();
        let ok = unsafe { get_context(self.session_id, &mut ctx) };
        if ok == ffi::RIME_FALSE {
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
            let cursor_bytes = (ctx.composition.cursor_pos.max(0) as usize).min(preedit.len());
            let mut safe_boundary = cursor_bytes;
            while safe_boundary > 0 && !preedit.is_char_boundary(safe_boundary) {
                safe_boundary -= 1;
            }
            let caret_utf16 = preedit[..safe_boundary].encode_utf16().count();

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

            let highlighted_index = ctx.menu.highlighted_candidate_index.max(0) as usize;
            let page_no = ctx.menu.page_no.max(0) as usize;
            let has_more = ctx.menu.is_last_page == ffi::RIME_FALSE;

            Some(CompositionState {
                preedit,
                caret_utf16,
                raw_input,
                candidates,
                highlighted_index,
                page_no,
                has_more,
            })
        } else {
            None
        };

        unsafe { free_context(&mut ctx) };
        state
    }

    fn outcome_after_action(&mut self, handled: bool) -> TypingOutcome {
        let prev_composing = self.was_composing;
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
        if prev_composing && handled {
            TypingOutcome::Cancelled
        } else {
            TypingOutcome::PassThrough
        }
    }
}

impl Drop for RimeTypingEngine {
    fn drop(&mut self) {
        if let Ok(api) = unsafe { rime_api() } {
            if let Some(destroy) = api.destroy_session {
                unsafe { destroy(self.session_id) };
            }
        }
        release_runtime();
    }
}

fn key_to_keysym(key: KeyInput) -> Option<c_int> {
    match key {
        KeyInput::Char(c) if c.is_ascii() && !c.is_ascii_control() => Some(c as c_int),
        KeyInput::Char(_) => None,
        KeyInput::Digit(d @ 1..=9) => Some(c_int::from(b'0' + d)),
        KeyInput::Digit(_) => None,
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
        KeyInput::Shift => None,
    }
}

impl TypingEngine for RimeTypingEngine {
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
        if self.mode == TypingMode::English {
            return TypingOutcome::PassThrough;
        }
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
