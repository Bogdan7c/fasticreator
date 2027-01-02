//! Кому достанется то, что кладут на несколько выделенных клипов: всем, кому можно.
//!
//! Клип для человека — это картинка вместе со своим звуком. Перебор выделенного, замок дорожки, пропавший файл и счёт «получили —
//! не получили» здесь одни на всех: эффект, анимация, физика и вставка различаются только тем, что клип может взять. Кто не
//! получил, назван с причиной: о них говорят человеку.
use super::{Clip, ClipClipboard, ClipOpError, Project};
use crate::model::{
    effects::EffectTarget,
    ids::{ClipId, LinkGroupId, MediaId},
    motion::MotionKind,
    physics::PhysicsRole,
};
use std::collections::{HashMap, HashSet};

/// Почему выделенный клип остался без того, что клали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// Замок дорожки сильнее просьбы.
    LockedTrack,
    /// Файла клипа нет на диске: как правка на нём выглядит, не увидеть.
    MissingFile,
    /// У клипа и его пары нет картинки, а кладут для неё.
    NoPicture,
    /// То же со звуком.
    NoSound,
    /// Атрибуты берут у похожего клипа, а среди скопированных такого нет.
    NotAlike,
    /// Такое движение или тело этому клипу не подходит.
    Unfit,
    /// На этом краю клипа уже стоит переход на стыке.
    EdgeTaken,
}

/// Кому достанется и сколько клипов останется без этого.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Receivers {
    /// Клипы, которым уйдёт правка, в порядке выделения. Картинка и её звук стоят здесь порознь.
    pub clips: Vec<ClipId>,
    /// Сколько клипов в счёте человека получат: картинка со своим звуком — один.
    pub got: usize,
    /// По причине на каждый клип, который целиком или частью остался без правки.
    pub skipped: Vec<SkipReason>,
}

impl Receivers {
    /// Речь не об одном клипе: картинка со своим звуком — это один.
    pub fn is_several(&self) -> bool {
        self.got + self.skipped.len() > 1
    }
}

/// Что клип может взять из того, что кладут.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claim {
    Takes,
    /// Положить хотят именно на него, но он этого не примет.
    Refuses(SkipReason),
    /// Кладут не такое, что бывает у этой половины пары: звуку движение картинки не нужно.
    Nothing,
}

/// Доходит ли правка до невыделенной половины пары, когда выделенной она не подходит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    SelectedOnly,
    AlsoPartner,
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

    /// Участники связи клипа вместе с ним самим. Пусто — клип ни с кем не связан.
    fn pair_of(&self, clip: ClipId) -> &[ClipId] {
        let group = self.seats.get(&clip).and_then(|seat| seat.clip.link());
        group
            .and_then(|group| self.linked.get(&group))
            .map_or(&[], Vec::as_slice)
    }

    /// Что мешает любой правке клипа.
    fn obstacle(&self, clip: ClipId, lost_files: &HashSet<MediaId>) -> Option<SkipReason> {
        let seat = self.seats.get(&clip)?;
        if seat.is_locked {
            return Some(SkipReason::LockedTrack);
        }
        let media = seat.clip.media_source();
        media
            .is_some_and(|media| lost_files.contains(&media))
            .then_some(SkipReason::MissingFile)
    }
}

impl Project {
    /// Кому достанется эффект, если выделены `selected`. `lost_files` — источники, файлов которых сейчас не найти: о них знает тот,
    /// кто открыл проект, а не документ.
    ///
    /// Эффект картинки идёт картинке, эффект звука — звуку, даже когда выделена только другая половина пары.
    pub fn effect_receivers(
        &self,
        selected: &[ClipId],
        target: EffectTarget,
        lost_files: &[MediaId],
    ) -> Receivers {
        let missed = match target {
            EffectTarget::Picture => SkipReason::NoPicture,
            EffectTarget::Sound => SkipReason::NoSound,
        };
        self.receivers(selected, lost_files, Reach::AlsoPartner, missed, |clip| {
            taken_if(clip.accepts_effects_on(target))
        })
    }

    /// Кому достанутся вставляемые правки картинки.
    pub fn pasted_effect_receivers(
        &self,
        selected: &[ClipId],
        lost_files: &[MediaId],
    ) -> Receivers {
        let missed = SkipReason::NoPicture;
        self.receivers(selected, lost_files, Reach::SelectedOnly, missed, |clip| {
            taken_if(clip.accepts_effects_on(EffectTarget::Picture))
        })
    }

