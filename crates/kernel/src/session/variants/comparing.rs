//! Сравнение веток: база, моё, их — по объектам и свойствам.
//!
//! Снимки берут под замком, а считают снаружи: длинное сравнение не держит ничьих правок.
use super::Session;
use crate::{
    clients::Link,
    detail::Detail,
    reasons,
    rights::{Deed, Need},
    session::{
        lock::shielded,
        paging::{Paging, moved_if_forgotten},
        state::{Inside, Released},
    },
    time::Now,
};
use document::model::{
    knowledge::Knowledge,
    project::{Difference as Found, Project, Reason, Sides, Whose},
};
use operations::{Content, Unborn, object_name, page_of, title_of, unit_name, value_of_unit};
use protocol::{
    CompareVariants, Comparison, Difference, PageOf, Read, Refusal, RefusalCode, Revision, Right,
    Side, Value, VariantId, VariantVersion,
};

/// Две ветки и документ, из которого обе выросли.
struct Compared {
    /// Какую сравнивают и с какой.
    theirs: VariantId,
    ours: VariantVersion,
    base: Project,
    /// Которое оно по счёту: приняли часть работы — и сравнение уже другое.
    base_number: u64,
    their_document: Project,
    our_document: Project,
    knowledge: Knowledge,
    version: Released,
    detail: Detail,
}

impl Inside {
    /// Обе ветки клиент обязан видеть: одна рассказала бы ему о другой. Сколько показать, решает та, которой видно меньше.
    fn begin_comparison(
        &mut self,
        link: Link,
        (theirs, at): (VariantId, Option<Revision>),
        (with, with_at): (Option<VariantId>, Option<Revision>),
        now: Now,
    ) -> Result<Compared, Refusal> {
        let against = (with.map(|own| own.0), with_at.map(|own| own.0));
        let deed = Deed::new("variant.compare", &(theirs.0, at.map(|own| own.0), against));
        let read = |variant| {
            let need = Need::new(Right::ReadProject).in_variant(variant);
            need.for_deed(&deed)
        };
        self.hub.foresee_all(link, &[read(theirs)], now)?;
        self.branch(theirs)?;
        let parent = self.branches.grown(theirs).map(|grown| grown.parent);
        let ours = with.or(parent).unwrap_or(theirs);
        // Снимки снимут под этим же замком: дальше разрешения не живут.
        let _permits = self
            .hub
            .authorize_all(link, &[read(theirs), read(ours)], now)?;
        self.branch(ours)
            .map_err(|refusal| refusal.in_field("with"))?;
        // Отсчитывают от начала той из двух, что выросла из другой. Родства нет — от начала сравниваемой: с тех пор, как она
        // появилась, ветки и расходились.
        let grown = [(theirs, ours), (ours, theirs)].map(|(child, parent)| {
            let grown = self.branches.grown(child);
            grown.filter(|grown| grown.parent == parent)
        });
        let related = grown.into_iter().flatten().next();
        let any = || [theirs, ours].map(|one| self.branches.grown(one));
        let grown = related.or_else(|| any().into_iter().flatten().next());
        let grown = grown.filter(|_| theirs != ours).ok_or_else(|| {
            Refusal::new(RefusalCode::Malformed)
                .because(reasons::VARIANT_SAME)
                .in_field("with")
        })?;
        let base = grown.base.taken();
        let branch = self.branch(theirs)?;
        let version = at.map_or_else(|| branch.current(), |at| branch.released_as(at));
        let our_branch = self.branch(ours)?;
        let (our_revision, our_document) = match with_at {
            None => {
                let document = our_branch.editor.confirmed_document();
                (our_branch.revision(), document.clone())
            }
            Some(at) => {
                let document = self.document_at(ours, at);
                (at, document.map_err(|refusal| refusal.in_field("with_at"))?)
            }
        };
        let compared = Compared {
            theirs,
            ours: VariantVersion {
                variant: ours,
                revision: our_revision,
            },
            base: base.document,
            base_number: base.number,
            their_document: self.document_at(theirs, version.revision)?,
            our_document,
            knowledge: self.branch(theirs)?.editor.knowledge().clone(),
            version: Released {
                // О нынешней версии рассказано всё, что вообще было.
                event: if at.is_none() {
                    self.hub.last_event()
                } else {
                    version.event
                },
                ..version
            },
            detail: Detail::Nothing,
        };
        let [their_detail, our_detail] =
            [theirs, ours].map(|variant| self.detail_for(link, variant, now));
        Ok(Compared {
            detail: their_detail?.min(our_detail?),
            ..compared
        })
    }
}

