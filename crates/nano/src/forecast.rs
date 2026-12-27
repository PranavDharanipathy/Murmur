//! What a phrase may go on with after the text so far: read from the guess layer's scores for
//! every frame, and from what the model answered when it checked drafts before.
//!
//! The layer gives every frame of the sound a piece or none, so a text has many ways to lie on the
//! frames. How likely a beginning of the text is, is the sum over all of them. From the text that
//! is sure this grows a tree of the likeliest ways on, which the model then checks in one step.

use crate::model::LIKELY;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::rc::Rc;

/// Pieces that the memory of a place goes back.
pub const BACK: usize = 12;
/// The last pieces up to some place, NOBODY before the first.
pub type Past = [u32; BACK];

/// The past after one piece more.
pub fn after(past: &Past, id: u32) -> Past {
    std::array::from_fn(|i| past.get(i + 1).copied().unwrap_or(id))
}

/// The past at the end of a text.
pub fn past(text: &[u32]) -> Past {
    std::array::from_fn(|i| (text.len() + i).checked_sub(BACK).map_or(NOBODY, |k| text[k]))
}

/// A piece of a text, and how the text up to it lies on the frames.
#[derive(Clone, Copy, Debug)]
struct Node {
    /// The last one is its own.
    past: Past,
    /// The frames after which the text up to here, and no more, may be over: the first one, and
    /// where `Forecast::spans` has them.
    first: usize,
    from: usize,
    to: usize,
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    ids: [u32; LIKELY],
    chances: [f32; LIKELY],
    /// Of no new piece, and of each one that is not in `ids`.
    nothing: f32,
    other: f32,
}

/// What the model wrote after some pieces: its own piece and the draft's, and how likely both are.
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    pub past: Past,
    pub own: (u32, f32),
    pub draft: (u32, f32),
}

pub struct Forecast {
    /// With scores in place of chances.
    scores: Vec<Frame>,
    frames: Vec<Frame>,
    end: u32,
    /// The text so far, and its last node.
    text: Vec<u32>,
    /// For each frame how likely the text is over, and how likely its last piece still sounds.
    spans: Vec<[f32; 2]>,
    root: Node,
    /// The newest are last.
    pub answers: Vec<Answer>,
    pairs: Rc<Pairs>,
    marks: Vec<f32>,
    found: Vec<u32>,
    next: Vec<(u32, f32)>,
}

/// The likeliest way on, and others: where on it they begin, and their pieces.
#[derive(Debug, Default)]
pub struct Tree {
    pub main: Vec<u32>,
    /// How likely the main way holds up to each piece.
    pub sure: Vec<f32>,
    pub ways: Vec<(usize, Vec<u32>)>,
}

/// A way that may be added: what each of its pieces is worth, where it begins, its first piece and
/// how likely that one is.
struct Open(f32, usize, u32, f32);

impl PartialEq for Open {
    fn eq(&self, other: &Open) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Open) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Open {
    fn cmp(&self, other: &Open) -> Ordering {
        self.0.total_cmp(&other.0).then(other.1.cmp(&self.1)).then(other.2.cmp(&self.2))
    }
}

/// The more heat, the surer is the likeliest piece of a frame: at first, and once a check has found
/// the guess wrong, because then it is often wrong again.
const HEAT: [f32; 2] = [0.9, 0.5];
/// For each piece that is not among a frame's best, next to 1 for the likeliest.
const FLOOR: f32 = 1e-4;
/// Pieces less likely than this after the one before are not followed.
const LEAST: f32 = 1e-3;
/// How likely a piece is that the sound does not offer, by how many pieces before that place were the
/// same when the model said what comes there. The more there were, the more its word counts against
/// the sound. 0: it has said nothing.
const UNHEARD: [f32; 8] = [5e-4, 3e-4, 4e-3, 4e-3, 0.04, 0.15, 0.15, 0.2];
/// With so many the same its word counts in full, and with fewer the square root of it.
const ALIKE: usize = 5;
/// How likely a piece is that the model did not name, as a part of what its own piece and the draft's
/// leave, and what is added to all.
const OTHERS: f32 = 5e-3;
const UNSAID: f32 = 1e-4;
/// Pieces kept of what the model writes after a single one, and how many are tried even if the
/// sound does not offer them.
pub const PAIRS: usize = 8;
const OFFERS: usize = 2;
/// The fourth root of 1e-4, which stands for all others.
const UNUSUAL: f32 = 0.1;
/// The pairs of no piece.
const NOTHING: [(u32, f32); PAIRS] = [(NOBODY, 0.0); PAIRS];

