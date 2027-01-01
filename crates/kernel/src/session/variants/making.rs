//! Список веток: завести, назвать иначе, убрать, выбрать.
use super::{Halted, Session};
use crate::{
    clients::{Link, Standing},
    detail::{Detail, Shown, ToldRefusal},
    reasons,
    rights::{Deed, Need, Permit},
    session::{
        bases::Base,
        branches::{Branch, Grown, no_such},
        hands::HandKind,
        package::Case,
        paging::after_last,
        state::{Inside, named},
    },
    time::Now,
};
use document::project_file::MOST_VARIANTS;
use operations::fault_of_gesture;
use protocol::{
    Decision, EventBody, MakeVariant, PageOf, Read, Refusal, RefusalCode, RemoveVariant,
    RenameVariant, Revision, Right, Variant, VariantChange, VariantId,
};
use std::sync::Arc;

/// Длиннее имя не поместится ни в одном списке, а лежит оно в каждом. Предел защищает память и чужие экраны, поэтому не
/// настройка; тот же он у всех имён языка сообщений.
const LONGEST_NAME: usize = 128;

/// Имя без пробелов по краям.
fn checked_name(name: &str) -> Result<String, Refusal> {
    let name = name.trim();
    let fits = (1..=LONGEST_NAME).contains(&name.chars().count());
    if fits && !name.chars().any(char::is_control) {
        return Ok(name.to_owned());
    }
    Err(Refusal::new(RefusalCode::OutOfRange)
        .because(reasons::VARIANT_NAME)
        .in_field("name"))
}

/// Свободных номеров не осталось. Выдать прежний нельзя: по нему помнят ответы, ссылки и права.
fn out_of_numbers() -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reasons::VARIANT_NUMBERS_ENDED)
}

fn not_main(variant: VariantId) -> Result<(), Refusal> {
    if variant != VariantId::MAIN {
        return Ok(());
    }
    Err(Refusal::new(RefusalCode::NotAllowedHere)
        .because(reasons::VARIANT_IS_MAIN)
        .in_field("variant"))
}

/// Что видели, решая о ветке.
#[derive(Clone, Copy)]
struct Seen {
    /// Версия самой ветки.
    at: Revision,
    /// Версия той, из которой она выросла, если решение стоит и на ней.
    into_at: Option<Revision>,
}

impl Inside {
    /// Ветка глазами клиента. Видно ли её вообще, решают раньше.
    fn describe_variant(
        &mut self,
        link: Link,
        variant: VariantId,
        now: Now,
    ) -> Result<Variant, Refusal> {
        let sees_names = self.detail_for(link, variant, now)? == Detail::Content;
        let parent = self.branches.grown(variant).map(|grown| grown.parent);
        let sees_parent = match parent {
            Some(parent) => self.detail_for(link, parent, now)? > Detail::Nothing,
            None => false,
        };
        let (is_yours, is_chosen) = (self.is_own(link, variant), self.chosen_by(link) == variant);
        let branch = self.branch(variant)?;
        let grown = self.branches.grown(variant);
        Ok(Variant {
            id: variant,
            name: grown.filter(|_| sees_names).map(|grown| grown.name.clone()),
            parent: grown.map(|grown| grown.parent).filter(|_| sees_parent),
            made_by: grown.and_then(|grown| grown.made_by.clone()),
            is_yours,
            revision: branch.revision(),
            is_unsaved: match grown {
                Some(grown) => grown.is_unsaved(),
                None => branch.editor.has_unsaved(),
            },
            is_chosen,
        })
    }

    /// Ветки, читать которые клиенту можно. О прочих он не узнаёт и того, что они есть.
    pub(super) fn variants_for(&mut self, link: Link, now: Now) -> Result<Vec<Variant>, Refusal> {
        self.hub.standing(link)?;
        let all: Vec<VariantId> = self.branches.each().map(|(variant, _)| variant).collect();
        let mut seen = Vec::with_capacity(all.len());
        for variant in all {
            if self.detail_for(link, variant, now)? > Detail::Nothing {
                seen.push(self.describe_variant(link, variant, now)?);
            }
        }
        Ok(seen)
    }

