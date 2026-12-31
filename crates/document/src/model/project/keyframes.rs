//! Ключи клипа: правка любой ручки по её адресу и судьба ключей, когда меняется сам клип.
//!
//! Ключи вида хранит клип, ключи эффекта — эффект. Снаружи это не видно: ручку называет
//! [`KeyframeParameter`].
use super::{Clip, ClipMotion, ClipOpError, EditOutcome, Project};
use crate::model::physics::PhysicsKnob;
use crate::model::{
    copies,
    creative::EffectInstance,
    ids::ClipId,
    keyframe::{
        Bend, ClipKeyframes, Easing, KeyframeError, KeyframeParameter, KeyframeTrack,
        KnobKeyframes, RepeatWay, Retime, StyleParameter, TimeShift, TrackEdit, TrackRef,
        changes_smoothly,
    },
    knobs,
    mask::{MaskOwner, MaskVector},
    outside::OutsideValue,
    repaint::Shade,
    shape::Shape,
    simulation::ParticleKnob,
    text::{TextKeyframes, TextPresentation},
    time::Time,
};
use property::{Knob, KnobKind, KnobValue};

/// Место клипа измеряется в точках кадра проекта.
const PIXELS: &str = "px";

impl Clip {
    /// Момент проекта в шкале клипа; за краями — ближайший край.
    pub fn local_time(&self, at: Time) -> Time {
        let inside = at.ticks().saturating_sub(self.start().ticks());
        Time::from_ticks(inside.clamp(0, self.duration().ticks()))
    }

    /// Момент проекта, в котором виден ключ `local`. Ключ на правом краю показывает последний
    /// миг клипа: сам край принадлежит уже соседу.
    pub fn key_on_timeline(&self, local: Time) -> Time {
        let last = self.end().ticks() - 1;
        Time::from_ticks((self.start().ticks() + local.ticks()).clamp(0, last))
    }

