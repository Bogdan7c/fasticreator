//! Черновик окна экспорта: что введено в поля и как из этого получается запрос.
//!
//! Поля хранят текст, потому что недописанное число — нормальное состояние формы.
use crate::export::{
    ExportAudio, ExportFormat, ExportQuality, ExportRequest, ExportValidationError,
};
use crate::model::project::Project;
use crate::model::settings::{AudioSettings, FrameRate, FrameSize, KeepEnds, ProjectSettings};
use crate::model::time::{Time, TimeRange};
use crate::widgets::number_field::parse_value;
use std::path::{Path, PathBuf};

/// Сводить умеем моно и стерео.
const MOST_CHANNELS: u16 = 2;

/// Поле времени в секундах. В тексте только тысячные, поэтому нетронутое поле отдаёт
/// точное время: иначе округление вынесло бы конец отрезка за конец монтажа.
#[derive(Debug, Clone, Default)]
pub(super) struct SecondsField {
    pub(super) text: String,
    exact: Time,
}

impl SecondsField {
    fn new(time: Time) -> Self {
        Self {
            text: format_seconds(time),
            exact: time,
        }
    }

    fn time(&self, label: &str) -> Result<Time, String> {
        if self.text == format_seconds(self.exact) {
            return Ok(self.exact);
        }
        let seconds = parse_value(&self.text)
            .ok_or_else(|| format!("{label} must be a number of seconds."))?;
        Time::try_from_secs_f64(seconds)
            .map_err(|_| format!("{label} is outside the project time range."))
    }
}

#[derive(Debug, Clone)]
pub(super) struct ExportDraft {
    pub(super) output: String,
    pub(super) start: SecondsField,
    pub(super) end: SecondsField,
    pub(super) width: String,
    pub(super) height: String,
    pub(super) frame_rate: FrameRate,
    pub(super) sample_rate: String,
    pub(super) channels: String,
    /// `None` — в форме не меняли.
    pub(super) keep_ends: Option<KeepEnds>,
    pub(super) format: ExportFormat,
    pub(super) quality: ExportQuality,
    pub(super) include_audio: bool,
}

impl Default for ExportDraft {
    fn default() -> Self {
        Self {
            output: String::new(),
            start: SecondsField::default(),
            end: SecondsField::default(),
            width: String::new(),
            height: String::new(),
            frame_rate: ProjectSettings::default().frame_rate(),
            sample_rate: String::new(),
            channels: String::new(),
            keep_ends: None,
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            include_audio: true,
        }
    }
}

impl ExportDraft {
    /// Начинает с настроек документа. Формат, качество и звук остаются от прошлого экспорта.
    pub(super) fn fill(&mut self, project: &Project, target: &Path, range: Option<TimeRange>) {
        let settings = project.settings();
        self.set_output(target);
        self.start = SecondsField::new(range.map_or(Time::ZERO, TimeRange::start));
        self.end = SecondsField::new(range.map_or(project.content_duration(), TimeRange::end));
        self.width = settings.frame_size().width().to_string();
        self.height = settings.frame_size().height().to_string();
        self.frame_rate = settings.frame_rate();
        self.sample_rate = settings.audio().sample_rate_hz().to_string();
        self.channels = settings.audio().channels().to_string();
    }

    pub(super) fn set_output(&mut self, target: &Path) {
        let named = self.format.name_file(target);
        self.output = named.to_string_lossy().into_owned();
    }

    /// Меняет формат вместе с расширением файла.
    pub(super) fn set_format(&mut self, format: ExportFormat) {
        self.format = format;
        self.set_output(&PathBuf::from(self.output.trim()));
    }

    pub(super) fn request(&self, project: &Project) -> Result<ExportRequest, String> {
        if project.content_duration() == Time::ZERO {
            return Err("The timeline is empty: there is nothing to export.".to_owned());
        }
        let range = TimeRange::new(self.start.time("Range start")?, self.end.time("Range end")?)
            .map_err(|_| "The export range must start before it ends.".to_owned())?;
        let request = ExportRequest {
            output: self.format.name_file(Path::new(self.output.trim())),
            range,
            frame_size: self.frame_size()?,
            frame_rate: self.frame_rate,
            format: self.format,
            quality: self.quality,
            audio: if self.include_audio {
                ExportAudio::Include
            } else {
                ExportAudio::Muted
            },
        };
        request.validate(project).map_err(refusal_text)?;
        Ok(request)
    }

    pub(super) fn project_settings(
        &self,
        existing: ProjectSettings,
    ) -> Result<ProjectSettings, String> {
        let channels = u16::try_from(whole_number("Audio channels", &self.channels)?)
            .map_err(|_| "There are too many audio channels.".to_owned())?;
        let audio = AudioSettings::new(
            whole_number("Audio sample rate", &self.sample_rate)?,
            channels,
        )
        .map_err(|_| "Audio sample rate and channel count must be greater than zero.".to_owned())?
        .with_output_of(existing.audio());
        if channels > MOST_CHANNELS {
            return Err("Audio can be mono (1) or stereo (2).".to_owned());
        }
        Ok(
            ProjectSettings::new(self.frame_size()?, self.frame_rate, audio)
                .with_preview_quality(existing.preview_quality())
                .with_keep_ends(self.keep_ends.unwrap_or(existing.keep_ends())),
        )
    }

