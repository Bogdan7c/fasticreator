//! Новая диаграмма и новый счётчик: плитки «Charts» и меню таблицы.
use super::EditorApp;
use crate::{
    editor::{CommandOutcome, CompoundEdit, DocumentChange, EditorCommand},
    library::creative::DEFAULT_TEXT_DURATION,
    model::{
        chart::{ChartKind, ChartSpec, chart_rows, skipped_rows},
        ids::{ClipId, CompoundId, TableId},
        project::{ClipOpError, ClipSpec, Material, TableEdit},
        table::{Table, TableSpec},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    state::player::{PlayOrder, TransportAction},
    ui::notices,
};
use sheets::{Reading, Sheet};
use std::path::Path;

/// Имя таблицы, которую редактор заводит сам.
const SAMPLE_NAME: &str = "Numbers";
/// Число нового счётчика: по нему видно и тройки, и бег.
const COUNTER_TEXT: &str = "12 500";

/// Небольшая таблица для диаграммы, у которой своей ещё нет: результат виден сразу, а числа в ней меняют.
fn sample() -> TableSpec {
    let rows = [
        ("Spring", "24"),
        ("Summer", "48"),
        ("Autumn", "35"),
        ("Winter", "62"),
    ];
    let rows = rows.map(|(name, value)| vec![name.to_owned(), value.to_owned()]);
    let columns = ["Name", "Value"].map(str::to_owned);
    TableSpec {
        name: SAMPLE_NAME.to_owned(),
        sheet: Sheet::new(columns.to_vec(), rows.to_vec()),
        ..TableSpec::default()
    }
}

/// Вид диаграммы меняют, поэтому в имени только таблица, и без расширения файла.
fn chart_name(table: &str) -> String {
    let stem = Path::new(table).file_stem();
    let stem = stem.map_or(table.into(), |stem| stem.to_string_lossy());
    format!("{stem} chart")
}

impl EditorApp {
    /// Ставит диаграмму на таймлайн. Таблица, диаграмма и клип — один шаг отмены.
    pub(super) fn create_chart(&mut self, kind: ChartKind, at: Time) -> Vec<ClipId> {
        self.create_chart_of(self.usual_table(), kind, at)
    }

    /// Диаграмма по этой таблице. `None` — таблиц ещё нет, и к диаграмме появится своя.
    /// Отдаёт поставленные клипы: при отказе их нет.
    pub(super) fn create_chart_of(
        &mut self,
        table: Option<TableId>,
        kind: ChartKind,
        at: Time,
    ) -> Vec<ClipId> {
        // В открытом жесте (например, обрезке) шаг отмены уже свой: дописываемся к нему.
        let is_own_step = self.controller.begin_gesture().is_ok();
        let done = self.place_chart(table, kind, at);
        if is_own_step {
            let closed = match done {
                Some(_) => self.controller.commit_gesture(),
                None => self.controller.cancel_gesture(),
            };
            if let Err(refusal) = closed {
                self.lose_hand(&refusal);
                return Vec::new();
            }
        }
        let Some(done) = done else {
            return Vec::new();
        };
        self.play_growth();
        if table.is_none() {
            self.state.notify(notices::CHART_HAS_SAMPLE);
        }
        done.change().placed_clips()
    }

    /// Показывает, как появляется то, что только что поставили: в первом кадре его ещё не видно.
    fn play_growth(&mut self) {
        if let Some(range) = self.growth_range() {
            self.apply_transport_action(TransportAction::Play(PlayOrder::over(range)));
        }
    }

    /// Отрезок, в котором появляется единственный выделенный клип, и чуть дальше: видно, чем кончилось.
    pub(super) fn growth_range(&self) -> Option<TimeRange> {
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips())?;
        let growth = match clip.text_presentation() {
            // Счётчик — обычный титр: своего нерастяжимого начала у него нет, длина известна отсюда.
            Some(_) => self.counting_length(),
            // Рост лежит внутри диаграммы. Без роста показывать нечего.
            None => document.graphic_ends(clip.compound()?)?.entrance,
        };
        let shown = growth.ticks().saturating_add(TICKS_PER_SECOND / 2);
        let end = Time::from_ticks(clip.start().ticks().saturating_add(shown));
        TimeRange::new(clip.start(), end.min(clip.end())).ok()
    }

    /// Сколько бежит число нового счётчика.
    fn counting_length(&self) -> Time {
        self.state.motion_length.unwrap_or(self.state.count_length)
    }

    /// Таблица новой диаграммы: открытая, а если не открыта ни одна — последняя.
    fn usual_table(&self) -> Option<TableId> {
        let tables = self.controller.document().tables();
        let open = self.state.tables.open_table();
        let open = open.filter(|open| tables.get(*open).is_some());
        let has_numbers = |table: &&Table| {
            (0..table.sheet().columns().len()).any(|column| {
                table
                    .readings_of(column)
                    .iter()
                    .any(|it| *it != Reading::Nothing)
            })
        };
        // Таблица слов для диаграммы не годится, но открытую человек выбрал сам: о ней скажут.
        let mut newest = tables.iter().filter(has_numbers).map(Table::id);
        open.or_else(|| newest.by_ref().last())
    }

    /// `None` — документ отказал, и причина уже на экране.
    fn place_chart(
        &mut self,
        table: Option<TableId>,
        kind: ChartKind,
        at: Time,
    ) -> Option<CommandOutcome> {
        let table = match table {
            Some(table) => table,
            None => {
                let add = EditorCommand::EditTable(TableEdit::Add(sample()));
                match *self.carry_out(add)?.change() {
                    DocumentChange::TableAdded { table } => table,
                    _ => return None,
                }
            }
        };
        let compound = self.add_chart(table, kind)?;
        let whole = self
            .controller
            .document()
            .whole_clip(Material::Compound(compound), at.max(Time::ZERO));
        match whole {
            Ok(spec) => {
                let spec = self.controller.document().fitted_inside(spec);
                self.carry_out(EditorCommand::ConnectClip { spec })
            }
            Err(error) => {
                self.state.notify(notices::clip_error_text(error));
                None
            }
        }
    }

    fn add_chart(&mut self, table: TableId, kind: ChartKind) -> Option<CompoundId> {
        let settings = &self.workspace.settings().charts;
        let document = self.controller.document();
        let table = document.tables().get(table)?;
        let frame = document.settings().frame_size();
        let spec = ChartSpec {
            growth: settings.growth(),
            ..ChartSpec::fitting(kind, frame, settings.ink()).reading(table)
        };
        let is_unclear = !skipped_rows(&spec, table).two_ways.is_empty();
        if is_unclear && chart_rows(&spec, table).is_empty() {
            // Рисовать наугад нельзя: пусть человек сначала скажет, что в таблице значит запятая.
            let table = table.id();
            self.open_table(table);
            self.state.notify(notices::NUMBERS_TWO_WAYS);
            return None;
        }
        let add = CompoundEdit::AddChart {
            name: chart_name(table.name()),
            spec: Box::new(spec),
            length: settings.length(),
        };
        match *self.carry_out(EditorCommand::Compound(add))?.change() {
            DocumentChange::ChartAdded { compound } => Some(compound),
            _ => None,
        }
    }

    /// Открывает таблицу выделенной диаграммы.
    pub(super) fn open_chart_table(&mut self) {
        let document = self.controller.document();
        let clips = self.state.selection().clips().iter();
        let mut charts = clips.filter_map(|clip| {
            let compound = document.clip(*clip)?.compound()?;
            document.compound(compound)?.chart()?.spec.table
        });
        if let Some(table) = charts.next() {
            self.open_table(table);
        }
    }

    /// Титр с числом, которое уже бежит.
    pub(super) fn create_counter(&mut self, at: Time) -> Vec<ClipId> {
        let start = at.max(Time::ZERO);
        let end = start.ticks().saturating_add(DEFAULT_TEXT_DURATION.ticks());
        let range = TimeRange::assume(start, Time::from_ticks(end));
        let document = self.controller.document();
        let length = self.counting_length();
        let spec = ClipSpec::text("Counter", COUNTER_TEXT, range)
            .with_text_fitted_to(document.settings().frame_size())
            .with_counting(length);
        let spec = match spec {
            Ok(spec) => document.fitted_inside(spec),
            Err(error) => {
                let error = ClipOpError::Keyframe(error);
                self.state.notify(notices::clip_error_text(error));
                return Vec::new();
            }
        };
        let placed = self.insert_text(spec);
        self.play_growth();
        placed
    }
}
