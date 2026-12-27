#![allow(clippy::unwrap_used)]
//! Каждое правило ловит документ, который без него был бы принят. Что такой документ не переживает файла, проверяют рядом с
//! командами (`editor/tests/rules.rs`): модель о файле не знает.
use super::*;
use crate::model::{
    belonging::{Belonging, Stance},
    clip_style::ClipStyle,
    creative::{EffectFolder, EffectInstance, EffectStack, FolderOrder, Joint, Transition},
    effect_name::EffectName,
    ids::{
        CompoundId, EffectId, FolderId, IdAllocator, LinkGroupId, MarkerId, ObjectId, TransitionId,
    },
    inherit::{Inherit, Way},
    keyframe::{Bend, KnobKeyframes, StyleParameter},
    knowledge::Knowledge,
    marker::Marker,
    mask::{MaskOwner, MaskShape, MaskTemplate, MaskVector},
    media::MediaKind,
    motion::{Edge, Motion, MotionKind},
    pins::{MOST_PINS, PinNumber, PinRecord, Pins},
    project::{Clip, ClipSpec, MaskEdit, SequenceId, Speed, TrackKind, compound::Look},
    time::{Time, TimeRange},
    tracking::{Corners, Follow, Pose, WhenHidden},
};
use effect_catalog::KnobValues;
use std::collections::BTreeMap;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

/// Верный документ: два ролика встык на главной дорожке, звук и два титра на разных дорожках, составной клип с титром
/// внутри.
struct Whole {
    project: Project,
    clips: [ClipId; 2],
    sound: ClipId,
    titles: [ClipId; 2],
    inner: ClipId,
}

fn whole() -> Whole {
    let mut project = Project::new(Default::default());
    let source = |project: &mut Project, name, kind| {
        project.add_media_source(name, kind, seconds(20.0)).unwrap()
    };
    let video = source(&mut project, "shot.mp4", MediaKind::Video);
    let audio = source(&mut project, "voice.wav", MediaKind::Audio);
    let folded = project.add_track(TrackKind::Text, "T3");
    let upper = project.add_track(TrackKind::Text, "T2");
    let lower = project.add_track(TrackKind::Text, "T1");
    let main = project.add_track(TrackKind::Video, "V1");
    let sounds = project.add_track(TrackKind::Audio, "A1");
    let media = |source, timeline, start| {
        ClipSpec::media("shot", source, timeline, seconds(start), Speed::NORMAL)
    };
    let mut put = |track, spec| project.add_clip(track, spec).unwrap();
    let clips = [
        put(main, media(video, range(0.0, 4.0), 2.0)),
        put(main, media(video, range(4.0, 8.0), 6.0)),
    ];
    let voice = media(audio, range(0.0, 4.0), 0.0).with_stream(MediaKind::Audio);
    let sound = put(sounds, voice);
    let titles = [
        put(upper, ClipSpec::text("One", "One", range(0.0, 3.0))),
        put(lower, ClipSpec::text("Two", "Two", range(0.0, 3.0))),
    ];
    let inner = put(folded, ClipSpec::text("Three", "Three", range(0.0, 3.0)));
    let nothing = Knowledge::default();
    let links = crate::model::project::LinkPolicy::IgnoreLinks;
    project
        .fold_into_compound(&[inner], links, &nothing)
        .unwrap();
    project.tie_together(&nothing);
    project.adopt_numbers();
    Whole {
        project,
        clips,
        sound,
        titles,
        inner,
    }
}

impl Whole {
    fn clip(&mut self, clip: ClipId) -> &mut Clip {
        self.project.clip_mut(clip).unwrap()
    }

    fn graphic(&self) -> CompoundId {
        self.project.compounds()[0].id()
    }
}

/// По документу на правило: как его сломать.
type Spoil = fn(&mut Whole);

