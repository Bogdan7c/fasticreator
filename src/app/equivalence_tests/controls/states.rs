//! Окно во всех своих состояниях: на каждой вкладке, с каждым открытым окошком, с каждым клипом образцового проекта.
use super::{
    around,
    screen::{Control, controls},
};
use crate::{
    app::{
        editing_tests::Window,
        equivalence_tests::intents::choose_beside,
        sample_desk,
        speech_edit_tests::{FIRST, click_word, heard},
        tracking_desk,
    },
    editor::DocumentOrigin,
    library::{CardKey, LibraryTab},
    model::{
        ids::ClipId,
        project::{ClipContent, Project, SequenceId, TrackKind},
    },
    preferences::{
        SettingsPage,
        tree::{put, settings_of, tree_of},
    },
    state::{
        key_desk::KeyView,
        row_maker::{RowsBecome, TableHalf},
        timeline::TimelineTool,
        title_tool::TextSelection,
    },
    test_support::TempDir,
    workspace::{Setting, every_setting},
};
use crate::{
    model::{ids::EffectId, keyframe::EasingPreset},
    shelves::Content,
    ui::{
        editor_request::{EditorActionRequest, TemplateSave},
        variants::VariantWish,
    },
};
use egui::{Key, Modifiers, PointerButton, Vec2, accesskit::Role};
use operations::demo::{self, Demo};
use protocol::{ObjectId, ShelfItem, ShelfName};
use serde_json::json;
use std::sync::Arc;

/// В таком окне панели видны целиком, без прокрутки: на спрятанное не нажать.
const TALL: Vec2 = Vec2::new(1800.0, 3000.0);

/// Правее этого места в таком окне стоит инспектор.
pub(super) const INSPECTOR_FROM: f32 = 1300.0;

/// С чего начинают.
enum Base {
    /// Образцовый проект.
    Demo,
    /// Он же, но поправленный: какой-то вещи в нём недостаёт.
    Changed(Box<Project>),
    /// Образцовый проект, и на полках у человека что-то уже лежит.
    Stocked,
    /// Окно, которое уже собрали для других проверок: со своим проектом и своими подставными исполнителями.
    Window(fn() -> Window),
}

pub(super) struct State {
    pub(super) name: String,
    base: Base,
    how: Box<dyn Fn(&mut Window) + Send + Sync>,
}

impl State {
    fn new(name: impl Into<String>, how: impl Fn(&mut Window) + Send + Sync + 'static) -> Self {
        Self {
            name: name.into(),
            base: Base::Demo,
            how: Box::new(how),
        }
    }

    fn of(self, base: Base) -> Self {
        Self { base, ..self }
    }

    /// Свежее окно, ещё не приведённое в это состояние.
    pub(super) fn open(&self, demo: &Project, files: &Arc<TempDir>) -> Window {
        let mut window = match &self.base {
            Base::Window(opened) => opened(),
            Base::Stocked => Window::with_shelves(around::empty_shelves(files)),
            Base::Demo | Base::Changed(_) => Window::new(),
        };
        around::stand_in(&mut window, files);
        window.harness.set_size(TALL);
        match &self.base {
            Base::Demo => replace(&mut window, demo),
            Base::Stocked => {
                replace(&mut window, demo);
                window.settle();
                stock(&mut window);
            }
            Base::Changed(project) => replace(&mut window, project),
            Base::Window(_) => {}
        }
        window.settle();
        window
    }

    /// Хватит ли заново открыть проект, чтобы войти в состояние ещё раз. Окно, собранное другими проверками, помнит больше: чужая речь вместе с проектом не
    /// вернётся, и снятое с полки — тоже.
    pub(super) const fn returns(&self) -> bool {
        !matches!(self.base, Base::Window(_) | Base::Stocked)
    }

    /// Приводит в это состояние уже открытое окно.
    pub(super) fn enter(&self, window: &mut Window) {
        // Заново открытый проект помнит, что в библиотеке уже были, какое окошко открывали и что держали в руке.
        let app = window.app();
        app.state.library.select_tab(LibraryTab::Media);
        app.state.settings.close();
        app.close_table();
        app.state.timeline.select_tool(TimelineTool::Select);
        app.state.select_nothing();
        (self.how)(window);
        window.settle();
    }
}