/// The likeliest pieces after each single one when the model hears nothing, the best first, and the
/// fourth root of how likely they are.
pub struct Pairs(pub Vec<[(u32, f32); PAIRS]>);

impl Pairs {
    /// `chances`: the likeliest pieces after each one and how likely they are.
    pub fn new(mut all: Vec<[(u32, f32); PAIRS]>) -> Pairs {
        all.iter_mut().flatten().for_each(|x| x.1 = (x.1 + UNUSUAL.powi(4)).sqrt().sqrt());
        Pairs(all)
    }
}

/// No piece.
pub const NOBODY: u32 = u32::MAX;
/// No way.
const NOWAY: usize = usize::MAX;

impl Node {
    fn id(&self) -> u32 {
        self.past[BACK - 1]
    }
}

impl Forecast {
    /// `nothing`: the score of no new piece, frame by frame. `likely`: the LIKELY best pieces of each
    /// and their scores, the best first.
    pub fn new(
        nothing: impl Iterator<Item = f32>,
        mut likely: impl Iterator<Item = (u32, f32)>,
        end: u32,
        pairs: &Rc<Pairs>,
    ) -> Forecast {
        let mut frames = vec![];
        for nothing in nothing {
            let (mut ids, mut chances) = ([0; LIKELY], [0.0; LIKELY]);
            for (k, x) in likely.by_ref().take(LIKELY).enumerate() {
                (ids[k], chances[k]) = x;
            }
            frames.push(Frame { ids, chances, nothing, other: 0.0 });
        }
        let root = Node { past: [NOBODY; BACK], first: 0, from: 0, to: 0 };
        let mut f = Forecast {
            scores: frames,
            frames: vec![],
            end,
            text: vec![],
            spans: vec![],
            root,
            answers: vec![],
            marks: vec![0.0; pairs.0.len()],
            pairs: pairs.clone(),
            found: vec![],
            next: vec![],
        };
        f.warm(HEAT[0]);
        f.begin();
        f
    }

    /// Turns the scores into chances. The more `heat`, the surer is the likeliest.
    fn warm(&mut self, heat: f32) {
        self.frames.clear();
        self.frames.extend(self.scores.iter().map(|f| {
            let top = f.nothing.max(f.chances[0]);
            let warm = |x: f32| ((x - top) * heat).exp();
            let (nothing, chances) = (warm(f.nothing), f.chances.map(warm));
            let all = nothing + chances.iter().sum::<f32>() + FLOOR;
            Frame {
                ids: f.ids,
                chances: chances.map(|x| x / all),
                nothing: nothing / all,
                other: FLOOR / all,
            }
        }));
    }

    fn begin(&mut self) {
        self.text.clear();
        self.spans.clear();
        // place 0 is before the first frame
        let mut over = 1.0;
        for t in 0..=self.frames.len() {
            self.spans.push([over, 0.0]);
            over *= self.frames.get(t).map_or(0.0, |f| f.nothing);
            if over < 1e-6 {
                break;
            }
        }
        self.root = Node { past: [NOBODY; BACK], first: 0, from: 0, to: self.spans.len() };
    }

    /// Adds the node for one more piece after `at`. Spans thinner than `thin` of the most likely
    /// place are left out.
    fn extend(&mut self, at: Node, id: u32, thin: f32) -> Node {
        let from = self.spans.len();
        let (mut rest, mut sounds, mut sum, mut top) = (0f32, 0f32, 0f32, 0f32);
        for t in at.first..self.frames.len() {
            let f = &self.frames[t];
            let i = at.from + t - at.first;
            let source = match self.spans[..at.to].get(i) {
                Some(&[over, last]) => {
                    if at.id() == id {
                        over - last
                    } else {
                        over
                    }
                }
                None => 0.0,
            };
            let mut p = f.other;
            for k in 0..LIKELY {
                if f.ids[k] == id {
                    p = f.chances[k];
                }
            }
            let begun = source * p;
            sum += begun;
            rest = f.nothing * (rest + sounds);
            sounds = p * sounds + begun;
            let all = sounds + rest;
            top = top.max(all);
            if i >= at.to && all < thin * top {
                break;
            }
            self.spans.push([all, sounds]);
        }
        let (scale, thin) = (1.0 / sum.max(1e-30), thin * top);
        let skip = self.spans[from..].iter().take_while(|x| x[0] < thin).count();
        self.spans[from + skip..].iter_mut().for_each(|x| *x = [x[0] * scale, x[1] * scale]);
        let to = self.spans.len();
        // place t + 1 is after frame t
        Node { past: after(&at.past, id), first: at.first + 1 + skip, from: from + skip, to }
    }

