//! Клиент, который работает с ветками: заводит, правит, сравнивает, принимает. Говорит он тем же языком, что и чужой.
use super::desk::{Client, package};
use protocol::*;
use serde::de::DeserializeOwned;
use serde_json::json;

fn told<T: DeserializeOwned>(output: Value) -> T {
    serde_json::from_value(output).unwrap()
}

/// Объект целиком — для выбора части.
pub fn object(name: &str) -> Pick {
    Pick::Object(name.parse().unwrap())
}

pub fn property(variant: VariantId, name: &str, part: &str) -> Pick {
    Pick::Part(Unit {
        object: name.parse().unwrap(),
        place: Place::root(variant),
        part: Some(part.to_owned()),
    })
}

/// «Посмотрел и решил»: вместо такой версии [`Client::accept`] называет ту, что клиент видит в миг просьбы.
pub const AS_SEEN_NOW: Revision = Revision(u64::MAX);

pub fn everything_of(from: VariantId) -> AcceptWork {
    AcceptWork {
        from,
        into: None,
        at: AS_SEEN_NOW,
        choice: Choice::Everything,
        prevails: Vec::new(),
        into_at: None,
        mode: EditMode::Apply,
        label: None,
    }
}

pub fn only(from: VariantId, picks: Vec<Pick>) -> AcceptWork {
    AcceptWork {
        choice: Choice::Only(picks),
        ..everything_of(from)
    }
}

impl Client {
    pub fn make(&self, key: &str, name: &str) -> Result<Variant, Refusal> {
        self.make_as(key, json!({ "name": name }))
    }

    pub fn make_as(&self, key: &str, input: Value) -> Result<Variant, Refusal> {
        self.act(key, "variant.make", input).map(told)
    }

    /// Ветка с таким же именем, как ключ просьбы.
    pub fn branch(&self, name: &str) -> VariantId {
        self.make(name, name).unwrap().id
    }

    /// Версия ветки в списке этого клиента. Нет ветки в нём — называют несуществующую, и откажет ядро своей причиной.
    pub fn seen_now(&self, variant: VariantId) -> Revision {
        let found = self.list().into_iter().find(|own| own.id == variant);
        found.map_or(AS_SEEN_NOW, |own| own.revision)
    }

    /// Та же просьба с версией, которую клиент видит сейчас. Потоку, который останавливают на входе в замок, версию называют
    /// заранее: иначе его остановили бы на самом чтении списка.
    pub fn looked(&self, mut work: AcceptWork) -> AcceptWork {
        if work.at == AS_SEEN_NOW {
            work.at = self.seen_now(work.from);
        }
        work
    }

    /// Убирает ветку, только что посмотрев на неё.
    pub fn drop_branch(&self, key: &str, variant: VariantId) -> Result<Value, Refusal> {
        self.drop_branch_at(key, variant, self.seen_now(variant))
    }

    pub fn drop_branch_at(
        &self,
        key: &str,
        variant: VariantId,
        at: Revision,
    ) -> Result<Value, Refusal> {
        let input = json!({ "variant": variant, "at": at });
        self.act(key, "variant.remove", input)
    }

    pub fn choose(&self, key: &str, variant: VariantId) -> Result<Value, Refusal> {
        self.act(key, "variant.choose", json!({ "variant": variant }))
    }

    pub fn accept(&self, key: &str, work: &AcceptWork) -> Result<AcceptedWork, Refusal> {
        let input = serde_json::to_value(self.looked(work.clone())).unwrap();
        self.act(key, "variant.accept", input).map(told)
    }

    pub fn revert(
        &self,
        key: &str,
        (variant, edit): (VariantId, Revision),
        reach: Reach,
    ) -> Result<RevertedWork, Refusal> {
        let work = RevertWork {
            variant,
            edit,
            reach,
            mode: EditMode::Apply,
        };
        let input = serde_json::to_value(work).unwrap();
        self.act(key, "history.revert", input).map(told)
    }

    pub fn read_in(
        &self,
        variant: VariantId,
        query: &str,
        input: Value,
    ) -> Result<PageOf, Refusal> {
        self.read_at(variant, query, input, None)
    }

