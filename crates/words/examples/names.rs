//! Compares the ways to put expected names into text: names found, false names, wrong words, time.
//!
//! names saved FILE.jsonl SETS_FOLDER TOKENIZER.json [+N] [show]
//!     FILE has results of any engine ("hyps": a text for every recording), or what `engine` wrote.
//! names engine MODEL_FOLDER SETS_FOLDER/SET OUT.jsonl [+N] [show]
//!     Runs the real engine; needs `--features engine`. OUT gets its texts and scores, so that
//!     `saved` can try other settings later without the engine.
//!
//! +N adds up to 200 names that nobody says. `show` prints the changes: they contain words from
//! the recordings, so keep that output out of the repository.
//!
//! Without scores the way `names` can't be judged. Three lines show its limits instead: with a
//! score that lets in only names that sound nearly the same, one that lets everything in (the
//! most false names there can be), and one that is always right (the most names it can find).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use serde_json::Value;
use words::correct::{Fixed, Names};
use words::errors::WordErrors;
use words::names::NameLists;
use words::names_step::NamesStep;
use words::normalizer::normalize;
use words::sound_names::{Lookalikes, Said, SoundNames};

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;
type IsUsual = Rc<dyn Fn(&str) -> bool>;
type IsRare = Box<dyn Fn(&str) -> bool>;

/// Public given names and surnames, to make a list long.
const EXTRA: &str = "\
    Abernathy Achebe Adebayo Adelaide Agnieszka Ahmed Aisling Akira Alasdair Alejandro Alvarez \
    Amara Anand Anders Andromeda Anneliese Antonov Aparicio Araminta Arjun Armitage Astrid \
    Atkinson Aurelio Aziz Bannerman Barnaby Bartholomew Baskerville Beatriz Bengtsson Benoit \
    Bertrand Bhattacharya Bianchi Blanchard Bogdan Bonaventure Branagh Brigitte Bronwyn Caitlin \
    Calloway Camilla Caoimhe Cardenas Carmichael Castellanos Cecilia Chandra Chatterjee Chinwe \
    Christensen Claudette Clementine Constantin Cordelia Cormac Cresswell Cunningham Dagmar \
    Dalgleish Damaris Delacroix Demetrius Desdemona Dietrich Dimitri Dominika Donatella Dubois \
    Eamonn Ebenezer Eleanora Eleftheria Emeka Engelbert Eriksson Esperanza Eugenia Evangeline \
    Fairweather Farrokh Fatima Federico Ferreira Fionnuala Fitzwilliam Florentina Fujimoto \
    Galbraith Gallagher Genevieve Gerhardt Ghislaine Gianluca Gillespie Giuseppe Gonzalez \
    Gottfried Gowrie Greta Grimaldi Guinevere Gustavo Hadley Hakimi Hallgrimur Hamish Harkness \
    Hashimoto Hathaway Heathcliff Hendrika Hernandez Hidalgo Hiroshi Hollingsworth Horatio \
    Hortensia Ibrahim Ignacio Ilaria Imogen Ingrid Isambard Ishikawa Isolde Jacinta Jagdish \
    Jaroslav Jedediah Jerzy Jocasta Johannes Kaczmarek Kalinda Kamala Karolina Kasimir Katarzyna \
    Kavanagh Kazimierz Kenichi Khadija Kirsten Klaus Kobayashi Kovacs Krishnan Kristoffer Kumar \
    Lachlan Lakshmi Lancaster Leocadia Leopold Letitia Lindqvist Lorenzo Lucinda Ludovic \
    Lysander Macallister Magdalena Mahalia Malachi Mandela Marguerite Marisol Mathilde Matsumoto \
    Maximilian Mehmet Mercedes Mikhail Miroslav Montgomery Moriarty Muhammad Nakamura Natasha \
    Nicolette Nikolai Octavia Odhiambo Olufemi Ophelia Oswaldo";

struct Phrase {
    /// Its place among the recordings of the set.
    recording: usize,
    text: String,
    /// What the engine needed for it.
    ms: f64,
    scores: HashMap<String, f32>,
}

