//! Чтение: снимок берут под замком вместе с номером события, а разбирают снаружи.
use super::{
    Session,
    branches::Branch,
    host::{Learned, ProjectTurn},
    lock::shielded,
    paging::{Paging, moved_if_forgotten},
    ports::{Ports, ReadingAsked},
    saving::WorkVersion,
    state::{Ground, Inside, Released, Where, forgotten, named, told},
};
use crate::{
    clients::Link,
    detail::Detail,
    reasons,
    rights::{Deed, Need},
    time::Now,
};
use document::{
    editor::{Author, Basis, Direction, DocumentRevision, GestureDraft, GestureStamp, SaveState},
    model::{
        identity::ProjectIdentity,
        ids::ClipId,
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use operations::{Aim, Content, Shelf, Stage, Unborn};
use protocol::{
    ActsOn, Ask, Availability, Capability, CapabilityKind, DocumentState, EventNumber, OpenGesture,
    PageOf, PlaybackOf, Read, Refusal, RefusalCode, Revision, Right, Situation, VariantId,
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::SystemTime,
};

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
    /// Какая это ветка.
    pub variant: VariantId,
    /// До какого места к этому мигу дошла работа во всех ветках.
    pub work: WorkVersion,
    /// Который это проект: с ним возвращают ответы, посчитанные по снимку.
    pub project: ProjectTurn,
    /// Снимок сделан сразу после этого события.
    pub event: EventNumber,
    /// Свой жест этого подключения. Жест другого окна здесь не виден: его двигает и показывает оно само.
    pub gesture: Option<GestureStamp>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Лежит ли в файле весь проект, со всеми ветками.
    pub file: SaveState,
    pub saved_at: Option<SystemTime>,
    /// Кто этот проект и чья он копия. `None` — его ещё не назвали.
    pub identity: Option<ProjectIdentity>,
    /// Файл сейчас пишут.
    pub is_writing: bool,
    /// Сейчас пишут один счёт номеров.
    pub is_counting: bool,
    /// Счёт номеров в файле отстал от документа.
    pub has_unkept_numbers: bool,
}

impl View {
    /// Версия снимка, как её называют клиентам и [`Host::revision`](super::Host::revision).
    pub fn version(&self) -> Revision {
        told(self.revision)
    }

    /// Ответы, посчитанные по этому снимку, вместе с тем, от чего их считали: [`Host::learn`](super::Host::learn).
    pub fn learned(&self, told: Knowledge) -> Learned {
        Learned {
            about: self.project,
            seen: self.knowledge.clone(),
            told,
        }
    }
}

/// Подтверждённый документ одной версии вместе с тем, что о нём посчитали службы. Стоит несколько указателей. По нему считают
/// кадр, звук и экспорт: правки, вышедшие позже, результата не касаются.
#[derive(Clone, Debug)]
pub struct Frozen {
    pub document: Project,
    pub knowledge: Knowledge,
    pub variant: VariantId,
    pub revision: Revision,
    pub project: ProjectTurn,
    /// Чьи связи сняли, открывая этот проект: в файле они шли по кругу.
    pub untied: Arc<[ClipId]>,
}

/// Жест, глазами которого читают.
struct InHand {
    draft: GestureDraft,
    /// Как его знает клиент.
    named: OpenGesture,
}

/// Снимок одной версии и всё, что нужно, чтобы его прочитать.
struct Taken {
    document: Arc<Project>,
    hand: Option<InHand>,
    revision: Revision,
    knowledge: Knowledge,
    event: EventNumber,
    content: Content,
}

/// Адрес на проводе — адрес документа.
pub(super) fn address(place: &protocol::Place) -> Result<Place, Refusal> {
    operations::place_of(place).map_err(|fault| Refusal::from(fault).in_field("place"))
}

/// Которую версию читают: сама она и событие, после которого идёт всё, чего в ней ещё нет.
type Asked = (Arc<Project>, Released);

impl Inside {
    fn take(&mut self, link: Link, read: &Read, now: Now) -> Result<Taken, Refusal> {
        let variant = read.place.variant;
        // Согласие «один раз» — на это самое чтение: имя и вход входят в дело, как у действий.
        let deed = Deed::of(&read.query, &(&read.place, read.state, &read.input));
        let need = Need::new(Right::ReadProject)
            .in_variant(variant)
            .for_deed(&deed);
        // Разрешение на чтение дальше этого замка не живёт: снимок уже снят.
        let _permit = self.hub.authorize(link, &need, now)?;
        let author = self.author_of(link)?;
        let (document, version) = self.document_for(author, read)?;
        let hand = match read.state {
            DocumentState::WithMyPreview => self.in_hand(link, variant)?,
            DocumentState::Confirmed | DocumentState::Saved => None,
        };
        let detail = self.detail_for(link, variant, now)?;
        Ok(Taken {
            document,
            hand,
            revision: version.revision,
            knowledge: self.branch(variant)?.editor.knowledge().clone(),
            event: version.event,
            content: if detail == Detail::Content {
                Content::Shown
            } else {
                Content::Hidden
            },
        })
    }

    /// Свой жест, если он ведёт документ этой ветки.
    fn in_hand(&mut self, link: Link, variant: VariantId) -> Result<Option<InHand>, Refusal> {
        let hand = self.open_hand(link)?;
        let Some((author, hand)) = hand.filter(|(_, hand)| hand.variant == variant) else {
            return Ok(None);
        };
        let named = OpenGesture {
            gesture: hand.gesture,
            number: hand.number,
        };
        let draft = self.draft_of(author)?;
        Ok(Some(InHand { draft, named }))
    }

    fn document_for(&self, author: Author, read: &Read) -> Result<Asked, Refusal> {
        let variant = read.place.variant;
        let branch = self.branch(variant)?;
        if let Some(at) = read.at {
            if read.state != DocumentState::Confirmed {
                return Err(Refusal::new(RefusalCode::Malformed)
                    .because(reasons::REVISION_NOT_HERE)
                    .in_field("at"));
            }
            self.check_seen(variant, at)
                .map_err(|refusal| refusal.in_field("at"))?;
            let stand = branch.editor.standpoint(author, named(at));
            let stand = stand.ok_or_else(|| forgotten("at", branch.revision()))?;
            let document = Arc::new(stand.document().clone());
            return Ok((document, branch.released_as(at)));
        }
        match read.state {
            DocumentState::Confirmed | DocumentState::WithMyPreview => {
                let document = Arc::new(branch.editor.confirmed_document().clone());
                // О нынешней версии рассказано всё, что вообще было: пересылать клиенту знакомое незачем.
                let version = Released {
                    revision: branch.revision(),
                    event: self.hub.last_event(),
                };
                Ok((document, version))
            }
            DocumentState::Saved => {
                let in_file = branch.editor.document_in_file().zip(branch.in_file);
                let (document, version) = in_file.ok_or_else(|| {
                    Refusal::new(RefusalCode::NotFound).because(reasons::NEVER_SAVED)
                })?;
                Ok((Arc::clone(document), version))
            }
        }
    }

    /// Подтверждённое в этой ветке: по нему считают кадр, звук, видео и ответ программы.
    pub(super) fn frozen(&self, variant: VariantId) -> Result<Frozen, Refusal> {
        let branch = self.branch(variant)?;
        Ok(Frozen {
            document: branch.editor.confirmed_document().clone(),
            knowledge: branch.editor.knowledge().clone(),
            variant,
            revision: branch.revision(),
            project: ProjectTurn(self.world.number),
            untied: Arc::clone(&self.world.untied),
        })
    }

    /// Все ветки, главная первой.
    pub(super) fn frozen_all(&self) -> Vec<Frozen> {
        let variants = self.branches.each().map(|(variant, _)| variant);
        // Каждая из них есть: их только что перечислили под этим же замком.
        variants.filter_map(|own| self.frozen(own).ok()).collect()
    }

    /// Права на чтение, на которое отвечает программа, и о какой версии документа тогда шла речь.
    ///
    /// Чтению обо всей программе ветка ни к чему, какую бы ни назвали: есть ли такая, оно не говорит и отвечает при главной.
    fn admit_reading(
        &mut self,
        link: Link,
        (reading, read): (&Capability, &Read),
        now: Now,
    ) -> Result<(Frozen, EventNumber, Content), Refusal> {
        let variant = read.place.variant;
        let deed = Deed::of(&reading.id, &(&read.place, &read.input));
        let need = |right| match reading.acts_on {
            ActsOn::OneVariant => Need::new(right).in_variant(variant).for_deed(&deed),
            ActsOn::Whole => Need::new(right).for_deed(&deed),
        };
        for right in &reading.rights {
            let _permit = self.hub.authorize(link, &need(*right), now)?;
        }
        let is_shown = self.hub.is_open(link, &need(Right::ReadContent), now)?;
        let content = if is_shown {
            Content::Shown
        } else {
            Content::Hidden
        };
        let variant = match reading.acts_on {
            ActsOn::OneVariant => variant,
            ActsOn::Whole => VariantId::MAIN,
        };
        Ok((self.frozen(variant)?, self.hub.last_event(), content))
    }

    fn situation(&mut self, link: Link, now: Now) -> Result<Situation, Refusal> {
        let author = self.author_of(link)?;
        let shown = self.readable_choice(link, now)?;
        let snapshot = self.hub.snapshot(link, now)?;
        let hand = self.open_hand(link)?.map(|(_, hand)| OpenGesture {
            gesture: hand.gesture,
            number: hand.number,
        });
        let playback = snapshot.playback.into_iter();
        let branch = shown.map(|variant| self.branch(variant)).transpose()?;
        let can_step =
            |direction| branch.is_some_and(|branch| branch.editor.can_step(author, direction));
        let work = self.branches.work_version();
        Ok(Situation {
            work,
            project: self.world.project.clone(),
            variant: shown.unwrap_or(VariantId::MAIN),
            revision: branch.map_or(Revision(0), Branch::revision),
            event: snapshot.event,
            file: self.file_state(),
            file_trouble: self.file_trouble.map(str::to_owned),
            can_undo: can_step(Direction::Back),
            can_redo: can_step(Direction::Forward),
            gesture: hand,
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

    /// Ветка, о которой снимку состояния можно говорить: та, что клиент показывает, а закрыта она ему — главная. Закрыта и та —
    /// ни о какой: версия и отмена чужой ветки тоже сведения о ней.
    fn readable_choice(&mut self, link: Link, now: Now) -> Result<Option<VariantId>, Refusal> {
        for variant in [self.chosen_by(link), VariantId::MAIN] {
            let need = Need::new(Right::ReadProject).in_variant(variant);
            // Открыто — значит без вопроса: пока о чтении ещё надо спрашивать, о ветке молчат так же, как при запрете.
            if self.hub.is_open(link, &need, now)? {
                return Ok(Some(variant));
            }
        }
        Ok(None)
    }

    fn view(
        &mut self,
        link: Link,
        place: Where,
        now: Now,
    ) -> Result<(View, Option<GestureDraft>), Refusal> {
        let variant = match place {
            Where::Named(variant) => variant,
            Where::Chosen => self.chosen_by(link),
        };
        let deed = Deed::new("view", &variant.0);
        for need in self.site(link, variant, now)?.seeing() {
            let need = need.for_deed(&deed);
            let _permit = self.hub.authorize(link, &need, now)?;
        }
        let hand = self.in_hand(link, variant)?;
        let author = self.author_of(link)?;
        let editor = &self.branch(variant)?.editor;
        // Файл у проекта один, и пишет его главная ветка: чем кончилась запись, знает она.
        let main = &self.branches.main().editor;
        let confirmed = editor.confirmed_document().clone();
        let view = View {
            shown: confirmed.clone(),
            base: confirmed.clone(),
            confirmed,
            revision: editor.revision(),
            knowledge: editor.knowledge().clone(),
            variant,
            work: self.branches.work_version(),
            project: ProjectTurn(self.world.number),
            event: self.hub.last_event(),
            gesture: None,
            can_undo: editor.can_step(author, Direction::Back),
            can_redo: editor.can_step(author, Direction::Forward),
            file: self.save_state(),
            saved_at: main.saved_at(),
            identity: main.identity(),
            is_writing: main.save_in_progress(),
            is_counting: main.is_counting(),
            has_unkept_numbers: main.has_unkept_numbers(),
        };
        if place == Where::Chosen {
            self.stand_in(link, variant);
        }
        Ok((view, hand.map(|hand| hand.draft)))
    }
}

/// Имя у чтения одно на весь словарь: язык документа, сама сессия и всё, на что отвечает программа. Повторись оно — отвечал бы тот, кого спросили первым, и молча: чтение
/// документа пропало бы за чтением службы. Имена написаны в коде, поэтому с такой ошибкой сессия не открывается вовсе.
pub(super) fn check_names(ports: &Ports) -> Result<(), Refusal> {
    // Упавший список — не повтор: что с ним делать, решают там, где его показывают.
    let of_program = shielded(|| ports.readings.list()).unwrap_or_default();
    let document = operations::Query::LIST.iter().map(|own| own.name);
    let mut known: HashSet<&str> = document.collect();
    for reading in &of_program {
        let name = reading.id.as_str();
        if super::variants::is_own_query(name) || !known.insert(name) {
            return Err(Refusal::new(RefusalCode::Failed)
                .because(reasons::QUERY_NAMED_TWICE)
                .with("query", name));
        }
    }
    Ok(())
}

impl Session {
    /// Документ целиком, без перевода в текст. Для своего кода внутри программы: тексты и названия здесь видны, поэтому
    /// право на содержимое нужно и ему.
    pub fn view(&self, link: Link) -> Result<View, Refusal> {
        self.look_at(link, Where::Chosen)
    }

    /// То же о названной ветке, какую бы клиент ни показывал.
    pub fn view_in(&self, link: Link, variant: VariantId) -> Result<View, Refusal> {
        self.look_at(link, Where::Named(variant))
    }

    fn look_at(&self, link: Link, place: Where) -> Result<View, Refusal> {
        let (view, draft) = self.within(|inside, now| inside.view(link, place, now))?;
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
        if super::variants::is_own_query(&read.query) {
            return self.answer_own(link, read);
        }
        let mut own = self.readings().iter();
        if let Some(reading) = own.find(|own| own.id == read.query) {
            return self.read_from_program(link, read, reading);
        }
        if let Some(refusal) = shielded(|| self.0.ports.readings.why_absent(&read.query))? {
            return Err(refusal.with("query", read.query.as_str()));
        }
        let paging = Paging::<3>::of(read.page.as_ref())?;
        // Продолжают ту же версию, что и начали, даже если клиент её не назвал.
        let begun = paging.about.map(|[revision, ..]| Revision(revision));
        let pinned = begun.filter(|_| read.state == DocumentState::Confirmed && read.at.is_none());
        let read = &Read {
            at: read.at.or(pinned),
            page: paging.page.clone(),
            ..read.clone()
        };
        let taken = self.within(|inside, now| inside.take(link, read, now));
        let mut taken = match pinned {
            Some(_) => taken.map_err(moved_if_forgotten)?,
            None => taken?,
        };
        shielded(|| {
            if let Some(hand) = &mut taken.hand {
                hand.draft.catch_up();
            }
            let page = taken.answer(read)?;
            // Под рукой список свой у каждого шага жеста.
            let [gesture, step] = page
                .preview
                .map_or([0, 0], |hand| [hand.gesture.0, hand.number]);
            let next = paging.go_on([page.revision.0, gesture, step], page.next)?;
            Ok(PageOf { next, ..page })
        })?
    }

    /// Чтение, о котором документ не знает. Версия и событие в ответе говорят, когда его читали.
    fn read_from_program(
        &self,
        link: Link,
        read: &Read,
        reading: &Capability,
    ) -> Result<PageOf, Refusal> {
        if read.at.is_some() {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::REVISION_NOT_HERE)
                .in_field("at"));
        }
        if read.state != DocumentState::Confirmed {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::ONLY_CONFIRMED)
                .in_field("state"));
        }
        // Ответ возвращает адрес просьбы. Чтению, у которого места нет, чужой адрес приписывать нельзя.
        if read.place != protocol::Place::root(read.place.variant) {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::ONLY_ROOT)
                .in_field("place"));
        }
        let (frozen, event, content) =
            self.within(|inside, now| inside.admit_reading(link, (reading, read), now))?;
        let revision = frozen.revision;
        let port = &self.0.ports.readings;
        let asked = ReadingAsked {
            client: link.client(),
            query: &read.query,
            content,
            input: &read.input,
            page: read.page.as_ref(),
            frozen,
        };
        let answered_in = protocol::Place::root(asked.frozen.variant);
        let answer = shielded(|| port.read(&asked))??;
        Ok(PageOf {
            place: answered_in,
            revision,
            event,
            preview: None,
            against: None,
            items: answer.items,
            next: answer.next,
        })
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
        let variant = ask.place.variant;
        let mut said = self.within(|inside, now| {
            let site = inside.site(link, variant, now)?;
            let mut said = BTreeMap::new();
            for name in &names {
                let known = known.get(name.as_str());
                let ground = match known.map(|own| own.acts_on) {
                    Some(ActsOn::Whole) => Ground::Whole,
                    Some(ActsOn::OneVariant) | None => Ground::One(site),
                };
                let rights = known.map(|own| own.rights.as_slice()).unwrap_or_default();
                let needs = rights.iter().map(|right| ground.need(*right));
                let lacking = inside.hub.lacks(link, needs, now)?;
                if let Some((need, verdict)) = lacking {
                    let refusal = verdict.refusal(&need);
                    said.insert(name.clone(), Availability::Refused(refusal));
                }
            }
            Ok::<_, Refusal>(said)
        })?;
        let stage = Stage {
            snapshot: &taken.document,
            place,
            variant,
            basis: Basis::Final(&taken.knowledge),
        };
        let ports = &self.0.ports;
        let is_among = |list: &[Capability], name: &str| list.iter().any(|own| own.id == name);
        for name in names {
            if said.contains_key(&name) {
                continue;
            }
            let kind = known.get(name.as_str()).map(|own| own.kind);
            let availability = match kind {
                Some(CapabilityKind::Command) => shielded(|| probe(stage, &name, &aim))?,
                // Есть ли файл и видеокарта, свободен ли кодек, знает только программа.
                Some(_) if is_among(self.actions(), &name) => {
                    asked_of_program(|| ports.actions.ready(&name))
                }
                Some(_) if is_among(self.resources(), &name) => {
                    asked_of_program(|| ports.resources.ready(&name))
                }
                Some(_) if is_among(self.readings(), &name) => {
                    asked_of_program(|| ports.readings.ready(&name))
                }
                Some(_) => Availability::Ready,
                None => Availability::Refused(shielded(|| {
                    let absent = ports.actions.why_absent(&name);
                    let absent = absent.or_else(|| ports.readings.why_absent(&name));
                    let unknown = Refusal::new(RefusalCode::UnknownOperation);
                    absent.unwrap_or(unknown).with("got", name.as_str())
                })?),
            };
            said.insert(name, availability);
        }
        Ok((taken.revision, said))
    }
}

fn asked_of_program(ready: impl FnOnce() -> Result<(), Refusal>) -> Availability {
    match shielded(ready) {
        Ok(Ok(())) => Availability::Ready,
        Ok(Err(refusal)) | Err(refusal) => Availability::Refused(refusal),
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
        // Снятый жест ничего не показывает: под ним подтверждённое.
        let hand = self.hand.as_ref();
        let hand = hand.filter(|hand| hand.draft.lost().is_none());
        let unborn = hand.map(|hand| hand.draft.numbers());
        let unborn = Unborn::numbered(unborn.unwrap_or_default());
        let place = unborn.real_place(read.place.clone());
        let document = hand.map_or(&*self.document, |hand| hand.draft.document());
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
            preview: hand.map(|hand| hand.named),
            against: None,
            items: answer.items,
            next: answer.next,
        })
    }
}
