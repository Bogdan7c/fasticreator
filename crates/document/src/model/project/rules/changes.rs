//! Что правка поменяла. Остальное у двух документов лежит в одной памяти, и судить о нём заново незачем: правка одного
//! клипа не заставляет обходить остальные тысячи.
use crate::model::{
    ids::TrackId,
    project::{
        Clip, Project, SequenceId, Track, compound::MontageView, place::Place,
        placement::main_track_of, writing::Earlier,
    },
};
use std::ops::Range;

/// Дорожка, которой в прежнем документе под тем же указателем нет, и какой она была.
type ChangedTrack<'a> = (SequenceId, &'a Track, Option<&'a Track>);

/// Клип, которого раньше на этой дорожке в таком виде не было.
pub(super) struct ClipApart<'a> {
    pub(super) clip: &'a Clip,
    /// Каким он на ней был.
    pub(super) was: Option<&'a Clip>,
}

impl ClipApart<'_> {
    /// Стоит ли клип там же и с тем же материалом.
    fn stays_in_place(&self) -> bool {
        self.was.is_some_and(|was| self.clip.is_placed_like(was))
    }

    /// Пришёл ли связанный клип на эту дорожку или в эту связь.
    fn has_joined_link(&self) -> bool {
        let link = self.clip.link();
        link.is_some() && self.was.is_none_or(|was| was.link() != link)
    }

    /// Занял ли клип на дорожке время, которого раньше не занимал.
    pub(super) fn is_elsewhere(&self) -> bool {
        self.was
            .is_none_or(|was| was.timeline() != self.clip.timeline())
    }
}

pub(super) struct TrackApart<'a> {
    pub(super) track: &'a Track,
    pub(super) was: Option<&'a Track>,
    pub(super) clips: Vec<ClipApart<'a>>,
}

/// Монтаж, в котором что-то поменялось.
pub(super) struct MontageApart<'a> {
    pub(super) sequence: SequenceId,
    pub(super) montage: MontageView<'a>,
    pub(super) was: Option<MontageView<'a>>,
    pub(super) tracks: Vec<TrackApart<'a>>,
    /// Прежние дорожки, которые стали другими или ушли.
    pub(super) earlier_tracks: Vec<&'a Track>,
    /// Клипы, каких на дорожках больше нет: одни стали другими, другие переехали или ушли.
    pub(super) earlier_clips: Vec<&'a Clip>,
}

impl TrackApart<'_> {
    pub(super) fn may_meet_partner(&self) -> bool {
        self.clips.iter().any(ClipApart::has_joined_link)
    }

    /// Стоят ли клипы по порядку. Нетронутые соседи стоят как стояли.
    pub(super) fn is_in_order(&self) -> bool {
        let touched = stretch_apart(self.track, self.was);
        let clips = self.track.clips();
        let near = touched.start.saturating_sub(1)..clips.len().min(touched.end + 1);
        clips[near].iter().map(Clip::start).is_sorted()
    }
}

impl<'a> MontageApart<'a> {
    fn between(
        sequence: SequenceId,
        montage: MontageView<'a>,
        was: Option<MontageView<'a>>,
    ) -> Self {
        let before = was.map_or(&[][..], |was| was.tracks());
        let now = montage.tracks();
        let tracks = tracks_apart(now, before).map(|(track, was)| TrackApart {
            track,
            was,
            clips: clips_apart(track, was).collect(),
        });
        let gone: Vec<_> = tracks_apart(before, now).collect();
        let earlier_clips = gone
            .iter()
            .flat_map(|(track, now)| clips_apart(track, *now));
        Self {
            sequence,
            montage,
            was,
            tracks: tracks.collect(),
            earlier_clips: earlier_clips.map(|apart| apart.clip).collect(),
            earlier_tracks: gone.iter().map(|(track, _)| *track).collect(),
        }
    }

    pub(super) const fn place(&self) -> Place {
        Place::of(self.sequence)
    }

