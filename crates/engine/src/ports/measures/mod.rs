//! Чтения о картинке и звуке проекта числами: путь цвета, приборы, громкость, события и граф звука.
//!
//! Считает тот же рисовальщик и тот же микшер, что отдаёт ресурсы `project.frame` и `project.sound`, в том же потоке. Второй дороги нет,
//! поэтому числа не расходятся с тем, что ляжет в файл. Картинка из видеопамяти не уходит: процессору достаётся итог в несколько
//! килобайт.
pub(super) mod colour;
pub(super) mod scopes;
pub(super) mod score;
pub(super) mod sound;

use super::{
    MediaResources,
    asker::Asker,
    frames::FrameFacts,
    input,
    pictures::{PictureMade, PictureWork},
    sound_works::{SoundMade, SoundWork},
};
use crate::timeline::to_project_time;
use kernel::{Reading, ReadingAsked, Readings, reasons};
use media_engine::time::MediaTime;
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
    fn of(facts: &FrameFacts) -> Self {
        Self {
            at: moment_of(facts.shown.start),
            width: facts.size.width,
            height: facts.size.height,
            is_draft: facts.is_draft,
            lacking: facts.lacking.names(),
        }
    }
}

fn moment_of(at: MediaTime) -> Moment {
    Moment::write(&to_project_time(at))
}

impl MediaResources {
    /// Чтение никто не отменяет: оно короткое, а закрытие программы бросает его и так.
    fn picture(&self, order: PictureWork) -> Result<Value, Refusal> {
        let kit = self.workshop.kit()?;
        match self.frames.make(order, kit, &Arc::default())? {
            PictureMade::Told(items) => Ok(items),
            PictureMade::Lent(_) => Err(Refusal::new(RefusalCode::Failed)),
        }
    }

    fn asker(&self, asked: &ReadingAsked<'_>) -> Asker {
        let witness = self.known().clone().unwrap_or_default();
        Asker::new(witness, asked.client, asked.frozen.variant)
    }

    fn sound(&self, order: SoundWork) -> Result<Value, Refusal> {
        let kit = self.workshop.kit()?;
        match self.sounds.make(order, kit, &Arc::default())? {
            SoundMade::Told(items) => Ok(items),
            SoundMade::Lent(_) => Err(Refusal::new(RefusalCode::Failed)),
        }
    }
}

impl Readings for MediaResources {
    fn list(&self) -> Vec<Capability> {
        let mut own = vec![
            colour::described(),
            scopes::described(),
            sound::described(&self.limits),
        ];
        own.extend(score::described());
        own
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.workshop.ready()
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let items = match asked.query {
            colour::PATH => {
                let question = colour::Question::read(asked, self.asker(asked))?;
                self.picture(PictureWork::ColourPath(Box::new(question)))
            }
            scopes::SCOPES => {
                let question = scopes::Question::read(asked, self.asker(asked))?;
                self.picture(PictureWork::Scopes(Box::new(question)))
            }
            sound::MEASURE => {
                let question = sound::Question::read(asked, &self.limits)?;
                self.sound(SoundWork::Measure(question))
            }
            score::EVENTS => self.sound(SoundWork::Events(score::EventsQuestion::read(asked)?)),
            score::ROUTE => self.sound(SoundWork::Route(score::RouteQuestion::read(asked)?)),
            other => Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other)),
        };
        items.map(|items| Reading { items, next: None })
    }
}

/// Чтение, которое считает движок. `Answer` — ответ: схему и слова берут из него.
pub(super) fn described<Input: JsonSchema, Answer: JsonSchema>(
    id: &str,
    summary: &str,
    right: Right,
    refusals: &[&str],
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
        refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// Чтению, которому хватает документа, отказывать не в чем.
pub(super) const ABOUT_NOTHING: [&str; 0] = [];

/// Почему отказывают чтению о кадре.
const ABOUT_FRAME: [&str; 4] = [
    reasons::CARD_NOT_OPENED,
    reasons::MOMENT_OUTSIDE,
    reasons::RESOURCE_LACKING,
    reasons::ENGINE_FAILED,
];

/// Конец названного отрезка не позже начала: мерить нечего, и это не то же, что тишина.
fn empty_range() -> Refusal {
    Refusal::new(RefusalCode::OutOfRange)
        .because(operations::reasons::RANGE_EMPTY)
        .in_field("to")
}

/// Ответ значением. Не перевёлся — это сбой, а не пустой ответ.
pub(super) fn told(answer: &impl Serialize) -> Result<Value, Refusal> {
    serde_json::to_value(answer).map_err(|error| {
        eprintln!("Ответ о картинке или звуке не перевёлся: {error}");
        Refusal::new(RefusalCode::Failed)
            .because(reasons::ENGINE_FAILED)
            .with("why", "unreadable_answer")
    })
}
