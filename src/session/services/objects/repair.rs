//! `tracking.object.repair`: ищет заново плохой кусок пути предмета, который в проекте уже есть.
//!
//! Говорят о файле, а не о монтаже: кадр, рамка на нём и часть файла, которую видно. Какой именно кусок пересчитать, решает документ
//! ([`Project::track_repair`]): сомнительное место чинится само по себе, а уверенное, но неверное — до конца пути или до кадра, который человек уже проверил.
//!
//! Найденное вшивают в тот путь, какой есть в документе в миг сдачи. Поэтому правки пути в стороне починке не мешают, а стал другим хоть один кадр самого куска — рукой
//! поставленное важнее найденного, и работа кончается `outdated`.
use super::{
    claims::{Claim, Claims},
    footage::{Film, Footage, Part, Witnessed, out_of_range, print_of},
    known_paths::{OwnPath, Repaired, Seeker},
    networks::{Called, NetworkInput},
    seeking::Seeking,
};
use crate::{
    editor::EditorCommand,
    engine::{
        object_tracking::{Sought, order_for},
        ports::input,
    },
    model::{
        ids::ObjectId,
        knowledge::Knowledge,
        project::{Place, Project, RepairSpot, TrackRepair, TrackingEdit},
        tracking::TrackedObject,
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
use media_engine::error::EngineError;
use operations::{
    reasons::{MEDIA_HAS_NO_PICTURE, TRACKED_OBJECT_NOT_FOUND, VALUE_OUT_OF_RANGE},
    wire::{
        Around, Wire as _,
        ids::{Numbered as _, Ref},
        time::SourceMoment,
        tracking::ObjectPose,
    },
};
use protocol::{ActsOn, HistoryEffect, JobId, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::sync::Arc;

pub const REPAIR: &str = "tracking.object.repair";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepairInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
    object: Ref<ObjectId>,
    /// Кадр файла, с которого ищут заново.
    at: SourceMoment,
    /// Где предмет на этом кадре на самом деле: относительно первой рамки, теми же числами, что и точки пути. Не названо — там, где путь его и держит.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pose: Option<ObjectPose>,
    /// Какую часть файла видно на монтаже: за краем пути ищут только в ней. Не названа — весь файл.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    within: Option<Part>,
    /// Нейросеть в помощь. Не названа — как просил человек в настройках.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    network: Option<NetworkInput>,
}

impl RepairInput {
    /// Та же просьба от своего кода.
    pub fn of(variant: VariantId, spot: &RepairSpot) -> Self {
        Self {
            variant: Some(variant),
            object: Ref::write(&spot.object),
            at: SourceMoment::write(&spot.drawn_at),
            pose: spot.moved.as_ref().map(ObjectPose::write),
            within: Some(Part::write(spot.watched)),
            network: None,
        }
    }
}

pub struct RepairErrand {
    spot: RepairSpot,
    repair: TrackRepair,
    film: Film,
    profile: Option<color::Profile>,
    network: Option<Called>,
    /// Пока она жива, другую починку этого предмета не возьмут.
    claim: Arc<Claim>,
    variant: VariantId,
}

/// Предмет, о котором просят.
pub(super) fn known_object(
    document: &Project,
    object: ObjectId,
) -> Result<&TrackedObject, Refusal> {
    let known = document.tracked_objects().get(object);
    known.map(AsRef::as_ref).ok_or_else(|| {
        let refusal = Refusal::new(RefusalCode::NotFound);
        let refusal = refusal.because(TRACKED_OBJECT_NOT_FOUND);
        refusal.with("object", object.name()).in_field("object")
    })
}

/// Путь этого предмета уже ищет заново другая работа; номер известен, если она началась.
pub(super) fn repairing(busy: Option<JobId>) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Busy).because(reasons::TRACKING_REPAIRING);
    match busy {
        Some(job) => refusal.with("job", job.0),
        None => refusal,
    }
}

/// Так в отказе зовётся путь предмета, который заменили бы: `job.target_changed`.
pub(super) const PATH: &str = "path";

pub(super) struct Repair {
    claims: Claims,
}

impl Repair {
    /// `claims` — общие у всех, кто меняет путь известного предмета.
    pub fn sharing(claims: &Claims) -> Self {
        Self {
            claims: claims.clone(),
        }
    }
}

impl Craft for Repair {
    type Input = RepairInput;
    type Errand = RepairErrand;

