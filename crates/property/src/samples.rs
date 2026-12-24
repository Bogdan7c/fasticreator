//! Значения, которые зависят от других значений, на нужный момент.
//!
//! Спрашивают всегда пару «чьё, на какой момент». Момент важен: связь с задержкой читает источник
//! в прошлом, а смаз движения — внутри кадра. Ответ зависит только от этой пары, поэтому просмотр,
//! перемотка и экспорт совпадают, в каком бы порядке ни спрашивали.
use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

/// Чьё значение и на какой момент, в тиках проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Need<K> {
    pub key: K,
    pub at: i64,
}

/// Владелец значений. Зависимости он называет заранее, а не находит по ходу счёта.
pub trait Values<K, V> {
    /// Чужие значения, без которых это не посчитать.
    fn needs(&self, wanted: Need<K>) -> Vec<Need<K>>;

    /// Само значение. `ready` отдаёт то, что названо в [`Self::needs`]; `None` — источника больше
    /// нет или он не посчитан. Что тогда показать, решает владелец.
    fn settle(&self, wanted: Need<K>, ready: &dyn Fn(Need<K>) -> Option<V>) -> Option<V>;
}

/// Посчитанные значения. Живут, пока не изменился документ: дальше их создают заново.
#[derive(Debug)]
pub struct Samples<K, V> {
    known: HashMap<Need<K>, Option<V>>,
    most: usize,
}

/// Что делать с очередным значением.
enum Step<K> {
    /// Посмотреть, чего ему не хватает.
    Open(Need<K>),
    /// Всё нужное уже посчитано.
    Settle(Need<K>),
}

impl<K: Copy + Eq + Hash, V: Clone> Samples<K, V> {
    /// `most` — сколько ответов помнить между вопросами. Владелец берёт это число из настроек.
    pub fn new(most: usize) -> Self {
        Self {
            known: HashMap::new(),
            most,
        }
    }

    /// `None` — такого значения нет.
    ///
    /// Связи обязаны быть без кругов: за этим следит [`crate::Links`]. Если круг всё же попал сюда,
    /// счёт закончится, а замкнувшееся значение останется без источника.
    pub fn value(&mut self, values: &impl Values<K, V>, wanted: Need<K>) -> Option<V> {
        if let Some(known) = self.known.get(&wanted) {
            return known.clone();
        }
        // Полный запас сбрасывается до счёта: посреди цепочки нужное выбросить нельзя.
        if self.known.len() >= self.most {
            self.known.clear();
        }
        // Очередь своя, а не вызовы самого себя: длинная цепочка связей не переполнит стек.
        let mut steps = vec![Step::Open(wanted)];
        // Чьи значения ждут ответа источников. Круг с задержкой каждый раз спрашивает другой момент,
        // поэтому узнать его можно только по самой ручке.
        let mut waiting = HashSet::new();
        while let Some(step) = steps.pop() {
            match step {
                Step::Open(need) => {
                    if !self.known.contains_key(&need) && waiting.insert(need.key) {
                        steps.push(Step::Settle(need));
                        steps.extend(values.needs(need).into_iter().map(Step::Open));
                    }
                }
                Step::Settle(need) => {
                    let ready = |other| self.known.get(&other).cloned().flatten();
                    let value = values.settle(need, &ready);
                    waiting.remove(&need.key);
                    self.known.insert(need, value);
                }
            }
        }
        self.known.get(&wanted).cloned().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Knob, KnobValue, Links, description};
    use std::cell::RefCell;

    /// Ручка, которую ведёт другая ручка: множитель, сдвиг и задержка, как у будущей связи.
    struct Link {
        reader: &'static str,
        source: &'static str,
        times: f32,
        delay: i64,
    }

    /// Маленький проект: у каждой ручки своё движение, а поверх него связи.
    struct Scene {
        knobs: Vec<Knob>,
        links: Vec<Link>,
        counted: RefCell<Vec<Need<&'static str>>>,
    }

