//! Правка ручек клипа, часть которых может быть анимирована.
//!
//! Пока у ручки есть ключевые кадры, постоянное значение ничего не решает: на экране видно
//! анимацию. Поэтому любая правка такой ручки ставит или обновляет ключ на курсоре, остальные
//! меняются как обычно. Правило одно для ползунков, рамки в просмотре, кнопок и эффектов.

use super::EditorCommand;
use crate::model::clip_style::ClipStyle;
use crate::model::ids::EffectId;
use crate::model::keyframe::{Bend, KeyframeParameter, StyleParameter, restore_parameters};
use crate::model::mask::MaskVector;
use crate::model::project::{Clip, Project};
use crate::model::time::Time;
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

/// Кадр проекта, на котором правят ручки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditMoment {
    at: Time,
    frame: Time,
    /// Как путь проходит через точку, которую ставит правка.
    bend: Bend,
}

impl EditMoment {
    pub fn new(project: &Project, at: Time) -> Self {
        Self {
            at,
            frame: project.settings().frame_rate().frame_duration(),
            bend: Bend::default(),
        }
    }

    /// То же, но новые точки пути проходятся изгибом `bend`.
    pub const fn bending(self, bend: Bend) -> Self {
        Self { bend, ..self }
    }

    /// Команда, которая ставит ключ ручки `parameter` на значение `value`.
    pub fn key(self, clip: &Clip, parameter: KeyframeParameter, value: KnobValue) -> EditorCommand {
        let (at, clip) = (self.key_time(clip, parameter), clip.id());
        if let (KeyframeParameter::Position, Some(&[x, y])) = (parameter, value.vector()) {
            return EditorCommand::SetClipPathPoint {
                clip,
                at,
                place: MaskVector::new(x, y),
                bend: self.bend,
            };
        }
        EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at,
            value,
        }
    }

    pub const fn at(self) -> Time {
        self.at
    }

    /// Время ключа для правки в шкале клипа. Ключ, который уже стоит на этом кадре, правится
    /// на своём месте: после смены скорости ключи встают мимо сетки кадров, и рядом с таким
    /// иначе вырос бы второй.
    pub fn key_time(self, clip: &Clip, parameter: KeyframeParameter) -> Time {
        let local = clip.local_time(self.at);
        let distance = |key: Time| (key.ticks() - local.ticks()).unsigned_abs();
        let keys = clip.keyframe_track(parameter).map(|track| track.keys());
        keys.into_iter()
            .flatten()
            .map(|key| key.at)
            .filter(|key| distance(*key) * 2 < self.frame.ticks().unsigned_abs())
            .min_by_key(|key| distance(*key))
            .unwrap_or(local)
    }
}

/// Команды, после которых клип на курсоре выглядит как `wanted`.
///
/// `wanted` получают правкой того, что видно сейчас, — [`Clip::evaluated_style_at`].
pub fn commands_for_look(
    clip: &Clip,
    moment: EditMoment,
    wanted: &ClipStyle,
) -> Vec<EditorCommand> {
    let shown = clip.evaluated_style_at(moment.at);
    let animated: Vec<StyleParameter> = clip.animated_style_parameters().collect();
    let has_path = clip.keyframes().path().is_animated();
    // В постоянном виде анимированное свойство остаётся прежним: ключи говорят за него.
    let mut constant = wanted.clone();
    restore_parameters(&mut constant, clip.style(), animated.iter().copied());
    if has_path {
        restore_parameters(&mut constant, clip.style(), StyleParameter::PLACE);
    }
    // У ведомой ручки видно не своё значение: своё считается обратно, а если всё решает ведущая,
    // остаётся прежним.
    for parameter in clip.keyframes().leads().map(|(led, _)| led) {
        restore_parameters(&mut constant, clip.style(), [parameter]);
        let value = parameter.read(wanted);
        let is_free = !animated.contains(&parameter) && value != parameter.read(&shown);
        let own = clip.own_for_shown(parameter.into(), value.into(), moment.at);
        if let Some(own) = own.filter(|_| is_free).and_then(|own| own.number()) {
            parameter.write(&mut constant, own);
        }
    }
    let place = |style: &ClipStyle| MaskVector::new(style.pos_x, style.pos_y);
    let own_place = |wanted: &ClipStyle| {
        let wanted = place(wanted).into();
        clip.own_for_shown(KeyframeParameter::Position, wanted, moment.at)
    };
    if clip.keyframes().place_lead().is_some() && !has_path {
        restore_parameters(&mut constant, clip.style(), StyleParameter::PLACE);
        let own = own_place(wanted).filter(|_| place(wanted) != place(&shown));
        if let Some(&[x, y]) = own.as_ref().and_then(KnobValue::vector) {
            (constant.pos_x, constant.pos_y) = (x, y);
        }
    }
    let mut commands = Vec::new();
    commands.extend(style_command(clip, &constant));
    let changed = animated
        .into_iter()
        .filter(|parameter| parameter.read(wanted) != parameter.read(&shown));
    commands.extend(changed.filter_map(|parameter| {
        let value = parameter.read(wanted).into();
        let own = clip.own_for_shown(parameter.into(), value, moment.at)?;
        Some(moment.key(clip, parameter.into(), own))
    }));
    if has_path && place(wanted) != place(&shown) {
        let own = own_place(wanted).into_iter();
        commands.extend(own.map(|own| moment.key(clip, KeyframeParameter::Position, own)));
    }
    commands
}

