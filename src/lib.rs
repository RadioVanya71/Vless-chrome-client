mod access;
pub mod applications;
#[cfg(all(test, windows))]
#[path = "../tests/support/chrome.rs"]
mod browser_fixture;
pub mod chrome;
pub mod config;
pub(crate) mod diagnostics;
pub mod failover;
pub mod geography;
pub mod health;
pub mod http_proxy;
pub mod model;
pub mod native;
pub mod protocol;
pub mod proxy;
pub mod routing;
pub mod selection;
pub mod subscription;
pub mod traffic;
pub mod ui;
pub mod updates;

#[cfg(all(test, windows))]
#[path = "../tests/support/panel.rs"]
mod panel_fixture;
