//! Кадр файла для клипа: из лёгкой копии, если она есть и годится, иначе из оригинала.
use super::{
    FrameRenderer, SourcePicture, exposure,
    passes::{EMPTY_SLOTS, PassRequest, Shader, TRANSPARENT, WORKING_FORMAT},
    readers::Reading,
    source::OriginalFrame,
};
use crate::{
    copies::CopyFrame,
    decode::stream::{DecodePath, Footage},
    error::{EngineError, Result},
    proxies::ProxyShelf,
    render::{colour::Space, fusion::Chain},
    time::MediaTime,
    timeline::PixelSize,
};
use gpu::{Graph, Load, Purpose, Texture};
use std::path::Path;

/// Читатели копий стоят рядом с читателем клипа: номера клипов до таких чисел не доходят. Куски
/// чередуются, поэтому следующий открывается, пока прежний ещё показан.
const PROXY_READERS: [u64; 2] = [u64::MAX - 4, u64::MAX - 5];
/// Имя читателя для файла, у которого клипа нет.
const NO_CLIP: [u64; 1] = [0];

/// Насколько точной нужна картинка.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Detail {
    /// Всё из исходных файлов.
    #[default]
    Exact,
    /// Важнее успеть: годятся готовые кадры мельче экрана и лёгкие копии файлов, если они есть.
    Fast(Option<ProxyShelf>),
}

/// Кадр файла вместе со своим временем.
pub(super) struct FilePicture {
    pub(super) picture: SourcePicture,
    pub(super) from: MediaTime,
    pub(super) until: Option<MediaTime>,
    pub(super) decode_path: DecodePath,
}

/// Кадр исходника, который переписывают в копию.
pub(crate) struct FootageFrame {
    picture: SourcePicture,
    pub(crate) from: MediaTime,
    pub(crate) until: Option<MediaTime>,
    /// `None` — у кадра есть прозрачность.
    pub(crate) original: Option<OriginalFrame>,
}

impl FrameRenderer {
    pub(crate) fn set_detail(&mut self, detail: Detail) {
        self.detail = detail;
    }

    /// Кадр файла в его момент `at` для клипа `clip`.
    pub(super) fn file_picture(
        &mut self,
        clip: &[u64],
        file: &Path,
        at: MediaTime,
        reading: Reading,
    ) -> Result<Option<FilePicture>> {
        if let Some(light) = self.light_frame(file, at) {
            match self.light_picture(clip, &light, reading) {
                Ok(Some(picture)) => {
                    self.is_rough = true;
                    return Ok(Some(picture));
                }
                broken => {
                    let reason = broken
                        .err()
                        .map_or_else(String::new, |error| error.to_string());
                    eprintln!("Лёгкая копия не прочитана, кадр взят из оригинала. {reason}");
                    if let Detail::Fast(Some(proxies)) = &self.detail {
                        proxies.lost(&light.film);
                    }
                }
            }
        }
        let Some((picture, decode_path)) = self.source_picture(clip, file, at, reading)? else {
            return Ok(None);
        };
        let kept = self.readers.get_mut(clip).and_then(|open| {
            open.awaited = false;
            open.remembered(at.max(MediaTime::ZERO))
        });
        let (from, until) = kept.map_or((picture.from(), None), |kept| (kept.from, kept.until));
        Ok(Some(FilePicture {
            picture,
            from,
            until,
            decode_path,
        }))
    }

    fn light_frame(&self, file: &Path, at: MediaTime) -> Option<CopyFrame> {
        let Detail::Fast(Some(proxies)) = &self.detail else {
            return None;
        };
        proxies.frame(file, at.max(MediaTime::ZERO))
    }

    fn light_picture(
        &mut self,
        clip: &[u64],
        light: &CopyFrame,
        reading: Reading,
    ) -> Result<Option<FilePicture>> {
        let key = reader_of(clip, light);
        let reading = Reading {
            footage: Footage::Prepared,
            ..reading
        };
        let shown = self.source_picture(&key, &light.film, light.moment, reading)?;
        if let Some(open) = self.readers.get_mut(&key) {
            open.awaited = false;
        }
        Ok(shown.map(|(picture, decode_path)| FilePicture {
            picture: picture.standing_for(light.original, light.from),
            from: light.from,
            until: light.until,
            decode_path,
        }))
    }

