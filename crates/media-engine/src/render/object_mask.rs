//! Маска вырезанного предмета: кадр с плёнки в видеопамять, на картинку клипа и дальше в общий список масок.
use super::{
    color_mask::soften,
    geometry::{self, MaskSpace},
    mask::MASK_FORMAT,
    passes::{MaskRequest, Passes, Shader},
    steady,
};
use crate::{
    cutouts::{Cover, Films, OpenFilm},
    error::Result,
    steady::Steadied,
    time::MediaTime,
    timeline::{Cutout, Mask, MaskShape, ObjectMask, PixelSize, VisualClip},
};
use gpu::{Format, Gpu, Graph, Image, Purpose, Size, Texture};
use std::sync::Arc;

/// Самая высокая чёткость: при единице переход стал бы бесконечно крутым.
const CRISPEST: f64 = 0.98;
/// Плёнку, которая столько кадров не нужна, закрываем.
const IDLE_FRAMES: u64 = 120;

/// Кадр файла и его доля в показанной картинке: на замедлении в ней бывает несколько кадров.
pub(super) type Moments = Vec<(MediaTime, f32)>;

/// Маски предметов одного клипа, готовые для его картинки.
#[derive(Default)]
pub(super) struct Objects {
    /// Половины сторон картинки клипа в пикселях проекта.
    half: [f64; 2],
    ready: Vec<(Arc<Cutout>, Image)>,
}

impl Objects {
    fn find(&self, object: &ObjectMask) -> Option<Image> {
        let mut ready = self.ready.iter();
        ready
            .find(|(cutout, _)| is_same(cutout, &object.cutout))
            .map(|(_, image)| *image)
    }

    /// Есть ли среди масок предмет, который ещё не вырезан на этом кадре. Половина списка масок хуже, чем
    /// никакого, поэтому ждёт весь список.
    pub(super) fn awaits(&self, masks: &[Mask]) -> bool {
        masks.iter().any(|mask| match &mask.shape {
            MaskShape::Object(object) => mask.opacity > 0.0 && self.find(object).is_none(),
            _ => false,
        })
    }

    /// Рисует предмет размера `size`; мягкая маска бывает меньше, её растянет тот, кто читает. `None` — ещё не
    /// вырезан.
    pub(super) fn draw(
        &self,
        passes: &mut Passes,
        graph: &mut Graph,
        (mask, object): (&Mask, &ObjectMask),
        space: &MaskSpace,
        (size, pixels_per_unit): (PixelSize, f64),
    ) -> Result<Option<Image>> {
        let Some(image) = self.find(object) else {
            return Ok(None);
        };
        let shape = [
            self.half[0],
            self.half[1],
            mask.expansion,
            object.crispness.clamp(0.0, CRISPEST),
        ];
        let parameters = Parameters {
            to_shape: geometry::shader_rows(&space.clip),
            shape: shape.map(|number| number as f32),
        };
        let target = graph.canvas(size.into(), MASK_FORMAT);
        let request = MaskRequest {
            shader: Shader::ObjectMask,
            target,
            previous: image,
            field: image,
            parameters: bytemuck::bytes_of(&parameters),
        };
        passes.add_mask(graph, request)?;
        soften(passes, graph, target, mask.feather * pixels_per_unit, size).map(Some)
    }
}

/// Параметры `object_mask.wgsl`; порядок полей тот же.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    to_shape: [[f32; 4]; 3],
    shape: [f32; 4],
}

