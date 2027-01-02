//! Привязка к предмету: за чем едет титр, клип или маска и что у предмета перенимает.
use super::former::former_path;
use super::{
    TrackRequest,
    rows::{
        Edits, Home, NumberRowSpec, TALL_ROW_HEIGHT, TypedRange, combo_row, label_column,
        number_row, section_header, segmented_row,
    },
    selection_view::{InspectorSelection, PropertyValue},
    tracks::{TrackPanel, push, search_row},
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        ids::{ClipId, ObjectId},
        project::{Follower, Laying, MaskEdit, TrackFor, TrackingEdit},
        shape::{LineEnd, ShapeBuild},
        time::Time,
        tracking::{Follow, USUAL_SMOOTHING, WhenHidden},
    },
    state::track_tool::VeilView,
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::{SliderScale, toggle_switch_with},
        control::{Availability, Selection},
        menu::{menu_marked_row, menu_row, menu_separator},
    },
};
use egui::{Align, Layout, Ui, Vec2};

/// Дорожки ползунков начинаются чуть правее своей рамки: тумблер стоит с ними в ряд.
const SWITCH_INSET: f32 = 6.0;
const NOTHING: &str = "Nothing";
const TAKEN_BY_SURFACE: &str = "Surface already follows position, size and rotation";
const CORNERS_HINT: &str = "Show where the flat surface is, so the title lies along it";
const FIT_INSIDE_HINT: &str = "Center it on the surface and keep its proportions";
const BEHIND_HINT: &str = "Hands and people that pass in front cover it. \
     Works best on a flat surface without glare";
const MATCH_HINT: &str = "Take the motion blur, softness and light of the footage, \
     as if it was filmed there";
const FILL_HINT: &str = "Stretch it exactly to the four corners";

/// Привязка одного титра, клипа или маски.
#[derive(Clone, Copy)]
pub(super) struct FollowSubject<'a> {
    pub(super) follower: Follower,
    pub(super) follow: Option<&'a Follow>,
}

/// Раздел «Follow» титра или наложенного клипа.
pub(super) fn show_clip_follow(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: TrackPanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(clip) = selection.single_clip().filter(|clip| clip.can_follow()) else {
        return;
    };
    let subject = FollowSubject {
        follower: Follower::Clip(clip.id()),
        follow: clip.follow(),
    };
    if subject.is_offered(panel) {
        section_header(ui, config, "Follow", None, availability);
        subject.show(ui, config, panel, selection.playhead(), availability, edits);
        let Some(shape) = clip
            .shape()
            .filter(|shape| shape.kind().build() == ShapeBuild::Line)
        else {
            return;
        };
        // У линии едет не только она вся, но и каждый её конец отдельно.
        for end in LineEnd::BOTH {
            let subject = FollowSubject {
                follower: Follower::LineEnd {
                    clip: clip.id(),
                    end,
                },
                follow: shape.tie(end),
            };
            // У обоих концов строки одинаковые: без своего имени они нажимались бы вместе.
            ui.push_id(("line-end", end), |ui| {
                subject.show(ui, config, panel, selection.playhead(), availability, edits);
            });
        }
    }
}

