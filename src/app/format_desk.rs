//! Пробы записи в окне настроек: просьбы к службам `cache.measure` и `proxy.try` и что показать, пока до них не дошла очередь.
//!
//! Пробует и помнит итоги служба, а здесь лишь то, о чём попросил человек.
use super::EditorApp;
use crate::{
    engine::ahead::proxies::ProxyWriting,
    session::{
        services::ahead::{
            films::{Measuring as Underway, Tried},
            measure::{MEASURE, MeasureInput},
            tries::{TRY, TryInput},
        },
        works::Ticket,
    },
    state::settings_window::{Measuring, RecipeCheck},
    ui::notices,
};
use kernel::reasons;
use media_engine::films::FilmFormat;
use protocol::JobState;

#[derive(Default)]
pub(super) struct FormatDesk {
    measure: Option<Ticket>,
    trying: Option<AskedTry>,
}

/// Проба записи, о которой попросили.
struct AskedTry {
    writing: ProxyWriting,
    ticket: Ticket,
}

impl EditorApp {
    /// Пробует все форматы заново. Прежние числа видны, пока не готовы новые.
    pub(super) fn measure_formats(&mut self) {
        if self.measuring().is_some() {
            return;
        }
        // Помощник у всех один, и человек ждёт его сейчас.
        self.cache_desk.stop();
        let ticket = self.controller.order(MEASURE, &MeasureInput::default());
        self.formats.measure = Some(ticket);
    }

    /// Страница показывает числа этого компьютера, поэтому первый раз их снимают без просьбы. Не вышло — второй раз сами не просят.
    pub(super) fn learn_formats(&mut self) {
        if self.formats.measure.is_none() && self.format_trials.is_blank() {
            self.measure_formats();
        }
    }

    /// Как идут пробы. `None` — их нет.
    pub(super) fn measuring(&self) -> Option<Measuring> {
        let known = self.engine_ports.ahead().films.measuring();
        if let Some(Underway { format, left }) = known {
            return Some(Measuring { format, left });
        }
        let ticket = self.formats.measure.as_ref()?;
        let is_waiting = !self.controller.work_state(ticket).is_over();
        is_waiting.then_some(Measuring {
            format: None,
            left: FilmFormat::ALL.len(),
        })
    }

    /// Пробует запись, которую человек выбрал для копий.
    pub(super) fn try_proxy_format(&mut self) {
        let writing = self.workspace.settings().proxies.rules().writing;
        let ticket = self.controller.order(TRY, &TryInput {});
        self.formats.trying = Some(AskedTry { writing, ticket });
    }

    /// Что известно о записи, которая выбрана сейчас. `None` — её не пробовали.
    pub(super) fn recipe_check(&self) -> Option<RecipeCheck> {
        let writing = self.workspace.settings().proxies.rules().writing;
        let known = self.engine_ports.ahead().films.tried(&writing);
        let known = known.map(|tried| match tried {
            Tried::Works(trial) => RecipeCheck::Works(trial),
            Tried::Fails(failure) => RecipeCheck::Fails(notices::helper_failure_text(&failure)),
        });
        let asked = self.formats.trying.as_ref();
        let Some(asked) = asked.filter(|asked| asked.writing == writing) else {
            return known;
        };
        match self.controller.work_state(&asked.ticket) {
            JobState::Running { .. } => Some(RecipeCheck::Working),
            state if !state.is_over() => Some(RecipeCheck::Waiting),
            // Проба не началась или сорвалась: о записи сказать нечего, а почему — человек должен узнать, даже если прежний ответ ещё помнят.
            JobState::Failed { refusal }
                if refusal.reason.as_deref() != Some(reasons::PROXY_NOT_WRITTEN) =>
            {
                let why = self.controller.refusal_text(&refusal);
                Some(RecipeCheck::Unfinished(why))
            }
            _ => known,
        }
    }

    /// Бросает пробы, о которых просили.
    #[cfg(test)]
    pub(super) fn stop_measuring(&self) {
        if let Some(ticket) = &self.formats.measure {
            self.controller.stop_work(ticket);
        }
    }

    /// Ждёт ли человек пробу прямо сейчас: работа впрок ей уступает.
    pub(super) fn awaits_trials(&self) -> bool {
        let trying = self.formats.trying.as_ref().map(|asked| &asked.ticket);
        let mut asked = self.formats.measure.iter().chain(trying);
        asked.any(|ticket| !self.controller.work_state(ticket).is_over())
    }
}
