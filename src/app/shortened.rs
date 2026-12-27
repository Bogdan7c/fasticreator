//! Монтаж, каким он станет без вырезанных мест: его слушают, не меняя документа.
use super::window_controller::SeenVersion;
use crate::{
    editor::{CommandError, EditorCommand, Rehearsal},
    model::{
        ids::TrackId,
        knowledge::Knowledge,
        project::{GapPolicy, Place, Project},
        time::{Time, TimeRange},
    },
};

pub(super) struct ShortenedMontage {
    cuts: Vec<TimeRange>,
    spared: Vec<TrackId>,
    /// Что было видно в окне, когда его делали.
    version: SeenVersion,
    rehearsal: Rehearsal,
    seen: Project,
}

impl ShortenedMontage {
    /// `cuts` идут по порядку и друг на друга не заходят.
    pub(super) fn of(
        (document, place, knowledge): (&Project, Place, &Knowledge),
        version: SeenVersion,
        cuts: Vec<TimeRange>,
        spared: Vec<TrackId>,
    ) -> Result<Self, CommandError> {
        let command = EditorCommand::RemoveRanges {
            ranges: cuts.clone(),
            gap: GapPolicy::Close,
            spared: spared.clone(),
        };
        let rehearsal = Rehearsal::of(document, place, [command], knowledge);
        if let Some(refused) = rehearsal.refused().first() {
            return Err(refused.clone());
        }
        Ok(Self {
            cuts,
            spared,
            version,
            seen: rehearsal.seen(knowledge),
            rehearsal,
        })
    }

    /// Документ без вырезанных мест: на нём примеряют остальное.
    pub(super) const fn rehearsal(&self) -> &Rehearsal {
        &self.rehearsal
    }

    /// Каким его видно: это и звучит.
    pub(super) const fn seen(&self) -> &Project {
        &self.seen
    }

    /// Тот ли это монтаж, который получится сейчас.
    pub(super) fn is_made_of(
        &self,
        version: SeenVersion,
        cuts: &[TimeRange],
        spared: &[TrackId],
    ) -> bool {
        self.is_current(version) && self.cuts == cuts && self.spared == spared
    }

    pub(super) fn is_current(&self, version: SeenVersion) -> bool {
        self.version == version
    }

    /// Где здесь окажется место документа. Вырезанное место — это его склейка.
    pub(super) fn shortened_place(&self, at: Time) -> Time {
        place_after_cuts(&self.cuts, at)
    }

    /// Какому месту документа отвечает место этого монтажа.
    pub(super) fn document_place(&self, at: Time) -> Time {
        let mut ticks = at.ticks();
        for cut in &self.cuts {
            if ticks < cut.start().ticks() {
                break;
            }
            ticks += cut.duration().ticks();
        }
        Time::from_ticks(ticks)
    }
}

/// Куда уедет место монтажа, когда из него вырежут `cuts`.
pub(super) fn place_after_cuts(cuts: &[TimeRange], at: Time) -> Time {
    let before = cuts.iter().take_while(|cut| cut.start() < at);
    let removed: i64 = before
        .map(|cut| cut.end().min(at).ticks() - cut.start().ticks())
        .sum();
    Time::from_ticks(at.ticks() - removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind},
        settings::ProjectSettings,
    };
    use crate::test_support::DirectEdits;
    use std::time::Instant;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn range(start: f64, end: f64) -> TimeRange {
        TimeRange::new(seconds(start), seconds(end)).unwrap()
    }

    /// Запись голоса с картинкой на `length` секунд.
    fn talk(length: f64) -> Project {
        let mut project = Project::new(ProjectSettings::default());
        for (kind, track) in [
            (MediaKind::Video, TrackKind::Video),
            (MediaKind::Audio, TrackKind::Audio),
        ] {
            let spec = MediaSourceSpec::new("talk", MediaStreams::only(kind), seconds(length));
            let source = project.add_source(spec).unwrap();
            let track = project.add_track(track, "1");
            let place = range(0.0, length);
            let spec =
                ClipSpec::media_stream("talk", source, kind, place, Time::ZERO, Speed::NORMAL);
            project.add_clip(track, spec).unwrap();
        }
        project
    }

    #[test]
    fn places_go_there_and_back() {
        let cuts = vec![range(1.0, 2.0), range(5.0, 7.0)];
        let version = SeenVersion::default();
        let shortened = ShortenedMontage::of(
            (&talk(10.0), Place::MAIN, &Knowledge::default()),
            version,
            cuts,
            Vec::new(),
        )
        .unwrap();
        let pairs = [(0.5, 0.5), (3.0, 2.0), (7.0, 4.0), (10.0, 7.0)];
        for (original, short) in pairs {
            assert_eq!(shortened.shortened_place(seconds(original)), seconds(short));
            assert_eq!(shortened.document_place(seconds(short)), seconds(original));
        }
        // Место внутри вырезанного — склейка, а после неё звучит уже следующее слово.
        assert_eq!(shortened.shortened_place(seconds(6.0)), seconds(4.0));
        assert_eq!(shortened.document_place(seconds(1.0)), seconds(2.0));
        assert_eq!(shortened.seen().content_duration(), seconds(7.0));
    }

    /// Час разговора с паузой каждые семь секунд пересчитывается, пока тянут ползунок.
    #[test]
    fn an_hour_with_five_hundred_pauses_is_quick() {
        let project = talk(3600.0);
        let cuts: Vec<_> = (0..500)
            .map(|pause| range(f64::from(pause) * 7.0 + 3.0, f64::from(pause) * 7.0 + 4.0))
            .collect();
        let started = Instant::now();
        let version = SeenVersion::default();
        let shortened = ShortenedMontage::of(
            (&project, Place::MAIN, &Knowledge::default()),
            version,
            cuts,
            Vec::new(),
        )
        .unwrap();
        // Обычная сборка успевает за 45 мс, отладочная за секунду: запас — на занятую машину.
        assert!(started.elapsed().as_secs() < 10);
        assert_eq!(shortened.seen().content_duration(), seconds(3100.0));
        assert_eq!(shortened.seen().clip_count(), 1002);
    }
}