    /// Moves the root to a longer text, or to another one.
    pub fn go_to(&mut self, text: &[u32]) {
        if self.text.is_empty() && !text.is_empty() {
            self.warm(HEAT[1]);
            self.begin();
        }
        if !text.starts_with(&self.text) {
            self.begin();
        }
        for &id in &text[self.text.len()..] {
            self.root = self.extend(self.root, id, 1e-6);
        }
        self.text.clear();
        self.text.extend(text);
        self.spans.copy_within(self.root.from..self.root.to, 0);
        (self.root.from, self.root.to) = (0, self.root.to - self.root.from);
        self.spans.truncate(self.root.to);
    }

    /// Fills `next` with what may come after a node, the likeliest first.
    fn look(&mut self, node: Node) {
        self.found.clear();
        self.next.clear();
        let frames = &self.frames[node.first.min(self.frames.len())..];
        for (span, f) in self.spans[node.from..node.to].iter().zip(frames) {
            if span[0] < 1e-4 {
                continue;
            }
            for (&id, &p) in f.ids.iter().zip(&f.chances) {
                let x = p * if id == node.id() { span[0] - span[1] } else { span[0] };
                if x < 1e-5 {
                    continue;
                }
                let mark = &mut self.marks[id as usize];
                if *mark == 0.0 {
                    self.found.push(id);
                }
                *mark += x;
            }
        }
        for &id in &self.found {
            self.next.push((id, std::mem::take(&mut self.marks[id as usize])));
        }
        let last = self.spans[node.from..node.to].get(self.frames.len().wrapping_sub(node.first));
        self.next.push((self.end, last.map_or(0.0, |x| x[0])));
        // what the model said after the same pieces, as many as there are
        let mut told: Option<&Answer> = None;
        let mut alike = 0;
        for a in self.answers.iter().rev().filter(|a| a.past[BACK - 1] == node.id()) {
            let same = a.past.iter().rev().zip(node.past.iter().rev()).take_while(|(a, b)| a == b);
            let same = same.count();
            if same > alike {
                (told, alike) = (Some(a), same);
            }
        }
        let known = told.map_or([(NOBODY, 0.0); 2], |a| [a.own, a.draft]);
        let pairs = self.pairs.0.get(node.id() as usize).unwrap_or(&NOTHING);
        for id in known.iter().map(|x| x.0).chain(pairs[..OFFERS].iter().map(|x| x.0)) {
            if id != NOBODY && self.next.iter().all(|x| x.0 != id) {
                self.next.push((id, 0.0));
            }
        }
        // Whatever knows something must like a piece: the sound, the model's answer, and what the
        // model writes after the last piece alone, which counts most for pieces that are new
        let rest = OTHERS * ((1.0 - known[0].1 - known[1].1).max(0.0) + UNSAID);
        let alone = told.is_none() && !self.text.is_empty();
        let unheard = UNHEARD[alike.min(UNHEARD.len() - 1)];
        let mut all = 0.0;
        for x in &mut self.next {
            let usual = pairs.iter().find(|p| p.0 == x.0).map_or(UNUSUAL, |p| p.1);
            let said = known.iter().find(|a| a.0 == x.0).map_or(rest, |a| a.1 + UNSAID);
            let said = match told {
                Some(_) if alike >= ALIKE => said,
                Some(_) => said.sqrt(),
                None => 1.0,
            };
            x.1 = (x.1 + unheard) * said * if alone { usual * usual } else { usual };
            all += x.1;
        }
        self.next.iter_mut().for_each(|x| x.1 /= all);
        self.next.retain(|x| x.1 > LEAST);
        self.next.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    }

