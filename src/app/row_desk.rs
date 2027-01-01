//! «По одному на строку»: проверка строк, показ строки в плеере и сами клипы или видео.
use super::{
    EditorApp, file_dialogs::FilePurpose, file_requests::UseOf, window_controller::SeenVersion,
};
use crate::{
    editor::EditorCommand,
    model::{
        ids::{ClipId, TableId},
        per_row::{
            Field, FilledRow, NameTemplate, RowCheck, Whereabouts, matched_columns, media_at,
            usual_template,
        },
        project::{OutsideEdit, SequenceId},
    },
    state::row_maker::RowPlan,
    ui::{export::RowFile, inspector::LivePreview, notices, tables::RowAction},
};
use property::Id;
use std::{
    cell::{Cell, RefCell},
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
    /// Картинки, которых под этим именем в проекте нет: на диск за ними смотрит служба. Рядом — что она о них ответила, когда строки проверяли: стало другим — проверяют заново.
    looked_for: BTreeMap<PathBuf, Whereabouts>,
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
        // Перемену заметили, но она может быть и о чужом файле: наблюдатель у всех один.
        let has_moved = news != self.rows.seen_news && {
            let mut files = self.rows.looked_for.iter();
            files.any(|(file, seen)| pages.whereabouts(file) != *seen)
        };
        self.rows.seen_news = news;
        let known = self.rows.known.as_ref();
        let is_fresh =
            known.is_some_and(|(known, _)| *known == asked) && (self.rows.is_waiting || !has_moved);
        if is_fresh && self.rows.is_waiting {
            let mut files = self.rows.looked_for.keys();
            if files.any(|file| pages.whereabouts(file) == Whereabouts::Unknown) {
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
            self.rows.looked_for.clear();
            self.rows.has_unanswered = false;
            self.rows.is_waiting = false;
        }
        let Some((asked, plan)) = &mut self.rows.known else {
            return;
        };
        let started = Instant::now();
        let has_unanswered = Cell::new(false);
        let looked_for = RefCell::new(&mut self.rows.looked_for);
        // Лежит ли файл на диске, спрашивают у службы, а она отвечает по памяти.
        let look = |file: &Path| {
            let place = pages.whereabouts(file);
            has_unanswered.set(has_unanswered.get() || place == Whereabouts::Unknown);
            let mut looked_for = looked_for.borrow_mut();
            looked_for.insert(file.to_owned(), place.clone());
            place
        };
        let check = RowCheck {
            document,
            knowledge: document.knowledge(),
            table,
            clip: asked.clip,
            fields: &plan.fields,
            located: &asked.located,
            look: &look,
        };
        while !plan.is_checked() && started.elapsed() < CHECK_BUDGET {
            let row = plan.rows.len();
            let fill = check.row(row);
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
        let files = self.rows.looked_for.keys().cloned().collect();
        self.engine_ports.pages().look_for(&files, every);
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
        // Ссылку на файл, который в проекте уже есть, узнает служба: второй раз она его не положит.
        if media_at(self.controller.document(), &file).is_none() {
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
