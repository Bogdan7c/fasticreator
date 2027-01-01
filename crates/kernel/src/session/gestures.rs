//! Живая правка под рукой. Пробу видит только её хозяин, а в документ и в историю уходит одна законченная правка, см.
//! [`commits`](super::commits).
//!
//! Жест двигают в стороне: под замком берут копию, снаружи исполняют команды, под замком кладут обратно. Номер пробы растёт,
//! поэтому опоздавшая свежую не затирает, а подтверждают ровно то, что клиент видел.
use super::{
    Session,
    files::{Barred, Purpose, access_of_all},
    hands::{Hand, HandKind, NewHand, Told, lost},
    lock::shielded,
    package::{check_size, moves_on},
    sent::{of_hand, run_sent},
    state::{Inside, Site, told},
};
use crate::{clients::Link, operations::Fingerprint, reasons, rights::Warrant, time::Now};
use document::{
    editor::GestureDraft,
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use operations::{Access, Account, Report, Unborn};
use protocol::{Command, EditMode, GestureId, Preview, Refusal, RefusalCode, Revision, VariantId};
use std::sync::Arc;

/// Клиент нажал.
pub(super) struct Begin<'a> {
    pub gesture: GestureId,
    /// Версия, которую он видел.
    pub expected: Revision,
    pub place: &'a protocol::Place,
}

/// Очередная проба.
pub(super) struct Show {
    pub gesture: GestureId,
    pub number: u64,
    pub commands: Vec<Command>,
    pub fingerprint: Fingerprint,
}

/// Проба, которую ещё предстоит положить на место.
struct Shown {
    draft: GestureDraft,
    told: Told,
    names: Arc<Account>,
    preview: Preview,
}

/// Где жест начинают: снимок, по которому сверяют место, и проект, которому он принадлежит.
struct Ground {
    document: Project,
    knowledge: Knowledge,
    site: Site,
    world: u64,
}

/// Что сказать о пробе, которую прислали.
enum Look {
    /// Новая: сколько раз её пробовать положить.
    Fresh(u32, Site),
    /// Та же, что уже показана: ответ на неё не дошёл.
    Again(Box<GestureDraft>, Arc<Account>, Site),
}

impl Inside {
    /// Права и версию сверяют раньше, чем ищут место в документе: по ответу «такого места нет» посторонний узнал бы, что в нём
    /// есть.
    fn may_begin(&mut self, link: Link, begin: &Begin<'_>, now: Now) -> Result<Ground, Refusal> {
        self.hub.standing(link)?;
        let variant = begin.place.variant;
        let site = self.site(link, variant, now)?;
        let need = site.editing().for_deed(&of_hand(begin.gesture));
        self.hub.foresee_all(link, &[need], now)?;
        self.check_seen(variant, begin.expected)
            .map_err(|refusal| refusal.in_field("expected"))?;
        let editor = &self.branch(variant)?.editor;
        Ok(Ground {
            document: editor.confirmed_document().clone(),
            knowledge: editor.knowledge().clone(),
            site,
            world: self.world.number,
        })
    }

    fn begin_hand(
        &mut self,
        link: Link,
        begin: &Begin<'_>,
        address: Place,
        (site, world): (Site, u64),
        now: Now,
    ) -> Result<Preview, Refusal> {
        self.check_world(world)?;
        let author = self.author_of(link)?;
        let empty = empty_preview(begin.gesture, self.revision(site.variant)?);
        let is_same = self.hands.get(&author).is_some_and(|open| {
            let is_own = open.gesture == begin.gesture && open.client == link.client();
            let is_there = open.variant == site.variant && open.place == address;
            is_own && is_there && open.number == 0
        });
        if is_same {
            // Ответ на прошлую такую же просьбу не дошёл.
            return Ok(empty);
        }
        self.check_hand_is_free(author)?;
        self.check_sound()?;
        let need = site.editing().for_deed(&of_hand(begin.gesture));
        let permit = self.hub.authorize(link, &need, now)?;
        let new = NewHand {
            link,
            gesture: Some(begin.gesture),
            variant: site.variant,
            place: address,
            kind: HandKind::Sent,
        };
        self.start_hand(author, new, permit, now)?;
        Ok(empty)
    }

