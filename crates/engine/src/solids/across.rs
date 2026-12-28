//! Верёвка и ткань, которые провели прямо поверх предмета.
//!
//! Если линия задевает предмет с краю, расчёт вытолкнет её наружу, и она ляжет на него: так верёвку и вешают на блок.
//! Но если она идёт посередине, ближайший выход у одних узелков сверху, а у других снизу. Вытолкнуть её тогда некуда:
//! она застряла бы внутри и дёргалась. Такая линия висит перед предметом и его не касается.
use super::{
    actor::Actor,
    cast::{Cast, Strip},
    fasten::turned,
    limp::{BundleKind, Owner},
};
use physics::Form;

type Point = [f32; 2];

impl Cast {
    /// Разводит гибкое с теми предметами, поверх которых его провели.
    pub(super) fn part_drawn_across(&mut self) {
        let strips = self.strips.iter();
        let sheets = strips.filter(|strip| !matches!(strip.kind, BundleKind::Jelly { .. }));
        let mut across: Vec<(usize, usize)> = Vec::new();
        for strip in sheets {
            let Some((step, knots)) = self.drawn_at(strip) else {
                continue;
            };
            for (number, actor) in self.actors.iter().enumerate() {
                let pair = (strip.group, number);
                if !across.contains(&pair) && self.is_across(actor, number, (step, &knots)) {
                    across.push(pair);
                }
            }
        }
        for pair in across {
            if !self.apart.contains(&pair) {
                self.apart.push(pair);
            }
        }
    }

    /// Шаг, на котором кусок отпускают, и где тогда стоят его узелки.
    fn drawn_at(&self, strip: &Strip) -> Option<(i64, Vec<Point>)> {
        let spots = strip.knots.iter().map(|knot| knot.spot);
        match strip.owner {
            Owner::Matter(_) | Owner::Gas(_) | Owner::Waves => None,
            Owner::Rope(rope) => Some((self.links[rope].steps().start, spots.collect())),
            Owner::Actor(actor) => {
                let actor = &self.actors[actor];
                let step = actor.released()?;
                let (hold, size) = actor.limp_hold(step, self.units);
                let place = |spot: Point| {
                    let [x, y] = turned(spot.map(|side| side * size), hold.turn);
                    [x + hold.place[0], y + hold.place[1]]
                };
                Some((step, spots.map(place).collect()))
            }
        }
    }

    fn is_across(&self, actor: &Actor, number: usize, (step, knots): (i64, &[Point])) -> bool {
        // Упавший раньше лежит неизвестно где: пусть просто сталкивается.
        if actor.released().is_some_and(|released| released < step) {
            return false;
        }
        let stands = actor.stands_before(step);
        let bodies = self.bodies.iter().filter(|body| body.actor == number);
        bodies
            .filter_map(|body| Some((body, stands.get(body.part)?)))
            .any(|(body, stand)| {
                let (hold, size) = stand.hold(body.middle, self.units);
                let own = |place: &Point| {
                    let away = [place[0] - hold.place[0], place[1] - hold.place[1]];
                    turned(away, -hold.turn).map(|side| side / size)
                };
                let knots: Vec<Point> = knots.iter().map(own).collect();
                has_no_way_out(&self.forms[body.form], &knots)
            })
    }
}

/// Смотрят ли ближайшие выходы у точек внутри формы в разные стороны.
fn has_no_way_out(form: &Form, points: &[Point]) -> bool {
    let ways = points.iter().filter_map(|point| form.way_out(*point));
    let ways: Vec<Point> = ways
        .filter_map(|[x, y]| {
            let long = x.hypot(y);
            (long > 0.0).then(|| [x / long, y / long])
        })
        .collect();
    let sum = ways
        .iter()
        .fold([0.0; 2], |sum, way| [sum[0] + way[0], sum[1] + way[1]]);
    ways.iter()
        .any(|way| way[0] * sum[0] + way[1] * sum[1] < 0.0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use physics::Outline;

    /// Верёвка поперёк круга на высоте `y` с прогибом `sag` в середине.
    fn across(y: f32, sag: f32) -> Vec<Point> {
        let steps = (-20..=20).map(|step| step as f32 / 10.0);
        steps.map(|x| [x, y + sag * (1.0 - x * x / 4.0)]).collect()
    }

    #[test]
    fn only_a_line_through_the_middle_has_no_way_out() {
        let disc = Form::new(&Outline::Disc { radius: 1.0 }).unwrap();
        for (line, wanted) in [
            (across(-3.0, 0.0), false),
            (across(-0.9, 0.0), false),
            (across(-0.3, 0.0), false),
            (across(0.4, 0.0), false),
            (across(-0.9, 1.0), true),
            (Vec::new(), false),
        ] {
            assert_eq!(has_no_way_out(&disc, &line), wanted, "{line:?}");
        }
        // Полотнище накрыло предмет целиком.
        let sheet: Vec<Point> = [-0.5, 0.0, 0.5]
            .iter()
            .flat_map(|y| across(*y, 0.0))
            .collect();
        assert!(has_no_way_out(&disc, &sheet));
    }
}
