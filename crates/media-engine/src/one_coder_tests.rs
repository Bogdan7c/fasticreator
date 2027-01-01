//! На каждой дороге, которая пишет ролик, кодер открывают раньше, чем закроют первый декодер. Видеокарты здесь нет: файлы читает процессор, а в счёт они идут, как если бы их читал видеоблок
//! ([`stand`]). Папка с файлами — это один процесс: новый стенд на ней значит, что начался следующий.
#![allow(clippy::unwrap_used)]
use crate::{
    Neural,
    denoise::{CleanPart, CleanShelf, Developer, NoiseCleaning, NoiseLook, clean_part, print_part},
    error::{EngineError, Result},
    ff::video_block::{VideoBlock, stand},
    films::{Film, tests::plain_film},
    proxies::{ProxyPart, ProxyScale, ProxyShelf, proxy_part},
    render::{FootageFrame, FrameRenderer, RenderPace},
    smooth::{SmoothLook, SmoothPart, SmoothShelf, Wanted, paint_part},
    steady::{EdgePart, edge_part},
    test_support::{gpu, media},
    time::{MediaTime, TICKS_PER_SECOND},
    timeline::{PixelSize, Retouch, RetouchShelves},
};
use gpu::Texture;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

struct Desk {
    folder: PathBuf,
    film: PathBuf,
}

impl Desk {
    /// Папка с роликом в шесть секунд.
    fn new(name: &str) -> Self {
        Self::with(name, ("10", 6))
    }

    /// Папка с роликом, в котором столько кадров в секунду и секунд. Чистый материал лежит кусками по четыре секунды, и читателей у него два: третий кусок забирает читателя у первого.
    fn with(name: &str, (rate, length): (&str, u32)) -> Self {
        let folder = format!("fasticreator-coder-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let film = folder.join("film.mp4");
        // Полный цвет видеоблоку не по силам, и такой файл читает процессор: настоящего видеоблока здесь нет.
        let made = media(
            "one-coder.mp4",
            &format!(
                "-f lavfi -i testsrc2=s=160x120:r={rate}:d={length} -pix_fmt yuv444p -c:v libx264 -g 5"
            ),
        );
        std::fs::copy(made, &film).unwrap();
        Self { folder, film }
    }

    /// Следующий процесс: его видеоблока ещё никто не трогал.
    fn starts(&self) -> &'static VideoBlock {
        stand::of_folder(&self.folder)
    }

    /// Полка, где первые три куска этого ролика уже вычищены.
    fn cleaned(&self) -> CleanShelf {
        let shelf = CleanShelf::open(self.folder.join("clean"), NoiseLook::default());
        for number in 0..3 {
            let part = self.clean_part(number);
            let cancel = AtomicBool::new(false);
            clean_part(&gpu(), &shelf, &part, &plain_film, &cancel, &mut |_| {}).unwrap();
        }
        shelf
    }

    fn clean_part(&self, number: u32) -> CleanPart {
        CleanPart {
            source: self.film.clone(),
            look: NoiseLook::default(),
            number,
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap();
    }
}

/// Ролик проверок, который прежде спрашивает сторожа, как и настоящий кодер.
fn asking(block: &'static VideoBlock) -> impl Fn(&Path, PixelSize, f64) -> Result<Box<dyn Film>> {
    move |path, size, rate| {
        block.admits_encoder()?;
        plain_film(path, size, rate)
    }
}

/// Дорога пройдена, и сторож не спал: декодеры на ней закрывали.
fn is_passed(block: &VideoBlock, made: Result<()>) {
    made.unwrap();
    assert!(is_spent(block), "сторож не видел ни одного декодера");
}

fn is_spent(block: &VideoBlock) -> bool {
    matches!(block.admits_encoder(), Err(EngineError::VideoBlockSpent))
}

fn seconds(at: f64) -> MediaTime {
    MediaTime::from_secs_f64(at)
}

/// Рядом с работающим декодером кодер открыть можно, а после закрытого уже нельзя. Чужой процесс об этом не знает.
#[test]
fn a_coder_is_refused_after_a_closed_decoder() {
    let (one, other) = (Desk::new("guard"), Desk::new("guard-other"));
    let (block, far) = (one.starts(), other.starts());
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    renderer.footage_frame(&one.film, MediaTime::ZERO).unwrap();
    block.admits_encoder().unwrap();
    // Тот же читатель переходит к другому файлу: первый декодер закрыт.
    renderer
        .footage_frame(&other.film, MediaTime::ZERO)
        .unwrap();
    assert!(is_spent(block));
    far.admits_encoder().unwrap();
    drop(renderer);
    assert!(is_spent(far));
    one.starts().admits_encoder().unwrap();
}

#[test]
fn copies_open_the_coder_in_time() {
    let desk = Desk::new("copies");
    let cancel = AtomicBool::new(false);
    let block = desk.starts();
    let look = ProxyScale::Share {
        divisor: 2,
        least_side: 64,
    };
    let shelf = ProxyShelf::open(desk.folder.join("proxies"), look);
    let part = ProxyPart {
        source: desk.film.clone(),
        look,
        number: 0,
    };
    let made = proxy_part(
        &gpu(),
        (&shelf, &part),
        &asking(block),
        &cancel,
        &mut |_| {},
    );
    is_passed(block, made);

    let block = desk.starts();
    let shelf = CleanShelf::open(desk.folder.join("clean"), NoiseLook::default());
    let part = desk.clean_part(1);
    let made = clean_part(&gpu(), &shelf, &part, &asking(block), &cancel, &mut |_| {});
    is_passed(block, made);
}

/// Проявляет кадр по чистому материалу, как это делает дорисовка деталей, только без сети.
struct OverClean<'a> {
    file: &'a Path,
    retouch: Retouch,
}

