//! Пятый перебор: вещь выбрали, а потом она ушла с экрана. Чего не видно, того Delete не трогает, и прежний выбор на его место не встаёт.
use super::{Bench, Kind, TABLE, row};
use crate::{
    app::editing_tests::seconds,
    editor::EditorCommand,
    library::LibraryTab,
    model::keyframe::StyleParameter,
    state::key_desk::KeyView,
    workspace::{PanelId, scopes::ScopeSettings},
};
use egui::{Key, Modifiers};

/// Дорога, после которой выбранного на экране нет.
type Road = (&'static str, fn(&mut Bench));

const NO_TIMELINE: Road = ("спрятали таймлайн", |bench| {
    bench.fold(PanelId::Timeline);
});
/// Инспектор показывает открытую часть клипа и тогда, когда курсор плеера стоит в стороне.
const NO_FRAME: Road = (
    "увели курсор и спрятали инспектор",
    |bench| {
        bench.window.seek(1.0);
        bench.fold(PanelId::Inspector);
    },
);
const OTHER_TAB: Road = ("открыли другую вкладку", |bench| {
    let library = &mut bench.app().state.library;
    library.select_tab(LibraryTab::Effects);
});
const LIBRARY: [Road; 4] = [
    ("спрятали библиотеку", |bench| {
        bench.fold(PanelId::Library);
    }),
    OTHER_TAB,
    ("на её месте приборы", |bench| {
        let settings = ScopeSettings {
            open: true,
            ..bench.app().workspace.memory().scopes
        };
        bench.app().workspace.set_scopes(settings);
    }),
    ("искали другое", |bench| {
        bench.app().state.library.query.search = "ничего похожего".to_owned();
    }),
];

/// Как вещь уходит с экрана. Новый вид выбора без ответа здесь не соберётся.
fn roads(kind: Kind) -> &'static [Road] {
    match kind {
        Kind::Nothing => &[],
        // Без таймлайна клип видно, пока он на кадре: рамка подсвечена.
        Kind::Clips => &[(
            "спрятали таймлайн и увели курсор",
            |bench| {
                bench.window.seek(1.0);
                bench.fold(PanelId::Timeline);
            },
        )],
        Kind::Transition | Kind::Marker | Kind::Range | Kind::TableCells => &[NO_TIMELINE],
        Kind::Keys => &[
            NO_TIMELINE,
            ("свернули ряды", |bench| {
                bench.app().state.toggle_key_panel();
            }),
            ("открыли другую кривую", |bench| {
                let clip = bench.hosts.path;
                let parameter = StyleParameter::Rotation.into();
                bench.run(EditorCommand::SetClipKeyframe {
                    clip,
                    parameter,
                    at: seconds(1.0),
                    value: 10.0.into(),
                });
                let keys = &mut bench.app().state.timeline.keys;
                keys.view = KeyView::Curves;
                keys.active = Some(parameter);
            }),
        ],
        Kind::Notes => &[
            NO_TIMELINE,
            ("свернули сетку", |bench| {
                bench.app().state.timeline.notes.choices.open = false;
            }),
        ],
        Kind::Mask
        | Kind::MaskPoint
        | Kind::Contour
        | Kind::Pin
        | Kind::Zone
        | Kind::Force
        | Kind::Knot => &[NO_FRAME],
        Kind::PenPath => &[OTHER_TAB],
        // Предмет подсвечен ещё и полоской под клипом.
        Kind::Tracked => &[("спрятали всё, где он есть", |bench| {
            bench.window.seek(1.0);
            bench.fold(PanelId::Inspector);
            bench.fold(PanelId::Timeline);
        })],
        Kind::Effect => &[
            ("спрятали инспектор", |bench| {
                bench.fold(PanelId::Inspector);
            }),
            (
                "открыли другую вкладку инспектора",
                |bench| {
                    bench.window.open_inspector_tab("Shape");
                },
            ),
        ],
        Kind::Words | Kind::Card | Kind::TableCard | Kind::CompoundCard | Kind::ImportCard => {
            &LIBRARY
        }
    }
}

impl Bench {
    fn fold(&mut self, panel: PanelId) {
        self.app().workspace.toggle_panel(panel);
    }

    /// Всё, что прятали, снова на местах.
    fn unfold(&mut self) {
        for panel in PanelId::ALL {
            self.app().workspace.show_panel(panel);
        }
        let app = self.app();
        let scopes = ScopeSettings {
            open: false,
            ..app.workspace.memory().scopes
        };
        app.workspace.set_scopes(scopes);
        app.state.timeline.keys.open();
        app.state.timeline.keys.view = KeyView::Keys;
        app.state.timeline.notes.choices.open = true;
        app.state.library.query.search.clear();
        self.window.seek(8.0);
    }
}

#[test]
fn delete_leaves_alone_what_is_out_of_sight() {
    let mut bench = Bench::new();
    let before = bench.document().clone();
    let mut wrong = Vec::new();
    for (kind, own) in TABLE {
        for (road, hide) in roads(*kind) {
            (own.choose)(&mut bench);
            bench.window.settle();
            hide(&mut bench);
            bench.window.settle();
            let harm = bench.harm_of_delete().into_iter();
            wrong.extend(harm.map(|harm| format!("{kind:?}, {road}: {harm}")));
            bench.undo_all(&before);
            bench.unfold();
            bench.put_away();
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Щёлкнули и тут же нажали Delete: подсветить выбранное ещё не успели, но выбрал его человек, и стирают его.
#[test]
fn delete_does_not_wait_until_the_choice_is_drawn() {
    let mut bench = Bench::new();
    for kind in [Kind::Marker, Kind::Card] {
        let (own, hosts) = (row(kind), bench.hosts);
        let was = (own.count)(bench.app(), &hosts);
        (own.choose)(&mut bench);
        bench.window.press_at_once(Key::Delete);
        assert_eq!((own.count)(bench.app(), &hosts), was - 1, "{kind:?}");
    }
}

/// Вырезать невидимое тоже нельзя: клипы целы, а окно говорит почему.
#[test]
fn what_is_out_of_sight_is_not_cut() {
    let mut bench = Bench::new();
    for (road, hide) in roads(Kind::Clips) {
        (row(Kind::Clips).choose)(&mut bench);
        bench.window.settle();
        hide(&mut bench);
        bench.window.settle();
        let before = bench.document().clone();
        bench.app().state.last_notice = None;
        bench.window.press(Modifiers::CTRL, Key::X);
        assert!(*bench.document() == before, "{road}");
        assert!(bench.app().clipboard.is_none(), "{road}");
        assert!(bench.app().state.last_notice.is_some(), "{road}");
        bench.unfold();
    }
}
