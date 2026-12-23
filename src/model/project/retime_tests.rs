//! Скорость пары, у которой звук начинается раньше или кончается позже картинки.
use super::*;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipEdge, ClipMotion, ClipSpec, EditPlan, EditStep, Speed};
use crate::model::speed_curve::{Focus, SpeedPreset};
use crate::model::time::TimeRange;

const LINKED: LinkPolicy = LinkPolicy::PreserveLinks;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn times(value: f32) -> SpeedCurve {
    Speed::from_multiplier(value).unwrap().into()
}

struct Montage {
    project: Project,
    /// Картинка и её звук, слева направо.
    pairs: Vec<[ClipId; 2]>,
}

/// Пары из одного файла. Каждая задана материалом картинки, материалом звука и местом картинки.
fn montage(pairs: &[([f64; 2], [f64; 2], f64)]) -> Montage {
    let mut project = Project::new(Default::default());
    let video = project.add_track(TrackKind::Video, "V1");
    let audio = project.add_track(TrackKind::Audio, "A1");
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let source = project
        .add_source(MediaSourceSpec::new("clip", streams, secs(60.0)))
        .unwrap();
    let pairs = pairs
        .iter()
        .map(|(seen, heard, at)| {
            let spec = |[from, to]: [f64; 2]| {
                let shift = at - seen[0];
                let shown = TimeRange::new(secs(from + shift), secs(to + shift)).unwrap();
                ClipSpec::media("clip", source, shown, secs(from), Speed::NORMAL)
            };
            let picture = project.add_clip(video, spec(*seen)).unwrap();
            let sound = spec(*heard).with_stream(MediaKind::Audio);
            let sound = project.add_clip(audio, sound).unwrap();
            project.link_clips(&[picture, sound]).unwrap();
            [picture, sound]
        })
        .collect();
    Montage { project, pairs }
}

impl Montage {
    fn retime(&mut self, pair: usize, speed: &SpeedCurve) -> Result<EditOutcome, ClipOpError> {
        let paces = self.pairs[pair].map(|clip| ClipPace {
            clip,
            speed: speed.clone(),
        });
        self.project
            .retime_clips(paces.to_vec(), GapPolicy::CloseOnMainTrack, LINKED)
    }

    /// Насколько звук ушёл от губ в самом плохом месте, в секундах.
    fn apart(&self, pair: usize) -> f64 {
        let [picture, sound] = self.pairs[pair].map(|id| self.project.clip(id).unwrap());
        let from = picture.start().max(sound.start()).as_secs_f64();
        let to = picture.end().min(sound.end()).as_secs_f64();
        assert!(to > from);
        (0..=50)
            .map(|step| secs(from + (to - from) * f64::from(step) / 50.0))
            .map(|at| picture.source_time_at(at).ticks() - sound.source_time_at(at).ticks())
            .map(|ticks| Time::from_ticks(ticks.abs()).as_secs_f64())
            .fold(0.0, f64::max)
    }
}

#[test]
fn sound_that_starts_early_stays_with_the_lips() {
    for motion in [ClipMotion::Forward, ClipMotion::Reverse] {
        let mut montage = montage(&[
            ([0.0, 20.0], [0.0, 20.0], 0.0),
            // Звук раньше картинки на секунду и длиннее её на две.
            ([31.0, 39.0], [30.0, 41.0], 20.0),
        ]);
        let [picture, sound] = montage.pairs[1];
        let reversed = motion == ClipMotion::Reverse;
        montage
            .project
            .set_clips_reversed(&[picture], reversed, LINKED)
            .unwrap();
        // Развернули — и звук обязан начинать с того же места, что картинка: выравниваем руками.
        let clip = |id| montage.project.clip(id).unwrap();
        let moment = clip(picture).source_time_at(clip(picture).start());
        let late = lateness(clip(sound), clip(picture), moment);
        let shift = HashMap::from([(sound, -late)]);
        montage.project.shift_clips(&shift).unwrap();
        assert!(montage.apart(1) < 1e-5);
        let before = montage.project.clone();

        let material = montage.project.clip(picture).unwrap().source_range();
        let presets = SpeedPreset::ALL.map(|preset| preset.curve(material, motion, Focus::Middle));
        for speed in presets.into_iter().chain([times(2.0), times(0.5)]) {
            let mut attempt = Montage {
                project: before.clone(),
                pairs: montage.pairs.clone(),
            };
            attempt.retime(1, &speed).unwrap();
            assert!(
                attempt.apart(1) < 1e-4,
                "{motion:?} {speed:?}: {}",
                attempt.apart(1)
            );
            // Картинка главной дорожки не сдвинулась, а возврат скорости возвращает всё.
            let start = attempt.project.clip(picture).unwrap().start();
            assert_eq!(start, secs(20.0));
            attempt.retime(1, &times(1.0)).unwrap();
            assert!(attempt.project.tracks() == before.tracks(), "{speed:?}");
        }
    }
}