const SPOILED: [(Rule, Spoil); 24] = [
    (Rule::SpotTaken, |it| {
        let clip = it.clips[1];
        let main = it.project.main_track().unwrap();
        it.project.move_clip(clip, main, seconds(2.0)).unwrap();
    }),
    (Rule::WrongTrack, |it| {
        let title = it.titles[0];
        let title = title_taken(it, title);
        let mut tracks = it.project.tracks_mut().iter_mut();
        let sounds = tracks.find(|track| track.kind() == TrackKind::Audio);
        sounds.unwrap().clips.push(title);
    }),
    (Rule::LayerOnMainTrack, |it| {
        let clip = it.clips[1];
        it.clip(clip).content = crate::model::project::ClipContent::Adjustment;
    }),
    (Rule::ClipsOutOfOrder, |it| {
        let main = it.project.main_track().unwrap();
        it.project.track_mut(main).unwrap().clips.swap(0, 1);
    }),
    (Rule::MaterialMissing, |it| {
        let source = it.project.media_sources()[0].id();
        it.project.media.remove(source).unwrap();
    }),
    (Rule::MaterialEnded, |it| {
        let clip = it.clips[1];
        it.clip(clip).timeline = range(4.0, 30.0);
    }),
    (Rule::KeyOutsideClip, |it| {
        let clip = it.clip(it.titles[0]);
        let keys = clip.keyframes.numbers_mut();
        keys.upsert(StyleParameter::Opacity, seconds(2.5), 50.0)
            .unwrap();
        clip.timeline = range(0.0, 1.0);
    }),
    (Rule::NotANumber, |it| {
        it.clip(it.titles[0]).style.opacity = f32::NAN;
    }),
    // Один поставил точку пути, а другой тем временем развёл оси.
    (Rule::PathAndAxes, |it| {
        let clip = it.titles[0];
        let place = MaskVector::new(40.0, 0.0);
        it.project
            .set_clip_path_point(clip, seconds(1.0), place, Bend::default())
            .unwrap();
        it.clip(clip).style.separate_axes = true;
    }),
    (Rule::MotionUnsuited, |it| {
        let effect = crate::test_support::transition("cross_dissolve");
        let kind = MotionKind::Join {
            effect,
            edge: Edge::In,
            duration: seconds(1.0),
        };
        let motion = Motion::new(IdAllocator::temporary().motion(), kind);
        it.clip(it.sound).motions = crate::model::motion::ClipMotions::new(vec![motion]);
    }),
    // Один собрал два эффекта в папку, а другой тем временем поставил между ними свой.
    (Rule::FolderTorn, |it| {
        let effect = |id| {
            EffectInstance::new(
                EffectId::from_value(id),
                crate::test_support::sample_effect(),
            )
        };
        let folder = EffectFolder {
            id: FolderId::from_value(1),
            name: EffectName::new("Both").unwrap(),
            enabled: true,
            order: FolderOrder::default(),
        };
        let stack = |list, folders| EffectStack::restored(list, folders).unwrap();
        let filed = [2, 4].map(|id| effect(id).inside(Some(folder.id)));
        let before = stack(vec![effect(2), effect(4)], Vec::new());
        let one = stack(filed.to_vec(), vec![folder]);
        let other = stack(vec![effect(2), effect(3), effect(4)], Vec::new());
        it.clip(it.titles[0]).effects = one.inherited(&before, &other, Way::Edits);
    }),
    // Каждый из двоих добавил столько булавок, сколько можно.
    (Rule::TooManyMarks, |it| {
        let full = |from: u64| {
            let numbers = (from..).take(MOST_PINS);
            let pins = numbers.map(|number| PinRecord {
                number: PinNumber::issued(number),
                rest: MaskVector::ZERO,
                label: number,
            });
            Pins::restored(pins, KnobValues::default(), KnobKeyframes::default())
        };
        let (one, other) = (full(1), full(1000));
        it.clip(it.titles[0]).pins = one.inherited(&Pins::default(), &other, Way::Edits);
    }),
    (Rule::LinkOnOneTrack, |it| {
        let group = Some(LinkGroupId::from_value(1));
        for clip in it.clips {
            it.clip(clip).link = group;
        }
    }),
    (Rule::TieLost, |it| {
        let gone = ClipId::from_value(1);
        it.clip(it.titles[0]).belonging = Some(belongs_to(gone));
    }),
    (Rule::TieCircle, |it| {
        let [one, other] = it.titles;
        it.clip(one).belonging = Some(belongs_to(other));
        it.clip(other).belonging = Some(belongs_to(one));
    }),
    (Rule::ObjectLost, |it| {
        let gone = ObjectId::from_value(1);
        it.clip(it.titles[0]).follow = Some(follows(gone));
    }),
    (Rule::TransitionMisplaced, |it| {
        let joint = Joint::Cut {
            outgoing: it.titles[0],
            incoming: it.titles[1],
        };
        let kind = crate::test_support::transition("cross_dissolve");
        let transition = Transition::new(TransitionId::from_value(1), joint, seconds(1.0), kind);
        it.project.transitions_mut().push(transition);
    }),
    (Rule::MarkersTogether, |it| {
        let markers = [1, 2].map(|id| Marker::new(MarkerId::from_value(id), seconds(1.0)));
        it.project.markers_mut().extend(markers);
    }),
    (Rule::MarkerBeforeStart, |it| {
        let marker = Marker::new(MarkerId::from_value(1), seconds(-1.0));
        it.project.markers_mut().push(marker);
    }),
    (Rule::CompoundInItself, |it| {
        let inside = SequenceId::Compound(it.graphic());
        let content = crate::model::project::ClipContent::Compound(it.graphic());
        let clip = it.project.clip_in_mut(inside, it.inner).unwrap();
        clip.content = content;
        clip.text_presentation = None;
    }),
    (Rule::CompoundEmpty, |it| {
        let graphic = it.graphic();
        it.project.compounds.find_mut(graphic).unwrap().empty();
    }),
    (Rule::LookAstray, |it| {
        let (graphic, foreign) = (it.graphic(), it.clip(it.titles[0]).clone());
        let look = |name: &str, clips| {
            Look::restored(property::Id::new(name).unwrap(), name.to_owned(), clips)
        };
        let own = BTreeMap::from([(foreign.id(), foreign)]);
        let looks = vec![look("look-1", BTreeMap::new()), look("look-2", own)];
        it.project
            .compounds
            .find_mut(graphic)
            .unwrap()
            .spoil_looks(looks);
    }),
    (Rule::NumberTwice, |it| {
        let sound = it.sound;
        it.clip(it.titles[0]).id = sound;
    }),
    (Rule::NumberNotIssued, |it| {
        let next = it.project.free_number();
        it.clip(it.titles[0]).id = ClipId::from_value(next);
    }),
];