    impl Scene {
        fn new(links: Vec<Link>) -> Self {
            let knob = |id: &str| {
                format!(
                    "[[knob]]\nid = \"{id}\"\nname = \"{id}\"\nabout = \"Test\"\ntype = \"float\"\n\
                     default = 0\nslider = [0, 100]\n"
                )
            };
            let text = ["bass", "scale", "opacity"].map(knob).concat();
            Self {
                knobs: description::read_list(&text).unwrap(),
                links,
                counted: RefCell::default(),
            }
        }

        fn link_of(&self, reader: &str) -> Option<&Link> {
            self.links.iter().find(|link| link.reader == reader)
        }

        fn number(
            &self,
            samples: &mut Samples<&'static str, KnobValue>,
            key: &'static str,
            at: i64,
        ) -> Option<f32> {
            samples.value(self, Need { key, at })?.number()
        }
    }

    impl Values<&'static str, KnobValue> for Scene {
        fn needs(&self, wanted: Need<&'static str>) -> Vec<Need<&'static str>> {
            let link = self.link_of(wanted.key);
            link.map(|link| Need {
                key: link.source,
                at: wanted.at - link.delay,
            })
            .into_iter()
            .collect()
        }

        fn settle(
            &self,
            wanted: Need<&'static str>,
            ready: &dyn Fn(Need<&'static str>) -> Option<KnobValue>,
        ) -> Option<KnobValue> {
            self.counted.borrow_mut().push(wanted);
            let mut knobs = self.knobs.iter();
            let knob = knobs.find(|knob| knob.id().as_str() == wanted.key)?;
            // Своё движение — просто номер тика; ведомая ручка слушает источник.
            let value = match self.link_of(wanted.key) {
                None => wanted.at as f32,
                Some(link) => {
                    let source = self.needs(wanted).first().copied().and_then(ready)?;
                    source.number()? * link.times
                }
            };
            knob.accepted(&KnobValue::Number(value))
        }
    }

    fn link(reader: &'static str, source: &'static str, times: f32, delay: i64) -> Link {
        Link {
            reader,
            source,
            times,
            delay,
        }
    }

    #[test]
    fn a_chain_of_links_with_a_delay_reads_the_right_moments() {
        let scene = Scene::new(vec![
            link("opacity", "scale", 0.5, 0),
            link("scale", "bass", 2.0, 10),
        ]);
        let mut samples = Samples::new(100);
        // Басу в тот момент 30 тиков, масштаб вдвое больше, прозрачность вдвое меньше масштаба.
        assert_eq!(scene.number(&mut samples, "opacity", 40), Some(30.0));
        assert_eq!(scene.number(&mut samples, "scale", 40), Some(60.0));
        // Предел действует на каждом звене, а не только в конце.
        assert_eq!(scene.number(&mut samples, "opacity", 90), Some(50.0));
        // Перемотка назад и другой порядок вопросов ответа не меняют.
        let mut fresh = Samples::new(100);
        assert_eq!(scene.number(&mut fresh, "opacity", 40), Some(30.0));
    }

    #[test]
    fn each_value_is_counted_once_and_memory_is_bounded() {
        let scene = Scene::new(vec![
            link("opacity", "bass", 1.0, 0),
            link("scale", "bass", 1.0, 0),
        ]);
        let mut samples = Samples::new(3);
        for key in ["opacity", "scale", "opacity"] {
            assert_eq!(scene.number(&mut samples, key, 7), Some(7.0));
        }
        assert_eq!(scene.counted.borrow().len(), 3);
        for at in 0..50 {
            assert_eq!(scene.number(&mut samples, "opacity", at), Some(at as f32));
        }
        assert!(samples.known.len() <= 4);
    }

    #[test]
    fn a_missing_source_is_not_a_zero() {
        let scene = Scene::new(vec![link("opacity", "vanished", 1.0, 0)]);
        assert_eq!(scene.number(&mut Samples::new(10), "opacity", 5), None);
    }

    /// Круг не пускают связи, но зависнуть на нём нельзя в любом случае.
    #[test]
    fn a_circle_ends_without_an_answer() {
        assert!(Links::default().connect("scale", "scale").is_err());
        for delay in [0, 1] {
            let scene = Scene::new(vec![
                link("scale", "opacity", 1.0, delay),
                link("opacity", "scale", 1.0, delay),
            ]);
            assert_eq!(scene.number(&mut Samples::new(10), "scale", 5), None);
        }
    }
}
