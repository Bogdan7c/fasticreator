//! Чего просят у `export.video` и `export.retry`: одно видео или сразу несколько, и как из просьбы выходит задание помощнику.
use super::{
    super::input,
    consent::FileView,
    refusals::{not_here, not_startable},
};
use crate::{
    export::{
        ExportAudio, ExportCodec, ExportFormat, ExportJobId, ExportQuality, ExportRequest,
        ExportValidationError, NoSuchFormat,
    },
    model::{
        per_row::FilledRow,
        time::{Time, TimeRange},
    },
};
use kernel::reasons;
use media_engine::{
    export::{FolderMark, Publishing},
    reshape::SpareSpace,
};
use operations::wire::{
    Around, Wire,
    graphics::OutsideValues,
    ids::ClipRef,
    media::{FrameRate, FrameSize},
    time::Span,
};
use property::Id;
use protocol::{FormatId, Refusal, RefusalCode, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportInput {
    /// Полный путь к файлу. Контейнер узнают по имени: .mp4, .mov или .mkv.
    path: String,
    #[serde(default)]
    if_exists: IfExists,
    /// Заменить этот самый файл: `lies` из отказа `file.exists`. Лежит там уже другой — отказ придёт снова.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agreed: Option<FileView>,
    /// Строка таблицы, которую показывает это видео. Не названа — монтаж как есть.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    row: Option<Row>,
    /// Формат кадра проекта. Не назван — основной.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame: Option<FormatId>,
    /// Размер видео; стороны чётные. Не назван — размер кадра.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<FrameSize>,
    /// Ещё видео тем же заказом: другие строки таблицы, другие форматы. Всё, чего здесь нет, у них общее с первым. Начинаются либо все, либо
    /// ни одно, а останавливать можно и по одному.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    also: Vec<OneVideo>,
    #[serde(default = "main_variant")]
    pub(super) variant: VariantId,
    /// Отрезок главного монтажа. Не назван — весь.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<Span>,
    /// Кадров в секунду. Не названо — как в проекте.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame_rate: Option<FrameRate>,
    /// Не назван — первый, который кладут в этот контейнер.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    codec: Option<ExportCodec>,
    #[serde(default)]
    quality: ExportQuality,
    #[serde(default)]
    sound: ExportAudio,
    #[serde(default)]
    if_shape_differs: IfShapeDiffers,
    #[serde(default)]
    pub(super) if_client_leaves: IfClientLeaves,
}

/// Чем видео заказа отличается от соседей.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct OneVideo {
    /// Полный путь к файлу.
    pub path: String,
    #[serde(default)]
    if_exists: IfExists,
    /// Заменить этот самый файл: `lies` из отказа `file.exists`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agreed: Option<FileView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    row: Option<Row>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame: Option<FormatId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<FrameSize>,
}

/// Готовая строка таблицы: что поставить на графику.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Row {
    /// Графика, у которой вынесены ручки.
    clip: ClipRef,
    /// Значения этих ручек по именам — такие же, как у `graphic.place_rows`.
    values: OutsideValues,
}

/// Что делать, если такой файл уже есть.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum IfExists {
    #[default]
    Refuse,
    /// Заменить тот, что лежит там в миг просьбы. Появится на его месте другой — его не тронут.
    Replace,
}

/// Чем занять место, если пропорции видео другие, чем у кадра.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum IfShapeDiffers {
    /// Добавить полосы.
    #[default]
    Bars,
    /// Обрезать лишнее.
    Crop,
}

/// Что делать с работой, когда заказавшая её программа отключилась.
#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum IfClientLeaves {
    #[default]
    Stop,
    /// Дописать файл и без неё.
    Finish,
}

const fn main_variant() -> VariantId {
    VariantId(1)
}

/// Повторить прежний экспорт.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetryInput {
    /// Номер из `export.list`.
    export: u64,
    /// Заменить этот самый файл: `lies` из отказа `file.exists`. Прежнее согласие живо, пока на месте лежит тот же файл.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) agreed: Option<FileView>,
}

