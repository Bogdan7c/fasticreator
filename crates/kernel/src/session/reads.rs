//! Чтение: снимок берут под замком вместе с номером события, а разбирают снаружи.
use super::{
    Session,
    host::ProjectTurn,
    lock::shielded,
    state::{Inside, named},
};
use crate::{clients::Link, reasons, rights::Need, time::Now};
use document::{
    editor::{Author, Basis, Direction, DocumentRevision, GestureDraft, GestureStamp, SaveState},
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use operations::{Aim, Content, Shelf, Stage, Unborn};
use protocol::{
    Ask, Availability, CapabilityKind, DocumentState, EventNumber, OpenGesture, PageOf, PlaybackOf,
    Read, Refusal, RefusalCode, Revision, Right, Situation,
};
use std::{collections::BTreeMap, sync::Arc, time::SystemTime};

/// Документ глазами своего кода: окна или помощника внутри программы. Всё снято разом, а стоит несколько указателей.
#[derive(Clone, Debug)]
pub struct View {
    pub confirmed: Project,
    /// То, что видно: вместе с собственным жестом.
    pub shown: Project,
    /// То, от чего считают перетаскивание: без кадра под рукой.
    pub base: Project,
    pub revision: DocumentRevision,
    pub knowledge: Knowledge,
    /// Который это проект: с ним возвращают ответы, посчитанные по снимку.
    pub project: ProjectTurn,
    /// Снимок сделан сразу после этого события.
    pub event: EventNumber,
    pub gesture: Option<GestureStamp>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub file: SaveState,
    pub saved_at: Option<SystemTime>,
}

/// Снимок одной версии и всё, что нужно, чтобы его прочитать.
struct Taken {
    document: Arc<Project>,
    /// Жест, глазами которого читают.
    draft: Option<GestureDraft>,
    revision: Revision,
    knowledge: Knowledge,
    event: EventNumber,
    content: Content,
}

/// Адрес на проводе — адрес документа.
pub(super) fn address(place: &protocol::Place) -> Result<Place, Refusal> {
    super::check_variant(place.variant)?;
    operations::place_of(place).map_err(|fault| Refusal::from(fault).in_field("place"))
}

impl Inside {
    fn take(&mut self, link: Link, read: &Read, now: Now) -> Result<Taken, Refusal> {
        let need = Need::new(Right::ReadProject).in_variant(super::MAIN);
        // Разрешение на чтение дальше этого замка не живёт: снимок уже снят.
        let _permit = self.hub.authorize(link, &need, now)?;
        let author = self.author_of(link)?;
        let (document, draft, revision) = self.document_for(author, read)?;
        Ok(Taken {
            document,
            draft,
            revision,
            knowledge: self.editor.knowledge().clone(),
            event: self.hub.last_event(),
            content: self.content_for(link, super::MAIN, now)?,
        })
    }

    fn document_for(
        &self,
        author: Author,
        read: &Read,
    ) -> Result<(Arc<Project>, Option<GestureDraft>, Revision), Refusal> {
        if let Some(at) = read.at {
            if read.state != DocumentState::Confirmed {
                return Err(Refusal::new(RefusalCode::Malformed)
                    .because(reasons::REVISION_NOT_HERE)
                    .in_field("at"));
            }
            self.check_seen(at)
                .map_err(|refusal| refusal.in_field("at"))?;
            let stand = self.editor.standpoint(author, named(at));
            let stand = stand.ok_or_else(|| self.forgotten("at"))?;
            return Ok((Arc::new(stand.document().clone()), None, at));
        }
        let confirmed = || Arc::new(self.editor.confirmed_document().clone());
        Ok(match read.state {
            DocumentState::Confirmed => (confirmed(), None, self.revision()),
            DocumentState::WithMyPreview => {
                let draft = self.editor.gesture_draft(author);
                (confirmed(), draft, self.revision())
            }
            DocumentState::Saved => {
                let in_file = self.editor.document_in_file().zip(self.in_file);
                let (document, revision) = in_file.ok_or_else(|| {
                    Refusal::new(RefusalCode::NotFound).because(reasons::NEVER_SAVED)
                })?;
                (Arc::clone(document), None, revision)
            }
        })
    }

    fn situation(&mut self, link: Link, now: Now) -> Result<Situation, Refusal> {
        let author = self.author_of(link)?;
        let snapshot = self.hub.snapshot(link, now)?;
        let hand = self.hands.get(&author);
        let hand = hand.filter(|hand| hand.client == link.client());
        let playback = snapshot.playback.into_iter();
        Ok(Situation {
            project: self.world.project.clone(),
            variant: super::MAIN,
            revision: self.revision(),
            event: snapshot.event,
            file: self.file_state(),
            can_undo: self.editor.can_step(author, Direction::Back),
            can_redo: self.editor.can_step(author, Direction::Forward),
            gesture: hand.map(|hand| OpenGesture {
                gesture: hand.gesture,
                number: hand.number,
            }),
            grants: snapshot.grants,
            jobs: snapshot.jobs,
            leases: snapshot.leases,
            playback: playback
                .map(|(variant, state)| PlaybackOf { variant, state })
                .collect(),
            questions: snapshot.questions,
            refusals: snapshot.refusals,
            participants: snapshot.participants,
        })
    }

    fn view(&mut self, link: Link, now: Now) -> Result<(View, Option<GestureDraft>), Refusal> {
        for right in [Right::ReadProject, Right::ReadContent] {
            let need = Need::new(right).in_variant(super::MAIN);
            let _permit = self.hub.authorize(link, &need, now)?;
        }
        let author = self.author_of(link)?;
        let editor = &self.editor;
        let confirmed = editor.confirmed_document().clone();
        let view = View {
            shown: confirmed.clone(),
            base: confirmed.clone(),
            confirmed,
            revision: editor.revision(),
            knowledge: editor.knowledge().clone(),
            project: ProjectTurn(self.world.number),
            event: self.hub.last_event(),
            gesture: None,
            can_undo: editor.can_step(author, Direction::Back),
            can_redo: editor.can_step(author, Direction::Forward),
            file: editor.save_state(),
            saved_at: editor.saved_at(),
        };
        Ok((view, editor.gesture_draft(author)))
    }
}

impl Session {
    /// Документ целиком, без перевода в текст. Для своего кода внутри программы: тексты и названия здесь видны, поэтому
    /// право на содержимое нужно и ему.
    pub fn view(&self, link: Link) -> Result<View, Refusal> {
        let (view, draft) = self.within(|inside, now| inside.view(link, now))?;
        let Some(mut draft) = draft else {
            return Ok(view);
        };
        // Чужая правка могла выйти только что: показать жест на прежней версии — показать вчерашнее.
        shielded(|| draft.catch_up())?;
        Ok(View {
            shown: draft.document().clone(),
            base: draft.base().clone(),
            gesture: Some(draft.stamp()),
            ..view
        })
    }

    pub(super) fn read(&self, link: Link, read: &Read) -> Result<PageOf, Refusal> {
        super::check_variant(read.place.variant)?;
        let mut taken = self.within(|inside, now| inside.take(link, read, now))?;
        shielded(|| {
            if let Some(draft) = &mut taken.draft {
                draft.catch_up();
            }
            taken.answer(read)
        })?
    }

    pub(super) fn situation(&self, link: Link) -> Result<Situation, Refusal> {
        self.within(|inside, now| inside.situation(link, now))
    }

    pub(super) fn availability(
        &self,
        link: Link,
        ask: &Ask,
    ) -> Result<(Revision, BTreeMap<String, Availability>), Refusal> {
        let place = address(&ask.place)?;
        let aim = Aim::read(&ask.objects, ask.at.as_deref()).map_err(Refusal::from)?;
        let read = Read {
            query: String::new(),
            input: protocol::Value::Null,
            place: ask.place.clone(),
            state: DocumentState::Confirmed,
            at: None,
            page: None,
        };
        let taken = self.within(|inside, now| inside.take(link, &read, now))?;
        let (known, _) = self.capabilities();
        let known: BTreeMap<_, _> = known.iter().map(|own| (own.id.as_str(), own)).collect();
        let all = || {
            let done = known.values();
            let done = done.filter(|own| own.kind != CapabilityKind::Query);
            done.map(|own| own.id.clone()).collect()
        };
        let names: Vec<String> = if ask.operations.is_empty() {
            all()
        } else {
            ask.operations.clone()
        };
        let lacking = self.within(|inside, now| {
            let mut lacking = BTreeMap::new();
            for name in &names {
                let rights = known.get(name.as_str()).map(|own| own.rights.as_slice());
                if let Some(refusal) = inside.lacks(link, rights.unwrap_or_default(), now)? {
                    lacking.insert(name.clone(), refusal);
                }
            }
            Ok::<_, Refusal>(lacking)
        })?;
        let stage = Stage {
            snapshot: &taken.document,
            place,
            variant: super::MAIN,
            basis: Basis::Final(&taken.knowledge),
        };
        let list = shielded(|| {
            let said = names.into_iter().map(|name| {
                let kind = known.get(name.as_str()).map(|own| own.kind);
                let availability = match (lacking.get(&name), kind) {
                    (Some(refusal), _) => Availability::Refused(refusal.clone()),
                    (None, Some(CapabilityKind::Command)) => probe(stage, &name, &aim),
                    (None, Some(_)) => Availability::Ready,
                    (None, None) => Availability::Refused(
                        Refusal::new(RefusalCode::UnknownOperation).with("got", name.as_str()),
                    ),
                };
                (name, availability)
            });
            said.collect()
        })?;
        Ok((taken.revision, list))
    }
}

fn probe(stage: Stage<'_>, name: &str, aim: &Aim) -> Availability {
    let probe = operations::probe(stage, name, aim);
    probe.map_or_else(
        || Availability::Refused(Refusal::new(RefusalCode::UnknownOperation)),
        |probe| probe.availability,
    )
}

impl Taken {
    fn answer(&self, read: &Read) -> Result<PageOf, Refusal> {
        let unborn = self.draft.as_ref().map(GestureDraft::numbers);
        let unborn = Unborn::numbered(unborn.unwrap_or_default());
        let place = unborn.real_place(read.place.clone());
        let document = self
            .draft
            .as_ref()
            .map_or(&*self.document, GestureDraft::document);
        let mut input = read.input.clone();
        // Чтению без условий входа не присылают.
        if input.is_null() {
            input = protocol::Value::Object(serde_json::Map::new());
        }
        unborn.input(&read.query, &mut input);
        let shelf = Shelf {
            document,
            knowledge: &self.knowledge,
            place: address(&place)?,
        };
        let answer = operations::answer(shelf, &read.query, &input, read.page.as_ref());
        let mut answer = answer.map_err(|refusal| unborn.refusal(refusal))?;
        if self.content == Content::Hidden {
            operations::hide_content(&read.query, &mut answer.items);
        }
        unborn.answer(&read.query, &mut answer.items);
        Ok(PageOf {
            place: read.place.clone(),
            revision: self.revision,
            event: self.event,
            items: answer.items,
            next: answer.next,
        })
    }
}
