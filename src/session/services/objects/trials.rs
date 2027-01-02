//! Монтаж, на котором проверяют входы служб о предметах: ролик с маской и замедлением, титр над ним, предмет с известным путём и ещё один формат кадра.
use super::{
    ObjectMeans, Objects,
    aim::fake::FakeSight,
    masks::cut_out::CutOutInput,
    repair::RepairInput,
    search::{Followed, SearchInput, Subject},
    track_again::TrackAgainInput,
};
use crate::{
    editor::{EditorCommand, color_match::MATCH_NAME},
    engine::{
        cache_gate::CacheGates,
        mask_making::fake::{FakeMaskMaking, MakingProgress},
        object_tracking::Sought,
    },
    model::{
        clip_style::StyleEdit,
        creative::{EffectKind, EffectPlacement},
        effect_name::EffectName,
        effects::BuiltInEffect,
        ids::MaskId,
        keyframe::{KeyframeParameter, StyleParameter},
        knowledge::Knowledge,
        mask::{
            ClueSide, FixAction, FixFigure, FixStroke, MaskObject, MaskOwner, MaskShape,
            MaskTemplate, MaskVector, ObjectClue, ObjectEdge, ObjectFix, SeenCells,
        },
        media::FileContent,
        project::{
            ClipPace, Follower, FrameEdit, GapPolicy, LinkPolicy, MaskEdit, Place, Project,
            RepairSpot, Speed, TrackingEdit,
        },
        settings::FrameAspectPreset,
        source_color::SourceColor,
        steadiness::{Steadiness, SteadyMode},
        time::{Time, TimeSpan},
        tracking::{
            FitEdit, Follow, MotionPath,
            scene::{HIDDEN, OUTLINE, Scene, path, pose, seconds},
        },
    },
    session::works::{
        craft::PriorEdit,
        fake,
        proof::{Stage, Trial},
        proof_kinds as kinds,
    },
};
use color::Profile;
use document::{editor::Rehearsal, file_stamp::ContentMark};
use operations::wire::ids::Numbered as _;
use property::{Curve, Id, KnobValue};
use protocol::{Value, VariantId};
use serde_json::json;

/// Сцена и её монтаж.
fn film() -> (Scene, Project) {
    let scene = Scene::new();
    let video = scene.clip;
    let mask = MaskTemplate::centered(MaskShape::Ellipse, (300.0, 200.0));
    let slow = |clip| ClipPace {
        clip,
        speed: Speed::from_multiplier(0.5).unwrap().into(),
    };
    let former = format!("1-{:032x}", 1).parse().unwrap();
    let source = scene.project.media_source(scene.media).unwrap();
    let found = FileContent::new(source.streams(), source.duration()).unwrap();
    let found = found.with_frame_size(source.frame_size().unwrap()).unwrap();
    let file = fake::film_without_frames();
    let commands = [
        EditorCommand::RelinkMediaSource {
            media: scene.media,
            path: file.to_str().unwrap().to_owned(),
        },
        // Видео подменили уже после того, как нашли предмет: проект помнит и прежнее содержимое, и нынешнее.
        EditorCommand::RecognizeMediaSource {
            media: scene.media,
            mark: former,
        },
        EditorCommand::EditTracking(TrackingEdit::Retrack {
            object: scene.object,
            path: path(),
        }),
        EditorCommand::RenewMediaSource {
            media: scene.media,
            found: Some(found.with_mark(ContentMark::at(&file))),
        },
        EditorCommand::EditTracking(TrackingEdit::Mend {
            object: scene.object,
            path: path(),
            checked: Some(seconds(9.0)),
        }),
        EditorCommand::EditTracking(TrackingEdit::Surface {
            object: scene.object,
            edit: FitEdit::Put {
                at: Time::ZERO,
                corners: OUTLINE.corners_at(&pose(0.0)),
            },
        }),
        EditorCommand::SetSourceColor {
            sources: vec![scene.media],
            color: SourceColor::Profile(Profile::Hlg),
        },
        EditorCommand::EditClipMask {
            clip: video,
            edit: MaskEdit::Add {
                owner: MaskOwner::Clip,
                template: mask,
            },
        },
        EditorCommand::SetClipSpeeds {
            paces: vec![slow(video)],
            gap: GapPolicy::Keep,
            links: LinkPolicy::IgnoreLinks,
        },
        EditorCommand::Frames(FrameEdit::Add {
            size: FrameAspectPreset::Portrait.frame_size(),
            name: "Portrait".to_owned(),
        }),
    ];
    let known = Knowledge::default();
    let built = Rehearsal::of(&scene.project, Place::MAIN, commands, &known);
    assert_eq!(built.refused(), [], "монтаж не собрался");
    let film = built.into_document();
    (scene, film)
}