impl RetryInput {
    pub fn of(export: ExportJobId, agreed: Option<FileView>) -> Self {
        Self {
            export: export.number(),
            agreed,
        }
    }

    pub(super) const fn export(&self) -> ExportJobId {
        ExportJobId::numbered(self.export)
    }
}

/// Поле видео с этим номером в заказе: у первого имена свои, у остальных — внутри `also`.
fn field_of(place: usize, field: &str) -> String {
    match place.checked_sub(1) {
        None => field.to_owned(),
        Some(other) => format!("also[{other}].{field}"),
    }
}

/// Видео `sharing` делят свой файл с другим: в заказе или в списке. Называют все сразу, и имена, и чьи они: строки таблицы человек исправит за раз.
pub(super) fn same_file(sharing: &[usize], paths: &[String]) -> Refusal {
    let refusal = not_startable(ExportValidationError::AlreadyExporting);
    // Поле одно, и показывает оно на последнее из них: первое своё имя заняло честно.
    let refusal = match sharing.last() {
        Some(last) => in_video(*last, refusal),
        None => refusal,
    };
    let mut files: Vec<&str> = Vec::new();
    for place in sharing {
        let path = paths[*place].as_str();
        if !files.contains(&path) {
            files.push(path);
        }
    }
    let fields: Vec<String> = sharing.iter().map(|own| field_of(*own, "path")).collect();
    refusal.with("files", files).with("fields", fields)
}

/// Лежащие под этими именами файлы: заменят их, только если согласятся на каждый. Называют все занятые, и те, на которые согласие уже есть: подтверждают нынешний список целиком.
pub(super) fn with_taken(refusal: Refusal, taken: Vec<(String, FileView)>) -> Refusal {
    let (files, lies): (Vec<_>, Vec<_>) = taken.into_iter().unzip();
    refusal.with("files", files).with("lies", json!(lies))
}

/// Тот же отказ, но поле названо от начала входа.
pub(super) fn in_video(place: usize, mut refusal: Refusal) -> Refusal {
    if let Some(field) = refusal.field.take() {
        refusal.field = Some(field_of(place, &field).into());
    }
    refusal
}

impl ExportInput {
    /// Просьба окна: видео, собранные его формой. `agreed` — какой файл под этим именем человек согласился заменить. `None` в ответе — выводить нечего.
    pub fn of(
        requests: &[ExportRequest],
        variant: VariantId,
        agreed: impl Fn(&Path) -> Option<FileView>,
    ) -> Option<Self> {
        let mut videos = requests.iter().map(|request| OneVideo {
            path: request.output.to_string_lossy().into_owned(),
            if_exists: IfExists::Refuse,
            agreed: agreed(&request.output),
            row: request.row.as_ref().map(Row::of),
            // Имя формата короче предела, который ядро ставит именам.
            frame: request
                .frame
                .and_then(|frame| FormatId::new(frame.as_str()).ok()),
            size: Some(FrameSize::write(&request.frame_size)),
        });
        let first = videos.next()?;
        // Остальное у видео одной формы общее.
        let common = requests.first()?;
        Some(Self {
            path: first.path,
            if_exists: first.if_exists,
            agreed: first.agreed,
            row: first.row,
            frame: first.frame,
            size: first.size,
            also: videos.collect(),
            variant,
            range: Some(Span::write(&common.range)),
            frame_rate: Some(FrameRate::write(&common.frame_rate)),
            codec: Some(common.format.codec()),
            quality: common.quality,
            sound: common.audio,
            if_shape_differs: match common.spare {
                SpareSpace::Bars => IfShapeDiffers::Bars,
                SpareSpace::Crop => IfShapeDiffers::Crop,
            },
            if_client_leaves: IfClientLeaves::Stop,
        })
    }

