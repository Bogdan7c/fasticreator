//! Светлый или тёмный рабочий стол, по данным xdg-desktop-portal.
//!
//! winit на Wayland системную тему не сообщает, поэтому окно спрашивает портал само. Портал
//! отвечает асинхронно и присылает смены темы всю жизнь программы, так что слушает отдельный
//! поток, а окно забирает новости, когда просыпается.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Context as _;
use ashpd::desktop::settings::{ColorScheme, Settings};
use egui::Theme;
use futures_util::StreamExt as _;

/// Слушатель темы рабочего стола.
pub(super) struct DesktopTheme {
    news: Receiver<Theme>,
}

impl DesktopTheme {
    /// Запускает слушателя. Без портала тема останется неизвестной, а интерфейс — тёмным.
    pub(super) fn listen(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (deliver, news) = channel();
        let listener = std::thread::Builder::new().name("desktop-theme".to_owned());
        let started = listener.spawn(move || {
            if let Err(error) = pollster::block_on(follow(&deliver, &*wake)) {
                eprintln!("Тема рабочего стола неизвестна: {error:#}");
            }
        });
        if let Err(error) = started {
            eprintln!("Не удалось следить за темой рабочего стола: {error}");
        }
        Self { news }
    }

    /// Последняя смена темы с прошлого опроса.
    pub(super) fn take_change(&self) -> Option<Theme> {
        self.news.try_iter().last()
    }
}

async fn follow(deliver: &Sender<Theme>, wake: &(dyn Fn() + Send + Sync)) -> anyhow::Result<()> {
    let settings = Settings::new().await.context("портал не отвечает")?;
    // Подписка раньше первого чтения: смена между ними не потеряется.
    let mut changes = settings.receive_color_scheme_changed().await?;
    let mut scheme = settings.color_scheme().await?;
    loop {
        // Окно закрыто: слушать больше некому.
        if deliver.send(theme_of(scheme)).is_err() {
            return Ok(());
        }
        wake();
        match changes.next().await {
            Some(next) => scheme = next,
            None => return Ok(()),
        }
    }
}

/// «Нет предпочтений» по правилам портала означает обычный вид, а у этой программы он тёмный.
fn theme_of(scheme: ColorScheme) -> Theme {
    match scheme {
        ColorScheme::PreferLight => Theme::Light,
        ColorScheme::PreferDark | ColorScheme::NoPreference => Theme::Dark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_change_matters() {
        let (deliver, news) = channel();
        let desktop = DesktopTheme { news };
        assert_eq!(desktop.take_change(), None);
        deliver.send(theme_of(ColorScheme::PreferLight)).unwrap();
        deliver.send(theme_of(ColorScheme::NoPreference)).unwrap();
        assert_eq!(desktop.take_change(), Some(Theme::Dark));
        assert_eq!(desktop.take_change(), None);
        // Слушатель умер вместе с порталом: тема просто больше не меняется.
        drop(deliver);
        assert_eq!(desktop.take_change(), None);
    }
}
