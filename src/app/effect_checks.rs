//! Проба незнакомых эффектов глазами окна: пояснение в инспекторе, сообщение об отказе и просьба проверить снова. Пробует их служба `effect.check`, и что она узнала,
//! окно спрашивает у её памяти ([`KnownEffects`]).
use super::EditorApp;
use crate::model::motion::MotionKind;
use crate::{
    effect_library::Snapshot,
    effect_trial::{EffectNews, EffectStanding, KnownEffects, unfamiliar_effects},
    model::{creative::EffectKind, project::Project},
    session::{
        services::ahead::effects::{CHECK, CheckInput},
        works::Ticket,
    },
    state::effect_note::{EffectAction, EffectNote, EffectSubject},
    ui::notices,
};
use effect_catalog::Effect;
use media_engine::{effect_cost::EffectCost, timeline::PixelSize};
use protocol::JobState;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

#[derive(Default)]
pub(super) struct EffectChecks {
    /// Папка эффектов, какой её в последний раз взяла библиотека.
    folder: Arc<Snapshot>,
    /// До которого итога об отказах уже сказано.
    told: u64,
    /// О чём человек попросил снова. Пока просьба не кончилась, прежний отказ уже ничего не значит.
    asked: Vec<AskedAgain>,
}

struct AskedAgain {
    effect: Arc<Effect>,
    /// Сколько итогов было до просьбы.
    before: u64,
    ticket: Ticket,
}

impl EffectChecks {
    /// Другая ли это папка. О переменах на других полках библиотеке эффектов знать незачем.
    pub(super) fn is_new(&mut self, found: &Arc<Snapshot>) -> bool {
        let before = std::mem::replace(&mut self.folder, Arc::clone(found));
        !Arc::ptr_eq(&before, found)
    }

    /// Что сказать об эффекте. `None`: проба ему не нужна.
    pub(super) fn standing(&self, known: &KnownEffects, effect: &Effect) -> Option<EffectStanding> {
        if self.is_asked(effect) {
            return Some(EffectStanding::Checking);
        }
        known.standing(effect)
    }

    /// Ждут ли ещё ответа на просьбу проверить его снова.
    pub(super) fn is_asked(&self, effect: &Effect) -> bool {
        let mut asked = self.asked.iter();
        asked.any(|own| own.effect.fingerprint() == effect.fingerprint())
    }

    /// Кому отказали с прошлого раза.
    fn news(&mut self, known: &KnownEffects) -> Vec<EffectNews> {
        let (news, last) = known.refused_since(self.told);
        self.told = last;
        news
    }
}

impl EditorApp {
    /// Просит проверить эффект заново: проба, которая оборвалась, могла сорваться и не по его вине.
    pub(super) fn check_effect_again(&mut self, effect: &Arc<Effect>) {
        // Второе нажатие, пока первое ещё в деле, ничего не меняет.
        if self.effect_checks.is_asked(effect) {
            return;
        }
        self.effect_checks.asked.push(AskedAgain {
            effect: Arc::clone(effect),
            before: self.engine_ports.ahead().effects.edition(),
            ticket: self.controller.order(CHECK, &CheckInput::of(effect)),
        });
    }

    /// Забывает просьбы, которые кончились. Чем кончилась проба, знает память службы, а своими словами окно говорит только о просьбе, до которой дело не дошло.
    fn follow_asked_checks(&mut self) {
        let known = &self.engine_ports.ahead().effects;
        let mut unanswered = Vec::new();
        self.effect_checks.asked.retain(|own| {
            let state = self.controller.work_state(&own.ticket);
            if let JobState::Failed { refusal } = &state
                && known.settled_since(&own.effect, own.before).is_none()
            {
                unanswered.push(self.controller.refusal_text(refusal));
            }
            !state.is_over()
        });
        for text in unanswered {
            self.state.notify(text);
        }
    }

