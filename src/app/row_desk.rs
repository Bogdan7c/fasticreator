//! «По одному на строку»: проверка строк, показ строки в плеере и сами клипы или видео.
use super::{EditorApp, file_dialogs::FilePurpose, window_controller::SeenVersion};
use crate::model::knowledge::KnownProject;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        ids::{ClipId, MediaId, TableId},
        outside::OutsideValue,
        per_row::{
            Field, FilledRow, FoundPicture, NameTemplate, RowFill, Trouble, fill_row,
            matched_columns, usual_template,
        },
        project::{OutsideEdit, Project, SequenceId},
        table::Table,
    },
    state::row_maker::RowPlan,
    ui::{export::RowFile, inspector::LivePreview, notices, tables::RowAction},
};
use property::Id;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Столько времени кадра уходит на проверку строк. Больше — и окно начало бы дёргаться; на итог не влияет,
/// поэтому это не настройка.
const CHECK_BUDGET: Duration = Duration::from_millis(4);

/// Из чего посчитана проверка: стало другим — считаем заново.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    version: SeenVersion,
    table: TableId,
    clip: ClipId,
    chosen: BTreeMap<Id, Option<String>>,
    located: BTreeMap<String, PathBuf>,
}

#[derive(Default)]
pub(super) struct RowDesk {
    known: Option<(Asked, RowPlan)>,
    /// Когда проверка кончилась: файлы на диске за это время могли появиться.
    checked_at: Option<Instant>,
}

impl RowDesk {
    pub(super) fn plan(&self) -> Option<&RowPlan> {
        self.known.as_ref().map(|(_, plan)| plan)
    }
}

impl EditorApp {
    /// Доводит проверку строк открытой таблицы. Панель закрыта или графика не выделена — проверять нечего.
    pub(super) fn follow_rows(&mut self, context: &egui::Context) {
        let Some((asked, fields)) = self.asked_rows() else {
            self.rows.known = None;
            self.state.rows.shown = None;
            return;
        };
        let pause = self.config.background.table_check_interval;
        let is_stale = |rows: &RowDesk| rows.checked_at.is_some_and(|at| at.elapsed() > pause);
        let waits_for_files = |plan: &RowPlan| {
            let mut troubles = plan.rows.iter().flat_map(|fill| &fill.troubles);
            troubles.any(|trouble| matches!(trouble, Trouble::PictureMissing { .. }))
        };
        let is_fresh = self.rows.known.as_ref().is_some_and(|(known, plan)| {
            *known == asked && !(waits_for_files(plan) && is_stale(&self.rows))
        });
        let document = &self.controller.known();
        let Some(table) = document.tables().get(asked.table) else {
            return;
        };
        let total = table.sheet().rows().len();
        if !is_fresh {
            // Пока новая проверка идёт, показанная строка не должна мигать.
            let plan = RowPlan {
                clip: asked.clip,
                fields,
                rows: Vec::with_capacity(total),
                total,
            };
            self.rows.known = Some((asked, plan));
            self.rows.checked_at = None;
        }
        let Some((asked, plan)) = &mut self.rows.known else {
            return;
        };
        let started = Instant::now();
        let find = |cell: &str| find_picture(document, table, &asked.located, cell);
        while !plan.is_checked() && started.elapsed() < CHECK_BUDGET {
            let row = plan.rows.len();
            let fill = checked_row(document, plan.clip, &plan.fields, table, row, &find);
            plan.rows.push(fill);
        }
        if !plan.is_checked() {
            context.request_repaint();
        } else if self.rows.checked_at.is_none() {
            self.rows.checked_at = Some(Instant::now());
        }
        let shown = self.state.rows.shown;
        self.state.rows.shown = shown.filter(|row| *row < total);
    }

    fn asked_rows(&self) -> Option<(Asked, Vec<Field>)> {
        let document = self.controller.document();
        let table = document.tables().get(self.state.tables.open_table()?)?;
        let clip = document.sole_subject(self.state.selection().clips())?;
        // Диаграмма и так показывает всю таблицу: копия на строку ей ни к чему.
        let inside = document.compound(clip.compound()?)?;
        if inside.chart().is_some() {
            return None;
        }
        let face = clip.outside()?.face();
        let chosen = self.state.rows.chosen(table.id(), clip.id());
        let fields = matched_columns(face, table, &chosen);
        let asked = Asked {
            version: self.controller.seen_version(),
            table: table.id(),
            clip: clip.id(),
            chosen,
            located: self.state.rows.located.clone(),
        };
        (!fields.is_empty()).then_some((asked, fields))
    }

    /// Показанная строка — это примерка: в проект она не попадает.
    pub(super) fn shown_row(&self) -> Option<LivePreview> {
        let plan = self.rows.plan()?;
        let fill = plan.rows.get(self.state.rows.shown?)?;
        let edit = OutsideEdit::Put(fill.values.clone());
        let command = EditorCommand::EditOutside {
            clip: plan.clip,
            edit,
        };
        Some(LivePreview::Edit(Box::new(command)))
    }

    pub(super) fn apply_row_actions(&mut self, actions: Vec<RowAction>) {
        for action in actions {
            match action {
                RowAction::Import(files) => self.import_files(&files),
                RowAction::Locate(cell) => self.ask_for_file(FilePurpose::RowPicture { cell }),
                RowAction::MakeClips => self.place_rows(),
                RowAction::MakeVideos => self.open_rows_export(),
            }
        }
    }

