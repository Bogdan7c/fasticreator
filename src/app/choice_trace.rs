//! След выбранного: та же ли это вещь, на которую показал человек.
//!
//! Почти у всего есть собственный номер, и он вещь не переживает. А точку пути зовут по порядку, ключ — по времени: убрали соседа или
//! сдвинули дорожку, и на том же месте стоит уже другое. Поэтому окно помнит, как это место выглядело при выборе, и сверяет его с
//! нынешним после каждой правки, чья бы она ни была. Место занял сосед — выбор кончается.
use super::{EditorApp, window_controller::ShownVersion};
use crate::{
    editor::CommandOutcome,
    model::{
        difference::DocumentObject,
        mask::Contour,
        project::{Clip, Place},
        shape::PenPath,
        time::Time,
    },
    state::{
        effect_choice::{ChosenEffect, is_correction},
        last_choice::{ChoiceTurn, LastChoice},
    },
};

#[derive(Debug, Clone)]
pub(super) struct ChoiceTrace {
    /// Который это выбор по счёту.
    turn: ChoiceTurn,
    /// С какой версией проекта его сверяли последней.
    version: ShownVersion,
    /// Где на него смотрели: у формата кадра и вида графики ключи бывают свои.
    place: Place,
    /// Миг, который показывал плеер: форма и контур с ключами в другой миг другие, и точек в них бывает больше или меньше.
    moment: Time,
    nameless: Option<Nameless>,
}

/// Чем была вещь без собственного номера.
#[derive(Debug, Clone)]
enum Nameless {
    /// Клип, чьи ключи выбраны.
    Keys(Box<Clip>),
    /// Путь, точка которого выбрана, каким его видно на кадре.
    Knot(PenPath),
    /// Контур маски, точка которого выбрана.
    MaskPoint(Contour),
}

impl EditorApp {
    /// Раз в кадр и вокруг каждой правки: исчезнувшее перестаёт быть целью сразу и не станет ею снова, даже если вернётся повтором.
    pub(super) fn settle_choice(&mut self) {
        // Ключи под рукой показаны не там, где стоят в проекте. Когда рука их отпустит, след начнётся заново.
        if self.state.timeline.keys.drag().is_some() {
            self.choice_trace = None;
            return;
        }
        let last = self.state.last_choice();
        if last == LastChoice::Nothing {
            self.choice_trace = None;
            return;
        }
        let turn = self.state.choice_turn();
        let (version, place) = (self.controller.shown_version(), self.controller.place());
        let known = self.choice_trace.take().filter(|known| known.turn == turn);
        let moment = self.seen_moment();
        let is_point = matches!(last, LastChoice::Knot { .. } | LastChoice::MaskPoint { .. });
        let is_seen = |known: &ChoiceTrace| {
            let is_same_shape = !is_point || known.moment == moment;
            known.version == version && known.place == place && is_same_shape
        };
        // Жест ещё может вернуть всё назад: судят по тому, чем он кончится.
        let is_held = self.controller.gesture_active();
        let can_wait = |known: &ChoiceTrace| is_held || is_seen(known);
        if known.as_ref().is_some_and(can_wait) {
            self.choice_trace = known;
            return;
        }
        let trace = ChoiceTrace {
            turn,
            version,
            place,
            moment,
            nameless: self.nameless(last),
        };
        let is_same = known.is_none_or(|known| self.is_same_thing(last, &known, &trace));
        // Путь и контур уже прочитаны: собирать их второй раз ради одного числа точек незачем.
        let is_there = || match (&trace.nameless, last) {
            (Some(Nameless::Knot(path)), LastChoice::Knot { index, .. }) => {
                index < path.points().len()
            }
            (Some(Nameless::MaskPoint(contour)), LastChoice::MaskPoint { index, .. }) => {
                index < contour.points().len()
            }
            _ => self.is_there(last),
        };
        if is_held || is_same && is_there() {
            self.choice_trace = Some(trace);
        } else {
            self.state.drop_choice();
        }
    }

    /// Жест до документа не дошёл: его отменили, отказало ядро или чужая правка убрала то, что он вёл. Выбор, который он наставил,
    /// кончается вместе с ним: под номером, данным новой точке, снова стоит прежняя. Клип, маску и другое с собственным номером ни с
    /// чем не спутать: были они и до жеста — они и подсвечены по-прежнему.
    pub(super) fn end_choice_of_gesture(&mut self) {
        if self.state.choice_turn() == self.turn_before_gesture {
            return;
        }
        let last = self.state.last_choice();
        if last.is_nameless() || !self.is_there(last) {
            self.choice_trace = None;
            self.state.drop_choice();
        }
    }

