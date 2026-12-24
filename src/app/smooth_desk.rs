//! Плавные кадры открытого монтажа: какие нужны, каких ещё нет и что рисовать следующим. Рисует их помощник, а
//! ведёт его [`super::cache_desk`].
use super::EditorApp;
use crate::{model::ids::ClipId, workspace::SmoothSettings};
use media_engine::{
    denoise::{CleanPart, CleanShelf},
    smooth::{SmoothNeed, SmoothPart, SmoothShelf, Wanted},
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Для чего считали в прошлый раз: пока это прежнее, считать заново незачем.
struct Basis {
    montage: Arc<Timeline>,
    shelf: SmoothShelf,
    edition: u64,
    /// Сколько файлов уже признали безнадёжными: плавными и чистыми.
    hopeless: [usize; 2],
    /// Плавные кадры рисуют по чистому материалу и ждут его.
    clean: (CleanShelf, u64),
}

#[derive(Default)]
pub(super) struct SmoothDesk {
    basis: Option<Basis>,
    needs: Vec<SmoothNeed>,
    /// Те же кадры для быстрого вопроса «нужен ли ещё».
    wanted: HashMap<PathBuf, HashSet<Wanted>>,
    /// Готовая доля каждого клипа, в порядке `needs`.
    shares: Vec<f32>,
    lacking: Option<SmoothPart>,
}

impl SmoothDesk {
    /// Смотрит на монтаж, который сейчас на экране. `None` — на экране не документ.
    fn follow(
        &mut self,
        montage: Option<&Arc<Timeline>>,
        (shelf, clean): (&SmoothShelf, &CleanShelf),
        position: MediaTime,
        // С какими файлами не выходит: плавных кадров и чистки.
        [hopeless, noisy]: [&[PathBuf]; 2],
    ) {
        let Some(montage) = montage else { return };
        let edition = shelf.edition();
        let is_same_montage = self
            .basis
            .as_ref()
            .is_some_and(|basis| Arc::ptr_eq(&basis.montage, montage) && basis.shelf == *shelf);
        let refused = [hopeless.len(), noisy.len()];
        let is_same_work = self.basis.as_ref().is_some_and(|basis| {
            basis.edition == edition
                && basis.hopeless == refused
                && basis.clean == (clean.clone(), clean.edition())
        });
        if is_same_montage && is_same_work {
            return;
        }
        if !is_same_montage {
            let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
            self.needs = montage.frames_to_smooth(whole);
            self.wanted.clear();
            for need in &self.needs {
                let known = self.wanted.entry(need.source.clone()).or_default();
                known.extend(need.frames.iter().copied());
            }
        }
        self.shares = self.needs.iter().map(|need| shelf.share(need)).collect();
        let can_draw = |need: &SmoothNeed| {
            !hopeless.contains(&need.source)
                && (noisy.contains(&need.source) || is_clean(need, clean))
        };
        self.lacking = shelf.lacking(&self.needs, position, can_draw);
        self.basis = Some(Basis {
            montage: montage.clone(),
            shelf: shelf.clone(),
            edition,
            hopeless: refused,
            clean: (clean.clone(), clean.edition()),
        });
    }

    /// Кусок, который пора рисовать.
    pub(super) const fn lacking(&self) -> Option<&SmoothPart> {
        self.lacking.as_ref()
    }

    /// Нужен ли ещё начатый кусок. Клип могли подрезать: пока нужен хоть один кадр, дорисовать дешевле, чем
    /// начинать снова.
    pub(super) fn still_wants(&self, part: &SmoothPart) -> bool {
        let is_same_look = |basis: &Basis| basis.shelf.look() == part.look;
        self.basis.as_ref().is_some_and(is_same_look)
            && self
                .wanted
                .get(&part.source)
                .is_some_and(|wanted| part.frames.iter().any(|frame| wanted.contains(frame)))
    }

    /// Файл клипа, готовая доля и сколько кадров ему нужно. `None` — клип о плавности не просил.
    pub(super) fn state_of(&self, clip: ClipId) -> Option<(&Path, f32, usize)> {
        let place = self
            .needs
            .iter()
            .position(|need| need.clip == clip.value())?;
        let need = &self.needs[place];
        let share = self.shares.get(place).copied().unwrap_or(0.0);
        Some((&need.source, share, need.frames.len()))
    }

    /// Кеш очистили или сменился проект.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Готов ли чистый материал для всех кадров клипа. Клип, который чистить не просили, ничего не ждёт.
fn is_clean(need: &SmoothNeed, shelf: &CleanShelf) -> bool {
    let Some(mark) = need.clean else { return true };
    let moments = || need.frames.iter().map(|frame| frame.at);
    let (Some(first), Some(last)) = (moments().min(), moments().max()) else {
        return true;
    };
    let used = MediaRange::new(
        MediaTime::from_ticks(first),
        MediaTime::from_ticks(last + 1),
    );
    let parts = CleanPart::covering(&need.source, mark.look, used);
    parts.iter().all(|part| shelf.has(part))
}

impl EditorApp {
    /// Раз в кадр: какие плавные кадры нужны монтажу на экране.
    pub(super) fn follow_smooth(&mut self, hopeless: &[PathBuf], noisy: &[PathBuf]) {
        let settings: SmoothSettings = self.workspace.settings().smooth_motion;
        self.playback.set_smooth_look(settings);
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        self.smooth.follow(
            montage,
            (
                &self.playback.shelves().smooth,
                &self.playback.shelves().clean,
            ),
            self.playback.position(),
            [hopeless, noisy],
        );
    }
}

#[cfg(test)]
#[path = "smooth_desk_tests.rs"]
pub(super) mod tests;
