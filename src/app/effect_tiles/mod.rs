//! Плитки эффектов: каждую рисует сам эффект, поэтому свой эффект виден в библиотеке так же
//! честно, как встроенный.
//!
//! - [`scene`] — картинки, на которых эффекты показаны;
//! - [`painter`] — рисование на видеокарте;
//! - [`EffectTiles`] — очередь в фоне и готовые картинки.
mod drawing;
mod painter;
mod scene;

pub(super) use painter::GpuTilePainter;

use super::{
    EditorApp,
    presentation::{Picture, PictureLoader},
};
use crate::{
    effect_library::{LutKey, OwnEffect, OwnLut},
    engine::effect_permits::EffectPermits,
    library::LibraryTab,
    lut_file::read_lut,
    media::FramePicture,
    state::effect_tile::{EffectTile, TileKey},
    ui::left_library::TILE_RATIO,
    ui::notices,
};
use crate::{
    engine::shelves::Shelves,
    model::{
        ids::CompoundId,
        project::{Project, TemplateMark},
        settings::FrameSize,
    },
};
use color::Lut;
use effect_catalog::{Effect, built_in};
use egui::Color32;
use media_engine::{effect_cost::EffectCost, playback::Wake, time::MediaTime, timeline::Timeline};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};

/// Что нарисовать. Таблицу из папки читает фоновый поток: в наборе их бывают сотни.
enum Order {
    Effect(Arc<Effect>, EffectCost),
    Lut(LutKey, PathBuf),
    /// Рисунок или шаблон: монтаж из одной графики и момент, который показать.
    Montage(TileKey, Box<Timeline>, MediaTime),
}

/// Нарисованная плитка. `before` есть, если автор попросил сравнение.
pub(crate) struct TileShot<P> {
    pub(crate) before: Option<P>,
    pub(crate) after: P,
}

pub(crate) trait TilePainter: Send {
    fn paint(
        &mut self,
        effect: &Arc<Effect>,
        cost: EffectCost,
    ) -> anyhow::Result<TileShot<FramePicture>>;

    fn paint_lut(&mut self, table: &Arc<Lut>) -> anyhow::Result<TileShot<FramePicture>>;

    fn paint_montage(
        &mut self,
        montage: &Timeline,
        at: MediaTime,
    ) -> anyhow::Result<TileShot<FramePicture>>;
}

/// Вертикальный или квадратный проект плитку не сплющит: графику из него рисуют в кадре самой плитки.
fn tile_frame() -> FrameSize {
    /// Ширина привычного кадра. Настройкой не бывает: картинка всё равно ужимается до плитки.
    const WIDTH: u32 = 1920;
    FrameSize::new(WIDTH, (WIDTH as f32 * TILE_RATIO) as u32).expect("стороны не нулевые")
}

/// Почему плитки нет.
enum TileError {
    /// Файл негоден: это видно на плитке.
    Refused(String),
    /// Не справилась видеокарта: остаётся значок.
    Failed(anyhow::Error),
}

type Answer = (TileKey, Result<TileShot<FramePicture>, TileError>);

enum Place {
    /// Плитку ещё рисуют или нарисовать не удалось: виден значок.
    Empty,
    Drawn(TileShot<Picture>),
    Refused(String),
}

/// Что лежит в библиотеке и должно иметь плитки.
pub(crate) struct Shelf<'a> {
    pub(crate) effects: Vec<&'a Arc<Effect>>,
    pub(crate) luts: &'a [OwnLut],
    /// Рисунки проекта: отпечаток файла и составной клип.
    pub(crate) drawings: Vec<(u64, CompoundId)>,
    pub(crate) templates: Vec<(TemplateMark, &'a Project)>,
    /// Где лежит содержимое рисунков.
    pub(crate) document: &'a Project,
    pub(crate) shelves: &'a Shelves,
    /// Кадр, в котором рисуют графику: стороны у него относятся, как у плитки.
    pub(crate) tile: FrameSize,
    /// Цвет под рисунком.
    pub(crate) ground: Color32,
    /// Таблицы сейчас видны. Пока их вкладка закрыта, файлы не читаются.
    pub(crate) are_luts_shown: bool,
}

pub(crate) struct EffectTiles {
    requests: Sender<Order>,
    answers: Receiver<Answer>,
    tiles: HashMap<TileKey, Place>,
}

impl EffectTiles {
    /// `wake` будит окно, когда готова очередная плитка.
    pub(crate) fn start(mut painter: Box<dyn TilePainter>, wake: Wake) -> std::io::Result<Self> {
        let (requests, tasks) = channel::<Order>();
        let (results, answers) = channel();
        std::thread::Builder::new()
            .name("effect-tiles".into())
            .spawn(move || {
                // Поток заканчивается вместе с каналом: редактор закрыли.
                for order in tasks {
                    if results.send(fulfil(order, painter.as_mut())).is_err() {
                        return;
                    }
                    wake();
                }
            })?;
        Ok(Self {
            requests,
            answers,
            tiles: HashMap::new(),
        })
    }