/// Как картинка выглядит и звучит: ищут в самом файле, и до монтажа с его красками поиску дела нет.
const LOOKS: &[&str] = &[
    "formats/zone",
    "luts",
    "safe_zone",
    "settings/material_frame",
    "settings/motion_blur",
    "settings/preview_quality",
    "sources/corrections",
    "sources/frame_rate",
    "tracks/balance",
    "tracks/clips/animation",
    "tracks/clips/follow",
    "tracks/clips/formats",
    "tracks/clips/masks/animation",
    "tracks/clips/masks/contour",
    "tracks/clips/masks/follow",
    "tracks/clips/masks/object",
    "tracks/clips/masks/poses",
    "tracks/clips/matte",
    "tracks/clips/motions",
    "tracks/clips/outside",
    "tracks/clips/path",
    "tracks/clips/path_link",
    "tracks/clips/path_repeat",
    "tracks/clips/pins",
    "tracks/clips/repaint",
    "tracks/clips/silhouette",
    "tracks/clips/speed_rendering",
    "tracks/clips/steadiness",
    "tracks/clips/style/blend_mode",
    "tracks/clips/style/detail",
    "tracks/clips/style/pivot",
    "tracks/clips/text_presentation/animation",
    "tracks/clips/text_presentation/design",
    "tracks/clips/text_presentation/parts",
    "tracks/clips/text_presentation/words",
    "tracks/clips/voice_cleaning",
    "tracks/clips/voice_evenness",
    "tracks/ducking_db",
    "tracks/role",
    "tracks/solo",
    "tracks/volume_db",
];

/// Проверка на этом монтаже. Ищет тот, кто отвечает сразу.
fn stage(film: Project, input: Value) -> Trial {
    let lacks = [
        kinds::NOTES,
        kinds::SPEECH,
        kinds::BESIDE_THE_FILM,
        kinds::DRESSED_CLIPS,
        LOOKS,
        &[kinds::ANSWERS],
    ];
    let mut trial = Stage::of(film, input, lacks);
    if let Trial::On(stage) = &mut trial {
        stage.tools.objects = fake::objects(&fake::prompt_tracker());
        // Кадров в файле нет: о длине его рассказывают по имени.
        let files = fake::FakeFiles::default();
        files.answer(fake::FileAnswer::Named);
        stage.tools.examine = files.examine();
    }
    trial
}