    /// Право, с которым заводят ветку. Номера у неё ещё нет, поэтому выданное на одни готовые ветки не годится.
    fn need_to_make(&mut self, link: Link, now: Now) -> Result<Need, Refusal> {
        let [own, direct] = [Right::EditOwnVariant, Right::EditDirectly].map(Need::new);
        let mut is_denied = |need: &Need| -> Result<bool, Refusal> {
            Ok(self.hub.explain(link, need, now)?.decision == Decision::Deny)
        };
        let is_only_direct = is_denied(&own)? && !is_denied(&direct)?;
        Ok(if is_only_direct { direct } else { own })
    }

    fn make(
        &mut self,
        case: &Case,
        wanted: &MakeVariant,
        name: String,
        now: Now,
    ) -> Result<Variant, Halted> {
        let link = case.link;
        self.begin_deed(case, now)?;
        let parent = wanted.parent;
        let read = Need::new(Right::ReadProject).in_variant(parent);
        let mut needs = vec![self.need_to_make(link, now)?, read];
        // Номер новой ветки известен заранее, а с ним и то, что в ней откроется.
        let next = self.branches.next_variant();
        if let Some(next) = next {
            needs.extend(self.reading_to_carry(link, (parent, next), now)?);
        }
        let needs = needs.into_iter();
        let needs = needs.map(|need| case.need(need));
        let needs: Vec<_> = needs.collect();
        // Есть ли такая ветка, говорят только тому, кому можно в неё заглянуть. А согласие «один раз» на отказ не тратят.
        self.hub
            .foresee_all(link, &needs, now)
            .map_err(Halted::Told)?;
        let branch = self
            .branch(parent)
            .map_err(|refusal| refusal.in_field("parent"))?;
        let at = wanted.at.unwrap_or_else(|| branch.revision());
        self.check_seen(parent, at)
            .map_err(|refusal| refusal.in_field("at"))?;
        // Сколько бы ни разрешила программа, больше, чем читают из файла, не заводят: иначе записанное не открылось бы.
        let most = self.limits.variants.min(MOST_VARIANTS);
        if self.branches.count() >= most {
            return Err(Refusal::new(RefusalCode::Busy)
                .because(reasons::TOO_MANY_VARIANTS)
                .with("most", most)
                .into());
        }
        let variant = next.ok_or_else(out_of_numbers)?;
        let branch = self.branch(parent)?;
        let sprout = branch.editor.sprout(named(at));
        let sprout =
            sprout.ok_or_else(|| crate::session::state::forgotten("at", branch.revision()))?;
        let is_shared = branch.editor.is_shared();
        let permits = self.hub.authorize_all(link, &needs, now);
        let permits = permits.map_err(Halted::Told)?;
        let base = sprout.document().clone();
        let mut editor = sprout.grow();
        if is_shared {
            editor.begin_sharing();
        }
        let branch = Branch::new(editor, self.hub.last_event());
        let made_by = match self.hub.standing(link)? {
            Standing::Owner => None,
            Standing::Guest(connector) => Some(connector.clone()),
        };
        let grown = Grown {
            name,
            parent,
            made_by,
            base: Base::new(base, branch.revision(), at),
            branch,
            grown_at: now.running,
        };
        self.branches.add(variant, grown);
        let made = self.describe_variant(link, variant, now)?;
        let body = EventBody::VariantsChanged {
            variant,
            change: VariantChange::Made,
        };
        self.end_deed(case, &permits, &made, body, now);
        Ok(made)
    }

    fn rename(
        &mut self,
        case: &Case,
        wanted: &RenameVariant,
        name: String,
        now: Now,
    ) -> Result<(), Halted> {
        self.begin_deed(case, now)?;
        let variant = wanted.variant;
        let seen = Seen {
            at: wanted.at,
            into_at: None,
        };
        let permits = self.permit_on(case, variant, seen, now)?;
        let grown = self.branches.grown_mut(variant);
        let grown = grown.ok_or_else(|| no_such(variant))?;
        let former = std::mem::replace(&mut grown.name, name);
        self.spent.leave(former);
        self.branches.touch();
        let body = EventBody::VariantsChanged {
            variant,
            change: VariantChange::Renamed,
        };
        self.end_deed(case, &permits, &(), body, now);
        Ok(())
    }

