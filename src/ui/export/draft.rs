//! Черновик окна экспорта: что введено в поля и как из этого получается запрос.
//!
//! Поля хранят текст, потому что недописанное число — нормальное состояние формы.
use crate::export::{
    ExportAudio, ExportFormat, ExportQuality, ExportRequest, ExportValidationError,
};
use crate::model::per_row::FilledRow;
use crate::model::project::Project;
use crate::model::settings::{FrameRate, FrameSize, ProjectSettings};
use crate::model::time::{Time, TimeRange};
use crate::widgets::number_field::parse_value;
use kernel::ProjectTurn;
use media_engine::reshape::SpareSpace;
use property::Id;
use protocol::{VariantId, window::ExportForm};
use std::path::{Path, PathBuf};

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

/// Кадр, который можно вывести: основной или один из форматов.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FrameChoice {
    /// `None` — основной кадр.
    id: Option<Id>,
    pub(super) name: String,
    size: FrameSize,
    pub(super) is_chosen: bool,
}

/// Видео одной строки таблицы.
#[derive(Debug, Clone, PartialEq)]
pub struct RowFile {
    /// Которая это строка таблицы, с нуля.
    pub row: usize,
    /// Имя файла без расширения.
    pub name: String,
    pub fill: FilledRow,
}

/// Что открыто в редакторе, когда зовут форму: по этому решают, что из прежнего выбора ещё годится.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenedFrom {
    pub project: ProjectTurn,
    pub variant: VariantId,
}

#[derive(Debug, Clone)]
pub(super) struct ExportDraft {
    /// Кадры проекта. Пока он один, выбирать не из чего.
    pub(super) frames: Vec<FrameChoice>,
    /// Размер файлов в процентах кадра, когда их сразу несколько.
    pub(super) scale: String,
    /// Чем занять место, если у файла другие пропорции.
    pub(super) spare: SpareSpace,
    pub(super) output: String,
    pub(super) start: SecondsField,
    pub(super) end: SecondsField,
    pub(super) width: String,
    pub(super) height: String,
    pub(super) frame_rate: FrameRate,
    pub(super) format: ExportFormat,
    pub(super) quality: ExportQuality,
    pub(super) include_audio: bool,
    /// По видео на строку таблицы. Пусто — выводится сам монтаж, и `output` — его файл; иначе это папка.
    pub(super) rows: Vec<RowFile>,
    /// С чем форму открывали в прошлый раз. `None` — ещё не открывали.
    former: Option<Former>,
}

#[derive(Debug, Clone)]
struct Former {
    from: OpenedFrom,
    /// Предложенный тогда файл, без расширения.
    suggested: PathBuf,
    /// Формат кадра, который был на экране.
    shown: Option<Id>,
    /// Частота кадров проекта.
    frame_rate: FrameRate,
}

impl Default for ExportDraft {
    fn default() -> Self {
        Self {
            frames: Vec::new(),
            scale: "100".to_owned(),
            spare: SpareSpace::default(),
            output: String::new(),
            start: SecondsField::default(),
            end: SecondsField::default(),
            width: String::new(),
            height: String::new(),
            frame_rate: ProjectSettings::default().frame_rate(),
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            include_audio: true,
            rows: Vec::new(),
            former: None,
        }
    }
}

impl ExportDraft {
    /// Начинает с настроек документа. Формат, качество и звук остаются от прошлого экспорта, а в том же проекте — и место, кадры, размер и частота: окно закрывают и посреди дела.
    pub(super) fn fill(
        &mut self,
        project: &Project,
        from: OpenedFrom,
        target: &Path,
        range: Option<TimeRange>,
    ) {
        let former = self.former.take();
        let former = former.filter(|own| own.from.project == from.project);
        let output = former
            .as_ref()
            .map(|own| self.kept_place(own, from, target));
        self.rows.clear();
        self.set_output(output.as_deref().unwrap_or(target));
        self.start = SecondsField::new(range.map_or(Time::ZERO, TimeRange::start));
        self.end = SecondsField::new(range.map_or(project.content_duration(), TimeRange::end));
        let settings = project.settings();
        if former
            .as_ref()
            .is_none_or(|own| own.frame_rate != settings.frame_rate())
        {
            self.frame_rate = settings.frame_rate();
        }
        self.take_frames(project, former.as_ref());
        self.former = Some(Former {
            from,
            suggested: target.to_owned(),
            shown: project.place().format,
            frame_rate: settings.frame_rate(),
        });
    }

