//! Linux native host: единственный владелец окна и shared GPU.
//! Документ, SaveFlow и ProjectClock остаются у EditorApp.
mod native;
mod settings;
#[cfg(test)]
mod tests;
pub(crate) use native::run;
pub(crate) use settings::{WindowSettings, validate_host_environment};
