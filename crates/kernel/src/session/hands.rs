//! Открытые жесты: чей каждый, какой кадр хозяин видел и как жест уходит, если снял его не он.
use super::state::Inside;
use crate::{
    clients::Link,
    events::{Cause, News},
    operations::Fingerprint,
    reasons,
    rights::{Permit, Warrant},
    time::Now,
};
use document::{
    editor::{Author, CommandError, GestureDraft, GestureError, GestureStamp, SeenGesture},
    model::project::Place,
};
use operations::{Account, PackageFault, fault_of_gesture};
use protocol::{ClientId, EventBody, GestureId, Refusal, RefusalCode, VariantId};
use std::sync::Arc;

/// Открытый жест. Сам он лежит у документа, а здесь — то, что о нём знает хозяин.
#[derive(Clone)]
pub(super) struct Hand {
    pub client: ClientId,
    pub gesture: GestureId,
    /// Ветка, документ которой под рукой.
    pub variant: VariantId,
    pub place: Place,
    pub kind: HandKind,
    /// Номер последней показанной пробы. Ноль — показывать ещё нечего.
    pub number: u64,
    /// Отпечаток её команд: по нему узнают повтор.
    pub shown: Option<Fingerprint>,
    pub told: Told,
    /// Имена, которыми клиент назвал созданное в последней пробе.
    pub names: Arc<Account>,
    /// Права сверх самой правки, на которые опирается эта проба: отобранные после неё в документ не пускают, даже вернувшись.
    pub used: Vec<Warrant>,
}

/// Жест, который предстоит открыть.
pub(super) struct NewHand {
    pub link: Link,
    /// Как его назвал клиент. `None` — своих номеров у жестов окна нет: берут счёт документа, один на всех.
    pub gesture: Option<GestureId>,
    pub variant: VariantId,
    pub place: Place,
    pub kind: HandKind,
}

/// Кадр, который хозяин видел последним.
#[derive(Clone)]
pub(super) struct Told {
    pub stamp: GestureStamp,
    pub seen: SeenGesture,
}

impl Told {
    pub fn of(draft: &GestureDraft) -> Self {
        Self {
            stamp: draft.stamp(),
            seen: draft.seen(),
        }
    }
}

/// Кто ведёт жест.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HandKind {
    /// Свой код: он сам спрашивает, что под рукой, и отпустить жест обязан сам, даже снятый.
    Own,
    /// Чужой клиент: о снятом жесте ему говорят сразу.
    Sent,
}

/// Жест, который снял не хозяин. На любую просьбу о нём отвечают, почему его больше нет.
pub(super) struct Fallen {
    gesture: GestureId,
    refusal: Arc<Refusal>,
}

impl Inside {
    /// Открыт ли этот жест у клиента.
    pub fn holds(&self, link: Link, gesture: GestureId) -> bool {
        let mut hands = self.hands.values();
        hands.any(|hand| hand.gesture == gesture && hand.client == link.client())
    }

    /// Жест этого клиента. У владельца несколько окон, а имя автора на всех одно, поэтому сверяют и самого клиента: чужое окно
    /// жест не двигает и не снимает.
    pub fn hand_of(
        &mut self,
        link: Link,
        gesture: GestureId,
    ) -> Result<(Author, &mut Hand), Refusal> {
        let author = self.author_of(link)?;
        let client = link.client();
        let own = self.hands.get_mut(&author);
        let own = own.filter(|hand| hand.gesture == gesture && hand.client == client);
        own.map(|hand| (author, hand)).ok_or_else(|| {
            let fallen = self.fallen.get(&client);
            let fallen = fallen.filter(|fallen| fallen.gesture == gesture);
            fallen.map_or_else(
                || gesture_over().with("gesture", gesture.0),
                |fallen| Refusal::clone(&fallen.refusal),
            )
        })
    }

    /// Жест, который сейчас ведёт это подключение, под каким бы номером он ни был.
    pub fn open_hand(&mut self, link: Link) -> Result<Option<(Author, &Hand)>, Refusal> {
        let author = self.author_of(link)?;
        let hand = self.hands.get(&author);
        let own = hand.filter(|hand| hand.client == link.client());
        Ok(own.map(|hand| (author, hand)))
    }

    /// Не ведёт ли этот автор жест уже. Зовут раньше, чем спросят право: согласие «один раз» тут же пропало бы.
    pub fn check_hand_is_free(&self, author: Author) -> Result<(), Refusal> {
        if !self.hands.contains_key(&author) {
            return Ok(());
        }
        Err(fault_of_gesture(GestureError::AlreadyOpen).into())
    }