/// Ищут новый предмет и ведут за ним брошенный титр.
///
/// Титр здесь вход: путь нужен ему одному. Кого повести просят заодно, тот входом не бывает нарочно, и «раньше» с «заново» разошлись бы: без него предмет остаётся, а новую
/// просьбу о пропавшем не примут. Этот случай — в проверке `what_was_to_follow_may_be_gone`.
pub(super) fn search() -> Trial {
    let (scene, film) = film();
    let sought = Sought {
        source: scene.media,
        drawn_at: seconds(1.0),
        outline: OUTLINE,
        span: TimeSpan::new(seconds(0.0), seconds(4.0)),
    };
    let place = (VariantId::MAIN, Place::MAIN);
    // Важно одно: правка, к которой дописывают, названа.
    let dropped: PriorEdit = serde_json::from_value(json!(1)).unwrap();
    let input = SearchInput::of(place, &sought, Subject::Object);
    let label = OUTLINE.corners_at(&pose(0.0));
    let input = input.on_surface(Some(label));
    let input = input.leading(Some(Followed {
        who: Follower::Clip(scene.title),
        at: seconds(1.0),
        when_hidden: Default::default(),
        completes: Some(dropped),
    }));
    stage(film, json!(input)).by_hand([held_by_hand(&scene), stood_by_hand(&scene)])
}

/// Титр привязали к другому предмету: путь его займёт только один.
fn held_by_hand(scene: &Scene) -> (Place, EditorCommand) {
    let home = pose(0.0);
    let follow = Follow::beside(scene.object, home, OUTLINE.corners_at(&home));
    let edit = TrackingEdit::Follow {
        clip: scene.title,
        follow: Some(follow),
        seen_at: Time::ZERO,
    };
    (Place::MAIN, EditorCommand::EditTracking(edit))
}

/// Титр переставили и уменьшили.
fn stood_by_hand(scene: &Scene) -> (Place, EditorCommand) {
    let edits = [
        (StyleParameter::PositionX, 123.0),
        (StyleParameter::PositionY, -77.0),
        (StyleParameter::Scale, 61.0),
    ];
    let edits = edits.map(|(own, value)| StyleEdit::Number(own, value));
    let edit = EditorCommand::EditClipStyle {
        clip: scene.title,
        edits: edits.into(),
    };
    (Place::MAIN, edit)
}

/// Тот же путь, а на этом кадре рамка стоит в стороне.
fn path_moved_at(at: f64) -> MotionPath {
    let mut points = path().points().to_vec();
    let moved = points.iter_mut().find(|own| own.from >= seconds(at));
    let moved = moved.unwrap();
    moved.pose.place = MaskVector::new(0.4, 0.4);
    moved.surface = OUTLINE.corners_at(&moved.pose);
    MotionPath::new(points).unwrap()
}

/// Предмету поправили рамку на одном кадре.
fn mended_by_hand(scene: &Scene) -> (Place, EditorCommand) {
    let edit = TrackingEdit::Mend {
        object: scene.object,
        path: path_moved_at(HIDDEN.start + 0.5),
        checked: Some(seconds(HIDDEN.start + 0.5)),
    };
    (Place::MAIN, EditorCommand::EditTracking(edit))
}

/// Чинят кусок, где предмета не видно: рамку поставили сами.
pub(super) fn repair() -> Trial {
    let (scene, film) = film();
    let spot = RepairSpot {
        object: scene.object,
        drawn_at: seconds(HIDDEN.start + 0.5),
        watched: TimeSpan::new(Time::ZERO, seconds(10.0)),
        moved: Some(pose(HIDDEN.start + 0.5)),
    };
    stage(film, json!(RepairInput::of(VariantId::MAIN, &spot))).by_hand([mended_by_hand(&scene)])
}

/// Весь путь ищут заново.
pub(super) fn track_again() -> Trial {
    let (scene, film) = film();
    let input = TrackAgainInput::of(VariantId::MAIN, scene.object);
    let trial = stage(film, json!(input)).by_hand([mended_by_hand(&scene)]);
    trial.beyond_hand("made_from", "по какому содержимому файла искали путь")
}

