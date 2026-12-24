//! Кто от чьего значения зависит.
//!
//! Связи хранятся отдельно от владельцев ручек и называют их постоянными ключами `K`, а не именами:
//! переименование и перевод ничего не рвут. Круга из связей не бывает — его отклоняют в тот момент,
//! когда связь создают, и называют всю цепочку. Поэтому никакое значение не ждёт само себя и не
//! отстаёт на кадр.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
};

/// Связь замкнула бы круг. В `path` вся цепочка: от читателя через источник обратно к читателю.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Circle<K> {
    pub path: Vec<K>,
}

/// Связи «читатель → источники».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Links<K>(BTreeMap<K, BTreeSet<K>>);

impl<K> Default for Links<K> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<K: Ord + Copy + Debug> Links<K> {
    /// Связи из файла. Те, что замыкают круг, возвращаются отдельно: проект всё равно откроется, а
    /// человек увидит, что именно выключено. Отбор зависит только от порядка в `pairs`.
    pub fn restored(pairs: impl IntoIterator<Item = (K, K)>) -> (Self, Vec<Circle<K>>) {
        let mut links = Self::default();
        let refused = pairs
            .into_iter()
            .filter_map(|(reader, source)| links.connect(reader, source).err())
            .collect();
        (links, refused)
    }

    /// `reader` теперь зависит от `source`. При отказе связи остаются прежними.
    pub fn connect(&mut self, reader: K, source: K) -> Result<(), Circle<K>> {
        if let Some(way) = self.way(source, reader) {
            let path = std::iter::once(reader).chain(way).collect();
            return Err(Circle { path });
        }
        self.0.entry(reader).or_default().insert(source);
        Ok(())
    }

    /// `false` — такой связи и не было.
    pub fn disconnect(&mut self, reader: K, source: K) -> bool {
        let Some(sources) = self.0.get_mut(&reader) else {
            return false;
        };
        let was_there = sources.remove(&source);
        if sources.is_empty() {
            self.0.remove(&reader);
        }
        was_there
    }

    /// От кого `reader` зависит напрямую.
    pub fn sources(&self, reader: K) -> impl Iterator<Item = K> + '_ {
        self.0.get(&reader).into_iter().flatten().copied()
    }

    /// Все, чьё значение может измениться вслед за `source`, прямо или через других.
    pub fn affected_by(&self, source: K) -> BTreeSet<K> {
        let mut affected = BTreeSet::new();
        let mut waiting = vec![source];
        while let Some(changed) = waiting.pop() {
            let readers = self.0.iter().filter(|(_, own)| own.contains(&changed));
            for (reader, _) in readers {
                if affected.insert(*reader) {
                    waiting.push(*reader);
                }
            }
        }
        affected
    }

    /// Путь по связям от `from` к `to`, вместе с обоими концами.
    fn way(&self, from: K, to: K) -> Option<Vec<K>> {
        // Цепочка бывает любой длины, поэтому обход не вызывает сам себя: стек бы кончился.
        let mut came_from = BTreeMap::from([(from, from)]);
        let mut waiting = vec![from];
        while let Some(at) = waiting.pop() {
            if at == to {
                let mut way = vec![at];
                let mut step = at;
                while step != from {
                    step = came_from[&step];
                    way.push(step);
                }
                way.reverse();
                return Some(way);
            }
            for source in self.sources(at) {
                came_from.entry(source).or_insert_with(|| {
                    waiting.push(source);
                    at
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_is_refused_and_named_whole() {
        let mut links = Links::default();
        links.connect("title", "logo").unwrap();
        links.connect("logo", "sound").unwrap();
        let before = links.clone();
        let circle = links.connect("sound", "title").unwrap_err();
        assert_eq!(circle.path, ["sound", "title", "logo", "sound"]);
        assert_eq!(links, before, "отказ ничего не оставляет");
        assert_eq!(links.connect("logo", "logo").unwrap_err().path, ["logo"; 2]);
        // Два пути к одному источнику — не круг.
        links.connect("title", "sound").unwrap();
    }

    #[test]
    fn a_change_reaches_everyone_down_the_chain() {
        let pairs = [("b", "a"), ("c", "b"), ("d", "x")];
        let (mut links, refused) = Links::restored(pairs);
        assert!(refused.is_empty());
        assert_eq!(links.affected_by("a"), BTreeSet::from(["b", "c"]));
        assert!(links.disconnect("b", "a") && !links.disconnect("b", "a"));
        assert!(links.affected_by("a").is_empty());
        assert_eq!(links.sources("b").count(), 0);
    }

    /// Круг в чужом файле не мешает открыть проект, и выключается всегда одна и та же связь.
    #[test]
    fn a_circle_from_a_file_loses_its_last_link() {
        let (links, refused) = Links::restored([("a", "b"), ("b", "c"), ("c", "a")]);
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].path, ["c", "a", "b", "c"]);
        assert_eq!(links.sources("a").collect::<Vec<_>>(), ["b"]);
        assert_eq!(links.sources("c").count(), 0);
    }

    #[test]
    fn a_very_long_chain_does_not_exhaust_the_stack() {
        const LENGTH: u32 = 50_000;
        let (mut links, _) = Links::restored(None);
        for reader in 0..LENGTH {
            links.connect(reader, reader + 1).unwrap();
        }
        assert_eq!(
            links.connect(LENGTH, 0).unwrap_err().path.len(),
            LENGTH as usize + 2
        );
    }
}
