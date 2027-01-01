//! Задание помощнику, который пишет ролик. Отвечает он словами [`crate::helper_channel`].
//!
//! Редактор пишет задание первой строкой stdin и держит канал открытым. Закрытый канал значит
//! «отмена»: так помощник узнаёт и о кнопке Cancel, и о том, что редактора больше нет. Дописав ролик, помощник спрашивает
//! [`ReadyToPlace`](crate::helper_channel::HelperMessage::ReadyToPlace) и ставит файл на место только после строки
//! [`PLACE_WORD`]: так право на файл редактор сверяет перед самым переездом. Слова он ждёт не дольше названного в задании:
//! редактор, который жив, но молчит, не оставляет процесс с черновиком навсегда.
use super::queue::ExportSnapshot;
use super::request::ExportFormat;
use crate::model::project::Project;
use crate::project_file::{self, ProjectRecord};
use crate::{
    cutouts::CutoutRecipe,
    shelves::{FootageLooks, Shelves},
    smooth_frames::SmoothRecipe,
    sound_graphs::SoundChoices,
};
use media_engine::{
    denoise::NoiseLook, detail::DetailLook, export::Publishing, films::FilmStyle,
    reshape::SpareSpace,
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

/// Ключ запуска программы в роли помощника.
pub const HELPER_FLAG: &str = "--export-helper";
/// Строка, которой редактор отвечает: ставь файл на место.
pub(super) const PLACE_WORD: &str = "place";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ExportTask {
    /// Монтаж в формате файла проекта: помощник читает его тем же кодом, что и сохранённый проект.
    pub(super) project: String,
    pub(super) output: PathBuf,
    /// На каких условиях файл встаёт на своё место: решать это будет помощник, в самом конце.
    pub(super) publishing: Publishing,
    pub(super) start_ticks: i64,
    pub(super) end_ticks: i64,
    pub(super) width: u32,
    pub(super) height: u32,
    /// Обрезать лишнее, а не добавлять полосы, если пропорции файла другие.
    pub(super) crops: bool,
    pub(super) frame_rate_numerator: u32,
    pub(super) frame_rate_denominator: u32,
    pub(super) format: ExportFormat,
    pub(super) video_bit_rate: u64,
    /// `None` — файл без звука.
    pub(super) audio_bit_rate: Option<u32>,
    /// Чем писать кадры, которых монтажу не хватает впрок.
    pub(super) prepared: FilmStyle,
    /// Чем вырезать предметы: с другим рецептом нашлись бы не те маски, что в окне.
    pub(super) recipe: CutoutRecipe,
    /// Как рисовать плавные кадры.
    pub(super) smooth: SmoothRecipe,
    /// Как чистить шум.
    pub(super) noise: NoiseLook,
    /// Как прибавлять детали.
    pub(super) detail: DetailLook,
    /// Как считать инструменты и обработку звука.
    pub(super) sound: SoundChoices,
    /// Папка с физикой, закреплённой за проектом.
    pub(super) kept_physics: Option<PathBuf>,
    /// Сколько, дописав ролик, ждать слова редактора о переезде. Столько же, сколько редактор ждёт молчащего помощника.
    pub(super) word_wait: Duration,
}

impl ExportTask {
    pub(super) fn new(snapshot: &ExportSnapshot, word_wait: Duration) -> Result<Self, String> {
        let request = snapshot.request();
        let project = project_file::encode(ProjectRecord::excerpt(snapshot.project()))
            .map_err(|error| format!("The project cannot be handed over: {error:?}"))?;
        let rate = request.frame_rate.ratio();
        let rate_part = |value: u64| u32::try_from(value).map_err(|error| error.to_string());
        Ok(Self {
            project: String::from_utf8(project).map_err(|error| error.to_string())?,
            output: request.output.clone(),
            publishing: request.publishing,
            start_ticks: request.range.start().ticks(),
            end_ticks: request.range.end().ticks(),
            width: request.frame_size.width(),
            height: request.frame_size.height(),
            crops: request.spare == SpareSpace::Crop,
            frame_rate_numerator: rate_part(rate.numerator())?,
            frame_rate_denominator: rate_part(rate.denominator())?,
            format: request.format,
            video_bit_rate: request.video_bit_rate(),
            audio_bit_rate: request.audio_bit_rate(),
            prepared: snapshot.prepared(),
            recipe: snapshot.recipe().clone(),
            kept_physics: snapshot.kept_physics().map(Into::into),
            smooth: snapshot.smooth(),
            noise: snapshot.noise(),
            detail: snapshot.detail(),
            sound: snapshot.sound(),
            word_wait,
        })
    }

    /// Те же полки, что были у окна в момент заказа.
    pub(super) fn shelves(&self) -> Shelves {
        let looks = FootageLooks {
            noise: self.noise,
            detail: self.detail,
            smooth: self.smooth,
        };
        Shelves::of_task(looks, self.recipe.clone(), self.kept_physics.clone())
    }

    pub(super) fn montage(&self) -> Result<Project, String> {
        project_file::decode(self.project.as_bytes())
            .map_err(|error| format!("The project cannot be read: {error:?}"))
    }
}