    /// Заранее открывает то, из чего клип возьмёт кадр `at`.
    pub(super) fn open_ahead(
        &mut self,
        clip: &[u64],
        file: &Path,
        at: MediaTime,
        reading: Reading,
    ) {
        let Some(light) = self.light_frame(file, at) else {
            if !self.is_reading(clip) {
                self.opener.open(clip, file, at, reading);
            }
            return;
        };
        let key = reader_of(clip, &light);
        let is_open = self.readers.get(&key);
        if !is_open.is_some_and(|open| open.reads(&light.film)) {
            let reading = Reading {
                footage: Footage::Prepared,
                ..reading
            };
            self.opener.open(&key, &light.film, light.moment, reading);
        }
    }

    /// Кадр исходного файла для записи копии.
    pub(crate) fn footage_frame(&mut self, file: &Path, at: MediaTime) -> Result<FootageFrame> {
        const READING: Reading = Reading {
            backward: false,
            blended: false,
            footage: Footage::Imported,
        };
        let shown = self.source_picture(&NO_CLIP, file, at, READING)?;
        let (picture, _) = shown.ok_or_else(|| EngineError::decode(file, "нет ни одного кадра"))?;
        let kept = self.readers.get(NO_CLIP.as_slice());
        let kept = kept.and_then(|open| open.newest());
        let (from, until) = kept.map_or((picture.from(), None), |kept| (kept.from, kept.until));
        Ok(FootageFrame {
            original: picture.describe(),
            picture,
            from,
            until,
        })
    }

    /// Числа кадра, уложенные для копии размера `size`.
    pub(crate) fn packed_picture(
        &mut self,
        frame: &FootageFrame,
        size: PixelSize,
    ) -> Result<Texture> {
        self.packed_pictures(&[(frame.picture.clone().packed(), 1.0)], size)
    }

    /// То же, но к кадру примешан чистый: `share` — сколько от чистого взять.
    pub(super) fn packed_mix(
        &mut self,
        frame: &FootageFrame,
        clean: SourcePicture,
        share: f32,
        size: PixelSize,
    ) -> Result<Texture> {
        let own = frame.picture.clone().packed();
        if share >= 1.0 {
            return self.packed_pictures(&[(clean, 1.0)], size);
        }
        self.packed_pictures(&[(own, 1.0), (clean, share)], size)
    }

    /// Каждая следующая картинка ложится поверх прошлых со своей долей.
    fn packed_pictures(
        &mut self,
        pictures: &[(SourcePicture, f32)],
        size: PixelSize,
    ) -> Result<Texture> {
        let gpu = self.passes.gpu().clone();
        let texture = gpu.create_texture(Purpose::Picture, size.into(), WORKING_FORMAT)?;
        let mut graph = Graph::default();
        let mut mixed = None;
        for (packed, share) in pictures {
            if let Some(surface) = packed.surface() {
                // Поверхность вернётся декодеру, только когда видеокарта её прочтёт.
                graph.keep(surface);
            }
            // Одна выборка посреди четырёх точек усредняет их точно. Мельче — вторым таким же шагом.
            let (width, _) = packed.display_size();
            let is_far = width > f64::from(size.width) * 2.0 + 4.0;
            let step = if is_far {
                PixelSize {
                    width: size.width * 2,
                    height: size.height * 2,
                }
            } else {
                size
            };
            let first = packed.develop(&mut graph, step);
            let mut chain = Chain::from_source(first, step, packed.tone());
            let next = chain
                .settle_as(&mut self.passes, &mut graph, Space::Screen)?
                .image;
            mixed = Some(match mixed {
                None => next,
                Some(before) => {
                    exposure::mix(&mut self.passes, &mut graph, [before, next], *share, step)?
                }
            });
        }
        let whole = mixed.ok_or_else(|| EngineError::InvalidRequest("нет картинки".into()))?;
        let target = graph.external(&texture);
        self.passes.add(
            &mut graph,
            PassRequest {
                label: "Proxy",
                shader: Shader::Copy,
                target,
                load: Load::Clear(TRANSPARENT),
                first: whole,
                second: None,
                slots: &EMPTY_SLOTS,
            },
        )?;
        graph.run(&gpu, &mut self.canvases, |_| {})?;
        Ok(texture)
    }
}

/// Размер готового кадра. Кодер принимает только чётные стороны.
pub(crate) fn fitted(PixelSize { width, height }: PixelSize, longest: u32) -> PixelSize {
    let share = f64::from(longest) / f64::from(width.max(height).max(1));
    let side = |side: u32| {
        let exact = f64::from(side) * share.min(1.0);
        ((exact / 2.0).round() as u32 * 2).max(2)
    };
    PixelSize {
        width: side(width),
        height: side(height),
    }
}

fn reader_of(clip: &[u64], light: &CopyFrame) -> Vec<u64> {
    let reader = PROXY_READERS[light.part as usize % PROXY_READERS.len()];
    clip.iter().copied().chain([reader]).collect()
}
