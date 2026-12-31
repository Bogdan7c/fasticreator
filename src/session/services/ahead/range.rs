//! Готовые кадры отрезка, о котором попросили: человек — чтобы место игралось без заминок, программа — чтобы заранее узнать, как оно выйдет.
//!
//! Рисуют кусками по нескольку секунд. Какими они выйдут, знает разбор монтажа, а он есть только у того, что на экране. Поэтому, если просят о другом, помощнику называют номер куска, и
//! отпечаток узнаёт он сам.
use super::{
    helper::Pace,
    making::{LOOKS_EVERY, Work, do_one, told},
    pieces::{Piece, UnseenPart},
};
use crate::{
    engine::{
        ahead::{
            footage::FootagePlan,
            frames::{
                FrameJob, FramesPlan, FramesShelf, OriginalState, SeenVersion, Verdict,
                WhichFrames, checking,
            },
        },
        ports::input,
        to_media_time,
    },
    model::project::Project,
    session::works::{
        craft::Made,
        tools::Chosen,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, reasons};
use media_engine::{
    films::FilmStyle,
    stacks::{StackGrid, StackOrder, StackPrint},
    time::{MediaRange, MediaTime},
    timeline::PixelSize,
};
use operations::wire::{Around, time::Span};
use protocol::{FormatId, LookId, Place, Refusal, RefusalCode, Sequence};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FramesInput {
    /// Рисуют кусками по нескольку секунд: все, которых отрезок коснулся.
    pub range: Span,
    #[serde(default)]
    pub sequence: Sequence,
    /// Вид графики. Не назван — первый.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<LookId>,
    /// Формат кадра проекта. Не назван — основной.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatId>,
    #[serde(default)]
    pub purpose: FramesFor,
}

/// Ради чего рисуют.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FramesFor {
    /// Чтобы монтаж играл без заминок: размер и качество — из настроек.
    #[default]
    Playback,
    /// Чтобы увидеть, что отдаст экспорт: полный размер и лучшее качество.
    Originals,
}

/// Отрезок и монтаж, в котором его просили.
pub struct AskedRange {
    range: MediaRange,
    shelf: FramesShelf,
    version: SeenVersion,
}

impl FramesInput {
    /// Монтаж, каким его видно из названного места, и отрезок в нём.
    pub(super) fn read(
        self,
        frozen: &Frozen,
        settings: &Chosen,
    ) -> Result<(Project, AskedRange), Refusal> {
        let shelf = match self.purpose {
            FramesFor::Playback => FramesShelf::Playback,
            FramesFor::Originals => FramesShelf::Originals,
        };
        if shelf == FramesShelf::Playback && settings.ahead.frames.which == WhichFrames::Nothing {
            return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::FRAMES_ARE_OFF));
        }
        let place = Place {
            variant: frozen.variant,
            sequence: self.sequence,
            look: self.look,
            format: self.format,
        };
        let place = operations::place_of(&place).map_err(|fault| in_frames(fault.into()))?;
        let seen = frozen.document.seen_from(place, &frozen.knowledge);
        let seen = seen.map_err(|gone| in_frames(operations::fault_of_place(gone).into()))?;
        let names = input::no_names();
        let around = Around::new(&seen, &names, &frozen.knowledge);
        let range = input::field(self.range, &around, "frames.range")?;
        let length = seen.content_duration();
        if range.start() >= length {
            return Err(Refusal::new(RefusalCode::OutOfRange)
                .because(reasons::MOMENT_OUTSIDE)
                .in_field("frames.range")
                .with("duration_s", length.as_secs_f64()));
        }
        let end = range.end().min(length);
        let version = SeenVersion {
            variant: frozen.variant,
            revision: frozen.revision,
            place: seen.place(),
        };
        let range = MediaRange::new(to_media_time(range.start()), to_media_time(end));
        Ok((
            seen,
            AskedRange {
                range,
                shelf,
                version,
            },
        ))
    }
}

fn in_frames(refusal: Refusal) -> Refusal {
    refusal.in_field("frames")
}

/// Чем кончилось с кусками отрезка.
#[derive(Default)]
struct Tally {
    ready: usize,
    /// До них дело не дошло: кеш полон, в кадре не всё посчитано или готовое убрали из-под рук.
    missing: usize,
    failed: usize,
    /// Пока рисовали, эти куски поправили: прежние никому не нужны.
    outdated: usize,
}

