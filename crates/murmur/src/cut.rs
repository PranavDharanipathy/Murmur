//! Cuts long sound at its pauses into pieces that the engine takes at once.

use nano::voice::BLOCK;

/// Samples a second.
pub const RATE: usize = 16_000;
/// No piece is longer: the engine takes 16 s.
pub const LONGEST: usize = 15 * RATE;

#[derive(Clone, Debug)]
pub struct Rules {
    /// Speech begins with a value of the voice detector of at least this, and a quiet block has less
    /// than `quiet`, or less than `speech` if the one before was quiet.
    pub speech: f32,
    pub quiet: f32,
    /// Quiet blocks that make a pause.
    pub pause: usize,
    /// Blocks that a piece has before and after its speech.
    pub lead: usize,
    pub keep: usize,
    /// Pieces with at most so many blocks between them become one, up to `whole` samples: with more
    /// around it a word is easier to know.
    pub gap: usize,
    pub whole: usize,
}

impl Default for Rules {
    /// Chosen on an hour of six calls. Nothing is lost by it: when the whole sound is written, also
    /// what seems to be silence, more words are missing.
    fn default() -> Rules {
        Rules { speech: 0.3, quiet: 0.2, pause: 10, lead: 10, keep: 10, gap: 32, whole: LONGEST }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Where the speech in it begins and ends, in samples from the start of the file.
    pub from: usize,
    pub to: usize,
    pub sound: Vec<f32>,
}

/// A stretch of blocks with speech.
#[derive(Clone, Copy, Debug)]
struct Span {
    /// With the blocks around the speech.
    begin: usize,
    end: usize,
    /// The speech, where the detector finds some.
    first: usize,
    last: usize,
    /// Where it is sure, if it ever is. These are the times that people get: the first ones may
    /// begin with a breath.
    from: usize,
    to: usize,
    sure: bool,
}

/// Values from which the detector is sure, as for live dictation.
const SURE: [f32; 2] = [0.5, 0.35];

pub struct Cutter<D> {
    rules: Rules,
    /// How likely a block is speech.
    detect: D,
    /// The sound that may still be needed, from the block `first` on.
    kept: Vec<f32>,
    first: usize,
    /// Blocks judged so far, and samples put in.
    blocks: usize,
    samples: usize,
    now: Option<Span>,
    quiet: usize,
    /// Finished, but the next one may still join it.
    waiting: Option<Span>,
    /// Nothing before this block is given out again.
    done: usize,
}

impl<D: FnMut(&[f32]) -> f32> Cutter<D> {
    pub fn new(rules: Rules, detect: D) -> Cutter<D> {
        Cutter {
            rules,
            detect,
            kept: vec![],
            first: 0,
            blocks: 0,
            samples: 0,
            now: None,
            quiet: 0,
            waiting: None,
            done: 0,
        }
    }

    pub fn put(&mut self, sound: &[f32], out: &mut Vec<Piece>) {
        self.samples += sound.len();
        self.kept.extend_from_slice(sound);
        while (self.blocks + 1 - self.first) * BLOCK <= self.kept.len() {
            let block = &self.kept[(self.blocks - self.first) * BLOCK..][..BLOCK];
            let value = (self.detect)(block);
            self.block(value, out);
        }
        // forget what nobody needs any more
        let need = self.waiting.or(self.now).map_or(self.blocks, |s| s.begin);
        let need = need.min(self.blocks.saturating_sub(self.rules.lead)).max(self.first);
        if need - self.first > 1000 {
            self.kept.drain(..(need - self.first) * BLOCK);
            self.first = need;
        }
    }

    /// The end of the sound.
    pub fn end(&mut self, out: &mut Vec<Piece>) {
        let rest = self.kept.len() % BLOCK;
        if rest > 0 {
            let samples = self.samples;
            self.put(&vec![0.0; BLOCK - rest], out);
            self.samples = samples;
        }
        if self.now.is_some() {
            self.finish(out);
        }
        self.give(out);
    }

