//! Полоски под выделенным клипом: где предмет найден, где трекер сомневается и где предмета не
//! видно. Там же виден ход поиска.
use super::{
    TimelineAction,
    clips::ClipsContext,
    repair_bar::{self, RepairBar},
};
use crate::model::knowledge::KnownProject;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    model::{
        ids::{ClipId, ObjectId},
        project::{Clip, ObjectOnClip},
        time::Time,
        tracking::{TrackedObject, Trust},
    },
    state::{
        UiState,
        player::TransportAction,
        track_tool::{Search, SearchStage},
    },
    theme::{fonts, shape::TINY_ICON},
    ui::inspector::TrackRequest,
    widgets::icons::{IconKind, draw_icon},
};
use egui::{
    Align2, CursorIcon, FontId, Label, Pos2, Rangef, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType,
};

const LANE_HEIGHT: f32 = 24.0;
const ICON: f32 = TINY_ICON;
const TITLE_MARGIN: f32 = 8.0;
const STRIP_HEIGHT: f32 = 6.0;
const STRIP_INSET: f32 = 4.0;
/// Шаг, с которым полоска спрашивает путь: мельче глаз не различает.
const STEP: f32 = 2.0;
/// Чёрточки там, где предмета не видно: длина чёрточки и просвета.
const DASH: f32 = 4.0;
/// Место, где трекер ничего не искал: тонкая линия.
const UNKNOWN_HEIGHT: f32 = 1.0;
const PLATE_MARGIN: f32 = 6.0;

/// Отметка кадра, который поправил человек: половина стороны ромба.
const MARK: f32 = 4.0;
/// Место под кнопку плохих мест справа от названия.
const TROUBLE_WIDTH: f32 = 34.0;

/// Полоски одного клипа.
pub(super) struct ObjectLanes<'a> {
    /// Дорожка, под которой они стоят.
    row: usize,
    lanes: Vec<Lane<'a>>,
    /// Плашка починки: пока рамку поправляют, она стоит под полосками.
    repair: Option<RepairBar>,
    playhead: Time,
}

struct Lane<'a> {
    name: String,
    /// `None` — ещё ни одного кадра не найдено.
    shown: Option<ObjectOnClip<'a>>,
    host: (Time, Time),
    kind: LaneKind,
    /// На предмете что-то лежит: неуверенный наклон — тоже плохое место.
    needs_surface: bool,
    /// Кадры, где рамку или углы поставил человек, во времени монтажа.
    marks: Vec<Time>,
    /// Сколько мест стоит посмотреть самому.
    troubles: usize,
}

#[derive(Clone, Copy)]
enum LaneKind {
    Search { number: u64, stage: SearchStage },
    Object(ObjectId),
}

impl<'a> ObjectLanes<'a> {
    /// `None` — у выделенного нет ни предметов, ни поисков.
    pub(super) fn of(document: &'a KnownProject<'a>, state: &UiState) -> Option<Self> {
        let playhead = document.shown_time(state.player.playhead());
        let selected = document.clip(state.timeline.lanes_owner()?)?;
        let searches: Vec<&Search> = state.track_tool.searches_on(selected.id()).collect();
        let objects = document.objects_shown_with(selected);
        let hosts = objects
            .iter()
            .filter_map(|object| {
                document
                    .host_near(selected.id(), object.id(), playhead)
                    .map(|clip| clip.id())
            })
            .chain(searches.iter().map(|search| search.clip));
        // Полоски стоят под одной дорожкой: предметы на других видео показывать негде.
        let host = most_common(hosts)?;
        let host = document.clip(host)?;
        let mut tracks = document.tracks().iter();
        let row = tracks.position(|track| track.clip(host.id()).is_some())?;
        let span = (host.start(), host.end());
        let mut lanes: Vec<_> = objects
            .into_iter()
            .filter(|object| Some(object.source()) == host.media_source())
            // Полоску предмета, который чинят, рисует его поиск.
            .filter(|object| !state.track_tool.is_repairing(object.id()))
            .map(|object| Lane {
                name: object.name().to_owned(),
                shown: document.object_on_clip(
                    host.id(),
                    object.path(),
                    object.outline(),
                    document.knowledge(),
                ),
                host: span,
                kind: LaneKind::Object(object.id()),
                needs_surface: document.is_surface_used(object.id()),
                marks: marks_on(host, object),
                troubles: document.troubles_near(selected.id(), object.id()).len(),
            })
            .collect();
        let searches = searches.into_iter().filter(|it| it.clip == host.id());
        lanes.extend(searches.map(|search| {
            Lane {
                name: search.name.clone(),
                shown: search.path.as_ref().and_then(|path| {
                    document.object_on_clip(host.id(), path, &search.outline, document.knowledge())
                }),
                host: span,
                kind: LaneKind::Search {
                    number: search.number,
                    stage: search.stage,
                },
                needs_surface: search
                    .repairs
                    .is_some_and(|object| document.is_surface_used(object)),
                marks: Vec::new(),
                troubles: 0,
            }
        }));
        let tool = &state.track_tool;
        let repair = tool.fixed_object().map(|object| {
            if tool.is_repairing(object) {
                return RepairBar::Busy;
            }
            document
                .stretch_to_repair(host.id(), object, playhead)
                .map_or(RepairBar::Away, |stretch| RepairBar::At(stretch.trust))
        });
        (!lanes.is_empty()).then_some(Self {
            row,
            lanes,
            repair,
            playhead,
        })
    }