/// Снимает титр с его дорожки.
fn title_taken(it: &mut Whole, title: ClipId) -> Clip {
    let clip = it.clip(title).clone();
    let track = it.project.track_of_clip(title).unwrap().id();
    it.project.track_mut(track).unwrap().clips.clear();
    clip
}

fn follows(object: ObjectId) -> Follow {
    Follow {
        object,
        home: Pose {
            place: MaskVector::ZERO,
            scale: 1.0,
            rotation: 0.0,
        },
        home_corners: Corners([MaskVector::ZERO; 4]),
        position: true,
        size: false,
        rotation: false,
        surface: false,
        goes_behind: false,
        matches_footage: false,
        smoothing: 0.0,
        when_hidden: WhenHidden::default(),
    }
}

fn belongs_to(parent: ClipId) -> Belonging {
    Belonging {
        pieces: vec![parent],
        home: Stance::of_style(&ClipStyle::default()),
    }
}

/// Документ до поломки и после неё, по паре на каждое правило.
pub(crate) fn spoiled() -> Vec<(Rule, Project, Project)> {
    let documents = SPOILED.iter().map(|(rule, spoil)| {
        let mut it = whole();
        let before = it.project.clone();
        spoil(&mut it);
        (*rule, before, it.project)
    });
    documents.collect()
}

#[test]
fn a_whole_document_breaks_nothing() {
    let project = whole().project;
    assert_eq!(project.breaches(), []);
    assert_eq!(project.breaches_since(&project), []);
}

/// Нарушение названо своим правилом, а правки, которая его не делала, не касается.
#[test]
fn every_rule_catches_its_own_document() {
    for (rule, before, after) in spoiled() {
        let found = after.breaches_since(&before);
        assert!(
            found.iter().any(|one| one.rule == rule),
            "{rule:?}: {found:?}"
        );
        let mut later = after.clone();
        later.set_settings(Default::default());
        assert!(
            !after.breaches().is_empty(),
            "{rule:?} видно и без прошлого"
        );
        let edited = later.add_track(TrackKind::Text, "Later");
        assert!(later.track(edited).is_some());
        assert_eq!(
            later.breaches_since(&after),
            [],
            "{rule:?} было и до этой правки"
        );
    }
}

/// Копия клипа легла на его же дорожку, а маска на ней — под прежним номером. Файл с двумя такими масками не открывается.
#[test]
fn a_number_copied_along_its_own_track_is_caught() {
    let mut it = whole();
    let title = it.titles[0];
    let template = MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0));
    let owner = MaskOwner::Silhouette;
    let edit = MaskEdit::Add { owner, template };
    it.project
        .edit_clip_mask(title, edit, &Knowledge::default())
        .unwrap();
    it.project.adopt_numbers();
    let before = it.project.clone();
    let mut copy = it.clip(title).clone();
    copy.id = ClipId::from_value(it.project.free_number());
    copy.timeline = range(5.0, 8.0);
    let mask = copy.silhouette.masks()[0].id();
    let track = it.project.track_of_clip(title).unwrap().id();
    it.project.track_mut(track).unwrap().insert_clip(copy);
    it.project.adopt_numbers();
    let found = it.project.breaches_since(&before);
    let twice = found.iter().find(|one| one.rule == Rule::NumberTwice);
    assert_eq!(
        twice.unwrap().objects,
        [DocumentObject::Mask(mask); 2],
        "{found:?}"
    );
}

#[test]
fn the_codes_are_different() {
    let codes = SPOILED.map(|(rule, _)| rule.code());
    let different: std::collections::HashSet<_> = codes.iter().collect();
    assert_eq!(different.len(), codes.len());
}

/// На слоях наложение законно, но пару, которой раньше не было, называют.
#[test]
fn overlaid_layers_are_told_but_not_refused() {
    let mut it = whole();
    let before = it.project.clone();
    let [one, other] = it.titles;
    let track = it.project.track_of_clip(other).unwrap().id();
    it.project.move_clip(one, track, seconds(1.0)).unwrap();
    assert_eq!(it.project.breaches_since(&before), []);
    let crowded = it.project.crowded_since(&before);
    let pair = Crowded {
        sequence: SequenceId::Root,
        clips: [one, other],
    };
    assert_eq!(crowded, [pair]);
    let overlaid = it.project.clone();
    it.clip(one).style.opacity = 40.0;
    assert_eq!(
        it.project.crowded_since(&overlaid),
        [],
        "лежали так и раньше"
    );
}
