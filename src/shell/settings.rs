//! Настройки запуска host: CLI не зависит от реализации оконного цикла.
use super::launch::RunRequest;
use crate::config::AppConfig;
use winit::{
    dpi::LogicalSize, platform::wayland::WindowAttributesExtWayland, window::WindowAttributes,
};

/// Не настройка: то же имя носят файлы ярлыка и значка.
const DESKTOP_NAME: &str = "fasticreator";

/// Старый override не игнорируем: владелец должен увидеть удаление legacy host,
/// а не получить другой runtime с молчаливо изменённой конфигурацией запуска.
pub(super) fn validate_host_override(value: Option<&str>) -> anyhow::Result<()> {
    match value {
        None | Some("native") => Ok(()),
        Some(other) => {
            anyhow::bail!(
                "Unsupported FASTICREATOR_HOST={other:?}; only native is available (legacy host removed)"
            )
        }
    }
}

pub(crate) fn validate_host_environment() -> anyhow::Result<()> {
    match std::env::var("FASTICREATOR_HOST") {
        Ok(value) => validate_host_override(Some(&value)),
        Err(std::env::VarError::NotPresent) => validate_host_override(None),
        Err(error) => Err(anyhow::anyhow!("Invalid FASTICREATOR_HOST: {error}")),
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
    /// После такой тишины прокрутка без явного конца закрывается.
    pub(crate) wheel_quiet_time: std::time::Duration,
    /// Сколько кадров подряд можно потерять из-за отказа surface до fatal.
    pub(crate) max_consecutive_surface_failures: u32,
    /// Ограничение ожидания уже отправленных команд перед разрушением GPU.
    pub(crate) gpu_drain_timeout: std::time::Duration,
}

impl WindowSettings {
    /// Берёт значения из `config.shell` и отклоняет недопустимые до создания окна.
    pub(crate) fn from_request(config: &AppConfig, run: &RunRequest) -> anyhow::Result<Self> {
        config.shell.validate()?;
        Ok(Self {
            title: config.copy.app_name.clone(),
            start_size: run.window_size.unwrap_or(config.shell.start_window_size),
            minimum_size: config.layout.min_window_size,
            surface_retry_delay: config.shell.surface_retry_delay,
            wheel_quiet_time: config.shell.wheel_quiet_time,
            max_consecutive_surface_failures: config.shell.max_consecutive_surface_failures,
            gpu_drain_timeout: config.shell.gpu_drain_timeout,
        })
    }

    pub(crate) fn attributes(&self) -> WindowAttributes {
        let attributes = winit::window::Window::default_attributes()
            .with_title(&self.title)
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(self.start_size.x, self.start_size.y))
            .with_min_inner_size(LogicalSize::new(self.minimum_size.x, self.minimum_size.y));
        // По этому имени рабочий стол находит значок и ярлык программы (`packaging/linux`).
        WindowAttributesExtWayland::with_name(attributes, DESKTOP_NAME, "")
    }
}
