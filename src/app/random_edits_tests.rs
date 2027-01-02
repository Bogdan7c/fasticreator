//! Случайный монтаж мышью и клавишами: что бы человек ни делал, проект остаётся целым.
//!
//! Последовательность задаёт номер, поэтому найденная ошибка повторяется. Больше прогонов:
//! `FASTICREATOR_RANDOM_EDITS=200 cargo test random_edits`.

#[path = "random_charts_tests.rs"]
mod charts;
#[path = "random_drawings_tests.rs"]
mod drawings;
#[path = "random_formats_tests.rs"]
mod formats;
#[path = "random_groups_tests.rs"]
mod groups;
#[path = "random_looks_tests.rs"]
mod looks;
#[path = "random_motions_tests.rs"]
mod motions;
#[path = "random_numbers_tests.rs"]
mod numbers;
#[path = "random_outside_tests.rs"]
mod outside;
#[path = "random_particles_tests.rs"]
mod particles;
#[path = "random_physics_tests.rs"]
mod physics;
#[path = "random_shapes_tests.rs"]
mod shapes;
#[path = "random_speech_tests.rs"]
mod speech;
#[path = "random_titles_tests.rs"]
mod titles;

use super::EditorApp;
use super::editing_tests::{Window, seconds};
use super::named_changes_tests::misnamed;
use crate::editor::speed_edit::{GripShift, RampSide, SpeedGrip, dragged_curve};
use crate::editor::volume_edit::{
    VolumeGrip, VolumeShift, commands_for_line, dragged_line, with_point_at, without_point,
};
use crate::editor::{EditorAction, EditorCommand};
use crate::engine::automation::{Hearing, SoundAutomation};
use crate::engine::build_timeline;
use crate::engine::plan::PlaybackPlan;
use crate::engine::shelves::Shelves;
use crate::model::creative::{EffectInstance, EffectKind};
use crate::model::effects::BuiltInEffect;
use crate::model::ids::ClipId;
use crate::model::keyframe::{
    Bend, Curve, CurveHandle, Easing, KeyframeParameter, OtherWhisker, RepeatWay, Spring,
    StyleParameter, TimeShift, Whisker,
};
use crate::model::lut::LutSettings;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::motion::Edge;
use crate::model::motion_blur::{ClipBlur, ShutterAngle};
use crate::model::project::{
    Clip, ClipEdge, ClipEnds, ClipFades, ClipPace, EndLengths, EndMarks, Material, MotionEdit,
    OtherTakes, PathEdit, PlaceAxes, Project, SequenceId, SourceEdit, Speed, TakePlace, Track,
    TrackEffectChange, TrackKind, TrackState,
};
use crate::model::settings::{FrameRate, SettingsEdit};
use crate::model::sound_care::{Ducking, RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::{Balance, Volume};
use crate::model::source_color::SourceColor;
use crate::model::speed_curve::{Focus, SpeedCurve, SpeedPreset};
use crate::model::time::{Time, TimeRange};
use crate::model::{
    mask::{
        Contour, ContourEdit, ContourPoint, MaskAnchor, MaskOwner, MaskParameter, MaskSettings,
        MaskShape, MaskTemplate, MaskVector,
    },
    project::MaskEdit,
};
use crate::project_file::{AtomicProjectWriter, load_document, save_document};
use crate::state::timeline::TimelineTool;
use crate::test_support::{TempDir, lut_named};
use crate::ui::editor_request::{EditPoint, EditorActionRequest, RangeEdit};
use crate::workspace::{OccupiedChoice, OccupiedSettings};
use color::{LutInput, Profile};
use egui::{Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::kittest::Queryable as _;
use numbers::Numbered;
use property::KnobKind;
use std::collections::HashSet;

const DEFAULT_RUNS: u64 = 6;
const STEPS: usize = 45;

/// Простой повторяемый генератор: качества случайности тесту хватает, а зависимости нет.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn of(number: u64) -> Self {
        Self(number)
    }

    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll(1000) as f32 / 999.0
    }

    pub(super) fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.roll(items.len())]
    }
}

/// Сколько случайных жизней идёт разом. Не настройка: это доля машины, которую проверка берёт себе рядом с соседними.
const SIDE_BY_SIDE: usize = 4;