    /// Куда предложить в этот раз. Нетронутое предложение следует за проектом: его могли записать под другим именем. У другой ветки имя снова своё, иначе она легла бы поверх первой.
    fn kept_place(&self, former: &Former, from: OpenedFrom, target: &Path) -> PathBuf {
        let output = Path::new(self.output.trim());
        let (folder, name) = if self.rows.is_empty() {
            (output.parent().unwrap_or(output), output.file_stem())
        } else {
            (output, None)
        };
        let is_untouched =
            folder.as_os_str().is_empty() || Some(folder) == former.suggested.parent();
        let folder = if is_untouched {
            target.parent().unwrap_or(folder)
        } else {
            folder
        };
        // Имя у предложенного без расширения, и точка в нём — часть имени.
        let own = name.filter(|name| {
            former.from.variant == from.variant && Some(*name) != former.suggested.file_name()
        });
        let own = own.and_then(|_| output.file_name());
        folder.join(own.or(target.file_name()).unwrap_or_default())
    }

    /// Форматы удалили, пока окно открыто: список кадров собирают заново, выбранное из оставшихся остаётся.
    pub(super) fn drop_gone_frames(&mut self, project: &Project) {
        let former = self.former.take();
        self.take_frames(project, former.as_ref());
        self.former = former;
    }

    /// Выводят то, что сейчас на экране; остальные форматы добавляют сами. Выбранное прежде остаётся, пока на экране тот же формат.
    fn take_frames(&mut self, project: &Project, former: Option<&Former>) {
        let shown = project.place().format;
        let kept = former.filter(|own| own.shown == shown);
        let before = std::mem::take(&mut self.frames);
        let was = |id: Option<Id>| before.iter().find(|own| own.id == id);
        let main = std::iter::once((None, None, project.settings().material_frame()));
        let others = project.formats().iter();
        let others = others.map(|format| (Some(format.id()), Some(format.name()), format.size()));
        self.frames = main
            .chain(others)
            .map(|(id, name, size)| FrameChoice {
                id,
                name: name.map_or_else(|| size.aspect_label(), str::to_owned),
                size,
                is_chosen: match kept {
                    Some(_) => was(id).is_some_and(|own| own.is_chosen),
                    None => id == shown,
                },
            })
            .collect();
        if self.chosen().is_empty() {
            // Выбранные форматы удалили.
            for frame in &mut self.frames {
                frame.is_chosen = frame.id == shown;
            }
        }
        let is_same_size = kept.is_some()
            && self.chosen().iter().all(|frame| {
                was(frame.id).is_some_and(|own| own.size == frame.size && own.is_chosen)
            });
        if !is_same_size {
            self.take_size();
        }
    }

    /// Ставит в поля размер единственного выбранного кадра.
    fn take_size(&mut self) {
        if let [frame] = self.chosen().as_slice() {
            let size = frame.size;
            self.width = size.width().to_string();
            self.height = size.height().to_string();
        }
    }

    pub(super) fn chosen(&self) -> Vec<&FrameChoice> {
        self.frames.iter().filter(|frame| frame.is_chosen).collect()
    }

    /// Добавляет кадр к выводу или убирает его. Последний выбранный остаётся: выводить что-то надо.
    pub(super) fn toggle(&mut self, index: usize) {
        let is_last = self.chosen().len() == 1;
        if let Some(frame) = self.frames.get_mut(index)
            && !(frame.is_chosen && is_last)
        {
            frame.is_chosen = !frame.is_chosen;
            self.take_size();
        }
    }