    /// Обновляет пояснения к эффектам и переходам выбранных клипов: о других в окне не говорится.
    pub(super) fn follow_effect_trials(&mut self) {
        let known = self.engine_ports.ahead().effects.clone();
        self.follow_asked_checks();
        let news = self.effect_checks.news(&known);
        self.follow_own_trials();
        let document = self.controller.document();
        if !news.is_empty() {
            // Об эффекте из папки, которого в монтаже нет, говорит сама библиотека.
            let used = unfamiliar_effects(document);
            let refused = news.iter().filter(|news| used.contains(&news.effect));
            // Один отказ — одно сообщение: негодный эффект мог лежать на сотне клипов.
            let names = refused.map(|news| news.effect.name()).collect();
            if let Some(text) = notices::refused_effects_text(names) {
                self.state.notify(text);
            }
        }
        let selection = self.state.selection();
        let selected = selection.clips();
        let clips = selected.iter().filter_map(|clip| document.clip(*clip));
        let instances = clips.flat_map(|clip| clip.effects().instances());
        let placed = instances.map(|it| (EffectSubject::Placed(it.id()), it.kind()));
        // Переход виден в инспекторе и сам по себе, и вместе с любым из своих клипов.
        let transitions = document.transitions().iter().filter(|transition| {
            selection.transition() == Some(transition.id())
                || transition
                    .joint()
                    .clips()
                    .any(|clip| selected.contains(&clip))
        });
        let joining = transitions.map(|it| (EffectSubject::Joining(it.id()), it.kind()));
        let clips = selected.iter().filter_map(|clip| document.clip(*clip));
        let edges = clips.flat_map(|clip| clip.motions().as_slice());
        let edges = edges.filter_map(|motion| match motion.kind() {
            MotionKind::Join { effect, .. } => Some((EffectSubject::OnEdge(motion.id()), effect)),
            _ => None,
        });
        let notes = placed
            .chain(joining)
            .chain(edges)
            .filter_map(|(subject, kind)| {
                let notes = self.effect_notes(kind);
                (!notes.is_empty()).then_some((subject, notes))
            });
        self.state.effect_notes = notes.collect();
    }

    fn effect_notes(&self, kind: &EffectKind) -> Vec<EffectNote> {
        let settings = kind.settings();
        let known = &self.engine_ports.ahead().effects;
        let standing = settings.and_then(|it| self.effect_checks.standing(known, it.effect()));
        let trial = standing.and_then(|standing| self.trial_note(&standing));
        let other = self.state.effects.other_version(kind);
        let update = other.map(|other| EffectNote {
            text: notices::OTHER_VERSION.to_owned(),
            details: settings.map(|now| notices::version_changes_text(now.effect(), other)),
            action: Some(EffectAction::Update),
        });
        trial.into_iter().chain(update).collect()
    }

    /// `None`: эффект проверен и успевает за проигрыванием, говорить не о чем.
    fn trial_note(&self, standing: &EffectStanding) -> Option<EffectNote> {
        match standing {
            EffectStanding::Checking => Some(EffectNote::plain(notices::EFFECT_IS_CHECKED)),
            EffectStanding::Passed(cost) => {
                let time = self.slow_frame(*cost)?;
                Some(EffectNote::plain(notices::heavy_effect_text(time)))
            }
            EffectStanding::Refused(refusal) => Some(EffectNote {
                text: notices::refusal_text(refusal),
                details: notices::refusal_details(refusal),
                action: refusal.can_change().then_some(EffectAction::CheckAgain),
            }),
        }
    }

    /// Сколько эффект рисует кадр проекта. `None`: успевает за частотой кадров.
    fn slow_frame(&self, cost: EffectCost) -> Option<Duration> {
        let settings = self.controller.document().settings();
        let size = settings.frame_size();
        let time = cost.frame_time(PixelSize {
            width: size.width(),
            height: size.height(),
        });
        let frame = settings.frame_rate().frame_duration().as_secs_f64();
        (time.as_secs_f64() > frame).then_some(time)
    }

    /// Ждёт итогов и забирает их, как это сделал бы разбуженный кадр.
    #[cfg(test)]
    pub(super) fn wait_for_effect_trials(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let known = self.engine_ports.ahead().effects.clone();
        while unfamiliar_effects(self.controller.document())
            .iter()
            .any(|own| self.effect_checks.standing(&known, own) == Some(EffectStanding::Checking))
        {
            assert!(std::time::Instant::now() < deadline, "проба не кончается");
            std::thread::sleep(Duration::from_millis(1));
            // Кадр сначала читает новости: без этого готовую работу окно так и не назовёт готовой.
            self.follow_others();
            self.follow_effect_trials();
        }
    }
}

/// Эффекты проекта, которых эта программа не знает и копию которых прочитать не смогла.
pub(super) fn missing_effects(document: &Project) -> Vec<String> {
    let names: BTreeSet<&str> = document
        .effect_kinds_everywhere()
        .filter_map(|kind| match kind {
            EffectKind::Unknown(effect) => Some(effect.kind_id.as_str()),
            EffectKind::Catalog(_) | EffectKind::Lut(_) => None,
        })
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

#[cfg(test)]
#[path = "effect_check_tests.rs"]
mod tests;
