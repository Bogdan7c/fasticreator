//! Кем просят: программа через канал и прямой вызов ядра говорят одними словами. Рука сюда не входит — она щёлкает.
use super::*;
use client::Client;
use kernel::{Link, Session};
use protocol::{
    Action, Command, Edit, EditMode, JobId, JobState, OperationId, Place, Read, Request, RequestId,
    Revision, ServerMessage, Variant,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Одна правка документа: имя операции языка и её вход.
pub(super) type Op = (&'static str, Value);

/// Просьбы программы. Отказ возвращают кодом причины: его и сравнивают.
pub(super) trait Speaker {
    /// Правки одной операцией: в истории это одна запись.
    fn edit(&mut self, variant: VariantId, commands: &[Op]) -> Result<(), String>;
    /// Действие вне документа.
    fn act(&mut self, action: &str, input: Value) -> Result<Value, String>;
    /// Долгая работа: заказать и дождаться конца. Не вышла — отказ с её причиной, а отменённая или устаревшая — провал проверки.
    fn work(&mut self, action: &str, input: Value) -> Result<(), String>;
    fn variants(&mut self) -> Vec<Variant>;
    /// Чтение не о монтаже: настройки, полки.
    fn read(&mut self, query: &str, input: Value) -> Value;
    /// Снимает последнюю свою операцию.
    fn undo(&mut self, variant: VariantId);

    fn revision(&mut self, variant: VariantId) -> Revision {
        let found = self.variants().into_iter().find(|own| own.id == variant);
        found.expect("такой ветки нет").revision
    }
}

/// Дольше этого работу здесь не ждут.
const JOB_PATIENCE: Duration = Duration::from_secs(60);

/// Чем кончилась работа: сделана или причина, по которой нет.
fn ending_of(state: JobState) -> Result<(), String> {
    match state {
        JobState::Done { .. } => Ok(()),
        JobState::Failed { refusal } => Err(refusal.reason.unwrap_or_default().into()),
        other => panic!("работа кончилась не тем: {other:?}"),
    }
}

fn reason_of(error: client::Error) -> String {
    match error {
        client::Error::Refused(refusal) => refusal.reason.unwrap_or_default().into(),
        other => panic!("до ядра не дошли: {other}"),
    }
}

impl Speaker for &Client {
    fn edit(&mut self, variant: VariantId, commands: &[Op]) -> Result<(), String> {
        let revision = self.revision(variant);
        let mut edit = Client::edit(self, Place::root(variant), revision);
        for (op, input) in commands {
            edit = edit.command(op, input.clone());
        }
        edit.send().map(drop).map_err(reason_of)
    }

    fn act(&mut self, action: &str, input: Value) -> Result<Value, String> {
        Client::act(self, action, input).map_err(reason_of)
    }

    fn work(&mut self, action: &str, input: Value) -> Result<(), String> {
        let ordered = Client::order(self, action, input).map_err(reason_of)?;
        let job = Client::wait_for_job(self, ordered.job, |_| {}).unwrap();
        ending_of(job.state)
    }

    fn variants(&mut self) -> Vec<Variant> {
        Client::variants(self).unwrap()
    }

    fn read(&mut self, query: &str, input: Value) -> Value {
        let mut pages = self.pages(query, input, Place::root(VariantId::MAIN));
        pages.next().unwrap().unwrap().items
    }

    fn undo(&mut self, variant: VariantId) {
        let revision = self.revision(variant);
        Client::undo(self, variant, revision).unwrap();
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
        self.asked += 1;
        let answer = self
            .session
            .handle(self.link, RequestId(self.asked), request);
        match answer {
            ServerMessage::Refused { refusal, .. } => {
                Err(refusal.reason.unwrap_or_default().into())
            }
            answer => Ok(answer),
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
    fn edit(&mut self, variant: VariantId, commands: &[Op]) -> Result<(), String> {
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
        self.ask(Request::Edit(edit)).map(drop)
    }

    fn act(&mut self, action: &str, input: Value) -> Result<Value, String> {
        // Решение принято сейчас: некоторые действия требуют назвать, что просящий видел.
        let seen = match self.ask(Request::Situation)? {
            ServerMessage::Situation { situation, .. } => situation.event,
            other => panic!("ждали состояние: {other:?}"),
        };
        let action = Action {
            operation: self.operation(),
            seen: Some(seen),
            action: action.to_owned(),
            input,
        };
        match self.ask(Request::Act(action))? {
            ServerMessage::Done { output, .. } => Ok(output),
            other => panic!("ждали итога действия: {other:?}"),
        }
    }

    fn work(&mut self, action: &str, input: Value) -> Result<(), String> {
        let told = self.act(action, input)?;
        let job = JobId(told["job"].as_u64().expect("номер работы"));
        let until = Instant::now() + JOB_PATIENCE;
        loop {
            let jobs = match self.ask(Request::Situation)? {
                ServerMessage::Situation { situation, .. } => situation.jobs,
                other => panic!("ждали состояние: {other:?}"),
            };
            let known = jobs.into_iter().find(|own| own.id == job);
            let state = known.expect("работу помнят").state;
            if state.is_over() {
                return ending_of(state);
            }
            assert!(Instant::now() < until, "работа {action} не кончается");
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

    fn undo(&mut self, variant: VariantId) {
        let expected = self.revision(variant);
        let operation = self.operation();
        let undo = Request::Undo {
            operation,
            variant,
            expected,
        };
        self.ask(undo).unwrap();
    }
}