impl Developer for OverClean<'_> {
    fn size(&self, original: PixelSize) -> PixelSize {
        original
    }

    fn develop(
        &mut self,
        renderer: &mut FrameRenderer,
        frame: &FootageFrame,
        size: PixelSize,
    ) -> Result<Texture> {
        renderer.packed_retouched(self.file, frame, &self.retouch, size)
    }
}

/// Кадр в файле сменяется раз в две секунды, и соседи, с которых начинается кусок, лежат в двух прежних кусках чистого материала: первый успевают и открыть, и закрыть.
#[test]
fn details_over_clean_footage_open_the_coder_in_time() {
    let desk = Desk::with("details", ("1/2", 14));
    let clean = desk.cleaned();
    let block = desk.starts();
    let shelf = CleanShelf::open(desk.folder.join("detailed"), NoiseLook::default());
    let mut developer = OverClean {
        file: &desk.film,
        retouch: retouch(&clean),
    };
    let made = print_part(
        &gpu(),
        (&shelf, &desk.clean_part(2)),
        (&mut developer, 3 /* reach */),
        &asking(block),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    is_passed(block, made);
}

fn retouch(clean: &CleanShelf) -> Retouch {
    Retouch {
        noise: Some(NoiseCleaning {
            shelf: clean.clone(),
            percent: 100,
        }),
        detail: None,
    }
}

/// Первые кадры есть в самом файле, и рисовать их не надо. Пока до нарисованного дойдёт дело, чистый материал дважды сменит ролик.
#[test]
fn smooth_frames_open_the_coder_in_time() {
    let desk = Desk::with("smooth", ("10", 11));
    let clean = desk.cleaned();
    let detail = crate::detail::DetailShelf::open("/nonexistent".into(), Default::default());
    let block = desk.starts();
    let frame = TICKS_PER_SECOND / 10;
    let at = |second: f64, open: i64| Wanted {
        at: seconds(second).ticks(),
        step: frame,
        open,
    };
    let part = SmoothPart {
        source: desk.film.clone(),
        retouch: retouch(&clean).mark(),
        look: SmoothLook::default(),
        // Смаз складывают из кадров самого файла: сеть для него не нужна.
        frames: vec![at(3.8, 0), at(4.2, 0), at(8.2, 0), at(8.4, frame * 16)],
    };
    let shelf = SmoothShelf::open(desk.folder.join("smooth"), SmoothLook::default(), 0.5);
    let shelves = RetouchShelves {
        clean: &clean,
        detail: &detail,
    };
    let neural = Neural::start(gpu(), || {}).unwrap();
    let made = paint_part(
        &gpu(),
        &neural,
        (&shelf, shelves),
        &part,
        &asking(block),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    is_passed(block, made);
}

#[test]
fn edges_open_the_coder_in_time() {
    let desk = Desk::new("edges");
    let block = desk.starts();
    let part = EdgePart {
        source: desk.film.clone(),
        profile: None,
        number: 0,
    };
    let shelf = desk.folder.join("edges");
    let cancel = AtomicBool::new(false);
    let made = edge_part(
        &gpu(),
        (&shelf, &part),
        &asking(block),
        &cancel,
        &mut |_| {},
    );
    is_passed(block, made);
}