/// The recordings of a set and what was said in them.
struct Set {
    name: String,
    refs: Vec<String>,
    #[cfg_attr(not(feature = "engine"), allow(dead_code))]
    json: Value,
}

impl Set {
    fn open(folder: &Path) -> Fallible<Set> {
        let file = folder.join("set.json");
        let text = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let json: Value = serde_json::from_slice(&text)?;
        let recordings = json["recordings"].as_array().ok_or("set.json has no recordings")?;
        let refs = recordings.iter().map(|r| normalize(r["text"].as_str().unwrap_or("")));
        let name = json["set"].as_str().ok_or("set.json has no name")?.to_string();
        Ok(Set { name, refs: refs.collect(), json })
    }
}

struct List {
    listed: Vec<String>,
    said: Vec<(String, Vec<String>)>,
    /// Every name with its ways, also if it has none.
    all: Vec<(String, Vec<String>)>,
    /// Names that nobody says, normalized.
    extra: Vec<String>,
    scorer: NameLists,
}

impl List {
    fn of(set: &Set, more: usize) -> Fallible<List> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/murmur");
        let scorer = NameLists::open(&folder)?;
        let mut listed = scorer.expected(&set.name)?;
        let said = scorer.pronunciations(&set.name)?;
        let mut used: HashSet<String> = listed.iter().map(|n| normalize(n)).collect();
        used.extend(set.refs.iter().flat_map(|r| r.split(' ').map(String::from)));
        let new = EXTRA.split_whitespace().filter(|n| used.insert(normalize(n))).take(more);
        let new: Vec<String> = new.map(String::from).collect();
        if new.len() < more {
            return Err(format!("only {} extra names", new.len()).into());
        }
        let extra = new.iter().map(|n| normalize(n)).collect();
        listed.extend(new);
        let ways = |n: &String| said.iter().find(|s| s.0 == *n).map_or(vec![], |s| s.1.clone());
        let all = listed.iter().map(|n| (n.clone(), ways(n))).collect();
        Ok(List { listed, said, all, extra, scorer })
    }
}

/// The way of the Python engine: exact matches at once, others by score, one name a round.
struct Rounds {
    exact: SoundNames,
    alike: Lookalikes<IsRare>,
}

impl Rounds {
    /// In Python every word counts as rare: it asks for a word with a space in front, and Nano's
    /// tokenizer never has that in one piece.
    fn new(listed: &[String], said: &Said) -> Rounds {
        let rare: IsRare = Box::new(|_| true);
        Rounds { exact: SoundNames::new(listed, said), alike: Lookalikes::new(listed, said, rare) }
    }

    fn fix(&self, text: &str, fit: &dyn Fn(&[String]) -> Vec<f32>) -> String {
        const GIVE: f32 = 12.0;
        let mut text = self.exact.fix(text);
        for _ in 0..3 {
            let found = self.alike.find(&text, 3);
            if found.is_empty() {
                break;
            }
            let put = |&(a, b, name): &(usize, usize, &str)| {
                format!("{}{name}{}", &text[..a], &text[b..])
            };
            let mut texts: Vec<String> = found.iter().map(put).collect();
            texts.insert(0, text.clone());
            let scores = fit(&texts);
            let mut best = 1;
            for i in 2..texts.len() {
                if scores[i] > scores[best] || scores[best].is_nan() {
                    best = i;
                }
            }
            let good = scores[best] >= scores[0] - GIVE;
            if !good {
                break;
            }
            text = texts.swap_remove(best);
        }
        text
    }
}

/// The new texts of one way, and what it cost.
#[derive(Default)]
struct Outcome {
    texts: Vec<String>,
    ms: Vec<f64>,
}

impl Outcome {
    fn of(phrases: &[Phrase], work: impl Fn(&Phrase) -> String) -> Outcome {
        let mut out = Outcome::default();
        for p in phrases {
            let start = Instant::now();
            let text = work(p);
            out.ms.push(1e3 * start.elapsed().as_secs_f64());
            out.texts.push(text);
        }
        out
    }
}

