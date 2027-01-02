//! Меню под «+»: плитки готовых движений. Пока мышь стоит на плитке, движение играет на ней и на
//! самом клипе в просмотре; воспроизведение при этом не включается, и звука нет.
use super::{MotionRows, audition, physics, tile_art};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    library::DEFAULT_TRANSITION_DURATION,
    model::{
        creative::EffectKind,
        ear::{Ear, EarSource, PitchRange},
        ids::ClipId,
        motion::{
            Cycle, CycleKind, Edge, Edges, FOLLOW_SOUND, MotionKind, MotionPlace, MoveOrder,
            MovePreset, Subject, TextUnit, TravelPreset,
        },
        physics::{LinkKind, PhysicsRole},
        project::Clip,
        time::{TICKS_PER_SECOND, Time},
    },
    state::effect_tile::TileKey,
    theme::shape::CONTROL_RADIUS,
    ui::{
        inspector::{SpreadRequest, live_preview::LivePreview},
        left_library::paint_effect,
    },
    widgets::segmented::segmented,
};
use effect_catalog::Effect;
use egui::{
    Align2, FontId, Id, Popup, PopupCloseBehavior, Pos2, Rect, Response, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
};
use std::sync::Arc;

const COLUMNS: usize = 3;
const TILE: Vec2 = Vec2::new(94.0, 53.0);
const LABEL_HEIGHT: f32 = 16.0;
const GAP: f32 = 8.0;
/// Место под полосу прокрутки: на плитки она не заходит.
const BAR: f32 = 10.0;
/// Выше меню не растёт: дальше оно прокручивается.
const MOST_HEIGHT: f32 = 420.0;

/// Ровный бит для плитки движения под звук.
const BEAT: Cycle = Cycle {
    kind: CycleKind::Pulse,
    unit: TextUnit::Whole,
    strength: 120.0,
    period: Time::from_ticks(TICKS_PER_SECOND / 2),
    edges: Edges::Bare,
    ear: None,
    order: MoveOrder::Forward,
    crossing: Time::ZERO,
};

/// Вкладка меню.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Motion(MotionPlace),
    Physics,
}

impl Tab {
    const ALL: [Self; 4] = [
        Self::Motion(MotionPlace::In),
        Self::Motion(MotionPlace::During),
        Self::Motion(MotionPlace::Out),
        Self::Physics,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Motion(place) => place.label(),
            Self::Physics => "Physics",
        }
    }
}

/// Движение на плитке. У титра и у картинки ручки разные, поэтому каждому клипу его собирают
/// отдельно.
#[derive(Clone)]
enum Offer {
    Move(Edge, MovePreset),
    Cycle(CycleKind),
    /// Движение под звук. Что слушать, уже выбрано.
    Sound(Box<Ear>),
    Travel(TravelPreset),
    Join(Edge, Arc<Effect>),
}

impl Offer {
    fn label(&self) -> &str {
        match self {
            Self::Move(_, preset) => preset.label(),
            Self::Cycle(kind) => kind.label(),
            Self::Sound(_) => FOLLOW_SOUND,
            Self::Travel(preset) => preset.label(),
            Self::Join(_, effect) => effect.name(),
        }
    }

    fn kind(&self, subject: Subject, usual: Option<Time>) -> MotionKind {
        let kind = match self {
            Self::Move(edge, preset) => MotionKind::Move {
                edge: *edge,
                movement: preset.movement(subject),
            },
            Self::Cycle(kind) => MotionKind::Cycle(Cycle::new(*kind, subject)),
            Self::Sound(ear) => {
                // У слоя эффектов своей картинки нет: под звук меняется его сила.
                let kind = if subject == Subject::Layer {
                    CycleKind::Blink
                } else {
                    CycleKind::Pulse
                };
                MotionKind::Cycle(Cycle::new(kind, subject).heard_by((**ear).clone()))
            }
            Self::Travel(preset) => MotionKind::Travel(preset.travel(subject)),
            Self::Join(edge, effect) => MotionKind::Join {
                edge: *edge,
                duration: DEFAULT_TRANSITION_DURATION,
                effect: EffectKind::from(effect),
            },
        };
        match usual {
            Some(length) => kind.with_length(length),
            None => kind,
        }
    }
}