/// Делает своё с каждым по нескольку разом и отдаёт итоги в прежнем порядке: случайные жизни друг от друга не зависят.
pub(super) fn side_by_side<T: Send, R: Send>(
    items: Vec<T>,
    work: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let total = items.len();
    let waiting = std::sync::Mutex::new(items.into_iter().enumerate());
    let done = std::sync::Mutex::new(Vec::with_capacity(total));
    std::thread::scope(|scope| {
        for _ in 0..SIDE_BY_SIDE.min(total) {
            scope.spawn(|| {
                loop {
                    let next = waiting.lock().unwrap().next();
                    let Some((number, item)) = next else {
                        return;
                    };
                    let result = work(item);
                    done.lock().unwrap().push((number, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(number, _)| *number);
    done.into_iter().map(|(_, result)| result).collect()
}

fn chips(window: &Window) -> Vec<Rect> {
    window
        .harness
        .get_all_by(|node| {
            let name = node.label().unwrap_or_default();
            name.contains("talk.mp4") || name.contains("Compound ")
        })
        .map(|node| node.rect())
        // Имя есть и в библиотеке, и в инспекторе: они в верхней половине окна. Имя в пути ниже
        // любой плашки.
        .filter(|rect| rect.top() > 440.0 && rect.width() > 2.0 && rect.height() > 22.0)
        .collect()
}

/// Ведёт мышь из `from` по точкам `path`, не отпуская кнопку до последней.
pub(super) fn drag(window: &mut Window, from: Pos2, path: &[Pos2], modifiers: Modifiers) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    };
    window
        .harness
        .event(egui::Event::ModifiersChanged(modifiers));
    window.harness.event(egui::Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(button(from, true));
    window.harness.step();
    let stops = [&[from][..], path].concat();
    for leg in stops.windows(2) {
        let parts = (1..4).map(|part| leg[0] + (leg[1] - leg[0]) * (part as f32 / 4.0));
        // Последняя точка не считается, а берётся: посчитанная уходит от места нажатия на миллионную долю точки, и рука
        // на самом деле не вернулась бы.
        for at in parts.chain([leg[1]]) {
            window.harness.event(egui::Event::PointerMoved(at));
            window.harness.step();
        }
    }
    let last = *stops.last().expect("путь мыши не пуст");
    window.harness.event(button(last, false));
    window
        .harness
        .event(egui::Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

/// Чем кончается перенос напрямую. Сам перенос отменён, а вид остался прежним — иначе `None`.
fn tried_drag(window: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) -> Option<Numbered> {
    let (before, shown) = (window.app().document().clone(), chips(window));
    let result = Numbered::result_of(window, |window| drag(window, from, &[to], modifiers));
    if *window.app().document() != before {
        window.app().controller.undo().expect("перенос отменяется");
        window.settle();
        assert!(*window.app().document() == before, "отмена переноса");
    }
    (chips(window) == shown).then_some(result)
}

/// Что изменилось в монтаже: сообщение о поломке.
fn differences(before: &Project, after: &Project) -> Vec<String> {
    let lines = |document: &Project| {
        let clips = document.tracks().iter().flat_map(|track| {
            let name = track.name();
            let line = move |(place, clip)| format!("{name}[{place}] {clip:?}");
            track.clips().iter().enumerate().map(line)
        });
        let transitions = document
            .transitions()
            .iter()
            .map(|item| format!("{item:?}"));
        clips.chain(transitions).collect::<Vec<_>>()
    };
    let (before, after) = (lines(before), lines(after));
    let gone = before.iter().filter(|line| !after.contains(line));
    let come = after.iter().filter(|line| !before.contains(line));
    gone.map(|line| format!("- {line}"))
        .chain(come.map(|line| format!("+ {line}")))
        .collect()
}

/// Чего ждать от монтажа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Montage {
    /// Связь включена всегда: картинка и её звук стоят одинаково.
    Paired,
    /// То же, но клипы ещё сворачивают в составные, правят их внутри и разворачивают.
    Nested,
    /// То же, а у составных ещё и несколько видов: правки идут то в основе, то в одном из них.
    Dressed,
    /// Связь снимают и ставят, меняют частоту кадров, добавляют титры и ключевые кадры.
    Free,
}

/// Ключ на первой ручке эффекта; сам эффект, размытие или таблица цвета, появляется при первом
/// обращении.
fn animate_effect(window: &mut Window, dice: &mut Dice, clip: ClipId) -> String {
    let existing = |window: &mut Window| {
        let effects = window.app().document().clip(clip)?.effects();
        let effect = effects.instances().first()?;
        Some((effect.id(), effect.kind().knobs().first()?.id()))
    };
    if existing(window).is_none() {
        let kind = if dice.roll(2) == 0 {
            EffectKind::from(BuiltInEffect::GaussianBlur)
        } else {
            let input = dice.pick(&[LutInput::Screen, LutInput::Log(Profile::LogC4)]);
            EffectKind::Lut(LutSettings::new(lut_named("look"), input))
        };
        window.app().add_effect_to_selection(kind);
    }
    // На звуковой клип картинка не ложится, на закрытый не ложится ничего.
    if let Some((effect, key)) = existing(window) {
        let key = EditorCommand::SetClipKeyframe {
            clip,
            parameter: KeyframeParameter::Effect { effect, key },
            at: seconds(f64::from(dice.between(0.0, 3.0))),
            value: dice.between(0.0, 200.0).into(),
        };
        let action = EditorAction::Command(key);
        window.app().apply_actions(vec![action]);
    }
    window.settle();
    "effect key".to_owned()
}

/// Случайная правка масок клипа: новая фигура, форма, точка, ключ, привязка, удаление.
fn edit_mask(window: &mut Window, dice: &mut Dice, clip: ClipId) -> String {
    let corner = |dice: &mut Dice| {
        let place = MaskVector::new(dice.between(-400.0, 400.0), dice.between(-400.0, 400.0));
        ContourPoint::corner(place)
    };
    let points = |dice: &mut Dice, count| (0..count).map(|_| corner(dice)).collect();
    let known = window.app().document().clip(clip).cloned();
    let Some(known) = known.filter(|clip| clip.accepts_masks()) else {
        return "no picture to mask".to_owned();
    };
    let masks: Vec<_> = known.all_masks().map(|(_, mask)| mask.clone()).collect();
    let at = seconds(f64::from(dice.between(0.0, 3.0)));
    let edit = if masks.is_empty() || dice.roll(4) == 0 {
        let contour = Contour::new(points(dice, 4)).unwrap();
        let simple = |shape| MaskTemplate::centered(shape, (1920.0, 1080.0));
        let effects = known.effects().instances().iter();
        let mut owners = vec![MaskOwner::Clip];
        owners.extend(effects.map(|effect| MaskOwner::Effect(effect.id())));
        MaskEdit::Add {
            owner: dice.pick(&owners),
            template: match dice.roll(4) {
                0 => simple(MaskShape::Ellipse),
                1 => simple(MaskShape::Line),
                _ => MaskTemplate::drawn(&contour),
            },
        }
    } else {
        let chosen = &masks[dice.roll(masks.len())];
        let mask = chosen.id();
        let count = chosen.contour().points().len();
        match dice.roll(6) {
            0 => MaskEdit::Remove { mask },
            1 => MaskEdit::Settings {
                mask,
                settings: MaskSettings {
                    anchor: dice.pick(&[MaskAnchor::Clip, MaskAnchor::Frame]),
                    ..chosen.settings()
                },
                seen_at: at,
            },
            2 if count > 0 => MaskEdit::Points {
                mask,
                edit: dice.pick(&[
                    ContourEdit::Insert {
                        side: 1,
                        share: 0.4,
                    },
                    ContourEdit::Remove { index: 0 },
                ]),
            },
            3 | 4 if count > 0 => MaskEdit::Shape {
                mask,
                key: Some(at),
                contour: Contour::new(points(dice, count)).unwrap(),
            },
            _ => {
                let parameter = dice.pick(&[MaskParameter::PositionX, MaskParameter::Feather]);
                let command = EditorCommand::SetClipKeyframe {
                    clip,
                    parameter: KeyframeParameter::Mask { mask, parameter },
                    at,
                    value: dice.between(0.0, 300.0).into(),
                };
                let told = format!("{command:?}");
                let action = EditorAction::Command(command);
                window.app().apply_actions(vec![action]);
                window.settle();
                return told;
            }
        }
    };
    let told = format!("{edit:?}");
    let action = EditorAction::Command(EditorCommand::EditClipMask { clip, edit });
    window.app().apply_actions(vec![action]);
    window.settle();
    told
}

/// Путь по кадру и точка вращения. Отказ — тоже исход: у клипа может не быть ни точек, ни пути.
fn edit_path(dice: &mut Dice, clip: ClipId) -> EditorCommand {
    let place =
        |dice: &mut Dice| MaskVector::new(dice.between(-900.0, 900.0), dice.between(-500.0, 500.0));
    let at = seconds(dice.roll(4) as f64);
    let bend = dice.pick(&[Bend::Smooth, Bend::Corner]);
    match dice.roll(9) {
        0 => EditorCommand::SetClipPivot {
            clip,
            pivot: place(dice),
            seen_at: at,
        },
        1 => EditorCommand::SetClipPlaceAxes {
            clip,
            axes: dice.pick(&[PlaceAxes::Apart, PlaceAxes::Together]),
        },
        2 => {
            let edit = dice.pick(&[PathEdit::EvenOut, PathEdit::Mark { at }]);
            EditorCommand::EditClipPath { clip, edit }
        }
        3 => {
            let edit = PathEdit::Bend { at, bend };
            EditorCommand::EditClipPath { clip, edit }
        }
        4 => {
            let edit = PathEdit::Pull {
                at,
                side: dice.pick(&Whisker::BOTH),
                tip: place(dice),
                other: dice.pick(&[OtherWhisker::Follows, OtherWhisker::Stays]),
            };
            EditorCommand::EditClipPath { clip, edit }
        }
        _ => EditorCommand::SetClipPathPoint {
            clip,
            at,
            place: place(dice),
            bend,
        },
    }
}

/// Правки, после которых пары и сетка кадров уже не обязаны сохраняться.
fn free_step(window: &mut Window, dice: &mut Dice) -> String {
    use EditorActionRequest as Action;
    if dice.roll(6) == 0 {
        return formats::edit_formats(window, dice);
    }
    // Звук, который ведут рукой, затирает только чужой звук: пары после этого стоят по-разному, и
    // место этому режиму только здесь.
    if dice.roll(12) == 0 {
        let clip = dice.pick(&OccupiedChoice::ALL);
        let settings = OccupiedSettings {
            clip,
            ..Default::default()
        };
        window.app().change_settings(|own| own.occupied = settings);
        return format!("occupied {clip:?}");
    }
    let chosen = window.app().state.selection().clips().first().copied();
    let command = match (dice.roll(66), chosen) {
        (0, _) => {
            window.app().state.timeline.toggle_linked_tracks();
            return "links".to_owned();
        }
        (1, _) => {
            window.app().create_title();
            window.settle();
            return "title".to_owned();
        }
        (2, _) => {
            let (frames, seconds) = dice.pick(&[(24_000, 1001), (25, 1), (30, 1), (60, 1)]);
            let rate = FrameRate::new(frames, seconds).unwrap();
            let edits = vec![SettingsEdit::FrameRate(rate)];
            EditorCommand::EditProjectSettings { edits }
        }
        (3 | 4, Some(clip)) => EditorCommand::SetClipKeyframe {
            clip,
            parameter: dice.pick(&[StyleParameter::Scale.into(), StyleParameter::Opacity.into()]),
            at: seconds(f64::from(dice.between(0.0, 3.0))),
            value: dice.between(10.0, 100.0).into(),
        },
        (9, Some(clip)) => return animate_effect(window, dice, clip),
        (11..=13, Some(clip)) => return edit_mask(window, dice, clip),
        (18..=21, Some(clip)) => edit_path(dice, clip),
        (22..=25, Some(clip)) => motions::edit_motion(window.app(), dice, clip),
        (26, Some(clip)) => EditorCommand::SetClipEnds {
            clip,
            ends: dice.pick(&[
                ClipEnds::ByKind,
                ClipEnds::Loose,
                ClipEnds::Kept(EndMarks::Auto),
                ClipEnds::Kept(EndMarks::Placed(EndLengths {
                    entrance: seconds(0.7),
                    exit: seconds(1.3),
                })),
            ]),
        },
        (37, Some(clip)) => EditorCommand::SetClipsBlur {
            clips: vec![clip],
            blur: dice.pick(&[
                ClipBlur::ByProject,
                ClipBlur::Off,
                ClipBlur::Own(ShutterAngle::new(300)),
            ]),
        },
        (27 | 28, Some(clip)) => shift_keys(window, dice, clip),
        (29 | 30, Some(clip)) => EditorCommand::RepeatClipKeyframes {
            clip,
            parameter: dice.pick(&[
                StyleParameter::Scale.into(),
                StyleParameter::Opacity.into(),
                KeyframeParameter::Position,
            ]),
            way: dice.pick(&[None, Some(RepeatWay::Again), Some(RepeatWay::BackAndForth)]),
        },
        (35 | 36, Some(clip)) => motions::record_hand(window.app(), dice, clip),
        (31..=34, Some(clip)) => motions::edit_lead(window.app(), dice, clip),
        (60.., _) => return physics::edit_physics(window, dice),
        (54.., _) => return particles::edit_particles(window, dice),
        (48.., _) => return drawings::edit_drawing(window, dice),
        (42.., _) => return groups::edit_family(window, dice),
        (38.., _) => return shapes::edit_shape(window, dice),
        (14.., _) => return titles::edit_title(window, dice),
        (10, Some(clip)) => {
            let found = window.app().document().clip(clip).and_then(|clip| {
                let parameter = clip.animated_parameters().first().copied()?;
                let key = clip.keyframe_track(parameter)?.keys().first()?.at;
                Some((parameter, key))
            });
            let Some((parameter, at)) = found else {
                return "no keys to ease".to_owned();
            };
            let handle = |dice: &mut Dice| {
                CurveHandle::new(dice.between(0.0, 1.0), dice.between(-0.5, 1.5)).unwrap()
            };
            let curve = Curve {
                start: handle(dice),
                finish: handle(dice),
            };
            EditorCommand::SetClipKeyframeEasing {
                clip,
                parameter,
                at,
                easing: dice.pick(&[
                    Easing::Hold,
                    Easing::Curve(curve),
                    Easing::Spring(Spring::USUAL),
                ]),
            }
        }
        (5, Some(clip)) => EditorCommand::SetClipFades {
            clip,
            fades: ClipFades::new(
                seconds(f64::from(dice.between(0.0, 4.0))),
                seconds(f64::from(dice.between(0.0, 4.0))),
            ),
        },
        _ => {
            let request = dice.pick(&[Action::DetachAudio, Action::LinkSelection]);
            return invoke(window, request);
        }
    };
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}

/// Двигает разом все ключи клипа: и в пределах, и за край, где документ обязан отказать целиком.
fn shift_keys(window: &mut Window, dice: &mut Dice, clip: ClipId) -> EditorCommand {
    let found = window.app().document().clip(clip).unwrap();
    let tracks = found.animated_parameters().into_iter().map(|parameter| {
        let keys = found.keyframe_track(parameter).unwrap().keys();
        (parameter, keys)
    });
    let keys = tracks.flat_map(|(one, keys)| keys.into_iter().map(move |key| (one, key.at)));
    let (from, to) = (dice.between(0.0, 1.0), dice.between(0.0, 1.0));
    EditorCommand::MoveClipKeyframes {
        clip,
        keys: keys.collect(),
        by: TimeShift::between(seconds(f64::from(from)), seconds(f64::from(to))),
    }
}

/// Свернуть, развернуть, войти, выйти, отделить копию или поставить ещё одну.
fn compound_step(window: &mut Window, dice: &mut Dice) -> String {
    use EditorActionRequest as Action;
    if dice.roll(6) == 0 {
        return formats::edit_formats(window, dice);
    }
    if dice.roll(4) == 0 {
        return charts::edit_chart(window, dice);
    }
    match dice.roll(5) {
        0 => return drawings::edit_drawing(window, dice),
        1 | 2 => return outside::edit_outside(window, dice),
        _ => {}
    }
    if dice.roll(4) == 0 {
        let compounds = window.app().document().compounds();
        let ids: Vec<_> = compounds.iter().map(|compound| compound.id()).collect();
        if !ids.is_empty() {
            let chosen = dice.pick(&ids);
            let edit = dice.pick(&[SourceEdit::Insert, SourceEdit::Append, SourceEdit::Connect]);
            let place = Material::Compound(chosen);
            window.app().place_material(place, edit);
            window.settle();
            return format!("place {chosen:?} {edit:?}");
        }
    }
    let request = dice.pick(&[
        Action::CompoundSelection,
        Action::CompoundSelection,
        Action::OpenCompound,
        Action::OpenCompound,
        Action::CloseCompound,
        Action::BreakApartCompound,
        Action::MakeCompoundIndependent,
    ]);
    invoke(window, request)
}

fn invoke(window: &mut Window, request: EditorActionRequest) -> String {
    let context = window.harness.ctx.clone();
    window.app().invoke_editor_action(request, &context);
    window.settle();
    format!("{request:?}")
}

/// Пары клипов, которые легли друг на друга после переноса клипов `moved`.
///
/// Подрезка края соседа ещё может закрыть, поэтому шаг, поменявший длину, не считается. Звук соседей
/// главной дорожки заходит друг на друга нарочно.
fn newly_covered(before: &Project, after: &Project, moved: &[ClipId]) -> Vec<(ClipId, ClipId)> {
    let is_moved = |clip: &ClipId| moved.contains(clip);
    let lengths = |project: &Project| -> std::collections::BTreeMap<ClipId, Time> {
        let clips = project.tracks().iter().flat_map(Track::clips);
        clips.map(|clip| (clip.id(), clip.duration())).collect()
    };
    let is_trimmed = lengths(before)
        .iter()
        .any(|(clip, length)| after.clip(*clip).is_some_and(|it| it.duration() != *length));
    if is_trimmed {
        return Vec::new();
    }
    let belongs_to_main = |clip: ClipId| {
        let mut partners = after.linked_partners(clip).into_iter();
        partners.any(|it| after.track_of_clip(it).map(Track::id) == after.main_track())
    };
    let place = |clip: ClipId| {
        let known = |project: &Project| {
            Some((
                project.track_of_clip(clip)?.id(),
                project.clip(clip)?.start(),
            ))
        };
        (known(before), known(after))
    };
    let mut hidden = Vec::new();
    for track in after.tracks() {
        for (index, first) in track.clips().iter().enumerate() {
            for second in &track.clips()[index + 1..] {
                let pair = [first.id(), second.id()];
                // Клип, который остался на месте, за чужие старые нахлёсты не отвечает.
                let has_come = pair.iter().any(|clip| {
                    let (was, now) = place(*clip);
                    is_moved(clip) && was != now
                });
                let is_sound = track.kind() == TrackKind::Audio;
                let on_purpose = is_sound && pair.into_iter().all(belongs_to_main);
                if has_come && !on_purpose && first.timeline().intersects(second.timeline()) {
                    hidden.push((first.id(), second.id()));
                }
            }
        }
    }
    hidden
}

/// Делает один случайный шаг и называет его словами.
fn random_step(window: &mut Window, dice: &mut Dice) -> String {
    use EditorActionRequest as Action;
    let shown = chips(window);
    let action = if shown.is_empty() { 9 } else { dice.roll(18) };
    match action {
        // Тянем клип за тело или за край куда угодно.
        0..=4 => {
            let chip = dice.pick(&shown);
            let grip = match dice.roll(4) {
                0 => chip.left() + 2.0,
                1 => chip.right() - 2.0,
                _ => dice.between(chip.left() + 1.0, chip.right() - 1.0),
            };
            // По середине звука идёт линия громкости, и там всё решает начало движения. Сам
            // клип берут за название.
            let by_title = dice.roll(2) == 0;
            let height = if by_title {
                chip.top() + 8.0
            } else {
                chip.center().y
            };
            let from = Pos2::new(grip, height);
            let to = from + egui::vec2(dice.between(-350.0, 350.0), dice.between(-110.0, 110.0));
            let modifiers = dice.pick(&[Modifiers::NONE, Modifiers::NONE, Modifiers::ALT]);
            // У краёв панели таймлайн прокручивается сам, и та же точка — уже другое место.
            let calm = Rect::from_x_y_ranges(200.0..=880.0, 522.0..=730.0);
            if dice.roll(4) == 0 && calm.contains(from) && calm.contains(to) {
                // Увели и вернули, не отпуская: итог зависит только от того, где мышь сейчас.
                let before = window.app().document().clone();
                drag(window, from, &[to, from], modifiers);
                assert!(
                    *window.app().document() == before,
                    "увели и вернули: {from:?} -> {to:?} {modifiers:?}\n{}",
                    differences(&before, window.app().document()).join("\n"),
                );
                return format!("drag {from:?} -> {to:?} -> back {modifiers:?}");
            }
            let aside = from + egui::vec2(dice.between(-350.0, 350.0), dice.between(-110.0, 110.0));
            let compared = by_title
                && dice.roll(2) == 0
                && [from, to, aside].iter().all(|at| calm.contains(*at));
            if compared && let Some(direct) = tried_drag(window, from, to, modifiers) {
                // Та же точка другой дорогой: проект обязан получиться тем же.
                let roundabout = Numbered::result_of(window, |window| {
                    drag(window, from, &[aside, to], modifiers);
                });
                assert!(
                    roundabout.is_like(&direct),
                    "дорога изменила итог: {from:?} -> {aside:?} -> {to:?} {modifiers:?}\n{}",
                    differences(direct.document(), roundabout.document()).join("\n"),
                );
                return format!("drag {from:?} -> {aside:?} -> {to:?} {modifiers:?}");
            }
            let before = window.app().document().clone();
            drag(window, from, &[to], modifiers);
            let app = window.app();
            let mut hidden = newly_covered(&before, app.document(), app.state.selection().clips());
            if app.state.timeline.tool == TimelineTool::Trim {
                // Точная подрезка двигает клип между соседями. Лежал внахлёст до неё — так и едет: запертый на
                // месте, он уже не выбрался бы.
                hidden.retain(|(first, second)| {
                    let spans = [first, second].map(|clip| before.clip(*clip).map(Clip::timeline));
                    !matches!(spans, [Some(first), Some(second)] if first.intersects(second))
                });
            }
            assert!(
                hidden.is_empty(),
                "перенос спрятал клипы {hidden:?}: {from:?} -> {to:?} {modifiers:?}\n{}\nдо: {:#?}\nрежимы {:?} {:?}",
                differences(&before, app.document()).join("\n"),
                before
                    .tracks()
                    .iter()
                    .map(|t| (
                        t.kind(),
                        t.id(),
                        t.clips()
                            .iter()
                            .map(|c| (
                                c.id(),
                                c.start().as_secs_f64(),
                                c.end().as_secs_f64(),
                                c.link()
                            ))
                            .collect::<Vec<_>>()
                    ))
                    .collect::<Vec<_>>(),
                app.state.timeline.tool,
                (
                    app.state.timeline.main_magnet,
                    app.workspace.settings().occupied
                )
            );
            format!("drag {from:?} -> {to:?} {modifiers:?}")
        }
        5 => {
            let at = dice.pick(&shown).center();
            let modifiers = dice.pick(&[Modifiers::NONE, Modifiers::CTRL]);
            window.click_at(at, PointerButton::Primary, modifiers);
            format!("click {at:?} {modifiers:?}")
        }
        6 | 7 => {
            let end = window.app().document().content_duration().as_secs_f64();
            let at = f64::from(dice.between(0.0, 1.0)) * end.max(0.1);
            window.seek(at);
            format!("seek {at:.3}")
        }
        17 => {
            let media = window.app().document().media_sources()[0].id();
            let color = SourceColor::Profile(dice.pick(&Profile::ALL));
            let sources = vec![media];
            let set = EditorCommand::SetSourceColor { sources, color };
            window.app().apply_actions(vec![EditorAction::Command(set)]);
            window.settle();
            format!("profile {color:?}")
        }
        8 => random_mode(window, dice),
        10 => sound_step(window, dice),
        15 | 16 => speech::edit_by_text(window, dice),
        9 => {
            let edit = dice.pick(&[
                SourceEdit::Connect,
                SourceEdit::Insert,
                SourceEdit::Append,
                SourceEdit::Overwrite,
            ]);
            let media = window.app().document().media_sources()[0].id();
            window.app().place_material(Material::Media(media), edit);
            window.settle();
            format!("place {edit:?}")
        }
        _ => {
            let request = dice.pick(&[
                Action::SplitAtPlayhead,
                Action::SplitAtPlayhead,
                Action::SplitAllAtPlayhead,
                Action::TrimToPlayhead(ClipEdge::Start),
                Action::TrimToPlayhead(ClipEdge::End),
                Action::DeleteSelection,
                Action::RippleDeleteSelection,
                Action::DuplicateSelection,
                Action::CopySelection,
                Action::CutSelection,
                Action::PasteAtPlayhead,
                Action::PasteAttributes,
                Action::PasteEffects,
                Action::SelectAllClips,
                Action::SelectClipAtPlayhead,
                Action::ToggleClipsEnabled,
                Action::FreezeFrame,
                Action::ReverseSelection,
                Action::AddSpeedPoint,
                Action::AddSpeedPoint,
                Action::NudgeFrames(-1),
                Action::NudgeFrames(10),
                Action::AddMarker,
                Action::Range(RangeEdit::SetStart),
                Action::Range(RangeEdit::SetEnd),
                Action::Range(RangeEdit::AroundClip),
                Action::GoToEdit(EditPoint::Next),
                Action::GoToEdit(EditPoint::Previous),
                Action::Undo,
                Action::Redo,
            ]);
            invoke(window, request)
        }
    }
}

/// Ставит, двигает и убирает точки громкости, сводит дорожки и общий выход.
fn track_effect_change(effects: &[EffectInstance], dice: &mut Dice) -> TrackEffectChange {
    let sounding = [
        BuiltInEffect::Equalizer,
        BuiltInEffect::Compressor,
        BuiltInEffect::NoiseReduction,
        BuiltInEffect::HighPass,
        BuiltInEffect::LowPass,
    ];
    if effects.is_empty() || dice.roll(3) == 0 {
        return TrackEffectChange::Add(EffectKind::from(dice.pick(&sounding)));
    }
    let known = &effects[dice.roll(effects.len())];
    let effect = known.id();
    match (dice.roll(3), known.kind()) {
        (0, _) => TrackEffectChange::Remove(effect),
        (1, kind) => {
            let knob = &kind.knobs()[dice.roll(kind.knobs().len())];
            let KnobKind::Number(number) = knob.kind() else {
                panic!("у звука только числа");
            };
            let limits = number.limits();
            let value = dice.between(limits.least, limits.most).round();
            let kind = kind.with_value(knob.id(), &value.into()).unwrap();
            TrackEffectChange::Adjust { effect, kind }
        }
        _ => TrackEffectChange::Switch {
            effect,
            enabled: !known.enabled(),
        },
    }
}

/// Дубль голоса в случайном месте; прежние дубли под ним замолкают.
fn voice_take(document: &Project, dice: &mut Dice) -> EditorCommand {
    let rate = document.settings().frame_rate();
    let frame = |index: usize| rate.nearest_frame_start(seconds(index as f64 / 30.0));
    let from = dice.roll(300);
    let to = from + 3 + dice.roll(150);
    let source_start = seconds(3.0);
    let streams = MediaStreams::only(MediaKind::Audio);
    let source = MediaSourceSpec::new("Voice", streams, seconds(60.0))
        .with_path("/takes/Voice recordings/Voice 1.wav");
    EditorCommand::AddVoiceTake {
        source,
        place: TakePlace {
            timeline: TimeRange::new(frame(from), frame(to)).unwrap(),
            source_start,
        },
        takes: OtherTakes {
            older: document.voice_takes(super::voice_recording::is_take),
            newer: Vec::new(),
        },
    }
}

fn sound_step(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
    let sounds = || {
        let tracks = document.tracks().iter();
        tracks.filter(|track| track.kind() == TrackKind::Audio)
    };
    let clips: Vec<Clip> = sounds().flat_map(|track| track.clips()).cloned().collect();
    let tracks: Vec<_> = sounds().map(Track::id).collect();
    if clips.is_empty() || tracks.is_empty() {
        return "sound: nothing to mix".to_owned();
    }
    let volume = Volume::from_db(f64::from(dice.between(-70.0, 14.0)));
    let clip = &clips[dice.roll(clips.len())];
    let length = clip.duration();
    let moment = |share: f32| Time::from_ticks((length.ticks() as f64 * f64::from(share)) as i64);
    let line = clip.volume_line();
    let points = line.keys().len();
    let shaped = |after| EditorCommand::Group(commands_for_line(clip.id(), &line, &after));
    let role = dice.pick(&SoundRole::ALL);
    let care = VoiceCare::default()
        .with_evenness(dice.between(-20.0, 120.0))
        .with_cleaning(dice.between(-60.0, 120.0));
    let command = match dice.roll(12) {
        11 => voice_take(document, dice),
        0..=2 => match with_point_at(&line, moment(dice.between(0.0, 1.0))) {
            Some(line) => shaped(line),
            None => return "volume point: taken".to_owned(),
        },
        3 | 4 => {
            let grip = if points > 0 && dice.roll(2) == 0 {
                VolumeGrip::Point(dice.roll(points))
            } else {
                VolumeGrip::Section(dice.roll(points + 1))
            };
            let shift = VolumeShift {
                time: Time::from_ticks(moment(dice.between(0.0, 1.0)).ticks() - length.ticks() / 2),
                travel: dice.between(-1.0, 1.0),
            };
            let frame = document.settings().frame_rate().frame_duration();
            shaped(dragged_line(&line, grip, shift, (length, frame)))
        }
        5 if points > 0 => shaped(without_point(&line, dice.roll(points))),
        6 => EditorCommand::EditProjectSettings {
            edits: vec![SettingsEdit::Master(volume)],
        },
        5 => EditorCommand::SetTrackState {
            track: dice.pick(&tracks),
            state: dice.pick(&[
                TrackState::Volume(volume),
                TrackState::Balance(Balance::from_percent(volume.db())),
                TrackState::Solo(true),
                TrackState::Solo(false),
            ]),
        },
        7 | 8 => EditorCommand::SetTrackState {
            track: dice.pick(&tracks),
            state: dice.pick(&[
                TrackState::Ducking(Ducking::from_db(volume.db().abs())),
                TrackState::Ducking(Ducking::OFF),
                TrackState::Role(RoleChoice::Guessed),
                TrackState::Role(RoleChoice::Chosen(role)),
            ]),
        },
        9 => {
            let track = dice.pick(&tracks);
            let mut known = document.tracks().iter();
            let known = known.find(|known| known.id() == track).unwrap();
            let effects: Vec<_> = known.effects().instances().to_vec();
            EditorCommand::ChangeTrackEffects {
                track,
                change: track_effect_change(&effects, dice),
            }
        }
        _ if clip.has_own_voice() => EditorCommand::SetClipVoiceCare {
            clip: clip.id(),
            care,
        },
        _ => return "voice care: no voice here".to_owned(),
    };
    let name = format!("sound {command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    name
}

/// Меняет режим монтажа, инструмент, замок дорожки или скорость клипа.
fn random_mode(window: &mut Window, dice: &mut Dice) -> String {
    match dice.roll(9) {
        0 => {
            window.app().state.timeline.toggle_main_magnet();
            "magnet".to_owned()
        }
        1 => {
            let tool = dice.pick(&[TimelineTool::Select, TimelineTool::Trim]);
            window.app().state.timeline.tool = tool;
            format!("tool {tool:?}")
        }
        2 => {
            window.app().state.timeline.toggle_snapping();
            "snapping".to_owned()
        }
        3 | 4 => {
            // Замок держится недолго: иначе большая часть шагов упиралась бы в него.
            let tracks = window.app().document().tracks();
            let locked = tracks.iter().find(|track| track.locked()).map(Track::id);
            let (track, lock) = match locked {
                Some(track) => (track, false),
                None if tracks.is_empty() => return "lock: no tracks".to_owned(),
                None => (tracks[dice.roll(tracks.len())].id(), true),
            };
            let state = TrackState::Lock(lock);
            let command = EditorCommand::SetTrackState { track, state };
            window
                .app()
                .apply_actions(vec![EditorAction::Command(command)]);
            window.settle();
            format!("lock {track:?} {lock}")
        }
        5 | 6 => {
            let dissolve = crate::test_support::knob("cross_dissolve");
            window.app().add_library_transition(dissolve);
            window.settle();
            "transition".to_owned()
        }
        _ => {
            let app = window.app();
            let speed = random_speed(app, dice);
            // Так же поступает инспектор: скорость получают все выделенные клипы.
            let clips = app.state.selection().clips().iter();
            let paces = clips.map(|clip| ClipPace {
                clip: *clip,
                speed: speed.clone(),
            });
            let command = EditorCommand::SetClipSpeeds {
                paces: paces.collect(),
                gap: app.gap_policy(),
                links: app.link_policy(),
            };
            app.apply_actions(vec![EditorAction::Command(command)]);
            window.settle();
            format!("speed {:?} {:?}", speed.first(), speed.points())
        }
    }
}

/// Одна скорость, готовая кривая или прежняя кривая с тронутым участком и точкой.
fn random_speed(app: &EditorApp, dice: &mut Dice) -> SpeedCurve {
    let times = Speed::from_multiplier(dice.pick(&[0.5, 1.0, 1.3, 2.0, 7.0])).unwrap();
    let selected = app.state.selection().clips();
    let clip = selected.first().and_then(|id| app.document().clip(*id));
    let Some(clip) = clip.filter(|_| dice.roll(3) > 0) else {
        return times.into();
    };
    if clip.speed().points().is_empty() || dice.roll(4) == 0 {
        let preset = dice.pick(&SpeedPreset::ALL);
        return preset.curve(clip.source_range(), clip.motion(), Focus::Middle);
    }
    let points = clip.speed().points().len();
    let point = dice.roll(points);
    let shift = GripShift {
        time: seconds(dice.roll(40) as f64 / 10.0 - 2.0),
        times: 1.5,
    };
    let grip = match dice.roll(4) {
        0 => SpeedGrip::Section(dice.roll(points + 1)),
        1 => SpeedGrip::Point(point),
        2 => SpeedGrip::Ramp(point, RampSide::Before),
        _ => SpeedGrip::Ramp(point, RampSide::After),
    };
    let frame = app.document().settings().frame_rate().frame_duration();
    dragged_curve(clip, grip, shift, frame)
}

/// Что не так с любым из монтажей проекта.
fn damage(document: &Project, montage: Montage) -> Option<String> {
    let looped = document.compounds().iter().find(|compound| {
        let inside = document
            .montage(SequenceId::Compound(compound.id()))
            .unwrap();
        let mut nested = inside.clips().filter_map(|clip| clip.compound());
        nested.any(|inner| document.compound_contains(inner, compound.id()))
    });
    if let Some(looped) = looped {
        return Some(format!("{} лежит сам в себе", looped.name()));
    }
    if let Some(broken) = looks::broken_look(document) {
        return Some(broken);
    }
    document.sequences().find_map(|(sequence, _)| {
        let opened = document.opened_at(sequence).unwrap();
        let problem = montage_damage(&opened, montage)?;
        Some(format!("{sequence:?}: {problem}"))
    })
}

fn montage_damage(document: &Project, montage: Montage) -> Option<String> {
    if let Some(broken) = motions::broken_motion(document) {
        return Some(broken);
    }
    if let Some(broken) = motions::broken_lead(document) {
        return Some(broken);
    }
    if let Some(broken) = titles::broken_title(document) {
        return Some(broken);
    }
    let main = document.main_track().and_then(|id| document.track(id));
    for pair in main.iter().flat_map(|track| track.clips().windows(2)) {
        if pair[0].end() > pair[1].start() {
            return Some(format!(
                "клипы главной дорожки перекрылись: {:?} и {:?}",
                pair[0].timeline(),
                pair[1].timeline()
            ));
        }
    }
    for track in document.tracks() {
        for clip in track.clips() {
            if clip.start().is_negative() || clip.duration().ticks() <= 0 {
                return Some(format!("негодное место клипа: {:?}", clip.timeline()));
            }
            if montage == Montage::Free {
                continue;
            }
            if clip.duration() < document.settings().frame_rate().frame_duration() {
                return Some(format!("клип короче кадра: {:?}", clip.timeline()));
            }
            if track.kind() != TrackKind::Video {
                continue;
            }
            for partner in document.linked_partners(clip.id()) {
                let sound = document.clip(partner).unwrap();
                if sound.timeline() != clip.timeline() {
                    return Some(format!(
                        "звук разошёлся с картинкой: {:?} и {:?}",
                        clip.timeline(),
                        sound.timeline()
                    ));
                }
            }
        }
    }
    None
}

/// Первая строка, на которой файлы разошлись.
fn first_difference(saved: &str, opened: &str) -> String {
    let mut lines = saved.lines().zip(opened.lines()).enumerate();
    let differing = lines.find(|(_, (one, other))| one != other);
    differing.map_or_else(
        || "один длиннее другого".to_owned(),
        |(number, (one, other))| format!("строка {number}: {one} / {other}"),
    )
}

fn play_run(seed: u64, montage: Montage) {
    let mut window = Window::new();
    let original = window.app().document().clone();
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut story = Vec::new();
    for _ in 0..STEPS {
        let before = window.app().controller.confirmed_document().clone();
        let special = montage != Montage::Paired && dice.roll(4) == 0;
        story.push(match montage {
            Montage::Free if special => free_step(&mut window, &mut dice),
            Montage::Nested if special => compound_step(&mut window, &mut dice),
            Montage::Dressed if dice.roll(3) == 0 => looks::edit_looks(&mut window, &mut dice),
            Montage::Dressed if special => compound_step(&mut window, &mut dice),
            _ => random_step(&mut window, &mut dice),
        });
        let app = window.app();
        let chosen = app.state.selection().clips();
        let half = chosen.iter().find(|clip| {
            let partners = app.document().linked_partners(**clip);
            partners.iter().any(|partner| !chosen.contains(partner))
        });
        if let Some(half) = half.filter(|_| montage != Montage::Free) {
            panic!(
                "прогон {seed}: выделена половина пары {half:?}\n{}",
                story.join("\n")
            );
        }
        // Целым должен быть и показанный вид, и сам документ под ним.
        let app = window.app();
        let documents = [app.document(), app.controller.confirmed_document()];
        if let Some(problem) = documents.iter().find_map(|it| damage(it, montage)) {
            panic!("прогон {seed}: {problem}\n{}", story.join("\n"));
        }
        // Клипы, которых правка не касалась, в другом формате стоят по памяти. Разложенное заново обязано быть тем же.
        let knowledge = app.controller.knowledge().forgetting_layouts();
        let stored = app.controller.stored_document();
        let afresh = stored.seen_from(app.document().place(), &knowledge);
        assert!(
            afresh.is_ok_and(|afresh| afresh == *app.document()),
            "прогон {seed}: память раскладки разошлась с документом\n{}",
            story.join("\n")
        );
        // Список изменений называет ровно то, что изменилось, сколько бы правок ни было в шаге.
        if let Some(problem) = misnamed(&before, documents[1]) {
            panic!("прогон {seed}: {problem}\n{}", story.join("\n"));
        }
    }
    let story = story.join("\n");

    // Файл хранит ровно то, что на экране.
    let folder = TempDir::new("random-edits");
    let path = folder.file("random.fcreator");
    let finished = window.app().controller.confirmed_document().clone();
    save_document(&finished, &path, &AtomicProjectWriter).unwrap();
    let loaded = load_document(&path).unwrap_or_else(|error| {
        panic!("прогон {seed}: проект не открылся: {error:?}\n{story}");
    });
    // Сверяются файлы: затухание длиннее клипа хранится в памяти целиком, а в файл идёт
    // видимая часть.
    let again = folder.file("again.fcreator");
    save_document(&loaded.document, &again, &AtomicProjectWriter).unwrap();
    let [saved, opened] = [&path, &again].map(|file| std::fs::read_to_string(file).unwrap());
    assert!(
        saved == opened,
        "прогон {seed}: файл отличается от проекта, {}\n{story}",
        first_difference(&saved, &opened)
    );

    // Проигрывателю и экспорту монтаж понятен.
    let plan = PlaybackPlan::snapshot(&finished).unwrap();
    let automation = SoundAutomation::of(&plan, &Hearing::default());
    build_timeline(
        &plan,
        &HashSet::new(),
        &automation,
        &Shelves::within("unused"),
        &Default::default(),
    );

    // Отмена доводит до самого начала, повтор возвращает конец.
    let mut undone = 0;
    while window.app().controller.can_undo() {
        window.app().controller.undo().unwrap();
        undone += 1;
    }
    assert_eq!(
        window.app().document().tracks(),
        original.tracks(),
        "прогон {seed}: отмена\n{story}"
    );
    for _ in 0..undone {
        window.app().controller.redo().unwrap();
    }
    // Последним шагом могли просто войти в другой монтаж: в истории этого нет.
    let shown = finished.open_sequence();
    let redone = window.app().controller.confirmed_document();
    let redone = redone.opened_at(shown).unwrap();
    assert!(redone == finished, "прогон {seed}: повтор\n{story}");
}

fn play_runs(montage: Montage) {
    let runs = std::env::var("FASTICREATOR_RANDOM_EDITS")
        .ok()
        .map_or(DEFAULT_RUNS, |runs| runs.parse().expect("число прогонов"));
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(6)) as u64;
    std::thread::scope(|scope| {
        for worker in 0..workers {
            scope.spawn(move || {
                for seed in (worker..runs).step_by(workers as usize) {
                    play_run(seed, montage);
                }
            });
        }
    });
}

#[test]
fn random_edits_keep_the_project_whole() {
    play_runs(Montage::Paired);
}

#[test]
fn random_edits_without_links_keep_the_project_whole() {
    play_runs(Montage::Free);
}

#[test]
fn random_edits_with_compounds_keep_the_project_whole() {
    play_runs(Montage::Nested);
}

#[test]
fn random_edits_with_looks_keep_the_project_whole() {
    play_runs(Montage::Dressed);
}

/// Ползунок скорости разогнали и вернули, не отпуская: соседи, переход и затухание прежние.
#[test]
fn a_speed_slider_taken_away_and_back_changes_nothing() {
    let mut window = Window::new();
    window.seek(4.0);
    invoke(&mut window, EditorActionRequest::SplitAtPlayhead);
    let (first, second) = (window.video(0), window.video(1));
    let parts = [
        EditorCommand::AddTransition {
            joint: crate::test_support::cut(first, second),
            kind: crate::test_support::transition("cross_dissolve"),
            duration: seconds(2.0),
        },
        EditorCommand::EditClipMotion {
            clip: first,
            edit: MotionEdit::Stretch {
                edge: Edge::In,
                length: seconds(3.0),
            },
        },
    ];
    window
        .app()
        .apply_actions(parts.map(EditorAction::Command).to_vec());
    window.app().state.select_clip(first);
    window.settle();
    let before = window.app().document().clone();

    // Разделы инспектора появляются и исчезают, поэтому строку каждый раз ищем заново.
    let knob_and_end = |window: &mut Window| {
        let role = egui::accesskit::Role::Slider;
        let slider = window.harness.get_by_role_and_label(role, "Clip speed");
        slider.scroll_to_me();
        window.settle();
        window.settle();
        let slider = window.harness.get_by_role_and_label(role, "Clip speed");
        let track = slider.rect();
        // Обычная скорость посередине: замедлению столько же места, сколько ускорению.
        let knob = track.center();
        (knob, track.right_center() - egui::vec2(2.0, 0.0))
    };
    let (knob, fast) = knob_and_end(&mut window);
    drag(&mut window, knob, &[fast], Modifiers::NONE);
    assert!(window.app().document().clip(first).unwrap().duration() < seconds(1.5));
    window.app().controller.undo().unwrap();
    assert!(*window.app().document() == before);
    window.settle();

    let (knob, fast) = knob_and_end(&mut window);
    drag(&mut window, knob, &[fast, knob], Modifiers::NONE);
    let after = window.app().document().clone();
    let speed = after.clip(first).unwrap().speed();
    assert_eq!(
        speed,
        before.clip(first).unwrap().speed(),
        "ручка вернулась"
    );
    assert!(
        after == before,
        "{}",
        differences(&before, &after).join("\n")
    );
}

/// Ключ идёт за мышью вживую и встаёт на целый кадр; возврат и Escape оставляют всё как было.
#[test]
fn a_keyframe_follows_the_hand() {
    let mut window = Window::new();
    let clip = window.video(0);
    let parameter = StyleParameter::Scale;
    let keys = [(1.0, 20.0), (3.0, 60.0)].map(|(at, value)| {
        EditorAction::Command(EditorCommand::SetClipKeyframe {
            clip,
            parameter: parameter.into(),
            at: seconds(at),
            value: value.into(),
        })
    });
    window.app().apply_actions(keys.to_vec());
    window.app().state.select_clip(clip);
    window.app().state.toggle_key_panel();
    window.settle();
    let before = window.app().document().clone();
    let place = |window: &Window, at: &str| {
        let label = format!(
            "Keyframe: {} at {at} s",
            parameter.described().knob().name()
        );
        window.harness.get_by_label(&label).rect().center()
    };
    let times = |window: &mut Window| -> Vec<f64> {
        let clip = window.app().document().clip(clip).unwrap();
        let keys = clip.keyframes().track(parameter).unwrap().keys();
        keys.iter().map(|key| key.at.as_secs_f64()).collect()
    };
    let first = place(&window, "1.00");
    let second = place(&window, "3.00");
    let per_second = (second.x - first.x) / 2.0;
    // Взяли чуть сбоку от середины: ключ не должен прыгать под указатель.
    let grip = first + egui::vec2(3.0, 0.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let go = |window: &mut Window, shift: f32| {
        let at = grip + egui::vec2(per_second * shift, 0.0);
        window.harness.event(egui::Event::PointerMoved(at));
        window.settle();
    };
    let press = |window: &mut Window| {
        go(window, 0.0);
        window.harness.event(button(grip, true));
        window.settle();
    };

    press(&mut window);
    go(&mut window, 0.5);
    go(&mut window, 1.0);
    assert!(
        (times(&mut window)[0] - 2.0).abs() < 0.02,
        "кнопка ещё нажата"
    );
    // Через соседний ключ и обратно: каждый остаётся собой.
    go(&mut window, 2.0);
    go(&mut window, 3.0);
    assert_eq!(times(&mut window).len(), 2);
    go(&mut window, 0.0);
    window.harness.event(button(grip, false));
    window.settle();
    assert!(*window.app().document() == before, "вернули на место");

    press(&mut window);
    go(&mut window, 0.5);
    go(&mut window, 1.0);
    window.press(Modifiers::NONE, egui::Key::Escape);
    window.harness.event(button(grip, false));
    window.settle();
    assert!(
        *window.app().document() == before,
        "Escape отменяет перенос"
    );

    drag(
        &mut window,
        grip,
        &[grip + egui::vec2(per_second * 1.013, 0.0)],
        Modifiers::NONE,
    );
    let moved = times(&mut window)[0] * 30.0;
    assert!((moved - moved.round()).abs() < 1e-6, "мимо кадра: {moved}");
    assert!((moved - 60.0).abs() < 2.0, "уехал не туда: {moved}");
    window.app().controller.undo().unwrap();
    assert!(
        *window.app().document() == before,
        "весь перенос — одна отмена"
    );
}