    fn block(&mut self, value: f32, out: &mut Vec<Piece>) {
        let (at, r) = (self.blocks, self.rules.clone());
        self.blocks += 1;
        let Some(now) = &mut self.now else {
            if value >= r.speech {
                let begin = at.saturating_sub(r.lead).max(self.done);
                let (end, sure) = (at + 1, value >= SURE[0]);
                let now = Span { begin, end, first: at, last: end, from: at, to: end, sure };
                (self.now, self.quiet) = (Some(now), 0);
            } else if self.waiting.is_some_and(|w| at >= w.last + r.gap + r.lead) {
                self.give(out);
            }
            return;
        };
        now.end = at + 1;
        let quiet = value < r.quiet || (self.quiet > 0 && value < r.speech);
        self.quiet = if quiet { self.quiet + 1 } else { 0 };
        if !quiet {
            now.last = at + 1;
        }
        if !now.sure && value >= SURE[0] {
            (now.from, now.sure) = (at, true);
        }
        if now.sure && value >= SURE[1] {
            now.to = at + 1;
        }
        if self.quiet >= r.pause {
            self.finish(out);
        } else if (now.end - now.begin) * BLOCK >= LONGEST {
            self.cut(out);
        }
    }

    /// The speech is over: it joins what waits, or waits itself.
    fn finish(&mut self, out: &mut Vec<Piece>) {
        let Some(mut now) = self.now.take() else { return };
        now.end = now.end.min(now.last + self.rules.keep);
        if !now.sure {
            (now.from, now.to) = (now.first, now.last);
        }
        self.done = now.end;
        self.join(now, out);
    }

    fn join(&mut self, now: Span, out: &mut Vec<Piece>) {
        if let Some(before) = &mut self.waiting {
            let near = now.first - before.last <= self.rules.gap;
            if near && (now.end - before.begin) * BLOCK <= self.rules.whole {
                (before.end, before.last, before.to) = (now.end, now.last, now.to);
                return;
            }
        }
        self.give(out);
        self.waiting = Some(now);
    }

    /// Speech without a pause: cuts it at the quietest place of its second half.
    fn cut(&mut self, out: &mut Vec<Piece>) {
        let Some(mut now) = self.now else { return };
        let sound = &self.kept[(now.begin - self.first) * BLOCK..(now.end - self.first) * BLOCK];
        let at =
            now.begin + quietest(sound, sound.len() / 2, sound.len() - RATE / 2).div_ceil(BLOCK);
        let from = at.max(now.from);
        let rest = Span { begin: at, first: at, from, to: now.to.max(from + 1), ..now };
        (now.end, now.last) = (at, at.min(now.last));
        (now.from, now.to) = (now.from.min(at - 1), at.min(now.to));
        self.done = at;
        self.join(now, out);
        self.give(out);
        self.now = Some(rest);
    }

