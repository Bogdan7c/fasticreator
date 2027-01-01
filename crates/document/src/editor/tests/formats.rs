//! Форматы кадра через команды: монтаж общий, место у каждого формата своё.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::{
    editor::{CompoundEdit, FamilyEdit},
    model::{
        clip_style::StyleEdit,
        frame_place::{Fit, PlacePart},
        keyframe::StyleParameter,
        mask::MaskVector,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        pivot::PivotSpot,
        project::{Clip, ClipContent, FrameEdit, LaidArea, LinkPolicy, SafeZone},
        ruler,
        settings::{FrameAspectPreset, FrameSize, SettingsEdit},
        shape::{Shape, ShapeKind},
    },
};
use property::{Id, KnobValue};

const LINKS: LinkPolicy = LinkPolicy::PreserveLinks;

/// Ролик на весь кадр, над ним имя у левого нижнего края.
struct Montage {
    controller: Viewer,
    video: ClipId,
    title: ClipId,
}

impl Montage {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let spec = MediaSourceSpec::new(
            "talk.mp4",
            MediaStreams::only(MediaKind::Video),
            seconds(20.0),
        );
        let spec = spec.with_video_frame_size(FrameSize::new(3840, 2160).unwrap());
        let source = project.add_source(spec).unwrap();
        let track = project.add_track(TrackKind::Video, "");
        let video = ClipSpec::media(
            "talk.mp4",
            source,
            range(0.0, 10.0),
            Time::ZERO,
            Speed::NORMAL,
        );
        let video = project.add_clip(track, video).unwrap();
        let track = project.add_track(TrackKind::Text, "");
        let style = ClipStyle {
            pos_x: -700.0,
            pos_y: 400.0,
            ..ClipStyle::default()
        };
        let title = ClipSpec::text("Name", "Anna", range(0.0, 10.0)).with_style(style);
        let title = project.add_clip(track, title).unwrap();
        Self {
            controller: Viewer::new(project),
            video,
            title,
        }
    }

    /// Тот же монтаж с вертикальным форматом, который сейчас на экране.
    fn vertical() -> (Self, Id) {
        let mut montage = Self::new();
        let format = montage.add(FrameAspectPreset::Portrait);
        montage.wear(Some(format));
        (montage, format)
    }

    fn add(&mut self, preset: FrameAspectPreset) -> Id {
        let edit = FrameEdit::Add {
            size: preset.frame_size(),
            name: String::new(),
        };
        match apply_ok(&mut self.controller, EditorCommand::Frames(edit)) {
            DocumentChange::FormatAdded { format } => format,
            other => panic!("{other:?}"),
        }
    }

    fn wear(&mut self, format: Option<Id>) {
        self.controller.wear_format(format).unwrap();
    }

    fn clip(&self, clip: ClipId) -> &Clip {
        self.controller.document().clip(clip).unwrap()
    }

    fn stored(&self, clip: ClipId) -> &Clip {
        self.controller.confirmed_document().clip(clip).unwrap()
    }

    /// Прямоугольник клипа на экране.
    fn area(&self, clip: ClipId) -> LaidArea {
        ruler::area_on_frame(
            self.controller.document(),
            &[clip],
            seconds(5.0),
            &Knowledge::default(),
        )
        .unwrap()
    }

    fn style(&mut self, clip: ClipId, change: impl FnOnce(&mut ClipStyle)) {
        let mut style = self.clip(clip).style().clone();
        change(&mut style);
        apply_ok(
            &mut self.controller,
            EditorCommand::SetClipStyle { clip, style },
        );
    }

    fn frames(&mut self, edit: FrameEdit) {
        apply_ok(&mut self.controller, EditorCommand::Frames(edit));
    }
}

fn is_near(one: f32, other: f32) -> bool {
    (one - other).abs() < 0.6
}