impl FollowSubject<'_> {
    /// Рядом есть видео, за предметом которого можно ехать, или привязка уже есть.
    pub(super) fn is_offered(&self, panel: TrackPanel<'_>) -> bool {
        let subject = TrackFor::Follower(self.follower);
        self.follow.is_some() || !panel.document.clips_to_track(subject).is_empty()
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        config: &AppConfig,
        panel: TrackPanel<'_>,
        playhead: Time,
        availability: Availability,
        edits: &mut Edits,
    ) {
        deed::leading(ui, self.led(), |ui| {
            self.choose_object(ui, config, panel, playhead, availability, edits);
        });
        let subject = TrackFor::Follower(self.follower);
        for search in panel
            .tool
            .searches
            .iter()
            .filter(|it| it.subject == subject)
        {
            search_row(ui, config, search, edits);
        }
        let Some(follow) = self.follow else {
            return;
        };
        // О маске это сказано у её заголовка: его видно и у закрытой.
        if !matches!(self.follower, Follower::Mask { .. }) {
            former_path(ui, config, panel, follow.object, availability, edits);
        }
        let mut wanted = *follow;
        if let Follower::LineEnd { .. } = self.follower {
            // Конец — это точка: перенять размер и поворот ей нечем.
            self.show_manner(ui, config, &mut wanted, availability, edits);
            if wanted != *follow {
                self.set(Some(wanted), playhead, edits);
            }
            return;
        }
        // Поверхность ведёт и место, и размер, и поворот сразу: по отдельности их не выбрать.
        let parts = if follow.surface {
            Availability::disabled(TAKEN_BY_SURFACE)
        } else {
            availability
        };
        for (label, is_on) in [
            ("Position", &mut wanted.position),
            ("Size", &mut wanted.size),
            ("Rotation", &mut wanted.rotation),
        ] {
            if switch_row(ui, config, label, *is_on || follow.surface, parts) {
                *is_on = !*is_on;
            }
        }
        // Маска остаётся плоской: у её ручек перспективы нет.
        if matches!(self.follower, Follower::Clip(_)) {
            if switch_row(ui, config, "Surface", follow.surface, availability) {
                wanted.surface = !follow.surface;
            }
            if follow.surface {
                corners_row(ui, config, panel, follow.object, availability, edits);
                lay_row(ui, config, self.follower.clip(), availability, edits);
                let behind = ui.scope(|ui| {
                    switch_row(ui, config, "Go behind", follow.goes_behind, availability)
                });
                if behind.inner {
                    wanted.goes_behind = !follow.goes_behind;
                }
                behind.response.on_hover_text(BEHIND_HINT);
                let matches = ui.scope(|ui| {
                    switch_row(
                        ui,
                        config,
                        "Match footage",
                        follow.matches_footage,
                        availability,
                    )
                });
                if matches.inner {
                    wanted.matches_footage = !follow.matches_footage;
                }
                matches.response.on_hover_text(MATCH_HINT);
                veil_note(ui, config, &panel.tool.veil);
            }
        }
        self.show_manner(ui, config, &mut wanted, availability, edits);
        if wanted != *follow {
            self.set(Some(wanted), playhead, edits);
        }
    }

    /// Насколько гладко едет привязанное и что с ним, пока предмета не видно.
    fn show_manner(
        &self,
        ui: &mut Ui,
        config: &AppConfig,
        wanted: &mut Follow,
        availability: Availability,
        edits: &mut Edits,
    ) {
        let smooth = number_row(
            ui,
            config,
            NumberRowSpec {
                label: "Smooth",
                id_salt: "follow-smooth",
                range: 0.0..=100.0,
                typed: TypedRange::AsSlider,
                suffix: "%",
                decimals: 0,
                step: 1.0,
                scale: SliderScale::Linear,
                home: Home::At(USUAL_SMOOTHING),
            },
            PropertyValue::Single(wanted.smoothing),
            availability,
            &mut edits.drag,
        );
        wanted.smoothing = smooth.value.unwrap_or(wanted.smoothing);
        when_hidden_row(ui, config, &mut wanted.when_hidden, availability);
    }

    /// Имя языка, которым привязывают: у маски, конца линии и кадра они свои.
    const fn led(&self) -> &'static [&'static str] {
        match self.follower {
            Follower::Clip(_) => &["tracking.follow"],
            // Отпускают маску настройкой: ехать ей больше не за кем.
            Follower::Mask { .. } => &["mask.follow", "mask.set"],
            Follower::LineEnd { .. } => &["tracking.hold_line_end"],
            Follower::Frame(_) => &["clip.set_steadiness"],
        }
    }

    fn choose_object(
        &self,
        ui: &mut Ui,
        config: &AppConfig,
        panel: TrackPanel<'_>,
        playhead: Time,
        availability: Availability,
        edits: &mut Edits,
    ) {
        let objects = panel.document.tracked_objects();
        let current = self.follow.map(|follow| follow.object);
        let shown = current.and_then(|object| objects.get(object));
        let shown = shown.map_or(NOTHING, |object| object.name());
        let label = match self.follower {
            Follower::LineEnd {
                end: LineEnd::Start,
                ..
            } => "Start follows",
            Follower::LineEnd {
                end: LineEnd::Finish,
                ..
            } => "End follows",
            Follower::Clip(_) | Follower::Mask { .. } | Follower::Frame(_) => "Follows",
        };
        combo_row(ui, config, label, shown, availability, |menu| {
            if menu_marked_row(menu, NOTHING, current.is_none(), config).clicked() {
                self.set(None, playhead, edits);
            }
            for object in panel.document.objects_near(self.follower) {
                let is_current = current == Some(object.id());
                let row = menu_marked_row(menu, object.name(), is_current, config);
                if row.clicked() && !is_current {
                    self.follow_object(panel, object.id(), playhead, edits);
                }
            }
            menu_separator(menu, config);
            if menu_row(menu, "Track an object…", config).clicked() {
                let subject = TrackFor::Follower(self.follower);
                edits.track = Some(TrackRequest::Draw(subject));
            }
        });
    }

    /// Привязывает к другому предмету, не сдвигая с места.
    fn follow_object(
        &self,
        panel: TrackPanel<'_>,
        object: ObjectId,
        playhead: Time,
        edits: &mut Edits,
    ) {
        let document = panel.document;
        let Some(fresh) =
            document.follow_from_here(self.follower, object, playhead, document.knowledge())
        else {
            return;
        };
        // Что перенимать, человек уже решил: меняется только сам предмет.
        let follow = self.follow.map_or(fresh, |known| Follow {
            object: fresh.object,
            home: fresh.home,
            home_corners: fresh.home_corners,
            ..*known
        });
        self.set(Some(follow), playhead, edits);
    }

    fn set(&self, follow: Option<Follow>, seen_at: Time, edits: &mut Edits) {
        match self.follower {
            // Кадр держится за предмет стабилизацией: у неё свой раздел.
            Follower::Frame(_) => {}
            Follower::Clip(clip) => push(
                edits,
                TrackingEdit::Follow {
                    clip,
                    follow,
                    seen_at,
                },
            ),
            Follower::LineEnd { clip, end } => push(
                edits,
                TrackingEdit::HoldEnd {
                    clip,
                    end,
                    follow,
                    seen_at,
                },
            ),
            Follower::Mask { clip, mask } => {
                let edit = MaskEdit::Follow {
                    mask,
                    follow,
                    seen_at,
                };
                edits
                    .commands
                    .push(EditorCommand::EditClipMask { clip, edit });
            }
        }
    }
}