    /// Все видео заказа по порядку.
    pub(super) fn videos(&self) -> Vec<OneVideo> {
        let first = OneVideo {
            path: self.path.clone(),
            if_exists: self.if_exists,
            agreed: self.agreed.clone(),
            row: self.row.clone(),
            frame: self.frame.clone(),
            size: self.size,
        };
        let also = self.also.iter().cloned();
        std::iter::once(first).chain(also).collect()
    }

    /// Задание помощнику. `output` — куда путь ведёт на самом деле.
    pub(super) fn request_of(
        &self,
        video: &OneVideo,
        output: &Path,
        around: &Around<'_>,
    ) -> Result<ExportRequest, Refusal> {
        let project = around.project;
        let publishing = Publishing {
            if_taken: match (video.if_exists, &video.agreed) {
                (IfExists::Replace, None) => {
                    FileView::consent(FileView::at(output).as_ref(), output)
                }
                // Назвали, на какой файл согласны, — решает это: на его месте мог оказаться другой.
                (_, agreed) => FileView::consent(agreed.as_ref(), output),
            },
            folder: Some(folder_of(output)?),
        };
        let format = ExportFormat::for_file(output, self.codec).map_err(|why| match why {
            NoSuchFormat::Container => not_here(reasons::EXPORT_WRONG_EXTENSION).in_field("path"),
            NoSuchFormat::Codec => not_here(reasons::EXPORT_CODEC).in_field("codec"),
        })?;
        let unknown_frame = || Refusal::new(RefusalCode::NotFound).in_field("frame");
        let frame = match &video.frame {
            Some(frame) => Some(Id::new(frame.as_str()).ok_or_else(unknown_frame)?),
            None => None,
        };
        let range = match &self.range {
            Some(range) => input::field(range.clone(), around, "range")?,
            None => TimeRange::new(Time::ZERO, project.content_duration())
                .map_err(|_| not_here(reasons::EXPORT_OUTSIDE))?,
        };
        let settings = project.settings();
        let frame_size = match (video.size, frame) {
            (Some(size), _) => input::field(size, around, "size")?,
            (None, None) => settings.material_frame(),
            (None, Some(frame)) => project
                .formats()
                .get(frame)
                .map(|format| format.size())
                .ok_or_else(unknown_frame)?,
        };
        let frame_rate = match &self.frame_rate {
            Some(rate) => input::field(rate.clone(), around, "frame_rate")?,
            None => settings.frame_rate(),
        };
        let row = video.row.as_ref().map(|row| row.read(around));
        Ok(ExportRequest {
            output: output.to_owned(),
            publishing,
            range,
            frame_size,
            frame_rate,
            format,
            quality: self.quality,
            audio: self.sound,
            spare: match self.if_shape_differs {
                IfShapeDiffers::Bars => SpareSpace::Bars,
                IfShapeDiffers::Crop => SpareSpace::Crop,
            },
            row: row.transpose()?,
            frame,
        })
    }
}

impl Row {
    fn of(row: &FilledRow) -> Self {
        Self {
            clip: ClipRef::write(&row.clip),
            values: OutsideValues::write(&row.values),
        }
    }

    fn read(&self, around: &Around<'_>) -> Result<FilledRow, Refusal> {
        Ok(FilledRow {
            clip: input::field(self.clip.clone(), around, "row.clip")?,
            values: input::field(self.values.clone(), around, "row.values")?,
        })
    }
}

/// Папка, в которую ядро разрешило писать, какой она была в миг просьбы. Пока видео ждёт своей очереди и пишется, на её месте
/// может оказаться другая.
pub(super) fn folder_of(output: &Path) -> Result<FolderMark, Refusal> {
    let folder = output.parent().unwrap_or(output);
    FolderMark::of(folder).map_err(|error| {
        let reason = match error.kind() {
            std::io::ErrorKind::NotFound => reasons::EXPORT_NO_FOLDER,
            _ => reasons::EXPORT_FOLDER_CHANGED,
        };
        not_here(reason).in_field("path")
    })
}
