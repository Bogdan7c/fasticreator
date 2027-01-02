//! `tracking.object.track_again`: находит весь путь предмета заново, по тому видео, которое в файле теперь.
//!
//! Просят об этом, когда файл подменили другим под тем же именем: путь остался от прежнего видео, и всё, что за ним едет, едет мимо. Первая рамка прежняя, обводить предмет ещё раз
//! незачем. Стоит он в новом видео не там — рамку обводят заново обычным поиском.
//!
//! До сдачи в документе лежит прежний путь: маска на нём может закрывать лицо, и без неё его увидят. Новый ложится вместо него одной правкой, привязанное при этом никто не трогает.
use super::{
    claims::{Claim, Claims},
    footage::{Film, Footage, Part, Witnessed, out_of_range, print_of},
    known_paths::{OwnPath, Seeker},
    networks::{Called, NetworkInput},
    repair::{PATH, known_object, repairing},
    seeking::Seeking,
};
use crate::{
    editor::EditorCommand,
    engine::{
        media::MediaPath,
        object_tracking::{Sought, order_for},
        ports::input,
    },
    model::{
        ids::ObjectId,
        knowledge::Knowledge,
        project::{Place, Project, TrackingEdit},
        time::TimeSpan,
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
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::sync::Arc;

pub const TRACK_AGAIN: &str = "tracking.object.track_again";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackAgainInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
    object: Ref<ObjectId>,
    /// Какую часть файла смотреть; кадр с первой рамкой лежит внутри. Не названа — ту же, где предмет искали прежде, и не дальше конца нового видео.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    within: Option<Part>,
    /// Нейросеть в помощь. Не названа — как просил человек в настройках.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    network: Option<NetworkInput>,
}

impl TrackAgainInput {
    /// Та же просьба от своего кода.
    pub fn of(variant: VariantId, object: ObjectId) -> Self {
        Self {
            variant: Some(variant),
            object: Ref::write(&object),
            within: None,
            network: None,
        }
    }
}

pub struct TrackAgainErrand {
    object: ObjectId,
    sought: Sought,
    /// Часть файла назвал заказчик. Иначе её берут у прежнего пути и длины видео, и она меняется вместе с ними.
    is_part_named: bool,
    film: Film,
    profile: Option<color::Profile>,
    network: Option<Called>,
    /// Пока она жива, ни починку этого предмета, ни второй такой поиск не возьмут.
    claim: Arc<Claim>,
    variant: VariantId,
}

pub(super) struct TrackAgain {
    claims: Claims,
}

impl TrackAgain {
    /// `claims` — те же, что у починки: они затёрли бы путь друг друга.
    pub fn sharing(claims: &Claims) -> Self {
        Self {
            claims: claims.clone(),
        }
    }
}

impl Craft for TrackAgain {
    type Input = TrackAgainInput;
    type Errand = TrackAgainErrand;

    fn described(&self) -> Described {
        Described {
            id: TRACK_AGAIN,
            summary: "Находит весь путь отслеженного предмета заново, от первой рамки и по тому видео, которое в файле теперь: файл подменили, и прежний путь \
                      найден не по нему. Пока ищут, в проекте лежит прежний. Что уже нашлось, говорит tracking.path.",
            doing: "Tracking again in the new video",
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
                reasons::TRACKING_FRAME_GONE,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &TrackAgainInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: TrackAgainInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<TrackAgainErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let object = input::field(input.object, &around, "object")?;
        let known = known_object(&frozen.document, object)?;
        let drawn_at = known.drawn_at();
        let footage = Footage::of(&frozen.document, known.source(), "object")?;
        let is_part_named = input.within.is_some();
        let span = match input.within {
            Some(part) => footage.part((Some(part), "within"), (drawn_at, "within"), &around)?,
            None => footage.same_part(known).ok_or_else(|| frame_gone(object))?,
        };
        let network = Called::of(
            input.network,
            &asking.settings.objects.searching,
            asking.models,
        )?;
        let sought = Sought {
            source: known.source(),
            drawn_at,
            outline: *known.outline(),
            span,
        };
        if !sought.outline.is_sound() {
            return Err(out_of_range("object"));
        }
        // Последним: просьбе, которую не приняли, предмет ни к чему.
        let claim = self.claims.take((frozen.project, frozen.variant, object));
        let errand = TrackAgainErrand {
            object,
            sought,
            is_part_named,
            claim: claim.map_err(repairing)?,
            variant: frozen.variant,
            film: footage.film,
            profile: footage.profile,
            network,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Вход — что решили искать.
    fn inputs(&self, errand: &TrackAgainErrand, document: &Project, _: &Knowledge) -> Inputs {
        let source = errand.sought.source;
        let sought = errand.sought_by(document);
        let sought = sought.map(|own| ("sought".to_owned(), print_of(&own)));
        let own = Footage::input(document, source).into_iter();
        Inputs::of(own.chain(sought)).with_files(document.media_source(source))
    }

    /// Весь прежний путь: поправили рукой хоть один его кадр, и рукой поставленное важнее найденного.
    fn replaces(
        &self,
        errand: &TrackAgainErrand,
        document: &Project,
        _: &Knowledge,
    ) -> Vec<Replaced> {
        let path = document.replaced_whole(errand.object);
        let path = path.map(|own| Replaced::of(PATH, &own));
        path.into_iter().collect()
    }

    fn make(&self, errand: &TrackAgainErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        errand.claim.begin(underway.job(), underway.stop_flag());
        let made = errand.seek(underway);
        if made.is_err() {
            errand.claim.release();
        }
        made
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::trials::track_again()
    }
}

/// Видео стало короче, и кадра, на котором предмет обвели, в нём нет: искать не от чего.
fn frame_gone(object: ObjectId) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
    let refusal = refusal.because(reasons::TRACKING_FRAME_GONE);
    refusal.with("object", object.name()).in_field("object")
}

impl TrackAgainErrand {
    /// Что искали бы, попроси об этом же сейчас: первая рамка, её кадр и часть файла. Другое — найденное по прежнему предмету не подходит.
    fn sought_by(&self, document: &Project) -> Option<String> {
        let known = document.tracked_objects().get(self.object)?;
        let part = (!self.is_part_named).then(|| {
            let footage = Footage::of(document, known.source(), "object").ok()?;
            footage.same_part(known)
        });
        Some(format!("{:?}", (known.drawn_at(), known.outline(), part)))
    }

    /// Что искать в том, что лежит в файле на самом деле. Документ обещает не меньше материала, чем берут клипы, а видео могло стать и короче.
    fn sought_in_file(&self, underway: &Underway<'_>) -> Result<Sought, Refusal> {
        let media = self.sought.source.name();
        let path = MediaPath::new(&self.film.file.to_string_lossy()).map_err(|_| {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::MEDIA_FILE_MISSING);
            refusal.with("media", media.clone())
        })?;
        let read = (underway.tools().examine)(&path, underway.steps());
        let read = read.map_err(|error| input::engine_failed(&error).with("media", media))?;
        let length = read.report.duration();
        let span = self.sought.span;
        if self.sought.drawn_at >= length {
            return Err(frame_gone(self.object));
        }
        Ok(Sought {
            span: TimeSpan::new(span.start(), span.end().min(length)),
            ..self.sought
        })
    }

    fn seek(&self, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        // Ищут здесь нарочно в том видео, какое лежит в файле: рамка — от прежнего. Сменится ещё раз — поищут снова.
        let file = self.film.witnessed();
        // Раньше сетей: видео, в котором искать не от чего, узнают сразу.
        let sought = self.sought_in_file(underway)?;
        let called = self.network.as_ref();
        let recognition = called.map(|own| own.recognition(tools)).transpose()?;
        let order = order_for(
            &sought,
            self.film.file.clone(),
            self.profile,
            recognition.flatten(),
        );
        let own_path = tools.objects.memory.paths.begin(Seeker {
            job: underway.job(),
            variant: self.variant,
            project: underway.project(),
        });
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

    fn edit(&self, own_path: OwnPath, file: Witnessed) -> Edit {
        let object = self.object;
        let claim = Arc::clone(&self.claim);
        Edit {
            // Путь у предмета один на все монтажи ветки.
            place: Place::MAIN,
            while_in_hand: WhileInHand::Waits,
            completes: None,
            told: Box::new(move |_| Map::from_iter([("object".to_owned(), json!(object.name()))])),
            // Найденное ждёт руки, а файл тем временем могли подменить ещё раз.
            last_look: Box::new(move || file.is_same()),
            commands: Box::new(move |batch| {
                let path = own_path.path().ok_or_else(left)?;
                let retrack = TrackingEdit::Retrack { object, path };
                batch.take(EditorCommand::EditTracking(retrack))?;
                claim.release();
                Ok(())
            }),
        }
    }
}
