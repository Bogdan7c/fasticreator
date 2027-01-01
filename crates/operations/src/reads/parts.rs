//! Вещи, которые живут на клипах и дорожках: эффекты, маски, движения, булавки, зоны, силы, переходы.
use super::library::MadeFrom;
use crate::wire::{
    Wire,
    amounts::ClipPoint,
    effects::{EffectName, FolderOrder, LutInput, lut_print},
    ids::Key,
    is_default,
    knobs::KnobValues,
    masks::{Contour, MaskObject, MaskSettings, MaskShape, MaskValues, all_values},
    motions::MotionKind,
    time::Length,
    tracking::Follow,
    tracks::{KnobTracks, tracks_of_numbers},
};
use document::model::{
    copies::{Copies, ZoneKnob, ZoneNumber},
    creative::{EffectFolder, EffectInstance, EffectKind, EffectStack, ShareScope},
    ids::ClipId,
    keyframe::KnobKeyframes,
    mask::{Mask, MaskOwner as ModelOwner, MaskParameter},
    motion::Motion,
    pins::{PinKnob, PinNumber, Pins},
    project::{Clip, Project},
    simulation::{ForceKnob, ForceNumber, Simulation},
    sound_nodes::known_effect,
};
use effect_catalog::KnobValues as ModelValues;
use property::Id;
use protocol::ObjectId;
use schemars::JsonSchema;
use serde::Serialize;

/// Какой это эффект и как стоят его ручки.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffectKindView {
    /// Эффект со своим описанием: из каталога программы или из проекта.
    Named {
        name: Key,
        /// Отпечаток кода: у двух изданий одного эффекта он разный.
        print: String,
        /// Такой же ли эффект есть у самой программы.
        is_built_in: bool,
    },
    Lut {
        /// Отпечаток таблицы: по нему её числа отдаёт `lut.get`.
        print: String,
        #[schemars(extend("x-content" = true))]
        name: String,
        input: LutInput,
    },
    /// Эффекта в этой программе нет: он хранится, но не рисуется.
    Unknown {
        #[schemars(extend("x-content" = true))]
        provider: String,
        #[schemars(extend("x-content" = true))]
        name: String,
        /// Везёт ли проект его код: тогда код отдаёт `effect.code`.
        has_code: bool,
    },
}

impl EffectKindView {
    pub(crate) fn of(kind: &EffectKind) -> Self {
        match kind {
            EffectKind::Catalog(settings) => {
                let effect = settings.effect();
                let own = known_effect(effect.id());
                Self::Named {
                    name: Key::write(&effect.id()),
                    print: effect.fingerprint().to_string(),
                    is_built_in: own.is_some_and(|own| own.fingerprint() == effect.fingerprint()),
                }
            }
            EffectKind::Lut(lut) => Self::Lut {
                print: lut_print(lut.table()),
                name: lut.table().name().to_owned(),
                input: LutInput::write(&lut.input()),
            },
            EffectKind::Unknown(effect) => Self::Unknown {
                provider: effect.provider_id.clone(),
                name: effect.kind_id.clone(),
                has_code: effect.copy.is_some(),
            },
        }
    }
}

/// Постоянные значения ручек эффекта: у каждой, что у него есть.
pub(crate) fn effect_values(kind: &EffectKind) -> KnobValues {
    match kind.settings() {
        Some(settings) => {
            let mut values = settings.values().clone();
            for knob in settings.effect().knobs() {
                let own = values.get(&knob.id()).cloned();
                values.insert(knob.id(), own.unwrap_or_else(|| knob.default()));
            }
            KnobValues::write(&values)
        }
        None => match kind {
            EffectKind::Unknown(effect) => KnobValues::write(&effect.values),
            EffectKind::Catalog(_) | EffectKind::Lut(_) => KnobValues::default(),
        },
    }
}

/// На какие клипы общая правка ложится сама.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShareScopeView {
    /// Только на те, что выбрал человек.
    Clips,
    /// На все клипы одного файла, в том числе на будущие.
    Source,
}

/// Правка, общая для нескольких клипов.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SharedView {
    pub shared: ObjectId,
    pub scope: ShareScopeView,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct EffectView {
    pub effect: ObjectId,
    /// Клип, дорожка или файл, на котором эффект лежит.
    pub owner: ObjectId,
    pub enabled: bool,
    pub kind: EffectKindView,
    /// Имя, которое дал человек.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub name: Option<EffectName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<ObjectId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared: Option<SharedView>,
    /// Сколько эффект шёл до начала клипа: правая половина разрезанного клипа продолжает его с того же места.
    pub head_start: Length,
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<ObjectId>,
}

