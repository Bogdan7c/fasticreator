//! Сессия в миниатюре: документ из пронумерованных чисел и ядро под одним замком. Порядок правки тот же, что в
//! описании крейта, поэтому сценарии проверяют и его.
use super::operation;
use kernel::*;
use protocol::*;
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
};

pub const MAIN: VariantId = VariantId(1);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub revision: u64,
    pub values: BTreeMap<u64, i64>,
    /// Когда каждое число меняли последним.
    pub changed_at: BTreeMap<u64, u64>,
}

pub struct Inside {
    pub hub: Hub,
    pub document: Document,
    /// Сколько правок действительно применено: по нему видно двойное применение.
    pub applied: Vec<(ClientId, String)>,
}

pub struct Session(Mutex<Inside>);

/// Правка одного числа, как её прислал клиент.
#[derive(Clone, Debug, Hash)]
pub struct Set {
    pub key: String,
    pub object: u64,
    pub value: i64,
    pub expected: u64,
}

/// Правка, подготовленная без замка.
pub struct Prepared {
    link: Link,
    need: Need,
    permit: Permit,
    operation: Operation,
    set: Set,
}

pub enum Begun {
    Ready(Box<Prepared>),
    Repeated(Receipt),
}

impl Session {
    pub fn new(hub: Hub) -> Self {
        Self(Mutex::new(Inside {
            hub,
            document: Document::default(),
            applied: Vec::new(),
        }))
    }

    pub fn lock(&self) -> MutexGuard<'_, Inside> {
        self.0.lock().unwrap()
    }

    pub fn edit(&self, link: Link, set: &Set, now: Now) -> Result<Receipt, Refusal> {
        match self.begin(link, set, now)? {
            Begun::Repeated(receipt) => Ok(receipt),
            Begun::Ready(prepared) => self.publish(*prepared, now),
        }
    }

    pub fn begin(&self, link: Link, set: &Set, now: Now) -> Result<Begun, Refusal> {
        let mut inside = self.lock();
        let operation = Operation {
            project: ProjectId::new("film").unwrap(),
            id: operation(&set.key),
            fingerprint: Fingerprint::of_typed(set),
            based_on: Some(Revision(set.expected)),
        };
        let need = Need::new(Right::EditDirectly)
            .in_variant(MAIN)
            .for_operation(operation.id.clone());
        if let Recall::Repeated(reply) = inside.hub.recall(link, &need, &operation, now)? {
            return receipt_of(reply).map(Begun::Repeated);
        }
        let permit = inside.hub.authorize(link, &need, now)?;
        Ok(Begun::Ready(Box::new(Prepared {
            link,
            need,
            permit,
            operation,
            set: set.clone(),
        })))
    }

    pub fn publish(&self, prepared: Prepared, now: Now) -> Result<Receipt, Refusal> {
        let Prepared {
            link,
            need,
            permit,
            operation,
            set,
        } = prepared;
        let mut inside = self.lock();
        if let Recall::Repeated(reply) = inside.hub.recall(link, &need, &operation, now)? {
            return receipt_of(reply);
        }
        inside.hub.confirm(&permit, now)?;
        let object = ObjectId::Clip(set.object);
        let changed_at = inside.document.changed_at.get(&set.object).copied();
        if let Some(changed_at) = changed_at.filter(|changed| *changed > set.expected) {
            let refusal = Refusal {
                conflicts: vec![Conflict {
                    object,
                    place: Place::root(MAIN),
                    part: Some("value".to_owned()),
                    why: Dispute::Written,
                    rule: None,
                    because_of: None,
                    base: None,
                    current: inside.document.values.get(&set.object).map(|v| (*v).into()),
                    proposed: Some(set.value.into()),
                    changed: Some(Written {
                        at: Revision(changed_at),
                        by: None,
                        operation: None,
                    }),
                }],
                ..Refusal::new(RefusalCode::Conflict)
            };
            let reply = Reply::Refused(Box::new(refusal.clone()));
            inside.hub.remember(link, &operation, reply, now);
            return Err(refusal);
        }
        inside.document.revision += 1;
        let revision = inside.document.revision;
        inside.document.values.insert(set.object, set.value);
        inside.document.changed_at.insert(set.object, revision);
        inside.applied.push((link.client(), set.key.clone()));
        let touched = vec![Touched {
            object,
            place: Place::root(MAIN),
            change: Change::Changed,
            properties: vec![format!("value={}", set.value)],
        }];
        let cause = Cause::operation(link.client(), operation.id.clone());
        let body = EventBody::Edited {
            variant: MAIN,
            revision: Revision(revision),
            label: "Set a number".to_owned(),
            touched: touched.clone(),
        };
        inside.hub.publish(News::new(cause, body), now);
        let receipt = Receipt {
            operation: operation.id.clone(),
            revision: Revision(revision),
            mode: EditMode::Apply,
            created: Vec::new(),
            touched,
            consequences: Vec::new(),
            repeated: false,
            gesture: None,
        };
        let reply = Reply::Receipt(Box::new(receipt.clone()));
        inside.hub.remember(link, &operation, reply, now);
        Ok(receipt)
    }

    /// Снимок документа вместе с номером события: одним замком.
    pub fn read(&self, link: Link, now: Now) -> (Document, Snapshot) {
        let mut inside = self.lock();
        let snapshot = inside.hub.snapshot(link, now).unwrap();
        (inside.document.clone(), snapshot)
    }
}

fn receipt_of(reply: Reply) -> Result<Receipt, Refusal> {
    match reply {
        Reply::Receipt(receipt) => Ok(*receipt),
        Reply::Refused(refusal) => Err(*refusal),
        Reply::Done(_) => panic!("правка отвечает квитанцией"),
    }
}

/// Копия документа у клиента: снимок, а дальше только события.
pub struct Mirror {
    pub document: Document,
    pub up_to: EventNumber,
}

impl Mirror {
    pub fn from(document: Document, snapshot: &Snapshot) -> Self {
        Self {
            document,
            up_to: snapshot.event,
        }
    }

    /// Применяет события по порядку. Отвечает `false`, если пришёл разрыв и нужен новый снимок.
    pub fn follow(&mut self, batch: &Batch) -> bool {
        if batch.gap.is_some() {
            return false;
        }
        for event in &batch.events {
            assert!(event.number > self.up_to, "события идут по порядку");
            self.up_to = event.number;
            let EventBody::Edited {
                revision, touched, ..
            } = &event.body
            else {
                continue;
            };
            assert_eq!(
                revision.0,
                self.document.revision + 1,
                "версия пропущена молча"
            );
            self.document.revision = revision.0;
            for touched in touched {
                let value = touched.properties[0].strip_prefix("value=").unwrap();
                let ObjectId::Clip(id) = touched.object else {
                    panic!("сессия правит только клипы");
                };
                self.document.values.insert(id, value.parse().unwrap());
                self.document.changed_at.insert(id, revision.0);
            }
        }
        true
    }
}