#[test]
fn footage_fills_the_new_frame_and_a_title_keeps_its_edge() {
    let (mut montage, _) = Montage::vertical();
    let settings = montage.controller.document().settings();
    assert_eq!(settings.frame_size().width(), 1080);
    assert_eq!(settings.material_frame().width(), 1920);

    // 16:9 закрывает 9:16 по высоте.
    let video = montage.area(montage.video);
    assert!(
        is_near(video.size.y, 1920.0) && video.size.x > 1080.0,
        "{video:?}"
    );
    let now = montage.area(montage.title);
    montage.wear(None);
    let was = montage.area(montage.title);
    let gaps = |area: LaidArea, width: f32, height: f32| {
        (
            area.center.x - area.size.x / 2.0 + width / 2.0,
            height / 2.0 - area.center.y - area.size.y / 2.0,
        )
    };
    let (old, new) = (gaps(was, 1920.0, 1080.0), gaps(now, 1080.0, 1920.0));
    assert!(
        is_near(old.0, new.0) && is_near(old.1, new.1),
        "{old:?} {new:?}"
    );
    assert!(is_near(was.size.y, now.size.y), "буквы того же размера");
    // Основной кадр от этого не изменился.
    assert!(
        montage
            .controller
            .confirmed_document()
            .settings()
            .frame_size()
            .width()
            == 1920
    );
}

#[test]
fn a_moved_title_stays_moved_only_in_its_format() {
    let (mut montage, format) = Montage::vertical();
    let title = montage.title;
    let before = montage.stored(title).style().clone();
    montage.style(title, |style| style.pos_y = -300.0);
    assert_eq!(montage.clip(title).style().pos_y, -300.0);
    assert_eq!(
        *montage.stored(title).style(),
        before,
        "основной кадр прежний"
    );
    let own = montage.stored(title).frames().own(format).unwrap();
    assert!(own.has(PlacePart::Position) && !own.has(PlacePart::Size));

    // Другой формат о правке не знает.
    let square = montage.add(FrameAspectPreset::Square);
    montage.wear(Some(square));
    assert!(montage.clip(title).style().pos_y > 0.0);

    // Вернули руками на то же место — своего больше нет.
    montage.wear(Some(format));
    let parts = vec![PlacePart::Position];
    let clips = vec![title];
    montage.frames(FrameEdit::Forget {
        format,
        clips,
        parts,
    });
    let auto = montage.clip(title).style().pos_y;
    montage.style(title, |style| style.pos_y = 10.0);
    montage.style(title, |style| style.pos_y = auto);
    assert!(montage.stored(title).frames().own(format).is_none());
}

/// Опечатку правят один раз, а цвет и громкость у форматов общие.
/// Клип, которого правка не касалась, стоит в другом кадре по памяти. Что бы ни поменяли — сам клип, соседа, за которого он теперь держится, кадр или его
/// края, — разложенное заново обязано совпасть с тем, что на экране.
#[test]
fn a_remembered_layout_is_the_same_as_a_fresh_one() {
    let (mut montage, format) = Montage::vertical();
    let (video, title) = (montage.video, montage.title);
    let is_true_to_the_document = |montage: &Montage, what: &str| {
        let seen = montage.controller.document();
        let knowledge = montage.controller.knowledge().forgetting_layouts();
        let stored = montage.controller.confirmed_document();
        let afresh = stored.seen_from(seen.place(), &knowledge).unwrap();
        assert!(afresh == *seen, "после «{what}» память отстала");
    };
    let opacity = |clip| opacity(clip, 40.0);
    let zone = SafeZone {
        name: "App".to_owned(),
        left: 0.0,
        top: 0.1,
        right: 0.0,
        bottom: 0.3,
    };
    let steps: Vec<(&str, EditorCommand)> = vec![
        ("прозрачность ролика", opacity(video)),
        ("прозрачность титра", opacity(title)),
        (
            "края кадра",
            EditorCommand::Frames(FrameEdit::SetZone {
                format: Some(format),
                zone: Some(zone),
            }),
        ),
        (
            "как встаёт",
            EditorCommand::Frames(FrameEdit::Fit {
                format,
                clips: vec![video],
                fit: Fit::Whole,
            }),
        ),
        (
            "размер кадра",
            EditorCommand::EditProjectSettings {
                edits: vec![SettingsEdit::FrameSize(FrameSize::new(1000, 1000).unwrap())],
            },
        ),
        // До сих пор титр стоял сам по себе, и место его помнили.
        (
            "титр держится за ролик",
            EditorCommand::Family(FamilyEdit::SetParent {
                clip: title,
                parent: Some(video),
                at: seconds(1.0),
            }),
        ),
        ("родителя подвинули", {
            let style = ClipStyle {
                pos_x: 120.0,
                ..ClipStyle::default()
            };
            EditorCommand::SetClipStyle { clip: video, style }
        }),
        (
            "разрез",
            EditorCommand::SplitClips {
                clips: vec![video, title],
                at: seconds(4.0),
                links: LINKS,
            },
        ),
    ];
    for (what, command) in steps {
        apply_ok(&mut montage.controller, command);
        is_true_to_the_document(&montage, what);
    }
    montage.controller.undo().unwrap();
    is_true_to_the_document(&montage, "отмена");
    let square = montage.add(FrameAspectPreset::Square);
    montage.wear(Some(square));
    is_true_to_the_document(&montage, "другой формат");
    montage.wear(Some(format));
    is_true_to_the_document(&montage, "и обратно");
}