    pub fn read_at(
        &self,
        variant: VariantId,
        query: &str,
        input: Value,
        at: Option<Revision>,
    ) -> Result<PageOf, Refusal> {
        let read = Read {
            query: query.to_owned(),
            input,
            place: Place::root(variant),
            state: DocumentState::Confirmed,
            at,
            page: None,
        };
        match self.ask(Request::Read(read)) {
            ServerMessage::Page { page, .. } => Ok(page),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали чтения: {other:?}"),
        }
    }

    pub fn list(&self) -> Vec<Variant> {
        let page = self.read_in(VariantId::MAIN, "variant.list", Value::Null);
        told(page.unwrap().items)
    }

    pub fn compare(&self, variant: VariantId) -> Vec<Difference> {
        let page = self.read_in(variant, "variant.compare", Value::Null);
        told(page.unwrap().items)
    }

    /// То же вместе с версиями, которые сравнили.
    pub fn compare_whole(&self, variant: VariantId) -> Comparison {
        let page = self.read_in(variant, "variant.compare", Value::Null);
        let page = page.unwrap();
        Comparison {
            theirs: VariantVersion {
                variant,
                revision: page.revision,
            },
            ours: page.against.expect("ответ называет обе версии"),
            differences: told(page.items),
        }
    }

    /// Все споры ветки с родителем решены в её пользу: о том, что в них стоит сейчас.
    pub fn settling(&self, variant: VariantId) -> AcceptWork {
        let seen = self.compare_whole(variant);
        let disputes = seen.differences.into_iter();
        let disputes = disputes.filter(|one| one.side == Side::Dispute);
        AcceptWork {
            at: seen.theirs.revision,
            prevails: disputes.map(|one| Pick::Part(one.unit)).collect(),
            into_at: Some(seen.ours.revision),
            ..everything_of(variant)
        }
    }

    /// Чем ветка разошлась: чья перемена, чего и какая часть.
    pub fn compared(&self, variant: VariantId) -> Vec<(Side, String, Option<String>)> {
        let found = self.compare(variant).into_iter();
        let found = found.map(|one| (one.side, one.unit.object.to_string(), one.unit.part));
        found.collect()
    }

    pub fn past(&self, variant: VariantId) -> Vec<PastEdit> {
        let page = self.read_in(variant, "history.list", Value::Null);
        told(page.unwrap().items)
    }

    pub fn revision_of(&self, variant: VariantId) -> Revision {
        let page = self.read_in(variant, "project.get", json!({}));
        page.unwrap().revision
    }

    /// Правит ветку от её нынешней версии.
    pub fn send_in(
        &self,
        variant: VariantId,
        key: &str,
        commands: Vec<Command>,
    ) -> Result<Receipt, Refusal> {
        self.edit(package_in(
            variant,
            key,
            self.revision_of(variant),
            commands,
        ))
    }

    pub fn undo_in(&self, variant: VariantId, key: &str) -> Result<Receipt, Refusal> {
        super::desk::receipt(self.ask(Request::Undo {
            operation: super::operation(key),
            variant,
            expected: self.revision_of(variant),
        }))
    }

    pub fn redo_in(&self, variant: VariantId, key: &str) -> Result<Receipt, Refusal> {
        super::desk::receipt(self.ask(Request::Redo {
            operation: super::operation(key),
            variant,
            expected: self.revision_of(variant),
        }))
    }

    pub fn opacity_in(&self, variant: VariantId, clip: &str) -> f64 {
        self.look_in(variant, clip)["opacity"].as_f64().unwrap()
    }

    pub fn look_in(&self, variant: VariantId, clip: &str) -> Value {
        let page = self.read_in(variant, "object.get", json!({ "object": clip }));
        page.unwrap().items["look"].clone()
    }
}

pub fn package_in(
    variant: VariantId,
    key: &str,
    expected: Revision,
    commands: Vec<Command>,
) -> Edit {
    Edit {
        place: Place::root(variant),
        ..package(key, expected, commands)
    }
}