    /// Кому достанутся вставляемые атрибуты: тем, для кого в буфере есть похожий клип.
    pub fn pasted_attribute_receivers(
        &self,
        fragment: &ClipClipboard,
        selected: &[ClipId],
        lost_files: &[MediaId],
    ) -> Receivers {
        let missed = SkipReason::NotAlike;
        self.receivers(selected, lost_files, Reach::SelectedOnly, missed, |clip| {
            taken_if(fragment.sample_for(clip).is_some())
        })
    }

    /// Кому достанется движение. `wanted` — что на какой клип хотят положить: у букв и картинки ручки разные.
    pub fn motion_receivers(
        &self,
        selected: &[ClipId],
        wanted: &[(ClipId, MotionKind)],
        lost_files: &[MediaId],
    ) -> Receivers {
        let wanted: HashMap<_, _> = wanted.iter().map(|(clip, kind)| (*clip, kind)).collect();
        let missed = SkipReason::NoPicture;
        self.receivers(selected, lost_files, Reach::SelectedOnly, missed, |clip| {
            let Some(kind) = wanted.get(&clip.id()) else {
                return Claim::Nothing;
            };
            match self.ensure_takes_motion(clip, kind) {
                Ok(()) => Claim::Takes,
                Err(ClipOpError::TransitionPlaceTaken) => Claim::Refuses(SkipReason::EdgeTaken),
                Err(_) => Claim::Refuses(SkipReason::Unfit),
            }
        })
    }

    /// Кому достанется физика роли `role`.
    pub fn body_receivers(
        &self,
        selected: &[ClipId],
        role: PhysicsRole,
        lost_files: &[MediaId],
    ) -> Receivers {
        let missed = SkipReason::NoPicture;
        self.receivers(selected, lost_files, Reach::SelectedOnly, missed, |clip| {
            if clip.suits(role) {
                Claim::Takes
            } else if clip.motion_subject().is_some() {
                Claim::Refuses(SkipReason::Unfit)
            } else {
                Claim::Nothing
            }
        })
    }

    /// Один перебор на всех. `missed` — что сказать о клипе, которому из кладомого не досталось ничего и помехи не было.
    fn receivers(
        &self,
        selected: &[ClipId],
        lost_files: &[MediaId],
        reach: Reach,
        missed: SkipReason,
        claim: impl Fn(&Clip) -> Claim,
    ) -> Receivers {
        let seats = Seats::of(self);
        let lost_files: HashSet<_> = lost_files.iter().copied().collect();
        let chosen: HashSet<_> = selected.iter().copied().collect();
        let claim_of = |id: &ClipId| {
            let seat = seats.seats.get(id);
            seat.map_or(Claim::Nothing, |seat| claim(seat.clip))
        };
        // Клипы, о которых уже решено: вторая выделенная половина пары не считается ещё раз.
        let mut settled = HashSet::new();
        let mut receivers = Receivers::default();
        for &clip in selected {
            if !seats.seats.contains_key(&clip) || !settled.insert(clip) {
                continue;
            }
            // Выделенные участники одной связи — один клип человека.
            let pair = seats.pair_of(clip);
            let mut members = vec![clip];
            let others = pair.iter().copied().filter(|other| chosen.contains(other));
            members.extend(others.filter(|other| settled.insert(*other)));
            if reach == Reach::AlsoPartner
                && members
                    .iter()
                    .all(|member| claim_of(member) == Claim::Nothing)
            {
                let mut partners = pair.iter().copied();
                members.extend(partners.find(|other| claim_of(other) != Claim::Nothing));
            }
            let before = receivers.clips.len();
            let mut obstacle = None;
            for member in members {
                let refusal = match claim_of(&member) {
                    Claim::Nothing => continue,
                    Claim::Takes => None,
                    Claim::Refuses(reason) => Some(reason),
                };
                match seats.obstacle(member, &lost_files).or(refusal) {
                    Some(reason) => obstacle = obstacle.or(Some(reason)),
                    None => receivers.clips.push(member),
                }
            }
            let is_got = receivers.clips.len() > before;
            receivers.got += usize::from(is_got);
            let reason = obstacle.or_else(|| (!is_got).then_some(missed));
            receivers.skipped.extend(reason);
        }
        receivers
    }

    /// Один ли это клип для человека: тот же самый или картинка и её звук.
    pub fn is_same_clip(&self, clip: ClipId, other: ClipId) -> bool {
        clip == other || self.linked_partners(clip).contains(&other)
    }
}

const fn taken_if(is_taken: bool) -> Claim {
    if is_taken {
        Claim::Takes
    } else {
        Claim::Nothing
    }
}

#[cfg(test)]
#[path = "receivers_tests.rs"]
mod tests;
