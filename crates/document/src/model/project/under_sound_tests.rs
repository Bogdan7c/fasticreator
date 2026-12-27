#![allow(clippy::unwrap_used)]
//! Документ и он же под звуком: что у них общее и что остаётся после правки.
use super::*;
use crate::model::{
    clip_style::ClipStyle,
    ear::{Ear, EarSource, SoundSpectrum},
    keyframe::{KeyframeParameter, StyleParameter},
    lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay},
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    motion::{Cycle, CycleKind, MotionKind, Subject},
    project::{
        ClipSpec, LinkPolicy, LookEdit, MotionEdit, Place, SequenceId, Speed, TrackId, TrackKind,
    },
    shared::parts_copied,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use std::sync::Arc;

/// Ровный гул.
#[derive(Debug)]
struct Hum;

impl SoundSpectrum for Hum {
    fn steps_per_second(&self) -> u32 {
        100
    }

    fn power_between(&self, _: f32, _: f32) -> Vec<f32> {
        (0..1_000).map(|step| (step % 50) as f32 / 50.0).collect()
    }
}

const PULSING: usize = 200;

const fn seconds(whole: i64) -> Time {
    Time::from_ticks(whole * TICKS_PER_SECOND)
}

/// Песня, ряд фигур, которые под неё прыгают, и ряд неподвижных.
struct Wall {
    stored: Project,
    knowledge: Knowledge,
    music: TrackId,
    pulsing: Vec<ClipId>,
    still: ClipId,
}

impl Wall {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let audio = MediaKind::Audio;
        let range = |from, to| TimeRange::new(seconds(from), seconds(to)).unwrap();
        let song = MediaSourceSpec::new("song", MediaStreams::only(audio), seconds(9));
        let song = project.add_source(song).unwrap();
        let music = project.add_track(TrackKind::Audio, "Music");
        let span = range(0, 9);
        let spec = ClipSpec::media_stream("song", song, audio, span, Time::ZERO, Speed::NORMAL);
        project.add_clip(music, spec).unwrap();
        let mut row = || {
            let track = project.add_track(TrackKind::Text, "");
            let clips = (0..PULSING as i64).map(|place| {
                let spec = ClipSpec::text("Boom", "Boom", range(place, place + 1));
                project.add_clip(track, spec).unwrap()
            });
            clips.collect::<Vec<_>>()
        };
        let (pulsing, still) = (row(), row()[0]);
        let nothing = Knowledge::default();
        for clip in &pulsing {
            let pulse = Cycle::new(CycleKind::Pulse, Subject::Letters)
                .heard_by(Ear::new(EarSource::Track(music), (20.0, 150.0)));
            let edit = MotionEdit::Add(MotionKind::Cycle(pulse));
            project.edit_clip_motion(*clip, edit, &nothing).unwrap();
        }
        project.tie_together(&nothing);
        let file = project.media_source(song).unwrap().content_key();
        let heard = nothing.heard().with(file, Some(Arc::new(Hum)));
        Self {
            stored: project,
            knowledge: nothing.with_heard(heard),
            music,
            pulsing,
            still,
        }
    }

    /// Ручку клипа ведёт громкость.
    fn lead_by_sound(&mut self, clip: ClipId, knob: KeyframeParameter) {
        let by_sound = LeadSource::Sound(Ear::new(EarSource::Track(self.music), (20.0, 150.0)));
        let scale = LeadScale::Numbers {
            from: [0.0, 1.0],
            to: [0.0, 100.0],
        };
        let lead = Lead::new(by_sound, LeadWay::Instead, scale);
        self.stored.lead_clip_knob(clip, knob, Some(lead)).unwrap();
        self.stored.tie_together(&Knowledge::default());
    }

    /// Правка под звуком одного клипа.
    fn fade(&mut self, clip: ClipId, opacity: f32) {
        let before = self.knowledge.hear(&self.stored);
        let mut heard = before.clone();
        let mut style: ClipStyle = heard.clip(clip).unwrap().style().clone();
        style.opacity = opacity;
        heard.set_clip_style(clip, style, &self.knowledge).unwrap();
        heard.tie_together(&self.knowledge);
        self.stored = self.knowledge.store(heard, (&self.stored, &before));
    }
}

/// Раздать звук стене клипов стоит копии каждого, но только один раз: дальше за каждую правку платят те, кого она тронула.
#[test]
fn sound_is_handed_out_once() {
    let mut wall = Wall::new();
    let first = parts_copied(|| drop(wall.knowledge.hear(&wall.stored)));
    assert!(first >= PULSING, "{first}");
    let again = parts_copied(|| drop(wall.knowledge.hear(&wall.stored)));
    assert_eq!(again, 0);
    for clip in [wall.still, wall.pulsing[3]] {
        let before = wall.stored.clone();
        let copied = parts_copied(|| {
            wall.fade(clip, 40.0);
            drop(wall.knowledge.hear(&wall.stored));
        });
        assert!(copied < 20, "скопировано частей: {copied}");
        // В хранимом документе новый только тронутый клип, и услышанного нет ни в одном.
        let clips = before
            .clips_everywhere()
            .zip(wall.stored.clips_everywhere());
        let other = clips.filter(|(was, now)| !was.is_same(now));
        assert_eq!(other.map(|(_, now)| now.id()).collect::<Vec<_>>(), [clip]);
        let mut quiet = wall.stored.clone();
        quiet.tie_together(&Knowledge::default());
        assert!(quiet.is_same(&wall.stored));
    }
}

