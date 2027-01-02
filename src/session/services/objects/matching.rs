//! `color.match`: ставит на клип коррекцию, с которой он похож на образец.
//!
//! Образец — другой план того же монтажа или его цвет, измеренный раньше. Второе нужно, когда самого плана уже нет: взяли образец, поправили монтаж, подогнали. Окно берёт образец
//! с экрана и просит именно так.
//!
//! Оба плана меряют без слоёв коррекции над ними, а прежнюю подгонку этого клипа — ещё и без неё самой: новая встаёт на её место.
use crate::{
    editor::{
        EditorCommand,
        color_match::{MATCH_NAME, Portrait, earlier_match, matching_correction},
    },
    engine::{
        plan::PlaybackPlan,
        ports::{Kit, ShotAsk, ShotPainter, ShotTones, input},
    },
    model::{
        creative::{EffectInstance, EffectPlacement},
        effect_name::EffectName,
        ids::{ClipId, EffectId},
        knowledge::Knowledge,
        project::{Clip, ClipContent, Place, Project},
        time::Time,
    },
    session::works::{
        craft::{
            About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered, Replaced,
            SignsOfLife,
        },
        tools::Memory,
        underway::{Underway, left},
    },
};
use color::signal::ToneBand;
use kernel::{Frozen, StopFlag, WhileInHand, reasons};
use operations::{
    Fault,
    reasons::{CLIP_NOT_FOUND, VALUE_OUT_OF_RANGE},
    wire::{
        Around, Wire as _,
        ids::{Numbered as _, Ref},
        time::Moment,
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::sync::Arc;

pub const MATCH: &str = "color.match";
/// Под каким именем в итоге лежит коррекция, которую поставили или обновили.
const EFFECT: &str = "effect";

/// Меряет планы. Видеокарту берут один раз на работу.
pub trait ShotEye {
    fn measure(&mut self, ask: &ShotAsk<'_>) -> Result<ShotTones, Refusal>;
}

/// Кто меряет.
pub type ShotMeans = super::masks::Hire<Box<dyn ShotEye>>;

/// Настоящий: рисует план тем же мастером, что рисует кадры программам. Сами кадры остаются в видеопамяти.
pub(super) fn on_card() -> ShotMeans {
    Arc::new(|underway| {
        Ok(Box::new(OnCard {
            kit: underway.kit()?,
            painter: ShotPainter::default(),
            stop: underway.stop_flag(),
        }))
    })
}

struct OnCard {
    kit: Kit,
    painter: ShotPainter,
    stop: StopFlag,
}

impl ShotEye for OnCard {
    fn measure(&mut self, ask: &ShotAsk<'_>) -> Result<ShotTones, Refusal> {
        self.painter.tones(ask, &self.kit, self.stop.as_atomic())
    }
}

/// Часть точек кадра, соседних по яркости.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColorBand {
    /// Средний цвет: красный, зелёный и синий, каждый от нуля до единицы.
    color: [f32; 3],
    /// Насколько цвета расходятся вокруг среднего: ноль — серое, больше — пестрее.
    spread: f32,
}

/// Под что подгоняют.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sample {
    /// План того же монтажа со всеми его правками, какой он сейчас.
    Shot {
        clip: Ref<ClipId>,
        /// Момент монтажа, в который на него смотрят.
        at: Moment,
    },
    /// Цвет, измеренный раньше: `sample` из прежнего итога. Самого плана может уже не быть, а десять клипов подгоняют под один и тот же образец.
    Measured {
        /// Шесть частей кадра, от самой тёмной к самой светлой.
        bands: Vec<ColorBand>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MatchInput {
    /// Где это: ветка, монтаж и формат кадра. Не названо — главный монтаж ветки, которую вы показываете, в основном кадре.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<protocol::Place>,
    /// Клип, который подгоняют.
    clip: Ref<ClipId>,
    /// Момент монтажа, в который на него смотрят.
    at: Moment,
    sample: Sample,
}

impl MatchInput {
    /// Та же просьба от окна: образец оно сняло с экрана.
    pub fn of(
        (variant, place): (VariantId, Place),
        (clip, at): (ClipId, Time),
        sample: &Portrait,
    ) -> Self {
        Self {
            place: Some(operations::place_name(place, variant)),
            clip: Ref::write(&clip),
            at: Moment::write(&at),
            sample: Sample::Measured {
                bands: bands_of(sample),
            },
        }
    }
}

fn bands_of(portrait: &Portrait) -> Vec<ColorBand> {
    let bands = portrait.bands().iter();
    let bands = bands.map(|band| ColorBand {
        color: band.color,
        spread: band.spread,
    });
    bands.collect()
}

fn portrait_of(bands: &[ColorBand]) -> Option<Portrait> {
    let bands = bands.iter().map(|band| ToneBand {
        color: band.color,
        spread: band.spread,
    });
    Portrait::of_bands(&bands.collect::<Vec<_>>())
}

/// Коррекция из итога работы.
pub fn matched(told: &Value) -> Option<EffectId> {
    let effect = told.get(EFFECT)?.as_str()?.parse().ok()?;
    EffectId::of_name(&effect)
}

/// План: клип с картинкой, который в этот миг видно.
#[derive(Clone, Copy)]
struct Shot {
    clip: ClipId,
    at: Time,
}

/// Бывает ли этот клип планом. Титры и слои коррекции лежат поверх плана, но сами планом не бывают.
pub fn is_shot(clip: &Clip) -> bool {
    let has_footage = matches!(
        clip.content(),
        ClipContent::Media(_) | ClipContent::Compound(_)
    );
    has_footage && clip.enabled() && clip.accepts_masks()
}

impl Shot {
    /// `field` — под каким именем клип назвали.
    fn read(
        (clip, at): (Ref<ClipId>, Moment),
        around: &Around<'_>,
        [clip_field, at_field]: [&'static str; 2],
    ) -> Result<Self, Refusal> {
        let clip = input::field(clip, around, clip_field)?;
        let at = input::field(at, around, at_field)?;
        let refused = |code, reason: &str| {
            let refusal = Refusal::new(code).because(reason).in_field(clip_field);
            refusal.with("clip", clip.name())
        };
        let seen = around.project;
        let mut tracks = seen.tracks().iter();
        let track = tracks.find(|track| track.clip(clip).is_some());
        let found = track.and_then(|track| Some((track, track.clip(clip)?)));
        let (track, own) = found.ok_or_else(|| refused(RefusalCode::NotFound, CLIP_NOT_FOUND))?;
        let is_seen = track.visible() && is_shot(own) && own.start() <= at && at < own.end();
        if !is_seen {
            return Err(refused(RefusalCode::NotAllowedHere, reasons::COLOR_NO_SHOT));
        }
        let source = own.media_source().and_then(|id| seen.media_source(id));
        if let Some(source) = source.filter(|source| source.asset_path().is_none()) {
            let refusal = refused(RefusalCode::NotFound, reasons::MEDIA_FILE_MISSING);
            return Err(refusal.with("media", source.id().name()));
        }
        Ok(Self { clip, at })
    }
}

enum Against {
    Shot(Shot),
    Measured(Portrait),
}

pub struct MatchErrand {
    frozen: Frozen,
    place: Place,
    shot: Shot,
    sample: Against,
}

pub(super) struct Match;

impl Craft for Match {
    type Input = MatchInput;
    type Errand = MatchErrand;

    fn described(&self) -> Described {
        Described {
            id: MATCH,
            summary: "Подгоняет цвет клипа под образец: другой план монтажа или цвет, измеренный раньше. Выходит одной правкой: обычная коррекция «Color match», её видно и можно \
                      подвинуть. Повторная подгонка того же клипа меняет её же. Итог называет коррекцию и цвет образца: под него можно подогнать и другие клипы.",
            doing: "Matching color",
            // Рука своя: в общей очереди нейросетей подгонка ждала бы конца чужого поиска, а человек ждёт её тут же.
            occupation: Occupation::Ahead("match"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFrames],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                VALUE_OUT_OF_RANGE,
                reasons::COLOR_NO_SHOT,
                reasons::COLOR_NOTHING_TO_MATCH,
                reasons::MEDIA_FILE_MISSING,
                reasons::RESOURCE_LACKING,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &MatchInput) -> Option<VariantId> {
        input.place.as_ref().map(|place| place.variant)
    }

    fn order(
        &self,
        input: MatchInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<MatchErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let gone = |fault: Fault| Refusal::from(fault).in_field("place");
        let place = input.place.as_ref();
        let place = place.map_or(Ok(Place::MAIN), operations::place_of);
        let place = place.map_err(gone)?;
        let seen = frozen.document.seen_from(place, &frozen.knowledge);
        let seen = seen.map_err(|error| gone(operations::fault_of_place(error)))?;
        let names = input::no_names();
        let around = Around::new(&seen, &names, &frozen.knowledge);
        let shot = Shot::read((input.clip, input.at), &around, ["clip", "at"])?;
        let sample = match input.sample {
            Sample::Shot { clip, at } => {
                let fields = ["sample.clip", "sample.at"];
                Against::Shot(Shot::read((clip, at), &around, fields)?)
            }
            Sample::Measured { bands } => {
                let portrait = portrait_of(&bands);
                Against::Measured(portrait.ok_or_else(|| {
                    let refusal = Refusal::new(RefusalCode::OutOfRange);
                    refusal.because(VALUE_OUT_OF_RANGE).in_field("sample.bands")
                })?)
            }
        };
        let errand = MatchErrand {
            frozen: frozen.clone(),
            place,
            shot,
            sample,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Всё, что видно в этом монтаже: план стоит на том, что под ним, и отличить чужую правку от своей, не собирая кадра, нельзя. Громкость и речь ему не мешают.
    fn inputs(&self, errand: &MatchErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let seen = document.seen_from(errand.place, knowledge).ok();
        let plan = seen.and_then(|seen| {
            let plan = PlaybackPlan::snapshot_with(&seen, knowledge, None);
            plan.ok()
        });
        // Монтаж, который не собирается, не нарисует и сам расчёт.
        let print = plan.as_ref().map_or(0, PlaybackPlan::picture_print);
        let files = plan.map(|plan| plan.picture_files()).unwrap_or_default();
        let sources = document.media_sources().iter();
        let sources = sources.filter(|source| files.contains(&source.id()));
        Inputs::of([("picture".to_owned(), print)]).with_files(sources)
    }

    /// Прежняя подгонка этого клипа: новая встаёт на её место. Её поправили рукой, убрали или отменили — решили это позже просьбы.
    fn replaces(&self, errand: &MatchErrand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let mut clips = document.clips_everywhere();
        let clip = clips.find(|clip| clip.id() == errand.shot.clip);
        let own = clip.and_then(|clip| {
            let former = earlier_match(clip)?;
            let mut effects = clip.effects().instances().iter();
            effects.find(|own| own.id() == former)
        });
        let own = own.map(|own| format!("{:?} {:?}", own.id(), own.kind()));
        vec![Replaced::of("correction", &own)]
    }

    fn make(&self, errand: &MatchErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let mut eye = (underway.tools().objects.means.shots)(underway)?;
        let mut lacking = Vec::new();
        let mut portrait = |shot: Shot, before, field| {
            let ShotTones {
                tones,
                lacking: own,
            } = eye.measure(&ShotAsk {
                frozen: &errand.frozen,
                place: errand.place,
                clip: shot.clip,
                at: shot.at,
                before,
            })?;
            let portrait = Portrait::of(&tones);
            let portrait = portrait.ok_or_else(|| nothing_seen(shot.clip, &own, field))?;
            lacking.extend(own);
            Ok::<_, Refusal>(portrait)
        };
        let shot = portrait(errand.shot, errand.earlier_match(), "clip")?;
        underway.report(0.5);
        let sample = match errand.sample {
            Against::Measured(portrait) => portrait,
            Against::Shot(shot) => portrait(shot, None, "sample.clip")?,
        };
        lacking.sort_unstable();
        lacking.dedup();
        Ok(Made::edit(errand.edit((shot, sample), lacking)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::trials::matching()
    }
}

/// Почему в плане нечего мерить: чего-то ему не хватило, или он и правда чёрный.
fn nothing_seen(clip: ClipId, lacking: &[String], field: &str) -> Refusal {
    let refusal = if lacking.is_empty() {
        Refusal::new(RefusalCode::NotAllowedHere).because(reasons::COLOR_NOTHING_TO_MATCH)
    } else {
        let refusal = Refusal::new(RefusalCode::Unavailable).because(reasons::RESOURCE_LACKING);
        refusal.with("lacking", json!(lacking))
    };
    refusal.in_field(field).with("clip", clip.name())
}

fn effects_of(clip: &Clip) -> Vec<EffectId> {
    let effects = clip.effects().instances().iter();
    effects.map(EffectInstance::id).collect()
}

impl MatchErrand {
    /// Прежняя подгонка этого клипа, какой документ был в миг просьбы.
    fn earlier_match(&self) -> Option<EffectId> {
        let seen = self.frozen.document.opened_at(self.place.sequence).ok()?;
        earlier_match(seen.clip(self.shot.clip)?)
    }

    fn edit(&self, (shot, sample): (Portrait, Portrait), lacking: Vec<String>) -> Edit {
        let clip = self.shot.clip;
        let kind = matching_correction(&shot, &sample);
        Edit {
            place: self.place,
            // Рука может вести ручку этого самого клипа.
            while_in_hand: WhileInHand::Waits,
            completes: None,
            told: Box::new(move |document| {
                let mut clips = document.clips_everywhere();
                let own = clips.find(|own| own.id() == clip);
                let effect = own.and_then(earlier_match);
                let effect = effect.map(|effect| (EFFECT.to_owned(), json!(effect.name())));
                let sample = json!(bands_of(&sample));
                let more = [("sample", sample), ("lacking", json!(lacking))];
                let more = more.map(|(name, value)| (name.to_owned(), value));
                effect.into_iter().chain(more).collect()
            }),
            // Файлы лишь рисовали: в правке их нет.
            last_look: Box::new(|| Ok(())),
            commands: Box::new(move |batch| {
                let own = batch.document()?.clip(clip).ok_or_else(left)?;
                let kind = kind.clone();
                if let Some(effect) = earlier_match(own) {
                    batch.take(EditorCommand::SetClipEffectKind { clip, effect, kind })?;
                    return Ok(());
                }
                let before = effects_of(own);
                let placement = EffectPlacement::Last;
                batch.take(EditorCommand::AddClipEffect {
                    clip,
                    kind,
                    placement,
                })?;
                let own = batch.document()?.clip(clip).ok_or_else(left)?;
                let mut added = effects_of(own).into_iter();
                let effect = added.find(|effect| !before.contains(effect));
                let effect = effect.ok_or_else(left)?;
                let name = EffectName::new(MATCH_NAME);
                batch.take(EditorCommand::RenameClipEffect { clip, effect, name })?;
                Ok(())
            }),
        }
    }
}