    /// Право на саму ветку: у своей и у чужой оно разное.
    fn permit_on(
        &mut self,
        case: &Case,
        variant: VariantId,
        seen: Seen,
        now: Now,
    ) -> Result<Vec<Permit>, Halted> {
        let site = self.site(case.link, variant, now)?;
        let need = case.need(site.editing());
        let needs = std::slice::from_ref(&need);
        let foreseen = self.hub.foresee_all(case.link, needs, now);
        foreseen.map_err(Halted::Told)?;
        not_main(variant)?;
        self.branch(variant)?;
        // Версии сверяют раньше, чем тратят согласие «один раз».
        self.check_unchanged(variant, seen.at, "at")?;
        let parent = self.branches.grown(variant).map(|own| own.parent);
        if let Some((parent, into_at)) = parent.zip(seen.into_at) {
            self.check_unchanged(parent, into_at, "into_at")?;
        }
        let permits = self.hub.authorize_all(case.link, needs, now);
        permits.map_err(Halted::Told)
    }

    /// Та ли это ветка, о которой решали: в ней нет ничего нового против версии `seen`. `field` — под каким именем её назвали.
    fn check_unchanged(
        &self,
        variant: VariantId,
        seen: Revision,
        field: &str,
    ) -> Result<(), Refusal> {
        self.check_seen(variant, seen)
            .map_err(|refusal| refusal.in_field(field))?;
        let now = self.revision(variant)?;
        if seen == now {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::Conflict)
            .because(reasons::VARIANT_CHANGED_SINCE)
            .in_field(field)
            .with("revision", now.0))
    }

    fn remove(&mut self, case: &Case, wanted: &RemoveVariant, now: Now) -> Result<(), Halted> {
        self.begin_deed(case, now)?;
        let link = case.link;
        let variant = wanted.variant;
        let is_owner = self.is_owner(link);
        // Правку чужой ветки ещё можно отменить, а убранную не вернуть: права править её для этого мало.
        if !is_owner && self.branches.grown(variant).is_some() && !self.is_own(link, variant) {
            let site = self.site(link, variant, now)?;
            let needs = [site.editing()];
            self.hub
                .foresee_all(link, &needs, now)
                .map_err(Halted::Told)?;
            return Err(Refusal::new(RefusalCode::Forbidden)
                .because(reasons::VARIANT_NOT_YOURS)
                .in_field("variant")
                .into());
        }
        let children: Vec<_> = self.branches.children_of(variant).collect();
        let seen = Seen {
            at: wanted.at,
            into_at: wanted.into_at,
        };
        let permits = self.permit_on(case, variant, seen, now)?;
        if !children.is_empty() {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::VARIANT_HAS_CHILDREN)
                .in_field("variant");
            // Которая из неё выросла, говорят, только если её видно: о прочих клиент знать не должен.
            for child in children {
                if self.detail_for(link, child, now)? > Detail::Nothing {
                    // Закроют её потом — забудет о ней и запомненный отказ.
                    let shown = Shown::naming("variant", child);
                    let refusal = refusal.with("variant", child.0);
                    return Err(Halted::Refused(ToldRefusal::showing(refusal, shown)));
                }
            }
            return Err(refusal.into());
        }
        self.check_no_own_hand_in(variant)?;
        self.end_gestures_in(variant, now);
        self.let_go_of_the_base(variant);
        let Some(gone) = self.branches.remove(variant, now.running) else {
            return Err(no_such(variant).into());
        };
        self.move_out_of(variant, gone.parent);
        self.spent.leave(gone);
        let former = self.branches.forget_gone(now.running);
        self.spent.leave_all(former);
        self.hub.drop_variant(variant, now);
        let body = EventBody::VariantsChanged {
            variant,
            change: VariantChange::Removed,
        };
        self.end_deed(case, &permits, &(), body, now);
        Ok(())
    }

    /// Рука окна о чужих делах не узнаёт: осталась бы без жеста — следующий её шаг лёг бы отдельной правкой в другую ветку.
    /// Поэтому ветку убирают, когда рука отпустит.
    fn check_no_own_hand_in(&self, variant: VariantId) -> Result<(), Refusal> {
        let mut hands = self.hands.values();
        if hands.any(|hand| hand.variant == variant && hand.kind == HandKind::Own) {
            return Err(Refusal::new(RefusalCode::Busy)
                .because(reasons::VARIANT_IN_HAND)
                .in_field("variant"));
        }
        Ok(())
    }

    /// Жесты на документе, которого больше не будет. Хозяевам говорят почему.
    fn end_gestures_in(&mut self, variant: VariantId, now: Now) {
        let hands = self.hands.iter();
        let hands = hands.filter(|(_, hand)| hand.variant == variant);
        let authors: Vec<_> = hands.map(|(author, _)| *author).collect();
        let refusal = Arc::new(
            Refusal::new(RefusalCode::Conflict)
                .because(reasons::GESTURE_LOST)
                .with("why", reasons::VARIANT_NOT_FOUND),
        );
        for author in authors {
            self.lose_hand(author, Arc::clone(&refusal), now);
        }
    }

    fn choose(
        &mut self,
        case: &Case,
        action: &str,
        variant: VariantId,
        now: Now,
    ) -> Result<(), Halted> {
        let link = case.link;
        self.begin_deed(case, now)?;
        let need = Need::new(Right::ReadProject).in_variant(variant);
        let need = case.need(need);
        let permit = self.hub.authorize(link, &need, now);
        let permit = permit.map_err(Halted::Told)?;
        self.branch(variant)?;
        let hand = self.open_hand(link)?;
        if hand.is_some_and(|(_, hand)| hand.kind == HandKind::Own && hand.variant != variant) {
            // Рука ведёт вещь этой ветки: переход бросил бы её на полпути.
            let open = document::editor::GestureError::AlreadyOpen;
            return Err(Refusal::from(fault_of_gesture(open)).into());
        }
        self.stand_in(link, variant);
        if self.is_owner(link) {
            self.branches.show(variant, now.running);
        }
        let body = EventBody::Acted {
            action: action.to_owned(),
            shelf: None,
            job: None,
        };
        self.end_deed(case, &[permit], &(), body, now);
        Ok(())
    }
}