#[test]
fn text_and_looks_are_shared() {
    let (mut montage, _) = Montage::vertical();
    let title = montage.title;
    apply_ok(
        &mut montage.controller,
        EditorCommand::EditClipText {
            clip: title,
            edit: crate::model::text::TextEdit::Write("Anna Petrova".to_owned()),
        },
    );
    montage.style(title, |style| style.opacity = 40.0);
    for format in [None, Some(montage.add(FrameAspectPreset::Square))] {
        montage.wear(format);
        assert_eq!(montage.clip(title).style().opacity, 40.0);
        let content = montage.clip(title).content();
        assert!(matches!(content, ClipContent::Text { text } if text == "Anna Petrova"));
    }
}

#[test]
fn hiding_in_one_format_keeps_the_clip_in_the_others() {
    let (mut montage, _) = Montage::vertical();
    let title = montage.title;
    let hide = EditorCommand::SetClipsEnabled {
        clips: vec![title],
        enabled: false,
        links: LINKS,
    };
    apply_ok(&mut montage.controller, hide);
    assert!(!montage.clip(title).enabled() && montage.stored(title).enabled());
}

/// Половинки разрезанного клипа сохраняют и общее место, и своё у формата, вместе с ключами.
#[test]
fn a_split_clip_keeps_its_places_in_every_format() {
    let (mut montage, format) = Montage::vertical();
    let title = montage.title;
    montage.style(title, |style| style.pos_y = -300.0);
    let place = montage.clip(title).style().pos_x;
    montage.wear(None);
    let split = EditorCommand::SplitClips {
        clips: vec![title],
        at: seconds(4.0),
        links: LINKS,
    };
    apply_ok(&mut montage.controller, split);
    let tracks = montage.controller.confirmed_document().tracks().iter();
    let halves: Vec<ClipId> = tracks
        .filter(|track| track.kind() == TrackKind::Text)
        .flat_map(|track| track.clips())
        .map(Clip::id)
        .collect();
    assert_eq!(halves.len(), 2);
    for half in &halves {
        assert_eq!(montage.clip(*half).style().pos_y, 400.0);
    }
    montage.wear(Some(format));
    for half in halves {
        let style = montage.clip(half).style();
        assert_eq!(style.pos_y, -300.0);
        assert!(is_near(style.pos_x, place));
    }
}

/// Разрезать можно и глядя на вертикальный кадр: монтаж общий.
#[test]
fn a_cut_made_in_a_format_is_a_cut_everywhere() {
    let (mut montage, _) = Montage::vertical();
    let before = montage.stored(montage.video).style().clone();
    let split = EditorCommand::SplitClips {
        clips: vec![montage.video],
        at: seconds(4.0),
        links: LINKS,
    };
    apply_ok(&mut montage.controller, split);
    montage.wear(None);
    let tracks = montage.controller.document().tracks().iter();
    let video = tracks.filter(|track| track.kind() == TrackKind::Video);
    let clips: Vec<&Clip> = video.flat_map(|track| track.clips()).collect();
    assert_eq!(clips.len(), 2);
    for clip in clips {
        assert_eq!(*clip.style(), before);
        assert!(clip.frames().is_empty());
    }
}