/// Документ поправили мимо этого набора: другой клиент, отмена, прочитанный файл. Известное и тогда не раздают заново.
#[test]
fn a_document_edited_elsewhere_reuses_what_is_known() {
    let wall = Wall::new();
    let known = wall.knowledge.hear(&wall.stored);
    let mut edited = wall.stored.clone();
    let style = ClipStyle {
        opacity: 30.0,
        ..ClipStyle::default()
    };
    edited
        .set_clip_style(wall.pulsing[5], style, &Knowledge::default())
        .unwrap();
    let copied = parts_copied(|| {
        let heard = wall.knowledge.hear(&edited);
        let same = heard.clips_everywhere().zip(known.clips_everywhere());
        assert_eq!(same.filter(|(now, was)| !now.is_same(was)).count(), 1);
    });
    assert!(copied < 20, "скопировано частей: {copied}");
}

/// Вид графики держит свою копию ведомого клипа. Поправленный под звуком, вид его не запоминает, а ведущую — помнит.
#[test]
fn a_look_forgets_the_sound_but_not_the_leader() {
    let mut wall = Wall::new();
    let (leading, led) = (wall.pulsing[0], wall.still);
    let opacity = KeyframeParameter::Style(StyleParameter::Opacity);
    let follow = |document: &mut Project, knowledge: &Knowledge| {
        let by_knob = LeadSource::Knob {
            pieces: vec![KnobAddress {
                clip: leading,
                knob: opacity,
            }],
            delay: Default::default(),
        };
        let lead = Lead::new(by_knob, LeadWay::Instead, LeadScale::Copy);
        document.lead_clip_knob(led, opacity, Some(lead)).unwrap();
        document.tie_together(knowledge);
    };
    wall.lead_by_sound(leading, opacity);
    let nothing = Knowledge::default();
    follow(&mut wall.stored, &nothing);
    let links = LinkPolicy::PreserveLinks;
    let folded = wall
        .stored
        .fold_into_compound(&[leading, led], links, &nothing);
    let compound = folded.unwrap().compound;
    wall.stored
        .edit_looks(compound, LookEdit::Add { like: None })
        .unwrap();
    wall.stored.tie_together(&nothing);
    let look = wall.stored.compound(compound).unwrap().looks()[1].id();
    let before = wall.knowledge.hear(&wall.stored);
    let mut heard = before.clone();
    let place = Place {
        look: Some(look),
        ..Place::of(SequenceId::Compound(compound))
    };
    heard.stand_at(place).unwrap();
    let turn = |document: &mut Project| {
        let style = ClipStyle {
            rotation: 20.0,
            ..document.clip(led).unwrap().style().clone()
        };
        document.set_clip_style(led, style, &wall.knowledge)
    };
    heard.edit_shown(turn, |_| true, &wall.knowledge).unwrap();
    heard.stand_back();
    heard.tie_together(&wall.knowledge);
    let stored = wall.knowledge.store(heard.clone(), (&wall.stored, &before));
    let own = |document: &Project| document.look_clips().next().unwrap().clone();
    assert!(own(&heard).keeps_heard() && !own(&stored).keeps_heard());
    assert!(own(&stored).lead(opacity).unwrap().can_answer());
}

/// Ручку ведёт клип, который сам прыгает под песню: и у ведомого в хранимом документе песни нет.
#[test]
fn a_led_knob_keeps_no_sound_either() {
    let mut wall = Wall::new();
    let opacity = KeyframeParameter::Style(StyleParameter::Opacity);
    let (leading, led) = (wall.pulsing[0], wall.still);
    wall.lead_by_sound(leading, opacity);
    let before = wall.knowledge.hear(&wall.stored);
    let mut heard = before.clone();
    let by_knob = LeadSource::Knob {
        pieces: vec![KnobAddress {
            clip: leading,
            knob: opacity,
        }],
        delay: Default::default(),
    };
    let by_knob = Lead::new(by_knob, LeadWay::Instead, LeadScale::Copy);
    heard.lead_clip_knob(led, opacity, Some(by_knob)).unwrap();
    heard.tie_together(&wall.knowledge);
    wall.stored = wall.knowledge.store(heard.clone(), (&wall.stored, &before));
    let shown = |document: &Project| {
        let clip = document.clip(led).unwrap();
        let quarter = TICKS_PER_SECOND / 4;
        clip.parameter_at(opacity, Time::from_ticks(clip.start().ticks() + quarter))
    };
    assert_ne!(shown(&heard), shown(&wall.stored), "под звуком ручка идёт");
    assert_eq!(shown(&wall.knowledge.hear(&wall.stored)), shown(&heard));
    let mut quiet = wall.stored.clone();
    quiet.tie_together(&Knowledge::default());
    assert!(quiet.is_same(&wall.stored));
}