/// Меняет только то, чем вид `wanted` отличается от нынешнего.
fn style_command(clip: &Clip, wanted: &ClipStyle) -> Option<EditorCommand> {
    let edits = wanted.edits_since(clip.style());
    let clip = clip.id();
    (!edits.is_empty()).then_some(EditorCommand::EditClipStyle { clip, edits })
}

/// То же для ручек эффекта. Чего в этой версии эффекта нет, пропускается.
fn knobs_command(
    clip: &Clip,
    effect: EffectId,
    wanted: impl IntoIterator<Item = (Id, KnobValue)>,
) -> Option<EditorCommand> {
    let kind = clip.effects().instance(effect)?.kind();
    let is_other = |(key, value): &(Id, KnobValue)| {
        let changed = kind.with_value(*key, value);
        changed.is_some_and(|changed| changed != *kind)
    };
    let values: KnobValues = wanted.into_iter().filter(is_other).collect();
    (!values.is_empty()).then_some(EditorCommand::SetClipEffectKnobs {
        clip: clip.id(),
        effect,
        values,
    })
}

/// Команда, после которой ручка эффекта на курсоре равна `value`. `None` — такой ручки нет.
pub fn command_for_knob(
    clip: &Clip,
    effect: EffectId,
    key: Id,
    moment: EditMoment,
    value: KnobValue,
) -> Option<EditorCommand> {
    let parameter = KeyframeParameter::Effect { effect, key };
    let value = clip.own_for_shown(parameter, value, moment.at)?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter,
            at: moment.key_time(clip, parameter),
            value,
        });
    }
    // Ручку, стоящую на месте, команда называет тоже: без изменений её отклонит сам документ.
    let kind = clip.effects().instance(effect)?.kind();
    kind.with_value(key, &value)?;
    Some(EditorCommand::SetClipEffectKnobs {
        clip: clip.id(),
        effect,
        values: KnobValues::from([(key, value)]),
    })
}

/// Команды, после которых ручки эффекта на курсоре стоят как в наборе `values`. Ручка с ключами
/// получает ключ, остальные меняются для всего клипа.
pub fn commands_for_knobs(
    clip: &Clip,
    effect: EffectId,
    moment: EditMoment,
    values: &KnobValues,
) -> Vec<EditorCommand> {
    let is_animated = |key: Id| {
        let parameter = KeyframeParameter::Effect { effect, key };
        clip.keyframe_track(parameter).is_some()
    };
    let (animated, constant): (Vec<_>, Vec<_>) =
        values.iter().partition(|(key, _)| is_animated(**key));
    let own = |key: Id, value: &KnobValue| {
        let parameter = KeyframeParameter::Effect { effect, key };
        clip.own_for_shown(parameter, value.clone(), moment.at)
    };
    let constant = constant.into_iter();
    let constant = constant.filter_map(|(key, value)| Some((*key, own(*key, value)?)));
    let mut commands = Vec::from_iter(knobs_command(clip, effect, constant));
    let keys = animated.into_iter();
    commands.extend(
        keys.filter_map(|(key, value)| command_for_knob(clip, effect, *key, moment, value.clone())),
    );
    commands
}

/// Снимает связь, если она есть: сброшенная ручка ни за кем не идёт.
fn unlink(clip: &Clip, parameter: KeyframeParameter) -> Option<EditorCommand> {
    clip.lead(parameter)?;
    Some(EditorCommand::LeadClipKnob {
        clip: clip.id(),
        parameter,
        lead: None,
    })
}