    /// Те же ли ключи стоят на этих местах, что стояли у клипа `was`. Ключ зовут по времени от начала клипа, и после обрезки начала или
    /// смены скорости на том же времени может оказаться его сосед. Сосед с тем же значением неотличим, поэтому выбранный считается
    /// собой, только если все такие же стоят где стояли. Время на дорожке каждой ручки сравнивают один раз, сколько бы ключей на ней
    /// ни назвали.
    pub fn keeps_keys(&self, was: &Self, keys: &[(KeyframeParameter, Time)]) -> bool {
        let is_as_long = self.duration() == was.duration();
        let mut known: Vec<(KeyframeParameter, [TrackRef<'_>; 2], bool)> = Vec::new();
        keys.iter().all(|(parameter, at)| {
            let place = known.iter().position(|(own, ..)| own == parameter);
            let place = place.or_else(|| {
                let now = self.keyframe_track(*parameter)?;
                let then = was.keyframe_track(*parameter)?;
                // Время ни у кого не поменялось: меняли значение или плавность. Иначе ключи добавили, убрали или сдвинули.
                known.push((*parameter, [now, then], now.stands_as(then)));
                Some(known.len() - 1)
            });
            place.is_some_and(|place| {
                let (_, [now, then], is_untouched) = known[place];
                let twins = || now.twins_since(then, *at);
                let is_same = match (now.shares_key(then, *at), is_untouched) {
                    // Время ни у кого не менялось, и стоит такой же: спутать не с чем.
                    (true, true) => true,
                    // Ключи добавили, убрали или сдвинули: на это время мог переехать такой же сосед.
                    (true, false) => is_as_long && twins().is_some_and(|own| !own.has_left),
                    // Значение поменяли на месте. Объявилось прежнее в другом месте — ключи поменяли местами.
                    (false, true) => twins().is_some_and(|own| !own.has_arrived),
                    (false, false) => false,
                };
                now.key_at(*at).is_some() && is_same
            })
        })
    }

    /// Стоит ли в миг `at` такой же ключ, что у клипа `other`: с тем же значением и плавностью.
    pub fn shares_key(&self, other: &Self, parameter: KeyframeParameter, at: Time) -> bool {
        let others = other.keyframe_track(parameter);
        let own = self.keyframe_track(parameter);
        own.zip(others)
            .is_some_and(|(own, others)| own.shares_key(others, at))
    }

    /// Ключи ручки. `None` — она не анимирована.
    pub fn keyframe_track(&self, parameter: KeyframeParameter) -> Option<TrackRef<'_>> {
        match parameter {
            KeyframeParameter::Position => {
                let path = self.keyframes.path();
                path.is_animated().then_some(TrackRef::Path(path.track()))
            }
            KeyframeParameter::Style(parameter) => {
                self.keyframes.track(parameter).map(TrackRef::Numbers)
            }
            KeyframeParameter::Effect { effect, key } => {
                let keyframes = self.effects.instance(effect)?.keyframes();
                keyframes.track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Mask { mask, parameter } => {
                let keyframes = self.mask(mask)?.keyframes();
                keyframes.track(parameter).map(TrackRef::Numbers)
            }
            KeyframeParameter::Text(parameter) => {
                let keyframes = self.text_presentation()?.keyframes();
                keyframes.track(parameter).map(TrackRef::Numbers)
            }
            KeyframeParameter::Shape(key) => {
                self.shape()?.keyframes().track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Paint(key) => {
                self.repaint()?.keyframes().track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Pin(key) => self.pins()?.keyframes().track(key).map(TrackRef::Knob),
            KeyframeParameter::Copies(key) => {
                self.copies()?.keyframes().track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Simulation(key) => {
                let keyframes = self.simulation()?.keyframes();
                keyframes.track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Physics(key) => {
                self.physics()?.keyframes().track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Outside(key) => {
                self.outside()?.keyframes().track(key).map(TrackRef::Knob)
            }
            KeyframeParameter::Instrument(key) => {
                let keyframes = self.performance()?.keyframes();
                keyframes.track(key).map(TrackRef::Knob)
            }
        }
    }

    /// Есть ли у клипа хоть один ключ.
    pub fn is_animated(&self) -> bool {
        let mut effects = self.effects.instances().iter();
        let mut masks = self.all_masks();
        self.keyframes.is_animated()
            || self.pins.keyframes().is_animated()
            || self
                .copies()
                .is_some_and(|copies| copies.keyframes().is_animated())
            || self
                .simulation()
                .is_some_and(|simulation| simulation.keyframes().is_animated())
            || self
                .physics()
                .is_some_and(|physics| physics.keyframes().is_animated())
            || effects.any(|effect| effect.keyframes().is_animated())
            || masks.any(|(_, mask)| mask.keyframes().is_animated())
            || self
                .text_presentation()
                .is_some_and(|text| text.keyframes().is_animated())
            || self
                .shape()
                .is_some_and(|shape| shape.keyframes().is_animated())
            || self
                .repaint()
                .is_some_and(|repaint| repaint.keyframes().is_animated())
            || self
                .outside()
                .is_some_and(|outside| outside.keyframes().is_animated())
            || self
                .performance()
                .is_some_and(|performance| performance.keyframes().is_animated())
    }

    /// Анимированные ручки, которые сейчас на что-то влияют, в порядке показа.
    pub fn animated_parameters(&self) -> Vec<KeyframeParameter> {
        let path = self.keyframes.path().is_animated();
        let path = path.then_some(KeyframeParameter::Position).into_iter();
        let style = self
            .animated_style_parameters()
            .map(KeyframeParameter::Style);
        let effects = self.effects.instances().iter().flat_map(|instance| {
            let effect = instance.id();
            // Ключи исчезнувшей ручки хранятся, но показывать их негде.
            let keys = instance.keyframes().iter().map(|(key, _)| key);
            keys.filter(|key| instance.knob(*key).is_some())
                .map(move |key| KeyframeParameter::Effect { effect, key })
        });
        let masks = self.all_masks().flat_map(|(_, item)| {
            let mask = item.id();
            let keys = item.keyframes().iter();
            keys.map(move |(parameter, _)| KeyframeParameter::Mask { mask, parameter })
        });
        let text = self
            .text_presentation()
            .into_iter()
            .flat_map(TextPresentation::animated_parameters)
            .map(KeyframeParameter::Text);
        let shape = self.shape().into_iter();
        let shape = shape
            .flat_map(Shape::animated_knobs)
            .map(KeyframeParameter::Shape);
        let paint = self.repaint().into_iter();
        let paint = paint
            .flat_map(|repaint| repaint.keyframes().iter())
            .map(|(key, _)| KeyframeParameter::Paint(key));
        let pins = self.pins.keyframes().iter();
        let pins = pins.map(|(key, _)| KeyframeParameter::Pin(key));
        let copies = self.copies().into_iter();
        let copies = copies
            .flat_map(|copies| copies.keyframes().iter())
            .map(|(key, _)| KeyframeParameter::Copies(key));
        let simulation = self.simulation().into_iter();
        let simulation = simulation
            .flat_map(|simulation| simulation.keyframes().iter())
            .map(|(key, _)| KeyframeParameter::Simulation(key));
        let physics = self.physics().into_iter();
        let physics = physics
            .flat_map(|physics| physics.keyframes().iter())
            .map(|(key, _)| KeyframeParameter::Physics(key));
        let outside = self.outside().into_iter().flat_map(|outside| {
            let keys = outside.keyframes().iter().map(|(key, _)| key);
            keys.filter(|key| outside.knob(*key).is_some())
                .map(KeyframeParameter::Outside)
        });
        let instrument = self.performance().into_iter().flat_map(|performance| {
            // Ключи ручки, которой у нынешнего инструмента нет, хранятся, но показывать их негде.
            let keys = performance.keyframes().iter().map(|(key, _)| key);
            keys.filter(|key| performance.knob(*key).is_some())
                .map(KeyframeParameter::Instrument)
        });
        path.chain(style)
            .chain(instrument)
            .chain(outside)
            .chain(text)
            .chain(shape)
            .chain(simulation)
            .chain(physics)
            .chain(paint)
            .chain(copies)
            .chain(pins)
            .chain(effects)
            .chain(masks)
            .collect()
    }

    /// Анимированные свойства вида. Масштаб Y с закрытыми пропорциями повторяет X, и своих
    /// ключей у него как бы нет.
    pub fn animated_style_parameters(&self) -> impl Iterator<Item = StyleParameter> {
        let repeats_x = self.style.uniform_scale;
        self.keyframes
            .iter()
            .map(|(parameter, _)| parameter)
            .filter(move |parameter| !(repeats_x && *parameter == StyleParameter::ScaleY))
    }

    /// Значение ручки в момент проекта `at`. `None` — такой ручки у клипа нет.
    pub fn parameter_at(&self, parameter: KeyframeParameter, at: Time) -> Option<KnobValue> {
        let number = match parameter {
            KeyframeParameter::Position => {
                let style = self.evaluated_style_at(at);
                return Some(MaskVector::new(style.pos_x, style.pos_y).into());
            }
            KeyframeParameter::Style(parameter) => parameter.read(&self.evaluated_style_at(at)),
            KeyframeParameter::Effect { effect, key } => {
                let instance = self.effects.instance(effect)?;
                return instance.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Mask { mask, parameter } => {
                self.mask(mask)?.value_at(parameter, self.local_time(at))?
            }
            KeyframeParameter::Text(parameter) => {
                let style = self.text_presentation()?.style_at(self.local_time(at));
                parameter.read(&style)
            }
            KeyframeParameter::Shape(key) => {
                return self.shape()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Paint(key) => {
                return self.repaint()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Pin(key) => {
                return self.pins()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Copies(key) => {
                return self.copies()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Simulation(key) => {
                return self.simulation()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Physics(key) => {
                return self.physics()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Outside(key) => {
                return self.outside()?.value_at(key, self.local_time(at));
            }
            KeyframeParameter::Instrument(key) => {
                return self.performance()?.value_at(key, self.local_time(at));
            }
        };
        Some(KnobValue::Number(number))
    }

    /// Есть ли у ручки ход между ключами. Список и переключатель меняются скачком.
    pub fn changes_smoothly(&self, parameter: KeyframeParameter) -> bool {
        match parameter {
            KeyframeParameter::Effect { effect, key } => self
                .effects
                .instance(effect)
                .is_some_and(|instance| instance.changes_smoothly(key)),
            KeyframeParameter::Shape(key) => self
                .shape()
                .is_some_and(|shape| shape.changes_smoothly(key)),
            KeyframeParameter::Outside(key) => self
                .outside()
                .and_then(|outside| outside.knob(key))
                .is_some_and(changes_smoothly),
            KeyframeParameter::Instrument(key) => self
                .performance()
                .and_then(|performance| performance.knob(key))
                .is_some_and(changes_smoothly),
            KeyframeParameter::Position
            | KeyframeParameter::Style(_)
            | KeyframeParameter::Mask { .. }
            | KeyframeParameter::Text(_)
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_) => true,
            KeyframeParameter::Copies(key) => copies::described(key).is_some_and(changes_smoothly),
            KeyframeParameter::Simulation(key) => {
                ParticleKnob::any(key).is_some_and(changes_smoothly)
            }
            KeyframeParameter::Physics(key) => {
                PhysicsKnob::described(key).is_some_and(changes_smoothly)
            }
        }
    }

    /// Название ручки для пользователя; у ручки эффекта — вместе с названием эффекта.
    pub fn parameter_label(&self, parameter: KeyframeParameter) -> Option<String> {
        match parameter {
            KeyframeParameter::Position => Some(knobs::POSITION.name().to_owned()),
            KeyframeParameter::Style(parameter) => {
                Some(parameter.described().knob().name().to_owned())
            }
            KeyframeParameter::Effect { effect, key } => {
                let instance = self.effects.instance(effect)?;
                let knob = instance.knob(key)?;
                Some(format!("{}: {}", instance.title(), knob.name()))
            }
            KeyframeParameter::Mask { mask, parameter } => {
                let shape = self.mask(mask)?.shape().label();
                Some(format!("{shape}: {}", parameter.described().knob().name()))
            }
            KeyframeParameter::Text(parameter) => self
                .text_presentation
                .is_some()
                .then(|| parameter.described().knob().name().to_owned()),
            KeyframeParameter::Shape(key) => Some(self.shape()?.knob(key)?.name().to_owned()),
            // Роль цвета знает только содержимое, поэтому ключи подписаны самим цветом.
            KeyframeParameter::Paint(key) => Some(Shade::from_id(key)?.label()),
            KeyframeParameter::Pin(key) => self.pins()?.knob_label(key),
            KeyframeParameter::Copies(key) => self.copies()?.knob_label(key),
            KeyframeParameter::Simulation(key) => self.simulation()?.knob_label(key),
            KeyframeParameter::Physics(key) => PhysicsKnob::label(key),
            KeyframeParameter::Outside(key) => Some(self.outside()?.find(key)?.name.clone()),
            KeyframeParameter::Instrument(key) => {
                Some(self.performance()?.knob(key)?.name().to_owned())
            }
        }
    }

    /// В чём измеряется ручка.
    pub fn parameter_unit(&self, parameter: KeyframeParameter) -> &'static str {
        let number = match parameter {
            KeyframeParameter::Position => return PIXELS,
            KeyframeParameter::Style(parameter) => parameter.described().number(),
            KeyframeParameter::Mask { parameter, .. } => parameter.described().number(),
            KeyframeParameter::Text(parameter) => parameter.described().number(),
            KeyframeParameter::Effect { .. }
            | KeyframeParameter::Shape(_)
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_)
            | KeyframeParameter::Copies(_)
            | KeyframeParameter::Simulation(_)
            | KeyframeParameter::Physics(_)
            | KeyframeParameter::Instrument(_)
            | KeyframeParameter::Outside(_) => {
                return match self.knob_of(parameter).map(Knob::kind) {
                    Some(KnobKind::Number(number)) => number.unit().suffix(),
                    _ => "",
                };
            }
        };
        number.unit().suffix()
    }

    /// Оставляет анимацию отрезка `[start, end]` шкалы клипа; его начало станет нулём.
    pub(super) fn keep_animation(&mut self, start: Time, end: Time) {
        if let Some(simulation) = self.simulation_mut() {
            // Частицам в кадре важно и то, что было до него.
            simulation.remember(start);
        }
        self.keyframes = self.keyframes.window(start, end);
        self.frames
            .change_keyframes(|keys| *keys = keys.window(start, end));
        self.effects.keep_animation(start, end);
        self.change_mask_animation(|mask| mask.keep_animation(start, end));
        self.change_text_animation(|keys| *keys = keys.window(start, end));
        self.change_knob_animation(|keys| *keys = keys.window(start, end));
        self.shift_words(Time::from_ticks(start.ticks().saturating_neg()));
    }

    /// Переставляет ключи так, чтобы каждый остался на том же кадре материала, что и в клипе
    /// `before`: материал у обоих один, а скорость разная.
    pub(super) fn follow_picture(&mut self, before: &Self) {
        let after = self.clone();
        let duration = self.duration();
        let moved = |local: Time| {
            // Края — это края: округление не должно увести с них ключ.
            if local == before.duration() {
                return duration;
            }
            let source = before.source_time_at(before.key_on_timeline(local));
            after
                .local_time(after.timeline_time_of(source))
                .clamp(Time::ZERO, duration)
        };
        self.retime_animation(&Retime::all(&moved));
        // Прошлое лежит за краем клипа, и там клип идёт с той же скоростью, что и на краю.
        let moved_past = |local: Time| {
            let at = Time::from_ticks(before.start().ticks().saturating_add(local.ticks()));
            let shown = after.timeline_time_of(before.source_time_at(at));
            Time::from_ticks(shown.ticks().saturating_sub(after.start().ticks()))
        };
        if let Some(simulation) = self.simulation_mut() {
            simulation.retime_past(&moved_past);
        }
    }

    /// Отсчитаны ли ключи иначе, чем у `was`: начало обрезали или сменили скорость, и поставленный на прежнее число ключ
    /// пришёлся бы на другой кадр. Перенос клипа, сдвиг материала под ним и правый край отсчёта не меняют.
    ///
    /// Титр, у которого отрезали начало и тут же сомкнули пустоту, от обрезанного справа не отличается ничем, кроме своих
    /// ключей: если их нет, ответ «нет».
    pub(super) fn counts_keys_otherwise(&self, was: &Self) -> bool {
        if self.speed != was.speed {
            return true;
        }
        if self.duration() == was.duration() {
            return false;
        }
        let shows_moving_material = self.has_material()
            && self.motion != ClipMotion::Hold
            && self.content_length == was.content_length;
        if shows_moving_material {
            let first_frame = |clip: &Self| clip.source_time_at(clip.start());
            first_frame(self) != first_frame(was)
        } else {
            self.start() != was.start()
        }
    }

    /// Ставит каждый ключ клипа на новое время.
    pub(super) fn retime_animation(&mut self, moved: &Retime<'_>) {
        self.keyframes.retime(moved);
        self.frames.change_keyframes(|keys| keys.retime(moved));
        self.effects.change_keyframes(|keys| keys.retime(moved));
        self.change_mask_animation(|mask| mask.retime_animation(moved));
        self.change_text_animation(|keys| keys.retime(moved));
        self.change_knob_animation(|keys| keys.retime(moved));
    }

    /// Клип вырос влево: прежние ключи остаются на своих кадрах.
    pub(super) fn shift_animation(&mut self, amount: Time) {
        self.keyframes.shift_right(amount);
        self.frames
            .change_keyframes(|keys| keys.shift_right(amount));
        self.effects.shift_animation(amount);
        self.change_mask_animation(|mask| mask.shift_animation(amount));
        self.change_text_animation(|keys| keys.shift_right(amount));
        self.change_knob_animation(|keys| keys.shift_right(amount));
        if let Some(simulation) = self.simulation_mut() {
            simulation.recall(amount);
        }
        self.shift_words(amount);
    }

    /// Останавливает анимацию на том, что видно в момент `local` шкалы клипа.
    pub(super) fn freeze_animation(&mut self, local: Time) {
        self.style = self.keyframes.evaluate_style(&self.style, local);
        self.keyframes = ClipKeyframes::default();
        self.frames.freeze_at(local);
        self.effects.freeze_at(local);
        self.change_mask_animation(|mask| mask.freeze_at(local));
        if let Some(text) = &mut self.text_presentation {
            text.freeze_at(local);
        }
        self.change_shape(|shape| shape.freeze_at(local));
        if let Some(repaint) = self.repaint_mut() {
            repaint.freeze_at(local);
        }
        self.pins.freeze_at(local);
        if let Some(copies) = &mut self.copies {
            copies.freeze_at(local);
        }
        if let Some(simulation) = self.simulation_mut() {
            simulation.freeze_at(local);
        }
        if let Some(physics) = &mut self.physics {
            physics.freeze_at(local);
        }
        self.outside.freeze_at(local);
        if let Some(performance) = self.performance_mut() {
            performance.freeze_at(local);
        }
    }

    /// Слова титра остаются на своём звуке, когда начало клипа уходит от него.
    pub(super) fn shift_words(&mut self, by: Time) {
        if let Some(text) = &mut self.text_presentation {
            text.words_mut().shift(by);
        }
    }

    fn change_text_animation(&mut self, change: impl FnOnce(&mut TextKeyframes)) {
        if let Some(text) = &mut self.text_presentation {
            change(text.keyframes_mut());
        }
    }

    /// Ключи булавок, копий, вынесенных ручек и того, что клип рисует сам: фигуры или новых цветов графики.
    fn change_knob_animation(&mut self, change: impl Fn(&mut KnobKeyframes)) {
        change(self.pins.keyframes_mut());
        if let Some(copies) = &mut self.copies {
            change(copies.keyframes_mut());
        }
        if let Some(physics) = &mut self.physics {
            change(physics.keyframes_mut());
        }
        change(self.outside.keyframes_mut());
        if let Some(shape) = self.shape_mut() {
            change(shape.keyframes_mut());
        } else if let Some(simulation) = self.simulation_mut() {
            change(simulation.keyframes_mut());
        } else if let Some(performance) = self.performance_mut() {
            change(performance.keyframes_mut());
        } else if let Some(repaint) = self.repaint_mut() {
            change(repaint.keyframes_mut());
        }
    }

    /// Все ключи лежат внутри клипа.
    pub(super) fn validate_animation(&self) -> Result<(), KeyframeError> {
        let duration = self.duration();
        self.keyframes.validate_duration(duration)?;
        self.masks.validate_duration(duration)?;
        self.silhouette.validate_duration(duration)?;
        if let Some(text) = &self.text_presentation {
            text.keyframes().validate_duration(duration)?;
        }
        if let Some(shape) = self.shape() {
            shape.keyframes().validate_duration(duration)?;
        }
        if let Some(repaint) = self.repaint() {
            repaint.keyframes().validate_duration(duration)?;
        }
        if let Some(simulation) = self.simulation() {
            simulation.keyframes().validate_duration(duration)?;
        }
        if let Some(performance) = self.performance() {
            performance.keyframes().validate_duration(duration)?;
        }
        self.pins.keyframes().validate_duration(duration)?;
        if let Some(copies) = &self.copies {
            copies.keyframes().validate_duration(duration)?;
        }
        if let Some(physics) = &self.physics {
            physics.keyframes().validate_duration(duration)?;
        }
        self.outside.keyframes().validate_duration(duration)?;
        let mut effects = self.effects.instances().iter();
        effects.try_for_each(|effect| {
            effect.keyframes().validate_duration(duration)?;
            effect.masks().validate_duration(duration)
        })
    }

    pub(super) fn upsert_key(
        &mut self,
        parameter: KeyframeParameter,
        at: Time,
        value: &KnobValue,
    ) -> Result<(), KeyframeError> {
        if at > self.duration() {
            return Err(KeyframeError::OutsideClip);
        }
        if let KeyframeParameter::Effect { effect, key } = parameter {
            let instance = self.effects.instance_mut(effect);
            let instance = instance.ok_or(KeyframeError::ParameterNotAnimated)?;
            return instance.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Shape(key) = parameter {
            return self.keyed_shape()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Paint(key) = parameter {
            return self.keyed_repaint()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Pin(key) = parameter {
            return self.keyed_pins()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Copies(key) = parameter {
            return self.keyed_copies()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Simulation(key) = parameter {
            return self.keyed_simulation()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Physics(key) = parameter {
            return self.keyed_physics()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Outside(key) = parameter {
            return self.keyed_outside()?.upsert_key(key, at, value);
        }
        if let KeyframeParameter::Instrument(key) = parameter {
            return self.keyed_performance()?.upsert_key(key, at, value);
        }
        if parameter == KeyframeParameter::Position {
            let place = place_of(value).ok_or(KeyframeError::NotFiniteValue)?;
            return self.set_path_point(at, place, Bend::default());
        }
        // Всё остальное — числа.
        let value = value.number().ok_or(KeyframeError::NotFiniteValue)?;
        match parameter {
            KeyframeParameter::Position
            | KeyframeParameter::Effect { .. }
            | KeyframeParameter::Shape(_)
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_)
            | KeyframeParameter::Copies(_)
            | KeyframeParameter::Simulation(_)
            | KeyframeParameter::Physics(_)
            | KeyframeParameter::Instrument(_)
            | KeyframeParameter::Outside(_) => Err(KeyframeError::ParameterNotAnimated),
            KeyframeParameter::Style(parameter) => {
                if StyleParameter::PLACE.contains(&parameter) {
                    // Ключ на одной оси и значит, что оси живут порознь. Путь при этом
                    // разводят явно: иначе он молча сменил бы вид.
                    if self.keyframes.path().is_animated() {
                        return Err(KeyframeError::ParameterNotAnimated);
                    }
                    self.style.separate_axes = true;
                }
                self.keyframes.numbers_mut().upsert(parameter, at, value)
            }
            KeyframeParameter::Mask { mask, parameter } => self
                .mask_mut(mask)
                .ok_or(KeyframeError::ParameterNotAnimated)?
                .upsert_key(parameter, at, value),
            KeyframeParameter::Text(parameter) => {
                // `NaN` проходит сквозь `clamp`, и его отклонит сама дорожка.
                let value = parameter.described().limits().clamp(value);
                self.text_keyframes()?.upsert(parameter, at, value)
            }
        }
    }

    pub(super) fn change_track(
        &mut self,
        parameter: KeyframeParameter,
        edit: TrackEdit,
    ) -> Result<(), KeyframeError> {
        let change = |track: &mut KeyframeTrack| edit.apply(track);
        match parameter {
            KeyframeParameter::Position => self.keyframes.path_mut().edit(edit),
            KeyframeParameter::Style(parameter) => {
                self.keyframes.numbers_mut().change(parameter, change)
            }
            KeyframeParameter::Effect { effect, key } => self
                .effects
                .instance_mut(effect)
                .ok_or(KeyframeError::ParameterNotAnimated)?
                .change_track(key, edit),
            KeyframeParameter::Mask { mask, parameter } => self
                .mask_mut(mask)
                .ok_or(KeyframeError::ParameterNotAnimated)?
                .change_track(parameter, change),
            KeyframeParameter::Text(parameter) => self.text_keyframes()?.change(parameter, change),
            KeyframeParameter::Shape(key) => self.keyed_shape()?.change_track(key, edit),
            KeyframeParameter::Paint(key) => self.keyed_repaint()?.change_track(key, edit),
            KeyframeParameter::Pin(key) => self.keyed_pins()?.change_track(key, edit),
            KeyframeParameter::Copies(key) => self.keyed_copies()?.change_track(key, edit),
            KeyframeParameter::Simulation(key) => self.keyed_simulation()?.change_track(key, edit),
            KeyframeParameter::Physics(key) => self.keyed_physics()?.change_track(key, edit),
            KeyframeParameter::Outside(key) => self.keyed_outside()?.change_track(key, edit),
            KeyframeParameter::Instrument(key) => self.keyed_performance()?.change_track(key, edit),
        }
    }

    fn text_keyframes(&mut self) -> Result<&mut TextKeyframes, KeyframeError> {
        self.text_presentation
            .as_deref_mut()
            .map(TextPresentation::keyframes_mut)
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    pub(super) fn set_constant(&mut self, parameter: KeyframeParameter, value: &KnobValue) {
        if let KeyframeParameter::Effect { effect, key } = parameter {
            if let Some(instance) = self.effects.instance_mut(effect) {
                EffectInstance::set_constant(instance, key, value);
            }
            return;
        }
        if let KeyframeParameter::Shape(key) = parameter {
            self.set_shape_constant(key, value);
            return;
        }
        if let KeyframeParameter::Paint(key) = parameter {
            if let Some(repaint) = self.repaint_mut() {
                repaint.set_constant(key, value);
            }
            return;
        }
        if let KeyframeParameter::Pin(key) = parameter {
            self.pins.set_constant(key, value);
            return;
        }
        if let KeyframeParameter::Copies(key) = parameter {
            if let Some(copies) = &mut self.copies {
                copies.set_constant(key, value);
            }
            return;
        }
        if let KeyframeParameter::Simulation(key) = parameter {
            if let Some(simulation) = self.simulation_mut() {
                simulation.set_constant(key, value);
            }
            return;
        }
        if let KeyframeParameter::Physics(key) = parameter {
            if let Some(physics) = &mut self.physics {
                physics.set_constant(key, value);
            }
            return;
        }
        if let KeyframeParameter::Instrument(key) = parameter {
            if let Some(performance) = self.performance_mut() {
                performance.set_constant(key, value);
            }
            return;
        }
        if let KeyframeParameter::Outside(key) = parameter {
            self.outside.put(key, OutsideValue::Knob(value.clone()));
            return;
        }
        if parameter == KeyframeParameter::Position {
            if let Some(place) = place_of(value) {
                (self.style.pos_x, self.style.pos_y) = (place.x, place.y);
            }
            return;
        }
        // Значение взято у этой же ручки или уже проверено: всё остальное — числа.
        let Some(value) = value.number() else {
            return;
        };
        match parameter {
            KeyframeParameter::Position
            | KeyframeParameter::Effect { .. }
            | KeyframeParameter::Shape(_)
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_)
            | KeyframeParameter::Copies(_)
            | KeyframeParameter::Simulation(_)
            | KeyframeParameter::Physics(_)
            | KeyframeParameter::Instrument(_)
            | KeyframeParameter::Outside(_) => {}
            KeyframeParameter::Style(parameter) => parameter.write(&mut self.style, value),
            KeyframeParameter::Mask { mask, parameter } => {
                if let Some(mask) = self.mask_mut(mask) {
                    mask.set_constant(parameter, value);
                }
            }
            KeyframeParameter::Text(parameter) => {
                if let Some(text) = &mut self.text_presentation {
                    text.set_constant(parameter, value);
                }
            }
        }
    }
}

fn place_of(value: &KnobValue) -> Option<MaskVector> {
    let &[x, y] = value.vector()? else {
        return None;
    };
    Some(MaskVector::new(x, y))
}

impl Project {
    /// Ставит или обновляет один ключ в шкале клипа.
    pub(crate) fn set_clip_keyframe(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
        value: impl Into<KnobValue>,
    ) -> Result<EditOutcome, ClipOpError> {
        let value = value.into();
        self.edit_animation(clip, |clip| clip.upsert_key(parameter, at, &value))
    }

    /// Убирает ключ. С последним ключом анимация кончается, а ручка остаётся на его значении:
    /// картинка не прыгает к числу, которое стояло до анимации.
    pub(crate) fn delete_clip_keyframe(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_constant(clip, parameter, |clip| {
            let track = clip.keyframe_track(parameter);
            let removed = track.and_then(|track| track.value_at(at));
            clip.change_track(parameter, TrackEdit::Remove(at))?;
            if let (Some(value), None) = (removed, clip.keyframe_track(parameter)) {
                clip.set_constant(parameter, &value);
            }
            Ok(())
        })
    }

    /// Правка, после которой меняется и постоянное значение: у общей правки оно одно на всех.
    fn edit_constant(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        edit: impl FnOnce(&mut Clip) -> Result<(), KeyframeError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let effect = match parameter {
            KeyframeParameter::Effect { effect, .. } => Some(effect),
            KeyframeParameter::Mask { mask, .. } => self.clip(clip).and_then(|clip| {
                let mut masks = clip.all_masks();
                masks.find_map(|(owner, known)| match owner {
                    MaskOwner::Effect(effect) if known.id() == mask => Some(effect),
                    MaskOwner::Effect(_) | MaskOwner::Clip | MaskOwner::Silhouette => None,
                })
            }),
            KeyframeParameter::Position
            | KeyframeParameter::Style(_)
            | KeyframeParameter::Text(_)
            | KeyframeParameter::Shape(_)
            | KeyframeParameter::Paint(_)
            | KeyframeParameter::Pin(_)
            | KeyframeParameter::Copies(_)
            | KeyframeParameter::Simulation(_)
            | KeyframeParameter::Physics(_)
            | KeyframeParameter::Instrument(_)
            | KeyframeParameter::Outside(_) => None,
        };
        match effect {
            Some(effect) => {
                self.edit_shared(clip, effect, |project| project.edit_animation(clip, edit))
            }
            None => self.edit_animation(clip, edit),
        }
    }

    /// Снимает всю анимацию ручки и оставляет её на значении `value`.
    pub(crate) fn stop_clip_animation(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        value: impl Into<KnobValue>,
    ) -> Result<EditOutcome, ClipOpError> {
        let value = value.into();
        if !value.is_finite() {
            return Err(ClipOpError::Keyframe(KeyframeError::NotFiniteValue));
        }
        self.edit_constant(clip, parameter, |clip| {
            clip.change_track(parameter, TrackEdit::Clear)?;
            clip.set_constant(parameter, &value);
            Ok(())
        })
    }

    /// Сдвигает ключи разных ручек разом. Все они остаются внутри клипа и не встают на чужие места,
    /// иначе не сдвигается ни один.
    pub(crate) fn move_clip_keyframes(
        &mut self,
        clip: ClipId,
        keys: &[(KeyframeParameter, Time)],
        by: TimeShift,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            let mut moved: Vec<KeyframeParameter> = keys.iter().map(|(one, _)| *one).collect();
            moved.sort_unstable();
            moved.dedup();
            for (_, at) in keys {
                if by.applied_to(*at) > clip.duration() {
                    return Err(KeyframeError::OutsideClip);
                }
            }
            for parameter in moved {
                let own = keys.iter().filter(|(one, _)| *one == parameter);
                let own: Vec<Time> = own.map(|(_, at)| *at).collect();
                clip.change_track(parameter, TrackEdit::Shift { keys: &own, by })?;
            }
            Ok(())
        })
    }

    /// Повторяет ключи ручки до конца клипа. `None` — после последнего ключа значение стоит.
    pub(crate) fn repeat_clip_keyframes(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        way: Option<RepeatWay>,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            if !parameter.can_repeat() {
                return Err(KeyframeError::KeyNotFound);
            }
            clip.change_track(parameter, TrackEdit::Repeat(way))
        })
    }

    /// Меняет плавность хода от ключа `at` к следующему.
    pub(crate) fn set_clip_keyframe_easing(
        &mut self,
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
        easing: Easing,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            clip.change_track(parameter, TrackEdit::Ease { at, easing })
        })
    }

    /// Правка ключей целиком удаётся или ничего не меняет.
    pub(super) fn edit_animation(
        &mut self,
        clip: ClipId,
        edit: impl FnOnce(&mut Clip) -> Result<(), KeyframeError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let mut changed = clip.clone();
        edit(&mut changed).map_err(ClipOpError::Keyframe)?;
        // Постоянное значение ручки инструмента лежит не в клипе, и по самому клипу такой правки не видно.
        let is_same_clip = changed == *clip;
        if !is_same_clip {
            *clip = changed.clone();
        }
        let is_retuned = self.adopt_instrument(&changed);
        Ok(EditOutcome::of(!is_same_clip || is_retuned))
    }
}

#[cfg(test)]
#[path = "keyframes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "knob_kinds_tests.rs"]
mod knob_kinds_tests;