    /// Человек показал картинку, которой не нашлось.
    pub(super) fn locate_row_picture(&mut self, cell: String, file: PathBuf) {
        self.state.rows.located.insert(cell, file.clone());
        let is_known = media_at(self.controller.document(), &file).is_some();
        if !is_known {
            self.import_files(&[file]);
        }
    }

    /// Проверенные строки, если их не слишком много. Отказ сразу объясняется.
    fn plan_within_limit(&mut self) -> Option<&RowPlan> {
        let plan = self.rows.plan().filter(|plan| plan.is_checked())?;
        let (count, limit) = (
            plan.ready().count(),
            self.workspace.settings().tables.copies_limit(),
        );
        if count > limit {
            self.state.notify(notices::too_many_rows(count, limit));
            return None;
        }
        self.rows.plan()
    }

    fn place_rows(&mut self) {
        let Some(plan) = self.plan_within_limit() else {
            return;
        };
        let rows = plan.ready().map(|row| plan.rows[row].values.clone());
        let rows: Vec<_> = rows.collect();
        let (clip, count) = (plan.clip, rows.len());
        let skipped = plan.total - count;
        if rows.is_empty() {
            return;
        }
        let before = self.controller.revision();
        self.apply_actions(vec![EditorAction::Command(EditorCommand::PlaceRows {
            clip,
            rows,
            links: self.link_policy(),
        })]);
        if self.controller.revision() != before {
            // Дальше смотрят на клипы: таблица уступает место таймлайну.
            self.state.rows.shown = None;
            self.state.tables.close();
            self.state.notify(notices::rows_placed(count, skipped));
        }
    }

    /// Открывает окно экспорта: папка, формат и качество выбираются там же, где и для одного видео.
    fn open_rows_export(&mut self) {
        let document = self.controller.document();
        if document.open_sequence() != SequenceId::Root {
            return self.state.notify(notices::ROWS_NEED_THE_TIMELINE);
        }
        if self.plan_within_limit().is_none() {
            return;
        }
        let document = self.controller.document();
        let Some(plan) = self.rows.plan() else {
            return;
        };
        let open = self.state.tables.open_table();
        let Some(table) = open.and_then(|open| document.tables().get(open)) else {
            return;
        };
        let usual = || usual_template(&plan.fields, table);
        let template = self.state.rows.template.clone().unwrap_or_else(usual);
        let names = NameTemplate::new(&template).names(table, plan.ready());
        let files = plan.ready().zip(names).map(|(row, name)| RowFile {
            name,
            fill: FilledRow {
                clip: plan.clip,
                values: plan.rows[row].values.clone(),
            },
        });
        let files: Vec<_> = files.collect();
        if files.is_empty() {
            return;
        }
        self.state.rows.shown = None;
        self.open_export_of(files);
    }
}

/// Читает строку и добавляет к найденному слова, которые не помещаются.
fn checked_row(
    document: &KnownProject<'_>,
    clip: ClipId,
    fields: &[Field],
    table: &Table,
    row: usize,
    find: &dyn Fn(&str) -> FoundPicture,
) -> RowFill {
    let mut fill = fill_row(fields, table, row, find);
    let Some(copy) = document.clip(clip) else {
        return fill;
    };
    for (id, value) in &fill.values {
        let OutsideValue::Words(words) = value else {
            continue;
        };
        let percent = (document.squeeze_in(copy, *id, words) * 100.0).round() as u32;
        let field = fields.iter().find(|field| field.knob.id == *id);
        if let Some(field) = field.filter(|_| percent < 100) {
            let knob = field.knob.name.clone();
            fill.troubles.push(Trouble::Shrinks { knob, percent });
        }
    }
    for id in document.words_beyond_frame(copy, &fill.values, document.knowledge()) {
        if let Some(field) = fields.iter().find(|field| field.knob.id == id) {
            let knob = field.knob.name.clone();
            fill.troubles.push(Trouble::BeyondFrame { knob });
        }
    }
    fill
}

/// Ищет картинку ячейки: показанный человеком файл, потом библиотека, потом папка самой таблицы.
fn find_picture(
    document: &Project,
    table: &Table,
    located: &BTreeMap<String, PathBuf>,
    cell: &str,
) -> FoundPicture {
    if let Some(file) = located.get(cell) {
        return found_at(document, file);
    }
    let written = Path::new(cell);
    let folder = table.file().and_then(|file| Path::new(&file.path).parent());
    let beside = folder.map(|folder| folder.join(written));
    if let Some(file) = beside
        .as_deref()
        .or(written.is_absolute().then_some(written))
    {
        let found = found_at(document, file);
        if found != FoundPicture::Missing {
            return found;
        }
    }
    // По имени: файл могли ввезти из другой папки.
    let name = written.file_name().unwrap_or(written.as_os_str());
    let mut sources = document.media_sources().iter();
    let named = sources.find(|source| {
        let path = source.asset_path().map(Path::new);
        path.and_then(Path::file_name) == Some(name) || source.name() == cell
    });
    named.map_or(FoundPicture::Missing, |source| {
        FoundPicture::InLibrary(source.id())
    })
}

fn found_at(document: &Project, file: &Path) -> FoundPicture {
    match media_at(document, file) {
        Some(media) => FoundPicture::InLibrary(media),
        None if file.is_file() => FoundPicture::OnDisk(file.to_owned()),
        None => FoundPicture::Missing,
    }
}

pub(super) fn media_at(document: &Project, file: &Path) -> Option<MediaId> {
    let mut sources = document.media_sources().iter();
    let known = sources.find(|source| {
        source
            .asset_path()
            .is_some_and(|path| Path::new(path) == file)
    });
    known.map(|source| source.id())
}