    fn give(&mut self, out: &mut Vec<Piece>) {
        let Some(w) = self.waiting.take() else { return };
        let end = ((w.end - self.first) * BLOCK).min(self.kept.len());
        let sound = self.kept[(w.begin - self.first) * BLOCK..end].to_vec();
        out.push(Piece { from: w.from * BLOCK, to: (w.to * BLOCK).min(self.samples), sound });
    }
}

/// The middle of the quietest 0.1 s between two samples.
pub fn quietest(sound: &[f32], from: usize, to: usize) -> usize {
    const WIDE: usize = RATE / 10;
    let steps = (from..to.saturating_sub(WIDE).max(from + 1)).step_by(WIDE / 10);
    let loud = |at: &usize| sound[*at..].iter().take(WIDE).map(|x| x * x).sum::<f32>();
    steps.min_by(|a, b| loud(a).total_cmp(&loud(b))).unwrap_or(from) + WIDE / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loud blocks are speech. The numbers of the samples are in the last bits of the sound.
    fn cut(rules: &Rules, loud: impl Fn(usize) -> bool, blocks: usize, part: usize) -> Vec<Piece> {
        let sound: Vec<f32> = (0..blocks * BLOCK)
            .map(|i| if loud(i / BLOCK) { 0.5 } else { 0.0 } + i as f32 * 1e-9)
            .collect();
        let mut c = Cutter::new(rules.clone(), |b: &[f32]| if b[0] > 0.4 { 0.9 } else { 0.0 });
        let mut out = vec![];
        sound.chunks(part).for_each(|p| c.put(p, &mut out));
        c.end(&mut out);
        for p in &out {
            assert!(!p.sound.is_empty() && p.sound.len() <= LONGEST, "{}", p.sound.len());
            assert!(p.from < p.to && p.to <= sound.len());
        }
        assert!(out.windows(2).all(|w| w[0].to <= w[1].from));
        // every loud block is in exactly one piece
        let count = |all: &[f32]| all.iter().filter(|x| **x > 0.4).count();
        assert_eq!(out.iter().map(|p| count(&p.sound)).sum::<usize>(), count(&sound));
        out
    }

    #[test]
    fn pieces_end_at_pauses_and_have_their_real_times() {
        let rules = Rules::default();
        let loud = |b| (20..60).contains(&b) || (100..130).contains(&b);
        let out = cut(&rules, loud, 200, 1000);
        let times: Vec<_> = out.iter().map(|p| (p.from / BLOCK, p.to / BLOCK)).collect();
        assert_eq!(times, [(20, 60), (100, 130)]);
        assert_eq!(out[0].sound.len(), (40 + rules.lead + rules.keep) * BLOCK);
        assert_eq!(cut(&rules, loud, 200, 1), out);
        assert_eq!(cut(&rules, loud, 200, usize::MAX), out);
        assert!(cut(&rules, |_| false, 5000, 5000).is_empty());
        assert!(cut(&rules, |_| false, 0, 1).is_empty());
    }

    #[test]
    fn times_are_those_of_sure_speech() {
        // a breath, then speech, then something that may be the end of it
        let value = |b: usize| match b {
            20..30 => 0.4,
            30..60 => 0.9,
            60..65 => 0.25,
            _ => 0.0,
        };
        let mut at = 0;
        let mut c = Cutter::new(Rules::default(), |_: &[f32]| {
            at += 1;
            value(at - 1)
        });
        let mut out = vec![];
        c.put(&vec![0.0; 100 * BLOCK], &mut out);
        c.end(&mut out);
        assert_eq!((out[0].from / BLOCK, out[0].to / BLOCK), (30, 60));
        assert_eq!(out[0].sound.len(), (65 + 10 - 10) * BLOCK);
    }

    #[test]
    fn near_pieces_become_one() {
        let rules = Rules { gap: 50, ..Rules::default() };
        let loud = |b| [20..60, 100..130, 200..210, 230..700].iter().any(|r| r.contains(&b));
        let out = cut(&rules, loud, 800, 777);
        let times: Vec<_> = out.iter().map(|p| (p.from / BLOCK, p.to / BLOCK)).collect();
        assert_eq!((times[0], times[1].0), ((20, 130), 200));
        let out = cut(&Rules { whole: 100 * BLOCK, ..rules }, loud, 800, 777);
        assert_eq!(out[0].to / BLOCK, 60);
    }

    #[test]
    fn long_speech_is_cut_where_it_is_quietest() {
        // no pause is long enough, but one place is quiet for a moment
        let out = cut(&Rules::default(), |b| b != 400, 3000, 5000);
        assert_eq!(out[0].to / BLOCK, 400);
        assert!(out.len() >= 6);
        let all: usize = out.iter().map(|p| p.sound.len()).sum();
        assert_eq!(all, 3000 * BLOCK);
    }

    #[test]
    fn a_word_at_the_very_end_is_kept() {
        let mut c = Cutter::new(Rules::default(), |b: &[f32]| if b[0] > 0.4 { 0.9 } else { 0.0 });
        let mut out = vec![];
        c.put(&vec![0.5; 10 * BLOCK + 100], &mut out);
        c.end(&mut out);
        assert_eq!((out.len(), out[0].to), (1, 10 * BLOCK + 100));
        assert_eq!(out[0].sound.len(), 11 * BLOCK);
    }
}
