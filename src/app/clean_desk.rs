//! Файлы открытого монтажа, из которых просили убрать шум: какие куски нужны, каких ещё нет и что чистить следующим.
//! Чистит их помощник, а ведёт его [`super::cache_desk`].
use super::EditorApp;
use crate::model::ids::ClipId;
use media_engine::{
    denoise::{CleanNeed, CleanPart, CleanShelf},
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Для чего считали в прошлый раз: пока это прежнее, считать заново незачем.
struct Basis {
    montage: Arc<Timeline>,
    shelf: CleanShelf,
    edition: u64,
    /// Сколько файлов уже признали безнадёжными.
    hopeless: usize,
}

#[derive(Default)]
pub(super) struct CleanDesk {
    basis: Option<Basis>,
    needs: Vec<CleanNeed>,
    wanted: HashSet<CleanPart>,
    /// Готовая доля каждого клипа, в порядке `needs`.
    shares: Vec<f32>,
    lacking: Option<CleanPart>,
}

impl CleanDesk {
    /// Смотрит на монтаж, который сейчас на экране. `None` — на экране не документ.
    fn follow(
        &mut self,
        montage: Option<&Arc<Timeline>>,
        shelf: &CleanShelf,
        position: MediaTime,
        hopeless: &[PathBuf],
    ) {
        let Some(montage) = montage else { return };
        let edition = shelf.edition();
        let known = self.basis.as_ref();
        let is_same_montage = known
            .is_some_and(|basis| Arc::ptr_eq(&basis.montage, montage) && basis.shelf == *shelf);
        let is_same_work =
            known.is_some_and(|basis| basis.edition == edition && basis.hopeless == hopeless.len());
        if is_same_montage && is_same_work {
            return;
        }
        if !is_same_montage {
            let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
            self.needs = montage.footage_to_clean(whole);
            let parts = self.needs.iter().flat_map(|need| &need.parts);
            self.wanted = parts.cloned().collect();
        }
        self.shares = self.needs.iter().map(|need| shelf.share(need)).collect();
        let is_hopeless = |file: &Path| hopeless.iter().any(|known| known == file);
        self.lacking = shelf.lacking(&self.needs, position, is_hopeless);
        self.basis = Some(Basis {
            montage: montage.clone(),
            shelf: shelf.clone(),
            edition,
            hopeless: hopeless.len(),
        });
    }

    /// Кусок, который пора чистить.
    pub(super) const fn lacking(&self) -> Option<&CleanPart> {
        self.lacking.as_ref()
    }

    /// Нужен ли ещё начатый кусок.
    pub(super) fn still_wants(&self, part: &CleanPart) -> bool {
        self.wanted.contains(part)
    }

    /// Файл клипа, готовая доля и сколько кусков ему нужно. `None` — клип о чистке не просил.
    pub(super) fn state_of(&self, clip: ClipId) -> Option<(&Path, f32, usize)> {
        let mut needs = self.needs.iter();
        let place = needs.position(|need| need.clip == clip.value())?;
        let parts = &self.needs[place].parts;
        let share = self.shares.get(place).copied().unwrap_or(0.0);
        Some((&parts.first()?.source, share, parts.len()))
    }

    /// Кеш очистили или сменился проект.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

impl EditorApp {
    /// Раз в кадр: какой чистый материал нужен монтажу на экране.
    pub(super) fn follow_clean(&mut self, hopeless: &[PathBuf]) {
        let settings = self.workspace.settings().noise;
        self.state.noise_starts_with = settings.strength();
        let look = settings.look();
        self.playback.set_noise_look(look);
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        self.clean.follow(
            montage,
            &self.playback.shelves().clean,
            self.playback.position(),
            hopeless,
        );
    }
}

#[cfg(test)]
#[path = "clean_desk_tests.rs"]
mod tests;
