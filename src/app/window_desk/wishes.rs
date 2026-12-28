//! Просьбы чужих программ к окну. Каждая сперва проверяется целиком, а потом кончается той же функцией, что и действие человека:
//! второй реализации рядом нет. Отказ означает, что в окне не изменилось ничего.
use super::super::EditorApp;
use crate::{
    session::{
        project::Asker,
        window::{WindowWish, busy_with},
    },
    state::{
        EditorInputZone,
        delete_aim::{DeleteHold, DeleteTarget},
        player::TransportAction,
    },
};
use egui::Context;
use protocol::{ClientId, Refusal, window::RangeChoice};

/// Чем человек управлял до просьбы: клавиши и Delete у него отбирать нельзя.
struct Hand {
    hold: DeleteHold,
    zone: EditorInputZone,
}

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
        if let Some(busy) = self.busy_with(context)
            && wish.is_stopped_by(busy)
        {
            return Err(busy_with(busy));
        }
        match wish {
            WindowWish::Show(show) => self.show_wanted(&show, by.client),
            WindowWish::Select(choice) => self.choose_wanted(choice, by.client, context),
            WindowWish::Range(choice) => self.range_wanted(&choice, by.client),
            WindowWish::Play(play) => self.play_wanted(&play),
            WindowWish::Pause => {
                self.look_at_player()?;
                self.apply_transport_action(TransportAction::Pause);
                Ok(())
            }
            WindowWish::Seek(seek) => self.seek_wanted(&seek),
            WindowWish::ListenWithoutGaps => {
                self.with_the_hand_kept(by.client, |app| app.listen_wanted(context))
            }
        }
    }

    /// Делает то, что меняет выбранное, и возвращает человеку его клавиши: Delete целит туда же, куда целил, пока он сам не
    /// щёлкнет.
    pub(super) fn with_the_hand_kept<T>(
        &mut self,
        by: ClientId,
        how: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let held = self.state.delete_hold().cloned();
        let hand = Hand {
            hold: held.unwrap_or_else(|| DeleteHold {
                target: self.delete_aim(),
                seat: self.controller.seat(),
                chosen_by: String::new(),
            }),
            zone: self.state.input_zone(),
        };
        let done = how(self);
        self.return_hand(hand, by);
        done
    }

    fn return_hand(&mut self, hand: Hand, by: ClientId) {
        // Таблицу, в которой работал человек, могли закрыть: клавиши без хозяина остались бы мёртвыми.
        let is_table_gone = self.state.tables.open_table().is_none();
        let zone = match hand.zone {
            EditorInputZone::Table if is_table_gone => EditorInputZone::Timeline,
            zone => zone,
        };
        self.state.keep_hand(zone, None);
        let is_same_montage = self.controller.seat().sees_montage_of(hand.hold.seat);
        let now = self.delete_aim();
        let is_nothing = now == DeleteTarget::Nothing;
        if now == hand.hold.target && (is_same_montage || is_nothing) {
            // Выбрано то же, что выбирал человек: держать нечего.
            return;
        }
        let chosen_by = self.name_of_client(by);
        let what = match (is_same_montage, is_nothing) {
            (false, _) => "opened this place",
            (true, true) => "cleared the selection",
            (true, false) => "selected this",
        };
        let then = match (&hand.hold.target, is_same_montage) {
            (DeleteTarget::Nothing, _) => "Click it yourself before you delete it.",
            (_, true) => "Delete still works on what you selected yourself.",
            (_, false) => "Delete does nothing here until you click.",
        };
        self.state.notify(format!("“{chosen_by}” {what}. {then}"));
        let hold = DeleteHold {
            chosen_by,
            ..hand.hold
        };
        self.state.keep_hand(zone, Some(hold));
    }

    /// Имя, которым владелец назвал программу: её собственным словам о себе верить незачем.
    fn name_of_client(&self, client: ClientId) -> String {
        let connectors = self.door_view().connectors.into_iter();
        let mut known = connectors.filter(|known| known.people.contains(&client));
        let known = known.next().map(|known| known.connector.name);
        known.unwrap_or_else(|| "A program".to_owned())
    }

    fn range_wanted(&mut self, choice: &RangeChoice, by: ClientId) -> Result<(), Refusal> {
        let range = match choice {
            RangeChoice::Span(span) => Some(self.span_of(span, "choose.span")?),
            RangeChoice::Nothing => None,
        };
        self.with_the_hand_kept(by, |app| match range {
            Some(range) => app.state.select_range(range),
            None => app.state.timeline.range.clear(),
        });
        Ok(())
    }
}
