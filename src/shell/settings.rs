//! Настройки запуска host: CLI не зависит от реализации оконного цикла.
use crate::{config::AppConfig, model::fixtures::RunRequest};
use winit::{dpi::LogicalSize, window::WindowAttributes};

/// Временный выбор host для smoke и отката; legacy удаляется в S20/S21.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostKind {
    Native,
    Legacy,
}

impl HostKind {
    pub(crate) fn parse(value: Option<&str>) -> anyhow::Result<Self> {
        match value {
            None | Some("native") => Ok(Self::Native),
            Some("legacy") => Ok(Self::Legacy),
            Some(other) => {
                anyhow::bail!("Unknown FASTICUT_HOST={other:?}; expected native or legacy")
            }
        }
    }

    pub(crate) fn from_environment() -> anyhow::Result<Self> {
        match std::env::var("FASTICUT_HOST") {
            Ok(value) => Self::parse(Some(&value)),
            Err(std::env::VarError::NotPresent) => Self::parse(None),
            Err(error) => Err(anyhow::anyhow!("Invalid FASTICUT_HOST: {error}")),
        }
    }
}

/// Shell получает owned настройки, а не доступ к изменяемому config редактора.
#[derive(Clone, Debug)]
pub(crate) struct WindowSettings {
    pub(crate) title: String,
    pub(crate) start_size: egui::Vec2,
    pub(crate) minimum_size: egui::Vec2,
    /// Basic recovery budget; полную адаптивную wake/idle policy вводит S27.
    pub(crate) surface_retry_delay: std::time::Duration,
    /// Ограничение ожидания уже отправленных команд перед разрушением GPU.
    pub(crate) gpu_drain_timeout: std::time::Duration,
}

impl WindowSettings {
    pub(crate) fn from_request(config: &AppConfig, run: &RunRequest) -> Self {
        Self {
            title: config.copy.app_name.clone(),
            start_size: run.window_size.unwrap_or(egui::vec2(1360.0, 780.0)),
            minimum_size: config.layout.min_window_size,
            surface_retry_delay: std::time::Duration::from_millis(16),
            gpu_drain_timeout: std::time::Duration::from_secs(5),
        }
    }

    pub(crate) fn attributes(&self) -> WindowAttributes {
        winit::window::Window::default_attributes()
            .with_title(&self.title)
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(self.start_size.x, self.start_size.y))
            .with_min_inner_size(LogicalSize::new(self.minimum_size.x, self.minimum_size.y))
    }
}