/// Открывает проект заново: правок и истории у него ещё нет.
pub(super) fn replace(window: &mut Window, project: &Project) {
    let document = project.clone();
    window.app().replace_document(document, DocumentOrigin::New);
}

/// Кладёт на полки по вещи каждого вида: оформление титра, кривую, набор эффекта и шаблон графики.
fn stock(window: &mut Window) {
    let project = window.app().document().clone();
    let title = title_of(&project);
    let (dressed, effect) = dressed_of(&project);
    let taken = [
        (ShelfName::TitleStyles, ObjectId::Clip(title.value())),
        (ShelfName::EffectPresets, ObjectId::Effect(effect.value())),
    ];
    let app = window.app();
    for (shelf, from) in taken {
        app.state.select_clip(if shelf == ShelfName::TitleStyles {
            title
        } else {
            dressed
        });
        let taken = app
            .take_for_shelf(shelf, &from, None)
            .expect("есть что класть на полку");
        let effect = taken.effect.map(|id| id.as_str().to_owned());
        let item = ShelfItem {
            effect,
            name: "Своё".to_owned(),
        };
        app.put_in_list(item, taken.content, "");
    }
    let curve = ShelfItem {
        effect: None,
        name: "Своя".to_owned(),
    };
    app.put_in_list(curve, Content::Curve(EasingPreset::SmoothBoth.easing()), "");
    app.state.select_clip(graphic_of(&project));
    app.save_template(TemplateSave::New);
    window.settle();
}

fn title_of(project: &Project) -> ClipId {
    let mut clips = project.tracks().iter().flat_map(|track| track.clips());
    clips
        .find(|clip| clip.text_presentation().is_some())
        .unwrap()
        .id()
}

fn graphic_of(project: &Project) -> ClipId {
    let mut clips = project.tracks().iter().flat_map(|track| track.clips());
    clips.find(|clip| clip.compound().is_some()).unwrap().id()
}

/// Клип с эффектом и сам эффект.
fn dressed_of(project: &Project) -> (ClipId, EffectId) {
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let mut dressed = clips.filter_map(|clip| {
        let effect = clip.effects().instances().first()?;
        Some((clip.id(), effect.id()))
    });
    dressed.next().unwrap()
}

/// Своё на полках человека: у каждой вещи есть чем её переименовать, снять и надеть.
fn shelves(project: &Project) -> Vec<State> {
    let states = [
        ("титр", title_of(project)),
        ("эффект", dressed_of(project).0),
        ("графика", graphic_of(project)),
    ];
    let states = states.map(|(name, clip)| {
        let state = State::new(
            format!("своё на полках, {name}"),
            move |window| {
                window.app().state.library.select_tab(LibraryTab::Graphics);
                choose(window, &[clip]);
            },
        );
        state.of(Base::Stocked)
    });
    states.into_iter().collect()
}

/// Внутри каждой графики, с каждым её клипом: там свои виды, вынесенные ручки и настройки диаграмм.
fn inside_graphics(project: &Project) -> Vec<State> {
    let mut states = Vec::new();
    for (sequence, montage) in project.sequences() {
        let SequenceId::Compound(id) = sequence else {
            continue;
        };
        let name = project.compound(id).unwrap().name().to_owned();
        let clips = montage.tracks().iter().flat_map(|track| track.clips());
        for clip in clips.map(|clip| clip.id()) {
            let name = format!("внутри «{name}», клип {}", clip.value());
            states.push(State::new(name, move |window| {
                window.app().open_library_compound(id);
                choose(window, &[clip]);
            }));
        }
    }
    states
}