/// Как сейчас обстоят дела с куском.
enum Now {
    Ready,
    /// В нём ничего не нарисовано.
    Empty,
    /// Не всё, что должно быть в кадре, посчитано.
    Waiting,
    Outdated,
    /// `None` — отпечатка не знает никто: монтажа нет на экране.
    Missing(Option<StackPrint>),
}

/// Рисует кадры отрезка. Сперва готовит файлы, по которым их рисуют, — тоже только этого отрезка.
pub(super) fn do_range(
    document: &Project,
    asked: &AskedRange,
    underway: &Underway<'_>,
) -> Result<Made, Refusal> {
    let Some(work) = Work::of(document, Some(asked.range), underway)? else {
        let footage = FootagePlan::default();
        return Ok(told(rows_of(&footage, asked.shelf, &Tally::default())));
    };
    let parts = Parts::of(&work, asked, underway)?;
    // Сколько труда в файлах, до плана неизвестно: отдаём им первую половину, а кадрам — вторую. Файлов не нужно — вся полоса достаётся кадрам.
    let (pieces, _) = work.footage()?;
    let share_of_files = if pieces.is_empty() { 0.0 } else { 0.5 };
    let lacking = || {
        let (pieces, plan) = work.footage()?;
        Ok((pieces, super::told::totals_of_footage(&plan)))
    };
    let mut rows = work.one_by_one(&lacking, &mut |share| {
        underway.report(share * share_of_files)
    })?;
    let mut say = |share: f32| underway.report(share_of_files + share * (1.0 - share_of_files));
    let tally = parts.draw(document, underway, &mut say)?;
    rows.push(row_of(asked.shelf, &tally));
    Ok(told(rows))
}

fn rows_of(footage: &FootagePlan, shelf: FramesShelf, tally: &Tally) -> Vec<Value> {
    let mut rows = super::told::totals_of_footage(footage);
    rows.push(row_of(shelf, tally));
    rows
}

fn row_of(shelf: FramesShelf, tally: &Tally) -> Value {
    json!({
        "what": shelf.kind(),
        "ready": tally.ready,
        "missing": tally.missing,
        "failed": tally.failed,
        "outdated": tally.outdated,
    })
}

/// Куски отрезка и то, какими их рисуют.
struct Parts<'a> {
    asked: &'a AskedRange,
    /// От плейхеда до конца, а потом назад от него: ближнее нужнее.
    numbers: Vec<i64>,
    size: PixelSize,
    style: FilmStyle,
}

impl<'a> Parts<'a> {
    fn of(
        work: &Work<'_>,
        asked: &'a AskedRange,
        underway: &Underway<'_>,
    ) -> Result<Self, Refusal> {
        let montage = &work.montage;
        let grid = StackGrid::of(montage);
        let last = asked.range.end.saturating_sub(MediaTime::from_ticks(1));
        let numbers = grid.place(asked.range.start).0..=grid.place(last).0;
        let here = grid.place(work.playhead()).0;
        let (ahead, behind): (Vec<_>, Vec<_>) = numbers.partition(|number| *number >= here);
        let rules = underway.settings().ahead;
        let style = rules.style(&underway.tools().workshop.for_file()?.trials);
        let (size, style) = match asked.shelf {
            FramesShelf::Playback => (rules.frames.frame_size(montage.canvas), style),
            FramesShelf::Originals => (montage.canvas, checking(style)),
        };
        Ok(Self {
            asked,
            numbers: ahead.into_iter().chain(behind.into_iter().rev()).collect(),
            size,
            style,
        })
    }