    /// Другие ли пропорции у файла, чем у единственного выбранного кадра.
    pub(super) fn changes_shape(&self) -> bool {
        let chosen = self.chosen();
        let ([frame], Ok(size)) = (chosen.as_slice(), self.frame_size()) else {
            return false;
        };
        let [wide, tall] = [size.width(), size.height()].map(f64::from);
        let [width, height] = [frame.size.width(), frame.size.height()].map(f64::from);
        (wide * height / width - tall).abs() > 1.0
    }

    pub(super) fn set_output(&mut self, target: &Path) {
        let named = self.format.name_file(target);
        self.output = named.to_string_lossy().into_owned();
    }

    /// Выводит по видео на строку. Папка — та, где лежал бы один файл.
    pub(super) fn take_rows(&mut self, rows: Vec<RowFile>) {
        let folder = Path::new(self.output.trim()).parent().map(Path::to_owned);
        self.output = folder.unwrap_or_default().to_string_lossy().into_owned();
        self.rows = rows;
    }

    /// Форма, какой её видит человек: недописанное число остаётся текстом.
    pub(super) fn told(&self) -> ExportForm {
        let rate = self.frame_rate.ratio();
        let part = |part: u64| u32::try_from(part).unwrap_or(u32::MAX);
        ExportForm {
            path: Some(self.output.clone()),
            files: self.chosen().len().max(1) * self.rows.len().max(1),
            from: self.start.text.clone(),
            to: self.end.text.clone(),
            width: self.width.clone(),
            height: self.height.clone(),
            frame_rate: [part(rate.numerator()), part(rate.denominator())],
            format: self.format.label(),
            quality: self.quality.label().to_owned(),
            has_sound: self.include_audio,
        }
    }

    /// Меняет формат вместе с расширением файла.
    pub(super) fn set_format(&mut self, format: ExportFormat) {
        self.format = format;
        if !self.rows.is_empty() {
            return;
        }
        self.set_output(&PathBuf::from(self.output.trim()));
    }

    /// Имена будущих видео вместе с расширением.
    pub(super) fn row_files(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let folder = Path::new(self.output.trim());
        let files = self.rows.iter();
        files.map(move |row| self.format.name_file(&folder.join(&row.name)))
    }

    /// Из какой строки таблицы этот файл. `None` — выводят не строки или такого файла в наборе нет.
    pub(super) fn row_of(&self, file: &Path) -> Option<usize> {
        let mut rows = self.rows.iter().zip(self.row_files());
        let own = rows.find(|(_, output)| {
            let mut frames = self.chosen().into_iter();
            output == file || frames.any(|frame| named_after(output, &frame.name) == file)
        });
        own.map(|(row, _)| row.row)
    }

