//! `proxy.try`: пробует на этом компьютере запись, которой человек решил писать лёгкие копии.
//!
//! Чем писать, служба берёт из настроек, а не из просьбы: ключи кодера умеют писать файлы, и называть их вправе только хозяин.
use super::{
    films::Tried,
    helper::{self, Helper, Pace},
    measure::{HAND, beside_projects, milliseconds},
    turns::{Drops, Urgent, Waits},
};
use crate::{
    cache_making::CacheTask,
    engine::{ahead::proxies::ProxyWriting, helper_channel::HelperFailure, recipe_check},
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife},
        underway::Underway,
    },
};
use kernel::reasons;
use media_engine::films::FilmCoder;
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};

pub const TRY: &str = "proxy.try";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TryInput {}

pub struct TryErrand {
    writing: ProxyWriting,
    #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
    waits: Waits,
}

pub(super) struct Try {
    pub urgent: Urgent,
}

impl Craft for Try {
    type Input = TryInput;
    type Errand = TryErrand;

    fn described(&self) -> Described {
        Described {
            id: TRY,
            summary: "Пишет и читает короткий пробный ролик тем кодером и с теми ключами, что выбраны в настройках для лёгких копий, и говорит скорость и \
                      размер.",
            doing: "Trying the proxy format",
            occupation: HAND,
            signs: SignsOfLife::Given,
            about: About::Beside,
            rights: &[Right::Engineering],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::PROXY_NOT_WRITTEN,
                reasons::CARD_NOT_OPENED,
                reasons::HELPER_NOT_STARTED,
            ],
        }
    }

    fn order(&self, _: TryInput, asking: &Asking<'_>) -> Result<Ordered<TryErrand>, Refusal> {
        let errand = TryErrand {
            writing: asking.settings.proxies.writing.clone(),
            waits: self.urgent.waits(Drops::LightWork),
        };
        Ok(beside_projects(errand, Priority::Interactive))
    }

    fn inputs(&self, _: &TryErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("итог зависит от кодера и видеокарты, а не от проекта")
    }

    fn make(&self, errand: &TryErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let trials = underway.tools().workshop.for_file()?.trials;
        let films = &underway.tools().ahead.known.films;
        films.learn(&trials);
        let recipe = errand.writing.recipe(&trials);
        let task = CacheTask::Check {
            recipe: recipe.clone(),
        };
        let tried = match helper::make(
            underway,
            &mut Helper::default(),
            &task,
            Pace::ASKED,
            &(),
            &mut |_| (),
        )? {
            Ok(_) => recipe_check::last(&recipe).map_or_else(
                || Tried::Fails("The result was not saved".to_owned().into()),
                Tried::Works,
            ),
            Err(failure) => Tried::Fails(failure),
        };
        films.has_tried(&errand.writing, tried.clone());
        match tried {
            Tried::Works(trial) => Ok(Made::told(Map::from_iter([
                ("coder".to_owned(), json!(name_of(&recipe.coder))),
                ("read_ms".to_owned(), json!(milliseconds(trial.read))),
                ("write_ms".to_owned(), json!(milliseconds(trial.write))),
                ("frame_bytes".to_owned(), json!(trial.frame_bytes)),
            ]))),
            Tried::Fails(failure) => Err(not_written(&failure)),
        }
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

fn name_of(coder: &FilmCoder) -> &str {
    match coder {
        FilmCoder::Card(format) => format.key(),
        FilmCoder::Processor(name) => name,
    }
}

/// Слова FFmpeg остаются хозяину: в них бывают пути из его ключей. Программе — вид беды.
pub(super) fn not_written(failure: &HelperFailure) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::PROXY_NOT_WRITTEN);
    match failure.name() {
        Some(why) => refusal.with("why", why),
        None => refusal,
    }
}