pub(super) fn show(button: &Response, rows: &mut MotionRows<'_, '_>, subject: Subject) {
    let id = Id::new("animate-menu-place");
    Popup::menu(button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            menu.set_width(TILE.x * COLUMNS as f32 + GAP * (COLUMNS as f32 - 1.0) + BAR);
            let offers_physics = physics::fits(rows.selection);
            let tabs = Tab::ALL.map(|tab| (tab, tab.label()));
            // Звуку, слою и силе падать нечем: вкладки у них нет.
            let tabs = if offers_physics {
                &tabs[..]
            } else {
                &tabs[..3]
            };
            let mut tab = menu
                .data(|kept| kept.get_temp(id))
                .filter(|tab| tabs.iter().any(|(known, _)| known == tab))
                .unwrap_or(Tab::Motion(MotionPlace::In));
            deed::leading(menu, deed::STAYS_HERE, |menu| {
                segmented(menu, tabs, &mut tab, rows.config)
            });
            menu.data_mut(|kept| kept.insert_temp(id, tab));
            menu.add_space(4.0);
            // Вкладки одной высоты — по самой полной: иначе меню перескочило бы из-под мыши на другую
            // сторону кнопки.
            let heights = MotionPlace::ALL.map(|place| tab_height(rows, subject, place));
            let height = heights.into_iter().fold(0.0, f32::max).min(MOST_HEIGHT);
            ScrollArea::vertical()
                .max_height(height)
                // Меню помнит высоту прошлой вкладки: без этого после короткой длинная не раскрылась бы.
                .min_scrolled_height(height)
                .show(menu, |list| {
                    list.set_min_height(height);
                    match tab {
                        Tab::Motion(place) => offers(list, rows, subject, place),
                        Tab::Physics => physics_offers(list, rows),
                    }
                });
        });
}

/// Плитки физики.
fn physics_offers(ui: &mut Ui, rows: &mut MotionRows<'_, '_>) {
    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
    /// Плиток в ряду столько же, сколько на соседних вкладках.
    const COLUMNS: usize = 3;
    for row in physics::offered(rows.selection).chunks(COLUMNS) {
        physics_row(ui, rows, row);
    }
}

fn physics_row(ui: &mut Ui, rows: &mut MotionRows<'_, '_>, roles: &[(PhysicsRole, &str)]) {
    ui.horizontal(|ui| {
        for (role, name) in roles.iter().copied() {
            let size = TILE + Vec2::new(0.0, LABEL_HEIGHT);
            let (place, response) = ui.allocate_exact_size(size, Sense::click());
            let label = format!("Physics: {name}");
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
            let response = response.leads_to(&["physics.add", "physics.set"]);
            let playing = response.hovered().then(|| watched_for(ui, response.id));
            let art = Rect::from_min_size(place.min, TILE);
            let painter = ui.painter().with_clip_rect(art.intersect(ui.clip_rect()));
            tile_art::paint_fall(&painter, art, role, playing, rows.config);
            frame_tile(ui, &response, art, name, playing.is_some(), rows.config);
            if playing.is_some() {
                ui.ctx().request_repaint();
            }
            let hint = match role {
                PhysicsRole::Obstacle => "Stays where it is, and others hit it",
                PhysicsRole::Inside => "What is inside falls together with everything around",
                PhysicsRole::Soft => "Falls, squashes and springs back",
                PhysicsRole::Cloth => "Hangs, flies in the wind and folds",
                PhysicsRole::Brittle => "Falls whole and shatters from a hard hit",
                PhysicsRole::Link(LinkKind::Rope) => "Hangs, swings and holds what you tie to it",
                PhysicsRole::Link(LinkKind::Spring) => "Pulls and pushes what you tie to it",
                _ => "Falls, rolls and hits others",
            };
            if response.on_hover_text(hint).clicked() {
                physics::turn_on(rows.selection, role, rows.edits);
                ui.close();
            }
        }
    });
}

/// Рамка плитки и её подпись.
fn frame_tile(
    ui: &Ui,
    response: &Response,
    art: Rect,
    name: &str,
    is_playing: bool,
    config: &AppConfig,
) {
    let theme = &config.theme;
    let edge = if is_playing || response.has_focus() {
        theme.focus_ring
    } else {
        theme.field_border
    };
    let stroke = Stroke::new(1.0, edge);
    ui.painter()
        .rect_stroke(art, CONTROL_RADIUS, stroke, StrokeKind::Inside);
    ui.painter().text(
        Pos2::new(art.center().x, art.bottom() + LABEL_HEIGHT / 2.0),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(10.0),
        theme.text_secondary,
    );
}

