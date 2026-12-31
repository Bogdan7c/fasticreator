//! Маска вырезанного предмета: кадр с плёнки в видеопамять, на картинку клипа и дальше в общий список масок.
use super::{
    clean_color::{Cleaning, Kept, Reach},
    color_mask::soften,
    geometry::{self, MaskSpace},
    mask::MASK_FORMAT,
    object_film::{Known, Pictured},
    passes::{Inputs, MaskRequest, Passes, Shader},
    steady,
};
use crate::{
    cutouts::Films,
    error::{EngineError, Result},
    steady::Steadied,
    time::MediaTime,
    timeline::{
        Cutout, Mask, MaskOperation, MaskShape, Moment, ObjectMask, PixelSize, Takes, VisualClip,
    },
};
use gpu::{Draw, Graph, Image, Size};
use std::{path::PathBuf, sync::Arc};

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
    ready: Vec<Ready>,
    trouble: Option<Trouble>,
}

/// Почему масками этого кадра нельзя довольствоваться.
enum Trouble {
    /// Плёнка с кадром, который не прочесть: сам он уже не появится, и считать его надо заново.
    Damaged(PathBuf),
    /// Кадр готовый, а предмет к нему не вырезан.
    NotReady,
}

struct Ready {
    takes: Takes,
    /// С какой силой успокоен край: у двух масок одного предмета она бывает разная.
    quiet: f64,
    image: Image,
    /// Все её части вырезаны до конца. Пока считают, вместо них бывает форма без края или соседняя правка.
    is_final: bool,
}

impl Objects {
    /// Есть ли среди них маска, вместо которой стоит форма без края, прежний вырез или ничего: такой кадр ещё переменится.
    pub(super) fn is_unfinished(&self, masks: &[Mask]) -> bool {
        masks.iter().any(|mask| self.awaits_final(mask))
    }

    fn awaits_final(&self, mask: &Mask) -> bool {
        match &mask.shape {
            MaskShape::Object(object) => !self.is_final(object),
            _ => false,
        }
    }

    /// Что сказать о масках клипа. Второй раз о том же не говорят.
    pub(super) fn take_trouble(&mut self, clip: u64) -> Option<EngineError> {
        Some(match self.trouble.take()? {
            Trouble::Damaged(film) => EngineError::FilmDamaged(film),
            Trouble::NotReady => EngineError::NotCutOut { clip },
        })
    }

    fn known(&self, object: &ObjectMask) -> Option<&Ready> {
        let mut ready = self.ready.iter();
        ready.find(|ready| ready.quiet == object.quiet && ready.takes == object.takes)
    }

    fn find(&self, object: &ObjectMask) -> Option<Image> {
        self.known(object).map(|ready| ready.image)
    }

    fn is_final(&self, object: &ObjectMask) -> bool {
        self.known(object).is_some_and(|ready| ready.is_final)
    }

    /// Есть ли среди масок предмет, который ещё не вырезан на этом кадре. Половина списка масок хуже, чем
    /// никакого, поэтому ждёт весь список.
    pub(super) fn awaits(&self, masks: &[Mask]) -> bool {
        masks.iter().any(|mask| match &mask.shape {
            MaskShape::Object(object) => mask.opacity > 0.0 && self.find(object).is_none(),
            _ => false,
        })
    }

    /// Чей край на картинке клипа с такими масками надо очистить от старого фона.
    pub(super) fn cleanings(&self, masks: &[Mask]) -> Vec<Cleaning> {
        let wanted = masks.iter().filter_map(|mask| {
            let MaskShape::Object(object) = &mask.shape else {
                return None;
            };
            if object.clean <= 0.0 || mask.opacity <= 0.0 {
                return None;
            }
            let is_removed = mask.inverted != (mask.operation == MaskOperation::Subtract);
            let is_moved = mask.expansion != 0.0 || mask.feather > 0.0;
            Some(Cleaning {
                object: self.find(object)?,
                strength: object.clean,
                kept: if is_removed {
                    Kept::Ground
                } else {
                    Kept::Object
                },
                reach: if is_moved && masks.len() == 1 {
                    Reach::Beyond
                } else {
                    Reach::Edge
                },
            })
        });
        wanted.collect()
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

/// Открытые плёнки всех предметов.
#[derive(Default)]
pub(super) struct ObjectCache {
    known: Vec<Known>,
    frame: u64,
    /// Кадр идёт в готовый файл, и неготовая маска в нём — ошибка.
    is_strict: bool,
}

impl ObjectCache {
    /// Дальше маски обязаны быть готовы на каждом кадре.
    pub(super) const fn demand_ready(&mut self) {
        self.is_strict = true;
    }

    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.known
            .retain(|known| known.used_at() + IDLE_FRAMES > frame);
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
            trouble: None,
        };
        if moments.is_empty() {
            objects.trouble = self.trouble(&objects, masks);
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
            let Some((mut image, is_final)) = self.picture(passes, graph, object, moments)? else {
                continue;
            };
            if let Some(frame) = steadied.and_then(|steadied| steadied.frame_at(main)) {
                let aspect = sides.0.max(1.0).recip() * sides.1;
                let still = steady::Still {
                    frame,
                    aspect,
                    growth: [1.0; 2],
                };
                image = steady::lay(passes, graph, image, &still, size)?;
            }
            objects.ready.push(Ready {
                takes: object.takes.clone(),
                quiet: object.quiet,
                image,
                is_final,
            });
        }
        objects.trouble = self.trouble(&objects, masks);
        Ok(objects)
    }

