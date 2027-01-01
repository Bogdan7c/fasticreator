//! Жест подтверждают: всё, что он сделал, становится одной правкой.
//!
//! Чужой клиент подтверждает номером ту пробу, которую видел, и по окончательным ответам служб. Окно подтверждает то, что под
//! рукой сейчас: человек это видит, а мышь отпускает один раз.
use super::{
    Session,
    gestures::preview_of,
    hands::{HandKind, Told, lost},
    lock::shielded,
    package::{Case, Closing, Composed, Halt, moves_on},
    state::{Inside, Site, told},
    waiting::{Awaited, Wanted},
};
use crate::{
    detail::ToldRefusal,
    operations::Kept,
    reasons, record,
    rights::{Permit, Warrant},
    time::Now,
};
use document::editor::{
    Author, CommandError, CommandOutcome, FinishedGesture, GestureDraft, GestureOutcome, Records,
};
use operations::{Account, fault_of_waiting, label_of};
use protocol::{EditMode, EventBody, GestureId, Receipt, Refusal, RefusalCode};
use std::sync::Arc;

pub(super) struct Commit {
    pub case: Case,
    pub gesture: GestureId,
    /// Проба, которую клиент видел.
    pub number: u64,
    pub trust: Trust,
}

/// Чему верят, подтверждая жест.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Trust {
    /// Тому, что под рукой: человек видит, на что соглашается.
    WhatIsShown,
    /// Только пробе, которую клиент видел, и окончательным ответам служб.
    WhatWasSeen,
}

/// Квитанция и сам итог. Итога нет, если жест кончился ничем: вернули на место или так и не повели.
pub(super) type Committed = (Receipt, Option<CommandOutcome>);

/// Жест, каким его застали.
struct Begun {
    author: Author,
    draft: GestureDraft,
    /// Последний кадр, который видел хозяин.
    told: Told,
    names: Arc<Account>,
    records: Records,
    site: Site,
    /// Разрешение, по которому жест начали.
    held: Permit,
    /// Права, на которые опирается подтверждаемая проба.
    used: Vec<Warrant>,
    /// У владельца есть все права, и файл он вправе назвать через ссылку.
    is_owner: bool,
    world: u64,
    attempts: u32,
}

/// Правка, готовая выйти.
struct Release {
    finished: FinishedGesture,
    label: String,
    composed: Composed,
}

/// Под рукой теперь другое: новая проба и отказ, который её показывает.
struct Recounted {
    draft: GestureDraft,
    told: Told,
    /// Сам отказ. Пробу в нём видит один хозяин.
    refusal: Refusal,
    kept: Kept,
    /// То же для события: там пробы нет.
    public: ToldRefusal,
}

type Halted = Halt<GestureOutcome>;

impl Inside {
    fn begin_commit(&mut self, commit: &Commit, now: Now) -> Result<Begun, Halted> {
        let link = commit.case.link;
        self.recall(&commit.case, now)?;
        self.check_here(link)?;
        self.check_sound()?;
        let (author, hand) = self.hand_of(link, commit.gesture)?;
        let variant = hand.variant;
        if hand.number != commit.number {
            return Err(Refusal::new(RefusalCode::Conflict)
                .because(reasons::GESTURE_OTHER_NUMBER)
                .in_field("number")
                .with("shown", hand.number)
                .into());
        }
        let (told, names) = (hand.told.clone(), Arc::clone(&hand.names));
        let used = hand.used.clone();
        self.check_still_used(&used, now)?;
        let site = self.site(link, variant, now)?;
        let held = self.hub.permit_of_gesture(link, commit.gesture).cloned();
        let gone = || Refusal::new(RefusalCode::NotFound).because(reasons::GESTURE_OVER);
        Ok(Begun {
            author,
            draft: self.draft_of(author)?,
            told,
            names,
            records: self.branch(variant)?.editor.records(),
            site,
            held: held.ok_or_else(gone)?,
            used,
            is_owner: self.is_owner(link),
            world: self.world.number,
            attempts: self.limits.attempts.get(),
        })
    }

