//! Владелец цветовых приборов: рисует их по кадру, который сейчас на экране.
//!
//! Работает, только пока прибор виден, и заново — лишь когда сменился кадр, размер или вид.
//! Проигрыватель о нём не знает.
use super::EditorApp;
use super::color_probe::{Asked, ColorProbe};
use super::frame_looks::LookPurpose;
use super::presentation::PresentedFrame;
use crate::config::AppTheme;
use crate::gpu_textures::{GpuSession, GpuTextures, NativeTexture};
use crate::state::color_eye::ColorEye;
use crate::state::scopes::{LostDetail, PictureReading, ScopePlace, ScopeWish, ScopesState};
use crate::ui::notices;
use crate::workspace::WorkspaceAction;
use crate::workspace::scopes::{ScopeKind, ScopeSettings};
use media_engine::scopes::{
    Extremes, HatchInks, Inks, Pending, Reading, ScopeOrder, ScopePainter, Subject,
};
use media_engine::{error::Result, timeline::PixelSize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Ширина полосы штриховки в точках экрана.
const HATCH_STRIPE: f32 = 4.0;

pub(super) struct ScopeDesk {
    /// Нет только в проверках без видеокарты.
    worker: Option<Worker>,
}

impl ScopeDesk {
    pub(super) fn on_gpu(session: &GpuSession) -> Self {
        Self {
            worker: Some(Worker {
                painter: ScopePainter::new(session.gpu.clone()),
                textures: session.textures.clone(),
                traces: None,
                counts: Vec::new(),
                over_picture: None,
                pointer: ColorProbe::default(),
                tool: ColorProbe::default(),
            }),
        }
    }

    #[cfg(test)]
    pub(super) const fn absent() -> Self {
        Self { worker: None }
    }

    /// Исполняет просьбы прошлого кадра окна. `true` — ответ ещё в пути, нужен новый кадр.
    pub(super) fn follow(
        &mut self,
        frame: Option<&PresentedFrame>,
        watched: Watched<'_>,
        theme: &AppTheme,
        state: &mut ScopesState,
        eye: &mut ColorEye,
    ) -> bool {
        let wishes = std::mem::take(&mut state.wishes);
        let frame = frame.and_then(|frame| Frame::of(frame, watched));
        let (Some(worker), Some(frame)) = (&mut self.worker, frame) else {
            state.shown = Default::default();
            eye.answer(None);
            return false;
        };
        let drawn = worker
            .draw_over_picture(&frame, watched.reading, theme, state)
            .and_then(|()| worker.follow(&frame, wishes, theme, state, eye));
        match drawn {
            Ok(waits) => {
                state.shown.problem = None;
                waits
            }
            Err(error) => {
                worker.forget();
                state.shown = Default::default();
                state.shown.problem = Some(notices::engine_error_text(&error));
                false
            }
        }
    }

    /// Просят ли панели не то, что уже нарисовано.
    pub(super) fn is_behind(&self, reading: PictureReading, state: &ScopesState) -> bool {
        self.worker.as_ref().is_some_and(|worker| {
            let traces = worker.traces.as_ref().map(|drawn| &drawn.wishes);
            let over = worker.over_picture.as_ref();
            let over_is_current = match over {
                Some(drawn) => drawn.reading == reading && drawn.pixels == state.picture_pixels,
                None => reading == PictureReading::None,
            };
            state.shown.problem.is_none()
                && (traces.unwrap_or(&BTreeMap::new()) != &state.wishes || !over_is_current)
        })
    }
}

/// Какую часть кадра считать.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MeasuredArea {
    Whole,
    /// Только место открытой правки, если его вид пришёл вместе с кадром.
    Reach,
}

/// Что показывают приборы вместе с кадром.
#[derive(Clone, Copy)]
pub(super) struct Watched<'a> {
    area: MeasuredArea,
    /// Вид, который лежит поверх кадра.
    reading: PictureReading,
    /// Образец, с которым кадр сравнивают: его номер и картинка.
    sample: Option<(u64, &'a gpu::Texture)>,
}

