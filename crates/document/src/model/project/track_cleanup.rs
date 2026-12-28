//! Лишние дорожки: пустая и ничем не настроенная документу не нужна.
//!
//! Правило одно ([`Track::is_spare`]) у правки, которая унесла последний клип, у слияния и у открытия файла. Будь их два,
//! дорожка, которую оставило одно, пропала бы вместе с настройками в другом.
//!
//! Главная видеодорожка остаётся всегда: это основа монтажа, на неё кладут первый клип.

use super::{Project, Track, TrackKind, placement::main_track_of};
use crate::model::{
    ids::TrackId,
    sound_care::{Ducking, RoleChoice, SoundRole},
    sound_mix::{Balance, TrackMix, Volume},
};

/// Что стало с дорожками после уборки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackCleanup {
    NothingToRemove,
    Removed,
}

impl Project {
    /// Убирает дорожки, которые стали лишними по сравнению с `before`: с них унесли последний клип, с пустой сняли последнюю
    /// настройку или главной вместо пустой стала другая.
    ///
    /// Сравнение нужно, чтобы правка отвечала только за себя: дорожка, лишняя и до неё,
    /// из-под рук не пропадает.
    pub(crate) fn remove_emptied_tracks(&mut self, before: &Project) -> TrackCleanup {
        self.remove_tracks(|track| before.needs_track(track.id()))
    }

    /// Нужна ли дорожка документу: на ней клипы, её настроили или на ней стоит монтаж. Нет такой — тоже не нужна.
    pub(super) fn needs_track(&self, id: TrackId) -> bool {
        self.sequences().any(|(_, montage)| {
            let tracks = montage.tracks();
            let own = tracks.iter().find(|track| track.id() == id);
            own.is_some_and(|track| !track.is_spare() || main_track_of(tracks) == Some(id))
        })
    }

    /// Убирает все лишние дорожки: в прежних файлах они копились после каждого удаления.
    pub(crate) fn remove_all_empty_tracks(&mut self) -> TrackCleanup {
        self.sweep_every_sequence()
    }

    /// Убирает из лишних дорожек те, что подошли под `is_unwanted`.
    pub(super) fn remove_tracks(&mut self, is_unwanted: impl Fn(&Track) -> bool) -> TrackCleanup {
        let main = self.main_track();
        let doomed: Vec<TrackId> = self
            .tracks()
            .iter()
            .filter(|track| track.is_spare() && Some(track.id()) != main)
            .filter(|track| is_unwanted(track))
            .map(Track::id)
            .collect();
        if doomed.is_empty() {
            return TrackCleanup::NothingToRemove;
        }
        self.tracks_mut()
            .retain(|track| !doomed.contains(&track.id()));
        for kind in [TrackKind::Video, TrackKind::Text, TrackKind::Audio] {
            self.close_number_gaps(kind);
        }
        TrackCleanup::Removed
    }

    /// После V1 и V3 идут V1 и V2. Порядок номеров прежний, а имена, которые придумала
    /// не программа, не трогаются.
    pub(super) fn close_number_gaps(&mut self, kind: TrackKind) {
        let mut numbered: Vec<(u32, &mut Track)> = self
            .tracks_mut()
            .iter_mut()
            .filter(|track| track.kind == kind)
            .filter_map(|track| Some((automatic_number(kind, &track.name)?, track)))
            .collect();
        numbered.sort_by_key(|(number, _)| *number);
        for (number, (known, track)) in (1..).zip(numbered) {
            if known != number {
                track.name = automatic_name(kind, number);
            }
        }
    }
}

fn number_prefix(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "V",
        TrackKind::Text => "T",
        TrackKind::Audio => "A",
    }
}

/// Имя, которое программа даёт дорожке сама: «V2», «A3», «T1».
pub(super) fn automatic_name(kind: TrackKind, number: u32) -> String {
    format!("{}{number}", number_prefix(kind))
}

impl Track {
    /// Назвала ли дорожку программа.
    pub(super) fn has_automatic_name(&self) -> bool {
        automatic_number(self.kind, &self.name).is_some()
    }

    /// Лишняя ли дорожка: клипов на ней нет, и терять вместе с ней нечего.
    pub(super) fn is_spare(&self) -> bool {
        self.clips().is_empty() && !self.is_set_up()
    }

