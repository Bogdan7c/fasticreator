//! Копии файлов открытого монтажа, которые просили клипы: материал без шума и материал с деталями. Какие куски нужны,
//! каких ещё нет и что делать следующим. Делает их помощник, а ведёт его [`super::cache_desk`].
use super::EditorApp;
use crate::model::ids::ClipId;
use media_engine::{
    copies::{CopyLook, CopyNeed, CopyPart, CopyShelf},
    denoise::NoiseLook,
    detail::{DetailLook, DetailPart},
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Для чего считали в прошлый раз: пока это прежнее, считать заново незачем.
struct Basis<L> {
    montage: Arc<Timeline>,
    shelf: CopyShelf<L>,
    edition: u64,
    others: Others,
}

/// Номера перемен всего, от чего зависит, можно ли делать кусок.
type Others = [u64; 3];

pub(super) struct CopyDesk<L> {
    basis: Option<Basis<L>>,
    needs: Vec<CopyNeed<L>>,
    wanted: HashSet<CopyPart<L>>,
    /// Готовая доля каждого клипа, в порядке `needs`.
    shares: Vec<f32>,
    lacking: Option<CopyPart<L>>,
}

pub(super) type CleanDesk = CopyDesk<NoiseLook>;
pub(super) type DetailDesk = CopyDesk<DetailLook>;

impl<L> Default for CopyDesk<L> {
    fn default() -> Self {
        Self {
            basis: None,
            needs: Vec::new(),
            wanted: HashSet::new(),
            shares: Vec::new(),
            lacking: None,
        }
    }
}

/// Правило, по которому выбирают следующий кусок.
struct Rule<'a, L> {
    /// Что нужно монтажу целиком.
    needs: &'a dyn Fn(&Timeline, MediaRange) -> Vec<CopyNeed<L>>,
    /// Можно ли делать этот кусок сейчас.
    can_make: &'a dyn Fn(&CopyPart<L>) -> bool,
    /// Меняются вместе с ответом `can_make`.
    others: Others,
}

impl<L: CopyLook> CopyDesk<L> {
    /// Смотрит на монтаж, который сейчас на экране. `None` — на экране не документ.
    fn follow(
        &mut self,
        montage: Option<&Arc<Timeline>>,
        shelf: &CopyShelf<L>,
        position: MediaTime,
        rule: &Rule<'_, L>,
    ) {
        let Some(montage) = montage else { return };
        let edition = shelf.edition();
        let known = self.basis.as_ref();
        let is_same_montage = known
            .is_some_and(|basis| Arc::ptr_eq(&basis.montage, montage) && basis.shelf == *shelf);
        let is_same_work =
            known.is_some_and(|basis| basis.edition == edition && basis.others == rule.others);
        if is_same_montage && is_same_work {
            return;
        }
        if !is_same_montage {
            let whole = MediaRange::new(MediaTime::ZERO, montage.duration);
            self.needs = (rule.needs)(montage, whole);
            let parts = self.needs.iter().flat_map(|need| &need.parts);
            self.wanted = parts.cloned().collect();
        }
        self.shares = self.needs.iter().map(|need| shelf.share(need)).collect();
        self.lacking = shelf.lacking(&self.needs, position, rule.can_make);
        self.basis = Some(Basis {
            montage: montage.clone(),
            shelf: shelf.clone(),
            edition,
            others: rule.others,
        });
    }

    /// Кусок, который пора делать.
    pub(super) const fn lacking(&self) -> Option<&CopyPart<L>> {
        self.lacking.as_ref()
    }

    /// Нужен ли ещё начатый кусок.
    pub(super) fn still_wants(&self, part: &CopyPart<L>) -> bool {
        self.wanted.contains(part)
    }

    /// Файл клипа, готовая доля и сколько кусков ему нужно. `None` — клип о копии не просил.
    pub(super) fn state_of(&self, clip: ClipId) -> Option<(&Path, f32, usize)> {
        let mut needs = self.needs.iter();
        let place = needs.position(|need| need.clip == clip.value())?;
        let parts = &self.needs[place].parts;
        let share = self.shares.get(place).copied().unwrap_or(0.0);
        Some((&parts.first()?.source, share, parts.len()))
    }

    /// Куски, которые нужны клипу. `None` — клип о копии не просил.
    pub(super) fn parts_of(&self, clip: ClipId) -> Option<&[CopyPart<L>]> {
        let need = self.needs.iter().find(|need| need.clip == clip.value())?;
        Some(&need.parts)
    }

    /// Кеш очистили или сменился проект.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }
}

impl EditorApp {
    /// Раз в кадр: какой чистый материал нужен монтажу на экране. `noisy` — из каких файлов шум убрать не вышло.
    pub(super) fn follow_clean(&mut self, noisy: &[PathBuf]) {
        let settings = self.workspace.settings().noise;
        self.state.enhance.noise_strength = settings.strength();
        self.playback.set_noise_look(settings.look());
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        let rule = Rule {
            needs: &|montage, span| montage.footage_to_clean(span),
            can_make: &|part| !noisy.contains(&part.source),
            others: [noisy.len() as u64, 0, 0],
        };
        self.clean.follow(
            montage,
            &self.playback.shelves().clean,
            self.playback.position(),
            &rule,
        );
    }

    /// То же с материалом, которому прибавляют детали. Прибавляют их уже чистому, поэтому кусок ждёт своей чистки.
    /// `plain` — каким файлам прибавить не вышло.
    pub(super) fn follow_detail(&mut self, plain: &[PathBuf], noisy: &[PathBuf]) {
        let settings = self.workspace.settings().detail;
        self.state.enhance.detail_start = settings;
        self.playback.set_detail_look(settings.look());
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        let clean = &self.playback.shelves().clean;
        let is_clean = |part: &DetailPart| {
            noisy.contains(&part.source) || part.made_from().iter().all(|part| clean.has(part))
        };
        let rule = Rule {
            needs: &|montage, span| montage.footage_to_detail(span),
            can_make: &|part| !plain.contains(&part.source) && is_clean(part),
            others: [clean.edition(), plain.len() as u64, noisy.len() as u64],
        };
        self.detail.follow(
            montage,
            &self.playback.shelves().detail,
            self.playback.position(),
            &rule,
        );
    }
}

#[cfg(test)]
#[path = "clean_desk_tests.rs"]
mod clean_tests;
#[cfg(test)]
#[path = "detail_desk_tests.rs"]
mod detail_tests;
