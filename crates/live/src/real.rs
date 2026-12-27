//! The Rust engine with its tokenizer and the names a person expects.

use crate::path::RATE;
use crate::texts::{Put, put_again};
use crate::work::Engine;
use nano::engine::{Engine as Nano, Files, MOST, PROMPT, WIDEST, Writing};
use nano::model::{TEXTS, TILES};
use nano::tokenizer::Tokenizer;
use std::path::Path;
use std::rc::Rc;
use words::correct::{Change, Names, Room, score_in_steps};
use words::known::KnownNames;

type IsUsual = Box<dyn Fn(&str) -> bool>;

pub struct Murmur {
    engine: Nano,
    tokenizer: Rc<Tokenizer>,
    names: Option<Names<IsUsual>>,
    /// The first text that is shown but not yet checked.
    writing: Option<Writing>,
    /// Names put into the newest text of this phrase. Captions are written too often to compare
    /// names each time.
    put: Vec<Put>,
}

/// What the engine compares in one step.
const STEP: Room =
    Room { longest: MOST, texts: TEXTS, pieces: 16 * TILES, extra: PROMPT.len() + 1 };

impl Murmur {
    /// `keep_common`: see `Names::keep_known`. Without it any expected name may replace a common
    /// one, which finds more of them.
    pub fn open(
        model: &Path,
        names: &[(String, Vec<String>)],
        keep_common: bool,
    ) -> Result<Murmur, String> {
        let engine = Nano::open(&Files::of(model)).map_err(|e| e.0)?;
        let mut murmur = Murmur::with(engine, model, names, keep_common)?;
        murmur.warm()?;
        Ok(murmur)
    }

    /// With an engine that is already open. Before it writes live, it needs `warm`.
    pub fn with(
        engine: Nano,
        model: &Path,
        names: &[(String, Vec<String>)],
        keep_common: bool,
    ) -> Result<Murmur, String> {
        let tokenizer = Rc::new(Tokenizer::load(&model.join("tokenizer.json"))?);
        let known = tokenizer.clone();
        let is_usual: IsUsual = Box::new(move |word| known.encode(word).len() == 1);
        let names = (!names.is_empty()).then(|| {
            let mut names = Names::new(names, is_usual);
            if keep_common {
                let common = KnownNames::common();
                names.keep_known(move |name| common.has(name));
            }
            names
        });
        Ok(Murmur { engine, tokenizer, names, writing: None, put: vec![] })
    }

    /// The engine prepares its work for every length when it first meets it, which takes longer
    /// than a first text may. So it meets all of them here.
    pub fn warm(&mut self) -> Result<(), String> {
        self.meet_all().map_err(|e| e.0)
    }

    fn meet_all(&mut self) -> nano::gpu::Result<()> {
        let e = &mut self.engine;
        let hum: Vec<f32> = (0..16 * RATE).map(|i| (i as f32 * 0.07).sin() * 0.05).collect();
        let (end, split, guesses) = (e.end, e.split_s, e.guesses);
        for tiles in 1..=e.tiles().1 {
            let sound = &hum[..(tiles * 128 * 160).min(hum.len())];
            // texts without end, once written plainly and once in parts
            e.end = u32::MAX;
            e.guesses = false; // both ways to do without a guess
            for plainly in [f32::INFINITY, split] {
                e.split_s = plainly;
                e.clip(sound)?;
            }
            (e.end, e.split_s) = (end, split);
            e.guesses = guesses;
            e.clip(sound)?;
            e.hear(sound)?;
            for rows in (16..WIDEST + 16).step_by(16) {
                e.rows(rows)?;
            }
        }
        Ok(())
    }

    /// The text of a finished phrase, as from a file. False: it has no end, because it is longer
    /// than a text may be or the model is caught in a loop.
    pub fn phrase(&mut self, sound: &[f32]) -> Result<(String, bool), String> {
        let ids = self.engine.spoken(sound).map_err(|e| e.0)?;
        Ok((self.named(&ids), ids.len() < MOST))
    }

    fn text(&self, ids: &[u32]) -> String {
        self.tokenizer.decode(ids, true)
    }

    /// The text with the names put in where the sound agrees. For the phrase heard last.
    fn named(&mut self, ids: &[u32]) -> String {
        let text = self.text(ids);
        let Some(names) = &self.names else { return text };
        let (engine, tokenizer) = (&mut self.engine, &self.tokenizer);
        let encode = |text: &str| tokenizer.encode(text);
        let fixed =
            names.fix(&text, |texts| score_in_steps(texts, STEP, encode, |t| engine.fit(t)));
        let Ok(fixed) = fixed else { return text }; // without the score it stays as it was
        let put = |c: &Change| Put { at: c.at.start, heard: c.heard.clone(), name: c.name.clone() };
        self.put = fixed.changes.iter().map(put).collect();
        fixed.text
    }
}

impl Engine for Murmur {
    fn begin(&mut self) {
        self.put.clear();
    }

    fn ahead(&mut self, sound: &[f32]) -> Result<String, String> {
        let ids = self.engine.ahead(sound).map_err(|e| e.0)?;
        Ok(put_again(&self.text(&ids), &self.put))
    }

    fn first(&mut self, sound: &[f32], hurry: bool) -> Result<(String, bool), String> {
        if !hurry {
            // Like `first` and `finish`, but the text stays the draft if the person talks on
            let ids = self.engine.ahead(sound).map_err(|e| e.0)?;
            return Ok((self.named(&ids), true));
        }
        let writing = self.engine.first(sound).map_err(|e| e.0)?;
        if writing.done() {
            return Ok((self.named(&writing.text()), true));
        }
        let text = put_again(&self.text(&writing.text()), &self.put);
        self.writing = Some(writing);
        Ok((text, false))
    }

    fn finish(&mut self) -> Result<String, String> {
        let mut writing = self.writing.take().ok_or("nothing to finish")?;
        let ids = self.engine.finish(&mut writing).map_err(|e| e.0)?;
        Ok(self.named(&ids))
    }

    /// Uses up the draft, so that the next phrase does not begin with this one's.
    fn settle(&mut self, sound: &[f32]) -> Result<String, String> {
        let mut writing = self.engine.first(sound).map_err(|e| e.0)?;
        let ids = self.engine.finish(&mut writing).map_err(|e| e.0)?;
        if self.engine.made_up(sound, &ids).map_err(|e| e.0)? {
            return Ok(String::new());
        }
        Ok(self.named(&ids))
    }

    /// Hears a little silence. Leaves the draft alone.
    fn awake(&mut self) -> Result<(), String> {
        self.engine.hear(&[0.0; RATE / 10]).map_err(|e| e.0)?;
        self.engine.m.gpu.wait().map_err(|e| e.0)
    }
}