/// Состояния в порядке обхода.
pub(super) fn all(demo: &Demo, files: &TempDir) -> Vec<State> {
    let project = &demo.project;
    let tabs = LibraryTab::ALL.map(of_tab);
    let pages = SettingsPage::ALL.map(of_page);
    // Записать в тот же файл можно только здесь. А с клипами в руке почти каждое управление доводит до дела с первого нажатия, поэтому они впереди остальных.
    let mut states = vec![saved()];
    states.extend(with_clips_in_hand(project));
    states.extend(clips(project));
    states.extend(several(project));
    states.extend(speech());
    states.extend(midway());
    states.extend(variants(project));
    states.extend(inside_graphics(project));
    states.extend(shelves(project));
    states.push(exporting());
    states.extend(tables(demo, files));
    states.extend(pages);
    states.extend([SettingsPage::Noise, SettingsPage::Detail].map(of_changed_page));
    states.extend(tabs);
    states.extend(around_cuts(project));
    states.extend(empty());
    states
}

/// Ничего не выделено: видно всё, кроме инспектора клипа.
fn of_tab(tab: LibraryTab) -> State {
    State::new(format!("библиотека {tab:?}"), move |window| {
        let app = window.app();
        app.state.library.select_tab(tab);
        if tab == LibraryTab::Media && !app.workspace.memory().mixer_visible {
            app.workspace.toggle_mixer();
        }
    })
}

fn of_page(page: SettingsPage) -> State {
    State::new(format!("настройки {page:?}"), move |window| {
        let app = window.app();
        app.open_settings();
        app.state.settings.page = page;
    })
}

/// Та же страница, но всё на ней поменяли: у строк появились стрелки возврата.
fn of_changed_page(page: SettingsPage) -> State {
    State::new(
        format!("настройки {page:?}, изменены"),
        move |window| {
            let app = window.app();
            app.open_settings();
            app.state.settings.page = page;
            let on_page = |own: &&Setting| own.field.how.page == Some(page) && !own.is_closed();
            app.change_settings(|own| {
                for setting in every_setting().iter().filter(on_page) {
                    let mut tree = tree_of(own);
                    if let Some(other) = setting.another(setting.value_in(&tree)) {
                        put(&mut tree, &setting.key.0, other);
                        *own = settings_of(&tree).unwrap();
                    }
                }
            });
        },
    )
}

fn exporting() -> State {
    State::new("окно экспорта", |window| {
        window.app().open_export()
    })
}

fn tables(demo: &Demo, files: &TempDir) -> Vec<State> {
    let table = demo.project.tables().iter().next().unwrap().id();
    let of_half = move |half: TableHalf| {
        State::new(format!("таблица, {half:?}"), move |window| {
            let app = window.app();
            app.open_table(table);
            app.state.rows.half = half;
        })
    };
    // С выделенной графикой к таблице добавляется вторая половина: клип или ролик на каждую строку.
    let graphic = pictures(&demo.project)[0];
    let rows_become = move |what: RowsBecome| {
        State::new(
            format!("таблица, строки станут {what:?}"),
            move |window| {
                choose(window, &[graphic]);
                let app = window.app();
                app.open_table(table);
                app.state.rows.half = TableHalf::Rows;
                app.state.rows.turns_into = what;
            },
        )
    };
    // У таблицы из файла свои управления: идти ли за ним и где его искать.
    let file = json!({ "path": files.file("gone.csv"), "is_followed": true });
    let input = json!({ "table": format!("table:{}", table.value()), "file": file });
    let followed = demo::run(&demo.project, &[demo::command("table.set_file", input)]);
    let followed = Base::Changed(Box::new(followed.unwrap().document));
    vec![
        of_half(TableHalf::Cells),
        of_half(TableHalf::Rows),
        rows_become(RowsBecome::Clips),
        rows_become(RowsBecome::Videos),
        of_half(TableHalf::Cells).of(followed),
    ]
}

/// Переход и маркер выделяют отдельно от клипов.
fn around_cuts(project: &Project) -> Vec<State> {
    let transitions = project.transitions().iter();
    let transitions = transitions.map(|own| own.id()).map(|transition| {
        State::new(
            format!("переход {}", transition.value()),
            move |window| {
                window.app().state.select_transition(transition);
            },
        )
    });
    let markers = project.markers().iter().map(|own| own.id()).map(|marker| {
        State::new(format!("маркер {}", marker.value()), move |window| {
            window.app().state.open_marker_name(marker);
        })
    });
    transitions.chain(markers).collect()
}