/// The number that this share of the numbers is below.
fn part(numbers: &[f64], share: f64) -> f64 {
    let mut sorted = numbers.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = (share * (sorted.len().max(1) - 1) as f64).round() as usize;
    sorted.get(at).copied().unwrap_or(0.0)
}

struct Report<'a> {
    set: &'a Set,
    list: &'a List,
    phrases: &'a [Phrase],
    is_usual: IsUsual,
    show: bool,
}

impl Report<'_> {
    fn line(&self, way: &str, o: &Outcome) -> Fallible<()> {
        let mut hyps = vec![vec![]; self.set.refs.len()];
        for (p, text) in self.phrases.iter().zip(&o.texts) {
            hyps[p.recording].push(text.as_str());
        }
        let hyps: Vec<String> = hyps.into_iter().map(|t| normalize(&t.join(" "))).collect();
        let refs: Vec<&str> = self.set.refs.iter().map(String::as_str).collect();
        let hyps: Vec<&str> = hyps.iter().map(String::as_str).collect();
        let usual = &self.is_usual;
        let n = self.list.scorer.score(&self.set.name, &refs, &hyps, normalize, |w| usual(w))?;
        let errors = WordErrors::of(refs.iter().copied().zip(hyps.iter().copied()));
        let mut wrong_names = n.names_false;
        for (r, h) in refs.iter().zip(&hyps) {
            let count = |text: &str, name: &str| text.split(' ').filter(|w| *w == name).count();
            let more = |n: &String| count(h, n).saturating_sub(count(r, n));
            wrong_names += self.list.extra.iter().map(more).sum::<usize>();
        }
        let alone: Vec<f64> = self.phrases.iter().map(|p| p.ms).collect();
        let total: Vec<f64> = alone.iter().zip(&o.ms).map(|(a, b)| a + b).collect();
        let changed = self.phrases.iter().zip(&o.texts).filter(|(p, t)| p.text != **t).count();
        println!(
            "{way:<22} names {:>3}/{} false {wrong_names:>3}, wrong words {:>4} ({:.2}%), \
             {changed:>3} texts changed; adds {:.3} ms, slowest 5% {:.3}, slowest {:.3}; \
             slowest 5% of all {:+.2}",
            n.names_right,
            n.names_total,
            errors.total(),
            100.0 * errors.rate(),
            part(&o.ms, 0.5),
            part(&o.ms, 0.95),
            part(&o.ms, 1.0),
            part(&total, 0.95) - part(&alone, 0.95),
        );
        if self.show {
            println!("    missed: {}", n.names_missed.join(" "));
        }
        Ok(())
    }

    fn changes(&self, all: &[Fixed]) {
        for (p, f) in self.phrases.iter().zip(all).filter(|_| self.show) {
            for c in &f.changes {
                let place = |x: (usize, char)| x.0;
                let from = p.text[..c.at.start].char_indices().rev().nth(14).map_or(0, place);
                let before = &p.text[from..c.at.start];
                let loss = c.loss.map_or("not scored".into(), |l| format!("{l:.1} lower"));
                println!("    {}: {before}[{}] -> {}, {loss}", p.recording, c.heard, c.name);
            }
        }
    }
}

fn compare(
    set: &Set,
    more: usize,
    phrases: &[Phrase],
    is_usual: IsUsual,
    show: bool,
    has_scores: bool,
) -> Fallible<()> {
    let list = &List::of(set, more)?;
    let report = Report { set, list, phrases, is_usual: is_usual.clone(), show };
    println!("{}: {} texts, {} names", set.name, phrases.len(), list.listed.len());
    let sound = SoundNames::new(&list.listed, &list.said);
    let step = NamesStep::new(&list.all, |w: &str| is_usual(w));
    let names = Names::new(&list.all, |w: &str| is_usual(w));
    report.line("none", &Outcome::of(phrases, |p| p.text.clone()))?;
    report.line("sound", &Outcome::of(phrases, |p| sound.fix(&p.text)))?;
    report.line("step", &Outcome::of(phrases, |p| step.fix(&p.text)))?;
    if has_scores { by_scores(&report, names) } else { without_scores(&report, names) }
}