/// Высота вкладки без прокрутки.
fn tab_height(rows: &MotionRows<'_, '_>, subject: Subject, place: MotionPlace) -> f32 {
    let height = |tiles: usize| tiles.div_ceil(COLUMNS) as f32 * (TILE.y + LABEL_HEIGHT + GAP);
    height(ready(rows, subject, place).len()) + height(joins(rows, subject, place).len())
}

/// Переходы каталога, которым есть место на этом краю.
fn joins(rows: &MotionRows<'_, '_>, subject: Subject, place: MotionPlace) -> Vec<Offer> {
    let Some(edge) = place
        .edge()
        .filter(|_| !matches!(subject, Subject::Layer | Subject::Group))
    else {
        return Vec::new();
    };
    let joins = rows.panel.tools.library.transitions();
    joins
        .map(|effect| Offer::Join(edge, Arc::clone(effect)))
        .collect()
}

fn ready(rows: &MotionRows<'_, '_>, subject: Subject, place: MotionPlace) -> Vec<Offer> {
    match place.edge() {
        Some(edge) => MovePreset::for_subject(subject)
            // В составном клипе из одного видео рисовать нечего.
            .filter(|preset| *preset != MovePreset::Draw || draws_itself(rows))
            .map(|preset| Offer::Move(edge, preset))
            .collect(),
        None => {
            let travels = TravelPreset::ALL.map(Offer::Travel);
            let cycles = CycleKind::ALL.map(Offer::Cycle);
            let all = [sound(rows)].into_iter().chain(travels).chain(cycles);
            all.filter(|offer| offer.kind(subject, None).suits(subject))
                .collect()
        }
    }
}

fn offers(ui: &mut Ui, rows: &mut MotionRows<'_, '_>, subject: Subject, place: MotionPlace) {
    let ready = ready(rows, subject, place);
    grid(ui, rows, subject, &ready);
    let joins = joins(rows, subject, place);
    if joins.is_empty() {
        return;
    }
    rows.edits.shows_effect_tiles = true;
    ui.add_space(4.0);
    ui.colored_label(rows.config.theme.text_secondary, "Transitions");
    grid(ui, rows, subject, &joins);
}

/// Есть ли среди выделенного фигура или графика.
fn draws_itself(rows: &MotionRows<'_, '_>) -> bool {
    let document = rows.selection.document();
    rows.selection.clips().any(|clip| {
        let is_graphic = clip.compound().is_some_and(|id| document.is_graphic(id));
        clip.shape().is_some() || is_graphic
    })
}

/// Движение под звук, который есть под клипом. Под бас его просят чаще всего.
fn sound(rows: &MotionRows<'_, '_>) -> Offer {
    let sound = rows.panel.sound;
    let first = rows.selection.clips().next().map(Clip::id);
    let from = first.map_or(EarSource::Everything, |clip| {
        rows.selection.document().sound_under(clip, &sound.music)
    });
    Offer::Sound(Box::new(Ear::new(from, sound.borders.of(PitchRange::Bass))))
}

fn grid(ui: &mut Ui, rows: &mut MotionRows<'_, '_>, subject: Subject, offers: &[Offer]) {
    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
    for line in offers.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            for offer in line {
                tile(ui, rows, subject, offer);
            }
        });
    }
}