    pub fn start_hand(
        &mut self,
        author: Author,
        new: NewHand,
        permit: Permit,
        now: Now,
    ) -> Result<GestureStamp, Refusal> {
        let editor = self.editor(new.variant)?;
        let opened = editor.begin_gesture_by(author, new.place);
        let stamp = opened.map_err(|error| Refusal::from(fault_of_gesture(error)))?;
        let gesture = new.gesture.unwrap_or(GestureId(stamp.gesture));
        let known = self.hub.begin_gesture(gesture, permit, now);
        let editor = self.editor(new.variant)?;
        let draft = known.and_then(|()| editor.gesture_draft(author).ok_or_else(gesture_over));
        let draft = draft.inspect_err(|_| {
            editor.cancel_gesture_by(author);
        })?;
        let hand = Hand {
            client: new.link.client(),
            gesture,
            variant: new.variant,
            place: new.place,
            kind: new.kind,
            number: 0,
            shown: None,
            told: Told::of(&draft),
            names: Arc::default(),
            used: Vec::new(),
        };
        self.fallen.remove(&hand.client);
        self.hands.insert(author, hand);
        Ok(stamp)
    }

    pub fn draft_of(&self, author: Author) -> Result<GestureDraft, Refusal> {
        let hand = self.hands.get(&author).ok_or_else(gesture_over)?;
        let editor = &self.branch(hand.variant)?.editor;
        editor.gesture_draft(author).ok_or_else(gesture_over)
    }

    /// Жест закончен: ни у документа, ни у ядра его больше нет.
    pub fn drop_hand(&mut self, author: Author) {
        if let Some(hand) = self.hands.remove(&author) {
            self.hub.drop_gesture(hand.client, hand.gesture);
            // Ветку могли убрать вместе с жестом: тогда снимать у документа уже нечего.
            if let Some(branch) = self.branches.get_mut(hand.variant) {
                branch.editor.cancel_gesture_by(author);
            }
            self.spent.leave(hand);
            // Готовый итог работы этого автора ждал, пока он отпустит.
            self.hub.ring_for_overseers();
        }
    }

    /// Жест снимают без хозяина. Ему об этом говорят сразу: иначе он вёл бы дальше то, чего уже нет, а новый жест начать бы не
    /// смог.
    pub fn lose_hand(&mut self, author: Author, refusal: Arc<Refusal>, now: Now) {
        let Some(hand) = self.hands.get(&author) else {
            return;
        };
        let (client, gesture) = (hand.client, hand.gesture);
        self.drop_hand(author);
        let body = EventBody::GestureLost {
            to: client,
            gesture,
            refusal: Arc::clone(&refusal),
        };
        self.hub
            .publish(News::new(Cause::client(client), body), now);
        self.fallen.insert(client, Fallen { gesture, refusal });
    }
}

impl Inside {
    /// То же, но о жесте узнали снаружи, по копии. Она могла и устареть: тогда жест ещё пересчитают, и решит это он сам.
    pub fn lose_if_same(
        &mut self,
        link: Link,
        draft: &GestureDraft,
        refusal: Arc<Refusal>,
        now: Now,
    ) {
        let Ok(Some((author, hand))) = self.open_hand(link) else {
            return;
        };
        let is_same = hand.kind == HandKind::Sent && self.is_still_over(author, draft);
        if is_same {
            self.lose_hand(author, refusal, now);
        }
    }

    /// Тот же ли это жест, что у копии, и лежит ли он на том же документе.
    pub fn is_still_over(&self, author: Author, draft: &GestureDraft) -> bool {
        let hand = self.hands.get(&author);
        let Some(branch) = hand.and_then(|hand| self.branches.get(hand.variant)) else {
            return false;
        };
        let open = branch.editor.gesture_stamp(author);
        let is_same = open.is_some_and(|open| open.gesture == draft.stamp().gesture);
        is_same && draft.revision() == branch.editor.revision()
    }
}

fn gesture_over() -> Refusal {
    Refusal::new(RefusalCode::NotFound).because(reasons::GESTURE_OVER)
}

/// Чужая правка убрала то, что жест правил, или вместе с ним документ стал бы неверным.
pub(super) fn lost(cause: CommandError) -> Refusal {
    let why = Refusal::from(PackageFault::from(cause));
    let reason = why.reason.clone();
    let refusal = Refusal {
        code: RefusalCode::Conflict,
        ..why
    };
    let refusal = refusal.because(reasons::GESTURE_LOST);
    match reason {
        Some(reason) => refusal.with("why", String::from(reason)),
        None => refusal,
    }
}

/// Расчёт под жестом упал. Виноват в этом жест, а не документ.
pub(super) fn crashed() -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::GESTURE_LOST)
        .with("why", reasons::CRASHED)
}