fn is_same(a: &Arc<Cutout>, b: &Arc<Cutout>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

/// Открытая плёнка одного предмета.
struct Known {
    cutout: Arc<Cutout>,
    films: Films,
    rough: Option<OpenFilm>,
    fine: Option<OpenFilm>,
    /// Последний показанный кадр: на паузе он нужен снова и снова.
    shown: Option<Shown>,
    used_at: u64,
}

struct Shown {
    moments: Moments,
    is_fine: bool,
    texture: Texture,
}

impl Known {
    /// Маска в момент файла: готовая с мягким краем или хотя бы форма.
    fn cover(&mut self, moment: MediaTime) -> Option<(Cover, bool)> {
        let fine = self.films.fine.as_deref();
        if let Some(path) = fine
            && let Some(cover) = newest(&mut self.fine, path, moment)
        {
            return Some((cover, true));
        }
        newest(&mut self.rough, &self.films.rough, moment).map(|cover| (cover, fine.is_none()))
    }

    fn texture(&mut self, gpu: &Gpu, moments: &Moments) -> Result<Option<Texture>> {
        if let Some(shown) = &self.shown
            && shown.is_fine
            && shown.moments == *moments
        {
            return Ok(Some(shown.texture.clone()));
        }
        let mut mixed: Option<(Cover, bool)> = None;
        for (moment, share) in moments {
            let Some((cover, is_fine)) = self.cover(*moment) else {
                return Ok(None);
            };
            mixed = Some(match mixed {
                Some((before, was_fine)) => (mix(&before, &cover, *share), was_fine && is_fine),
                None => (cover, is_fine),
            });
        }
        let Some((cover, is_fine)) = mixed else {
            return Ok(None);
        };
        let size = Size::new(cover.width, cover.height);
        let row = cover.width as usize;
        let texture = gpu.upload_texture(Purpose::Table, size, Format::R8, &cover.points, row)?;
        self.shown = Some(Shown {
            moments: moments.clone(),
            is_fine,
            texture: texture.clone(),
        });
        Ok(Some(texture))
    }
}

/// Кадр с плёнки, которую, возможно, ещё пишут.
fn newest(film: &mut Option<OpenFilm>, path: &std::path::Path, moment: MediaTime) -> Option<Cover> {
    if film.is_none() {
        *film = OpenFilm::open(path);
    }
    let open = film.as_mut()?;
    if open.frame_at(moment).is_none() && !open.catch_up() {
        *film = None;
        return None;
    }
    open.cover_at(moment)
}

/// `share` — доля второй маски в смеси. Маски разного размера не смешиваются: остаётся вторая.
fn mix(before: &Cover, next: &Cover, share: f32) -> Cover {
    if (before.width, before.height) != (next.width, next.height) {
        return next.clone();
    }
    let pairs = before.points.iter().zip(&next.points);
    let mixed = pairs.map(|(before, next)| {
        let (before, next) = (f32::from(*before), f32::from(*next));
        (before + (next - before) * share).round() as u8
    });
    Cover {
        points: mixed.collect(),
        ..*next
    }
}

/// Открытые плёнки всех предметов.
#[derive(Default)]
pub(super) struct ObjectCache {
    known: Vec<Known>,
    frame: u64,
}

impl ObjectCache {
    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.known
            .retain(|known| known.used_at + IDLE_FRAMES > frame);
    }

    pub(super) fn clear(&mut self) {
        self.known.clear();
    }

    /// Готовит маски предметов для картинки клипа. `sides` — её стороны в пикселях проекта, `size` — в точках.
    /// Выправленному клипу маска нужна такая же выправленная.
    pub(super) fn prepare(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        masks: &[Mask],
        moments: &Moments,
        steadied: Option<&Steadied>,
        (sides, size): ((f64, f64), PixelSize),
    ) -> Result<Objects> {
        let mut objects = Objects {
            half: [sides.0 / 2.0, sides.1 / 2.0],
            ready: Vec::new(),
        };
        if moments.is_empty() {
            return Ok(objects);
        }
        // У каждого кадра смеси своя тряска. Выправить смесь нельзя, поэтому берём самый заметный кадр.
        let main = heaviest(moments);
        let moments = match steadied {
            Some(_) => &vec![(main, 1.0)],
            None => moments,
        };
        for mask in masks {
            let MaskShape::Object(object) = &mask.shape else {
                continue;
            };
            if objects.find(object).is_some() {
                continue;
            }
            let Some(known) = self.known(&object.cutout)? else {
                continue;
            };
            let Some(texture) = known.texture(passes.gpu(), moments)? else {
                continue;
            };
            let mut image = graph.external(&texture);
            if let Some(frame) = steadied.and_then(|steadied| steadied.frame_at(main)) {
                let aspect = sides.0.max(1.0).recip() * sides.1;
                let still = steady::Still {
                    frame,
                    aspect,
                    growth: [1.0; 2],
                };
                image = steady::lay(passes, graph, image, &still, size)?;
            }
            objects.ready.push((object.cutout.clone(), image));
        }
        Ok(objects)
    }

    /// `None` — исходника нет, и вырезать не из чего.
    fn known(&mut self, cutout: &Arc<Cutout>) -> Result<Option<&mut Known>> {
        let place = self.known.iter().position(|it| is_same(&it.cutout, cutout));
        let place = match place {
            Some(place) => place,
            None => {
                let Ok(films) = Films::of(cutout) else {
                    return Ok(None);
                };
                self.known.push(Known {
                    cutout: cutout.clone(),
                    films,
                    rough: None,
                    fine: None,
                    shown: None,
                    used_at: self.frame,
                });
                self.known.len() - 1
            }
        };
        let known = &mut self.known[place];
        known.used_at = self.frame;
        Ok(Some(known))
    }
}

/// Кадр с самой большой долей. Доли записаны по цепочке: каждая — в смеси всех кадров до неё.
fn heaviest(moments: &Moments) -> MediaTime {
    let mut best = (MediaTime::ZERO, 0.0);
    let mut rest = 1.0;
    for (moment, share) in moments.iter().rev() {
        let own = rest * share;
        rest -= own;
        if own > best.1 {
            best = (*moment, own);
        }
    }
    best.0
}

/// Маски-предметы клипа и его эффектов в этот момент.
pub(super) fn needed(clip: &VisualClip, at: MediaTime) -> Vec<Mask> {
    let mut masks = Vec::new();
    let mut take = |list: &[Mask]| {
        masks.extend(list.iter().filter(|mask| mask.is_object()).cloned());
    };
    take(&clip.masks.at(at));
    for effect in clip.effects.at(at).iter() {
        effect.each(&mut |masked| take(&masked.masks));
    }
    masks
}
