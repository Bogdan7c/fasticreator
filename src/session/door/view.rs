//! Всё о двери, что показывает окно настроек. Слов для человека здесь почти нет: их подбирает окно.
use super::{Access, Connector, Deed, DoorDesk, gates::Gate, seconds_since_1970};
use channel::{TurnedAway, Way};
use kernel::{DiskFiles, FolderProblem, Rights};
use protocol::{
    ClientId, ClientName, ConnectorId, Participant, Question, RefusalNote, Request, RequestId,
    ServerMessage,
};
use std::{collections::BTreeMap, time::SystemTime};

#[derive(Debug, Clone, PartialEq)]
pub struct DoorView {
    pub local: GateView,
    pub web: GateView,
    pub connectors: Vec<ConnectorView>,
    /// Вопросы, на которые ждут ответа владельца.
    pub questions: Vec<Question>,
    /// Кого не пустили, последние в конце. Незнакомая страница с её адресом — готовая просьба разрешить её.
    pub turned_away: Vec<TurnedAway>,
    /// Список коннекторов не прочитан: никого не пускают, и менять его нельзя.
    pub problem: Option<String>,
}

/// Просьба и имя, которым владелец назвал программу: её собственным словам о себе верить незачем.
#[derive(Debug, Clone, PartialEq)]
pub struct DoorQuestion {
    pub question: Question,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateView {
    Off,
    /// Открыт по этому адресу: путь файла, по которому находят локальный канал, или `ws://127.0.0.1:47810/`.
    Open(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectorView {
    pub connector: Connector,
    /// Права ступенью. `None` — составлены по-своему.
    pub access: Option<Access>,
    /// Папки из прав, которые не прочитались: разрешение на них не действует.
    pub problems: Vec<FolderProblem>,
    /// Кто сейчас подключён через него.
    pub clients: Vec<ClientView>,
    /// Под какими номерами он приходил, пока дверь открыта: по ним узнают его правки в истории.
    pub people: Vec<ClientId>,
    pub last_deed: Option<Deed>,
    /// Когда он подключался в последний раз: секунды от начала 1970 года.
    pub last_seen: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClientView {
    pub id: ClientId,
    /// Как программа назвала себя сама. Это слова, а не доказательство.
    pub name: ClientName,
    pub way: Way,
    /// Страница, с которой пришёл браузер.
    pub page: Option<String>,
    pub since: SystemTime,
    /// В чём ей отказали.
    pub refusals: Vec<RefusalNote>,
}

impl DoorDesk {
    /// Снимок для окна. Стоит нескольких коротких замков, поэтому берут его, пока страница открыта, а не каждый кадр подряд.
    pub fn view(&self) -> DoorView {
        let (participants, questions) = self.who_is_here();
        let mut clients = self.clients_by_connector(&participants);
        let seen = self
            .watch
            .as_ref()
            .map(super::Watch::seen)
            .unwrap_or_default();
        let list = self.admission.list();
        let connectors = list.into_iter().map(|connector| {
            let id = &connector.id;
            let rights = Rights::read(&DiskFiles, connector.grants.clone());
            let seen_now = seen.get(id).copied().map(seconds_since_1970);
            ConnectorView {
                access: Access::read(&connector.grants),
                problems: rights.problems().to_vec(),
                clients: clients.remove(id).unwrap_or_default(),
                people: self
                    .watch
                    .as_ref()
                    .map(|watch| watch.people(id))
                    .unwrap_or_default(),
                last_deed: self.watch.as_ref().and_then(|watch| watch.deed(id)),
                last_seen: seen_now.or(connector.last_seen),
                connector,
            }
        });
        DoorView {
            local: view_of(&self.gates.local, |open| open.path().display().to_string()),
            web: view_of(&self.gates.web, |open| format!("ws://{}/", open.address())),
            connectors: connectors.collect(),
            questions,
            turned_away: self.door.turned_away(),
            problem: self.admission.problem(),
        }
    }

    /// Просьбы, которые ждут владельца, самая старая первой. Зовут каждый кадр: пока вопросов нет, это один короткий вход.
    pub fn questions(&self) -> Vec<DoorQuestion> {
        let is_quiet = self.watch.as_ref().is_none_or(|watch| {
            self.session
                .questions(watch.owner)
                .is_ok_and(|asked| asked.is_empty())
        });
        if is_quiet {
            return Vec::new();
        }
        let (participants, questions) = self.who_is_here();
        let questions = questions.into_iter().map(|question| DoorQuestion {
            name: self
                .connector_among(&participants, question.client)
                .map_or_else(|| "A program".to_owned(), |own| own.name),
            question,
        });
        questions.collect()
    }

    /// Коннектор, через который пришла программа. Её самой уже может и не быть.
    pub fn connector_of(&self, client: ClientId) -> Option<Connector> {
        self.connector_among(&self.who_is_here().0, client)
    }

    fn connector_among(&self, known: &[Participant], client: ClientId) -> Option<Connector> {
        let id = known
            .iter()
            .find(|one| one.id == client)?
            .connector
            .as_ref()?;
        self.admission.list().into_iter().find(|own| own.id == *id)
    }

    /// Пускают ли ещё этот коннектор.
    pub fn lets_in(&self, connector: &ConnectorId) -> bool {
        let mut known = self.admission.list().into_iter();
        self.is_open() && known.any(|own| own.is_on && own.id == *connector)
    }

    /// Дверь закрыта — и спрашивать не о ком.
    fn who_is_here(&self) -> (Vec<Participant>, Vec<Question>) {
        let Some(watch) = &self.watch else {
            return Default::default();
        };
        let answer = self
            .session
            .handle(watch.owner, RequestId(0), Request::Situation);
        match answer {
            ServerMessage::Situation { situation, .. } => {
                (situation.participants, situation.questions)
            }
            _ => Default::default(),
        }
    }

    fn clients_by_connector(
        &self,
        participants: &[Participant],
    ) -> BTreeMap<ConnectorId, Vec<ClientView>> {
        let mut clients: BTreeMap<ConnectorId, Vec<ClientView>> = BTreeMap::new();
        for connection in self.door.connections() {
            let here = connection.client.zip(connection.connector);
            let Some((id, connector)) = here else {
                continue;
            };
            let Some(known) = participants.iter().find(|one| one.id == id) else {
                continue;
            };
            clients.entry(connector).or_default().push(ClientView {
                id,
                name: known.name.clone(),
                way: connection.way,
                page: connection.page.map(|page| page.to_string()),
                since: connection.since,
                refusals: known.refusals.clone(),
            });
        }
        clients
    }
}

fn view_of<Opened>(gate: &Gate<Opened>, address: impl Fn(&Opened) -> String) -> GateView {
    match gate {
        Gate::Off => GateView::Off,
        Gate::Open(opened) => GateView::Open(address(opened)),
        Gate::Failed(why) => GateView::Failed(why.clone()),
    }
}
