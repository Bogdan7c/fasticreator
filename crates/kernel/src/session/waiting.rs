//! Просьбы, которым не хватило ответов служб: чего они ждут и когда об этом сказать.
use super::{MAIN, Session, lock::shielded, state::Inside};
use crate::{
    clients::Link,
    events::{Cause, News},
};
use document::{
    editor::{Basis, GestureDraft},
    model::{
        knowledge::{Knowledge, Question},
        project::{Place, Project},
    },
};
use operations::Stage;
use protocol::{ClientId, EventBody, GestureId, OperationId, RefusalCode};

/// Просьба клиента, которой не хватило ответов.
#[derive(Clone, Debug)]
pub(super) struct Awaited {
    pub client: ClientId,
    pub operation: OperationId,
    wanted: Wanted,
    questions: Vec<Question>,
}

#[derive(Clone, Debug)]
pub(super) enum Wanted {
    Edit {
        place: Place,
        commands: Vec<protocol::Command>,
    },
    /// Подтверждение своего жеста.
    Gesture(GestureId),
}

impl Awaited {
    /// `None` — ждать нечего.
    pub fn new(
        link: Link,
        operation: &OperationId,
        wanted: Wanted,
        questions: Vec<Question>,
    ) -> Option<Self> {
        (!questions.is_empty()).then(|| Self {
            client: link.client(),
            operation: operation.clone(),
            wanted,
            questions,
        })
    }

    fn is_same(&self, client: ClientId, operation: &OperationId) -> bool {
        self.client == client && self.operation == *operation
    }

    /// Пробует просьбу на этих ответах. Проба — та же, что решит и судьбу самой просьбы, поэтому «дождались» не бывает
    /// преждевременным.
    fn is_ready(
        &self,
        (document, knowledge): (&Project, &Knowledge),
        hand: Option<&GestureDraft>,
    ) -> bool {
        match &self.wanted {
            Wanted::Edit { place, commands } => {
                let stage = Stage {
                    snapshot: document,
                    place: *place,
                    variant: MAIN,
                    basis: Basis::Final(knowledge),
                };
                let done = operations::perform(stage, commands);
                !done.is_err_and(|refusal| refusal.code == RefusalCode::NotReady)
            }
            Wanted::Gesture(_) => hand.is_none_or(|draft| draft.check_answers().is_ok()),
        }
    }
}

impl Inside {
    /// Когда ответы придут, клиент об этом услышит.
    pub fn await_answers(&mut self, awaited: Awaited) {
        let client = awaited.client;
        self.no_longer_waits(client, &awaited.operation);
        let own = self.awaited.iter().filter(|one| one.client == client);
        if own.count() >= self.limits.awaited_per_client {
            // Свою самую давнюю просьбу клиент, скорее всего, уже бросил.
            if let Some(oldest) = self.awaited.iter().position(|one| one.client == client) {
                self.awaited.remove(oldest);
            }
        }
        self.awaited.push(awaited);
    }

    /// Отвечает, ждала ли эта просьба чего-нибудь до сих пор.
    pub fn no_longer_waits(&mut self, client: ClientId, operation: &OperationId) -> bool {
        let before = self.awaited.len();
        self.awaited.retain(|one| !one.is_same(client, operation));
        self.awaited.len() < before
    }

    /// Клиента забыли или жеста уже нет: ждать некому или нечего.
    pub fn forget_who_waits_no_more(&mut self) {
        let (hub, hands) = (&self.hub, &self.hands);
        self.awaited.retain(|one| {
            let is_open = match one.wanted {
                Wanted::Edit { .. } => true,
                Wanted::Gesture(gesture) => {
                    let mut hands = hands.values();
                    hands.any(|hand| hand.client == one.client && hand.gesture == gesture)
                }
            };
            is_open && hub.knows(one.client)
        });
    }

    pub fn awaited_questions(&self) -> Vec<Question> {
        let mut questions: Vec<Question> = Vec::new();
        for asked in self.awaited.iter().flat_map(|one| &one.questions) {
            if !questions.contains(asked) {
                questions.push(*asked);
            }
        }
        questions
    }

    /// Жест, подтверждение которого ждёт ответов.
    fn awaited_draft(&self, awaited: &Awaited) -> Option<GestureDraft> {
        let Wanted::Gesture(gesture) = awaited.wanted else {
            return None;
        };
        let mut hands = self.hands.iter();
        let (author, _) =
            hands.find(|(_, hand)| hand.client == awaited.client && hand.gesture == gesture)?;
        self.editor.gesture_draft(*author)
    }
}

impl Session {
    /// Пришли новые ответы: дождавшимся говорят об этом.
    pub(super) fn tell_who_waited(&self) {
        let waiting = self.within(|inside, _| inside.awaited.clone());
        self.tell_those(waiting);
    }

    pub(super) fn tell_those(&self, waiting: Vec<Awaited>) {
        for one in waiting {
            let (hand, document, knowledge) = self.within(|inside, _| {
                let editor = &inside.editor;
                let document = editor.confirmed_document().clone();
                (
                    inside.awaited_draft(&one),
                    document,
                    editor.knowledge().clone(),
                )
            });
            let is_ready = shielded(|| one.is_ready((&document, &knowledge), hand.as_ref()));
            // Упала проба — упадёт и сама просьба: пусть клиент узнает об этом от неё.
            if !is_ready.unwrap_or(true) {
                continue;
            }
            self.within(|inside, now| {
                if !inside.no_longer_waits(one.client, &one.operation) {
                    return;
                }
                let body = EventBody::AnswersReady {
                    to: one.client,
                    waited: one.operation.clone(),
                };
                inside.hub.publish(News::new(Cause::kernel(), body), now);
            });
        }
    }
}
