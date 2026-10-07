//! Настройки запуска host: CLI не зависит от реализации оконного цикла.
use crate::{config::AppConfig, model::fixtures::RunRequest};
use winit::{dpi::LogicalSize, window::WindowAttributes};

/// Старый override не игнорируем: владелец должен увидеть удаление legacy host,
/// а не получить другой runtime с молчаливо изменённой конфигурацией запуска.
pub(super) fn validate_host_override(value: Option<&str>) -> anyhow::Result<()> {
    match value {
        None | Some("native") => Ok(()),
        Some(other) => {
            anyhow::bail!(
                "Unsupported FASTICUT_HOST={other:?}; only native is available (legacy host removed)"
            )
        }
    }
}

pub(crate) fn validate_host_environment() -> anyhow::Result<()> {
    match std::env::var("FASTICUT_HOST") {
        Ok(value) => validate_host_override(Some(&value)),
        Err(std::env::VarError::NotPresent) => validate_host_override(None),
        Err(error) => Err(anyhow::anyhow!("Invalid FASTICUT_HOST: {error}")),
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