    /// Строка дорожки и сколько места нужно под ней.
    pub(super) fn room(&self) -> (usize, f32) {
        let lanes = self.lanes.len() as f32 * LANE_HEIGHT;
        let bar = self.repair.map_or(0.0, |_| repair_bar::HEIGHT);
        (self.row, lanes + bar)
    }

    /// Рисует полоски и отдаёт просьбу к слежению.
    pub(super) fn show(
        &self,
        ui: &mut Ui,
        ctx: ClipsContext<'_>,
        open: Option<ObjectId>,
        actions: &mut Vec<TimelineAction>,
    ) {
        let Some(room) = ctx.rows.room() else {
            return;
        };
        for (index, lane) in self.lanes.iter().enumerate() {
            let top = room.min + index as f32 * LANE_HEIGHT;
            let area =
                Rect::from_x_y_ranges(ui.max_rect().x_range(), Rangef::new(top, top + LANE_HEIGHT));
            if ui.is_rect_visible(area) {
                let object = match lane.kind {
                    LaneKind::Object(object) => Some(object),
                    LaneKind::Search { .. } => None,
                };
                let whom = object.map(|own| protocol::ObjectId::TrackedObject(own.value()));
                deed::about(ui, whom, |ui| lane.show(ui, ctx, area, open, actions));
            }
        }
        if let Some(repair) = self.repair {
            let y = Rangef::new(room.max - repair_bar::HEIGHT, room.max);
            let area = Rect::from_x_y_ranges(ui.max_rect().x_range(), y);
            let playhead = ctx.frame.screen_x(ctx.view, self.playhead);
            repair.show(ui, ctx, area, playhead, actions);
        }
    }
}

/// Кадры, где человек обвёл предмет, поправил рамку или поставил углы.
fn marks_on(host: &Clip, object: &TrackedObject) -> Vec<Time> {
    let shown = host.source_range();
    let fits = object.surface().keys().iter().map(|key| key.at);
    let moments = [object.drawn_at()].into_iter().chain(fits);
    let moments = moments.chain(object.checked().iter().copied());
    moments
        .filter(|at| shown.start() <= *at && *at < shown.end())
        .map(|at| host.timeline_time_of(at))
        .collect()
}

fn most_common(hosts: impl Iterator<Item = ClipId>) -> Option<ClipId> {
    let mut counts: Vec<(ClipId, usize)> = Vec::new();
    for host in hosts {
        match counts.iter_mut().find(|(known, _)| *known == host) {
            Some((_, count)) => *count += 1,
            None => counts.push((host, 1)),
        }
    }
    // При равенстве важнее тот, кого назвали раньше.
    let best = counts.iter().rev().max_by_key(|(_, count)| *count)?;
    Some(best.0)
}

