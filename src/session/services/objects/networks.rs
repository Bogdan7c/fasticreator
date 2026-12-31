//! Нейросети, которые помогают искать предмет.
use crate::{
    engine::models::chosen,
    session::{services::models::absent, works::tools::Tools},
};
use kernel::reasons;
use media_engine::tracking::{LookPace, Recognition};
use model_store::{Catalogue, Model, Presence};
use protocol::{Refusal, RefusalCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

/// Как человек просил искать предметы, в миг просьбы.
#[derive(Clone, Debug, PartialEq)]
pub struct Searching {
    /// Имя сети, которая держит предмет. `None` — первая из каталога.
    pub network: Option<String>,
    /// Как часто она смотрит. `None` — сеть выключена.
    pub pace: Option<LookPace>,
}

/// Когда сеть смотрит на кадр. Чем чаще, тем дольше ждать.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Looks {
    /// Никогда: предмет ищет один трекер.
    Never,
    /// Только когда трекер сомневается.
    WhenInDoubt,
    /// На каждом таком по счёту кадре и всегда, когда трекер сомневается. Единица — на каждом.
    Every(NonZeroU32),
}

/// Какая сеть помогает и как часто.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NetworkInput {
    /// Имя модели из `models.list`, для чего — `tracking`. Не названо — та, что выбрана в настройках.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Не названо — как в настройках.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looks: Option<Looks>,
}

/// Сеть, которую решили звать.
pub(super) struct Called {
    model: Model,
    pace: LookPace,
    /// Назвал её заказчик, а не настройки. Своей просьбе он вправе верить: нет такой на диске — это отказ, а не поиск без неё.
    is_named: bool,
}

impl Called {
    /// `None` — ищут без сети.
    pub fn of(
        input: Option<NetworkInput>,
        settings: &Searching,
        catalogue: &Catalogue,
    ) -> Result<Option<Self>, Refusal> {
        let (named, looks) = input.map_or((None, None), |own| (own.model, own.looks));
        let pace = match looks {
            None => settings.pace,
            Some(Looks::Never) => None,
            Some(Looks::WhenInDoubt) => Some(LookPace::WhenInDoubt),
            Some(Looks::Every(step)) => Some(LookPace::Every(step)),
        };
        let Some(pace) = pace else {
            return Ok(None);
        };
        let model = match &named {
            None => chosen(&catalogue.tracking, settings.network.as_deref()),
            Some(name) => {
                let known = catalogue.tracking.iter().find(|model| model.id == *name);
                known.ok_or_else(|| {
                    let unknown = Refusal::new(RefusalCode::NotFound);
                    let unknown = unknown.because(reasons::MODEL_UNKNOWN);
                    unknown.in_field("network.model").with("got", name.as_str())
                })?
            }
        };
        Ok(Some(Self {
            model: model.clone(),
            pace,
            is_named: named.is_some(),
        }))
    }

    /// Папка сети, если она на диске. Нет её — ищут без неё, а названную требуют. На диск идут здесь: модель могли удалить мимо программы.
    pub fn recognition(&self, tools: &Tools) -> Result<Option<Recognition>, Refusal> {
        if tools.models.look_at(&self.model) == Presence::Ready {
            return Ok(Some(Recognition {
                model: tools.models.known().folder(&self.model),
                pace: self.pace,
            }));
        }
        if self.is_named {
            let reason = reasons::TRACKING_MODEL_ABSENT;
            let absent = absent(reason, [&self.model], tools.models.known());
            return Err(absent
                .in_field("network.model")
                .with("model", self.model.id.as_str()));
        }
        Ok(None)
    }
}