/// With the engine's scores: the old way, and the new one with many settings.
fn by_scores<C: Fn(&str) -> bool>(report: &Report, mut names: Names<C>) -> Fallible<()> {
    let phrases = report.phrases;
    let missing = RefCell::new(HashSet::new());
    let known = |p: &Phrase, texts: &[String]| -> Vec<f32> {
        let score = |t: &String| {
            p.scores.get(t).copied().unwrap_or_else(|| {
                missing.borrow_mut().insert(t.clone());
                f32::NAN
            })
        };
        texts.iter().map(score).collect()
    };
    let rounds = Rounds::new(&report.list.listed, &report.list.said);
    let old = Outcome::of(phrases, |p| rounds.fix(&p.text, &|t| known(p, t)));
    report.line("fit in rounds", &old)?;
    for give in [0.0, 3.0, 6.0, 9.0, 12.0, 15.0] {
        for loose in [0.0, 3.0, 6.0, 9.0, 12.0].into_iter().filter(|&l| l <= give) {
            (names.settings.give, names.settings.give_loose) = (give, loose);
            let all = RefCell::new(vec![]);
            let o = Outcome::of(phrases, |p| {
                let Ok(f) = names.fix(&p.text, |t| Ok::<_, Infallible>(known(p, t)));
                let text = f.text.clone();
                all.borrow_mut().push(f);
                text
            });
            report.line(&format!("names, {give} and {loose}"), &o)?;
            if give == 12.0 && loose == 12.0 {
                report.changes(&all.borrow());
            }
        }
    }
    println!("{} texts had no saved score and were not chosen", missing.borrow().len());
    Ok(())
}

/// Without scores: what the new way could do at best and at worst.
fn without_scores<C: Fn(&str) -> bool>(report: &Report, mut names: Names<C>) -> Fallible<()> {
    let phrases = report.phrases;
    // a saved text can be a whole recording, which has more names than a phrase
    names.settings.most = usize::MAX;
    let start = Instant::now();
    let found: Vec<_> = phrases.iter().map(|p| names.suggest(&p.text)).collect();
    let ms = 1e3 * start.elapsed().as_secs_f64();
    let words: usize = phrases.iter().map(|p| p.text.split(' ').count()).sum();
    let all = found.iter().flatten();
    println!(
        "{} suggestions for {words} words, {} of them close; looking takes {:.3} ms for 100 words",
        all.clone().count(),
        all.filter(|s| s.close).count(),
        100.0 * ms / words.max(1) as f64
    );
    for (way, loose) in [("names, close let in", false), ("names, all let in", true)] {
        let fix = |p: &Phrase| {
            let ask = names.suggest(&p.text).into_iter().filter(|s| !s.same);
            let score = |close| if close || loose { 0.0 } else { f32::NEG_INFINITY };
            let scores = std::iter::once(0.0).chain(ask.map(|s| score(s.close))).collect();
            let Ok(f) = names.fix(&p.text, |_| Ok::<Vec<f32>, Infallible>(scores));
            f
        };
        let all: Vec<Fixed> = phrases.iter().map(fix).collect();
        report.line(way, &Outcome::of(phrases, |p| fix(p).text))?;
        report.changes(&all);
    }
    let judge = |p: &Phrase| {
        let said = report.set.refs[p.recording].as_str();
        let wrong = |t: &String| WordErrors::of([(said, normalize(t).as_str())]).total();
        let Ok(f) = names.fix(&p.text, |texts| {
            let now = wrong(&texts[0]);
            let score = |t| if wrong(t) < now { 1.0 } else { f32::NEG_INFINITY };
            Ok::<_, Infallible>([0.0].into_iter().chain(texts[1..].iter().map(score)).collect())
        });
        f
    };
    let all: Vec<Fixed> = phrases.iter().map(judge).collect();
    let texts = all.iter().map(|f| f.text.clone()).collect();
    // judging would take most of the time, so none is shown
    report.line("names, always right", &Outcome { texts, ms: vec![0.0; phrases.len()] })?;
    report.changes(&all);
    Ok(())
}