    /// Не отбирали ли с пробы права, на которые она опирается.
    fn check_still_used(&mut self, used: &[Warrant], now: Now) -> Result<(), Refusal> {
        let mut lapsed = used
            .iter()
            .filter_map(|warrant| self.hub.lapse_of(warrant, now));
        lapsed.next().map_or(Ok(()), Err)
    }

    /// Держит ли клиент всё тот же кадр. Другим путём он мог показать новый или уже начать другой жест, и закрывать его чужим
    /// итогом нельзя.
    fn holds_same(&mut self, commit: &Commit, begun: &Begun) -> Result<bool, Halted> {
        let (_, hand) = self.hand_of(commit.case.link, commit.gesture)?;
        Ok(hand.number == commit.number && hand.told.stamp == begun.told.stamp)
    }

    fn may_commit(
        &mut self,
        commit: &Commit,
        begun: &Begun,
        permits: &[Permit],
        now: Now,
    ) -> Result<bool, Halted> {
        self.recall(&commit.case, now)?;
        self.check_taken(commit.case.link)?;
        self.check_world(begun.world)?;
        self.hub.confirm_all(permits, now)?;
        self.check_still_used(&begun.used, now)?;
        self.holds_same(commit, begun)
    }

    /// `None` — жест или документ успели уйти вперёд.
    fn release_hand(
        &mut self,
        commit: &Commit,
        begun: &Begun,
        (release, permits): (Release, &[Permit]),
        now: Now,
    ) -> Result<Option<Committed>, Halted> {
        let checked = self.may_commit(commit, begun, permits, now);
        let is_same = matches!(checked, Ok(true));
        let release = self.keep_if(checked.map(drop), release)?;
        if !is_same {
            self.spent.leave(release);
            return Ok(None);
        }
        let Release {
            finished,
            label,
            composed,
        } = release;
        let case = &commit.case;
        let signature = case.signature(begun.author, now).labelled(&label);
        let variant = begun.site.variant;
        let released = self.editor(variant)?.release_gesture(finished, &signature);
        let Ok(outcome) = released else {
            self.spent.leave(composed);
            return Ok(None);
        };
        self.drop_hand(begun.author);
        let revision = told(outcome.revision());
        let body = move |touched| EventBody::Edited {
            variant,
            revision,
            label,
            touched,
            from_variant: None,
        };
        record::applied(case.link.client(), &case.operation, (variant, revision));
        let receipt = self.announce(case, (variant, revision), composed, Some(body), now);
        Ok(Some((receipt, Some(outcome))))
    }

    /// Клиент сперва посмотрит. Отказ запоминают, иначе повтор той же просьбы подтвердил бы то, чего клиент так и не увидел.
    /// `false` — жест успели подвинуть.
    fn put_recounted(
        &mut self,
        commit: &Commit,
        begun: &Begun,
        recounted: Recounted,
        now: Now,
    ) -> Result<bool, Halted> {
        let checked = self.may_commit(commit, begun, &[], now);
        let is_same = matches!(checked, Ok(true));
        let recounted = self.keep_if(checked.map(drop), recounted)?;
        if !is_same {
            self.spent.leave(recounted);
            return Ok(false);
        }
        let Recounted {
            draft,
            told,
            refusal,
            kept,
            public,
        } = recounted;
        if self.editor(begun.site.variant)?.put_gesture(draft).is_err() {
            self.spent.leave((told, refusal, kept, public));
            return Ok(false);
        }
        let (_, hand) = self.hand_of(commit.case.link, commit.gesture)?;
        let former = std::mem::replace(&mut hand.told, told);
        self.spent.leave(former);
        self.hub.publish_refusal(commit.case.cause(), public, now);
        match self.memo_of(&commit.case) {
            Some(memo) => self.hub.remember(commit.case.link, &memo, kept, now),
            None => self.spent.leave(kept),
        }
        Err(Halt::Told(refusal))
    }