    /// The likeliest way on, of at most `longest` pieces, and beside it others up to there, in at most
    /// `most` ways. `room` is told how likely the first one holds up to each piece, and says how much of it to keep and how many
    /// pieces to add: these for nothing, and then 16 at a time while they are worth `price`.
    pub fn grow(
        &mut self,
        longest: usize,
        most: usize,
        room: impl Fn(&[f32]) -> (usize, usize),
        price: impl Fn(usize) -> f32,
    ) -> Tree {
        let mut tree = Tree::default();
        let (mut ends, mut tiles) = (false, 0);
        let mut nodes = vec![self.root];
        let mut others = vec![]; // where on the main way, which piece, and how likely
        let mut chance = 1.0; // of the main way so far
        loop {
            let at = nodes.len() - 1;
            let node = nodes[at];
            self.look(node);
            for x in self.next.iter().skip(1).filter(|x| x.0 != self.end) {
                others.push((at, x.0, x.1 * chance));
            }
            let Some(&(id, p)) = self.next.first() else { break };
            ends = id == self.end;
            if ends || at == longest {
                break;
            }
            chance *= p.min(1.0);
            tree.main.push(id);
            tree.sure.push(chance);
            let new = self.extend(node, id, 1e-4);
            nodes.push(new);
        }
        let (keep, mut left) = room(&tree.sure);
        // Another way is right with its first piece only where this check finds that piece anyway.
        // It saves a step if it goes on up to where the next check would stop, or to the end. So
        // for each place on the main way: how long a way from there is best, and what each of its
        // pieces is then worth.
        let all = tree.main.len();
        let worth: Vec<(f32, usize)> = (0..=all)
            .map(|at| {
                let sure = |k: usize| k.checked_sub(1).map_or(1.0, |k| tree.sure[k]);
                let begun = sure((at + 1).min(all));
                let mut best = (0.0, 1);
                for to in at + 1..=all.max(at + 1) {
                    let done = to >= all && ends;
                    let stops = if done { 1.0 } else { 1.0 - sure(to.min(all)) / begun };
                    let each = stops / (to - at) as f32;
                    if each > best.0 {
                        best = (each, to - at);
                    }
                }
                best
            })
            .collect();
        tree.main.truncate(keep);
        let mut open = BinaryHeap::with_capacity(256);
        // the node, where it stands on the main way, its way and the place in it
        let mut from: Vec<(Node, usize, usize, usize)> = vec![];
        for (at, id, p) in others.into_iter().filter(|x| x.0 <= keep) {
            open.push(Open(p * worth[at].0, from.len(), id, p));
            from.push((nodes[at], at, NOWAY, 0));
        }
        while let Some(Open(each, i, id, p)) = open.pop() {
            let (node, at, way, k) = from[i];
            if tree.ways.len() == most {
                break;
            }
            let copied = if way == NOWAY { 0 } else { k + 1 };
            let begun = tree.ways.get(way).map_or(at, |way| way.0) + copied;
            if begun >= longest {
                continue;
            }
            while left <= copied && each * 16.0 > price(tiles) {
                left += 16;
                tiles += 1;
            }
            if left <= copied {
                if left == 0 {
                    break;
                }
                continue;
            }
            // a way of its own must start with the same pieces
            let (trunk, mut pieces) = match tree.ways.get(way) {
                Some(way) => (way.0, way.1[..copied].to_vec()),
                None => (at, vec![]),
            };
            left -= copied;
            let number = tree.ways.len();
            let last = worth[at].1;
            let (mut node, mut id, mut p) = (node, id, p);
            for step in 1.. {
                left -= 1;
                pieces.push(id);
                node = self.extend(node, id, 1e-3);
                if left == 0 || begun + step == longest || step >= last && at + last < all {
                    break;
                }
                self.look(node);
                let place = (at + step).min(all);
                for x in self.next.iter().skip(1).filter(|x| x.0 != self.end) {
                    let (each, long) = worth[place];
                    let shared = pieces.len();
                    let each = each * long as f32 / (long + shared) as f32;
                    open.push(Open(x.1 * p * each, from.len(), x.0, x.1 * p));
                    from.push((node, place, number, shared - 1));
                }
                let Some(&next) = self.next.first().filter(|x| x.0 != self.end) else { break };
                id = next.0;
                p *= next.1.min(1.0);
            }
            tree.ways.push((trunk, pieces));
        }
        self.spans.truncate(self.root.to);
        tree
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const END: u32 = 3;

    /// Each frame: the chance of no new piece, and those of some pieces.
    fn forecast(frames: &[(f32, &[(u32, f32)])]) -> Forecast {
        let likely = frames.iter().flat_map(|f| {
            let rest = (0..LIKELY as u32).map(|i| (90 + i, 1e-9));
            f.1.iter().copied().chain(rest).take(LIKELY).map(|(id, p)| (id, p.ln()))
        });
        Forecast::new(
            frames.iter().map(|f| f.0.ln()),
            likely,
            END,
            &Rc::new(Pairs::new(vec![NOTHING; 100])),
        )
    }

    fn sounds() -> Forecast {
        forecast(&[
            (0.01, &[(10, 0.99)]),
            (0.98, &[(10, 0.01)]),
            (0.02, &[(20, 0.7), (21, 0.28)]),
            (0.98, &[(20, 0.01)]),
            (0.01, &[(30, 0.99)]),
        ])
    }

    #[test]
    fn the_sound_offers_a_way_and_others() {
        let mut f = sounds();
        let tree = f.grow(9, 9, |sure| (sure.len(), 2), |_| 9.0);
        assert_eq!((tree.main, tree.ways), (vec![10, 20, 30], vec![(1, vec![21, 30])]));
        assert!(tree.sure[0] > 0.9 && tree.sure[1] < 0.9 && tree.sure[2] <= tree.sure[1]);
        // from another text it goes on where that ends in the sound
        f.go_to(&[10, 21]);
        assert_eq!(f.grow(9, 9, |sure| (sure.len(), 0), |_| 9.0).main, [30]);
        f.go_to(&[11]);
        assert_eq!(f.grow(9, 9, |sure| (sure.len(), 0), |_| 9.0).main, [20, 30]);
        f.go_to(&[10, 20, 30]);
        assert!(f.grow(9, 9, |sure| (sure.len(), 0), |_| 9.0).main.is_empty());
    }

    #[test]
    fn a_piece_said_twice_needs_a_pause() {
        let twice = |pause: f32| {
            let mut f = forecast(&[
                (0.01, &[(10, 0.99)]),
                (pause, &[(10, 1.0 - pause)]),
                (0.01, &[(10, 0.99)]),
            ]);
            f.grow(9, 0, |sure| (sure.len(), 0), |_| 9.0).main
        };
        assert_eq!((twice(0.99), twice(0.01)), (vec![10, 10], vec![10]));
    }

    #[test]
    fn answers_of_the_model_count() {
        let mut f = sounds();
        f.go_to(&[10]);
        let (own, draft) = ((40, 0.9), (30, 0.05));
        f.answers.push(Answer { past: past(&[10, 20]), own, draft });
        f.answers.push(Answer { past: past(&[11, 20]), own: (50, 0.9), draft });
        assert_eq!(f.grow(9, 0, |sure| (sure.len(), 0), |_| 9.0).main[..2], [20, 40]);
    }

    #[test]
    fn the_longer_the_same_the_more_an_answer_counts() {
        let next = |before: &[u32]| {
            let mut f = sounds();
            f.go_to(&[10]);
            let (own, draft) = ((40, 0.9), (NOBODY, 0.0));
            f.answers.push(Answer { past: past(before), own, draft });
            // a newer one after fewer of the same pieces does not hide it
            f.answers.push(Answer { past: past(&[8, 10]), own: (50, 0.9), draft });
            f.grow(9, 0, |sure| (sure.len(), 0), |_| 9.0).main[0]
        };
        assert_eq!((next(&[9, 10]), next(&[10])), (20, 40));
    }

    #[test]
    fn what_usually_follows_helps_the_sound() {
        let mut f = sounds();
        let mut all = vec![NOTHING; 100];
        all[10][0] = (21, 0.9);
        f.pairs = Rc::new(Pairs::new(all));
        assert_eq!(f.grow(9, 0, |sure| (sure.len(), 0), |_| 9.0).main, [10, 21, 30]);
    }

    #[test]
    fn ways_stay_within_their_room() {
        for longest in 0..5 {
            for rows in 0..20 {
                let mut f = sounds();
                let price = |more| if more < 1 { 0.0 } else { 9.0 };
                let tree = f.grow(longest, 3, |sure| (sure.len().min(2), rows), price);
                assert!(tree.main.len() <= longest.min(2) && tree.ways.len() <= 3);
                assert!(tree.ways.iter().map(|w| w.1.len()).sum::<usize>() <= rows + 16);
                for (at, way) in &tree.ways {
                    assert!(*at <= tree.main.len() && at + way.len() <= longest, "{tree:?}");
                    assert!(!way.is_empty() && tree.main.get(*at) != way.first());
                }
            }
        }
        let mut nothing = forecast(&[]);
        assert!(nothing.grow(9, 9, |sure| (sure.len(), 9), |_| 0.0).main.is_empty());
        nothing.go_to(&[5, 5, 6]);
        assert!(nothing.grow(9, 9, |sure| (sure.len(), 9), |_| 0.0).main.is_empty());
    }
}
