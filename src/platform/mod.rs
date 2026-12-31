//! Win32 と WinRT との境界。`unsafe` を書けるのはこのモジュールだけ。

#![allow(unsafe_code)]

pub mod alarm;
pub mod appbar;
pub mod apps;
pub mod autostart;
pub mod brightness;
pub mod clock;
pub mod closing;
mod com;
pub mod foreground;
pub mod fullscreen;
mod gpu;
pub mod hash;
pub mod hotkey;
pub mod http;
pub mod icon;
pub mod input;
pub mod key_recorder;
pub mod language;
pub mod launch;
pub mod log_file;
pub mod media;
pub mod monitors;
pub mod motion;
mod network;
pub mod package;
pub mod picture;
pub mod process;
pub mod protect;
pub mod settings_window;
pub mod showing;
pub mod single_instance;
pub mod store;
pub mod system;
pub mod text;
pub mod touch;
pub mod tray;
pub mod volume;
pub mod wallpaper;
pub mod wheel;
pub mod window_hook;
