//! Просьбы чужих программ к окну: дорога от очереди до хозяина. Каждая сперва проверяется целиком, а потом кончается той же
//! функцией, что и действие человека: второй реализации рядом нет. Отказ означает, что в окне не изменилось ничего.
use super::super::EditorApp;
use crate::{
    app::keys_in_turn,
    session::{
        project::Asker,
        window::{WindowWish, busy_with, moved_to},
    },
    state::player::TransportAction,
};
use egui::{Context, Event};
use operations::place_name;
use protocol::{Refusal, window::WindowBusy};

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
            WindowWish::Play(play) => {
                self.take_player(context)?;
                self.check_place(by)?;
                self.play_wanted(&play)
            }
            WindowWish::Seek(seek) => {
                self.take_player(context)?;
                self.check_place(by)?;
                self.seek_wanted(&seek)
            }
            // Остановить просят то, что звучит, где бы человек ни был.
            WindowWish::Pause => {
                self.take_player(context)?;
                self.apply_transport_action(TransportAction::Pause);
                Ok(())
            }
            // Запись начинают с подписи, `announce_recording`: сразу её не начать.
            WindowWish::Record(_) => Err(busy_with(WindowBusy::VoiceRecording)),
            WindowWish::StopRecording => self.stop_recording_wanted(by),
        }
    }

    /// Свободен ли человек и есть ли чем играть.
    fn take_player(&mut self, context: &Context) -> Result<(), Refusal> {
        self.wait_for_person(context)?;
        self.look_at_player()
    }

    /// Не занят ли человек.
    pub(super) fn wait_for_person(&self, context: &Context) -> Result<(), Refusal> {
        let busy = self.busy_with(context);
        busy.map_or(Ok(()), |busy| Err(busy_with(busy)))
    }

    /// Там ли человек, где его видела программа: время отсчитывают от начала открытого монтажа.
    pub(super) fn check_place(&self, by: &Asker) -> Result<(), Refusal> {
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
    // Нажатие, которое ещё ждёт своего кадра, сделано: правка программы перед ним подменила бы то, на что смотрел человек.
    keys_in_turn::is_waiting(context)
        || context.input(|input| {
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
