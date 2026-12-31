//! Путь цвета кадра, о котором спрашивали последним. Спрашивают о нём и по многу раз в секунду, а рисовать ради этого одно и то же незачем.
//! Самой картинки здесь нет: видеопамять из-за вопроса не держат.
use super::{
    frames::{FrameFacts, FrameWish},
    montages::MontageKey,
};
use media_engine::render::ColourPath;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Чаще этого кадр, которому чего-то не хватило, ради пути цвета не перерисовывают. Не настройка: недостающее готовится секундами.
const REDRAWS_EVERY: Duration = Duration::from_millis(250);

/// Путь цвета и кадр, о котором он рассказывает.
pub(super) struct ColourTold {
    pub about: FrameFacts,
    pub path: ColourPath,
}

#[derive(Default)]
pub(super) struct NotedPath(Option<Noted>);

struct Noted {
    montage: MontageKey,
    wish: FrameWish,
    drawn: Instant,
    told: Arc<ColourTold>,
}

impl NotedPath {
    /// Прежний ответ, если он о том же кадре. Целый не стареет: сменится хоть что-нибудь — сменится и ключ монтажа.
    pub fn recall(&self, montage: &MontageKey, wish: &FrameWish) -> Option<&Arc<ColourTold>> {
        let own = self.0.as_ref()?;
        let is_same = own.montage == *montage && own.wish == *wish;
        let is_whole = own.told.about.lacking.is_empty();
        let still_holds = is_same && (is_whole || own.drawn.elapsed() < REDRAWS_EVERY);
        still_holds.then_some(&own.told)
    }

    pub fn note(&mut self, montage: MontageKey, wish: FrameWish, told: Arc<ColourTold>) {
        self.0 = Some(Noted {
            montage,
            wish,
            drawn: Instant::now(),
            told,
        });
    }
}
