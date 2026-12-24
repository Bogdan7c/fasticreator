//! Плавные кадры открытого монтажа: какие нужны, каких ещё нет и что рисовать следующим. Рисует их помощник, а
//! ведёт его [`super::cache_desk`].
use super::EditorApp;
use crate::{model::ids::ClipId, workspace::SmoothSettings};
use media_engine::{
    smooth::{SmoothNeed, SmoothPart, SmoothShelf, Wanted},
    time::{MediaRange, MediaTime},
    timeline::{RetouchShelves, Timeline},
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
    /// Сколько файлов уже признали безнадёжными: плавными, чистыми и подробными.
    hopeless: [usize; 3],
    /// Плавные кадры рисуют по готовому материалу и ждут его: номера его перемен.
    retouched: [u64; 2],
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
        (shelf, ready): (&SmoothShelf, RetouchShelves<'_>),
        position: MediaTime,
        // С какими файлами не выходит: плавных кадров, чистки и деталей.
        [hopeless, noisy, plain]: [&[PathBuf]; 3],
    ) {
        let Some(montage) = montage else { return };
        let edition = shelf.edition();
        let is_same_montage = self
            .basis
            .as_ref()
            .is_some_and(|basis| Arc::ptr_eq(&basis.montage, montage) && basis.shelf == *shelf);
        let refused = [hopeless.len(), noisy.len(), plain.len()];
        let retouched = [ready.clean.edition(), ready.detail.edition()];
        let is_same_work = self.basis.as_ref().is_some_and(|basis| {
            basis.edition == edition && basis.hopeless == refused && basis.retouched == retouched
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
            !hopeless.contains(&need.source) && is_retouched(need, ready, [noisy, plain])
        };
        self.lacking = shelf.lacking(&self.needs, position, can_draw);
        self.basis = Some(Basis {
            montage: montage.clone(),
            shelf: shelf.clone(),
            edition,
            hopeless: refused,
            retouched,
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

/// Готов ли материал, по которому рисуют кадры клипа. Клип без ретуши ничего не ждёт.
fn is_retouched(need: &SmoothNeed, ready: RetouchShelves<'_>, refused: [&[PathBuf]; 2]) -> bool {
    let moments = || need.frames.iter().map(|frame| frame.at);
    let (Some(first), Some(last)) = (moments().min(), moments().max()) else {
        return true;
    };
    let used = MediaRange::new(
        MediaTime::from_ticks(first),
        MediaTime::from_ticks(last + 1),
    );
    ready.is_ready(need.retouch, &need.source, used, refused)
}

impl EditorApp {
    /// Раз в кадр: какие плавные кадры нужны монтажу на экране.
    /// `refused` — с какими файлами не вышло: плавных кадров, чистки и деталей.
    pub(super) fn follow_smooth(&mut self, refused: [&[PathBuf]; 3]) {
        let settings: SmoothSettings = self.workspace.settings().smooth_motion;
        self.playback.set_smooth_look(settings);
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        self.smooth.follow(
            montage,
            (
                &self.playback.shelves().smooth,
                RetouchShelves {
                    clean: &self.playback.shelves().clean,
                    detail: &self.playback.shelves().detail,
                },
            ),
            self.playback.position(),
            refused,
        );
    }
}

#[cfg(test)]
#[path = "smooth_desk_tests.rs"]
pub(super) mod tests;
