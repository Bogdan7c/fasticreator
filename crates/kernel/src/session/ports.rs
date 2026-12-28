//! Порты сессии: всё, что она просит у программы. Зовут их только вне замка.
use super::files::AllowedFile;
use crate::{
    jobs::JobOrder,
    leases::Offer,
    rights::{Files, RealPath},
    time::Clock,
};
use document::model::identity::IdentitySource;
use operations::Access;
use protocol::{Capability, ClientId, OperationId, Place, Refusal, RefusalCode, Right, Value};
use std::{any::Any, sync::Arc};

/// Всё, что сессии даёт программа.
#[derive(Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub files: Arc<dyn Files>,
    pub identities: Arc<dyn IdentitySource>,
    pub actions: Arc<dyn Actions>,
    pub resources: Arc<dyn Resources>,
}

/// Кто просит, под каким ключом и до каких файлов его пустили.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub client: ClientId,
    pub operation: OperationId,
    pub files: Vec<AllowedFile>,
}

impl Asked {
    /// Куда на самом деле ведёт путь, который назвал клиент. Открывать и писать надо сюда: ссылку за это время могли
    /// перевести на другой файл. `None` — о таком файле действие в [`Actions::access`] не предупредило, и права на него нет.
    pub fn real(&self, sent: &str) -> Option<&RealPath> {
        let mut files = self.files.iter();
        Some(&files.find(|file| file.sent == sent)?.real)
    }
}

/// Чем закончилось действие.
#[derive(Clone, Debug, PartialEq)]
pub enum Acted {
    Done(Value),
    /// Дело долгое. Сессия заведёт работу и ответит её номером.
    Ordered(Box<JobOrder>),
}

/// Действия вне документа: сохранить, открыть, вывести, показать, поменять настройку.
///
/// Зовут вне замка, поэтому действие вправе само обратиться к сессии: открыть проект, начать запись.
pub trait Actions: Send + Sync {
    /// Что программа умеет вообще. Список спрашивают один раз: он не меняется, а годится ли действие сейчас, говорит
    /// [`Self::ready`].
    fn list(&self) -> Vec<Capability>;

    /// Можно ли сделать это сейчас. Спрашивают и ради списка доступного, и перед самим действием, поэтому ответ у них один.
    /// Отказ с кодом, после которого повторяют, повтору не мешает.
    fn ready(&self, action: &str) -> Result<(), Refusal> {
        let _ = action;
        Ok(())
    }

    /// Файлы и права, которых требует именно этот вход, сверх названных в описании действия.
    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        let (_, _) = (action, input);
        Ok(Vec::new())
    }

    /// Права уже проверены. Под одним ключом действие зовут один раз. Файлы открывают по настоящим путям: [`Asked::real`].
    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal>;
}

/// Кадр, звук или буфер, который отдают на время.
pub struct Supply {
    pub offer: Offer,
    /// Сам ресурс. Когда аренда кончится, сессия его отпустит: память освобождает `Drop`.
    pub resource: Arc<dyn Any + Send + Sync>,
}

/// Кадры, звук и буферы.
pub trait Resources: Send + Sync {
    /// Право, без которого такой ресурс не отдают.
    fn right(&self, resource: &str) -> Right {
        let _ = resource;
        Right::ReadFrames
    }

    fn supply(
        &self,
        client: ClientId,
        resource: &str,
        input: &Value,
        place: &Place,
    ) -> Result<Supply, Refusal>;
}

/// Программа ничего этого не умеет. Клиент получает честный отказ, а не молчание.
#[derive(Clone, Copy, Debug, Default)]
pub struct NothingHere;

impl Actions for NothingHere {
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn perform(&self, _: &Asked, action: &str, _: &Value) -> Result<Acted, Refusal> {
        Err(not_available(crate::reasons::ACTION_NOT_AVAILABLE).with("action", action))
    }
}

impl Resources for NothingHere {
    fn supply(&self, _: ClientId, resource: &str, _: &Value, _: &Place) -> Result<Supply, Refusal> {
        Err(not_available(crate::reasons::RESOURCE_NOT_AVAILABLE).with("resource", resource))
    }
}

pub(super) fn not_available(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reason)
}
