#[cfg(all(target_os = "ios", feature = "app"))]
mod app;
#[cfg(feature = "app")]
mod dictation;
#[cfg(feature = "app")]
use dictation::*;
mod candidate;
#[cfg(all(target_os = "ios", feature = "fixture"))]
mod host;
#[cfg(all(target_os = "ios", feature = "keyboard"))]
mod keyboard;
#[cfg(any(test, feature = "keyboard"))]
mod keys;
#[cfg(all(feature = "app", any(test, target_os = "ios")))]
mod speech;

#[cfg(all(target_os = "ios", feature = "app"))]
mod audio;
#[cfg(feature = "app")]
mod capture;
#[cfg(all(target_os = "ios", feature = "app"))]
mod recording;
