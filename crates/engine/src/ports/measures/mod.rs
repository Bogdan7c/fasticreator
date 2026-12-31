//! Чтения о картинке и звуке проекта числами: путь цвета, приборы, громкость, события и граф звука.
//!
//! Считает тот же рисовальщик и тот же микшер, что отдаёт ресурсы `project.frame` и `project.sound`, в том же потоке. Второй дороги нет,
//! поэтому числа не расходятся с тем, что ляжет в файл. Картинка из видеопамяти не уходит: процессору достаётся итог в несколько
//! килобайт.
pub(super) mod colour;
pub(super) mod scopes;

use super::{
    MediaResources,
    frames::Drawn,
    input,
    pictures::{PictureMade, PictureWork},
};
use crate::timeline::to_project_time;
use kernel::{Reading, ReadingAsked, Readings, reasons};
use operations::wire::{Wire as _, time::Moment};
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, Refusal, RefusalCode, Right, Value,
};
use schemars::JsonSchema;
use serde::Serialize;
use std::sync::Arc;

/// Кадр, о котором рассказывают.
#[derive(Serialize, JsonSchema)]
struct FrameTold {
    /// Начало кадра, в который попал момент.
    at: Moment,
    width: u32,
    height: u32,
    /// Чего-то не хватило или просили черновик: окончательный кадр может быть другим.
    is_draft: bool,
    lacking: Vec<String>,
}

impl FrameTold {
    fn of(drawn: &Drawn) -> Self {
        let size = drawn.frame.size;
        Self {
            at: Moment::write(&to_project_time(drawn.shown.start)),
            width: size.width,
            height: size.height,
            is_draft: drawn.is_draft,
            lacking: drawn.lacking.names(),
        }
    }
}

impl Readings for MediaResources {
    fn list(&self) -> Vec<Capability> {
        vec![colour::described(), scopes::described()]
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.workshop.ready()
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let order = match asked.query {
            colour::PATH => PictureWork::ColourPath(colour::Question::read(asked)?),
            scopes::SCOPES => PictureWork::Scopes(scopes::Question::read(asked)?),
            other => {
                return Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other));
            }
        };
        // Чтение никто не отменяет: оно короткое, а закрытие программы бросает его и так.
        let made = self
            .frames
            .make(order, self.workshop.kit()?, &Arc::default())?;
        match made {
            PictureMade::Told(items) => Ok(Reading { items, next: None }),
            PictureMade::Lent(_) => Err(Refusal::new(RefusalCode::Failed)),
        }
    }
}

/// Чтение, которое считает видеокарта. `Answer` — ответ: схему и слова берут из него.
fn described<Input: JsonSchema, Answer: JsonSchema>(
    id: &str,
    summary: &str,
    right: Right,
) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Query,
        summary: summary.to_owned(),
        input: input::schema_of::<Input>(),
        output: input::answer_schema_of::<Answer>(),
        rights: vec![right],
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [
            reasons::CARD_NOT_OPENED,
            reasons::MOMENT_OUTSIDE,
            reasons::RESOURCE_LACKING,
            reasons::ENGINE_FAILED,
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

/// Ответ значением. Не перевёлся — это сбой, а не пустой ответ.
fn told(answer: &impl Serialize) -> Result<Value, Refusal> {
    serde_json::to_value(answer).map_err(|error| {
        eprintln!("Ответ о картинке или звуке не перевёлся: {error}");
        Refusal::new(RefusalCode::Failed)
            .because(reasons::ENGINE_FAILED)
            .with("why", "unreadable_answer")
    })
}
