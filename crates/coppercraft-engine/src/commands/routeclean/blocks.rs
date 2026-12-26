//! Which ways out of a thing stay joined without it. A graph falls apart into blocks, the parts no
//! single vertex can cut in two; two links of one vertex have a way round it exactly when they are
//! in the same block. One pass finds the blocks, and taking a vertex out only breaks up its own.
//! After that a look round the vertex often tells before the block has to be worked out again.

use std::collections::{BTreeSet, HashMap, VecDeque};

/// No block (a link that is gone), no link, or a vertex not come to yet.
const NONE: usize = usize::MAX;

pub(super) struct Blocks {
    links: Vec<[usize; 2]>,
    /// Per vertex, its links.
    at: Vec<Vec<usize>>,
    /// Per link, its block.
    of: Vec<usize>,
    blocks: Vec<Block>,
    /// Scratch for `break_up`, per vertex: its first half link, and when it was come to and the
    /// earliest vertex reached from beyond it. As left here between calls.
    head: Vec<usize>,
    seen: Vec<[usize; 2]>,
}

struct Block {
    /// Some may be gone.
    links: Vec<usize>,
    /// Something was taken out of it, so it may be more than one block now.
    stale: bool,
    /// The steps spent looking round in it since: no more than working it out again takes.
    spent: usize,
}

impl Blocks {
    /// `links` has each pair of vertices, all below `count`, no more than once.
    pub(super) fn new(count: usize, links: Vec<[usize; 2]>) -> Blocks {
        let mut at = vec![vec![]; count];
        for (l, ends) in links.iter().enumerate() {
            ends.iter().for_each(|&v| at[v].push(l));
        }
        Blocks { at, of: vec![0; links.len()], blocks: vec![Block { links: (0..links.len()).collect(), stale: true, spent: 0 }], links, head: vec![NONE; count], seen: vec![[NONE; 2]; count] }
    }

    /// Take vertex `v` out.
    pub(super) fn remove(&mut self, v: usize) {
        for &l in &self.at[v] {
            if self.of[l] != NONE {
                self.blocks[self.of[l]].stale = true;
                self.of[l] = NONE;
            }
        }
    }