/// Монтаж, где на замедленном клипе вырезан предмет, поправленный на одном кадре, а титр лежит на поверхности и уходит за проходящих перед ней.
pub(in crate::session) fn cut_film() -> (Scene, Project, MaskId) {
    let (scene, film) = film();
    let object = MaskObject {
        shown_at: seconds(1.0),
        frame: Some([0.2, 0.2, 0.7, 0.8]),
        clues: vec![ObjectClue {
            at: [0.5, 0.5],
            side: ClueSide::Object,
        }],
        reading: Some(1),
        edge: ObjectEdge::Soft,
        fixes: vec![ObjectFix {
            at: seconds(2.0),
            shape: SeenCells::new(8, vec![255; 64]).unwrap(),
            strokes: vec![FixStroke {
                action: FixAction::Add,
                figure: FixFigure::Brush { reach: 0.05 },
                points: vec![[0.3, 0.3], [0.4, 0.4]],
            }],
        }],
    };
    let home = pose(0.0);
    let behind = Follow {
        surface: true,
        goes_behind: true,
        ..Follow::beside(scene.object, home, OUTLINE.corners_at(&home))
    };
    let commands = [
        EditorCommand::EditClipMask {
            clip: scene.clip,
            edit: MaskEdit::Add {
                owner: MaskOwner::Clip,
                template: MaskTemplate::cut_out(object),
            },
        },
        EditorCommand::EditTracking(TrackingEdit::Follow {
            clip: scene.title,
            follow: Some(behind),
            seen_at: Time::ZERO,
        }),
    ];
    let known = Knowledge::default();
    let built = Rehearsal::of(&film, Place::MAIN, commands, &known);
    assert_eq!(built.refused(), [], "монтаж не собрался");
    let film = built.into_document();
    let mask = {
        let clip = film.clip(scene.clip).unwrap();
        let mut masks = clip.all_masks().map(|(_, mask)| mask);
        masks.find(|mask| mask.object().is_some()).unwrap().id()
    };
    (scene, film, mask)
}

/// Чего в этом монтаже нет. Забыть о таком службы не могут: что нужно маскам, говорит собранный монтаж, а помнят его вместе со всем документом, пока в том не сменится хоть что-то.
const DRESS: &[&str] = &[
    "formats/zone",
    "luts",
    "safe_zone",
    "settings/material_frame",
    "settings/motion_blur",
    "settings/preview_quality",
    "sources/corrections",
    "sources/frame_rate",
    "tracks/balance",
    "tracks/clips/animation",
    "tracks/clips/formats",
    "tracks/clips/masks/animation",
    "tracks/clips/masks/contour",
    "tracks/clips/masks/follow",
    "tracks/clips/masks/object/extra",
    "tracks/clips/masks/object/fixes/strokes/snap",
    "tracks/clips/masks/poses",
    "tracks/clips/matte",
    "tracks/clips/motions",
    "tracks/clips/outside",
    "tracks/clips/path",
    "tracks/clips/path_link",
    "tracks/clips/path_repeat",
    "tracks/clips/pins",
    "tracks/clips/repaint",
    "tracks/clips/silhouette",
    "tracks/clips/speed_rendering",
    "tracks/clips/steadiness",
    "tracks/clips/style/blend_mode",
    "tracks/clips/style/detail",
    "tracks/clips/style/pivot",
    "tracks/clips/text_presentation/animation",
    "tracks/clips/text_presentation/design",
    "tracks/clips/text_presentation/parts",
    "tracks/clips/text_presentation/words",
    "tracks/clips/voice_cleaning",
    "tracks/clips/voice_evenness",
    "tracks/ducking_db",
    "tracks/role",
    "tracks/solo",
    "tracks/volume_db",
];

/// Проверка масок и накидок. Делает их тот, кто отвечает сразу, а сети на месте.
fn masked_stage(film: Project, input: Value) -> Trial {
    let lacks = [
        kinds::NOTES,
        kinds::SPEECH,
        kinds::BESIDE_THE_FILM,
        kinds::DRESSED_CLIPS,
        DRESS,
        &[kinds::ANSWERS],
    ];
    let mut trial = Stage::of(film, input, lacks);
    if let Trial::On(stage) = &mut trial {
        let making = FakeMaskMaking::default();
        making.state().progress = Some(MakingProgress::Ready);
        making.state().veil_progress = Some(MakingProgress::Ready);
        let objects = stage.tools.objects.clone();
        stage.tools.objects = objects.masked_by(fake::masks(&making));
        stage.tools.models = fake::models_for_masks();
    }
    trial
}