/// Выключатель одного свойства. `true` — его переключили.
fn switch_row(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    is_on: bool,
    availability: Availability,
) -> bool {
    // Такие же подписи есть у ручек самого клипа.
    let name = format!("Follow {}", label.to_lowercase());
    let row = ui.horizontal(|row| {
        label_column(row, label, config);
        row.add_space(SWITCH_INSET);
        let state = Selection::of(is_on);
        toggle_switch_with(row, state, &name, availability, config).clicked()
    });
    row.inner
}

/// Где у предмета плоская поверхность: углы ставят прямо на картинке.
fn corners_row(
    ui: &mut Ui,
    config: &AppConfig,
    panel: TrackPanel<'_>,
    object: ObjectId,
    availability: Availability,
    edits: &mut Edits,
) {
    let is_fitting = panel.tool.fitted_object() == Some(object);
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Corners", config);
        row.add_space(SWITCH_INSET);
        let known = panel.document.tracked_objects().get(object);
        let is_fitted = known.is_some_and(|object| !object.surface().is_empty());
        let label = if is_fitted {
            "Adjust…"
        } else {
            "Fit to surface…"
        };
        let look = ButtonLook::Raised;
        let button = labelled_button(row, None, label, look, availability, config);
        let button = button.stays_here().on_hover_text(CORNERS_HINT);
        if button.clicked() && !is_fitting {
            edits.track = Some(TrackRequest::Fit(object));
        }
    });
}

/// Как идёт счёт того, что видно на поверхности: что её закрывает и как она снята.
fn veil_note(ui: &mut Ui, config: &AppConfig, veil: &VeilView) {
    let text = match veil {
        VeilView::Settled => return,
        VeilView::Working(share) => {
            format!("Studying the surface… {:.0}%", share * 100.0)
        }
        VeilView::Failed(reason) => reason.clone(),
    };
    ui.colored_label(config.theme.text_secondary, text);
}

/// Поставить клип на поверхность одним нажатием: целиком внутрь или ровно по углам.
fn lay_row(
    ui: &mut Ui,
    config: &AppConfig,
    clip: ClipId,
    availability: Availability,
    edits: &mut Edits,
) {
    let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Place", config);
        row.add_space(SWITCH_INSET);
        for (label, hint, laying) in [
            ("Fit inside", FIT_INSIDE_HINT, Laying::Inside),
            ("Fill surface", FILL_HINT, Laying::Fill),
        ] {
            let look = ButtonLook::Raised;
            let button = labelled_button(row, None, label, look, availability, config)
                .leads_to(&["tracking.lay"]);
            if button.on_hover_text(hint).clicked() {
                edits.track = Some(TrackRequest::Lay(clip, laying));
            }
        }
    });
}

fn when_hidden_row(
    ui: &mut Ui,
    config: &AppConfig,
    choice: &mut WhenHidden,
    availability: Availability,
) {
    let choices = [
        (WhenHidden::Fade, "Fade"),
        (WhenHidden::Wait, "Wait"),
        (WhenHidden::Continue, "Keep"),
    ];
    *choice = segmented_row(ui, config, "When hidden", &choices, *choice, availability);
}