    fn described(&self) -> Described {
        Described {
            id: REPAIR,
            summary: "Ищет заново плохой кусок пути отслеженного предмета, с указанного кадра и от поправленной рамки. Остальной путь не трогает, привязанное к \
                      предмету не прыгает. Что уже нашлось, говорит tracking.path.",
            doing: "Tracking a part again",
            occupation: Occupation::Networks,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                TRACKED_OBJECT_NOT_FOUND,
                MEDIA_HAS_NO_PICTURE,
                VALUE_OUT_OF_RANGE,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_UNREADABLE,
                reasons::MEDIA_FILE_CHANGED,
                reasons::MODEL_UNKNOWN,
                reasons::TRACKING_MODEL_ABSENT,
                reasons::TRACKING_REPAIRING,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &RepairInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: RepairInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<RepairErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let object = input::field(input.object, &around, "object")?;
        let known = known_object(&frozen.document, object)?;
        let drawn_at = input::field(input.at, &around, "at")?;
        let moved = input.pose;
        let moved = moved.map(|pose| input::field(pose, &around, "pose"));
        let moved = moved.transpose()?;
        let footage = Footage::of(&frozen.document, known.source(), "object")?;
        let watched = footage.part((input.within, "within"), (drawn_at, "at"), &around)?;
        let spot = RepairSpot {
            object,
            drawn_at,
            watched,
            moved,
        };
        let repair = frozen.document.track_repair(&spot);
        let repair = repair.ok_or_else(|| out_of_range("pose"))?;
        let network = Called::of(
            input.network,
            &asking.settings.objects.searching,
            asking.models,
        )?;
        // Последним: просьбе, которую не приняли, предмет ни к чему.
        let claim = self.claims.take((frozen.project, frozen.variant, object));
        let errand = RepairErrand {
            claim: claim.map_err(repairing)?,
            variant: frozen.variant,
            spot,
            repair,
            film: footage.film,
            profile: footage.profile,
            network,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Вход — не весь путь, а что по нему решили искать.
    fn inputs(&self, errand: &RepairErrand, document: &Project, _: &Knowledge) -> Inputs {
        let source = errand.repair.source;
        let repair = document.track_repair(&errand.spot);
        let repair = repair.map(|own| ("repair".to_owned(), print_of(&format!("{own:?}"))));
        let own = Footage::input(document, source).into_iter();
        Inputs::of(own.chain(repair)).with_files(document.media_source(source))
    }

    /// Каждый кадр, который найденное заменит.
    fn replaces(&self, errand: &RepairErrand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let path = document.replaced_by(&errand.repair);
        let path = path.map(|own| Replaced::of(PATH, &own));
        path.into_iter().collect()
    }

    fn make(&self, errand: &RepairErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        errand.claim.begin(underway.job(), underway.stop_flag());
        let made = errand.seek(underway);
        if made.is_err() {
            errand.claim.release();
        }
        made
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::trials::repair()
    }
}

impl RepairErrand {
    fn seek(&self, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let sought = Sought::from(&self.repair);
        // Раньше сетей: чужой ролик узнают сразу, а не через минуту загрузки.
        let file = self.film.witnessed_as_known()?;
        let called = self.network.as_ref();
        let recognition = called.map(|own| own.recognition(tools)).transpose()?;
        let order = order_for(
            &sought,
            self.film.file.clone(),
            self.profile,
            recognition.flatten(),
        );
        let paths = &tools.objects.memory.paths;
        let seeker = Seeker {
            job: underway.job(),
            variant: self.variant,
            project: underway.project(),
        };
        let own_path = paths.begin_repair(seeker, Repaired(self.repair.start));
        let seeking = Seeking {
            underway,
            path: &own_path,
            outline: sought.outline,
            source: sought.source,
            share: Default::default(),
        };
        (tools.objects.means.seek)(&order, &seeking)?;
        file.is_same()?;
        if own_path.path().is_none() {
            return Err(seeking.failed(&EngineError::NothingToTrack));
        }
        Ok(Made::edit(self.edit(own_path, file)))
    }

    /// Новый кусок входит в путь одной правкой. Найденное отпускают вместе с нею: пока человек ведёт рукой, итог ждёт, а починенное должно быть видно.
    fn edit(&self, own_path: OwnPath, file: Witnessed) -> Edit {
        let repair = self.repair;
        let claim = Arc::clone(&self.claim);
        let told = json!(repair.object.name());
        Edit {
            // Путь у предмета один на все монтажи ветки.
            place: Place::MAIN,
            while_in_hand: WhileInHand::Waits,
            completes: None,
            told: Box::new(move |_| Map::from_iter([("object".to_owned(), told.clone())])),
            // Найденное ждёт руки, а файл тем временем могли и подменить.
            last_look: Box::new(move || file.is_same()),
            commands: Box::new(move |batch| {
                let found = own_path.path().ok_or_else(left)?;
                let path = batch.document()?.repaired_path(&repair, &found);
                let path = path.ok_or_else(left)?;
                // Рамку, поставленную рукой, следующий поиск уже не затрёт.
                let checked = repair.is_placed.then(|| path.frame_from(repair.drawn_at));
                let mend = TrackingEdit::Mend {
                    object: repair.object,
                    path,
                    checked,
                };
                batch.take(EditorCommand::EditTracking(mend))?;
                // Не примут её — у следующей починки вход будет ещё прежний, и опоздать успеет она.
                claim.release();
                Ok(())
            }),
        }
    }
}