pub(super) fn cut_out() -> Trial {
    let (scene, film, mask) = cut_film();
    let input = CutOutInput::of(VariantId::MAIN, scene.clip, mask);
    masked_stage(film, json!(input))
}

pub(super) fn cover() -> Trial {
    let (scene, film, _) = cut_film();
    masked_stage(film, json!({ "clip": scene.title.name() }))
}

/// Кадр держит предмет, у которого есть путь: его читают из документа, а края закрывают соседними кадрами файла.
pub(super) fn study() -> Trial {
    let (scene, film) = film();
    let command = EditorCommand::SetClipSteadiness {
        clip: scene.clip,
        steadiness: Some(Steadiness::default().with_mode(SteadyMode::Object(scene.object))),
    };
    let known = Knowledge::default();
    let built = Rehearsal::of(&film, Place::MAIN, [command], &known);
    assert_eq!(built.refused(), [], "монтаж не собрался");
    let looks: Vec<_> = LOOKS
        .iter()
        .copied()
        .filter(|kind| *kind != "tracks/clips/steadiness")
        .collect();
    let lacks = [
        kinds::NOTES,
        kinds::SPEECH,
        kinds::BESIDE_THE_FILM,
        kinds::DRESSED_CLIPS,
        &looks,
        &[kinds::ANSWERS],
    ];
    let input = json!({ "clip": scene.clip.name() });
    let mut trial = Stage::of(built.into_document(), input, lacks);
    if let Trial::On(stage) = &mut trial {
        let means = ObjectMeans::default().steadied_by(fake::prompt_steady());
        stage.tools.objects = Objects::new(means, &CacheGates::default());
    }
    trial
}

/// Титр бросили на лицо в середине кадра. Путь предмета и маска ролика к делу не относятся, а сам он, его замедление и формат — да: где в файле эта точка, зависит от них.
pub(super) fn attach() -> Trial {
    let (scene, film) = film();
    let lacks = [
        kinds::NOTES,
        kinds::SPEECH,
        kinds::BESIDE_THE_FILM,
        kinds::DRESSED_CLIPS,
        LOOKS,
        &[kinds::ANSWERS],
    ];
    let input = json!({
        "clip": scene.title.name(),
        "at": "1s",
        "point": { "x": 0.0, "y": 0.0 },
    });
    let mut trial = Stage::of(film, input, lacks);
    if let Trial::On(stage) = &mut trial {
        let sight = FakeSight::default();
        sight.faces.will_find(&[([0.4, 0.4], [0.2, 0.2])]);
        let means = ObjectMeans::default().seen_by(sight.means());
        stage.tools.objects = Objects::new(means, &CacheGates::default());
    }
    trial.by_hand([stood_by_hand(&scene)])
}

/// Клип, на который показали в середине кадра. О силуэте и других масках служба не спрашивает, а сам ролик, его замедление и формат ей нужны: где в файле эта точка, зависит от них.
pub(super) fn pick() -> Trial {
    let (scene, film) = film();
    let lacks = [
        kinds::NOTES,
        kinds::SPEECH,
        kinds::BESIDE_THE_FILM,
        kinds::DRESSED_CLIPS,
        LOOKS,
        &[kinds::ANSWERS],
    ];
    let input = json!({
        "clip": scene.clip.name(),
        "at": "1s",
        "points": [{ "at": { "x": 0.0, "y": 0.0 } }],
    });
    let mut trial = Stage::of(film, input, lacks);
    if let Trial::On(stage) = &mut trial {
        let sight = FakeSight::default();
        sight.things.will_find(&[0.3], 0);
        let means = ObjectMeans::default().seen_by(sight.means());
        stage.tools.objects = Objects::new(means, &CacheGates::default());
        stage.tools.models = fake::models_for_masks();
    }
    trial.only_adds("маска новая: поправляют прежнюю, только когда её назовут")
}