/// По состоянию на каждый клип.
fn clips(project: &Project) -> Vec<State> {
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let clips = clips.map(|clip| (clip.id(), clip.name().to_owned()));
    clips.map(|(clip, name)| of_clip(clip, &name)).collect()
}

fn of_clip(clip: ClipId, name: &str) -> State {
    State::new(
        format!("клип «{name}» {}", clip.value()),
        move |window| {
            choose(window, &[clip]);
            let desk = &mut window.app().state.timeline.keys;
            desk.open();
            desk.view = KeyView::Keys;
        },
    )
}

/// Речь, которую уже услышали: по тексту режут и правят.
fn speech() -> Vec<State> {
    fn shown(window: &mut Window) {
        window.app().state.library.select_tab(LibraryTab::Subtitles);
        window.settle();
    }
    fn choose_word(window: &mut Window) {
        click_word(window, FIRST, "два", Modifiers::NONE);
    }
    let states = [
        State::new("речь", shown),
        State::new("речь, выделено слово", |window| {
            shown(window);
            choose_word(window);
        }),
        State::new("речь, слово вырезано", |window| {
            shown(window);
            choose_word(window);
            window.press(Modifiers::NONE, Key::Delete);
            choose_word(window);
        }),
    ];
    states
        .into_iter()
        .map(|state| state.of(Base::Window(heard)))
        .collect()
}

/// Управления, которые появляются посреди дела: подгонка под взятый образец и рамка вокруг предмета.
fn midway() -> Vec<State> {
    fn choose_first(window: &mut Window, kind: TrackKind) {
        let clip = window.clips(kind)[0].id();
        window.app().state.select_clip(clip);
        window.settle();
    }
    let sampled = State::new("сравнивают с образцом", |window| {
        choose_first(window, TrackKind::Video);
    });
    let searching = State::new("предмет обводят", |window| {
        choose_first(window, TrackKind::Text);
        choose_beside(window, "Follows", "Track an object…");
    });
    vec![
        sampled.of(Base::Window(sample_desk::tests::sampled)),
        searching.of(Base::Window(|| tracking_desk::tests::titled().0)),
    ]
}

/// Проект, у которого уже есть файл.
fn saved() -> State {
    let save = |window: &mut Window| {
        if window.app().save.location().is_none() {
            // Прежний проект мог ещё дописываться в тот же файл, и новый по праву спросил бы, заменить ли его.
            window.wait_until("прежнее дописано", |window| {
                !window.app().save.is_writing()
            });
            let save = EditorActionRequest::SaveProjectAs;
            let context = window.harness.ctx.clone();
            window.app().invoke_editor_action(save, &context);
            window.wait_until("проект записан", |window| {
                let save = &window.app().save;
                assert!(save.stuck().is_none(), "файл не отдали: {:?}", save.stuck());
                save.location().is_some()
            });
        }
    };
    State::new("проект в файле", save)
}

/// Пустой проект: класть новое поверх ещё не на что.
fn empty() -> Vec<State> {
    let tabs = [LibraryTab::Text, LibraryTab::Graphics];
    let states = tabs.map(|tab| {
        let state = State::new(
            format!("пустой проект, {tab:?}"),
            move |window| {
                window.app().state.library.select_tab(tab);
            },
        );
        state.of(Base::Changed(Box::new(Demo::empty())))
    });
    states.into_iter().collect()
}

