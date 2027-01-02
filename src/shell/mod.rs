//! Linux native host: единственный владелец окна и shared GPU.
//! Документ, SaveFlow и ProjectClock остаются у EditorApp.
mod call;
mod closing;
mod desktop_theme;
mod frame_policy;
mod gpu;
mod launch;
mod native;
mod settings;
#[cfg(test)]
mod tests;
mod wayland_drop;
mod wheel;
pub(crate) use launch::{CliRequest, parse_args, usage};
pub(crate) use native::run;
pub(crate) use settings::{WindowSettings, validate_host_environment};