#[test]
fn a_clip_added_in_a_format_stands_there_as_it_was_put() {
    let (mut montage, format) = Montage::vertical();
    let style = ClipStyle {
        pos_x: 200.0,
        pos_y: -700.0,
        ..ClipStyle::default()
    };
    let shape = Shape::new(ShapeKind::Star);
    let spec = ClipSpec::shape(shape, range(0.0, 4.0)).with_style(style);
    apply_ok(&mut montage.controller, EditorCommand::ConnectClip { spec });
    let find = |montage: &Montage| {
        let tracks = montage.controller.document().tracks().iter();
        let mut clips = tracks.flat_map(|track| track.clips());
        clips.find(|clip| clip.shape().is_some()).unwrap().id()
    };
    let star = find(&montage);
    let style = montage.clip(star).style();
    assert!(
        is_near(style.pos_x, 200.0) && is_near(style.pos_y, -700.0),
        "{style:?}"
    );
    montage.wear(None);
    let area = montage.area(star);
    assert!(
        area.center.y.abs() + area.size.y / 2.0 <= 541.0,
        "видно и в основном: {area:?}"
    );
    montage.wear(Some(format));
    assert!(is_near(montage.clip(star).style().pos_y, -700.0));
}

#[test]
fn a_safe_zone_moves_things_out_of_the_way() {
    let (mut montage, format) = Montage::vertical();
    let zone = SafeZone {
        name: "App".to_owned(),
        left: 0.1,
        top: 0.1,
        right: 0.1,
        bottom: 0.35,
    };
    let zone = Some(zone);
    montage.frames(FrameEdit::SetZone {
        format: Some(format),
        zone,
    });
    let area = montage.area(montage.title);
    let bottom = area.center.y + area.size.y / 2.0;
    assert!(bottom <= 960.0 - 0.35 * 1920.0 + 0.6, "{area:?}");
    assert!(
        area.center.x - area.size.x / 2.0 >= -540.0 + 107.4,
        "{area:?}"
    );
    // Съёмка закрывает и то, что под надписями площадки.
    assert!(is_near(montage.area(montage.video).size.y, 1920.0));
}

#[test]
fn a_clip_can_be_whole_or_hold_a_corner() {
    let (mut montage, format) = Montage::vertical();
    let (video, title) = (montage.video, montage.title);
    let fit = |clip, fit| FrameEdit::Fit {
        format,
        clips: vec![clip],
        fit,
    };
    montage.frames(fit(video, Fit::Whole));
    let area = montage.area(video);
    assert!(is_near(area.size.x, 1080.0) && area.size.y < 1080.0);

    let corner = PivotSpot::restored([1, -1]).unwrap();
    montage.style(title, |style| style.pos_y = 0.0);
    montage.frames(fit(title, Fit::Hold(corner)));
    let area = montage.area(title);
    assert!(area.center.x > 0.0 && area.center.y < -700.0, "{area:?}");
}

/// Плашка, её текст и подпись под ним едут вместе.
#[test]
fn a_bundle_moves_as_one() {
    let mut montage = Montage::new();
    let title = montage.title;
    let style = ClipStyle {
        pos_x: -700.0,
        pos_y: 400.0,
        ..ClipStyle::default()
    };
    let plate = Shape::new(ShapeKind::Rectangle);
    let spec = ClipSpec::shape(plate, range(0.0, 10.0)).with_style(style);
    apply_ok(&mut montage.controller, EditorCommand::ConnectClip { spec });
    let clips = montage.controller.document().tracks().iter();
    let mut clips = clips.flat_map(|track| track.clips());
    let plate = clips.find(|clip| clip.shape().is_some()).unwrap().id();
    let belong = EditorCommand::Family(crate::editor::FamilyEdit::SetParent {
        clip: title,
        parent: Some(plate),
        at: Time::ZERO,
    });
    apply_ok(&mut montage.controller, belong);
    let apart = |montage: &Montage| {
        let (one, other) = (montage.area(title).center, montage.area(plate).center);
        one.minus(other)
    };
    let was = apart(&montage);
    let format = montage.add(FrameAspectPreset::Portrait);
    montage.wear(Some(format));
    let growth = montage.clip(plate).style().scale / 100.0;
    let now = apart(&montage);
    assert!(is_near(now.x, was.x * growth) && is_near(now.y, was.y * growth));

    // Ребёнок едет за плашкой и там, где её увели только в этом формате.
    montage.style(plate, |style| style.pos_y -= 500.0);
    let moved = apart(&montage);
    assert!(is_near(moved.y, now.y), "{moved:?} {now:?}");
}

