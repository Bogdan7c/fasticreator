//! Скачанная модель, которой осталось занять своё место.
//!
//! Место у неё не такое, как у файла человека: полка моделей одна на все проекты, ставит туда сама полка, а поставленное остаётся, чем бы работа ни кончилась. Поэтому и
//! вид готового у неё свой.
use super::{
    drafts::{Draft, Placed, Ready},
    known_models::ModelShelf,
};
use crate::engine::models::FetchedModel;
use kernel::reasons;
use model_store::{Model, Presence, StoreError};
use protocol::{Refusal, RefusalCode};
use std::{any::Any, sync::Arc};

/// Брошенная остаётся недокачанной, и в другой раз её только сверят.
struct ModelDraft {
    model: Model,
    fetched: Box<dyn FetchedModel>,
    shelf: ModelShelf,
    /// Кто держит очередь к этой модели, пока она не на месте.
    _turn: Arc<dyn Any + Send + Sync>,
}

impl Draft for ModelDraft {
    fn publish(self: Box<Self>) -> Result<Placed, Refusal> {
        let Self {
            model,
            fetched,
            shelf,
            _turn,
        } = *self;
        let placed = fetched.publish();
        placed.map_err(|error| not_fetched(&model, &error))?;
        // Все узнают о ней раньше, чем о конце работы.
        if shelf.look_at(&model) == Presence::Ready {
            return Ok(Placed::for_good());
        }
        Err(failed(reasons::MODEL_NOT_STORED).with("model", model.id.as_str()))
    }
}

impl ModelShelf {
    /// Скачанное — готовое, как и любой другой файл. `turn` отпустят, когда модель встанет на место или её бросят.
    pub fn ready(
        &self,
        model: &Model,
        fetched: Box<dyn FetchedModel>,
        turn: Arc<dyn Any + Send + Sync>,
    ) -> Ready {
        Ready::of(ModelDraft {
            model: model.clone(),
            fetched,
            shelf: self.clone(),
            _turn: turn,
        })
    }
}

fn failed(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reason)
}

/// Слова системы с путями остаются владельцу, а заказчику — вид беды и числа.
pub fn not_fetched(model: &Model, error: &StoreError) -> Refusal {
    eprintln!("Модель {} не скачана: {error}", model.id);
    let refusal = match error {
        StoreError::Network { .. } => failed(reasons::MODEL_NETWORK),
        StoreError::Damaged(_) => failed(reasons::MODEL_DAMAGED),
        StoreError::NoSpace { needed, free } => failed(reasons::MODEL_NO_SPACE)
            .with("needed", *needed)
            .with("free", *free),
        StoreError::Busy => failed(reasons::MODEL_BUSY),
        StoreError::Crashed => failed(reasons::CRASHED),
        StoreError::Disk { source, .. } => {
            failed(reasons::MODEL_NOT_STORED).with("why", source.kind().to_string())
        }
    };
    refusal.with("model", model.id.as_str())
}