    /// Кадр нарисован. Библиотеку или вкладку спрятали — выбранное в ней больше не цель, и само оно целью не вернётся.
    pub(super) fn end_choice_put_out_of_sight(&mut self) {
        let is_in_library = matches!(
            self.state.last_choice(),
            LastChoice::Words | LastChoice::Card(_)
        );
        if is_in_library && self.state.has_choice_left_sight() {
            self.state.drop_choice();
        }
    }

    /// От ручки легла коррекция, которую только предлагали: дальше она выбрана под своим номером.
    pub(super) fn follow_landed_offer(&mut self, done: &CommandOutcome) {
        let LastChoice::Effect {
            clip,
            effect: ChosenEffect::Offered,
        } = self.state.last_choice()
        else {
            return;
        };
        if self.answers_late() || self.controller.gesture_active() {
            return;
        }
        let created: Vec<_> = done.created().collect();
        let known = self.controller.document().clip(clip);
        let mut effects = known
            .into_iter()
            .flat_map(|clip| clip.effects().instances());
        let landed = effects.find(|effect| {
            is_correction(effect) && created.contains(&DocumentObject::Effect(effect.id()))
        });
        if let Some(landed) = landed.map(|effect| effect.id()) {
            self.state.offer_landed(clip, landed);
        }
    }

    /// `None` — у выбранного есть собственный номер, или его больше нет.
    fn nameless(&self, last: LastChoice) -> Option<Nameless> {
        let document = self.controller.document();
        match last {
            LastChoice::Keys => {
                let owner = self.state.timeline.keys.last_selected()?.clip;
                let owner = document.clip(owner)?.clone();
                Some(Nameless::Keys(Box::new(owner)))
            }
            LastChoice::Knot { clip, .. } => {
                self.seen_path(document.clip(clip)?).map(Nameless::Knot)
            }
            LastChoice::MaskPoint { mask, .. } => {
                let contour = self.seen_contour(self.edited_clip()?, mask);
                contour.map(Nameless::MaskPoint)
            }
            LastChoice::Clips
            | LastChoice::Transition(_)
            | LastChoice::Marker(_)
            | LastChoice::Notes
            | LastChoice::Mask(_)
            | LastChoice::Pin { .. }
            | LastChoice::Effect { .. }
            | LastChoice::Zone { .. }
            | LastChoice::Force { .. }
            | LastChoice::Tracked(_)
            | LastChoice::Card(_) => None,
            // Отрезок — само время, а не то, что под ним. Слово узнают по месту в файле и на монтаже сразу.
            LastChoice::Range | LastChoice::Words => None,
            // Убирают всегда последнюю точку, а в таблице не убирают ничего: по номеру здесь не зовут.
            LastChoice::Contour | LastChoice::PenPath | LastChoice::TableCells => None,
            LastChoice::Nothing => None,
        }
    }

    fn is_same_thing(&self, last: LastChoice, was: &ChoiceTrace, now: &ChoiceTrace) -> bool {
        let is_here = was.place == now.place;
        let Some(was) = &was.nameless else {
            return true;
        };
        match (was, &now.nameless) {
            // Там, где выбрали, у ключа могли поменять значение. В другом формате другое значение — это другой ключ.
            (Nameless::Keys(was), Some(Nameless::Keys(now))) => {
                let selected = self.state.timeline.keys.selected().iter();
                let keys: Vec<_> = selected.map(|key| (key.parameter, key.at)).collect();
                let has_same = |&(parameter, at): &_| now.shares_key(was, parameter, at);
                now.keeps_keys(was, &keys) && (is_here || keys.iter().all(has_same))
            }
            (Nameless::Knot(was), Some(Nameless::Knot(now))) => {
                let LastChoice::Knot { index, .. } = last else {
                    return false;
                };
                now.keeps_point(was, index)
            }
            (Nameless::MaskPoint(was), Some(Nameless::MaskPoint(now))) => {
                let LastChoice::MaskPoint { index, .. } = last else {
                    return false;
                };
                now.keeps_point(was, index)
            }
            // Клипа или пути больше нет.
            _ => false,
        }
    }
}
