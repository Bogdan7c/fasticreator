//! Баланс звука глазами окна: заказать службе [`sound.balance`](crate::session::works::balance), показать ход и сказать, что вышло.
use super::EditorApp;
use crate::{
    model::{project::SequenceId, sound_care::LoudnessTarget},
    session::works::balance::{BALANCE, BalanceInput, LOUDNESS},
    ui::notices,
};
use kernel::ProjectTurn;
use protocol::{JobId, JobState, Value, VariantId};

/// Баланс, которого ждёт человек.
#[derive(Clone, Copy, Debug)]
pub(super) struct AwaitedBalance {
    job: JobId,
    target: LoudnessTarget,
    project: ProjectTurn,
    variant: VariantId,
}

impl EditorApp {
    pub(super) fn balance_sound(&mut self, target: LoudnessTarget) {
        // Общий выход принадлежит всему монтажу, а не составному клипу.
        if self.controller.place().sequence == SequenceId::Root {
            self.order_balance(target, self.controller.variant());
        }
    }

    fn order_balance(&mut self, target: LoudnessTarget, variant: VariantId) {
        self.stop_balance();
        let project = self.controller.project_turn();
        // Что окно уже слышало, службе слушать незачем.
        let heard = &self.engine_ports.tools().heard;
        heard.learn(project, self.sound.hearing());
        let input = BalanceInput::of(target.lufs(), variant);
        match self.controller.order(BALANCE, &input) {
            Ok(job) => {
                self.balance = Some(AwaitedBalance {
                    job,
                    target,
                    project,
                    variant,
                });
            }
            Err(refusal) => self.state.notify(notices::work_refusal_text(&refusal)),
        }
    }

    pub(super) fn stop_balance(&mut self) {
        if let Some(awaited) = self.balance.take() {
            self.controller.stop_work(awaited.job);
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
        let Some(awaited) = self.balance else { return };
        if awaited.project != self.controller.project_turn() {
            // Ядро уже остановило её вместе с прежним проектом.
            self.balance = None;
            return;
        }
        let state = self.controller.work_state(awaited.job);
        if !state.is_over() {
            let share = match state {
                JobState::Running { progress } => progress.unwrap_or_default(),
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
            // Пока считали, монтаж зазвучал иначе: человек ждёт баланса нынешнего.
            JobState::Outdated => {
                self.order_balance(awaited.target, awaited.variant);
                // Место отсчёта не пропадает с экрана и на кадр.
                self.state.balance_progress = self.balance.map(|_| 0.0);
            }
            JobState::Failed { refusal } => {
                self.state.notify(notices::work_refusal_text(&refusal));
            }
            _ => {}
        }
    }
}