    /// Настраивал ли дорожку человек: скрыл, запер, приглушил, поменял громкость или положил на неё эффект.
    ///
    /// Имени он дорожке не даёт: другое, чем у программы, приходит только из чужого файла и пустую не держит.
    /// Соло — не настройка дорожки, а то, что слушают прямо сейчас: пустая с такой отметкой заглушила бы весь монтаж. Занятие
    /// «голос» дорожке даёт сама запись, и ради него одного пустую не держат.
    pub(super) fn is_set_up(&self) -> bool {
        let TrackMix {
            volume,
            balance,
            solo: _,
            role,
            ducking,
        } = self.mix;
        let usual = [RoleChoice::Guessed, RoleChoice::Chosen(SoundRole::Voice)];
        let is_mixed = volume != Volume::default()
            || balance != Balance::default()
            || ducking != Ducking::default()
            || !usual.contains(&role);
        let is_held = !self.visible || self.locked || self.muted;
        is_held || is_mixed || !self.effects.instances().is_empty()
    }
}

/// Номер из такого имени; `None` — имя придумала не программа.
fn automatic_number(kind: TrackKind, name: &str) -> Option<u32> {
    name.strip_prefix(number_prefix(kind))?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::knowledge::Knowledge;
    use crate::model::project::{ClipSpec, TrackState};
    use crate::model::time::{Time, TimeRange};

    fn names(project: &Project) -> Vec<&str> {
        project.tracks().iter().map(Track::name).collect()
    }

    /// Титры на указанных дорожках сверху вниз; остальные дорожки пустые.
    fn project(tracks: &[(TrackKind, &str)], filled: &[usize]) -> Project {
        let mut project = Project::new(Default::default());
        let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
        for (index, (kind, name)) in tracks.iter().enumerate() {
            let id = project.add_track(*kind, name);
            if filled.contains(&index) {
                let clip = ClipSpec::text("title", "Hello", range);
                project.add_clip(id, clip).unwrap();
            }
        }
        project
    }

    fn delete_clips_of(project: &mut Project, index: usize) {
        let clips: Vec<_> = project.tracks()[index]
            .clips()
            .iter()
            .map(|clip| clip.id())
            .collect();
        for clip in clips {
            project.delete_clip(clip, &Knowledge::default()).unwrap();
        }
    }

    const TITLES: [(TrackKind, &str); 4] = [
        (TrackKind::Text, "T3"),
        (TrackKind::Text, "T2"),
        (TrackKind::Text, "T1"),
        (TrackKind::Video, "V1"),
    ];

    #[test]
    fn only_the_emptied_track_goes_and_the_rest_are_renumbered() {
        let mut project = project(&TITLES, &[0, 1]);
        let before = project.clone();
        assert_eq!(
            project.remove_emptied_tracks(&before),
            TrackCleanup::NothingToRemove
        );
        assert_eq!(project, before);

        let kept = project.tracks()[0].id();
        delete_clips_of(&mut project, 1);
        assert_eq!(
            project.remove_emptied_tracks(&before),
            TrackCleanup::Removed
        );
        // Нижняя пустовала и раньше: эта правка за неё не отвечает.
        assert_eq!(names(&project), ["T2", "T1", "V1"]);
        assert_eq!(project.tracks()[0].id(), kept);
        assert_eq!(project.next_track_name(TrackKind::Text), "T3");
    }

    #[test]
    fn full_cleanup_leaves_the_main_track_the_tuned_ones_and_foreign_names() {
        let mut project = project(
            &[
                (TrackKind::Video, "V3"),
                (TrackKind::Video, "V2"),
                (TrackKind::Text, "Lyrics"),
                (TrackKind::Text, "T7"),
                (TrackKind::Video, "V1"),
                (TrackKind::Audio, "A1"),
            ],
            &[2, 3],
        );
        let muted = project.tracks()[5].id();
        project
            .set_track_state(muted, TrackState::Muted(true))
            .unwrap();
        assert_eq!(project.remove_all_empty_tracks(), TrackCleanup::Removed);
        // Приглушённую пустую настроили рукой, и пропадать вместе с настройкой ей незачем.
        assert_eq!(names(&project), ["Lyrics", "T1", "V1", "A1"]);
        assert_eq!(
            project.remove_all_empty_tracks(),
            TrackCleanup::NothingToRemove
        );
    }
}