    /// What `v` is still linked to.
    pub(super) fn beside(&self, v: usize) -> impl Iterator<Item = usize> + '_ {
        self.at[v].iter().filter(|&&l| self.of[l] != NONE).map(move |&l| self.other(l, v))
    }

    /// The vertices in a block with `v`: with two links or more between them, those on a way that
    /// leaves `v` and comes back to it without passing anything twice.
    pub(super) fn around(&mut self, v: usize) -> Vec<bool> {
        for k in self.at[v].iter().map(|&l| self.of[l]).collect::<BTreeSet<_>>() {
            if k != NONE && self.blocks[k].stale {
                self.break_up(k);
            }
        }
        let with: BTreeSet<usize> = self.at[v].iter().map(|&l| self.of[l]).filter(|k| *k != NONE).collect();
        self.at.iter().map(|links| links.iter().any(|&l| with.contains(&self.of[l]))).collect()
    }

    fn other(&self, l: usize, v: usize) -> usize {
        let [a, b] = self.links[l];
        if a == v { b } else { a }
    }

    /// Whether those of `v`'s neighbours that are `wanted` are all joined without `v`.
    pub(super) fn joined_without(&mut self, v: usize, wanted: impl Fn(usize) -> bool) -> bool {
        let ways: Vec<usize> = self.at[v].iter().copied().filter(|&l| self.of[l] != NONE && wanted(self.other(l, v))).collect();
        super::tick(ways.len());
        // Links in different blocks stay in different ones, stale or not.
        let same = |of: &[usize]| ways.iter().all(|&l| of[l] == of[ways[0]]);
        if ways.len() < 2 || !same(&self.of) {
            return ways.len() < 2;
        }
        let k = self.of[ways[0]];
        !self.blocks[k].stale || self.look_round(v, &ways, k).unwrap_or_else(|| {
            self.break_up(k);
            same(&self.of)
        })
    }

    /// Search outwards from the far ends of `ways` in turn, not through `v`, until they have all met
    /// or some of them have nowhere left to go. None when that takes too long.
    fn look_round(&mut self, v: usize, ways: &[usize], k: usize) -> Option<bool> {
        let budget = self.blocks[k].links.len().saturating_sub(self.blocks[k].spent);
        let mut from: HashMap<usize, usize> = ways.iter().enumerate().map(|(g, &l)| (self.other(l, v), g)).collect();
        // Per search, the vertices to go on from and the next link to try there; per group of
        // searches that have met, how many still go on.
        let mut next: Vec<VecDeque<(usize, usize)>> = ways.iter().map(|&l| VecDeque::from([(self.other(l, v), 0)])).collect();
        let mut group: Vec<usize> = (0..ways.len()).collect();
        let mut going = vec![1; ways.len()];
        let mut apart = ways.len();
        let mut met = None;
        let mut steps = 0;
        'search: while steps < budget {
            for (g, queue) in next.iter_mut().enumerate() {
                let Some((at, i)) = queue.pop_front() else { continue };
                steps += 1;
                if let Some(&l) = self.at[at].get(i) {
                    queue.push_front((at, i + 1));
                    let to = self.other(l, at);
                    if self.of[l] != k || to == v {
                        continue;
                    }
                    let Some(&h) = from.get(&to) else {
                        from.insert(to, g);
                        queue.push_back((to, 0));
                        continue;
                    };
                    let (a, b) = (super::find(&mut group, g), super::find(&mut group, h));
                    if a != b {
                        group[a] = b;
                        going[b] += going[a];
                        apart -= 1;
                    }
                } else if queue.is_empty() {
                    let a = super::find(&mut group, g);
                    going[a] -= 1;
                    if going[a] == 0 {
                        met = Some(false);
                        break 'search;
                    }
                }
                if apart == 1 {
                    met = Some(true);
                    break 'search;
                }
            }
        }
        super::tick(steps);
        self.blocks[k].spent += steps;
        met
    }

    /// Work out the blocks that what is left of block `k` falls into (Hopcroft and Tarjan).
    fn break_up(&mut self, k: usize) {
        let mut links = std::mem::take(&mut self.blocks[k].links);
        links.retain(|&l| self.of[l] == k);
        super::tick(links.len());
        // Half link 2i leaves the first end of the i-th link, 2i + 1 the second.
        let mut next = vec![NONE; links.len() * 2];
        for (i, &l) in links.iter().enumerate() {
            for (side, &v) in self.links[l].iter().enumerate() {
                next[2 * i + side] = std::mem::replace(&mut self.head[v], 2 * i + side);
            }
        }
        let mut clock = 0;
        // Links passed whose block is not known yet, and the way here: each vertex with the link
        // it was come to by.
        let (mut open, mut way) = (vec![], vec![]);
        for start in links.iter().map(|&l| self.links[l][0]) {
            if self.seen[start][0] != NONE {
                continue;
            }
            self.seen[start] = [clock; 2];
            clock += 1;
            way.push((start, NONE));
            while let Some(&(v, by)) = way.last() {
                let half = self.head[v];
                if half == NONE {
                    way.pop();
                    let Some(&(from, _)) = way.last() else { continue };
                    let low = self.seen[v][1];
                    self.seen[from][1] = self.seen[from][1].min(low);
                    // Nothing beyond `v` gets back past `from`: what was opened since is a block.
                    if low >= self.seen[from][0] {
                        let first = open.iter().rposition(|&l| l == by).unwrap_or(0);
                        let block = open.split_off(first);
                        block.iter().for_each(|&l| self.of[l] = self.blocks.len());
                        self.blocks.push(Block { links: block, stale: false, spent: 0 });
                    }
                    continue;
                }
                self.head[v] = next[half];
                let l = links[half / 2];
                let to = self.links[l][1 - half % 2];
                if l == by {
                    continue;
                }
                if self.seen[to][0] == NONE {
                    self.seen[to] = [clock; 2];
                    clock += 1;
                    open.push(l);
                    way.push((to, l));
                } else if self.seen[to][0] < self.seen[v][0] {
                    open.push(l);
                    self.seen[v][1] = self.seen[v][1].min(self.seen[to][0]);
                }
            }
        }
        for &l in &links {
            self.links[l].iter().for_each(|&v| self.seen[v] = [NONE; 2]);
        }
    }
}