    fn look_at_show(
        &mut self,
        link: Link,
        show: &Show,
        access: &[Access],
        now: Now,
    ) -> Result<Look, Refusal> {
        self.check_sound()?;
        let most = self.limits.commands_in_edit;
        let attempts = self.limits.attempts.get();
        let (author, hand) = self.hand_of(link, show.gesture)?;
        let is_again = hand.number == show.number && hand.shown == Some(show.fingerprint);
        if !is_again {
            check_number(hand, show)?;
            check_size(&show.commands, most)?;
        }
        let (names, variant) = (Arc::clone(&hand.names), hand.variant);
        let site = self.site(link, variant, now)?;
        // Права проверяют и на повторе: пока ответ на прошлую такую же пробу шёл, их могли забрать.
        let rights = access.iter().map(|one| one.right);
        self.check_rights_at_all((link, site), None, rights, now)?;
        if is_again {
            let draft = Box::new(self.draft_of(author)?);
            return Ok(Look::Again(draft, names, site));
        }
        Ok(Look::Fresh(attempts, site))
    }

    /// Кладёт пробу на место. `None` — жест за это время подвинули другим путём, и её готовят заново.
    fn put_shown(
        &mut self,
        link: Link,
        show: &Show,
        shown: Shown,
        used: &[Warrant],
    ) -> Result<Option<Preview>, Refusal> {
        let checked = self.check_sound().and_then(|()| {
            let (_, hand) = self.hand_of(link, show.gesture)?;
            check_number(hand, show)
        });
        let Shown {
            draft,
            told,
            names,
            preview,
        } = self.keep_if(checked, shown)?;
        let (_, hand) = self.hand_of(link, show.gesture)?;
        let variant = hand.variant;
        if self.editor(variant)?.put_gesture(draft).is_err() {
            self.spent.leave((told, names, preview));
            return Ok(None);
        }
        let (_, hand) = self.hand_of(link, show.gesture)?;
        hand.number = show.number;
        hand.shown = Some(show.fingerprint);
        // Права прежней пробы ушли вместе с её командами.
        hand.used = used.to_vec();
        let former = (
            std::mem::replace(&mut hand.told, told),
            std::mem::replace(&mut hand.names, names),
        );
        self.spent.leave(former);
        Ok(Some(preview))
    }
}

fn check_number(hand: &Hand, show: &Show) -> Result<(), Refusal> {
    if show.number > hand.number {
        return Ok(());
    }
    // Опоздавшая проба свежую не затирает: клиент её уже перерисовал.
    Err(Refusal::new(RefusalCode::Conflict)
        .because(reasons::GESTURE_LATE)
        .in_field("number")
        .with("shown", hand.number))
}

const fn empty_preview(gesture: GestureId, revision: Revision) -> Preview {
    Preview {
        gesture,
        number: 0,
        revision,
        created: Vec::new(),
        touched: Vec::new(),
        consequences: Vec::new(),
    }
}

/// Что под рукой стало другим. Созданное названо именами пробы.
pub(super) fn preview_of(
    (gesture, number): (GestureId, u64),
    variant: VariantId,
    draft: &GestureDraft,
    names: &Account,
) -> Preview {
    let snapshots = (draft.confirmed(), draft.document());
    let report = names.report(snapshots, &draft.change(), variant);
    let Report {
        created,
        touched,
        consequences,
    } = Unborn::numbered(draft.numbers()).report(report);
    Preview {
        gesture,
        number,
        revision: told(draft.revision()),
        created,
        touched,
        consequences,
    }
}

impl Session {
    pub(super) fn begin_gesture_of(
        &self,
        link: Link,
        begin: &Begin<'_>,
    ) -> Result<Preview, Refusal> {
        let address = super::reads::address(begin.place)?;
        let Ground {
            document,
            knowledge,
            site,
            world,
        } = self.within(|inside, now| inside.may_begin(link, begin, now))?;
        // Есть ли такое место, узнают снаружи: это обход документа.
        shielded(|| document.seen_from(address, &knowledge).map(drop))?
            .map_err(|gone| Refusal::from(operations::fault_of_place(gone)))?;
        self.within(|inside, now| inside.begin_hand(link, begin, address, (site, world), now))
    }