/// Звук, который человек нарочно сдвинул, остаётся сдвинутым на столько же.
#[test]
fn a_deliberate_shift_of_the_sound_is_kept() {
    let mut montage = montage(&[([5.0, 9.0], [5.0, 9.0], 1.0)]);
    let [_, sound] = montage.pairs[0];
    let shift = HashMap::from([(sound, secs(0.2).ticks())]);
    montage.project.shift_clips(&shift).unwrap();
    montage.retime(0, &times(0.5)).unwrap();
    assert_eq!(montage.project.clip(sound).unwrap().start(), secs(1.2));
}

/// Начало звука, которому не хватило места до начала монтажа, — понятный отказ.
#[test]
fn a_long_early_sound_may_not_fit_before_the_montage() {
    let mut montage = montage(&[([3.0, 9.0], [1.0, 9.0], 2.0)]);
    let refused = montage.retime(0, &times(0.5));
    assert_eq!(refused, Err(ClipOpError::NegativeTimelineStart));
}

#[test]
fn transitions_of_picture_and_sound_survive_the_change_of_speed() {
    for speed in [2.0, 0.5] {
        let mut montage = montage(&[
            ([5.0, 13.0], [5.0, 13.0], 0.0),
            ([25.0, 33.0], [25.0, 33.0], 8.0),
        ]);
        for half in 0..2 {
            let (outgoing, incoming) = (montage.pairs[0][half], montage.pairs[1][half]);
            let kind = crate::test_support::transition("cross_dissolve");
            montage
                .project
                .add_transition(
                    crate::test_support::cut(outgoing, incoming),
                    secs(1.0),
                    kind,
                )
                .unwrap();
        }
        montage.retime(0, &times(speed)).unwrap();
        assert_eq!(montage.project.transitions().len(), 2, "{speed}x");
        assert!(montage.apart(1) < 1e-5);
    }
}

/// Края пары с кривой тянутся вместе, даже если звук обрезан иначе.
#[test]
fn a_pair_with_a_curve_and_different_edges_can_be_trimmed() {
    let mut montage = montage(&[
        ([0.0, 20.0], [0.0, 20.0], 0.0),
        ([31.0, 39.0], [30.0, 41.0], 20.0),
    ]);
    let [picture, _] = montage.pairs[1];
    let material = montage.project.clip(picture).unwrap().source_range();
    let curve = SpeedPreset::SpeedRamp.curve(material, ClipMotion::Forward, Focus::Middle);
    montage.retime(1, &curve).unwrap();
    let end = montage.project.clip(picture).unwrap().end();
    let at = Time::from_ticks(end.ticks() - secs(0.5).ticks());
    let edge = ClipEdge::End;
    let EditPlan::Steps(steps) = montage.project.plan_partner_trims(picture, edge, at) else {
        panic!("обрезку пары не разрешили");
    };
    assert_eq!(steps.len(), 1);
    montage.project.trim_clip(picture, edge, at).unwrap();
    for step in steps {
        let EditStep::Trim { clip, edge, at } = step else {
            panic!("ожидалась обрезка: {step:?}");
        };
        montage.project.trim_clip(clip, edge, at).unwrap();
    }
    assert!(montage.apart(1) < 1e-4);
}