/// Everyday words are those that the engine's tokenizer has as one piece.
fn usual_words(tokenizer: &Path) -> Fallible<IsUsual> {
    let json: Value = serde_json::from_slice(&std::fs::read(tokenizer)?)?;
    let pieces = json["model"]["vocab"].as_object().ok_or("the tokenizer has no vocabulary")?;
    let words = pieces.keys().filter_map(|k| k.strip_prefix('\u{2581}').map(String::from));
    let words: HashSet<String> = words.collect();
    Ok(Rc::new(move |w| words.contains(w)))
}

fn saved(file: &Path, sets: &Path, tokenizer: &Path, more: usize, show: bool) -> Fallible<()> {
    let is_usual = usual_words(tokenizer)?;
    let text = std::fs::read_to_string(file)?;
    let words = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut scored: BTreeMap<String, Vec<Phrase>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value = serde_json::from_str(line)?;
        let name = words(&row["set"]);
        if let Some(hyps) = row["hyps"].as_array() {
            println!("\n{} {}", words(&row["engine"]), words(&row["options"]));
            let set = Set::open(&sets.join(&name))?;
            if hyps.len() != set.refs.len() {
                let counts = format!("{} texts for {} recordings", hyps.len(), set.refs.len());
                return Err(format!("{name}: {counts}").into());
            }
            let phrase = |(recording, t)| Phrase {
                recording,
                text: words(t),
                ms: 0.0,
                scores: HashMap::new(),
            };
            let phrases: Vec<Phrase> = hyps.iter().enumerate().map(phrase).collect();
            compare(&set, more, &phrases, is_usual.clone(), show, false)?;
            continue;
        }
        let score = |x: &Value| Some((x[0].as_str()?.to_string(), x[1].as_f64()? as f32));
        scored.entry(name).or_default().push(Phrase {
            recording: row["recording"].as_u64().ok_or("a row without a recording")? as usize,
            text: words(&row["text"]),
            ms: row["ms"].as_f64().unwrap_or(0.0),
            scores: row["fits"].as_array().into_iter().flatten().filter_map(score).collect(),
        });
    }
    for (name, phrases) in scored {
        let set = Set::open(&sets.join(&name))?;
        if phrases.iter().any(|p| p.recording >= set.refs.len()) {
            return Err(format!("{name}: a row of a recording that the set does not have").into());
        }
        println!("\nfrom saved scores; times are without scoring");
        compare(&set, more, &phrases, is_usual.clone(), show, true)?;
    }
    Ok(())
}