fn tile(ui: &mut Ui, rows: &mut MotionRows<'_, '_>, subject: Subject, offer: &Offer) {
    let size = TILE + Vec2::new(0.0, LABEL_HEIGHT);
    let (place, response) = ui.allocate_exact_size(size, Sense::click());
    // Slide есть и среди движений, и среди переходов: на слух их различает первое слово.
    let name = match offer {
        Offer::Join(..) => format!("Transition: {}", offer.label()),
        _ => format!("Animate: {}", offer.label()),
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    let response = response.leads_to(rows.led(&["motion.add"]));
    if !ui.is_rect_visible(place) {
        return;
    }
    let usual = rows.panel.usual_length;
    let kind = offer.kind(subject, usual);
    let playing = response.hovered().then(|| watched_for(ui, response.id));
    let art = Rect::from_min_size(place.min, TILE);
    let painter = ui.painter().with_clip_rect(art.intersect(ui.clip_rect()));
    match offer {
        Offer::Join(_, effect) => {
            let drawn = rows.panel.tiles.get(&TileKey::Effect(effect.fingerprint()));
            paint_effect(&painter, art, drawn, rows.config);
        }
        Offer::Sound(_) => {
            // На плитке звука нет: она показывает, каким движение бывает под ровный бит.
            let beat = MotionKind::Cycle(BEAT);
            tile_art::paint(&painter, art, (&beat, subject), playing, rows.config);
        }
        _ => tile_art::paint(&painter, art, (&kind, subject), playing, rows.config),
    }
    let is_playing = playing.is_some();
    frame_tile(ui, &response, art, offer.label(), is_playing, rows.config);
    if response.clicked() {
        add(ui, rows, offer, usual);
        ui.close();
        return;
    }
    if let Some(seconds) = playing {
        rows.edits.preview = Some(preview(rows, offer, usual, seconds));
        ui.ctx().request_repaint();
    }
}

/// Что на какой из выделенных клипов кладёт плитка.
fn wanted(
    rows: &MotionRows<'_, '_>,
    offer: &Offer,
    usual: Option<Time>,
) -> Vec<(ClipId, MotionKind)> {
    let clips = rows.selection.clips();
    clips
        .filter_map(|clip| Some((clip.id(), offer.kind(clip.motion_subject()?, usual))))
        .collect()
}

/// Сколько секунд мышь стоит на этой плитке.
fn watched_for(ui: &Ui, tile: Id) -> f64 {
    let id = Id::new("animate-watched-tile");
    let now = ui.input(|input| input.time);
    let known = ui.data(|kept| kept.get_temp::<(Id, f64)>(id));
    let since = known.filter(|(known, _)| *known == tile);
    let (_, since) = since.unwrap_or((tile, now));
    ui.data_mut(|kept| kept.insert_temp(id, (tile, since)));
    now - since
}

/// Ставит движение на каждый клип и открывает его ручки.
fn add(ui: &Ui, rows: &mut MotionRows<'_, '_>, offer: &Offer, usual: Option<Time>) {
    rows.edits.spread = Some(SpreadRequest::Motion(wanted(rows, offer, usual)));
    let known = rows.common().map(|motions| {
        let all = motions.as_slice().iter();
        // Новый переход встаёт на место прежнего у того же края, и список не растёт.
        let replaced = |kind: &MotionKind| match (offer, kind) {
            (Offer::Join(edge, _), MotionKind::Join { edge: own, .. }) => edge == own,
            _ => false,
        };
        all.filter(|motion| !replaced(motion.kind())).count()
    });
    super::open(ui, known);
    // Плеер стоит мимо клипа, и под мышью движения не было видно: оно проигрывается сразу.
    let clip = rows.selection.single_clip();
    if let Some(clip) = clip.filter(|clip| !clip.timeline().contains(rows.selection.playhead()))
        && let Some(subject) = clip.motion_subject()
    {
        rows.edits.play = Some(audition::sample_of(&offer.kind(subject, usual), clip));
    }
}

/// Показ движения на самих клипах. Прочие движения на это время сняты: видно одно новое.
fn preview(
    rows: &MotionRows<'_, '_>,
    offer: &Offer,
    usual: Option<Time>,
    seconds: f64,
) -> LivePreview {
    // Показывают то, что случится: на клипах, которым движение не достанется, его нет и под мышью.
    let wanted = wanted(rows, offer, usual);
    let clips: Vec<_> = wanted.iter().map(|(clip, _)| *clip).collect();
    let document = rows.selection.document();
    let receivers = document.motion_receivers(&clips, &wanted, &[]);
    let is_several = receivers.is_several();
    let part = |clip: &Clip| -> Option<(ClipId, MotionKind, Time)> {
        if is_several && !receivers.clips.contains(&clip.id()) {
            return None;
        }
        let kind = offer.kind(clip.motion_subject()?, usual);
        let moment = audition::moment(&kind, seconds, clip.duration());
        let now = clip.local_time(rows.selection.playhead());
        let ahead = Time::from_ticks(moment.ticks() - now.ticks());
        Some((clip.id(), kind, ahead))
    };
    LivePreview::Motion(rows.selection.clips().filter_map(part).collect())
}
