//! Монтаж, каким он станет без вырезанных мест: его слушают, не меняя документа.
use crate::model::knowledge::Knowledge;
use crate::{
    editor::DocumentRevision,
    model::{
        ids::TrackId,
        project::{ClipOpError, GapPolicy, Project},
        time::{Time, TimeRange},
    },
};

pub(super) struct ShortenedMontage {
    cuts: Vec<TimeRange>,
    spared: Vec<TrackId>,
    /// Версия документа, из которой он сделан.
    revision: DocumentRevision,
    project: Project,
}

impl ShortenedMontage {
    /// `cuts` идут по порядку и друг на друга не заходят.
    pub(super) fn of(
        (document, knowledge): (&Project, &Knowledge),
        revision: DocumentRevision,
        cuts: Vec<TimeRange>,
        spared: Vec<TrackId>,
    ) -> Result<Self, ClipOpError> {
        let mut project = document.clone();
        project.remove_ranges(&cuts, GapPolicy::Close, &spared, knowledge)?;
        Ok(Self {
            cuts,
            spared,
            revision,
            project,
        })
    }

    pub(super) const fn project(&self) -> &Project {
        &self.project
    }

    /// Тот ли это монтаж, который получится сейчас.
    pub(super) fn is_made_of(
        &self,
        revision: DocumentRevision,
        cuts: &[TimeRange],
        spared: &[TrackId],
    ) -> bool {
        self.is_current(revision) && self.cuts == cuts && self.spared == spared
    }

    pub(super) fn is_current(&self, revision: DocumentRevision) -> bool {
        self.revision == revision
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
        let revision = DocumentRevision::INITIAL;
        let shortened = ShortenedMontage::of(
            (&talk(10.0), &Knowledge::default()),
            revision,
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
        assert_eq!(shortened.project().content_duration(), seconds(7.0));
    }

    /// Час разговора с паузой каждые семь секунд пересчитывается, пока тянут ползунок.
    #[test]
    fn an_hour_with_five_hundred_pauses_is_quick() {
        let project = talk(3600.0);
        let cuts: Vec<_> = (0..500)
            .map(|pause| range(f64::from(pause) * 7.0 + 3.0, f64::from(pause) * 7.0 + 4.0))
            .collect();
        let started = Instant::now();
        let revision = DocumentRevision::INITIAL;
        let shortened = ShortenedMontage::of(
            (&project, &Knowledge::default()),
            revision,
            cuts,
            Vec::new(),
        )
        .unwrap();
        // Обычная сборка успевает за 45 мс, отладочная за секунду: запас — на занятую машину.
        assert!(started.elapsed().as_secs() < 10);
        assert_eq!(shortened.project().content_duration(), seconds(3100.0));
        assert_eq!(shortened.project().clip_count(), 1002);
    }
}
