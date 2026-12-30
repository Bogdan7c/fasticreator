//! `sound.balance`: ставит громкости дорожек и всего ролика под заказанную.
//!
//! Итог — обычные настройки монтажа одной правкой: их видно и можно подвинуть. Считает звуковой поток ряда, а годится посчитанное, только пока
//! монтаж звучит так же.
use super::{
    craft::{Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered},
    underway::Underway,
};
use crate::{
    engine::{plan::PlaybackPlan, ports::input},
    model::{
        knowledge::Knowledge,
        project::{Place, Project, SequenceId},
    },
    project_file::unresolved_sources,
    sound_balance::{Balanced, Montage, Unbalanced, Watch, balance},
};
use kernel::{ProjectTurn, WhileInHand, reasons};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::ops::RangeInclusive;

pub const BALANCE: &str = "sound.balance";
/// Под каким именем в итоге лежит громкость, которая вышла.
pub const LOUDNESS: &str = "loudness";
/// Громкость ролика, которую вообще просят. Не настройка: тише уже почти тишина, а громче нуля цифровой звук не бывает.
const POSSIBLE: RangeInclusive<f64> = -60.0..=0.0;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BalanceInput {
    /// Какой громкости должен выйти ролик, LUFS. Видео в сети — −14, подкаст — −16, эфир — −23.
    loudness: f64,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

impl BalanceInput {
    /// Та же просьба от своего кода.
    pub const fn of(loudness: f64, variant: VariantId) -> Self {
        Self {
            loudness,
            variant: Some(variant),
        }
    }
}

pub struct BalanceErrand {
    document: Project,
    knowledge: Knowledge,
    project: ProjectTurn,
    loudness: f64,
}

pub(super) struct Balance;

impl Craft for Balance {
    type Input = BalanceInput;
    type Errand = BalanceErrand;

    fn described(&self) -> Described {
        Described {
            id: BALANCE,
            summary: "Выравнивает голоса, кладёт под них музыку и доводит весь ролик до заказанной громкости. Выходит одной правкой: обычные \
                      громкости дорожек, их видно и можно подвинуть. Итог называет громкость, которая вышла, и версию.",
            occupation: Occupation::Sound,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                reasons::SOUND_SILENT,
                operations::reasons::VALUE_OUT_OF_RANGE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &BalanceInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: BalanceInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<BalanceErrand>, Refusal> {
        if !POSSIBLE.contains(&input.loudness) {
            return Err(Refusal::new(RefusalCode::OutOfRange)
                .because(operations::reasons::VALUE_OUT_OF_RANGE)
                .in_field("loudness")
                .with("least", *POSSIBLE.start())
                .with("most", *POSSIBLE.end()));
        }
        let frozen = asking.frozen()?;
        Ok(Ordered::about(
            frozen.clone(),
            BalanceErrand {
                document: root_of(&frozen.document)?,
                knowledge: frozen.knowledge,
                project: frozen.project,
                loudness: input.loudness,
            },
        ))
    }

    /// Титр, метка и картинка звуку не мешают, а всё, что слышно, — вход.
    fn inputs(&self, _: &BalanceErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let print = root_of(document).ok().and_then(|root| {
            // Громкость бывает и ведомой: её ведёт звук соседней дорожки.
            let plan = PlaybackPlan::snapshot(&knowledge.hear(&root));
            Some(plan.ok()?.sound_print())
        });
        // Монтаж, который не собирается, не назовёт и сам расчёт.
        Inputs::of([("sound".to_owned(), print.unwrap_or_default())])
    }

    fn make(&self, errand: &BalanceErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let montage = Montage {
            document: errand.document.clone(),
            knowledge: errand.knowledge.clone(),
            offline: unresolved_sources(&errand.document).into_iter().collect(),
            shelves: tools.workshop.shelves()?,
        };
        let mut hearing = tools.heard.in_project(errand.project);
        let stop = underway.stop_flag();
        let tell = |share| underway.report_in_loop(share);
        let watch = Watch::new(stop.as_atomic(), &tell);
        let balanced = balance(montage, errand.loudness, &mut hearing, &watch);
        // И от брошенного расчёта остаётся то, что уже прослушали.
        tools.heard.learn(errand.project, &hearing);
        let Balanced { commands, loudness } = balanced.map_err(|why| match why {
            Unbalanced::Silent => {
                Refusal::new(RefusalCode::NotAllowedHere).because(reasons::SOUND_SILENT)
            }
            Unbalanced::Failed(error) => input::engine_failed_in(&errand.document, &error),
        })?;
        Ok(Made::Edit(Edit {
            // Общий выход принадлежит всему монтажу, а не составному клипу.
            place: Place::MAIN,
            // Рука может вести ту самую громкость.
            while_in_hand: WhileInHand::Waits,
            told: Box::new(move |_| Map::from_iter([(LOUDNESS.to_owned(), json!(loudness))])),
            // Файлы расчёт только слушал: в правке их нет.
            last_look: Box::new(|| Ok(())),
            commands: Box::new(move |batch| {
                for command in &commands {
                    batch.take(command.clone())?;
                }
                Ok(())
            }),
        }))
    }
}

fn root_of(document: &Project) -> Result<Project, Refusal> {
    let root = document.opened_at(SequenceId::Root);
    root.map_err(|_| Refusal::new(RefusalCode::NotFound))
}