impl Compared {
    /// Все перемены, о которых спросили. Значений здесь ещё нет: их читают только у тех, что показывают.
    fn found(&self, only: &[Side]) -> Vec<Found> {
        let sides = Sides {
            base: &self.base,
            ours: &self.our_document,
            theirs: &self.their_document,
        };
        let mut found = sides.differences(&self.knowledge);
        if !only.is_empty() {
            found.retain(|one| only.contains(&side_of(one.whose)));
        }
        found
    }

    fn told(&self, found: &Found) -> Difference {
        let object = object_name(found.unit.object);
        // Объект мог остаться только на одной стороне: имя берут там, где он есть.
        let documents = [&self.their_document, &self.our_document, &self.base];
        let place = found.unit.place;
        let title = documents.into_iter().find_map(|document| {
            let seen = document.seen_from(place, &self.knowledge).ok()?;
            title_of(&seen, &object)
        });
        let content = if self.detail == Detail::Content {
            Content::Shown
        } else {
            Content::Hidden
        };
        // Обе ветки подтверждены: номеров, которых называть нельзя, в них нет.
        let names = Unborn::default();
        let value = |document: &Project| -> Option<Value> {
            value_of_unit(document, found.unit, content, &names)
        };
        let dispute = found.dispute.as_ref();
        let because_of = dispute.filter(|own| own.ours != own.theirs);
        Difference {
            side: side_of(found.whose),
            unit: unit_name(found.unit, self.theirs),
            title: title.filter(|_| self.detail == Detail::Content),
            base: value(&self.base),
            ours: value(&self.our_document),
            theirs: value(&self.their_document),
            rule: dispute.and_then(|own| match own.reason {
                Reason::Broken(rule) => Some(rule.code().to_owned()),
                Reason::SamePart | Reason::SameSpot => None,
            }),
            because_of: because_of.map(|own| unit_name(own.ours, self.ours.variant)),
        }
    }
}

const fn side_of(whose: Whose) -> Side {
    match whose {
        Whose::Disputed => Side::Dispute,
        Whose::Theirs => Side::Theirs,
        Whose::Ours => Side::Ours,
        Whose::Both => Side::Same,
    }
}

impl Session {
    pub(super) fn compare(
        &self,
        link: Link,
        variant: VariantId,
        how: &CompareVariants,
    ) -> Result<Comparison, Refusal> {
        let with = (how.with, how.with_at);
        let compared =
            self.within(|inside, now| inside.begin_comparison(link, (variant, None), with, now))?;
        shielded(|| {
            let found = compared.found(&how.only);
            Comparison {
                theirs: VariantVersion {
                    variant,
                    revision: compared.version.revision,
                },
                ours: compared.ours,
                differences: found.iter().map(|one| compared.told(one)).collect(),
            }
        })
    }

    pub(super) fn compare_page(
        &self,
        link: Link,
        read: &Read,
        how: &CompareVariants,
    ) -> Result<PageOf, Refusal> {
        let paging = Paging::<3>::of(read.page.as_ref())?;
        // Продолжают о тех же версиях, что и начали, даже если клиент их не назвал. А начало ветки прежним не прочесть: сдвинули
        // его — и продолжать нечего.
        let begun = paging.about;
        let begun = begun.map(|[theirs, ours, _]| [theirs, ours].map(Revision));
        let theirs = (
            read.place.variant,
            read.at.or(begun.map(|[theirs, _]| theirs)),
        );
        let with = (how.with, how.with_at.or(begun.map(|[_, ours]| ours)));
        let compared = self.within(|inside, now| inside.begin_comparison(link, theirs, with, now));
        let compared = match begun {
            Some(_) => compared.map_err(moved_if_forgotten)?,
            None => compared?,
        };
        let about = [
            compared.version.revision.0,
            compared.ours.revision.0,
            compared.base_number,
        ];
        // Сдвинулось начало — считать всё сравнение ради отказа незачем.
        paging.go_on(about, None)?;
        shielded(|| {
            let found = compared.found(&how.only);
            let (shown, next) = page_of(found.len(), paging.page.as_ref())?;
            let items: Vec<_> = found[shown].iter().map(|one| compared.told(one)).collect();
            Ok(PageOf {
                place: read.place.clone(),
                revision: compared.version.revision,
                event: compared.version.event,
                preview: None,
                against: Some(compared.ours),
                items: super::printed(&items),
                next: paging.go_on(about, next)?,
            })
        })?
    }
}