impl EffectView {
    pub(crate) fn of(effect: &EffectInstance, owner: ObjectId) -> Self {
        Self {
            effect: ObjectId::Effect(effect.id().value()),
            owner,
            enabled: effect.enabled(),
            kind: EffectKindView::of(effect.kind()),
            name: Wire::write(&effect.name().cloned()),
            folder: effect
                .folder()
                .map(|folder| ObjectId::EffectFolder(folder.value())),
            shared: effect.shared().map(|shared| SharedView {
                shared: ObjectId::SharedEffect(shared.id.value()),
                scope: match shared.scope {
                    ShareScope::Clips => ShareScopeView::Clips,
                    ShareScope::Source => ShareScopeView::Source,
                },
            }),
            head_start: Length::write(&effect.head_start()),
            values: effect_values(effect.kind()),
            animation: KnobTracks::write(effect.keyframes()),
            masks: mask_names(effect.masks().masks()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct FolderView {
    pub folder: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: EffectName,
    pub enabled: bool,
    pub order: FolderOrder,
}

impl FolderView {
    pub(crate) fn of(folder: &EffectFolder) -> Self {
        let EffectFolder {
            id,
            name,
            enabled,
            order,
        } = folder;
        Self {
            folder: ObjectId::EffectFolder(id.value()),
            name: EffectName::write(name),
            enabled: *enabled,
            order: FolderOrder::write(order),
        }
    }
}

/// Стопка правок: эффекты по порядку действия и папки.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct StackView {
    pub order: Vec<ObjectId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<FolderView>,
}

impl StackView {
    pub(crate) fn of(stack: &EffectStack) -> Self {
        let order = stack.instances().iter();
        Self {
            order: order
                .map(|effect| ObjectId::Effect(effect.id().value()))
                .collect(),
            folders: stack.folders().iter().map(FolderView::of).collect(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

pub(crate) fn mask_names(masks: &[Mask]) -> Vec<ObjectId> {
    let masks = masks.iter();
    masks
        .map(|mask| ObjectId::Mask(mask.id().value()))
        .collect()
}

/// Чья это маска.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaskOwnerView {
    Clip,
    Silhouette,
    Effect(ObjectId),
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MaskView {
    pub mask: ObjectId,
    pub clip: ObjectId,
    pub owner: MaskOwnerView,
    pub shape: MaskShape,
    pub settings: MaskSettings,
    pub values: MaskValues,
    #[serde(skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub contour: Contour,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    /// Формы контура на ключах, по их порядку.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub poses: Vec<Contour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<MaskObject>,
    /// По какому видео найден путь, за которым она едет, или на каком показали то, что она вырезает. Нет этого — от видео она не зависит.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub made_from: Option<MadeFrom>,
}

impl MaskView {
    pub(crate) fn of(project: &Project, clip: &Clip, (owner, mask): (ModelOwner, &Mask)) -> Self {
        let led_by = mask.follow().map(|follow| follow.object);
        let led_by = led_by.and_then(|object| project.tracked_objects().get(object));
        let made_from = project.cut_out_made_from(clip, mask);
        let made_from = made_from.or_else(|| led_by.map(|own| project.path_made_from(own)));
        Self {
            mask: ObjectId::Mask(mask.id().value()),
            clip: ObjectId::Clip(clip.id().value()),
            made_from: made_from.map(MadeFrom::from),
            owner: match owner {
                ModelOwner::Clip => MaskOwnerView::Clip,
                ModelOwner::Silhouette => MaskOwnerView::Silhouette,
                ModelOwner::Effect(effect) => {
                    MaskOwnerView::Effect(ObjectId::Effect(effect.value()))
                }
            },
            shape: MaskShape::write(&mask.shape()),
            settings: MaskSettings::write(&mask.settings()),
            values: all_values(mask.shape(), mask.values()),
            contour: Contour::write(mask.contour()),
            animation: tracks_of_numbers(mask.keyframes(), MaskParameter::key),
            poses: mask.poses().iter().map(Contour::write).collect(),
            follow: mask.follow().map(Follow::write),
            object: mask.object().map(MaskObject::write),
        }
    }
}

/// Одно движение клипа.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MotionView {
    pub motion: ObjectId,
    pub enabled: bool,
    pub kind: MotionKind,
    /// Сколько движение шло до начала клипа.
    pub begun: Length,
}

impl MotionView {
    pub(crate) fn of(motion: &Motion) -> Self {
        Self {
            motion: ObjectId::Motion(motion.id().value()),
            enabled: motion.is_on(),
            kind: MotionKind::write(motion.kind()),
            begun: Length::write(&motion.begun()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MarkPlace {
    /// Под каким числом её видит человек.
    pub label: u64,
    /// Место булавки на несогнутой картинке. У зоны и силы место — обычная ручка.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest: Option<ClipPoint>,
}

/// Вещь на клипе, у которой свои ручки: булавка, зона копий или сила частиц.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MarkView {
    pub object: ObjectId,
    pub clip: ObjectId,
    pub mark: MarkPlace,
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
}

/// Ручки, которые принадлежат этой вещи: остальные — самой части клипа или соседке.
fn own_knobs(
    values: &ModelValues,
    animation: &KnobKeyframes,
    is_own: impl Fn(Id) -> bool,
) -> (KnobValues, KnobTracks) {
    let values = values.iter().filter(|(knob, _)| is_own(**knob));
    let values: ModelValues = values.map(|(knob, value)| (*knob, value.clone())).collect();
    let mut animation = KnobTracks::write(animation);
    animation.0.retain(|name, _| name.id().is_some_and(&is_own));
    (KnobValues::write(&values), animation)
}

pub(crate) fn pin_view(clip: ClipId, pins: &Pins, pin: PinNumber) -> Option<MarkView> {
    let record = pins.records().find(|record| record.number == pin)?;
    let is_own = |knob| PinKnob::from_id(knob).and_then(PinKnob::pin) == Some(pin);
    let (values, animation) = own_knobs(pins.values(), pins.keyframes(), is_own);
    Some(MarkView {
        object: ObjectId::Pin {
            clip: clip.value(),
            pin: pin.value(),
        },
        clip: ObjectId::Clip(clip.value()),
        mark: MarkPlace {
            label: record.label,
            rest: Some(ClipPoint::write(&record.rest)),
        },
        values,
        animation,
    })
}

pub(crate) fn zone_view(clip: ClipId, copies: &Copies, zone: ZoneNumber) -> Option<MarkView> {
    let mut zones = copies.labelled_zones();
    let (_, label) = zones.find(|(own, _)| *own == zone)?;
    let is_own = |knob| ZoneKnob::from_id(knob).is_some_and(|(own, _)| own == zone);
    let (values, animation) = own_knobs(copies.values(), copies.keyframes(), is_own);
    Some(MarkView {
        object: ObjectId::Zone {
            clip: clip.value(),
            zone: zone.value(),
        },
        clip: ObjectId::Clip(clip.value()),
        mark: MarkPlace { label, rest: None },
        values,
        animation,
    })
}

pub(crate) fn force_view(
    clip: ClipId,
    particles: &Simulation,
    force: ForceNumber,
) -> Option<MarkView> {
    let mut forces = particles.labelled_forces();
    let (_, label) = forces.find(|(own, _)| *own == force)?;
    let is_own = |knob| ForceKnob::from_id(knob).is_some_and(|(own, _)| own == force);
    let (values, animation) = own_knobs(particles.values(), particles.keyframes(), is_own);
    Some(MarkView {
        object: ObjectId::Force {
            clip: clip.value(),
            force: force.value(),
        },
        clip: ObjectId::Clip(clip.value()),
        mark: MarkPlace { label, rest: None },
        values,
        animation,
    })
}

/// Владельцы стопок эффектов открытого монтажа и файлы: где искать эффект по номеру.
pub(crate) fn stacks(project: &Project) -> impl Iterator<Item = (ObjectId, &EffectStack)> {
    let tracks = project.tracks().iter();
    let clips = tracks.clone().flat_map(|track| track.clips());
    let clips = clips.map(|clip| (ObjectId::Clip(clip.id().value()), clip.effects()));
    let tracks = tracks.map(|track| (ObjectId::Track(track.id().value()), track.effects()));
    let media = project.media_sources().iter();
    let media = media.map(|media| (ObjectId::Media(media.id().value()), media.corrections()));
    clips.chain(tracks).chain(media)
}

/// Маска по номеру среди клипов открытого монтажа.
pub(crate) fn find_mask(project: &Project, number: u64) -> Option<MaskView> {
    let mut clips = project.tracks().iter().flat_map(|track| track.clips());
    clips.find_map(|clip| {
        let mut masks = clip.all_masks();
        let own = masks.find(|(_, mask)| mask.id().value() == number)?;
        Some(MaskView::of(project, clip, own))
    })
}
