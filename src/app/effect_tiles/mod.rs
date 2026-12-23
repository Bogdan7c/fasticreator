//! Плитки эффектов: каждую рисует сам эффект, поэтому свой эффект виден в библиотеке так же
//! честно, как встроенный.
//!
//! - [`scene`] — картинки, на которых эффекты показаны;
//! - [`painter`] — рисование на видеокарте;
//! - [`EffectTiles`] — очередь в фоне и готовые картинки.
mod painter;
mod scene;

pub(super) use painter::GpuTilePainter;

use super::{
    EditorApp,
    presentation::{Picture, PictureLoader},
};
use crate::{
    effect_library::OwnEffect, engine::effect_permits::EffectPermits, library::LibraryTab,
    media::FramePicture, state::effect_tile::EffectTile,
};
use effect_catalog::{Effect, Fingerprint, built_in};
use media_engine::{effect_cost::EffectCost, playback::Wake};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};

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
}

type Answer = (Fingerprint, anyhow::Result<TileShot<FramePicture>>);

/// `None` вместо картинки — её ещё рисуют или нарисовать не удалось: виден значок эффекта.
pub(crate) struct EffectTiles {
    requests: Sender<(Arc<Effect>, EffectCost)>,
    answers: Receiver<Answer>,
    tiles: HashMap<Fingerprint, Option<TileShot<Picture>>>,
}

impl EffectTiles {
    /// `wake` будит окно, когда готова очередная плитка.
    pub(crate) fn start(mut painter: Box<dyn TilePainter>, wake: Wake) -> std::io::Result<Self> {
        let (requests, tasks) = channel::<(Arc<Effect>, EffectCost)>();
        let (results, answers) = channel();
        std::thread::Builder::new()
            .name("effect-tiles".into())
            .spawn(move || {
                // Поток заканчивается вместе с каналом: редактор закрыли.
                for (effect, cost) in tasks {
                    let shot = painter.paint(&effect, cost);
                    if results.send((effect.fingerprint(), shot)).is_err() {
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
    pub(crate) fn follow<'a>(
        &mut self,
        effects: impl Iterator<Item = &'a Arc<Effect>>,
        permits: &EffectPermits,
    ) {
        let mut known = std::mem::take(&mut self.tiles);
        for effect in effects.filter(|effect| !effect.passes().is_empty()) {
            let fingerprint = effect.fingerprint();
            if let Some(tile) = known.remove(&fingerprint) {
                self.tiles.insert(fingerprint, tile);
                continue;
            }
            // Непроверенный эффект окно зря рисковать не заставляет.
            let Some(cost) = permits.cost(effect) else {
                continue;
            };
            if self.requests.send((Arc::clone(effect), cost)).is_err() {
                eprintln!("effect tile: поток плиток остановился");
            }
            self.tiles.insert(fingerprint, None);
        }
    }

    /// Забирает готовые плитки. `true` — набор картинок изменился.
    pub(crate) fn poll(&mut self, context: &egui::Context, loader: &PictureLoader) -> bool {
        let mut has_news = false;
        while let Ok((fingerprint, shot)) = self.answers.try_recv() {
            let shot = match shot {
                Ok(shot) => shot,
                Err(error) => {
                    eprintln!("effect tile: {error:#}");
                    continue;
                }
            };
            // Эффект успели изменить или убрать.
            let Some(place) = self.tiles.get_mut(&fingerprint) else {
                continue;
            };
            *place = loader.load(context, &shot.after).map(|after| TileShot {
                before: shot.before.and_then(|before| loader.load(context, &before)),
                after,
            });
            has_news = true;
        }
        has_news
    }

    /// Что показывать панели. Сами текстуры остаются здесь.
    pub(crate) fn shown(&self) -> HashMap<Fingerprint, EffectTile> {
        let ready = self.tiles.iter();
        ready
            .filter_map(|(fingerprint, tile)| {
                let tile = tile.as_ref()?;
                let before = tile.before.as_ref().map(|before| before.texture().id);
                let after = tile.after.texture().id;
                Some((*fingerprint, EffectTile { before, after }))
            })
            .collect()
    }
}

impl EditorApp {
    /// Плитки готовятся, только пока открыта вкладка, где они видны.
    pub(super) fn follow_effect_tiles(&mut self, context: &egui::Context) {
        if matches!(
            self.state.library.tab,
            LibraryTab::Effects | LibraryTab::Color | LibraryTab::Transitions
        ) {
            let own = self
                .state
                .effects
                .own()
                .iter()
                .filter_map(OwnEffect::effect);
            let ours = built_in::effects().iter().chain(built_in::transitions());
            let effects = ours.chain(own);
            self.effect_tiles
                .follow(effects, self.playback.effect_permits());
        }
        if self.effect_tiles.poll(context, &self.pictures) {
            self.state.effect_tiles = self.effect_tiles.shown();
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::own_effects::tests::{NAME, Shop},
        media::FrameImage,
    };

    struct PlainPainter;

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
    }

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
        let denoise = built_in::effect(effect_catalog::Id::new("denoise").unwrap()).unwrap();
        let shown = tiles(&shop.window);
        assert!(shown[&denoise.fingerprint()].before.is_some());

        let own = |window: &crate::app::editing_tests::Window| {
            let library = &window.harness.state().state.effects;
            library.own()[0].effect().unwrap().fingerprint()
        };
        let first = own(&shop.window);
        shop.put(|text| format!("# новая правка\n{text}"));
        shop.wait("новая плитка", |window| {
            own(window) != first && tiles(window).contains_key(&own(window))
        });
        assert!(!tiles(&shop.window).contains_key(&first), "старая забыта");
    }
}
