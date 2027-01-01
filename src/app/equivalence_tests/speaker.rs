//! Кем просят: программа через канал и прямой вызов ядра говорят одними словами. Рука сюда не входит — она щёлкает.
use super::*;
use client::Client;
use kernel::{Link, Session};
use protocol::{
    Action, Command, Edit, EditMode, JobId, JobState, OperationId, Place, Read, Receipt, Refusal,
    Request, RequestId, Revision, ServerMessage, Variant,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Дольше этого работу не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Одна правка документа: имя операции языка и её вход.
pub(super) type Op = (&'static str, Value);

/// Просьбы программы и всё, что ей ответили.
pub(super) trait Speaker {
    /// Правки одной операцией: в истории это одна запись.
    fn package(&mut self, variant: VariantId, commands: &[Op]) -> Result<Receipt, Refusal>;
    /// Снимает последнюю свою операцию.
    fn take_back(&mut self, variant: VariantId) -> Result<Receipt, Refusal>;
    /// Действие вне документа.
    fn does(&mut self, action: &str, input: Value) -> Result<Value, Refusal>;
    /// Чем кончилась работа. Ждёт её.
    fn ended(&mut self, job: JobId) -> JobState;
    fn variants(&mut self) -> Vec<Variant>;
    /// Чтение не о монтаже: настройки, полки.
    fn read(&mut self, query: &str, input: Value) -> Value;

    /// То же, а отказ — одной причиной.
    fn edit(&mut self, variant: VariantId, commands: &[Op]) -> Result<(), String> {
        self.package(variant, commands).map(drop).map_err(reason_of)
    }

    fn act(&mut self, action: &str, input: Value) -> Result<Value, String> {
        self.does(action, input).map_err(reason_of)
    }

    fn undo(&mut self, variant: VariantId) {
        self.take_back(variant).unwrap();
    }

    /// То же действие, но из него выходит работа, одна или несколько: ждёт всех. Отказать может и сама просьба, и первая же из работ.
    fn work(&mut self, action: &str, input: Value) -> Result<Vec<Value>, String> {
        let told = self.act(action, input)?;
        let one = || vec![told["job"].clone()];
        let jobs = told["jobs"].as_array().cloned().unwrap_or_else(one);
        let jobs = jobs
            .iter()
            .map(|job| JobId(job.as_u64().expect("номер работы")));
        let ends = jobs.map(|job| match self.ended(job) {
            JobState::Done { result } => Ok(result.unwrap_or_default()),
            JobState::Failed { refusal } => Err(refusal.reason.unwrap_or_default().into()),
            other => panic!("{action} кончилось не итогом: {other:?}"),
        });
        ends.collect()
    }

    fn revision(&mut self, variant: VariantId) -> Revision {
        let found = self.variants().into_iter().find(|own| own.id == variant);
        found.expect("такой ветки нет").revision
    }
}

fn reason_of(refusal: Refusal) -> String {
    refusal.reason.unwrap_or_default().into()
}

fn refusal_of(error: client::Error) -> Refusal {
    match error {
        client::Error::Refused(refusal) => *refusal,
        other => panic!("до ядра не дошли: {other}"),
    }
}

impl Speaker for &Client {
    fn package(&mut self, variant: VariantId, commands: &[Op]) -> Result<Receipt, Refusal> {
        let revision = self.revision(variant);
        let mut edit = Client::edit(self, Place::root(variant), revision);
        for (op, input) in commands {
            edit = edit.command(op, input.clone());
        }
        edit.send().map_err(refusal_of)
    }

    fn take_back(&mut self, variant: VariantId) -> Result<Receipt, Refusal> {
        let revision = self.revision(variant);
        Client::undo(self, variant, revision).map_err(refusal_of)
    }

    fn does(&mut self, action: &str, input: Value) -> Result<Value, Refusal> {
        Client::act(self, action, input).map_err(refusal_of)
    }

    fn ended(&mut self, job: JobId) -> JobState {
        self.wait_for_job(job, |_| ()).unwrap().state
    }

    fn variants(&mut self) -> Vec<Variant> {
        Client::variants(self).unwrap()
    }

    fn read(&mut self, query: &str, input: Value) -> Value {
        let mut pages = self.pages(query, input, Place::root(VariantId::MAIN));
        pages.next().unwrap().unwrap().items
    }
}

/// Прямой вызов ядра: те же сообщения без канала и без библиотеки клиента.
pub(super) struct Direct {
    session: Session,
    link: Link,
    asked: u64,
}

impl Direct {
    pub(super) fn new(session: Session, link: Link) -> Self {
        Self {
            session,
            link,
            asked: 0,
        }
    }

    /// Номер последней отправленной просьбы: операции называются по нему.
    pub(super) fn asked(&self) -> u64 {
        self.asked
    }

    /// Само подключение: наблюдатель читает через него то, для чего нет сообщения.
    pub(super) fn parts(&self) -> (Session, Link) {
        (self.session.clone(), self.link)
    }

    pub(super) fn ask(&mut self, request: Request) -> Result<ServerMessage, String> {
        self.asks(request).map_err(reason_of)
    }

    /// То же, а отказ — целиком.
    fn asks(&mut self, request: Request) -> Result<ServerMessage, Refusal> {
        self.asked += 1;
        let answer = self
            .session
            .handle(self.link, RequestId(self.asked), request);
        match answer {
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            answer => Ok(answer),
        }
    }

    fn receipt(&mut self, request: Request) -> Result<Receipt, Refusal> {
        match self.asks(request)? {
            ServerMessage::Receipt { receipt, .. } => Ok(receipt),
            other => panic!("ждали квитанцию: {other:?}"),
        }
    }

    pub(super) fn page(&mut self, variant: VariantId, query: &str, input: Value) -> Value {
        self.page_of(variant, query, input, None).0
    }

    /// Одна страница списка и то, откуда читать следующую.
    pub(super) fn page_of(
        &mut self,
        variant: VariantId,
        query: &str,
        input: Value,
        page: Option<protocol::Page>,
    ) -> (Value, Option<String>) {
        let read = Read {
            query: query.to_owned(),
            input,
            place: Place::root(variant),
            state: Default::default(),
            at: None,
            page,
        };
        match self.ask(Request::Read(read)) {
            Ok(ServerMessage::Page { page, .. }) => (page.items, page.next),
            other => panic!("ждали страницу {query}: {other:?}"),
        }
    }

    fn operation(&mut self) -> OperationId {
        self.asked += 1;
        OperationId::new(format!("stand-{}", self.asked)).unwrap()
    }
}

impl Speaker for Direct {
    fn package(&mut self, variant: VariantId, commands: &[Op]) -> Result<Receipt, Refusal> {
        let expected = self.revision(variant);
        let commands = commands.iter().map(|(op, input)| Command {
            op: (*op).to_owned(),
            input: input.clone(),
            created_as: None,
        });
        let edit = Edit {
            operation: self.operation(),
            place: Place::root(variant),
            expected,
            reads: Vec::new(),
            commands: commands.collect(),
            mode: EditMode::Apply,
            label: None,
        };
        self.receipt(Request::Edit(edit))
    }

    fn take_back(&mut self, variant: VariantId) -> Result<Receipt, Refusal> {
        let expected = self.revision(variant);
        let operation = self.operation();
        self.receipt(Request::Undo {
            operation,
            variant,
            expected,
        })
    }

    fn does(&mut self, action: &str, input: Value) -> Result<Value, Refusal> {
        // Решение принято сейчас: некоторые действия требуют назвать, что просящий видел.
        let seen = match self.asks(Request::Situation)? {
            ServerMessage::Situation { situation, .. } => situation.event,
            other => panic!("ждали состояние: {other:?}"),
        };
        let action = Action {
            operation: self.operation(),
            seen: Some(seen),
            action: action.to_owned(),
            input,
        };
        match self.asks(Request::Act(action))? {
            ServerMessage::Done { output, .. } => Ok(output),
            other => panic!("ждали итога действия: {other:?}"),
        }
    }

    fn ended(&mut self, job: JobId) -> JobState {
        let until = Instant::now() + PATIENCE;
        loop {
            let state = self.session.job(self.link, job).unwrap().state;
            if state.is_over() {
                return state;
            }
            assert!(Instant::now() < until, "работа не кончается: {state:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn variants(&mut self) -> Vec<Variant> {
        let items = self.page(VariantId::MAIN, "variant.list", serde_json::json!({}));
        serde_json::from_value(items).unwrap()
    }

    fn read(&mut self, query: &str, input: Value) -> Value {
        self.page(VariantId::MAIN, query, input)
    }
}