/// Две версии монтажа, и показана та, что выросла из главной.
fn variants(project: &Project) -> Vec<State> {
    let clip = pictures(project)[0];
    let grow = move |window: &mut Window| {
        if window.app().controller.variants().len() == 1 {
            let name = Some("Проба".to_owned());
            window.app().follow_variant_wish(VariantWish::Make(name));
            window.settle();
            // Работа в ней есть: её можно принять.
            window.app().state.select_clip(clip);
            window.press(Modifiers::NONE, Key::Delete);
        }
    };
    let take = move |window: &mut Window| {
        grow(window);
        let variants = window.app().controller.variants();
        let grown = variants.iter().find(|own| own.parent.is_some());
        let grown = grown.unwrap().id;
        window
            .app()
            .follow_variant_wish(VariantWish::OpenChanges(grown));
    };
    vec![
        State::new("две версии", grow),
        State::new("есть что повторить", |window| {
            window.press(Modifiers::NONE, Key::M);
            window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::Z);
        }),
        State::new("работу версии принимают", take),
    ]
}

/// Несколько клипов сразу: у таких свои разделы.
fn several(project: &Project) -> Vec<State> {
    let pictures = pictures(project);
    let (pair, many) = (pictures[..2].to_vec(), pictures[..5].to_vec());
    // В ряд и столбик ставят то, у чего размер нарисован, а не снят.
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let drawn = clips.filter(|clip| clip.has_drawn_size() && clip.shape().is_some());
    let drawn: Vec<ClipId> = drawn.map(|clip| clip.id()).take(2).collect();
    // Субтитры держатся иначе: в ряд собирают титры.
    let clips = project.tracks().iter().flat_map(|own| own.clips());
    let titles = clips.filter(|clip| clip.text_presentation().is_some() && !clip.is_caption());
    let titles: Vec<ClipId> = titles.take(2).map(|clip| clip.id()).collect();
    vec![
        State::new("два клипа", move |window| choose(window, &pair)),
        State::new("две нарисованные вещи", move |window| {
            choose(window, &drawn);
        }),
        State::new("две надписи", move |window| {
            choose(window, &titles)
        }),
        State::new("пять клипов", move |window| choose(window, &many)),
    ]
}

fn pictures(project: &Project) -> Vec<ClipId> {
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let pictures = clips.filter(|clip| clip.has_picture());
    pictures.map(|clip| clip.id()).collect()
}