    pub(super) fn show_gesture(&self, link: Link, mut show: Show) -> Result<Preview, Refusal> {
        let name = (show.gesture, show.number);
        let access = access_of_all(&show.commands);
        let look = self.within(|inside, now| inside.look_at_show(link, &show, &access, now))?;
        let site = match &look {
            Look::Fresh(_, site) | Look::Again(_, _, site) => *site,
        };
        // Право на саму правку клиент получил, когда нажал: из-за каждой пробы владельца заново не спрашивают.
        let mut demands = self.demands_of(site, access)?;
        demands.needs.retain(|need| *need != site.editing());
        // Права сверх самой правки, на которые эта проба уже опирается.
        let mut used = Vec::new();
        if !demands.is_empty() {
            // Прав проба не тратит: спросят их, когда жест подтвердят.
            let deed = of_hand(show.gesture);
            let asked = Purpose {
                operation: None,
                deed: &deed,
            };
            used = self.within(|inside, now| {
                inside.permit(link, &demands, asked, EditMode::DryRun, now)?;
                let used = inside.hub.warrants_for_open(link, &demands.needs, now);
                used.map_err(Barred::Told)
            })?;
            demands.settle(&mut show.commands);
        }
        let attempts = match look {
            Look::Fresh(attempts, _) => attempts,
            Look::Again(draft, names, site) => {
                return shielded(|| preview_of(name, site.variant, &draft, &names));
            }
        };
        for _ in 0..attempts {
            let draft = self.within(|inside, _| {
                let (author, _) = inside.hand_of(link, show.gesture)?;
                inside.draft_of(author)
            })?;
            let shown = shielded(|| show.run_over(draft, site.variant))?;
            let shown = shown.map_err(|unshown| self.refuse_show(link, *unshown))?;
            let put = self.within(|inside, _| inside.put_shown(link, &show, shown, &used))?;
            if let Some(preview) = put {
                return Ok(preview);
            }
        }
        Err(moves_on(attempts))
    }

    /// Проба не легла. Если дело не в ней, а жест снят чужой правкой, его закрывают сразу.
    fn refuse_show(&self, link: Link, unshown: Unshown) -> Refusal {
        let Unshown { draft, refusal } = unshown;
        if draft.lost().is_none() {
            return refusal;
        }
        let told = Arc::new(refusal.clone());
        self.within(|inside, now| inside.lose_if_same(link, &draft, told, now));
        refusal
    }

    pub(super) fn cancel_hand(&self, link: Link, gesture: GestureId) -> Result<(), Refusal> {
        self.within(|inside, _| {
            let (author, _) = inside.hand_of(link, gesture)?;
            inside.drop_hand(author);
            Ok(())
        })
    }
}

/// Проба, которой жест не принял, и сам он.
struct Unshown {
    draft: GestureDraft,
    refusal: Refusal,
}

impl Show {
    fn run_over(&self, mut draft: GestureDraft, variant: VariantId) -> Result<Shown, Box<Unshown>> {
        // Отказ может назвать и то, что жест уже держит, и то, что эта проба только собиралась создать.
        let unborn = Unborn::numbered(draft.numbers()).and_beyond(draft.confirmed());
        let done = draft.show(|batch| run_sent(batch, &self.commands));
        let names = match done {
            Ok((_, names)) => names,
            Err(faulty) => {
                let refusal = draft.lost().cloned().map(lost);
                let refusal = refusal.unwrap_or_else(|| {
                    unborn.refusal(Refusal::from(faulty.fault.of(&self.commands)))
                });
                return Err(Box::new(Unshown { draft, refusal }));
            }
        };
        let preview = preview_of((self.gesture, self.number), variant, &draft, &names);
        Ok(Shown {
            told: Told::of(&draft),
            names: Arc::new(names),
            draft,
            preview,
        })
    }
}
