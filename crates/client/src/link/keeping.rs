//! Поток, который возвращает оборвавшуюся связь.
use super::{
    News, Return, Shared,
    state::{Over, Phase},
};
use crate::Error;
use protocol::{Gap, Resume, Welcome};
use std::{
    io,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

/// Перерывы между попытками растут от первого к последнему. Не настройки: сколько пытаться всего, решает
/// [`Settings::reconnect_for`](crate::Settings::reconnect_for), а чаще стучаться в закрытую дверь незачем.
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const LONGEST_PAUSE: Duration = Duration::from_secs(2);

/// Новостей ждут без срока; число лишь держит сон конечным.
const UNTIL_THE_BELL: Duration = Duration::from_secs(3600);

pub(super) fn start(shared: &Arc<Shared>) -> io::Result<()> {
    let shared = Arc::clone(shared);
    let keeping = move || {
        while shared.wait_for_a_break() {
            shared.bring_back();
        }
    };
    let thread = thread::Builder::new().name("editor-link-keeper".to_owned());
    thread.spawn(keeping).map(drop)
}

impl Shared {
    /// `false` — разговор закончен.
    fn wait_for_a_break(&self) -> bool {
        loop {
            let until = Instant::now() + UNTIL_THE_BELL;
            let state = self.wait_while(self.state(), until, |state| {
                matches!(state.phase, Phase::Here | Phase::Arriving)
            });
            match state.phase {
                Phase::Away => return true,
                Phase::Over(_) => return false,
                Phase::Here | Phase::Arriving => {}
            }
        }
    }

    fn bring_back(self: &Arc<Self>) {
        let until = Instant::now() + self.settings.reconnect_for;
        let mut pause = FIRST_PAUSE;
        let former = self.state().welcome.clone();
        loop {
            match self.return_to(former.as_ref()) {
                Ok(()) => return,
                Err(Error::Refused(refusal)) if !refusal.may_retry() => {
                    return self.finish(Over::Refused(refusal));
                }
                Err(Error::Closed) => return,
                Err(_) if Instant::now() >= until => return self.finish(Over::Lost),
                Err(_) => {}
            }
            let again = Instant::now() + pause;
            drop(self.wait_while(self.state(), again, |state| {
                !matches!(state.phase, Phase::Over(_))
            }));
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    fn return_to(self: &Arc<Self>, former: Option<&Welcome>) -> Result<(), Error> {
        let resume = former.map(|former| Resume {
            session: former.session.clone(),
            client: former.client,
        });
        let (turn, welcome) = self.come_in(resume)?;
        let is_same_kernel = former.is_some_and(|former| former.session == welcome.session);
        let is_same_client = former.is_some_and(|former| former.client == welcome.client);
        {
            let mut state = self.state();
            if !is_same_kernel {
                state.listening.start_over();
            }
            // Что стало с работами, пока связи не было, скажет положение дел.
            state.gaps += 1;
            state
                .news
                .push(News::Back(if is_same_kernel && is_same_client {
                    Return::SamePlace
                } else {
                    Return::Anew
                }));
        }
        let begun = self.subscribe_on(turn)?.ok_or(Error::Disconnected)?;
        if !is_same_kernel {
            let mut state = self.state();
            let topics = state.listening.wanted_topics();
            // Прежние события остались в прежнем ядре: всё, что программа знала, она перечитает.
            state.news.push(News::Gap(Gap {
                lost: None,
                topics,
                resume_after: begun.from,
                project: Some(welcome.project),
            }));
        }
        self.changed.notify_all();
        Ok(())
    }
}
