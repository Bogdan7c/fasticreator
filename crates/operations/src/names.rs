//! Память пакета: что создали его команды и как это назвал клиент.
use crate::{fault::Fault, reasons};
use protocol::{Named, ObjectId, ObjectKind, RefusalCode};

/// Созданное одной командой. Главное — первое: его и находят по имени, когда таких объектов несколько.
#[derive(Clone, Debug, PartialEq)]
struct Batch {
    label: Option<String>,
    objects: Vec<ObjectId>,
}

/// Что создали уже выполненные команды пакета, по порядку.
///
/// Имя (`as`) достаётся всему, что создала команда. Ссылка `{"$created": "имя"}` находит среди этого объект нужного
/// вида: поле «дорожка» — новую дорожку, поле «клип» — новый клип. Если таких несколько, берётся главный (его и
/// выделило бы окно), а остальные зовутся по счёту: `{"$created": "имя", "which": 1}`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names(Vec<Batch>);

impl Names {
    /// Запоминает созданное командой. Имя, которое в пакете уже занято, — отказ: ссылка на него была бы двусмысленной.
    pub fn remember(&mut self, label: Option<&str>, objects: Vec<ObjectId>) {
        self.0.push(Batch {
            label: label.map(str::to_owned),
            objects,
        });
    }

    pub(crate) fn is_taken(&self, label: &str) -> bool {
        self.0
            .iter()
            .any(|batch| batch.label.as_deref() == Some(label))
    }

    pub(crate) fn find(
        &self,
        label: &str,
        kind: ObjectKind,
        which: Option<usize>,
    ) -> Result<ObjectId, Fault> {
        let mut batches = self.0.iter();
        let batch = batches
            .find(|batch| batch.label.as_deref() == Some(label))
            .ok_or_else(|| Fault::new(reasons::CREATED_UNKNOWN).with("name", label))?;
        let mut fitting = batch.objects.iter().filter(|object| object.kind() == kind);
        let count = fitting.clone().count();
        fitting.nth(which.unwrap_or(0)).cloned().ok_or_else(|| {
            Fault::with_code(RefusalCode::NotFound, reasons::CREATED_NOT_THERE)
                .with("name", label)
                .with("expected", kind.word())
                .with("count", count)
        })
    }

    /// Созданное для ответа клиенту.
    pub fn named(&self) -> Vec<Named> {
        let batches = self.0.iter();
        let objects = batches.flat_map(|batch| {
            let objects = batch.objects.iter();
            objects.map(|object| Named {
                name: batch.label.clone(),
                object: object.clone(),
            })
        });
        objects.collect()
    }
}