    /// Жест кончился ничем: вернули на место или так и не повели.
    fn end_empty(
        &mut self,
        commit: &Commit,
        begun: &Begun,
        now: Now,
    ) -> Result<Option<Committed>, Halted> {
        if !self.may_end(commit, begun, now)? {
            return Ok(None);
        }
        self.drop_hand(begun.author);
        let empty = empty_receipt(commit);
        let composed = Composed::of(empty, std::slice::from_ref(&begun.held));
        let nothing_to_tell = None::<fn(_) -> EventBody>;
        let variant = begun.site.variant;
        let version = (variant, self.revision(variant)?);
        let receipt = self.announce(&commit.case, version, composed, nothing_to_tell, now);
        Ok(Some((receipt, None)))
    }

    /// `false` — жест успели подвинуть или документ сменился, и на новом он, может быть, ложится.
    fn end_lost(
        &mut self,
        commit: &Commit,
        begun: &Begun,
        refusal: Arc<Refusal>,
        now: Now,
    ) -> Result<bool, Halted> {
        if !self.may_end(commit, begun, now)? {
            return Ok(false);
        }
        let kind = self.hands.get(&begun.author).map(|hand| hand.kind);
        match kind {
            Some(HandKind::Sent) => self.lose_hand(begun.author, refusal, now),
            Some(HandKind::Own) | None => self.drop_hand(begun.author),
        }
        Ok(true)
    }

    fn may_end(&mut self, commit: &Commit, begun: &Begun, now: Now) -> Result<bool, Halted> {
        let holds_same = self.may_commit(commit, begun, &[], now)?;
        Ok(holds_same && self.is_still_over(begun.author, &begun.draft))
    }
}

fn empty_receipt(commit: &Commit) -> Receipt {
    Receipt {
        operation: commit.case.operation.clone(),
        // Настоящую назовёт выпуск.
        revision: protocol::Revision(0),
        mode: EditMode::Apply,
        created: Vec::new(),
        touched: Vec::new(),
        consequences: Vec::new(),
        repeated: false,
        gesture: Some(commit.gesture),
    }
}

impl Session {
    pub(super) fn commit_hand(&self, commit: &Commit) -> Result<Committed, Halted> {
        let mut begun = self.within(|inside, now| inside.begin_commit(commit, now))?;
        let mut permits = vec![begun.held.clone()];
        let mut permitted = None;
        for _ in 0..begun.attempts {
            // Право на саму правку клиент получил, когда нажал. Чего требуют команды, пробы только примеряли: спрашивают об
            // этом сейчас, и заново, если под рукой уже другие команды.
            if !begun.is_owner && permitted != Some(begun.told.stamp) {
                let commands = begun.draft.commands();
                let more =
                    self.permit_own_commands(&commit.case, begun.site, &commands, &permits)?;
                permits.extend(more);
                permitted = Some(begun.told.stamp);
            }
            let draft = match commit.trust {
                Trust::WhatIsShown => Some(begun.draft.clone()),
                Trust::WhatWasSeen => self.check_seen(commit, &begun)?,
            };
            if let Some(draft) = draft
                && let Some(done) = self.finish(commit, &begun, draft, &permits)?
            {
                return Ok(done);
            }
            begun = self.within(|inside, now| inside.begin_commit(commit, now))?;
        }
        Err(moves_on(begun.attempts).into())
    }