    fn draw(
        &self,
        document: &Project,
        underway: &Underway<'_>,
        say: &mut dyn FnMut(f32),
    ) -> Result<Tally, Refusal> {
        let known = &underway.tools().ahead.known;
        let shelf = self.asked.shelf;
        let is_playback = shelf == FramesShelf::Playback;
        // Пока просьба жива, на полосе над линейкой видно, что эти куски ждут.
        let _asked = is_playback.then(|| {
            let numbers = self.numbers.iter().copied().collect();
            known.frames.asks(self.asked.version, numbers)
        });
        let calm = underway.settings().calm;
        let pace = if is_playback {
            // Готовые кадры уступают руке, даже когда о них попросили.
            Pace {
                before: calm,
                during: calm,
            }
        } else {
            Pace::ASKED
        };
        let prints = self.prints_in(&*Self::plan(underway)?);
        let mut tally = Tally::default();
        for (done, number) in self.numbers.iter().enumerate() {
            let plan = Self::plan(underway)?;
            let print = match self.look_at(*number, &plan, &prints) {
                Now::Ready => {
                    tally.ready += 1;
                    continue;
                }
                Now::Empty => continue,
                Now::Waiting => {
                    tally.missing += 1;
                    continue;
                }
                Now::Outdated => {
                    tally.outdated += 1;
                    continue;
                }
                Now::Missing(print) => print,
            };
            if is_playback && known.preparing.obstacles().is_cache_full {
                tally.missing += 1;
                continue;
            }
            let whole = self.numbers.len() as f32;
            let mut say = |share: f32| say((done as f32 + share) / whole);
            let mut draw = |piece| {
                let piece = Arc::new(piece);
                do_one(&piece, document, pace, underway, &mut say)
            };
            let mut outcome = draw(self.piece(*number, print))?;
            // Пока готовили файлы, монтаж на экране стал другим, а окно его ещё не пересобрало. Каким выйдет кусок, скажет помощник.
            if print.is_some() && outcome.as_ref().is_err_and(is_about_another_montage) {
                outcome = draw(self.piece(*number, None))?;
            }
            match outcome {
                Ok(()) => tally.ready += 1,
                Err(refusal) if refusal.code == RefusalCode::Busy => tally.missing += 1,
                Err(_) => tally.failed += 1,
            }
        }
        Ok(tally)
    }

    fn piece(&self, part: i64, print: Option<StackPrint>) -> Piece {
        let (shelf, size, style) = (self.asked.shelf, self.size, self.style);
        match print {
            Some(print) => Piece::Frames(FrameJob::Render(
                shelf,
                StackOrder {
                    part,
                    print,
                    size,
                    style,
                },
            )),
            None => Piece::UnseenFrames(UnseenPart {
                shelf,
                part,
                size,
                style,
            }),
        }
    }

    /// План монтажа на экране. Пока его считают, ждут: по нему видно, что уже готово. Экрана нет — план пуст.
    fn plan(underway: &Underway<'_>) -> Result<Arc<FramesPlan>, Refusal> {
        let known = &underway.tools().ahead.known.frames;
        loop {
            if let Some(plan) = known.settled() {
                return Ok(plan);
            }
            if underway.should_stop() {
                return Err(left());
            }
            underway.wait_for_news_within(LOOKS_EVERY);
        }
    }

    /// Какими куски были в той версии, о которой просили. Запоминают их все сразу: до последнего дойдут, когда монтаж, может быть, уже поправят.
    fn prints_in(&self, plan: &FramesPlan) -> HashMap<i64, StackPrint> {
        let is_ours = plan.version() == Some(&self.asked.version);
        let numbers = self.numbers.iter().filter(|_| is_ours);
        let prints = numbers.filter_map(|number| Some((*number, plan.part(*number)?.whole)));
        prints.collect()
    }

    /// `prints` — какими куски были в той версии, о которой просили: после правки по ним видно, кого она задела.
    fn look_at(&self, number: i64, plan: &FramesPlan, prints: &HashMap<i64, StackPrint>) -> Now {
        let Some(version) = plan.version() else {
            return Now::Missing(None);
        };
        if *version == self.asked.version {
            let Some(part) = plan.part(number) else {
                return Now::Empty;
            };
            let is_ready = match self.asked.shelf {
                FramesShelf::Playback => part.verdict == Verdict::Ready,
                FramesShelf::Originals => part.original == OriginalState::Ready,
            };
            return if is_ready {
                Now::Ready
            } else if part.is_waiting {
                Now::Waiting
            } else {
                Now::Missing(Some(part.whole))
            };
        }
        let print = prints.get(&number).copied();
        match print {
            Some(print) if version.is_same_montage(&self.asked.version) => {
                if plan.has(print) {
                    Now::Missing(Some(print))
                } else {
                    Now::Outdated
                }
            }
            _ => Now::Missing(None),
        }
    }
}

/// Не вышло потому, что собрал помощник не тот монтаж, о котором его просили.
fn is_about_another_montage(refusal: &Refusal) -> bool {
    let why = crate::engine::refusal::EngineRefusal::NotPlayable.name();
    refusal.details.get("why").and_then(Value::as_str) == Some(why)
}
