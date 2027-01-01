//! Где у предмета плоская поверхность: углы, которые поставили на одном или нескольких кадрах.
//!
//! Трекер ведёт рамку предмета и может понемногу уплывать. Человек поправляет углы там, где это
//! заметно, а между поправленными кадрами поправка меняется плавно. Искать заново для этого не
//! нужно. Углы записаны так, как они стояли бы в первом кадре предмета, поэтому поправка — это
//! только отличие от того, что нашёл трекер.
use super::{Corners, MotionPath, Outline, WhenHidden, path::Blend};
use crate::model::time::Time;
use projection::Projection;

/// Углы, поставленные на одном кадре файла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitKey {
    /// С какого момента файла виден этот кадр.
    pub at: Time,
    /// Углы в первом кадре предмета, в долях ширины картинки.
    pub corners: Corners,
}

essence::essence! {
    struct FitKey { at, corners }
}

/// Все поставленные углы по порядку. Пусто — поверхностью считается сама рамка.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SurfaceFit {
    keys: Vec<FitKey>,
    /// Номер углов, поставленных первыми: по ним поверхность разворачивают в плоский прямоугольник.
    /// Он один на весь путь, иначе привязанное ездило бы по поверхности от каждой поправки.
    main: usize,
}

essence::essence! {
    struct SurfaceFit { keys, main }
}

/// Правка углов поверхности.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FitEdit {
    /// Поставить углы на кадре, который виден в момент файла `at`.
    Put { at: Time, corners: Corners },
    /// Забыть углы этого кадра.
    Remove { at: Time },
    /// Поверхность снова сама рамка.
    Clear,
}

impl SurfaceFit {
    pub fn placed(at: Time, corners: Corners) -> Self {
        Self {
            keys: vec![FitKey { at, corners }],
            main: 0,
        }
    }

    /// `None` — кадры не по порядку, углы сложились или главных углов нет.
    pub fn restored(keys: Vec<FitKey>, main: Time) -> Option<Self> {
        let in_order = keys.windows(2).all(|pair| pair[0].at < pair[1].at);
        let is_sound = keys.iter().all(|key| key.corners.sound().is_some());
        let main = keys.iter().position(|key| key.at == main)?;
        (in_order && is_sound).then_some(Self { keys, main })
    }

    pub fn keys(&self) -> &[FitKey] {
        &self.keys
    }

    pub const fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn key_at(&self, at: Time) -> Option<&FitKey> {
        self.keys.iter().find(|key| key.at == at)
    }

    /// Углы, поставленные первыми.
    pub fn main(&self) -> Option<&FitKey> {
        self.keys.get(self.main)
    }

    /// Углы в момент файла `at`: между поправками — посередине, за крайними — как у крайней.
    pub fn at(&self, at: Time) -> Option<Corners> {
        let next = self.keys.partition_point(|key| key.at <= at);
        let before = next.checked_sub(1).map(|index| self.keys[index]);
        match (before, self.keys.get(next)) {
            (Some(before), Some(after)) => {
                let passed = (at.ticks() - before.at.ticks()) as f64;
                let share = passed / (after.at.ticks() - before.at.ticks()) as f64;
                let between = before.corners.toward(&after.corners, share as f32);
                // Поправки, которые противоречат друг другу, могли сложить углы.
                Some(between.sound().unwrap_or(before.corners))
            }
            (Some(only), None) => Some(only.corners),
            (None, Some(only)) => Some(only.corners),
            (None, None) => None,
        }
    }

    pub(super) fn put(&mut self, at: Time, corners: Corners) {
        match self.keys.binary_search_by_key(&at, |key| key.at) {
            Ok(index) => self.keys[index].corners = corners,
            Err(index) => {
                if index <= self.main && !self.keys.is_empty() {
                    self.main += 1;
                }
                self.keys.insert(index, FitKey { at, corners });
            }
        }
    }

    pub(super) fn remove(&mut self, at: Time) {
        if let Ok(index) = self.keys.binary_search_by_key(&at, |key| key.at) {
            self.keys.remove(index);
            if index < self.main {
                self.main -= 1;
            }
            // Главными становятся соседние.
            self.main = self.main.min(self.keys.len().saturating_sub(1));
        }
    }