    /// Под рукой ли ещё то, что клиент видел, и есть ли на всё окончательные ответы. `None` — жест успели подвинуть.
    fn check_seen(&self, commit: &Commit, begun: &Begun) -> Result<Option<GestureDraft>, Halted> {
        let mut draft = begun.draft.clone();
        // Под рукой годились и прошлые ответы служб, а в документ идут только окончательные.
        let is_other = shielded(|| {
            draft.recount();
            draft.lost().is_none()
                && draft.stamp() != begun.told.stamp
                && !draft.is_as_seen(&begun.told.seen, &begun.records)
        })?;
        if is_other {
            let recounted = shielded(|| Recounted::of(commit, begun, draft))?;
            self.within(|inside, now| inside.put_recounted(commit, begun, recounted, now))?;
            return Ok(None);
        }
        self.check_answers(commit, begun, &draft)?;
        Ok(Some(draft))
    }

    fn check_answers(
        &self,
        commit: &Commit,
        begun: &Begun,
        draft: &GestureDraft,
    ) -> Result<(), Halted> {
        let Err(CommandError::NotReady(questions)) = shielded(|| draft.check_answers())? else {
            // Почему жест не ложится, скажет он сам, когда его закончат.
            return Ok(());
        };
        let refusal = Refusal::from(fault_of_waiting(&questions));
        let wanted = Wanted::Gesture(commit.gesture);
        let awaited = Awaited::new(&commit.case, begun.site.variant, wanted, questions);
        let needs = begun.held.needs();
        let closing = Closing {
            awaited,
            ..Closing::on(needs, refusal)
        };
        Err(match self.close(&commit.case, closing) {
            Ok(refusal) => Halt::Told(Arc::unwrap_or_clone(refusal)),
            Err(reply) => Halt::Repeated(reply),
        })
    }

    /// Последний шаг: навести порядок и выпустить. `None` — жест или документ успели уйти вперёд.
    fn finish(
        &self,
        commit: &Commit,
        begun: &Begun,
        draft: GestureDraft,
        permits: &[Permit],
    ) -> Result<Option<Committed>, Halted> {
        let label = label_of(&draft.commands());
        let finished = shielded(|| {
            let finished = draft.finish()?;
            let snapshots = finished.snapshots();
            let report = begun
                .names
                .report(snapshots, finished.change(), begun.site.variant);
            Ok::<_, GestureOutcome>((finished, report))
        })?;
        let (finished, report) = match finished {
            Ok(finished) => finished,
            Err(GestureOutcome::Lost(cause)) => {
                let refusal = Arc::new(lost(cause.clone()));
                let is_over =
                    self.within(|inside, now| inside.end_lost(commit, begun, refusal, now))?;
                return if is_over {
                    Err(Halt::Failed(Box::new(GestureOutcome::Lost(cause))))
                } else {
                    Ok(None)
                };
            }
            Err(_) => {
                return self.within(|inside, now| inside.end_empty(commit, begun, now));
            }
        };
        let receipt = Receipt {
            created: report.created,
            touched: report.touched,
            consequences: report.consequences,
            ..empty_receipt(commit)
        };
        let release = Release {
            finished,
            label,
            composed: Composed::of(receipt, permits),
        };
        let done =
            self.within(|inside, now| inside.release_hand(commit, begun, (release, permits), now))?;
        if done.is_some() {
            self.tidy();
        }
        Ok(done)
    }
}

impl Recounted {
    fn of(commit: &Commit, begun: &Begun, draft: GestureDraft) -> Self {
        let public = Refusal::new(RefusalCode::Conflict)
            .because(reasons::GESTURE_RECOUNTED)
            .with("shown", commit.number);
        let name = (commit.gesture, commit.number);
        let preview = preview_of(name, begun.site.variant, &draft, &begun.names);
        // Проба состоит из имён и чисел: в текст она переводится всегда.
        let preview = serde_json::to_value(preview).unwrap_or_default();
        let refusal = public.clone().with("preview", preview);
        Self {
            told: Told::of(&draft),
            draft,
            kept: Kept::from(refusal.clone()).on(begun.held.needs()),
            refusal,
            public: public.into(),
        }
    }
}