/// Одно и то же управление с выделенным клипом доводит до другого: плитка эффекта ложится на клип, лезвие режет, копию есть куда вставить.
fn with_clips_in_hand(project: &Project) -> Vec<State> {
    let pictures = pictures(project);
    let (one, other) = (pictures[0], pictures[1]);
    let shared = project.tracks().iter().flat_map(|track| track.clips());
    let mut shared = shared.filter(|clip| {
        let mut effects = clip.effects().instances().iter();
        effects.any(|effect| effect.shared().is_some())
    });
    let shared = shared.next().unwrap().id();
    let format = project.formats().iter().next().map(|format| format.id());
    let mut states = Vec::new();
    // Сначала то, что бывает нужно одному управлению: до обычного состояния оно успело бы потратить все попытки.
    // Меню клипа, когда скопирован другой.
    states.push(State::new("скопирован клип", move |window| {
        choose(window, &[one]);
        window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::C);
        click_on(
            window,
            PointerButton::Secondary,
            "другой клип",
            |own| own.label == "photo.png" && own.deeds.iter().any(|name| name == "clip.move"),
        );
    }));
    // Скопирован клип с эффектом, выделен другой: эффекты есть кому отдать.
    states.push(State::new(
        "скопирован эффект",
        move |window| {
            choose(window, &[shared]);
            window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::C);
            window.app().state.select_clip(one);
        },
    ));
    // Отрезок вокруг клипа: его готовят, играют и вырезают.
    states.push(State::new("выбран отрезок", move |window| {
        choose(window, &[one]);
        window.press(Modifiers::NONE, Key::X);
    }));
    // Карточка в библиотеке: её ставят в монтаж клавишами.
    let file = project.media_sources().iter().next().unwrap().id();
    states.push(State::new(
        "выбрана карточка файла",
        move |window| {
            window.app().state.choose_card(CardKey::Source(file));
        },
    ));
    // Звук раньше картинки: обработкам звука картинка ни к чему, и на ней они заняли бы все попытки.
    let tracks = project.tracks().iter();
    let tracks = tracks.filter(|own| own.kind() == TrackKind::Audio);
    let sound = tracks.flat_map(|own| own.clips()).next().unwrap().id();
    states.push(State::new(
        "библиотека Effects, выделен звук",
        move |window| {
            choose(window, &[sound]);
            window.app().state.library.select_tab(LibraryTab::Effects);
        },
    ));
    for tab in [
        LibraryTab::Effects,
        LibraryTab::Color,
        LibraryTab::Text,
        LibraryTab::Graphics,
    ] {
        for clips in [vec![one], vec![one, other]] {
            let name = format!("библиотека {tab:?}, выделено {}", clips.len());
            states.push(State::new(name, move |window| {
                choose(window, &clips);
                window.app().state.library.select_tab(tab);
            }));
        }
    }
    for tool in [TimelineTool::Split, TimelineTool::Trim] {
        states.push(State::new(format!("в руке {tool:?}"), move |window| {
            choose(window, &[one]);
            window.app().state.timeline.select_tool(tool);
        }));
    }
    states.push(State::new("выделены буквы", |window| {
        let app = window.app();
        let clips = app.document().tracks().iter().flat_map(|own| own.clips());
        // Субтитры правят все сразу: отдельных букв в них не выделяют.
        let mut titles =
            clips.filter(|clip| clip.text_presentation().is_some() && !clip.is_caption());
        let title = titles.next().unwrap();
        let (clip, ClipContent::Text { text }) = (title.id(), title.content()) else {
            panic!("титр без текста");
        };
        // Первая буква: отрезок считают в байтах, а буква занимает не один.
        let range = 0..text.chars().next().unwrap().len_utf8();
        choose(window, &[clip]);
        let chosen = TextSelection { clip, range };
        window.app().state.title_tool.select(chosen);
    }));
    // Картинка и чужой ей звук: их можно связать.
    let stranger = project
        .tracks()
        .iter()
        .filter(|own| own.kind() == TrackKind::Audio && !own.locked())
        .flat_map(|own| own.clips())
        .find(|clip| project.linked_partners(clip.id()).is_empty());
    let stranger = stranger.expect("звук без пары").id();
    states.push(State::new(
        "картинка и чужой звук",
        move |window| {
            choose(window, &[one, stranger]);
            let clip = ObjectId::Clip(one.value()).to_string();
            let is_it = |own: &Control| own.about.iter().flatten().any(|whom| *whom == clip);
            click_on(
                window,
                PointerButton::Secondary,
                "клип картинки",
                |own| own.deeds.iter().any(|name| name == "clip.move") && is_it(own),
            );
        },
    ));
    // Правка, которая у двух клипов одна на двоих.
    states.push(State::new(
        "выбран общий эффект",
        move |window| {
            choose(window, &[shared]);
            window.open_inspector_tab("Color");
            click_on(
                window,
                PointerButton::Primary,
                "общий эффект",
                |own| own.role == Role::RadioButton && own.label == "Vignette",
            );
        },
    ));
    states.push(State::new(
        "надет другой формат",
        move |window| {
            window.app().wear_format(format);
            choose(window, &[one]);
        },
    ));
    states
}

/// Нажимает на первое такое управление.
fn click_on(
    window: &mut Window,
    button: PointerButton,
    what: &str,
    is_it: impl Fn(&Control) -> bool,
) {
    window.settle();
    let shown = controls(window);
    let found = shown.iter().find(|own| is_it(own));
    let found = found.unwrap_or_else(|| {
        let labels: Vec<String> = shown.iter().map(Control::plain).collect();
        panic!("на экране нет: {what}; есть {labels:?}")
    });
    window.click_at(found.middle(), button, Modifiers::NONE);
}

fn choose(window: &mut Window, clips: &[ClipId]) {
    let app = window.app();
    for clip in clips {
        app.state.toggle_clip_selection(*clip);
    }
    let first = clips.first().and_then(|clip| app.document().clip(*clip));
    let start = first.map(|clip| clip.start().as_secs_f64());
    // Ключи ставят там, где стоит курсор: внутри клипа.
    window.seek(start.unwrap_or_default() + 0.5);
}