    fn frame_size(&self) -> Result<FrameSize, String> {
        FrameSize::new(
            whole_number("Frame width", &self.width)?,
            whole_number("Frame height", &self.height)?,
        )
        .map_err(|_| "Frame width and height must be greater than zero.".to_owned())
    }
}

fn whole_number(label: &str, text: &str) -> Result<u32, String> {
    text.trim()
        .parse()
        .map_err(|_| format!("{label} must be a whole number."))
}

pub(super) fn format_seconds(time: Time) -> String {
    format!("{:.3}", time.as_secs_f64())
}

pub(super) fn refusal_text(error: ExportValidationError) -> String {
    match error {
        ExportValidationError::MissingFileName => "Enter a file name.",
        ExportValidationError::RangeOutsideDocument => {
            "The export range must stay inside the timeline."
        }
        ExportValidationError::OddFrameSize => "Frame width and height must be even numbers.",
        ExportValidationError::MissingFolder => {
            "There is no such folder. Choose where to save the file."
        }
        ExportValidationError::WouldReplaceSource => {
            "This file is used in the project. Choose another name."
        }
        ExportValidationError::AlreadyExporting => {
            "This file is already being exported. Choose another name."
        }
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{Fixture, FixtureId};

    fn draft(project: &Project) -> ExportDraft {
        let mut draft = ExportDraft::default();
        draft.fill(project, Path::new("/videos/My film"), None);
        draft
    }

    #[test]
    fn untouched_form_exports_the_whole_timeline_with_project_settings() {
        for fixture in [FixtureId::Demo, FixtureId::FractionalFrameRate] {
            let project = Fixture::load(fixture).into_project();
            let request = draft(&project).request(&project).unwrap();
            assert_eq!(request.output, Path::new("/videos/My film.mp4"));
            assert_eq!(request.frame_rate, project.settings().frame_rate());
            assert_eq!(request.frame_size, project.settings().frame_size());
            assert_eq!(request.range.start(), Time::ZERO);
            assert_eq!(request.range.end(), project.content_duration());
        }
    }

    #[test]
    fn untouched_field_keeps_time_that_text_cannot_express() {
        // Три тика до миллисекунды: текст округлился бы вверх, за конец монтажа.
        let time = Time::from_ticks(Time::try_from_secs_f64(1.234).unwrap().ticks() - 3);
        let mut field = SecondsField::new(time);
        assert_eq!(field.text, "1.234");
        assert_eq!(field.time("End"), Ok(time));
        field.text = "1.5".to_owned();
        assert_eq!(field.time("End"), Ok(Time::try_from_secs_f64(1.5).unwrap()));
        field.text = "1,5".to_owned();
        assert_eq!(field.time("End"), Ok(Time::try_from_secs_f64(1.5).unwrap()));
        field.text = "soon".to_owned();
        assert!(field.time("End").is_err());
    }

    #[test]
    fn selected_range_and_new_format_reach_the_request() {
        let project = Fixture::load(FixtureId::Demo).into_project();
        let second = |value| Time::try_from_secs_f64(value).unwrap();
        let range = TimeRange::new(second(1.0), second(2.0)).unwrap();
        let mut draft = ExportDraft::default();
        draft.fill(&project, Path::new("/videos/film"), Some(range));
        let mkv = ExportFormat::ALL
            .into_iter()
            .find(|format| format.label() == "MKV · AV1")
            .unwrap();
        draft.set_format(mkv);
        let request = draft.request(&project).unwrap();
        assert_eq!(request.range, range);
        assert_eq!(request.output, Path::new("/videos/film.mkv"));
    }

    #[test]
    fn broken_fields_are_explained() {
        let project = Fixture::load(FixtureId::Demo).into_project();
        let refuse = |change: &dyn Fn(&mut ExportDraft)| {
            let mut draft = draft(&project);
            change(&mut draft);
            draft.request(&project).unwrap_err()
        };
        assert!(refuse(&|draft| draft.end.text = "0".into()).contains("start before"));
        assert!(refuse(&|draft| draft.end.text = "99999".into()).contains("inside the timeline"));
        assert!(refuse(&|draft| draft.width = "wide".into()).contains("whole number"));
        assert!(refuse(&|draft| draft.width = "1281".into()).contains("even"));
        assert!(refuse(&|draft| draft.output = " ".into()).contains("file name"));
        let empty = Fixture::load(FixtureId::EmptyProject).into_project();
        let refusal = self::draft(&empty).request(&empty).unwrap_err();
        assert!(refusal.contains("empty"));
    }
}
