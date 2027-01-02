#[cfg(all(target_os = "ios", feature = "app"))]
mod app;
#[cfg(feature = "app")]
mod dictation;
#[cfg(feature = "app")]
use dictation::*;
mod candidate;
#[cfg(feature = "app")]
mod deploy;
#[cfg(feature = "app")]
mod download;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
mod ffi;
#[cfg(any(test, feature = "app", feature = "keyboard", feature = "fixture"))]
mod group;
#[cfg(all(target_os = "ios", feature = "fixture"))]
mod host;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
mod ipc;
#[cfg(all(target_os = "ios", feature = "keyboard"))]
mod keyboard;
#[cfg(any(test, feature = "keyboard"))]
mod keys;
#[cfg(any(test, feature = "keyboard"))]
mod layout;
#[cfg(any(test, feature = "keyboard"))]
mod marked;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
mod models;
#[cfg(all(target_os = "ios", any(feature = "app", feature = "keyboard")))]
mod notify;
#[cfg(any(test, feature = "keyboard"))]
mod palette;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
mod rime;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
mod session;
#[cfg(any(test, feature = "keyboard"))]
mod space;
#[cfg(all(feature = "app", any(test, target_os = "ios")))]
mod speech;
#[cfg(any(test, feature = "keyboard"))]
mod voice;
#[cfg(any(test, feature = "keyboard"))]
mod voice_punct;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
mod warm;
#[cfg(all(target_os = "ios", feature = "app"))]
mod warm_host;

#[cfg(all(target_os = "ios", feature = "app"))]
mod audio;
#[cfg(feature = "app")]
mod capture;
#[cfg(all(target_os = "ios", feature = "app"))]
mod recording;
