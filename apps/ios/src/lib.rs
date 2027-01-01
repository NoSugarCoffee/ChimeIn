#[cfg(all(target_os = "ios", feature = "app"))]
mod app;
#[cfg(feature = "app")]
mod dictation;
#[cfg(feature = "app")]
use dictation::*;
mod candidate;
mod ffi;
mod group;
mod ipc;
mod models;
#[cfg(any(feature = "app", feature = "keyboard", test))]
mod rime;
mod session;
#[cfg(all(target_os = "ios", feature = "fixture"))]
mod host;
#[cfg(all(target_os = "ios", feature = "keyboard"))]
mod keyboard;
#[cfg(any(test, feature = "keyboard"))]
mod keys;
#[cfg(all(feature = "app", any(test, target_os = "ios")))]
mod speech;
#[cfg(feature = "app")]
mod download;
#[cfg(feature = "app")]
mod deploy;

#[cfg(all(target_os = "ios", feature = "app"))]
mod audio;
#[cfg(feature = "app")]
mod capture;
#[cfg(all(target_os = "ios", feature = "app"))]
mod recording;