/// Кадр, который изображают приборы.
struct Frame<'a> {
    number: u64,
    /// Сам кадр, а если попросили — он же без правок.
    picture: &'a gpu::Texture,
    reach: Option<&'a gpu::Texture>,
    before: Option<&'a gpu::Texture>,
    /// Каким кадр получает инструмент, который берёт с него цвет.
    tool_input: Option<&'a gpu::Texture>,
    /// Место маски, которую правят.
    mask_place: Option<&'a gpu::Texture>,
    sample: Option<(u64, &'a gpu::Texture)>,
}

impl<'a> Frame<'a> {
    fn of(shown: &'a PresentedFrame, watched: Watched<'a>) -> Option<Self> {
        let view = |purpose: LookPurpose| shown.view(purpose.tag());
        Some(Self {
            number: shown.number(),
            picture: view(LookPurpose::Measured).or(shown.source())?,
            reach: view(LookPurpose::Reach).filter(|_| watched.area == MeasuredArea::Reach),
            before: view(LookPurpose::Before),
            tool_input: view(LookPurpose::ToolInput),
            mask_place: view(LookPurpose::MaskPlace),
            sample: watched.sample,
        })
    }
}

struct Worker {
    painter: ScopePainter,
    textures: Arc<GpuTextures>,
    traces: Option<DrawnTraces>,
    /// Счёт потерянных деталей по кадрам, начиная со старого.
    counts: Vec<Pending<Extremes>>,
    over_picture: Option<DrawnReading>,
    /// Цвет, о котором говорят приборы.
    pointer: ColorProbe,
    /// Цвет на входе инструмента, который работает на кадре.
    tool: ColorProbe,
}

struct DrawnTraces {
    frame: u64,
    /// Посчитано только место открытой правки.
    is_limited: bool,
    /// Номер образца, обведённого на векторскопе.
    sample: Option<u64>,
    wishes: BTreeMap<ScopePlace, ScopeWish>,
    inks: Inks,
    textures: BTreeMap<ScopePlace, NativeTexture>,
}

struct DrawnReading {
    frame: u64,
    reading: PictureReading,
    pixels: [u32; 2],
    inks: HatchInks,
    texture: NativeTexture,
}

impl Worker {
    fn forget(&mut self) {
        self.traces = None;
        self.counts.clear();
        self.over_picture = None;
        self.pointer = ColorProbe::default();
        self.tool = ColorProbe::default();
    }

    fn follow(
        &mut self,
        frame: &Frame<'_>,
        wishes: BTreeMap<ScopePlace, ScopeWish>,
        theme: &AppTheme,
        state: &mut ScopesState,
        eye: &mut ColorEye,
    ) -> Result<bool> {
        self.read_counts(state)?;
        self.draw_traces(frame, wishes, theme, state)?;
        self.follow_pointer(frame, state, eye)?;
        let is_asking = self.pointer.is_waiting() || self.tool.is_waiting();
        Ok(!self.counts.is_empty() || is_asking)
    }

    /// Показывает счёт самого нового кадра, до которого дошла видеокарта.
    fn read_counts(&mut self, state: &mut ScopesState) -> Result<()> {
        let mut read = 0;
        for (index, count) in self.counts.iter().enumerate() {
            let Some(extremes) = count.poll()? else {
                break;
            };
            read = index + 1;
            state.shown.lost = Some(LostDetail {
                burnt: extremes.burnt,
                crushed: extremes.crushed,
            });
        }
        self.counts.drain(..read);
        Ok(())
    }