#[test]
fn undo_returns_to_the_format_of_the_edit() {
    let (mut montage, format) = Montage::vertical();
    let title = montage.title;
    montage.style(title, |style| style.pos_y = -300.0);
    montage.wear(None);
    montage.controller.undo().unwrap();
    assert_eq!(montage.controller.document().place().format, Some(format));
    assert!(montage.stored(title).frames().is_empty());
    montage.controller.undo().unwrap();
    assert!(montage.controller.document().formats().is_empty());
    assert_eq!(montage.controller.document().place().format, None);
}

/// Размер меняют у того кадра, который на экране.
#[test]
fn project_size_belongs_to_the_shown_format() {
    let (mut montage, format) = Montage::vertical();
    let size = FrameSize::new(1080, 1350).unwrap();
    let edits = vec![SettingsEdit::FrameSize(size)];
    apply_ok(
        &mut montage.controller,
        EditorCommand::EditProjectSettings { edits },
    );
    let stored = montage.controller.confirmed_document();
    assert_eq!(stored.settings().frame_size().width(), 1920);
    assert_eq!(stored.settings().material_frame().width(), 1920);
    assert_eq!(stored.formats().get(format).unwrap().size(), size);
}

fn opacity(clip: ClipId, percent: f64) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, percent)],
    }
}

/// Несколько правок одним шагом не раскладывают кадр ещё раз: чужое место в основном кадре остаётся на месте.
#[test]
fn a_group_changes_only_what_it_names() {
    let single = |clip| EditorCommand::Group(vec![opacity(clip, 50.0)]);
    let nested = |clip| EditorCommand::Group(vec![single(clip), opacity(clip, 40.0)]);
    let groups: [&dyn Fn(ClipId) -> EditorCommand; 2] = [&single, &nested];
    for group in groups {
        let (mut montage, _) = Montage::vertical();
        let (video, title) = (montage.video, montage.title);
        let (film, name) = (montage.stored(video).clone(), montage.stored(title).clone());
        apply_ok(&mut montage.controller, group(title));
        assert_eq!(*montage.stored(video), film);
        let now = montage.stored(title);
        assert!(now.style().opacity < 100.0 && now.frames().is_empty());
        let place = |clip: &Clip| (clip.style().pos_x, clip.style().pos_y, clip.style().scale);
        assert_eq!(place(now), place(&name));
    }
}

/// Группа — это её части подряд, какими бы разными они ни были: одни правят кадр на экране, другие сам список форматов
/// или содержимое графики.
#[test]
fn a_group_does_what_its_parts_do_in_turn() {
    let (mut together, format) = Montage::vertical();
    let (video, title) = (together.video, together.title);
    // Точно такой же проект со своим счётчиком: у обоих номера идут одинаково.
    let (mut apart, _) = Montage::vertical();
    let parts = vec![
        opacity(video, 70.0),
        EditorCommand::Frames(FrameEdit::Fit {
            format,
            clips: vec![title],
            fit: Fit::Hold(PivotSpot::RIGHT),
        }),
        EditorCommand::EditClipStyle {
            clip: video,
            edits: vec![StyleEdit::Number(StyleParameter::PositionY, 80.0)],
        },
        EditorCommand::Compound(CompoundEdit::Fold {
            clips: vec![title],
            links: LINKS,
            center: None,
        }),
    ];
    for part in parts.clone() {
        apply_ok(&mut apart.controller, part);
    }
    apply_ok(&mut together.controller, EditorCommand::Group(parts));
    let (one, other) = (&together.controller, &apart.controller);
    assert_eq!(one.confirmed_document(), other.confirmed_document());
    let own = together.stored(video).frames().own(format);
    assert!(own.is_some_and(|own| own.has(PlacePart::Position)));
}