impl Session {
    pub(super) fn make(&self, case: &Case, wanted: &MakeVariant) -> Result<Variant, Halted> {
        let name = checked_name(&wanted.name)?;
        let made = self.within(|inside, now| inside.make(case, wanted, name, now))?;
        // Сколько весит документ новой ветки, ещё предстоит узнать.
        self.tidy();
        Ok(made)
    }

    pub(super) fn rename(&self, case: &Case, wanted: &RenameVariant) -> Result<(), Halted> {
        let name = checked_name(&wanted.name)?;
        self.within(|inside, now| inside.rename(case, wanted, name, now))
    }

    pub(super) fn remove(&self, case: &Case, wanted: &RemoveVariant) -> Result<(), Halted> {
        self.within(|inside, now| inside.remove(case, wanted, now))
    }

    pub(super) fn choose(&self, case: &Case, variant: VariantId) -> Result<(), Halted> {
        self.within(|inside, now| inside.choose(case, super::CHOOSE, variant, now))
    }

    pub(super) fn list_page(&self, link: Link, read: &Read) -> Result<PageOf, Refusal> {
        let variant = read.place.variant;
        let (all, revision, event) = self.within(|inside, now| {
            let need = Need::new(Right::ReadProject)
                .in_variant(variant)
                .for_deed(&Deed::new("variants.list", &variant.0));
            let _permit = inside.hub.authorize(link, &need, now)?;
            let revision = inside.revision(variant)?;
            let event = inside.hub.last_event();
            Ok::<_, Refusal>((inside.variants_for(link, now)?, revision, event))
        })?;
        let page = read.page.as_ref();
        let number = |own: &Variant| own.id.0;
        // Номера растут, и дважды их не выдают: убранная ветка места остальных не сдвигает.
        let (shown, next) = after_last(&all, page, number, |last| {
            Ok(all.partition_point(|own| number(own) <= last))
        })?;
        Ok(PageOf {
            place: read.place.clone(),
            revision,
            event,
            preview: None,
            against: None,
            items: super::printed(&&all[shown]),
            next,
        })
    }
}
