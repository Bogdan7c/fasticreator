//! «По одному на строку»: проверка строк, показ строки в плеере и сами клипы или видео.
use super::{
    EditorApp, file_dialogs::FilePurpose, file_requests::UseOf, window_controller::SeenVersion,
};
use crate::model::knowledge::KnownProject;
use crate::{
    editor::EditorCommand,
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
    session::services::media::pages::followed::Followed,
    state::row_maker::RowPlan,
    ui::{export::RowFile, inspector::LivePreview, notices, tables::RowAction},
};
use property::Id;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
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
    /// Картинки, которых в проекте нет: на диск за ними смотрит служба.
    looked_for: BTreeSet<PathBuf>,
    /// Проверка встретила файл, о котором ещё не ответили.
    has_unanswered: bool,
    /// Строки прошли все, и теперь ждут ответов: тогда их проверят заново.
    is_waiting: bool,
    /// Что о файлах было известно, когда проверяли: появилось новое — заново проверяют и строки с ненайденной картинкой.
    seen_news: u64,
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
            if !std::mem::take(&mut self.rows.looked_for).is_empty() {
                self.look_for_pictures();
            }
            return;
        };
        let pages = self.engine_ports.pages();
        let news = pages.news();
        let is_stale = news != self.rows.seen_news;
        let waits_for_files = |plan: &RowPlan| {
            let mut troubles = plan.rows.iter().flat_map(|fill| &fill.troubles);
            troubles.any(|trouble| matches!(trouble, Trouble::PictureMissing { .. }))
        };
        let is_fresh =
            self.rows.known.as_ref().is_some_and(|(known, plan)| {
                *known == asked && !(waits_for_files(plan) && is_stale)
            });
        if is_fresh && self.rows.is_waiting {
            let mut files = self.rows.looked_for.iter();
            if files.any(|file| pages.is_there(file).is_none()) {
                // Об ответе скажут: окно разбудят.
                return;
            }
            self.rows.is_waiting = false;
        }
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
            self.rows.seen_news = news;
            self.rows.looked_for.clear();
            self.rows.has_unanswered = false;
            self.rows.is_waiting = false;
        }
        let Some((asked, plan)) = &mut self.rows.known else {
            return;
        };
        let started = Instant::now();
        let has_unanswered = Cell::new(false);
        let pictures = Pictures {
            document,
            table,
            located: &asked.located,
            real_paths: &self.real_paths,
            pages,
            looked_for: RefCell::new(&mut self.rows.looked_for),
            has_unanswered: &has_unanswered,
        };
        let find = |cell: &str| pictures.find(cell);
        while !plan.is_checked() && started.elapsed() < CHECK_BUDGET {
            let row = plan.rows.len();
            let fill = checked_row(document, plan.clip, &plan.fields, table, row, &find);
            plan.rows.push(fill);
        }
        // Проверка идёт не один кадр, и встретить такой файл могли в прошлом.
        self.rows.has_unanswered |= has_unanswered.get();
        if !plan.is_checked() {
            context.request_repaint();
        } else {
            if std::mem::take(&mut self.rows.has_unanswered) {
                // Ответы вот-вот придут: до них строки не зовут ни готовыми, ни плохими.
                plan.rows.clear();
                self.rows.is_waiting = true;
            }
            self.look_for_pictures();
        }
        let shown = self.state.rows.shown;
        self.state.rows.shown = shown.filter(|row| *row < total);
    }

    /// Просит смотреть на диск за этими файлами. Появится какой-нибудь или пропадёт — окно разбудят.
    fn look_for_pictures(&self) {
        let every = self.workspace.settings().files_checked_every();
        let files = &self.rows.looked_for;
        self.engine_ports.pages().look_for(files, every);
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
                RowAction::Import(files) => self.bring_files(&files, UseOf::AnotherThing),
                RowAction::Locate(cell) => self.ask_for_file(FilePurpose::RowPicture { cell }),
                RowAction::MakeClips => self.place_rows(),
                RowAction::MakeVideos => self.open_rows_export(),
            }
        }
    }

    /// Человек показал картинку, которой не нашлось.
    pub(super) fn locate_row_picture(&mut self, cell: String, file: PathBuf) {
        self.state.rows.located.insert(cell, file.clone());
        let known = self.real_paths.get(&file).unwrap_or(&file);
        let is_known = media_at(self.controller.document(), known).is_some();
        if !is_known {
            self.bring_files(&[file], UseOf::AnotherThing);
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
        let placed = self.changed_by(EditorCommand::PlaceRows {
            clip,
            rows,
            links: self.link_policy(),
        });
        if placed.is_some() {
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
            row,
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

/// Где ищут картинки строк.
struct Pictures<'a> {
    document: &'a Project,
    table: &'a Table,
    /// Файлы, которые показал человек.
    located: &'a BTreeMap<String, PathBuf>,
    /// Под каким именем файл знает проект.
    real_paths: &'a BTreeMap<PathBuf, PathBuf>,
    pages: &'a Followed,
    looked_for: RefCell<&'a mut BTreeSet<PathBuf>>,
    /// О каком-то файле ещё не ответили.
    has_unanswered: &'a Cell<bool>,
}

impl Pictures<'_> {
    /// Картинка ячейки: показанный человеком файл, потом библиотека, потом папка самой таблицы.
    fn find(&self, cell: &str) -> FoundPicture {
        if let Some(file) = self.located.get(cell) {
            return self.at(file);
        }
        let written = Path::new(cell);
        let file = self.table.file();
        let folder = file.and_then(|file| Path::new(&file.path).parent());
        let beside = folder.map(|folder| folder.join(written));
        if let Some(file) = beside
            .as_deref()
            .or(written.is_absolute().then_some(written))
        {
            let found = self.at(file);
            if found != FoundPicture::Missing {
                return found;
            }
        }
        // По имени: файл могли ввезти из другой папки.
        let name = written.file_name().unwrap_or(written.as_os_str());
        let mut sources = self.document.media_sources().iter();
        let named = sources.find(|source| {
            let path = source.asset_path().map(Path::new);
            path.and_then(Path::file_name) == Some(name) || source.name() == cell
        });
        named.map_or(FoundPicture::Missing, |source| {
            FoundPicture::InLibrary(source.id())
        })
    }

    /// Этот самый файл. Лежит ли он на диске, спрашивают у службы, а она отвечает по памяти.
    fn at(&self, file: &Path) -> FoundPicture {
        let known = self.real_paths.get(file).map_or(file, PathBuf::as_path);
        if let Some(media) = media_at(self.document, known) {
            return FoundPicture::InLibrary(media);
        }
        self.looked_for.borrow_mut().insert(file.to_owned());
        match self.pages.is_there(file) {
            Some(true) => FoundPicture::OnDisk(file.to_owned()),
            Some(false) => FoundPicture::Missing,
            None => {
                self.has_unanswered.set(true);
                FoundPicture::Missing
            }
        }
    }
}

fn media_at(document: &Project, file: &Path) -> Option<MediaId> {
    let mut sources = document.media_sources().iter();
    let known = sources.find(|source| {
        source
            .asset_path()
            .is_some_and(|path| Path::new(path) == file)
    });
    known.map(|source| source.id())
}