/// Возвращает ручки эффекта к заводским значениям вместе с их анимацией.
pub fn commands_for_effect_reset(clip: &Clip, effect: EffectId) -> Vec<EditorCommand> {
    let Some(kind) = clip.effects().instance(effect).map(|it| it.kind()) else {
        return Vec::new();
    };
    let Some(settings) = kind.settings() else {
        return Vec::new();
    };
    let mut commands = Vec::new();
    for knob in settings.effect().knobs() {
        let key = knob.id();
        let parameter = KeyframeParameter::Effect { effect, key };
        commands.extend(unlink(clip, parameter));
        if clip.keyframe_track(parameter).is_some() {
            commands.push(EditorCommand::StopClipAnimation {
                clip: clip.id(),
                parameter,
                value: knob.default(),
            });
        }
    }
    let factory = settings.effect().knobs().iter();
    let factory = factory.map(|knob| (knob.id(), knob.default()));
    commands.extend(knobs_command(clip, effect, factory));
    commands
}

/// Возвращает свойства к `initial` вместе с их анимацией: ключи `parameters` снимаются.
pub fn commands_for_reset(
    clip: &Clip,
    parameters: &[StyleParameter],
    initial: &ClipStyle,
) -> Vec<EditorCommand> {
    // Снимаются и ключи, которые сейчас ни на что не влияют: сброс возвращает всё.
    let mut commands: Vec<EditorCommand> = clip
        .keyframes()
        .iter()
        .filter(|(parameter, _)| parameters.contains(parameter))
        .map(|(parameter, _)| EditorCommand::StopClipAnimation {
            clip: clip.id(),
            parameter: parameter.into(),
            value: parameter.read(initial).into(),
        })
        .collect();
    let is_place = |parameter: &StyleParameter| StyleParameter::PLACE.contains(parameter);
    let led = parameters.iter().map(|one| (*one).into());
    let position = KeyframeParameter::Position;
    let position = parameters.iter().any(is_place).then_some(position);
    commands.extend(led.chain(position).filter_map(|one| unlink(clip, one)));
    if clip.keyframes().path().is_animated() && parameters.iter().any(is_place) {
        commands.push(EditorCommand::StopClipAnimation {
            clip: clip.id(),
            parameter: KeyframeParameter::Position,
            value: MaskVector::new(initial.pos_x, initial.pos_y).into(),
        });
    }
    commands.extend(style_command(clip, initial));
    commands
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Basis;
    use crate::model::clip_style::StyleEdit;
    use crate::model::creative::EffectKind;
    use crate::model::effects::BuiltInEffect;
    use crate::model::fixtures::FixtureId;
    use crate::model::knowledge::Knowledge;
    use crate::model::project::Place;
    use crate::test_support::{fixture_project, knob};

    /// Клип с постоянным X = 17 и ключом X = 0 в начале.
    fn animated_clip() -> (Project, crate::model::ids::ClipId) {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project.tracks()[2].clips()[0].id();
        let mut base = project.clip(clip).unwrap().style().clone();
        base.pos_x = 17.0;
        project
            .set_clip_style(clip, base, &Knowledge::default())
            .unwrap();
        project
            .set_clip_keyframe(clip, StyleParameter::PositionX.into(), Time::ZERO, 0.0)
            .unwrap();
        (project, clip)
    }

    fn moment(project: &Project, clip: &Clip) -> EditMoment {
        EditMoment::new(project, clip.start())
    }

    /// Набор ставит ключ там, где ручка анимирована, а сброс убирает и ключи.
    #[test]
    fn a_preset_respects_animation_and_a_reset_removes_it() {
        let mut project = fixture_project(FixtureId::Demo);
        let id = project.tracks()[2].clips()[0].id();
        let factory = EffectKind::from(BuiltInEffect::Vignette);
        project.add_clip_effect(id, factory.clone()).unwrap();
        let effect = project.clip(id).unwrap().effects().instances()[0].id();
        let key = knob("strength");
        let parameter = KeyframeParameter::Effect { effect, key };
        project
            .set_clip_keyframe(id, parameter, Time::ZERO, 10.0)
            .unwrap();
        let clip = project.clip(id).unwrap();
        let values = KnobValues::from([
            (key, KnobValue::Number(80.0)),
            (knob("mix"), KnobValue::Number(40.0)),
            // Такой ручки у эффекта нет.
            (knob("gone"), KnobValue::Number(1.0)),
        ]);
        let commands = commands_for_knobs(clip, effect, moment(&project, clip), &values);
        assert_eq!(commands.len(), 2, "{commands:?}");
        for command in commands {
            crate::editor::apply_to(
                &mut project,
                Place::MAIN,
                command,
                Basis::AsShown(&Knowledge::default()),
            )
            .unwrap();
        }
        let clip = project.clip(id).unwrap();
        let instance = clip.effects().instance(effect).unwrap();
        let shown = |key| instance.value_at(key, Time::ZERO);
        assert_eq!(shown(key), Some(KnobValue::Number(80.0)));
        assert_eq!(shown(knob("mix")), Some(KnobValue::Number(40.0)));

        for command in commands_for_effect_reset(clip, effect) {
            crate::editor::apply_to(
                &mut project,
                Place::MAIN,
                command,
                Basis::AsShown(&Knowledge::default()),
            )
            .unwrap();
        }
        let clip = project.clip(id).unwrap();
        assert!(clip.keyframe_track(parameter).is_none());
        assert_eq!(clip.effects().instance(effect).unwrap().kind(), &factory);
    }

    /// Ключ мимо сетки кадров правится на своём месте, а соседний кадр получает новый.
    #[test]
    fn a_key_between_frames_belongs_to_its_nearest_frame() {
        let (mut project, id) = animated_clip();
        let parameter = StyleParameter::PositionX.into();
        let frame = project.settings().frame_rate().frame_duration();
        let ahead = |ticks| Time::from_ticks(ticks);
        let off_grid = ahead(frame.ticks() * 5 + frame.ticks() / 3);
        project
            .set_clip_keyframe(id, parameter, off_grid, 5.0)
            .unwrap();
        let clip = project.clip(id).unwrap();
        let time_on = |frames: i64| {
            let at = ahead(clip.start().ticks() + frame.ticks() * frames);
            EditMoment::new(&project, at).key_time(clip, parameter)
        };
        assert_eq!(time_on(5), off_grid);
        assert_eq!(time_on(6), ahead(frame.ticks() * 6));
    }

    #[test]
    fn an_effect_knob_follows_the_same_rule() {
        let (mut project, id) = animated_clip();
        let effect = project
            .add_clip_effect(id, BuiltInEffect::GaussianBlur.into())
            .unwrap();
        let clip = project.clip(id).unwrap();
        let at = moment(&project, clip);
        let expected = EditorCommand::SetClipEffectKnobs {
            clip: id,
            effect,
            values: KnobValues::from([(knob("radius"), 44.0.into())]),
        };
        let command = command_for_knob(clip, effect, knob("radius"), at, 44.0.into());
        assert_eq!(command, Some(expected));
        let parameter = KeyframeParameter::Effect {
            effect,
            key: knob("radius"),
        };
        project
            .set_clip_keyframe(id, parameter, Time::ZERO, 1.0)
            .unwrap();
        let expected = EditorCommand::SetClipKeyframe {
            clip: id,
            parameter,
            at: Time::ZERO,
            value: 44.0.into(),
        };
        let clip = project.clip(id).unwrap();
        let command = command_for_knob(clip, effect, knob("radius"), at, 44.0.into());
        assert_eq!(command, Some(expected));
    }

    #[test]
    fn an_animated_property_gets_a_key_and_the_rest_stays_constant() {
        let (project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let mut wanted = clip.evaluated_style_at(clip.start());
        wanted.pos_x = 120.0;
        wanted.opacity = 40.0;
        let expected = vec![
            EditorCommand::EditClipStyle {
                clip: id,
                edits: vec![StyleEdit::Number(StyleParameter::Opacity, 40.0)],
            },
            EditorCommand::SetClipKeyframe {
                clip: id,
                parameter: StyleParameter::PositionX.into(),
                at: Time::ZERO,
                value: 120.0.into(),
            },
        ];
        assert_eq!(
            commands_for_look(clip, moment(&project, clip), &wanted),
            expected
        );
    }

    #[test]
    fn nothing_changed_means_no_commands() {
        let (project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let shown = clip.evaluated_style_at(clip.start());
        assert_eq!(
            commands_for_look(clip, moment(&project, clip), &shown),
            Vec::new()
        );
    }

    #[test]
    fn reset_removes_the_animation_too() {
        let (mut project, id) = animated_clip();
        let clip = project.clip(id).unwrap();
        let mut initial = clip.style().clone();
        initial.pos_x = 0.0;
        let commands = commands_for_reset(clip, &[StyleParameter::PositionX], &initial);
        assert_eq!(commands.len(), 2);
        for command in commands {
            match command {
                EditorCommand::StopClipAnimation {
                    clip,
                    parameter,
                    value,
                } => {
                    project.stop_clip_animation(clip, parameter, value).unwrap();
                }
                EditorCommand::EditClipStyle { clip, edits } => {
                    project
                        .edit_clip_style(clip, &edits, &Knowledge::default())
                        .unwrap();
                }
                other => panic!("лишняя команда: {other:?}"),
            }
        }
        let clip = project.clip(id).unwrap();
        assert!(!clip.keyframes().is_animated());
        assert_eq!(clip.style().pos_x, 0.0);
    }
}
