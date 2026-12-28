pub mod area;
#[cfg(any(windows, test))]
pub mod audio;
#[cfg(any(windows, test))]
pub mod brightness;
pub mod canvas;
pub mod desktop;
pub mod distribution;
pub mod dock;
pub mod files;
pub mod home;
mod home_cards;
pub mod icons;
pub mod input;
pub mod installer;
pub mod keyboard;
pub mod launch;
pub mod layout;
pub mod library;
pub mod maintenance;
pub mod media;
pub mod mixer;
#[cfg(windows)]
pub mod native_area;
pub mod neo;
#[cfg(windows)]
pub mod neo_link;
pub mod network;
pub mod onboarding;
pub mod panel;
pub mod practice;
pub mod profile;
pub mod rescue;
pub mod running;
pub mod settings;
pub mod shell_policy;
pub mod stage;
pub mod startup;
pub mod tasks;
pub mod tray;
pub mod tray_host;
#[cfg(any(test, windows))]
pub mod tray_image;
pub mod tray_wire;
pub mod ui;

#[cfg(test)]
mod legibility;