    fn draw_traces(
        &mut self,
        frame: &Frame<'_>,
        wishes: BTreeMap<ScopePlace, ScopeWish>,
        theme: &AppTheme,
        state: &mut ScopesState,
    ) -> Result<()> {
        if wishes.is_empty() {
            self.traces = None;
            self.counts.clear();
            state.shown.traces.clear();
            state.shown.lost = None;
            return Ok(());
        }
        let inks = Inks {
            red: ink(theme.scope_red),
            green: ink(theme.scope_green),
            blue: ink(theme.scope_blue),
            before: ink(theme.scope_before),
        };
        let is_fresh = self.traces.as_ref().is_some_and(|drawn| {
            drawn.frame == frame.number
                && drawn.is_limited == frame.reach.is_some()
                && drawn.sample == frame.sample.map(|(number, _)| number)
                && drawn.wishes == wishes
                && drawn.inks == inks
        });
        if !is_fresh {
            self.redraw_traces(frame, wishes, inks)?;
        }
        if let Some(drawn) = &self.traces {
            let textures = drawn.textures.iter();
            state.shown.traces = textures
                .map(|(place, texture)| (*place, texture.sized().id))
                .collect();
        }
        Ok(())
    }

    fn redraw_traces(
        &mut self,
        frame: &Frame<'_>,
        wishes: BTreeMap<ScopePlace, ScopeWish>,
        inks: Inks,
    ) -> Result<()> {
        let orders: Vec<_> = wishes.values().map(order).collect();
        let drawn = self.painter.draw(
            Subject {
                picture: frame.picture,
                within: frame.reach,
                before: frame.before,
                sample: frame.sample.map(|(_, picture)| picture),
            },
            &orders,
            &inks,
        )?;
        self.counts.push(drawn.extremes);
        let textures = wishes
            .keys()
            .copied()
            .zip(drawn.pictures.iter().map(|it| self.textures.register(it)))
            .collect();
        self.traces = Some(DrawnTraces {
            frame: frame.number,
            is_limited: frame.reach.is_some(),
            sample: frame.sample.map(|(number, _)| number),
            wishes,
            inks,
            textures,
        });
        Ok(())
    }

    fn draw_over_picture(
        &mut self,
        frame: &Frame<'_>,
        reading: PictureReading,
        theme: &AppTheme,
        state: &mut ScopesState,
    ) -> Result<()> {
        let wanted = match reading {
            PictureReading::None => None,
            PictureReading::Extremes => Some((Reading::Extremes, frame.picture)),
            PictureReading::FalseColor => Some((Reading::FalseColor, frame.picture)),
            PictureReading::Range(range) => Some((Reading::Range(range), frame.picture)),
            PictureReading::Place => frame.mask_place.map(|place| (Reading::Outside, place)),
        };
        let Some((order, picture)) = wanted else {
            self.over_picture = None;
            state.shown.over_picture = None;
            return Ok(());
        };
        let inks = HatchInks {
            light: ink(theme.accent),
            dark: ink(theme.scope_blue),
            stripe: HATCH_STRIPE,
        };
        let pixels = state.picture_pixels;
        let is_fresh = self.over_picture.as_ref().is_some_and(|drawn| {
            drawn.frame == frame.number
                && drawn.reading == reading
                && drawn.pixels == pixels
                && drawn.inks == inks
        });
        if !is_fresh {
            let size = size(pixels);
            let picture = self.painter.read(picture, order, size, &inks)?;
            self.over_picture = Some(DrawnReading {
                frame: frame.number,
                reading,
                pixels,
                inks,
                texture: self.textures.register(&picture),
            });
        }
        let drawn = self.over_picture.as_ref();
        state.shown.over_picture = drawn.map(|drawn| drawn.texture.sized().id);
        Ok(())
    }