    pub(super) fn clips(&self) -> impl Iterator<Item = &ClipApart<'a>> {
        self.tracks.iter().flat_map(|track| &track.clips)
    }

    /// Переставила ли правка клипы: новые, убранные и те, что стоят иначе.
    pub(super) fn is_rearranged(&self) -> bool {
        self.clips().count() != self.earlier_clips.len()
            || self.clips().any(|apart| !apart.stays_in_place())
    }

    /// Главная дорожка и была ли она главной раньше.
    pub(super) fn main_track(&self) -> Option<(TrackId, bool)> {
        let main = main_track_of(self.montage.tracks())?;
        let was = self.was.and_then(|was| main_track_of(was.tracks()));
        Some((main, was == Some(main)))
    }
}

/// Всё, что поменялось между двумя документами.
pub(super) struct Changes<'a> {
    pub(super) now: &'a Project,
    pub(super) before: &'a Project,
    pub(super) montages: Vec<MontageApart<'a>>,
}

impl<'a> Changes<'a> {
    pub(super) fn between(before: &'a Project, now: &'a Project) -> Self {
        let montages = now.sequences().filter_map(|(sequence, montage)| {
            let was = before.montage(sequence);
            let is_same = was.is_some_and(|was| was.is_same(&montage));
            (!is_same).then(|| MontageApart::between(sequence, montage, was))
        });
        Self {
            now,
            before,
            montages: montages.collect(),
        }
    }
}

/// Дорожки, которых среди `others` под тем же указателем нет, и какие они там.
fn tracks_apart<'a>(
    tracks: &'a [Track],
    others: &'a [Track],
) -> impl Iterator<Item = (&'a Track, Option<&'a Track>)> {
    let others = Earlier::new(others);
    tracks.iter().enumerate().filter_map(move |(row, track)| {
        let twin = others.track(row, track.id());
        let is_same = twin.is_some_and(|twin| twin.is_same(track));
        (!is_same).then_some((track, twin))
    })
}

/// Часть списка клипов, до и после которой он тот же, что у близнеца. Указатели сверяют не читая самих клипов: у дорожки
/// в тысячи клипов на чтение и уходило бы всё время.
fn stretch_apart(track: &Track, twin: Option<&Track>) -> Range<usize> {
    let (clips, others) = (track.clips(), twin.map_or(&[][..], Track::clips));
    let is_same = |(one, other): &(&Clip, &Clip)| one.is_same(other);
    let ahead = clips.iter().zip(others).take_while(is_same).count();
    let [left, others] = [&clips[ahead..], &others[ahead..]];
    let behind = left.iter().rev().zip(others.iter().rev());
    ahead..clips.len() - behind.take_while(is_same).count()
}

/// Клипы дорожки, которых на её близнеце под тем же указателем нет.
fn clips_apart<'a>(
    track: &'a Track,
    twin: Option<&'a Track>,
) -> impl Iterator<Item = ClipApart<'a>> {
    let others = Earlier::new(twin.map_or(&[], std::slice::from_ref));
    let clips = track.clips().iter().enumerate();
    let touched = stretch_apart(track, twin);
    let clips = clips.take(touched.end).skip(touched.start);
    clips.filter_map(move |(at, clip)| {
        let was = others.clip(0, at, clip);
        let is_same = was.is_some_and(|was| was.is_same(clip));
        (!is_same).then_some(ClipApart { clip, was })
    })
}

impl Project {
    /// Изменённые дорожки всех монтажей.
    pub(in crate::model::project) fn tracks_apart<'a>(
        &'a self,
        before: &'a Self,
    ) -> impl Iterator<Item = ChangedTrack<'a>> {
        let montages = self.sequences().filter_map(|(sequence, montage)| {
            let was = before.montage(sequence);
            let is_same = was.is_some_and(|was| was.is_same(&montage));
            let was = was.map_or(&[][..], |was| was.tracks());
            (!is_same).then(|| (sequence, montage.tracks(), was))
        });
        montages.flat_map(|(sequence, tracks, was)| {
            tracks_apart(tracks, was).map(move |(track, was)| (sequence, track, was))
        })
    }

    /// Мог ли на дорожке встретиться со своей парой связанный клип. Связь тех, кто здесь уже стоял, никто не трогал.
    pub(in crate::model::project) fn may_meet_partner(track: &Track, was: Option<&Track>) -> bool {
        clips_apart(track, was).any(|one| one.has_joined_link())
    }
}
