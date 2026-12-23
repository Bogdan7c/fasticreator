//! Пробы в фоне: окно не ждёт, а эффект появляется в кадре, когда проба пройдена.
use super::{Judge, Outcome, Refusal};
use crate::engine::effect_permits::EffectPermits;
use effect_catalog::{Effect, Fingerprint};
use media_engine::{effect_cost::EffectCost, playback::Wake};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};

/// Что известно об эффекте прямо сейчас.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EffectStanding {
    Checking,
    Passed(EffectCost),
    Refused(Refusal),
}

/// Эффекту отказали: об этом надо сказать.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EffectNews {
    pub(crate) effect: Arc<Effect>,
    pub(crate) refusal: Refusal,
}

enum Request {
    Judge(Arc<Effect>),
    /// Забыть прежний итог и попробовать снова.
    Again(Arc<Effect>),
}

pub(crate) struct EffectTrials {
    permits: EffectPermits,
    known: HashMap<Fingerprint, EffectStanding>,
    requests: Sender<Request>,
    answers: Receiver<(Arc<Effect>, Outcome)>,
}

impl EffectTrials {
    /// `wake` будит окно, когда готов очередной итог.
    pub(crate) fn start(judge: Box<dyn Judge>, wake: Wake) -> std::io::Result<Self> {
        let (requests, tasks) = channel();
        let (results, answers) = channel();
        std::thread::Builder::new()
            .name("effect-trials".into())
            .spawn(move || {
                // Поток заканчивается вместе с каналом: редактор закрыли.
                for request in tasks {
                    let effect = match request {
                        Request::Judge(effect) => effect,
                        Request::Again(effect) => {
                            judge.forget(&effect);
                            effect
                        }
                    };
                    let outcome = judge.judge(&effect);
                    if results.send((effect, outcome)).is_err() {
                        return;
                    }
                    wake();
                }
            })?;
        Ok(Self {
            permits: EffectPermits::default(),
            known: HashMap::new(),
            requests,
            answers,
        })
    }

    /// Просит проверить эффекты, о которых ещё ничего не известно.
    pub(crate) fn want(&mut self, effects: Vec<Arc<Effect>>) {
        for effect in effects {
            if !self.known.contains_key(&effect.fingerprint()) {
                self.send(effect, Request::Judge);
            }
        }
    }

    /// Проба, которая оборвалась, могла сорваться и не по вине эффекта.
    pub(crate) fn try_again(&mut self, effect: Arc<Effect>) {
        self.send(effect, Request::Again);
    }

    fn send(&mut self, effect: Arc<Effect>, request: fn(Arc<Effect>) -> Request) {
        let fingerprint = effect.fingerprint();
        let standing = match self.requests.send(request(effect)) {
            Ok(()) => EffectStanding::Checking,
            Err(_) => {
                let reason = "the checker has stopped".to_owned();
                EffectStanding::Refused(Refusal::NotStarted(reason))
            }
        };
        self.known.insert(fingerprint, standing);
    }

    /// Забирает готовые итоги и отдаёт отказы: разрешённые эффекты просто появятся в кадре.
    pub(crate) fn poll(&mut self) -> Vec<EffectNews> {
        let mut refused = Vec::new();
        while let Ok((effect, outcome)) = self.answers.try_recv() {
            let standing = match outcome {
                Outcome::Passed(cost) => {
                    self.permits.allow(effect.fingerprint(), cost);
                    EffectStanding::Passed(cost)
                }
                Outcome::Refused(refusal) => {
                    refused.push(EffectNews {
                        effect: Arc::clone(&effect),
                        refusal: refusal.clone(),
                    });
                    EffectStanding::Refused(refusal)
                }
            };
            self.known.insert(effect.fingerprint(), standing);
        }
        refused
    }

    pub(crate) const fn permits(&self) -> &EffectPermits {
        &self.permits
    }

    #[cfg(test)]
    pub(crate) fn is_checking(&self) -> bool {
        let mut known = self.known.values();
        known.any(|standing| *standing == EffectStanding::Checking)
    }

    /// `None`: эффекту проба не нужна.
    pub(crate) fn standing(&self, effect: &Effect) -> Option<&EffectStanding> {
        self.known.get(&effect.fingerprint())
    }
}