    /// Просит плитки, которых ещё нет, и забывает те, чьих эффектов в библиотеке уже нет: правка
    /// шейдера на живую оставляла бы по картинке на каждое сохранение.
    pub(crate) fn follow(&mut self, shelf: &Shelf<'_>, permits: &EffectPermits) {
        let mut known = std::mem::take(&mut self.tiles);
        let effects = shelf.effects.iter();
        for effect in effects.filter(|effect| !effect.passes().is_empty()) {
            let key = TileKey::Effect(effect.fingerprint());
            if let Some(tile) = known.remove(&key) {
                self.tiles.insert(key, tile);
                continue;
            }
            // Непроверенный эффект окно зря рисковать не заставляет.
            let Some(cost) = permits.cost(effect) else {
                continue;
            };
            self.order(key, Order::Effect(Arc::clone(effect), cost));
        }
        for (print, compound) in &shelf.drawings {
            let key = TileKey::Drawing(*print);
            if let Some(tile) = known.remove(&key) {
                self.tiles.insert(key, tile);
            } else if let Some(timeline) = drawing::timeline_of(shelf, *compound, permits) {
                let order = Order::Montage(key, Box::new(timeline), MediaTime::ZERO);
                self.order(key, order);
            }
        }
        for (mark, template) in &shelf.templates {
            let key = TileKey::Template(*mark);
            if self.tiles.contains_key(&key) {
                // Второй файл с тем же самым шаблоном: картинка у них общая.
                continue;
            }
            if let Some(tile) = known.remove(&key) {
                self.tiles.insert(key, tile);
                continue;
            }
            let montage = drawing::template_timeline(shelf, template, permits);
            if let Some((timeline, at)) = montage {
                self.order(key, Order::Montage(key, Box::new(timeline), at));
            }
        }
        for lut in shelf.luts {
            let key = TileKey::Lut(lut.key());
            if let Some(tile) = known.remove(&key) {
                self.tiles.insert(key, tile);
            } else if shelf.are_luts_shown {
                self.order(key, Order::Lut(lut.key(), lut.path().to_owned()));
            }
        }
    }

    fn order(&mut self, key: TileKey, order: Order) {
        if self.requests.send(order).is_err() {
            eprintln!("effect tile: поток плиток остановился");
        }
        self.tiles.insert(key, Place::Empty);
    }

    /// Забирает готовые плитки. `true` — набор картинок изменился.
    pub(crate) fn poll(&mut self, context: &egui::Context, loader: &PictureLoader) -> bool {
        let mut has_news = false;
        while let Ok((key, shot)) = self.answers.try_recv() {
            // Эффект успели изменить или убрать.
            let Some(place) = self.tiles.get_mut(&key) else {
                continue;
            };
            *place = match shot {
                Ok(shot) => loader
                    .load(context, &shot.after)
                    .map_or(Place::Empty, |after| {
                        let before = shot.before;
                        Place::Drawn(TileShot {
                            before: before.and_then(|before| loader.load(context, &before)),
                            after,
                        })
                    }),
                Err(TileError::Refused(problem)) => Place::Refused(problem),
                Err(TileError::Failed(error)) => {
                    eprintln!("effect tile: {error:#}");
                    continue;
                }
            };
            has_news = true;
        }
        has_news
    }

    /// Что показывать панели. Сами текстуры остаются здесь.
    pub(crate) fn shown(&self) -> HashMap<TileKey, EffectTile> {
        let ready = self.tiles.iter();
        ready
            .filter_map(|(key, place)| {
                let tile = match place {
                    Place::Empty => return None,
                    Place::Drawn(shot) => EffectTile::Drawn {
                        before: shot.before.as_ref().map(|before| before.texture().id),
                        after: shot.after.texture().id,
                    },
                    Place::Refused(problem) => EffectTile::Refused(problem.clone()),
                };
                Some((*key, tile))
            })
            .collect()
    }
}

/// Работа фонового потока над одной плиткой.
fn fulfil(order: Order, painter: &mut dyn TilePainter) -> Answer {
    match order {
        Order::Effect(effect, cost) => {
            let shot = painter.paint(&effect, cost).map_err(TileError::Failed);
            (TileKey::Effect(effect.fingerprint()), shot)
        }
        Order::Lut(key, path) => {
            let shot = read_lut(&path)
                .map_err(|error| TileError::Refused(notices::lut_error_text(&error)))
                .and_then(|table| painter.paint_lut(&table).map_err(TileError::Failed));
            (TileKey::Lut(key), shot)
        }
        Order::Montage(key, timeline, at) => {
            let shot = painter.paint_montage(&timeline, at);
            (key, shot.map_err(TileError::Failed))
        }
    }
}

