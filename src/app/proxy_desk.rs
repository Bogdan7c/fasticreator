//! Лёгкие копии тяжёлых файлов в окне: что показать человеку, откуда плееру брать картинку и кого из-за копий придержать.
//!
//! Копиями пользуется один проигрыватель. Экспорт и кнопка Original о них не знают, поэтому изменить готовый фильм копия не может. Каким файлам они нужны, считает
//! [`KnownProxies`], а пишет их служба `cache.prepare`: окно лишь показывает ей монтаж.
use super::EditorApp;
use crate::{
    engine::{
        ahead::{KnownProxies, Loss},
        frame_costs::Footage,
    },
    model::{ids::MediaId, media::MediaSource},
    session::services::ahead::turns::Obstacles,
    state::proxies::{ProxiesView, ProxyProgress},
    ui::notices,
    workspace::ProxyWish,
};
use media_engine::{
    films::{FilmCoder, FilmStyle},
    playback::PictureSources,
    proxies::ProxyShelf,
};
use std::{collections::HashMap, path::PathBuf};

pub(super) struct ProxyDesk {
    known: KnownProxies,
    /// Какой полку видели в прошлом кадре: с тех пор на ней могла появиться новая копия.
    edition: u64,
}

impl ProxyDesk {
    pub(super) fn new(known: KnownProxies) -> Self {
        Self {
            edition: known.shelf().edition(),
            known,
        }
    }

    pub(super) fn shelf(&self) -> ProxyShelf {
        self.known.shelf()
    }

    pub(super) fn forget_project(&self) {
        self.known.forget_project();
    }

    /// Кеш почистили: и копии, и неудачи забываются.
    pub(super) fn look_at_disk(&self) {
        self.known.look_at_disk();
    }

    /// По чему сейчас идёт монтаж. `None` — то так, то этак или ещё считают: судить о скорости рано.
    pub(super) fn footage(&self) -> Option<Footage> {
        self.known.settled()?.footage()
    }

    /// Есть ли копиям что делать. Пока это считают, думают, что есть: кадры монтажа ждут их, потому что с копиями многие куски успевают и сами.
    pub(super) fn has_work(&self) -> bool {
        self.known.settled().is_none_or(|plan| plan.has_work())
    }

    /// Сколько кусков готово. `None` — делать нечего.
    fn progress(&self) -> Option<ProxyProgress> {
        let (ready, whole) = self.known.plan().progress()?;
        Some(ProxyProgress { ready, whole })
    }

    fn is_changed(&mut self) -> bool {
        let edition = self.shelf().edition();
        std::mem::replace(&mut self.edition, edition) != edition
    }
}

impl EditorApp {
    /// Раз в кадр: показывает монтаж и настройки тому, кто решает, каким файлам нужны копии, и узнаёт, что вышло.
    pub(super) fn follow_proxies(&mut self) {
        let rules = self.workspace.settings().proxies.rules();
        let montage = self.playback.document_montage().map(|(montage, _)| montage);
        self.proxies.known.seek(montage, &rules);
        if let Some(loss) = self.proxies.known.take_loss() {
            self.tell_of_lost_proxy(&loss);
        }
        if self.proxies.is_changed() {
            // Диск от готовых копий заполняется быстро.
            self.tidy_cache_soon();
        }
        self.state.library.proxy_wishes = self.proxy_wishes();
        self.state.proxies = ProxiesView {
            progress: self.proxies.progress(),
            is_rough: self.playback.is_rough(),
        };
    }

    /// Рассказывает службе, что мешает готовить копии: этого не знает никто, кроме окна.
    pub(super) fn tell_obstacles(&self, window_needs_helper: bool, style: FilmStyle) {
        let obstacles = Obstacles {
            is_being_set_up: self.state.settings.is_open(),
            is_cache_full: self.is_cache_full(),
            // Ленты кадров и миниатюры рисует та же видеокарта.
            reads_files: !self.media.is_idle(),
            window_needs_helper,
            window_cannot_wait: self.next_original(style).is_some(),
            checks_originals: self.checks_originals(),
        };
        if self.engine_ports.ahead().preparing.meets(obstacles) {
            self.engine_ports.attention().stir();
        }
    }

    /// Откуда плеер берёт картинку.
    pub(super) fn picture_sources(&self) -> PictureSources {
        let settings = &self.workspace.settings().proxies;
        let uses_proxies = settings.in_use && !self.checks_originals();
        PictureSources {
            frames: self.ready_frames(),
            proxies: uses_proxies.then(|| self.proxies.shelf().without(&settings.never)),
            stills: settings.stills(),
            snaps: self.black_box.captures().order(),
        }
    }

    /// Свой кодер поправит только владелец, поэтому причину он должен увидеть. С форматом видеокарты программа разберётся сама.
    fn tell_of_lost_proxy(&mut self, loss: &Loss) {
        if let FilmCoder::Processor(name) = &loss.recipe.coder {
            let reason = notices::helper_failure_text(&loss.why);
            self.state
                .notify(format!("Proxies cannot be written with {name}: {reason}"));
        }
    }

    /// Что владелец решил о файле источника.
    pub(super) fn set_proxy_wish(&mut self, media: MediaId, wish: ProxyWish) {
        let source = self.controller.document().media_source(media);
        let Some(file) = source.and_then(file_of) else {
            return;
        };
        self.change_settings(|own| own.proxies.set_wish(&file, wish));
    }

    /// Решения владельца по источникам: их показывает меню библиотеки.
    fn proxy_wishes(&self) -> HashMap<MediaId, ProxyWish> {
        let settings = &self.workspace.settings().proxies;
        if settings.always.is_empty() && settings.never.is_empty() {
            return HashMap::new();
        }
        let sources = self.controller.document().media_sources().iter();
        let wishes = sources.filter_map(|source| {
            let wish = settings.wish_of(&file_of(source)?);
            (wish != ProxyWish::Automatic).then_some((source.id(), wish))
        });
        wishes.collect()
    }
}

fn file_of(source: &MediaSource) -> Option<PathBuf> {
    source.asset_path().map(PathBuf::from)
}

#[cfg(test)]
#[path = "proxy_desk_tests.rs"]
mod tests;
