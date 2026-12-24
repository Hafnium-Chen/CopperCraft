//! Pairing the records of two files: by unique id where there is one, otherwise by owner, name and
//! position, loosening one of them at a time. What is left over at the end is missing or extra.

use super::record::{Format, Maps, Rec, differences};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

/// How far apart (in the file's own units) two coordinates may be and still be the same place:
/// about 50 nm on a board, well under any real move.
const NEAR: i64 = 20;

/// Above this many candidate pairs a bucket is matched by equal contents and then by order.
const TRY_ALL: usize = 4096;

type Key = (i64, Option<(&'static str, usize)>, String, Vec<i64>);

struct Pairing<'a> {
    a: &'a [Rec],
    b: &'a [Rec],
    maps: &'a mut Maps,
    table: &'static str,
    taken: Vec<bool>,
    format: Format,
}

/// Pair the records of `table`, adding to `maps` the place on the right of each one on the left.
pub(super) fn pair(table: &'static str, a: &[Rec], b: &[Rec], maps: &mut Maps, format: Format) {
    maps.insert(table.into(), vec![None; a.len()]);
    let mut p = Pairing { a, b, maps, table, taken: vec![false; b.len()], format };
    let (da, db) = (depths(table, a), depths(table, b));
    for level in 0..=da.iter().max().copied().unwrap_or(0) {
        let left = (0..a.len()).filter(|&i| da[i] == level).collect::<Vec<_>>();
        let right = (0..b.len()).filter(|&i| db[i] == level).collect::<Vec<_>>();
        p.within_owner(&left, &right);
    }
    p.anywhere();
}

/// How many owners in its own table stand above each record.
fn depths(table: &str, recs: &[Rec]) -> Vec<usize> {
    (0..recs.len())
        .map(|mut i| {
            let mut n = 0;
            while let Some((t, o)) = recs[i].owner
                && t == table
                && o < recs.len()
                && n < 32
            {
                (i, n) = (o, n + 1);
            }
            n
        })
        .collect()
}

impl Pairing<'_> {
    /// The owner of a left record as the right side numbers it. One without a partner stays
    /// distinct, so its records never pair with free ones.
    fn owner(&self, r: &Rec) -> Option<(&'static str, usize)> {
        let (t, i) = r.owner?;
        Some((t, self.maps.get(t).and_then(|m| m.get(i).copied().flatten()).unwrap_or(usize::MAX - i)))
    }

    fn within_owner(&mut self, left: &[usize], right: &[usize]) {
        self.by_uid(left, right);
        self.pass(left, right, |r, o| (!r.at.is_empty()).then(|| (r.class, o, r.name.clone(), r.at.clone())));
        self.near(left, right, true);
        self.pass(left, right, |r, o| (!r.at.is_empty()).then(|| (r.class, o, String::new(), r.at.clone())));
        self.near(left, right, false);
        self.pass(left, right, |r, o| (!r.name.is_empty()).then(|| (r.class, o, r.name.clone(), vec![])));
        // What is left under one owner, if both sides have as many. The sheet and a pour own things
        // that have nothing to do with each other.
        self.equal_counts(left, right);
        self.nameless(left, right);
    }

    /// Records whose owner changed or was lost.
    fn anywhere(&mut self) {
        let left: Vec<usize> = (0..self.a.len()).collect();
        let right: Vec<usize> = (0..self.b.len()).collect();
        self.by_uid(&left, &right);
        self.pass(&left, &right, |r, _| (!r.at.is_empty()).then(|| (r.class, None, r.name.clone(), r.at.clone())));
        let mut lone: BTreeMap<(i64, String), (Vec<usize>, Vec<usize>)> = BTreeMap::new();
        for &i in left.iter().filter(|&&i| self.free(i) && !self.a[i].at.is_empty()) {
            lone.entry((self.a[i].class, self.a[i].name.clone())).or_default().0.push(i);
        }
        for &j in right.iter().filter(|&&j| !self.taken[j] && !self.b[j].at.is_empty()) {
            lone.entry((self.b[j].class, self.b[j].name.clone())).or_default().1.push(j);
        }
        // The last of its class on both sides, when it moved.
        for (l, r) in lone.into_values().filter(|(l, r)| l.len() == 1 && r.len() == 1) {
            self.join(l[0], r[0]);
        }
        self.nameless(&left, &right);
    }

    /// Records with nothing to know them by, such as the sheet itself: their order is all there is.
    fn nameless(&mut self, left: &[usize], right: &[usize]) {
        let plain = |r: &Rec| r.name.is_empty() && r.at.is_empty();
        let mut classes: BTreeMap<i64, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
        for i in left.iter().copied().filter(|&i| self.free(i) && plain(&self.a[i])) {
            classes.entry(self.a[i].class).or_default().0.push(i);
        }
        for j in right.iter().copied().filter(|&j| !self.taken[j] && plain(&self.b[j])) {
            classes.entry(self.b[j].class).or_default().1.push(j);
        }
        for (l, r) in classes.into_values().filter(|(l, r)| l.len() == r.len()) {
            l.into_iter().zip(r).for_each(|(i, j)| self.join(i, j));
        }
    }

    fn free(&self, i: usize) -> bool {
        self.maps[self.table][i].is_none()
    }

    fn join(&mut self, i: usize, j: usize) {
        if let Some(m) = self.maps.get_mut(self.table) {
            m[i] = Some(j);
        }
        self.taken[j] = true;
    }

    fn by_uid(&mut self, left: &[usize], right: &[usize]) {
        self.pass(left, right, |r, _| r.uid.as_ref().filter(|u| !u.is_empty()).map(|u| (r.class, None, u.clone(), vec![])));
    }

    /// Pair the free records that give the same key.
    fn pass(&mut self, left: &[usize], right: &[usize], key: impl Fn(&Rec, Option<(&'static str, usize)>) -> Option<Key>) {
        let mut buckets: HashMap<Key, Vec<usize>> = HashMap::new();
        for &j in right.iter().filter(|&&j| !self.taken[j]) {
            if let Some(k) = key(&self.b[j], self.b[j].owner) {
                buckets.entry(k).or_default().push(j);
            }
        }
        if buckets.is_empty() {
            return;
        }
        let mut wanted: HashMap<Key, Vec<usize>> = HashMap::new();
        let mut order = vec![];
        for &i in left.iter().filter(|&&i| self.free(i)) {
            let Some(k) = key(&self.a[i], self.owner(&self.a[i])).filter(|k| buckets.contains_key(k)) else { continue };
            let slot = wanted.entry(k.clone()).or_default();
            if slot.is_empty() {
                order.push(k);
            }
            slot.push(i);
        }
        for k in order {
            self.bucket(&wanted[&k], &buckets[&k]);
        }
    }

    /// Pair the records of one bucket: equal ones first, then those that differ least.
    fn bucket(&mut self, left: &[usize], right: &[usize]) {
        if let ([i], [j]) = (left, right) {
            return self.join(*i, *j);
        }
        if left.len() * right.len() <= TRY_ALL {
            let mut all = vec![];
            for (n, &i) in left.iter().enumerate() {
                for (m, &j) in right.iter().enumerate() {
                    let cost = differences(&self.a[i], &self.b[j], self.maps, self.format).iter().filter(|d| d.harmless.is_none()).count();
                    all.push((cost, n.abs_diff(m), i, j));
                }
            }
            all.sort_unstable();
            for (_, _, i, j) in all {
                if self.free(i) && !self.taken[j] {
                    self.join(i, j);
                }
            }
            return;
        }
        let mut same: HashMap<u64, Vec<usize>> = HashMap::new();
        for &j in right.iter().rev() {
            same.entry(print(&self.b[j])).or_default().push(j);
        }
        for &i in left {
            if let Some(j) = same.get_mut(&print(&self.a[i])).and_then(Vec::pop) {
                self.join(i, j);
            }
        }
        let rest: Vec<usize> = right.iter().copied().filter(|&j| !self.taken[j]).collect();
        for (i, j) in left.iter().copied().filter(|&i| self.free(i)).collect::<Vec<_>>().into_iter().zip(rest) {
            self.join(i, j);
        }
    }

    /// Pair free records of one owner whose coordinates are all within [`NEAR`].
    fn near(&mut self, left: &[usize], right: &[usize], named: bool) {
        type Cell = (i64, Option<(&'static str, usize)>, usize, i64, i64);
        let cell = |r: &Rec, o, dx: i64, dy: i64| -> Option<Cell> {
            let x = *r.at.first()?;
            let y = r.at.get(1).copied().unwrap_or(0);
            Some((r.class, o, r.at.len(), x.div_euclid(NEAR) + dx, y.div_euclid(NEAR) + dy))
        };
        let mut grid: HashMap<Cell, Vec<usize>> = HashMap::new();
        for &j in right.iter().filter(|&&j| !self.taken[j]) {
            if let Some(k) = cell(&self.b[j], self.b[j].owner, 0, 0) {
                grid.entry(k).or_default().push(j);
            }
        }
        if grid.is_empty() {
            return;
        }
        for &i in left {
            if !self.free(i) {
                continue;
            }
            let (r, o) = (&self.a[i], self.owner(&self.a[i]));
            let mut best = None;
            for (dx, dy) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y))) {
                let Some(found) = cell(r, o, dx, dy).and_then(|k| grid.get(&k)) else { continue };
                for &j in found.iter().filter(|&&j| !self.taken[j] && (!named || self.b[j].name == r.name)) {
                    let far = r.at.iter().zip(&self.b[j].at).map(|(p, q)| (p - q).abs()).max().unwrap_or(0);
                    if far <= NEAR && best.is_none_or(|b| (far, j) < b) {
                        best = Some((far, j));
                    }
                }
            }
            if let Some((_, j)) = best {
                self.join(i, j);
            }
        }
    }

    fn equal_counts(&mut self, left: &[usize], right: &[usize]) {
        let mut groups: HashMap<(i64, usize), (Vec<usize>, Vec<usize>)> = HashMap::new();
        let loose = |r: &Rec| !r.at.is_empty() && matches!(r.owner, Some(("sheet", 0) | ("Polygons6", _)));
        for &i in left.iter().filter(|&&i| self.free(i) && !loose(&self.a[i])) {
            if let Some((_, o)) = self.owner(&self.a[i]) {
                groups.entry((self.a[i].class, o)).or_default().0.push(i);
            }
        }
        for &j in right.iter().filter(|&&j| !self.taken[j] && !loose(&self.b[j])) {
            if let Some((_, o)) = self.b[j].owner {
                groups.entry((self.b[j].class, o)).or_default().1.push(j);
            }
        }
        for (l, r) in groups.into_values().filter(|(l, r)| l.len() == r.len()) {
            for (i, j) in l.into_iter().zip(r) {
                self.join(i, j);
            }
        }
    }
}

/// A number that is the same for two records with the same attributes.
fn print(r: &Rec) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{:?}", r.attrs).hash(&mut h);
    h.finish()
}
