//! Баланс звука глазами окна: заказать службе [`sound.balance`](crate::session::services::balance), показать ход и сказать, что вышло.
use super::EditorApp;
use crate::{
    model::{project::SequenceId, sound_care::LoudnessTarget},
    session::{
        services::balance::{BALANCE, BalanceInput, LOUDNESS},
        works::{Former, Pursuit, Ticket},
    },
    ui::notices,
};
use kernel::ProjectTurn;
use protocol::{JobState, Value};

/// Баланс, которого ждёт человек.
#[derive(Clone, Debug)]
pub(super) struct AwaitedBalance {
    work: Ticket,
    project: ProjectTurn,
}

impl EditorApp {
    pub(super) fn balance_sound(&mut self, target: LoudnessTarget) {
        // Общий выход принадлежит всему монтажу, а не составному клипу.
        if self.controller.place().sequence != SequenceId::Root {
            return;
        }
        self.stop_balance();
        let variant = self.controller.variant();
        let input = BalanceInput::of(target.lufs(), variant);
        // Пока считают, монтаж может зазвучать иначе: человек ждёт баланса нынешнего.
        let former = Former::Unnamed;
        let pursuit = Pursuit { variant, former };
        self.balance = Some(AwaitedBalance {
            work: self.controller.pursue(BALANCE, &input, pursuit),
            project: self.controller.project_turn(),
        });
    }

    pub(super) fn stop_balance(&mut self) {
        if let Some(awaited) = self.balance.take() {
            self.controller.stop_work(&awaited.work);
        }
    }

    /// Правку отменили посреди расчёта: новая запись истории отняла бы возврат.
    pub(super) fn stop_balance_for_redo(&mut self) {
        if self.balance.is_some() {
            self.stop_balance();
            self.state
                .notify(notices::BALANCE_STOPPED_BY_UNDO.to_owned());
        }
    }

    /// Раз в кадр: ход работы и её конец. Кадр нужен только рисунку, сама работа его не ждёт.
    pub(super) fn follow_sound_balance(&mut self) {
        self.state.balance_progress = None;
        let Some(awaited) = self.balance.clone() else {
            return;
        };
        if awaited.project != self.controller.project_turn() {
            // Ядро уже остановило её вместе с прежним проектом.
            self.balance = None;
            return;
        }
        let state = self.controller.work_state(&awaited.work);
        if !state.is_over() {
            let share = match state {
                JobState::Running { progress } | JobState::Publishing { progress } => {
                    progress.unwrap_or_default()
                }
                _ => 0.0,
            };
            self.state.balance_progress = Some(share);
            return;
        }
        self.balance = None;
        match state {
            JobState::Done { result } => {
                self.follow_others();
                let loudness = result.as_ref().and_then(|told| told.get(LOUDNESS));
                let loudness = loudness.and_then(Value::as_f64).unwrap_or_default();
                self.state.notify(notices::balanced_text(loudness));
            }
            JobState::Failed { refusal } => {
                self.state.notify(self.controller.refusal_text(&refusal));
            }
            _ => {}
        }
    }
}
