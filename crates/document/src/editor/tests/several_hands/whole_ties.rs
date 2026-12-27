//! То же, что в [`super::whole_values`], но про связи: привязку к предмету, ведущую ручку, эффект дорожки и движение титров.
use super::{
    whole_values::{both_stay, cycle, nudged, pulse, three},
    *,
};
use crate::model::{
    clip_style::ClipStyle,
    ear::{Ear, EarSource},
    lead::{Lead, LeadScale, LeadSource, LeadWay},
    mask::{MaskObject, MaskOwner, MaskShape, MaskTemplate, ObjectEdge},
    motion::{Cycle, MotionKind},
    project::{
        Caption, CaptionDress, CaptionEdit, Follower, MaskEdit, MotionEdit, TrackEffectChange,
        TrackingEdit,
    },
    shape::{LineEnd, Shape, ShapeKind},
    text::{SubtitleOrigin, TextPresentation, WordTimes},
    tracking::{Follow, WhenHidden, scene},
};

/// Титр, маска и конец линии едут за машиной, непрозрачность титра слушает музыку.
struct Ride {
    document: Project,
    car: ClipId,
    title: ClipId,
    line: ClipId,
    music: TrackId,
}

const FRAME: (f32, f32) = (1920.0, 1080.0);

fn heard(music: TrackId) -> Lead {
    let ear = Ear::new(EarSource::Track(music), (20.0, 150.0));
    let scale = LeadScale::Numbers {
        from: [0.0, 1.0],
        to: [20.0, 100.0],
    };
    Lead::new(LeadSource::Sound(ear), LeadWay::Instead, scale)
}