    /// По одному запросу на каждый выбранный кадр, а у набора — ещё и на каждую строку.
    pub(super) fn requests(&self, project: &Project) -> Result<Vec<ExportRequest>, String> {
        if project.content_duration() == Time::ZERO {
            return Err("The timeline is empty: there is nothing to export.".to_owned());
        }
        let range = TimeRange::new(self.start.time("Range start")?, self.end.time("Range end")?)
            .map_err(|_| "The export range must start before it ends.".to_owned())?;
        let output = self.format.name_file(Path::new(self.output.trim()));
        let chosen = self.chosen();
        let whole = ExportRequest {
            output: output.clone(),
            // Можно ли заменить готовый файл, окно решит при нажатии: тогда и видно, есть ли он.
            publishing: Default::default(),
            range,
            row: None,
            frame: chosen.first().and_then(|frame| frame.id),
            spare: self.spare,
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
        let framed = |whole: ExportRequest| match chosen.as_slice() {
            [] | [_] => Ok(vec![whole]),
            several => several
                .iter()
                .map(|frame| {
                    Ok(ExportRequest {
                        output: named_after(&whole.output, &frame.name),
                        frame: frame.id,
                        frame_size: self.scaled(frame.size)?,
                        ..whole.clone()
                    })
                })
                .collect::<Result<Vec<_>, String>>(),
        };
        let requests = if self.rows.is_empty() {
            framed(whole)?
        } else {
            let mut requests = Vec::new();
            for (row, output) in self.rows.iter().zip(self.row_files()) {
                requests.extend(framed(ExportRequest {
                    output,
                    row: Some(row.fill.clone()),
                    ..whole.clone()
                })?);
            }
            requests
        };
        for request in &requests {
            request.validate(project).map_err(refusal_text)?;
        }
        Ok(requests)
    }

    /// Размер файла в процентах кадра. Стороны чётные: цвет хранится по одному на два пикселя.
    pub(super) fn scaled(&self, size: FrameSize) -> Result<FrameSize, String> {
        let percent = parse_value(&self.scale)
            .filter(|percent| *percent > 0.0)
            .ok_or("Size must be a number of percent.")?;
        let side = |side: u32| {
            let half = (f64::from(side) * percent / 200.0).round();
            half.max(1.0) as u32 * 2
        };
        FrameSize::new(side(size.width()), side(size.height()))
            .map_err(|_| "This size is too large.".to_owned())
    }

    fn frame_size(&self) -> Result<FrameSize, String> {
        FrameSize::new(
            whole_number("Frame width", &self.width)?,
            whole_number("Frame height", &self.height)?,
        )
        .map_err(|_| "Frame width and height must be greater than zero.".to_owned())
    }
}

/// Файл кадра `name` рядом с `output`: «film 9x16.mp4».
fn named_after(output: &Path, name: &str) -> PathBuf {
    let name: String = name
        .chars()
        .map(|letter| match letter {
            ':' => 'x',
            '/' | '\\' | '\0' => '-',
            letter => letter,
        })
        .collect();
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let mut file = format!("{stem} {name}");
    if let Some(extension) = output.extension() {
        file.push('.');
        file.push_str(&extension.to_string_lossy());
    }
    output.with_file_name(file)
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
        ExportValidationError::PlaceTaken => "This file already exists. Choose another name.",
        ExportValidationError::FolderChanged => "The folder for this file was moved or replaced.",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{EditorCommand, EditorController};
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::model::{
        ids::ClipId,
        knowledge::Knowledge,
        project::{FrameEdit, Place},
    };

    const FIRST: OpenedFrom = OpenedFrom {
        project: ProjectTurn::FIRST,
        variant: VariantId::MAIN,
    };

    fn draft(project: &Project) -> ExportDraft {
        let mut draft = ExportDraft::default();
        draft.fill(project, FIRST, Path::new("/videos/My film"), None);
        draft
    }

    #[test]
    fn untouched_form_exports_the_whole_timeline_with_project_settings() {
        for fixture in [FixtureId::Demo, FixtureId::FractionalFrameRate] {
            let project = Fixture::load(fixture).into_project();
            let request = draft(&project).requests(&project).unwrap().remove(0);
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
        draft.fill(&project, FIRST, Path::new("/videos/film"), Some(range));
        let mkv = ExportFormat::ALL
            .into_iter()
            .find(|format| format.label() == "MKV · AV1")
            .unwrap();
        draft.set_format(mkv);
        let request = draft.requests(&project).unwrap().remove(0);
        assert_eq!(request.range, range);
        assert_eq!(request.output, Path::new("/videos/film.mkv"));
    }

    #[test]
    fn broken_fields_are_explained() {
        let project = Fixture::load(FixtureId::Demo).into_project();
        let refuse = |change: &dyn Fn(&mut ExportDraft)| {
            let mut draft = draft(&project);
            change(&mut draft);
            draft.requests(&project).unwrap_err()
        };
        assert!(refuse(&|draft| draft.end.text = "0".into()).contains("start before"));
        assert!(refuse(&|draft| draft.end.text = "99999".into()).contains("inside the timeline"));
        assert!(refuse(&|draft| draft.width = "wide".into()).contains("whole number"));
        assert!(refuse(&|draft| draft.width = "1281".into()).contains("even"));
        assert!(refuse(&|draft| draft.output = " ".into()).contains("file name"));
        let empty = Fixture::load(FixtureId::EmptyProject).into_project();
        let refusal = self::draft(&empty).requests(&empty).unwrap_err();
        assert!(refusal.contains("empty"));
    }

    /// Монтаж в двух форматах: основной и вертикальный.
    fn in_two_formats() -> Project {
        let project = Fixture::load(FixtureId::Demo).into_project();
        let mut editor = EditorController::new(project);
        let size = FrameSize::new(1080, 1920).unwrap();
        let name = "Reels".to_owned();
        let add = FrameEdit::Add { size, name };
        editor
            .apply(Place::MAIN, EditorCommand::Frames(add))
            .unwrap();
        shown_in(editor.document(), None)
    }

    /// Тот же монтаж, когда на экране этот формат.
    fn shown_in(project: &Project, format: Option<Id>) -> Project {
        let place = Place {
            format,
            ..project.place()
        };
        project.seen_from(place, &Knowledge::default()).unwrap()
    }

    /// Окно закрыли и открыли снова: место, имя, кадры и размер те же, что выбрал человек.
    #[test]
    fn the_form_remembers_what_was_chosen() {
        let project = in_two_formats();
        let mut draft = draft(&project);
        draft.set_output(Path::new("/clips/best.mp4"));
        draft.toggle(1);
        let again = |draft: &mut ExportDraft, project: &Project, from| {
            draft.fill(project, from, Path::new("/videos/My film"), None);
        };
        let chosen = |draft: &ExportDraft| -> Vec<bool> {
            draft.frames.iter().map(|own| own.is_chosen).collect()
        };
        again(&mut draft, &project, FIRST);
        assert_eq!(draft.output, "/clips/best.mp4");
        assert_eq!(chosen(&draft), [true, true]);
        draft.toggle(1);
        (draft.width, draft.height) = ("1280".to_owned(), "720".to_owned());
        draft.frame_rate = FrameRate::whole(24).unwrap();
        again(&mut draft, &project, FIRST);
        assert_eq!((&*draft.width, &*draft.height), ("1280", "720"));
        assert_eq!(draft.frame_rate, FrameRate::whole(24).unwrap());

        // Показывают другую ветку: место прежнее, а имя снова своё — иначе она легла бы поверх первой.
        let other = OpenedFrom {
            variant: VariantId(2),
            ..FIRST
        };
        again(&mut draft, &project, other);
        assert_eq!(draft.output, "/clips/My film.mp4");
        assert_eq!(&*draft.width, "1280");
    }

    /// Предложенного человек не трогал, а проект тем временем записали под другим именем: предлагают новое. И формат, который он открыл на экране с тех пор, важнее прежнего выбора.
    #[test]
    fn an_untouched_form_follows_the_project() {
        let project = in_two_formats();
        let mut draft = draft(&project);
        draft.fill(&project, FIRST, Path::new("/films/Renamed"), None);
        assert_eq!(draft.output, "/films/Renamed.mp4");
        let reels = project.formats().iter().next().unwrap().id();
        let project = shown_in(&project, Some(reels));
        draft.fill(&project, FIRST, Path::new("/films/Renamed"), None);
        assert_eq!((&*draft.width, &*draft.height), ("1080", "1920"));
        assert_eq!(draft.chosen().len(), 1);
    }

    /// После набора видео по таблице форма одного видео помнит его папку, но не принимает её за имя файла.
    #[test]
    fn a_folder_of_many_videos_is_not_taken_for_a_name() {
        let project = in_two_formats();
        let mut draft = draft(&project);
        draft.take_rows(vec![RowFile {
            row: 0,
            name: "first".to_owned(),
            fill: FilledRow {
                clip: ClipId::from_value(1),
                values: Vec::new(),
            },
        }]);
        draft.output = "/clips/all".to_owned();
        draft.fill(&project, FIRST, Path::new("/videos/My film"), None);
        assert_eq!(draft.output, "/clips/all/My film.mp4");
    }
}
