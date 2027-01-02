//! Кому достанется эффект, когда выделено несколько клипов: всем, кому он подходит.
//!
//! Клип для человека — это картинка вместе со своим звуком. Эффект картинки идёт картинке, эффект звука — звуку, а вторая
//! половина пары, которой он не подходит, пропущенной не числится. Остальные, кто его не получил, названы с причиной: о них
//! говорят человеку.
use super::{Clip, Project};
use crate::model::{
    effects::EffectTarget,
    ids::{ClipId, LinkGroupId, MediaId},
};
use std::collections::{HashMap, HashSet};

/// Почему выделенный клип остался без эффекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectSkip {
    /// Замок дорожки сильнее просьбы.
    LockedTrack,
    /// Файла клипа нет на диске: как эффект на нём выглядит, не увидеть.
    MissingFile,
    /// У клипа и его пары нет того, что эффект меняет: картинки или звука.
    NoTarget,
}

/// Кому эффект достанется и сколько клипов останется без него.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectReceivers {
    /// Клипы, на которые эффект ляжет, в порядке выделения.
    pub clips: Vec<ClipId>,
    /// По причине на каждый клип, который остался без эффекта.
    pub skipped: Vec<EffectSkip>,
}

impl EffectReceivers {
    /// Речь не об одном клипе: картинка со своим звуком — это один.
    pub fn is_several(&self) -> bool {
        self.clips.len() + self.skipped.len() > 1
    }
}

/// Клип открытого монтажа и заперта ли его дорожка.
#[derive(Clone, Copy)]
struct Seat<'a> {
    clip: &'a Clip,
    is_locked: bool,
}

/// Открытый монтаж, разобранный за один проход: выделяют и тысячи клипов, и искать каждый по всем дорожкам было бы долго.
struct Seats<'a> {
    seats: HashMap<ClipId, Seat<'a>>,
    /// Участники каждой связи в порядке дорожек.
    linked: HashMap<LinkGroupId, Vec<ClipId>>,
}

impl<'a> Seats<'a> {
    fn of(project: &'a Project) -> Self {
        let mut seats = HashMap::new();
        let mut linked: HashMap<LinkGroupId, Vec<ClipId>> = HashMap::new();
        for track in project.tracks() {
            let is_locked = track.locked();
            for clip in track.clips() {
                seats.insert(clip.id(), Seat { clip, is_locked });
                if let Some(group) = clip.link() {
                    linked.entry(group).or_default().push(clip.id());
                }
            }
        }
        Self { seats, linked }
    }

    fn accepts(&self, clip: ClipId, target: EffectTarget) -> bool {
        let seat = self.seats.get(&clip);
        seat.is_some_and(|seat| seat.clip.accepts_effects_on(target))
    }

    /// Участники связи клипа вместе с ним самим. Пусто — клип ни с кем не связан.
    fn pair_of(&self, clip: ClipId) -> &[ClipId] {
        let group = self.seats.get(&clip).and_then(|seat| seat.clip.link());
        group
            .and_then(|group| self.linked.get(&group))
            .map_or(&[], Vec::as_slice)
    }

    /// Что мешает положить эффект на клип, который его принимает.
    fn obstacle(&self, clip: ClipId, lost_files: &HashSet<MediaId>) -> Option<EffectSkip> {
        let seat = self.seats.get(&clip)?;
        if seat.is_locked {
            return Some(EffectSkip::LockedTrack);
        }
        let media = seat.clip.media_source();
        media
            .is_some_and(|media| lost_files.contains(&media))
            .then_some(EffectSkip::MissingFile)
    }
}

impl Project {
    /// Кому достанется эффект, если выделены `selected`. `lost_files` — источники, файлов которых сейчас не найти: о них знает тот, кто
    /// открыл проект, а не документ.
    pub fn effect_receivers(
        &self,
        selected: &[ClipId],
        target: EffectTarget,
        lost_files: &[MediaId],
    ) -> EffectReceivers {
        let seats = Seats::of(self);
        let lost_files: HashSet<_> = lost_files.iter().copied().collect();
        let chosen: HashSet<_> = selected.iter().copied().collect();
        // Связи, о которых уже решено: вторая выделенная половина пары не считается ещё раз.
        let mut settled = HashSet::new();
        let mut receivers = EffectReceivers::default();
        for &clip in selected {
            if !seats.seats.contains_key(&clip) {
                continue;
            }
            let receiver = if seats.accepts(clip, target) {
                Some(clip)
            } else {
                let pair = seats.pair_of(clip);
                let mine = |other: &ClipId| chosen.contains(other) && seats.accepts(*other, target);
                // Выделенная половина пары примет эффект сама, а эта — тот же клип.
                if pair.iter().any(mine) || pair.iter().any(|other| settled.contains(other)) {
                    continue;
                }
                settled.insert(clip);
                // Звуковой эффект, назначенный одной картинке, попадает на связанный с ней звук, и наоборот.
                let mut partners = pair.iter().copied();
                partners.find(|other| seats.accepts(*other, target))
            };
            match receiver.map(|receiver| (receiver, seats.obstacle(receiver, &lost_files))) {
                Some((receiver, None)) => receivers.clips.push(receiver),
                Some((_, Some(skip))) => receivers.skipped.push(skip),
                None => receivers.skipped.push(EffectSkip::NoTarget),
            }
        }
        receivers
    }

    /// Один ли это клип для человека: тот же самый или картинка и её звук.
    pub fn is_same_clip(&self, clip: ClipId, other: ClipId) -> bool {
        clip == other || self.linked_partners(clip).contains(&other)
    }
}

#[cfg(test)]
#[path = "effect_receivers_tests.rs"]
mod tests;