    /// Узнаёт цвет под указателем: для приборов — показанный, для инструмента — на его входе.
    fn follow_pointer(
        &mut self,
        frame: &Frame<'_>,
        state: &mut ScopesState,
        eye: &mut ColorEye,
    ) -> Result<()> {
        let number = frame.number;
        let asked = |picture, at| Asked {
            number,
            picture,
            at,
        };
        let shown = state.pointer.map(|at| asked(frame.picture, at));
        self.pointer.follow(&mut self.painter, shown)?;
        state.shown.probed = self.pointer.answer().map(|picked| picked.color);
        let under_tool = frame.tool_input.zip(eye.asked());
        let under_tool = under_tool.map(|(picture, at)| asked(picture, at));
        self.tool.follow(&mut self.painter, under_tool)?;
        eye.answer(self.tool.answer());
        Ok(())
    }
}

fn order(wish: &ScopeWish) -> ScopeOrder {
    use media_engine::scopes::ScopeKind as Engine;
    ScopeOrder {
        kind: match wish.kind {
            ScopeKind::Waveform => Engine::Waveform,
            ScopeKind::Parade => Engine::Parade,
            ScopeKind::Vectorscope => Engine::Vectorscope,
            ScopeKind::Histogram => Engine::Histogram,
        },
        size: size(wish.pixels),
        zoom: wish.zoom,
    }
}

const fn size([width, height]: [u32; 2]) -> PixelSize {
    PixelSize { width, height }
}

fn ink(color: egui::Color32) -> [f32; 3] {
    let [red, green, blue, _] = color.to_array();
    [red, green, blue].map(|channel| f32::from(channel) / 255.0)
}

impl EditorApp {
    /// Приборы изображают кадр, который покажет это же окно.
    pub(super) fn follow_scopes(&mut self, context: &egui::Context) {
        // Выбранного клипа в этом кадре нет: считать его место — значит показать пустой прибор.
        let area = match self.frames.current() {
            Some(frame) if self.is_selection_seen_at(frame.at()) => MeasuredArea::Reach,
            _ => MeasuredArea::Whole,
        };
        let is_against_sample = self.state.compare.is_against_sample();
        let watched = Watched {
            area,
            reading: self.shown_reading(),
            sample: self.samples.sample().filter(|_| is_against_sample),
        };
        let (state, eye) = self.state.scopes_and_eye();
        if !context.input(|input| input.pointer.any_down()) {
            // Ручку отпустили.
            state.adjusting = None;
        }
        let frame = self.frames.current();
        let theme = &self.config.theme;
        if self.scopes.follow(frame, watched, theme, state, eye) {
            context.request_repaint();
        }
    }

    /// Что лежит поверх кадра. Вид, выбранный в панели, важнее места маски, которую правят: его
    /// включили рукой.
    pub(super) fn shown_reading(&self) -> PictureReading {
        let chosen = self.state.scopes.reading;
        let has_place = self.frames.current().is_some_and(|frame| {
            let has_come = frame.view(LookPurpose::MaskPlace.tag()).is_some();
            has_come && self.is_selection_seen_at(frame.at())
        });
        if chosen == PictureReading::None && has_place && self.color_mask_in_work().is_some() {
            PictureReading::Place
        } else {
            chosen
        }
    }

    /// Расстановка приборов переживает перезапуск.
    pub(super) fn set_scopes(&mut self, settings: ScopeSettings, context: &egui::Context) {
        if !settings.open {
            // Вид поверх кадра включали в панели; без неё его было бы нечем выключить.
            self.state.scopes.reading = PictureReading::None;
        }
        let action = WorkspaceAction::SetScopes(settings);
        self.workspace.apply(action, context, &self.config.layout);
        context.request_repaint();
    }

    /// Панель изменила размер или вид прибора: нарисовать их успеет только следующий кадр окна.
    pub(super) fn catch_up_scopes(&self, context: &egui::Context) {
        if self.frames.current().is_some()
            && self
                .scopes
                .is_behind(self.shown_reading(), &self.state.scopes)
        {
            context.request_repaint();
        }
    }
}

#[cfg(test)]
#[path = "scope_desk_tests.rs"]
pub(super) mod tests;