impl Lane<'_> {
    fn show(
        &self,
        ui: &mut Ui,
        ctx: ClipsContext<'_>,
        area: Rect,
        open: Option<ObjectId>,
        actions: &mut Vec<TimelineAction>,
    ) {
        let theme = &ctx.config.theme;
        let is_open = matches!(self.kind, LaneKind::Object(object) if open == Some(object));
        ui.painter().rect_filled(area, 0.0, theme.panel_bg);
        let id = match self.kind {
            LaneKind::Search { number, .. } => ui.id().with(("track-search", number)),
            LaneKind::Object(object) => ui.id().with(("track-lane", object.value())),
        };
        let response = ui.interact(area, id, Sense::click());
        let label = format!("Track of {}", self.name);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
        self.title(ui, ctx, area, is_open);
        self.trouble_button(ui, ctx, area, actions);

        let clips = ctx.frame.clips_at(area);
        let (start, end) = self.host;
        let whole = Rangef::new(
            ctx.frame.screen_x(ctx.view, start),
            ctx.frame.screen_x(ctx.view, end),
        );
        let seen = Rangef::new(whole.min.max(clips.left()), whole.max.min(clips.right()));
        if seen.span() > 0.0 {
            self.strip(ui, ctx, area, seen, is_open);
            self.marks(ui, ctx, area, seen);
        }
        match self.kind {
            LaneKind::Search { number, stage } => {
                self.progress(ui, ctx, area, seen, (number, stage), actions);
            }
            LaneKind::Object(object) => {
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                if response.clicked()
                    && let Some(pointer) = response.interact_pointer_pos()
                {
                    let on_strip = seen.contains(pointer.x);
                    // По названию путь показывают и убирают, по полоске — чинят это место.
                    actions.push(TimelineAction::Track(match (on_strip, is_open) {
                        (true, _) => TrackRequest::Fix(object),
                        (false, true) => TrackRequest::Close,
                        (false, false) => TrackRequest::Open(object),
                    }));
                    if on_strip {
                        let at = ctx.frame.time_at_screen_x(ctx.view, pointer.x);
                        let seek = TransportAction::Seek(at);
                        actions.push(TimelineAction::Transport(seek));
                    }
                }
            }
        }
    }

    fn title(&self, ui: &mut Ui, ctx: ClipsContext<'_>, area: Rect, is_open: bool) {
        let theme = &ctx.config.theme;
        let header = ctx
            .frame
            .header()
            .intersect(area)
            .shrink2(Vec2::new(TITLE_MARGIN, 0.0));
        if !header.is_positive() {
            return;
        }
        let ink = if is_open {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        let icon = Pos2::new(header.left() + ICON / 2.0, header.center().y);
        let icon = Rect::from_center_size(icon, Vec2::splat(ICON));
        draw_icon(ui.painter(), icon, IconKind::Target, ink);
        let taken = if self.troubles > 0 {
            TROUBLE_WIDTH
        } else {
            0.0
        };
        let place = header
            .with_min_x(icon.right() + TITLE_MARGIN / 2.0)
            .with_max_x(header.right() - taken);
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            let text = if is_open {
                fonts::strong(self.name.as_str(), 11.0, ink)
            } else {
                egui::RichText::new(self.name.as_str())
                    .size(11.0)
                    .color(ink)
            };
            ui.horizontal_centered(|ui| ui.add(Label::new(text).truncate().selectable(false)));
        });
    }

    /// «3 ›»: сколько плохих мест и переход к следующему.
    fn trouble_button(
        &self,
        ui: &Ui,
        ctx: ClipsContext<'_>,
        area: Rect,
        actions: &mut Vec<TimelineAction>,
    ) {
        let LaneKind::Object(object) = self.kind else {
            return;
        };
        let header = ctx.frame.header().intersect(area);
        if self.troubles == 0 || header.width() < TROUBLE_WIDTH * 2.0 {
            return;
        }
        let place = header.with_min_x(header.right() - TROUBLE_WIDTH);
        let id = ui.id().with(("next-trouble", object.value()));
        let response = ui.interact(place, id, Sense::click());
        let name = format!("Next problem of {}", self.name);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        let response = response.leads_to(&["player.seek"]);
        let theme = &ctx.config.theme;
        let font = FontId::proportional(11.0);
        let text = format!("{} ›", self.troubles);
        ui.painter().text(
            place.center(),
            Align2::CENTER_CENTER,
            text,
            font,
            theme.accent,
        );
        let hint = "Go to the next place where the tracker was not sure";
        let response = response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(hint);
        if response.clicked() {
            actions.push(TimelineAction::Track(TrackRequest::NextTrouble(object)));
        }
    }

    /// Ромбы на кадрах, которые поправил человек.
    fn marks(&self, ui: &Ui, ctx: ClipsContext<'_>, area: Rect, seen: Rangef) {
        let theme = &ctx.config.theme;
        let middle = area.center().y;
        for at in &self.marks {
            let x = ctx.frame.screen_x(ctx.view, *at);
            if !seen.contains(x) {
                continue;
            }
            let corners = [(0.0, -MARK), (MARK, 0.0), (0.0, MARK), (-MARK, 0.0)]
                .map(|(dx, dy)| Pos2::new(x + dx, middle + dy));
            let border = Stroke::new(1.0, theme.lane_bg);
            let shape = Shape::convex_polygon(corners.to_vec(), theme.text_primary, border);
            ui.painter().add(shape);
        }
    }

    fn strip(&self, ui: &Ui, ctx: ClipsContext<'_>, area: Rect, seen: Rangef, is_open: bool) {
        let theme = &ctx.config.theme;
        let frame = Rect::from_x_y_ranges(seen, area.y_range().shrink(STRIP_INSET / 2.0));
        ui.painter().rect_filled(frame, 2.0, theme.lane_bg);
        if is_open {
            let border = Stroke::new(1.0, theme.border_control);
            ui.painter()
                .rect_stroke(frame, 2.0, border, StrokeKind::Inside);
        }
        let trust_at = |x: f32| {
            let at = ctx.frame.time_at_screen_x(ctx.view, x);
            let last = Time::from_ticks(self.host.1.ticks() - 1);
            let shown = self.shown.as_ref()?;
            let at = at.max(self.host.0).min(last);
            let trust = shown.trust_at(at)?;
            let is_tilt_lost = self.needs_surface && !shown.is_surface_sure_at(at);
            Some(match trust {
                Trust::Sure if is_tilt_lost => Trust::Doubtful,
                _ => trust,
            })
        };
        let inner = seen.shrink(STRIP_INSET.min(seen.span() / 2.0));
        let count = (inner.span() / STEP).ceil().max(1.0) as usize;
        let mut from = inner.min;
        let mut trust = trust_at(from);
        for step in 1..=count {
            let x = (inner.min + step as f32 * STEP).min(inner.max);
            let next = trust_at(x);
            if next != trust || step == count {
                let piece = Rangef::new(from, x);
                self.piece(ui, ctx, piece, area.center().y, trust);
                (from, trust) = (x, next);
            }
        }
    }

    fn piece(&self, ui: &Ui, ctx: ClipsContext<'_>, x: Rangef, middle: f32, trust: Option<Trust>) {
        let theme = &ctx.config.theme;
        let bar = |x: Rangef, height: f32, ink| {
            let y = Rangef::new(middle - height / 2.0, middle + height / 2.0);
            ui.painter()
                .rect_filled(Rect::from_x_y_ranges(x, y), 1.0, ink);
        };
        match trust {
            Some(Trust::Sure) => bar(x, STRIP_HEIGHT, theme.text_primary),
            Some(Trust::Doubtful) => bar(x, STRIP_HEIGHT, theme.accent),
            Some(Trust::Hidden) => {
                let dashes = (x.span() / (DASH * 2.0)).ceil() as usize;
                for dash in 0..dashes {
                    let left = x.min + dash as f32 * DASH * 2.0;
                    let dash = Rangef::new(left, (left + DASH).min(x.max));
                    bar(dash, STRIP_HEIGHT, theme.text_disabled);
                }
            }
            None => bar(x, UNKNOWN_HEIGHT, theme.text_disabled),
        }
    }

    /// Как идёт поиск и что с ним можно сделать: посередине видимой части полоски.
    fn progress(
        &self,
        ui: &mut Ui,
        ctx: ClipsContext<'_>,
        area: Rect,
        seen: Rangef,
        (number, stage): (u64, SearchStage),
        actions: &mut Vec<TimelineAction>,
    ) {
        if seen.span() <= 0.0 {
            return;
        }
        let theme = &ctx.config.theme;
        let font = FontId::proportional(11.0);
        let painter = ui.painter().clone();
        let layout = |text: String, ink| painter.layout_no_wrap(text, font.clone(), ink);
        let cancel = ("Cancel", "Cancel tracking", TrackRequest::Cancel(number));
        let (status, choices) = match stage {
            SearchStage::Looking(share) => {
                let percent = (share * 100.0).floor();
                (format!("Tracking… {percent}%"), vec![cancel])
            }
            SearchStage::OtherVideo => {
                let anyway = TrackRequest::SearchAnyway(number);
                let here = ("Track here", "Track in the new video", anyway);
                ("Another video now".to_owned(), vec![here, cancel])
            }
        };
        let status = layout(status, theme.text_primary);
        let choices: Vec<_> = choices
            .into_iter()
            .map(|(text, name, request)| (layout(text.to_owned(), theme.accent), name, request))
            .collect();
        let widths = choices
            .iter()
            .map(|(text, ..)| text.size().x + PLATE_MARGIN);
        let width = status.size().x + widths.sum::<f32>() + PLATE_MARGIN * 2.0;
        let size = Vec2::new(width, status.size().y + 4.0);
        let middle = Pos2::new(seen.center(), area.center().y);
        let plate = Align2::CENTER_CENTER.anchor_size(middle, size);
        painter.rect_filled(plate, 2.0, theme.lane_bg);
        let left = plate.min + Vec2::new(PLATE_MARGIN, 2.0);
        let mut next = left + Vec2::new(status.size().x + PLATE_MARGIN, 0.0);
        painter.galley(left, status, theme.text_primary);
        for (text, name, request) in choices {
            let button = Rect::from_min_size(next, text.size());
            next.x += text.size().x + PLATE_MARGIN;
            painter.galley(button.min, text, theme.accent);
            let id = ui.id().with((name, number));
            let response = ui.interact(button.expand(PLATE_MARGIN / 2.0), id, Sense::click());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
            let response = response.leads_to(match request {
                TrackRequest::Cancel(_) => &["job.cancel"],
                _ => &["tracking.object.search"],
            });
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                actions.push(TimelineAction::Track(request));
            }
        }
    }
}