/// Под соседний план того же монтажа. Прежняя подгонка на клипе уже есть: читают и её, вместе с ключами на ручке и маской, которой её ограничили.
pub(super) fn matching() -> Trial {
    let (scene, film) = film();
    let correction = EffectKind::from(BuiltInEffect::Correction);
    let clip = scene.clip;
    let known = Knowledge::default();
    let add = EditorCommand::AddClipEffect {
        clip,
        kind: correction,
        placement: EffectPlacement::Last,
    };
    let built = Rehearsal::of(&film, Place::MAIN, [add], &known);
    assert_eq!(built.refused(), [], "монтаж не собрался");
    let film = built.into_document();
    let effects = film.clip(clip).unwrap().effects().instances();
    let effect = effects.last().unwrap().id();
    let dressed = [
        EditorCommand::RenameClipEffect {
            clip,
            effect,
            name: EffectName::new(MATCH_NAME),
        },
        EditorCommand::SetClipKeyframe {
            clip,
            parameter: KeyframeParameter::Effect {
                effect,
                key: Id::new("tint").unwrap(),
            },
            at: seconds(1.0),
            value: KnobValue::Number(20.0),
        },
        EditorCommand::EditClipMask {
            clip,
            edit: MaskEdit::Add {
                owner: MaskOwner::Effect(effect),
                template: MaskTemplate::centered(MaskShape::Ellipse, (300.0, 200.0)),
            },
        },
    ];
    let built = Rehearsal::of(&film, Place::MAIN, dressed, &known);
    assert_eq!(built.refused(), [], "монтаж не собрался");
    let worn = kinds::DRESSED_CLIPS.iter().copied();
    let worn: Vec<_> = worn
        .filter(|kind| !matches!(*kind, "effects" | "tracks/clips/effects"))
        .collect();
    let lacks = [
        kinds::NOTES,
        kinds::SPEECH,
        kinds::BESIDE_THE_FILM,
        &worn,
        LOOKS,
        // Коррекция одна: в папке и общих с другими клипами ручек у неё нет. А маска у неё самая простая, как и у самого клипа.
        &[
            "tracks/clips/effects/animation/link",
            "tracks/clips/effects/animation/repeat",
            "tracks/clips/effects/folder",
            "tracks/clips/effects/masks/animation",
            "tracks/clips/effects/masks/contour",
            "tracks/clips/effects/masks/follow",
            "tracks/clips/effects/masks/object",
            "tracks/clips/effects/masks/poses",
            "tracks/clips/effects/shared",
        ],
        &[kinds::ANSWERS],
    ];
    let input = json!({
        "clip": clip.name(),
        "at": "1s",
        "sample": { "from": "shot", "clip": clip.name(), "at": "3s" },
    });
    let mut trial = Stage::of(built.into_document(), input, lacks);
    if let Trial::On(stage) = &mut trial {
        let means = ObjectMeans::default().measured_by(fake::shots(&fake::prompt_shots()));
        stage.tools.objects = Objects::new(means, &CacheGates::default());
    }
    // Ту же подгонку человек покрутил сам.
    let curve = Curve::new(vec![[0.0, 0.1], [1.0, 0.9]]).unwrap();
    let by_hand = ["red", "green", "blue"].map(|channel| {
        let knob = Id::new(channel).unwrap();
        let edit = EditorCommand::SetClipEffectKnobs {
            clip,
            effect,
            values: [(knob, KnobValue::Curve(curve.clone()))].into(),
        };
        (Place::MAIN, edit)
    });
    trial.by_hand(by_hand)
}
