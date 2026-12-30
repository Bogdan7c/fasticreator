//! След выбранного: та же ли это вещь, на которую показал человек.
//!
//! Почти у всего есть собственный номер, и он вещь не переживает. А точку пути зовут по порядку, ключ — по времени: убрали соседа или
//! сдвинули дорожку, и на том же месте стоит уже другое. Поэтому окно помнит, как это место выглядело при выборе, и сверяет его с
//! нынешним после каждой правки, чья бы она ни была. Место занял сосед — выбор кончается.
use super::{EditorApp, window_controller::ShownVersion};
use crate::{
    model::{
        ids::EffectId,
        mask::Contour,
        project::{Clip, Place},
        shape::PenPath,
    },
    state::{
        effect_choice::ChosenEffect,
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
    nameless: Option<Nameless>,
}

/// Чем была вещь без собственного номера.
#[derive(Debug, Clone)]
enum Nameless {
    /// Клип, чьи ключи выбраны.
    Keys(Box<Clip>),
    /// Путь, точка которого выбрана, каким его видно на кадре. У ключей формы он бывает разным, и число точек тоже.
    Knot(PenPath),
    /// Контур маски, точка которого выбрана.
    MaskPoint(Contour),
    /// Правка, которая легла на место предложенной. `None` — ещё ни одна.
    Offer(Option<EffectId>),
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
        // Слова могут быть спрятаны за другой вкладкой: вернутся на экран — вернётся и цель.
        if last == LastChoice::Nothing {
            self.choice_trace = None;
            return;
        }
        let turn = self.state.choice_turn();
        let (version, place) = (self.controller.shown_version(), self.controller.place());
        let known = self.choice_trace.take().filter(|known| known.turn == turn);
        // Путь меняется и без правок: курсор ушёл к другому ключу формы.
        let is_steady = !matches!(last, LastChoice::Knot { .. });
        let is_seen = |known: &ChoiceTrace| known.version == version && known.place == place;
        // Жест ещё может вернуть всё назад: судят по тому, чем он кончится.
        let is_held = self.controller.gesture_active();
        let can_wait = |known: &ChoiceTrace| is_held || is_steady && is_seen(known);
        if known.as_ref().is_some_and(can_wait) {
            self.choice_trace = known;
            return;
        }
        let trace = ChoiceTrace {
            turn,
            version,
            place,
            nameless: self.nameless(last),
        };
        let is_same = known.is_none_or(|known| self.is_same_thing(last, &known, &trace));
        if is_held || is_same && self.is_there(last) {
            self.choice_trace = Some(trace);
        } else {
            self.state.drop_choice();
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
            LastChoice::Effect {
                clip,
                effect: effect @ ChosenEffect::Offered,
            } => Some(Nameless::Offer(self.placed_effect(clip, effect))),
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
                let mut keys = self.state.timeline.keys.selected().iter();
                keys.all(|key| {
                    let (parameter, at) = (key.parameter, key.at);
                    now.keeps_key(was, parameter, at)
                        && (is_here || now.shares_key(was, parameter, at))
                })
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
            // Предложенная легла на клип — это всё ещё она. А легшую убрали, и на её месте другая или снова предложение.
            (Nameless::Offer(was), Some(Nameless::Offer(now))) => was.is_none() || was == now,
            // Клипа или пути больше нет.
            _ => false,
        }
    }
}
