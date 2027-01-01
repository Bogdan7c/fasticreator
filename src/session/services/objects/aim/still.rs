//! Кадр файла, на который смотрят по просьбе, и вопросы о нём.
use super::{
    super::footage::{Footage, Witnessed},
    eye::SpotEye,
};
use crate::{
    engine::{ports::input, to_media_time},
    model::{ids::MediaId, project::Project, time::Time},
    session::{
        services::models::absent,
        works::underway::{Underway, left},
    },
};
use kernel::reasons;
use media_engine::{
    cutouts::{Answer, Hint, SceneOrder},
    error::EngineError,
    faces::{Face, FaceOrder},
    facets::{FacetOrder, Facets},
};
use model_store::{Model, Presence};
use operations::wire::ids::Numbered as _;
use protocol::Refusal;
use std::path::{Path, PathBuf};

/// Где этот кадр лежит и каким цветом снят.
pub(in super::super) struct Still {
    source: MediaId,
    file: PathBuf,
    profile: Option<color::Profile>,
    /// Время файла.
    at: Time,
}

impl Still {
    /// `field` — где в просьбе этот кадр назвали.
    pub fn of(
        document: &Project,
        (source, at): (MediaId, Time),
        field: &str,
    ) -> Result<Self, Refusal> {
        let footage = Footage::of(document, source, field)?;
        Ok(Self {
            source,
            file: footage.file,
            profile: footage.profile,
            at,
        })
    }

    pub const fn source(&self) -> MediaId {
        self.source
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Каким файл был до того, как на него посмотрели.
    pub fn witnessed(&self) -> Witnessed {
        Witnessed::before(&self.file, self.source)
    }

    /// Самые уверенные первыми. Сеть для лиц лежит в самой программе.
    pub fn faces(
        &self,
        eye: &mut dyn SpotEye,
        least_sure: f32,
        underway: &Underway<'_>,
    ) -> Result<Vec<Face>, Refusal> {
        let order = FaceOrder {
            file: self.file.clone(),
            profile: self.profile,
            at: to_media_time(self.at),
            least_sure,
        };
        let faces = eye.faces(&order, &|_| is_wanted(underway));
        faces.map_err(|error| self.failed(&error))
    }

    /// На что похоже показанное, от маленького к большому. `model` держит предмет.
    pub fn things(
        &self,
        eye: &mut dyn SpotEye,
        (hint, model): (Hint, &Model),
        underway: &Underway<'_>,
    ) -> Result<Answer, Refusal> {
        let tools = underway.tools();
        if tools.models.look_at(model) != Presence::Ready {
            let reason = reasons::MASKS_MODEL_ABSENT;
            return Err(absent(reason, [model], tools.models.known()));
        }
        let order = SceneOrder {
            file: self.file.clone(),
            profile: self.profile,
            at: to_media_time(self.at),
            follower: tools.models.known().folder(model),
        };
        let answer = eye.things(&order, hint, &|share| reports(share, underway));
        answer.map_err(|error| self.failed(&error))
    }

    /// Ровные места возле точки `at`. `cutout` отделяет вещь от такой же ровной рядом; нет её на диске — поверхности видны и так.
    pub fn surfaces(
        &self,
        eye: &mut dyn SpotEye,
        at: [f64; 2],
        (relief, cutout): (&Model, &Model),
        underway: &Underway<'_>,
    ) -> Result<Facets, Refusal> {
        let tools = underway.tools();
        if tools.models.look_at(relief) != Presence::Ready {
            let reason = reasons::TRACKING_SURFACES_ABSENT;
            return Err(absent(reason, [relief], tools.models.known()));
        }
        let has_cutout = tools.models.look_at(cutout) == Presence::Ready;
        let order = FacetOrder {
            file: self.file.clone(),
            profile: self.profile,
            at: to_media_time(self.at),
            relief: tools.models.known().folder(relief),
            cutout: has_cutout.then(|| tools.models.known().folder(cutout)),
        };
        let facets = eye.surfaces(&order, at, &|share| reports(share, underway));
        facets.map_err(|error| self.failed(&error))
    }

    fn failed(&self, error: &EngineError) -> Refusal {
        if *error == EngineError::Cancelled {
            return left();
        }
        eprintln!("На кадр не посмотреть: {error}");
        input::engine_failed(error).with("media", self.source.name())
    }
}

fn reports(share: f32, underway: &Underway<'_>) -> bool {
    underway.report_in_loop(share);
    is_wanted(underway)
}

fn is_wanted(underway: &Underway<'_>) -> bool {
    underway.step();
    !underway.should_stop()
}