    /// Путь пересчитали. На экране углы обязаны остаться там, куда их поставил человек, поэтому
    /// их отличие от пути считается заново. Там, где предмета теперь не видно, сверять не с чем.
    pub(in crate::model) fn after_mending(
        &self,
        outline: &Outline,
        old: &MotionPath,
        new: &MotionPath,
    ) -> Self {
        let home = outline.corners();
        let shown = |path: &MotionPath, at| path.shown_surface(at, 0.0, WhenHidden::Continue);
        let keys = self.keys.iter().map(|key| {
            let (was, now) = (shown(old, key.at), shown(new, key.at));
            let is_seen = new.is_seen_at(key.at);
            let corners = (is_seen && was != now)
                .then(|| {
                    let on_screen = Projection::between(&home.into(), &was.into())?;
                    let back = Projection::between(&now.into(), &home.into())?;
                    let shown = on_screen.apply_quad(&key.corners.into())?;
                    Corners::from(back.apply_quad(&shown)?).sound()
                })
                .flatten();
            FitKey {
                corners: corners.unwrap_or(key.corners),
                ..*key
            }
        });
        Self {
            keys: keys.collect(),
            main: self.main,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        mask::MaskVector,
        tracking::{
            PathPoint,
            scene::{OUTLINE, path, seconds},
        },
    };

    fn moved(by: f32) -> Corners {
        OUTLINE
            .corners()
            .map(|corner| corner.plus(MaskVector::new(by, 0.0)))
    }

    fn away(corners: Corners) -> f32 {
        corners.0[0].minus(OUTLINE.corners().0[0]).x
    }

    #[test]
    fn a_fix_blends_between_the_moments_it_was_made_at() {
        let mut fit = SurfaceFit::default();
        assert_eq!(fit.at(seconds(1.0)), None);
        fit.put(seconds(2.0), moved(0.0));
        assert_eq!(
            fit.at(seconds(9.0)),
            Some(moved(0.0)),
            "одни углы — на весь путь"
        );
        fit.put(seconds(6.0), moved(0.04));
        let at = |time| away(fit.at(seconds(time)).unwrap());
        assert!((at(4.0) - 0.02).abs() < 1e-6);
        assert!(at(0.0).abs() < 1e-6 && (at(8.0) - 0.04).abs() < 1e-6);
    }

    #[test]
    fn the_first_corners_stay_the_main_ones() {
        let mut fit = SurfaceFit::placed(seconds(5.0), moved(0.01));
        fit.put(seconds(1.0), moved(0.02));
        fit.put(seconds(8.0), moved(0.03));
        assert_eq!(fit.main().unwrap().at, seconds(5.0));
        fit.put(seconds(5.0), moved(0.05));
        assert_eq!(fit.keys().len(), 3);
        assert_eq!(fit.main().unwrap().corners, moved(0.05));
        fit.remove(seconds(1.0));
        assert_eq!(fit.main().unwrap().at, seconds(5.0));
        fit.remove(seconds(5.0));
        assert_eq!(fit.main().unwrap().at, seconds(8.0));
        fit.remove(seconds(3.0));
        fit.remove(seconds(8.0));
        assert_eq!(fit, SurfaceFit::default());
    }

    #[test]
    fn corners_stay_on_the_screen_when_the_path_is_counted_again() {
        let old = path();
        // Новый путь идёт на сотую правее прежнего.
        let shift = MaskVector::new(0.01, 0.0);
        let points = old.points().iter().map(|point| PathPoint {
            surface: point.surface.map(|corner| corner.plus(shift)),
            ..*point
        });
        let new = MotionPath::new(points.collect()).unwrap();
        let fit = SurfaceFit::placed(seconds(2.0), moved(0.0));
        let screen = |fit: &SurfaceFit, path: &MotionPath| {
            let shown = path.shown_surface(seconds(2.0), 0.0, WhenHidden::Continue);
            let on = Projection::between(&OUTLINE.corners().into(), &shown.into()).unwrap();
            Corners::from(
                on.apply_quad(&fit.at(seconds(2.0)).unwrap().into())
                    .unwrap(),
            )
        };
        let known = screen(&fit, &old);
        let after = screen(&fit.after_mending(&OUTLINE, &old, &new), &new);
        for (one, other) in known.0.iter().zip(after.0) {
            assert!(one.minus(other).length() < 1e-5);
        }
        assert_eq!(fit.after_mending(&OUTLINE, &old, &old), fit);
    }

    #[test]
    fn a_broken_file_is_not_a_fit() {
        let key = |at| FitKey {
            at: seconds(at),
            corners: moved(0.0),
        };
        assert!(SurfaceFit::restored(vec![key(1.0), key(2.0)], seconds(2.0)).is_some());
        assert_eq!(
            SurfaceFit::restored(vec![key(2.0), key(1.0)], seconds(2.0)),
            None
        );
        assert_eq!(SurfaceFit::restored(vec![key(1.0)], seconds(2.0)), None);
        assert_eq!(SurfaceFit::restored(Vec::new(), seconds(2.0)), None);
    }
}
