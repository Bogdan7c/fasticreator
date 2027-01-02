//! `sound.balance`: ставит громкости дорожек и всего ролика под заказанную.
//!
//! Итог — обычные настройки монтажа одной правкой: их видно и можно подвинуть. Считает звуковой поток ряда, а годится посчитанное, только пока
//! монтаж звучит так же.
use crate::session::works::{
    craft::{
        About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered, Replaced,
        SignsOfLife,
    },
    tools::Memory,
    underway::Underway,
};
use crate::{
    engine::{plan::PlaybackPlan, ports::input},
    model::{
        knowledge::Knowledge,
        project::{Place, Project, SequenceId, TrackKind},
        sound_care::{RoleChoice, SoundRole},
        sound_mix::TrackMix,
    },
    project_file::unresolved_sources,
    sound_balance::{Balanced, Montage, Unbalanced, Watch, balance},
};
use kernel::{ProjectTurn, WhileInHand, reasons};
use operations::wire::ids::Numbered as _;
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
            doing: "Balancing sound",
            occupation: Occupation::Sound,
            signs: SignsOfLife::Given,
            about: About::Project,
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

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Титр, метка и картинка звуку не мешают, а всё, что слышно, — вход. И замок дорожки с голосом: закрытую ровнее не делают, и мерили её такой.
    fn inputs(&self, _: &BalanceErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let print = root_of(document).ok().and_then(|root| {
            // Громкость бывает и ведомой: её ведёт звук соседней дорожки.
            let plan = PlaybackPlan::snapshot(&knowledge.hear(&root));
            Some(plan.ok()?.sound_print())
        });
        let root = root_of(document).ok();
        let tracks = root.iter().flat_map(|root| root.tracks());
        let voices = tracks.filter(|track| track.clips().iter().any(|clip| clip.has_own_voice()));
        let locks = voices.map(|track| {
            let name = format!("lock/{}", track.id().value());
            (name, u64::from(track.locked()))
        });
        // Монтаж, который не собирается, не назовёт и сам расчёт.
        let sound = [("sound".to_owned(), print.unwrap_or_default())];
        Inputs::of(sound.into_iter().chain(locks))
    }

    /// Громкость и потолок общего выхода, громкость и приглушение дорожек, ровность голосов. Чем дорожка занята, узнают, только прослушав её, поэтому названы все, кроме отданных звукам: тех баланс не ставит.
    fn replaces(&self, _: &BalanceErrand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let audio = document.project_settings().audio();
        let output = format!("{:?} {:?}", audio.master(), audio.ceiling());
        let output = Replaced::of("output", &output);
        let Ok(root) = root_of(document) else {
            return vec![output];
        };
        let tracks = root.tracks().iter();
        let placed = tracks.filter(|track| {
            let role = track.mix().role;
            track.kind() == TrackKind::Audio && role != RoleChoice::Chosen(SoundRole::Effects)
        });
        let placed = placed.map(|track| {
            let set = |mix: TrackMix| (mix.volume, mix.ducking);
            let (name, now) = (track.id().name(), set(track.mix()));
            match now == set(TrackMix::default()) {
                true => Replaced::as_new(name),
                false => Replaced::of(name, &format!("{now:?}")),
            }
        });
        let clips = root.tracks().iter().flat_map(|track| track.clips());
        let voices = clips.filter(|clip| clip.has_own_voice()).map(|clip| {
            let (name, care) = (clip.id().name(), clip.voice_care());
            match care.is_even_needed() {
                false => Replaced::as_new(name),
                true => Replaced::of(name, &care.evenness().to_bits()),
            }
        });
        placed.chain(voices).chain([output]).collect()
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
        let steps = underway.steps();
        let should_stop = || steps.should_stop();
        let tell = |share| underway.report_in_loop(share);
        let watch = Watch::new(&should_stop, &tell);
        let balanced = balance(montage, errand.loudness, &mut hearing, &watch);
        // И от брошенного расчёта остаётся то, что уже прослушали.
        tools.heard.learn(errand.project, &hearing);
        let Balanced { settings, loudness } = balanced.map_err(|why| match why {
            Unbalanced::Silent => {
                Refusal::new(RefusalCode::NotAllowedHere).because(reasons::SOUND_SILENT)
            }
            Unbalanced::Failed(error) => input::engine_failed_in(&errand.document, &error),
        })?;
        Ok(Made::edit(Edit {
            // Общий выход принадлежит всему монтажу, а не составному клипу.
            place: Place::MAIN,
            // Рука может вести ту самую громкость.
            while_in_hand: WhileInHand::Waits,
            told: Box::new(move |_| Map::from_iter([(LOUDNESS.to_owned(), json!(loudness))])),
            // Файлы расчёт только слушал: в правке их нет.
            completes: None,
            last_look: Box::new(|| Ok(())),
            commands: Box::new(move |batch| {
                // Пока считали, в монтаже могли сменить то, чего не слышно: настройки ложатся на то, что есть теперь.
                for command in settings.commands_for(batch.document()?) {
                    batch.take(command)?;
                }
                Ok(())
            }),
        }))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::{
            editor::EditorCommand,
            model::{
                project::TrackState,
                settings::SettingsEdit,
                sound_care::{Ducking, VoiceCare},
                sound_mix::Volume,
            },
            session::works::{
                proof::{self, midst::Files},
                proof_kinds as kinds,
            },
        };
        let film = crate::session::works::fake::spoken_film_with_music();
        let [voice, music] = [0, 1].map(|number| film.tracks()[number].id());
        let spoken = film.tracks()[0].clips()[0].id();
        let sets = |track, state| EditorCommand::SetTrackState { track, state };
        // Всё, что баланс ставит сам, человек ставит и рукой.
        let by_hand = [
            EditorCommand::EditProjectSettings {
                edits: vec![SettingsEdit::Master(Volume::from_db(-3.0))],
            },
            EditorCommand::EditProjectSettings {
                edits: vec![SettingsEdit::Ceiling(Volume::from_db(-3.0))],
            },
            sets(voice, TrackState::Volume(Volume::from_db(-5.0))),
            sets(music, TrackState::Volume(Volume::from_db(-7.0))),
            sets(music, TrackState::Ducking(Ducking::from_db(4.0))),
            EditorCommand::SetClipVoiceCare {
                clip: spoken,
                care: VoiceCare::default().with_evenness(35.0),
            },
        ];
        let by_hand = by_hand.map(|edit| (Place::MAIN, edit));
        let input = json!(BalanceInput::of(-16.0, VariantId::MAIN));
        // Весь монтаж сводят в один отпечаток звука: им и названо всё, что слышно.
        let lacks = [
            kinds::PICTURE,
            kinds::NOTES,
            kinds::BESIDE_THE_FILM,
            kinds::SWAPPED_FILE,
            kinds::DRESSED_CLIPS,
            kinds::SPEECH,
            &[kinds::ANSWERS],
        ];
        proof::Stage::of(film, input, lacks)
            .by_hand(by_hand)
            .reading(Files::OfTheFilm)
    }
}

fn root_of(document: &Project) -> Result<Project, Refusal> {
    let root = document.opened_at(SequenceId::Root);
    root.map_err(|_| Refusal::new(RefusalCode::NotFound))
}