/// Сложенное в графику в вертикальном кадре складывается в основном: внутри живёт его размер.
#[test]
fn folding_happens_in_the_main_frame() {
    let (mut montage, _) = Montage::vertical();
    let title = montage.title;
    let fold = CompoundEdit::Fold {
        clips: vec![title],
        links: LINKS,
        center: None,
    };
    apply_ok(&mut montage.controller, EditorCommand::Compound(fold));
    let document = montage.controller.confirmed_document();
    let mut clips = document.tracks().iter().flat_map(|track| track.clips());
    let graphic = clips.find(|clip| clip.compound().is_some()).unwrap().id();
    let area = montage.area(graphic);
    assert!(
        area.center.y > 700.0,
        "графика тоже держится за низ: {area:?}"
    );
}

#[test]
fn keys_and_paths_move_to_the_new_frame() {
    let mut montage = Montage::new();
    let title = montage.title;
    for (at, y) in [(0.0, 400.0), (2.0, 300.0)] {
        let command = EditorCommand::SetClipKeyframe {
            clip: title,
            parameter: crate::model::keyframe::KeyframeParameter::Position,
            at: seconds(at),
            value: KnobValue::Vector2([-700.0, y]),
        };
        apply_ok(&mut montage.controller, command);
    }
    let format = montage.add(FrameAspectPreset::Portrait);
    montage.wear(Some(format));
    let at = |montage: &Montage, time: f64| {
        let style = montage.clip(title).evaluated_style_at(seconds(time));
        MaskVector::new(style.pos_x, style.pos_y)
    };
    let (start, end) = (at(&montage, 0.0), at(&montage, 2.0));
    assert!(
        is_near(start.y - end.y, 100.0) && start.y > 700.0,
        "{start:?} {end:?}"
    );
    let style = montage.clip(title).style();
    assert_eq!(StyleParameter::Scale.read(style), 100.0);
}

/// Правка у формата не должна тянуть за собой общее, даже если менялось и то и другое.
#[test]
fn one_command_can_change_both_the_place_and_the_look() {
    let (mut montage, _) = Montage::vertical();
    let title = montage.title;
    montage.style(title, |style| {
        style.pos_x = 0.0;
        style.opacity = 50.0;
    });
    let stored = montage.stored(title).style();
    assert_eq!((stored.pos_x, stored.opacity), (-700.0, 50.0));
}

/// Длинное слово в узком кадре ужимается, а не рвётся посередине.
#[test]
fn a_long_word_stays_whole() {
    let mut montage = Montage::new();
    let title = montage.title;
    let write = crate::model::text::TextEdit::Write("CLOUDS".to_owned());
    apply_ok(
        &mut montage.controller,
        EditorCommand::EditClipText {
            clip: title,
            edit: write,
        },
    );
    let size = [(crate::model::text::TextParameter::Size, 400.0)];
    apply_ok(
        &mut montage.controller,
        EditorCommand::EditClipText {
            clip: title,
            edit: crate::model::text::TextEdit::Values(size.to_vec()),
        },
    );
    montage.style(title, |style| (style.pos_x, style.pos_y) = (0.0, 0.0));
    let was = montage.area(title);
    let format = montage.add(FrameAspectPreset::Portrait);
    montage.wear(Some(format));
    let now = montage.area(title);
    let shape = |area: LaidArea| area.size.x / area.size.y;
    assert!((shape(was) - shape(now)).abs() < 0.1, "{was:?} {now:?}");
    assert!(now.size.x <= 1080.0);
    assert!(montage.clip(title).frames().is_empty(), "это не правка");
}
