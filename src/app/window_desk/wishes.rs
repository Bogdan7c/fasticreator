//! Просьбы чужих программ к окну: дорога от очереди до хозяина. Каждая сперва проверяется целиком, а потом кончается той же
//! функцией, что и действие человека: второй реализации рядом нет. Отказ означает, что в окне не изменилось ничего.
use super::super::EditorApp;
use crate::{
    session::{
        project::Asker,
        window::{WindowWish, busy_with, moved_to},
    },
    state::player::TransportAction,
};
use egui::{Context, Event};
use operations::place_name;
use protocol::Refusal;

impl EditorApp {
    /// Исполняет просьбу или говорит, почему нельзя.
    pub(in crate::app) fn fulfil(
        &mut self,
        wish: WindowWish,
        by: &Asker,
        context: &Context,
    ) -> Result<(), Refusal> {
        // Сделанное программой мгновение назад окно обязано уже видеть: иначе только что добавленный клип не нашёлся бы.
        self.follow_others();
        self.controller.check_project(by.project)?;
        match wish {
            // Указать можно и под рукой человека: ни места, ни выбора, ни показа это не меняет.
            WindowWish::Point(point) => self.point_wanted(&point, by),
            WindowWish::Show(show) => {
                self.check_rest(by, context)?;
                self.show_wanted(&show, by)
            }
            WindowWish::Play(play) => {
                self.check_rest(by, context)?;
                self.play_wanted(&play)
            }
            WindowWish::Pause(_) => {
                self.check_rest(by, context)?;
                self.look_at_player()?;
                self.apply_transport_action(TransportAction::Pause);
                Ok(())
            }
            WindowWish::Seek(seek) => {
                self.check_rest(by, context)?;
                self.seek_wanted(&seek)
            }
            WindowWish::ListenWithoutGaps(_) => {
                self.check_rest(by, context)?;
                self.listen_wanted(context)
            }
        }
    }

    /// Свободен ли человек и там ли он, где его видела программа.
    fn check_rest(&self, by: &Asker, context: &Context) -> Result<(), Refusal> {
        if let Some(busy) = self.busy_with(context) {
            return Err(busy_with(busy));
        }
        let here = place_name(self.controller.place(), self.controller.variant());
        if here == by.place {
            return Ok(());
        }
        Err(moved_to(&here))
    }
}

/// Нажал ли человек что-нибудь в этом кадре. Нажимал он, глядя на прежний, поэтому такой кадр достаётся ему одному: просьбы
/// программ исполнят в следующем, и новое он увидит раньше, чем нажмёт снова.
pub(in crate::app) fn has_person_acted(context: &Context) -> bool {
    context.input(|input| {
        let mut events = input.events.iter();
        events.any(|event| {
            matches!(
                event,
                Event::Key { pressed: true, .. }
                    | Event::PointerButton { .. }
                    | Event::Text(_)
                    | Event::Ime(_)
                    | Event::Copy
                    | Event::Cut
                    | Event::Paste(_)
                    | Event::Touch { .. }
                    | Event::AccessKitActionRequest(_)
            )
        })
    })
}
