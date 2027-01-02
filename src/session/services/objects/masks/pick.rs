//! `masks.pick`: вырезает предмет, на который показали точками кадра или рамкой, или поправляет уже вырезанный.
//!
//! Рука делает это сама: окно подсвечивает найденное под ней, и щелчок — обычная правка. Программе подсветки не видно, поэтому на кадр за неё смотрит служба, и
//! отвечает она, на что показали и из чего ещё можно выбрать. Сам предмет на всём клипе вырезает потом [`masks.cut_out`](super::cut_out).
use super::{
    super::{
        aim::still::Still,
        footage::{Footage, out_of_range, print_of},
    },
    showing::{NotRefined, ShownFor, clue_at, frame_between, refined, shown},
};
use crate::{
    editor::{DocumentChange, EditorCommand},
    engine::{cutouts::hint_of, ports::input},
    model::{
        ids::{ClipId, MaskId},
        knowledge::Knowledge,
        mask::{ClueSide, MaskObject, MaskOwner, ObjectEdge},
        project::{PictureSpot, Place, Project},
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
use kernel::{WhileInHand, reasons};
use media_engine::cutouts::{Answer, Hint, tidied};
use model_store::Model;
use operations::{
    Fault,
    reasons::{
        CLIP_NOT_FOUND, EFFECT_NOT_FOUND, MASK_NOT_FOUND, MASK_SHAPE_WRONG, TRACK_LOCKED,
        VALUE_OUT_OF_RANGE,
    },
    wire::{
        Around, Wire as _,
        amounts::FramePoint,
        ids::{Numbered as _, Ref},
        masks as wire,
        time::{Moment, SourceMoment},
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::sync::{Arc, Mutex, PoisonError};

pub const PICK: &str = "masks.pick";

/// Точка кадра, которой показывают предмет.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pointed {
    /// В пикселях проекта от середины кадра.
    at: FramePoint,
    /// `object` — это предмет, `extra` — лишнее, чего в маске быть не должно.
    #[serde(default = "on_object")]
    side: wire::ClueSide,
}

fn on_object() -> wire::ClueSide {
    wire::ClueSide::write(&ClueSide::Object)
}

/// Рамка вокруг предмета: два противоположных угла в пикселях проекта от середины кадра.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Enclosing {
    from: FramePoint,
    to: FramePoint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickInput {
    /// Где это: ветка, монтаж, вид и формат кадра. Не названо — главный монтаж ветки, которую вы показываете, в основном кадре.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<protocol::Place>,
    /// Клип, на картинке которого показывают.
    clip: Ref<ClipId>,
    /// Чья это будет маска: клипа, его силуэта или эффекта на нём. Не названа — клипа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<wire::MaskOwner>,
    /// Предмет этой маски поправляют: точки добавляются к прежним. Показывают на том же кадре, что и в первый раз.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask: Option<Ref<MaskId>>,
    /// Момент монтажа, в который на кадр смотрят.
    at: Moment,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    points: Vec<Pointed>,
    /// Рамка вместо точек или вместе с ними. Только для новой маски.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    around: Option<Enclosing>,
    /// Под одной точкой бывает и часть, и вещь целиком. На сколько предметов крупнее предложенного взять, а меньше нуля — мельче. Дальше последнего не уйти.
    #[serde(default)]
    step: i32,
    /// Каким сделать край. Не назван — у новой маски мягкий, у прежней останется свой.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    edge: Option<wire::ObjectEdge>,
}

pub struct PickErrand {
    clip: ClipId,
    place: Place,
    at: Time,
    whose: ShownFor,
    still: Still,
    object: MaskObject,
    /// Край, если его назвали.
    edge: Option<ObjectEdge>,
    hint: Hint,
    step: i32,
    network: Model,
}

pub(in super::super) struct Pick;

impl Craft for Pick {
    type Input = PickInput;
    type Errand = PickErrand;

    fn described(&self) -> Described {
        Described {
            id: PICK,
            summary: "Вырезает предмет, на который показали точками кадра или рамкой, или поправляет уже вырезанный. Это то же, что щелчок по предмету в окне. В итоге — маска, где предмет \
                      на картинке и сколько их под этой точкой было: step берёт крупнее или мельче. На весь клип предмет вырезает потом masks.cut_out.",
            doing: "Looking at the picture",
            // Та же рука, что у броска на картинку: оба смотрят на один кадр, и двум взглядам сразу делить нечего, кроме видеопамяти.
            occupation: Occupation::Ahead("aim"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                EFFECT_NOT_FOUND,
                MASK_NOT_FOUND,
                MASK_SHAPE_WRONG,
                VALUE_OUT_OF_RANGE,
                TRACK_LOCKED,
                operations::reasons::MEDIA_HAS_NO_PICTURE,
                reasons::MASKS_NOTHING_HERE,
                reasons::MASKS_OTHER_FRAME,
                reasons::MASKS_FIXED_BY_HAND,
                reasons::MASKS_MODEL_ABSENT,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_UNREADABLE,
                reasons::MEDIA_FILE_CHANGED,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &PickInput) -> Option<VariantId> {
        input.place.as_ref().map(|place| place.variant)
    }

    fn order(&self, input: PickInput, asking: &Asking<'_>) -> Result<Ordered<PickErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let gone = |fault: Fault| Refusal::from(fault).in_field("place");
        let place = input.place.as_ref();
        let place = place.map_or(Ok(Place::MAIN), operations::place_of);
        let place = place.map_err(gone)?;
        let document = frozen.document.seen_from(place, &frozen.knowledge);
        let document = document.map_err(|error| gone(operations::fault_of_place(error)))?;
        let names = input::no_names();
        let around = Around::new(&document, &names, &frozen.knowledge);
        let clip = input::field(input.clip.clone(), &around, "clip")?;
        let at = input::field(input.at.clone(), &around, "at")?;
        let whose = input.whose(&document, clip, &around)?;
        let spot = document.own_picture(clip, at, &frozen.knowledge);
        let spot = spot.ok_or_else(|| out_of_range("at"))?;
        let object = input.object(&document, (clip, whose, &spot), &around)?;
        let edge = input.edge.map(|own| input::field(own, &around, "edge"));
        // Одни лишние точки предмета не называют, а слишком многих не удержать сети.
        let hint = hint_of(&object).ok_or_else(|| out_of_range("points"))?;
        let cutting = &asking.settings.objects.cutting;
        let errand = PickErrand {
            clip,
            place,
            at,
            whose,
            still: Still::of(&frozen.document, (spot.source, spot.moment), "clip")?,
            object,
            edge: edge.transpose()?,
            hint,
            step: input.step,
            network: cutting.networks(asking.models)[0].clone(),
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Картинка под точками и место для маски. Кадр, на котором показывают, закрасили кистью — точки его уже не меняют.
    fn inputs(&self, errand: &PickErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let source = errand.still.source();
        let picture = Footage::input(document, source);
        let seen = document.seen_from(errand.place, knowledge).ok();
        let here = seen.and_then(|seen| {
            let clip = seen.clip(errand.clip)?;
            let whose = match errand.whose {
                ShownFor::New(owner) => {
                    clip.masks_of(owner)?;
                    false
                }
                ShownFor::Known(mask) => clip.mask(mask)?.object()?.is_shown_frame_fixed(),
            };
            let spot = seen.own_picture(errand.clip, errand.at, knowledge)?;
            let told = format!("{spot:?} {whose:?}");
            Some(("shown".to_owned(), print_of(&told)))
        });
        Inputs::of(picture.into_iter().chain(here)).with_files(document.media_source(source))
    }

    /// Прежний показ: пока смотрели, точку могли добавить и рукой. Закрашенные кадры и край не заменяют, и правке их найденное не мешает.
    fn replaces(
        &self,
        errand: &PickErrand,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Vec<Replaced> {
        let ShownFor::Known(mask) = errand.whose else {
            return Vec::new();
        };
        let seen = document.seen_from(errand.place, knowledge).ok();
        let own = seen.as_ref().and_then(|seen| seen.clip(errand.clip));
        let own = own.and_then(|clip| clip.mask(mask)?.object());
        let shown = own.map(|own| {
            // Ломается здесь, когда у предмета появится новое поле: решать о нём надо самим.
            let MaskObject {
                shown_at,
                frame,
                clues,
                reading,
                edge,
                fixes: _,
            } = own;
            let edge = errand.edge.map(|_| edge);
            format!("{shown_at:?} {frame:?} {clues:?} {reading:?} {edge:?}")
        });
        vec![Replaced::of("object", &shown)]
    }

    fn make(&self, errand: &PickErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        // Точки ставили на том ролике, который видели.
        let file = errand.still.film().witnessed_as_known()?;
        let mut eye = (underway.tools().objects.means.eye)(underway)?;
        let question = (errand.hint, &errand.network);
        let answer = errand.still.things(eye.as_mut(), question, underway)?;
        let picked = Picked::of(&answer, errand.step).ok_or_else(nothing_here)?;
        file.is_same()?;
        let (clip, whose, edge) = (errand.clip, errand.whose, errand.edge);
        let mut object = errand.object.clone();
        // У одной точки прочтений несколько, и взято это. Поправка прежнего выбора не меняет.
        object.reading = picked.reading.or(object.reading);
        let told = Arc::new(Mutex::new(picked.told()));
        let own = Arc::clone(&told);
        Ok(Made::edit(Edit {
            place: errand.place,
            while_in_hand: WhileInHand::Waits,
            completes: None,
            told: Box::new(move |_| {
                let told = told.lock().unwrap_or_else(PoisonError::into_inner);
                told.clone()
            }),
            last_look: Box::new(move || file.is_same()),
            commands: Box::new(move |batch| {
                let shown = batch.document()?.clip(clip).ok_or_else(left)?;
                let edit = whose.edit(shown, object.clone(), edge).ok_or_else(left)?;
                let change = batch.take(EditorCommand::EditClipMask { clip, edit })?;
                let mask = match (whose, change) {
                    (ShownFor::Known(mask), _) => mask,
                    (ShownFor::New(_), DocumentChange::MaskAdded { mask, .. }) => *mask,
                    _ => return Err(left().into()),
                };
                let mut told = own.lock().unwrap_or_else(PoisonError::into_inner);
                told.insert("mask".to_owned(), json!(mask.name()));
                Ok(())
            }),
        }))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::super::trials::pick()
    }
}

/// Под точками и в рамке вырезать нечего.
fn nothing_here() -> Refusal {
    Refusal::new(RefusalCode::NotFound).because(reasons::MASKS_NOTHING_HERE)
}

fn not_found(reason: &'static str, field: &str) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotFound).because(reason);
    refusal.in_field(field)
}

impl PickInput {
    /// Кому достанется показанное.
    fn whose(
        &self,
        document: &Project,
        clip: ClipId,
        around: &Around<'_>,
    ) -> Result<ShownFor, Refusal> {
        let shown = document.clip(clip);
        let shown = shown.ok_or_else(|| not_found(CLIP_NOT_FOUND, "clip"))?;
        let Some(mask) = &self.mask else {
            let owner = self.owner.clone();
            let owner = owner.map(|own| input::field(own, around, "owner"));
            let owner = owner.transpose()?.unwrap_or(MaskOwner::Clip);
            // Своего места для маски нет только у эффекта, которого на клипе нет.
            let has_place = shown.masks_of(owner).is_some();
            return if has_place {
                Ok(ShownFor::New(owner))
            } else {
                Err(not_found(EFFECT_NOT_FOUND, "owner"))
            };
        };
        if self.owner.is_some() {
            return Err(out_of_range("owner"));
        }
        if self.around.is_some() {
            return Err(out_of_range("around"));
        }
        let mask = input::field(mask.clone(), around, "mask")?;
        let known = shown.mask(mask);
        known.ok_or_else(|| not_found(MASK_NOT_FOUND, "mask"))?;
        Ok(ShownFor::Known(mask))
    }

    /// Предмет, каким он встанет в документ, если сеть его увидит.
    fn object(
        &self,
        document: &Project,
        (clip, whose, spot): (ClipId, ShownFor, &PictureSpot),
        around: &Around<'_>,
    ) -> Result<MaskObject, Refusal> {
        let clues = self.points.iter().map(|own| {
            let at = input::field(own.at, around, "points")?;
            let side = input::field(own.side.clone(), around, "points")?;
            clue_at(spot, at, side).ok_or_else(|| nothing_here().in_field("points"))
        });
        let mut clues = clues.collect::<Result<Vec<_>, Refusal>>()?;
        let object = match whose {
            ShownFor::New(_) => {
                let frame = self.around.as_ref().map(|own| {
                    let from = input::field(own.from, around, "around")?;
                    let to = input::field(own.to, around, "around")?;
                    frame_between(spot, from, to).ok_or_else(|| nothing_here().in_field("around"))
                });
                // Сначала предмет, потом лишнее: в таком порядке их держит и файл проекта.
                clues.sort_by_key(|clue| clue.side == ClueSide::Extra);
                shown(spot, frame.transpose()?, clues)
            }
            ShownFor::Known(mask) => {
                let known = document.clip(clip).and_then(|clip| clip.mask(mask));
                let known = known.and_then(|mask| mask.object()).ok_or_else(|| {
                    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
                    refusal.because(MASK_SHAPE_WRONG).in_field("mask")
                })?;
                if clues.is_empty() {
                    return Err(out_of_range("points"));
                }
                let rate = document.settings().frame_rate();
                refined(known, (spot, rate), clues).map_err(|why| not_refined(why, known))?
            }
        };
        Ok(object)
    }
}

fn not_refined(why: NotRefined, known: &MaskObject) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
    match why {
        NotRefined::OtherFrame => {
            let refusal = refusal.because(reasons::MASKS_OTHER_FRAME).in_field("at");
            refusal.with("shown_at", json!(SourceMoment::write(&known.shown_at)))
        }
        NotRefined::FixedByHand => refusal
            .because(reasons::MASKS_FIXED_BY_HAND)
            .in_field("mask"),
    }
}

/// Один предмет из тех, на которые похоже показанное.
struct Picked {
    reading: Option<u8>,
    /// Левый, верхний, правый и нижний край в долях картинки.
    sides: Option<[f32; 4]>,
    /// Который он по величине, с единицы, и сколько их всего.
    place: (usize, usize),
}

impl Picked {
    fn of(answer: &Answer, step: i32) -> Option<Self> {
        let last = answer.found.len().checked_sub(1)?;
        let step = isize::try_from(step).unwrap_or(isize::MAX);
        let at = answer.likely.saturating_add_signed(step).min(last);
        let found = &answer.found[at];
        Some(Self {
            reading: found.reading.map(|reading| reading.number()),
            sides: tidied(&found.silhouette).bounds(),
            place: (at + 1, last + 1),
        })
    }

    fn told(&self) -> Map<String, Value> {
        let (number, count) = self.place;
        let told = json!({ "sides": self.sides, "number": number, "of": count });
        told.as_object().cloned().unwrap_or_default()
    }
}