#[cfg(feature = "engine")]
fn engine(model: &Path, folder: &Path, out: &Path, more: usize, show: bool) -> Fallible<()> {
    use nano::engine::{Engine, Files, MOST, PROMPT};
    use nano::model::{TEXTS, TILES};
    use nano::tokenizer::Tokenizer;
    use std::io::Write;
    use words::correct::{Room, everyday_words, score_in_steps};

    const ROUNDS: usize = 3;
    const ROOM: Room =
        Room { longest: MOST, texts: TEXTS, pieces: 16 * TILES, extra: PROMPT.len() + 1 };

    let set = Set::open(folder)?;
    let list = List::of(&set, more)?;
    let audio = std::fs::read(folder.join("audio.bin"))?;
    let audio: Vec<f32> = audio.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let tokenizer = Rc::new(Tokenizer::load(&model.join("tokenizer.json"))?);
    let words = tokenizer.clone();
    let is_usual = everyday_words(move |t| words.encode(t).len());
    let is_usual: IsUsual = Rc::new(is_usual.ok_or("the tokenizer has no everyday words")?);
    let rounds = Rounds::new(&list.listed, &list.said);
    let engine = RefCell::new(Engine::open(&Files::of(model))?);
    let (asked, failed) = (RefCell::new(HashMap::new()), RefCell::new(0));
    let fit = |texts: &[String]| -> Result<Vec<f32>, String> {
        let run = |t: &[&[u32]]| engine.borrow_mut().fit(t).map_err(|e| e.to_string());
        let scores = score_in_steps(texts, ROOM, |t| tokenizer.encode(t), run);
        let scores = scores.inspect_err(|_| *failed.borrow_mut() += 1)?;
        asked.borrow_mut().extend(texts.iter().cloned().zip(scores.iter().copied()));
        Ok(scores)
    };

    let mut file = std::fs::File::create(out)?;
    let (mut phrases, mut old, mut new) = (vec![], Outcome::default(), Outcome::default());
    let number = |v: &Value| v.as_u64().map(|n| n as usize).ok_or("a number is missing");
    for (recording, r) in set.json["recordings"].as_array().into_iter().flatten().enumerate() {
        let start = number(&r["start"])?;
        for p in r["phrases"].as_array().ok_or("a recording without phrases")? {
            let sound = audio.get(start + number(&p[0])?..start + number(&p[1])?);
            let sound = sound.ok_or("audio.bin is shorter than set.json says")?;
            asked.borrow_mut().clear();
            // other programs only ever add time, so the fastest round counts
            let mut best = [f64::MAX; 3];
            let mut texts = [const { String::new() }; 3];
            for _ in 0..ROUNDS {
                // new each time, because in real use the words of a phrase are not known yet
                let names = Names::new(&list.all, |w: &str| is_usual(w));
                let mut time = |k: usize, text: Fallible<String>, start: Instant| {
                    best[k] = best[k].min(1e3 * start.elapsed().as_secs_f64());
                    texts[k] = text?;
                    Fallible::Ok(texts[k].clone())
                };
                let start = Instant::now();
                let pieces = engine.borrow_mut().clip(sound)?;
                let text = time(0, Ok(tokenizer.decode(&pieces, true).trim().into()), start)?;
                let start = Instant::now();
                let nothing = |t: &[String]| fit(t).unwrap_or(vec![f32::NAN; t.len()]);
                time(1, Ok(rounds.fix(&text, &nothing)), start)?;
                let start = Instant::now();
                let fixed = names.fix(&text, fit).map_or(text, |f| f.text);
                time(2, Ok(fixed), start)?;
            }
            let [text, by_rounds, by_names] = texts;
            let scores = asked.take();
            let fits: Vec<_> = scores.iter().filter(|x| x.1.is_finite()).collect();
            let row = serde_json::json!({"set": set.name, "recording": recording, "text": text,
                "ms": best[0], "fits": fits});
            writeln!(file, "{row}")?;
            old.texts.push(by_rounds);
            old.ms.push(best[1]);
            new.texts.push(by_names);
            new.ms.push(best[2]);
            phrases.push(Phrase { recording, text, ms: best[0], scores });
        }
    }
    println!("with the engine; times with its scoring, best of {ROUNDS}");
    println!("scoring failed {} times", failed.borrow());
    let report =
        Report { set: &set, list: &list, phrases: &phrases, is_usual: is_usual.clone(), show };
    report.line("fit in rounds", &old)?;
    report.line("names", &new)?;
    println!("\nfrom the saved scores; times are without scoring");
    compare(&set, more, &phrases, is_usual.clone(), show, true)
}

#[cfg(not(feature = "engine"))]
fn engine(_: &Path, _: &Path, _: &Path, _: usize, _: bool) -> Fallible<()> {
    Err("build this with --features engine".into())
}

fn main() -> Fallible<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let show = args.iter().any(|a| a == "show");
    let more = args.iter().find_map(|a| a.strip_prefix('+')).map_or(Ok(0), str::parse)?;
    args.retain(|a| a != "show" && !a.starts_with('+'));
    match args.iter().map(Path::new).collect::<Vec<_>>()[..] {
        [way, file, sets, tokenizer] if way == Path::new("saved") => {
            saved(file, sets, tokenizer, more, show)
        }
        [way, model, set, out] if way == Path::new("engine") => engine(model, set, out, more, show),
        _ => Err("usage: names saved FILE SETS_FOLDER TOKENIZER [+N] [show], or \
                  names engine MODEL_FOLDER SET_FOLDER OUT [+N] [show]"
            .into()),
    }
}