fn ride() -> Ride {
    let scene = scene::Scene::new();
    let mut document = scene.project;
    let song = document
        .add_media_source("music.wav", MediaKind::Audio, seconds(20.0))
        .unwrap();
    let music = document.add_track(TrackKind::Audio, "A1");
    let spec = ClipSpec::media(
        "music.wav",
        song,
        range(0.0, 4.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    let spec = spec.with_stream(MediaKind::Audio);
    document.add_clip(music, spec).unwrap();
    let row = document.add_track(TrackKind::Text, "");
    let line = Shape::fitting(ShapeKind::Line, document.settings().frame_size());
    let line = document
        .add_clip(row, ClipSpec::shape(line, range(0.0, 4.0)))
        .unwrap();
    let mut editor = EditorController::new(document);
    let mut edit = |command: EditorCommand| {
        let done = editor.apply(Place::MAIN, command.clone());
        done.unwrap_or_else(|error| panic!("{command:?}: {error:?}"));
        editor.confirmed_document().clone()
    };
    let mask = |template| MaskEdit::Add {
        owner: MaskOwner::Clip,
        template,
    };
    let (car, title) = (scene.clip, scene.title);
    edit(EditorCommand::EditClipMask {
        clip: car,
        edit: mask(MaskTemplate::centered(MaskShape::Ellipse, FRAME)),
    });
    let known = edit(EditorCommand::EditClipMask {
        clip: car,
        edit: mask(MaskTemplate {
            object: Some(shown()),
            ..MaskTemplate::centered(MaskShape::Object, FRAME)
        }),
    });
    let ellipse = known.clip(car).unwrap().masks().masks()[0].id();
    let followers = [
        Follower::Clip(title),
        Follower::Mask {
            clip: car,
            mask: ellipse,
        },
        Follower::LineEnd {
            clip: line,
            end: LineEnd::Finish,
        },
    ];
    for attach in followers {
        edit(EditorCommand::EditTracking(TrackingEdit::Add {
            object: Box::new(scene::object_spec(scene.media)),
            attach: Some(attach),
            at: Time::ZERO,
            lay: None,
            when_hidden: WhenHidden::default(),
        }));
    }
    edit(EditorCommand::LeadClipKnob {
        clip: title,
        parameter: StyleParameter::Opacity.into(),
        lead: Some(Box::new(heard(music))),
    });
    edit(EditorCommand::ChangeTrackEffects {
        track: music,
        change: TrackEffectChange::Add(BuiltInEffect::Equalizer.into()),
    });
    let document = edit(EditorCommand::EditClipMotion {
        clip: title,
        edit: MotionEdit::Add(pulse()),
    });
    Ride {
        document,
        car,
        title,
        line,
        music,
    }
}

fn shown() -> MaskObject {
    MaskObject {
        shown_at: Time::ZERO,
        frame: Some([0.1, 0.1, 0.9, 0.9]),
        clues: Vec::new(),
        reading: None,
        edge: ObjectEdge::Soft,
        fixes: Vec::new(),
    }
}

/// У привязки один ставит сглаживание, другой решает, что делать без предмета.
const TIED: [fn(Follow) -> Follow; 2] = [
    |follow| Follow {
        smoothing: 45.0,
        ..follow
    },
    |follow| Follow {
        when_hidden: WhenHidden::Continue,
        ..follow
    },
];

#[test]
fn a_neighbouring_field_of_a_tie_stays_with_its_author() {
    let ride = ride();
    let Ride {
        document,
        car,
        title,
        line,
        music,
    } = &ride;
    let clip = |id: ClipId| document.clip(id).unwrap();
    let masks = clip(*car).masks().masks();
    let [ellipse, object] = [masks[0].id(), masks[1].id()];

    let own = three(*clip(*title).follow().unwrap(), TIED, |follow| {
        EditorCommand::EditTracking(TrackingEdit::Follow {
            clip: *title,
            follow: Some(follow),
            seen_at: Time::ZERO,
        })
    });
    both_stay("титр за предметом", document, own);

    let own = three(*masks[0].follow().unwrap(), TIED, |follow| {
        EditorCommand::EditClipMask {
            clip: *car,
            edit: MaskEdit::Follow {
                mask: ellipse,
                follow: Some(follow),
                seen_at: Time::ZERO,
            },
        }
    });
    both_stay("маска за предметом", document, own);

    let end = LineEnd::Finish;
    let tie = *clip(*line).shape().unwrap().tie(end).unwrap();
    let own = three(tie, TIED, |follow| {
        EditorCommand::EditTracking(TrackingEdit::HoldEnd {
            clip: *line,
            end,
            follow: Some(follow),
            seen_at: Time::ZERO,
        })
    });
    both_stay("конец линии за предметом", document, own);

    let own = three(
        shown(),
        [
            |object| MaskObject {
                edge: ObjectEdge::Hard,
                ..object
            },
            |object| MaskObject {
                reading: Some(1),
                ..object
            },
        ],
        |shown| EditorCommand::EditClipMask {
            clip: *car,
            edit: MaskEdit::Object {
                mask: object,
                object: shown,
            },
        },
    );
    both_stay("вырезанный предмет", document, own);

    let own = three(
        heard(*music),
        [
            |mut lead| {
                lead.is_on = false;
                lead
            },
            |mut lead| {
                lead.way = LeadWay::OnTop;
                lead
            },
        ],
        |lead| EditorCommand::LeadClipKnob {
            clip: *title,
            parameter: StyleParameter::Opacity.into(),
            lead: Some(Box::new(lead)),
        },
    );
    both_stay("ведущий звук", document, own);

    let track = document.track(*music).unwrap();
    let equalizer = &track.effects().instances()[0];
    let own = three(
        equalizer.kind().clone(),
        [|kind| nudged(&kind, 0), |kind| nudged(&kind, 1)],
        |kind| EditorCommand::ChangeTrackEffects {
            track: *music,
            change: TrackEffectChange::Adjust {
                effect: equalizer.id(),
                kind,
            },
        },
    );
    both_stay("эффект дорожки", document, own);
}

/// Движение у субтитров общее, а ведут его за один из них.
#[test]
fn captions_keep_both_fields_of_their_motion() {
    let text = TextPresentation::subtitle(SubtitleOrigin::Automatic);
    let captions = [0.0, 1.0].map(|start| Caption {
        text: "Hello".to_owned(),
        timeline: range(start, start + 1.0),
        words: WordTimes::default(),
    });
    let place = EditorCommand::PlaceCaptions {
        captions: captions.to_vec(),
        dress: Box::new(CaptionDress {
            text,
            motions: vec![pulse()],
            place: ClipStyle::default(),
        }),
    };
    let mut editor = EditorController::new(Project::new(ProjectSettings::default()));
    editor.apply(Place::MAIN, place).unwrap();
    let sample = editor.document().captions().next().unwrap();
    let motion = sample.motions().as_slice()[0].id();
    let sample = sample.id();
    let change = |kind| EditorCommand::EditCaptions {
        edits: vec![CaptionEdit::Motion {
            sample,
            edit: MotionEdit::Change { motion, kind },
        }],
    };
    let stronger = |motion| Cycle {
        strength: 30.0,
        ..cycle(motion)
    };
    let slower = |motion| Cycle {
        period: seconds(3.0),
        ..cycle(motion)
    };
    editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    let ann = MotionKind::Cycle(stronger(pulse()));
    editor.preview_by(ANN, change(ann.clone())).unwrap();
    let bob = MotionKind::Cycle(slower(pulse()));
    editor.apply_by(&by(BOB), Place::MAIN, change(bob)).unwrap();
    let stamp = editor.gesture_stamp(ANN).unwrap();
    editor.commit_previewed(&by(ANN), stamp).unwrap();
    let both = vec![MotionKind::Cycle(slower(ann))];
    let captions = editor.confirmed_document().captions();
    let kinds: Vec<_> = captions.map(|clip| clip.motions().kinds()).collect();
    assert_eq!(kinds, [both.clone(), both]);
}