impl EditorApp {
    /// Плитки готовятся, только пока открыта вкладка или меню, где они видны.
    pub(super) fn follow_effect_tiles(&mut self, context: &egui::Context) {
        let is_tab_open = matches!(
            self.state.library.tab,
            LibraryTab::Effects | LibraryTab::Color | LibraryTab::Graphics
        );
        if is_tab_open || self.inspector_shows_tiles {
            let own = self
                .state
                .effects
                .own()
                .iter()
                .filter_map(OwnEffect::effect);
            let ours = built_in::effects().iter().chain(built_in::transitions());
            let shelf = Shelf {
                effects: ours.chain(own).collect(),
                luts: self.state.effects.luts().all(),
                drawings: self
                    .state
                    .library
                    .drawings
                    .iter()
                    .map(|drawing| (drawing.print, drawing.compound))
                    .collect(),
                templates: self
                    .state
                    .library
                    .templates
                    .all
                    .iter()
                    .filter_map(|shelved| shelved.content.as_ref().ok())
                    .map(|template| (template.mark, &template.project))
                    .collect(),
                document: self.controller.document(),
                shelves: self.playback.shelves(),
                tile: tile_frame(),
                ground: self.config.theme.sample.drawing,
                are_luts_shown: self.state.library.tab == LibraryTab::Color,
            };
            self.effect_tiles
                .follow(&shelf, &self.engine_ports.ahead().effects.permits());
        }
        if self.effect_tiles.poll(context, &self.pictures) {
            self.state.effect_tiles = self.effect_tiles.shown();
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use crate::media::FrameImage;

    /// Рисовать не на чем: плитки остаются со значками, и снимки окна не зависят от потока.
    pub(crate) struct NoPainter;

    impl TilePainter for NoPainter {
        fn paint(
            &mut self,
            _: &Arc<Effect>,
            _: EffectCost,
        ) -> anyhow::Result<TileShot<FramePicture>> {
            anyhow::bail!("в проверке нет видеокарты")
        }

        fn paint_lut(&mut self, _: &Arc<Lut>) -> anyhow::Result<TileShot<FramePicture>> {
            anyhow::bail!("в проверке нет видеокарты")
        }

        fn paint_montage(
            &mut self,
            _: &Timeline,
            _: MediaTime,
        ) -> anyhow::Result<TileShot<FramePicture>> {
            anyhow::bail!("в проверке нет видеокарты")
        }
    }

    /// Плитки из одной точки: видно, что их просили и что они дошли до окна.
    pub(crate) struct PlainPainter;

    impl TilePainter for PlainPainter {
        fn paint(
            &mut self,
            effect: &Arc<Effect>,
            _: EffectCost,
        ) -> anyhow::Result<TileShot<FramePicture>> {
            let picture = || FramePicture::Pixels(FrameImage::new(1, 1, vec![9; 4]).unwrap());
            let compared = effect.tile().comparison == effect_catalog::Comparison::BeforeAndAfter;
            Ok(TileShot {
                before: compared.then(picture),
                after: picture(),
            })
        }

        fn paint_lut(&mut self, _: &Arc<Lut>) -> anyhow::Result<TileShot<FramePicture>> {
            let after = FramePicture::Pixels(FrameImage::new(1, 1, vec![5; 4]).unwrap());
            Ok(TileShot {
                before: None,
                after,
            })
        }

        fn paint_montage(
            &mut self,
            _: &Timeline,
            _: MediaTime,
        ) -> anyhow::Result<TileShot<FramePicture>> {
            let after = FramePicture::Pixels(FrameImage::new(1, 1, vec![7; 4]).unwrap());
            Ok(TileShot {
                before: None,
                after,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::own_effects::tests::{NAME, Shop};
    use fake::PlainPainter;

    #[test]
    fn every_picture_effect_gets_a_tile_and_an_edited_one_gets_a_new_tile() {
        let mut shop = Shop::new();
        shop.window.app().effect_tiles =
            EffectTiles::start(Box::new(PlainPainter), Arc::new(|| {})).unwrap();
        shop.put(str::to_owned);
        shop.wait("свой эффект", |window| {
            Shop::has_tile(window, NAME)
        });
        let drawn = built_in::effects().iter().chain(built_in::transitions());
        let drawn = drawn.filter(|effect| !effect.passes().is_empty()).count();
        let tiles = |window: &crate::app::editing_tests::Window| {
            window.harness.state().state.effect_tiles.clone()
        };
        shop.wait("плитки", |window| tiles(window).len() == drawn + 1);
        let denoise = built_in::effect(property::Id::new("denoise").unwrap()).unwrap();
        let shown = tiles(&shop.window);
        let tile = &shown[&TileKey::Effect(denoise.fingerprint())];
        assert!(matches!(
            tile,
            EffectTile::Drawn {
                before: Some(_),
                ..
            }
        ));

        let own = |window: &crate::app::editing_tests::Window| {
            let library = &window.harness.state().state.effects;
            TileKey::Effect(library.own()[0].effect().unwrap().fingerprint())
        };
        let first = own(&shop.window);
        shop.put(|text| format!("# новая правка\n{text}"));
        shop.wait("новая плитка", |window| {
            own(window) != first && tiles(window).contains_key(&own(window))
        });
        assert!(!tiles(&shop.window).contains_key(&first), "старая забыта");
    }
}