    /// Готовому кадру нужны все маски до конца. А показ доволен и тем, что есть, но об испорченной плёнке говорит и он.
    fn trouble(&mut self, objects: &Objects, masks: &[Mask]) -> Option<Trouble> {
        let mut seen = masks.iter().filter(|mask| mask.opacity > 0.0);
        let is_lacking = seen.any(|mask| objects.awaits_final(mask));
        let mut damaged = None;
        for known in &mut self.known {
            damaged = known.take_damaged().or(damaged);
        }
        if self.is_strict {
            return is_lacking.then_some(Trouble::NotReady);
        }
        damaged.map(Trouble::Damaged)
    }

    /// Готовит сразу много масок: их сейчас попросят одну за другой.
    pub(super) fn read_ahead(
        &mut self,
        wanted: &[(Arc<Cutout>, MediaTime)],
        side: u32,
    ) -> Result<()> {
        let mut rest: Vec<_> = wanted.iter().collect();
        while let Some((cutout, _)) = rest.first() {
            let (own, others): (Vec<_>, Vec<_>) = rest
                .iter()
                .copied()
                .partition(|(other, _)| is_same(other, cutout));
            let moments: Vec<_> = own.iter().map(|(_, moment)| *moment).collect();
            if let Some(known) = self.known(cutout)? {
                known.read_ahead(&moments, side);
            }
            rest = others;
        }
        Ok(())
    }

    /// Маска показанной картинки. На замедлении в ней бывает несколько кадров файла, а между двумя правками — ещё и
    /// два показа одного предмета. Второе — вырезано ли всё это до конца. `None` — предмет здесь ещё не вырезан.
    fn picture(
        &mut self,
        passes: &mut Passes,
        graph: &mut Graph,
        object: &ObjectMask,
        moments: &Moments,
    ) -> Result<Option<(Image, bool)>> {
        let mut mixed: Option<(Image, Size)> = None;
        let mut is_final = true;
        // Доля всего, что уже смешано.
        let mut whole = 0.0;
        for (moment, share) in own_shares(moments) {
            for (cutout, part) in object.takes.at(moment) {
                let pictured = match self.known(cutout)? {
                    Some(known) => known.picture(passes, graph, moment, object.quiet)?,
                    None => None,
                };
                is_final &= pictured.as_ref().is_some_and(|own| own.is_final);
                // Пока один из двух показов считается, виден другой.
                let Some(Pictured {
                    image: next, size, ..
                }) = pictured
                else {
                    continue;
                };
                whole += share * part;
                let before = mixed.filter(|(_, before)| *before == size);
                mixed = Some(match before {
                    Some((before, _)) => {
                        let part = share * part / whole.max(f32::EPSILON);
                        (mix(passes, graph, [before, next], part, size)?, size)
                    }
                    // Форма и край разного размера не смешиваются: остаётся то, что позже.
                    None => (next, size),
                });
            }
        }
        if let Some((image, _)) = mixed {
            return Ok(Some((image, is_final)));
        }
        // Правка ещё считается. Без прежней маски клип мигнул бы целиком.
        let moment = heaviest(moments);
        for cutout in object.takes.stand_ins(moment) {
            if let Some(known) = self.known(&cutout)?
                && let Some(own) = known.picture(passes, graph, moment, object.quiet)?
            {
                return Ok(Some((own.image, false)));
            }
        }
        Ok(None)
    }

    /// `None` — исходника нет, и вырезать не из чего.
    fn known(&mut self, cutout: &Arc<Cutout>) -> Result<Option<&mut Known>> {
        let place = self
            .known
            .iter()
            .position(|it| is_same(it.cutout(), cutout));
        let place = match place {
            Some(place) => place,
            None => {
                let Ok(films) = Films::of(cutout) else {
                    return Ok(None);
                };
                self.known.push(Known::new(cutout.clone(), films));
                self.known.len() - 1
            }
        };
        let known = &mut self.known[place];
        known.begin(self.frame);
        Ok(Some(known))
    }
}

fn mix(
    passes: &mut Passes,
    graph: &mut Graph,
    images: [Image; 2],
    share: f32,
    size: Size,
) -> Result<Image> {
    let target = graph.canvas(size, MASK_FORMAT);
    let request = Inputs {
        label: "Mixed masks",
        shader: Shader::MixedMasks,
        target,
        images: images.to_vec(),
        parameters: bytemuck::bytes_of(&share),
        bands: Draw::WHOLE,
        places: Vec::new(),
    };
    passes.add_inputs(graph, request)?;
    Ok(target)
}

/// Доля каждого кадра во всей картинке; вместе они дают единицу. В [`Moments`] доля — в смеси всех кадров до него.
fn own_shares(moments: &Moments) -> Vec<(MediaTime, f32)> {
    let mut rest = 1.0;
    let mut shares: Vec<_> = moments
        .iter()
        .enumerate()
        .rev()
        .map(|(number, (moment, share))| {
            // Первому кадру смешиваться было не с чем.
            let own = if number == 0 { rest } else { rest * share };
            rest -= own;
            (*moment, own)
        })
        .collect();
    shares.reverse();
    shares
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
pub(super) fn needed(clip: &VisualClip, at: Moment<'_>) -> Vec<Mask> {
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
