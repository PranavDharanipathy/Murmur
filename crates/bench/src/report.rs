//! What the lines of a session say about the goal.

use crate::engines::Config;
use crate::rules::GOAL;
use crate::score::{Score, false_names, right_words, score};
use crate::sets::{Lists, Set};
use crate::stats::{FEW, largest, link, median, percentile, ranges};
use crate::util::{Fallible, round};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use words::errors::WordErrors;
use words::normalizer::normalize;

/// One engine with one list of names on one set.
pub struct Measured {
    pub name: String,
    pub config: Config,
    /// Names and pronunciations it was given, and what became of the list.
    pub names: u64,
    pub said: u64,
    list: Value,
    about: Value,
    pub error: Option<String>,
    /// Per phrase, the time of every run that has one.
    times: Vec<Vec<f64>>,
    /// Timings that should be there and are not.
    pub missing: usize,
    /// The text of each phrase, from its first run.
    pub texts: Vec<String>,
    /// Phrases whose text was not the same in every run.
    changing: usize,
    retries: u64,
    retried: usize,
    pub score: Option<Score>,
    pub false_names: usize,
    rows: Vec<Value>,
}

impl Measured {
    /// The middle run of every phrase.
    pub fn ms(&self) -> Vec<f64> {
        self.times.iter().map(|t| median(t)).collect()
    }

    fn slowest_run(&self) -> f64 {
        largest(&self.times.concat())
    }

    fn is_complete(&self) -> bool {
        self.missing == 0 && self.error.is_none() && !self.times.is_empty()
    }
}

/// A session with everything that was measured in it.
pub struct Session<'a> {
    pub about: Value,
    pub set: &'a Set,
    end: Option<Value>,
    /// The load on purpose was gone before the end.
    pub is_load_gone: bool,
    /// Recording and place of every phrase.
    pub phrases: Vec<(usize, usize)>,
    pub refs: Vec<String>,
    pub all: Vec<Measured>,
}

/// The lines of each session in a file.
pub fn split(lines: &[Value]) -> Vec<&[Value]> {
    let starts = lines.iter().enumerate().filter(|(_, l)| l["event"] == "session").map(|(i, _)| i);
    let mut starts: Vec<usize> = starts.collect();
    starts.push(lines.len());
    starts.windows(2).map(|w| &lines[w[0]..w[1]]).collect()
}

/// The texts of a set's recordings from those of its phrases, normalized.
pub fn joined(phrases: &[(usize, usize)], texts: &[String], recordings: usize) -> Vec<String> {
    let of = |r| {
        let own = phrases.iter().zip(texts).filter(|(p, _)| p.0 == r).map(|(_, t)| &t[..]);
        normalize(&own.collect::<Vec<_>>().join(" "))
    };
    (0..recordings).map(of).collect()
}

impl<'a> Session<'a> {
    pub fn read(lines: &[Value], set: &'a Set, lists: &Lists) -> Fallible<Session<'a>> {
        let about = lines.first().ok_or("no session")?.clone();
        let used: HashSet<&str> = about["recordings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut phrases = set.phrases();
        phrases.retain(|p| used.contains(&set.recordings[p.0].id[..]));
        // the recordings that were used come first
        let recordings = phrases.iter().map(|p| p.0 + 1).max().unwrap_or(0);
        let refs = set.refs()[..recordings].to_vec();
        let repeats = about["repeats"].as_u64().unwrap_or(0) as usize;
        let mut all = vec![];
        for c in about["contestants"].as_array().into_iter().flatten() {
            let name = c["name"].as_str().unwrap_or_default().to_string();
            let config = Config::parse(c["config"].as_str().unwrap_or_default())?;
            let mine = |event| lines.iter().filter(move |l| l["event"] == event);
            let error = mine("error").find(|l| l["name"] == name[..]);
            let rows: Vec<Value> =
                mine("phrase").filter(|l| l["name"] == name[..]).cloned().collect();
            let mut by_place: HashMap<(&str, u64), Vec<&Value>> = HashMap::new();
            for row in &rows {
                let place = (row["recording"].as_str(), row["phrase"].as_u64());
                if let (Some(recording), Some(phrase), true) =
                    (place.0, place.1, row["ms"].is_f64())
                {
                    by_place.entry((recording, phrase)).or_default().push(row);
                }
            }
            let of = |p: &(usize, usize)| {
                by_place
                    .get(&(&set.recordings[p.0].id[..], p.1 as u64))
                    .cloned()
                    .unwrap_or_default()
            };
            let runs: Vec<Vec<&Value>> = phrases.iter().map(of).collect();
            let text = |row: &Value| row["text"].as_str().unwrap_or_default().to_string();
            let texts: Vec<String> =
                runs.iter().map(|r| r.first().map(|r| text(r)).unwrap_or_default()).collect();
            let done: usize = runs.iter().map(Vec::len).sum();
            let missing = (phrases.len() * repeats).saturating_sub(done);
            let heard = runs.iter().all(|r| !r.is_empty());
            let hyps = joined(&phrases, &texts, recordings);
            let score = heard.then(|| score(lists, &set.name, &refs, &hyps));
            let given = lists.given(set, &config).unwrap_or_default();
            let mut listed: HashSet<String> = given.names.iter().map(|n| normalize(n)).collect();
            // without a list too, so that all engines are asked the same
            listed.extend(
                lists.names.expected(&set.name).unwrap_or_default().iter().map(|n| normalize(n)),
            );
            let mut falses = 0;
            for (r, reference) in refs.iter().enumerate() {
                let own = phrases.iter().zip(&texts).filter(|(p, _)| p.0 == r);
                let own: Vec<String> = own.map(|(_, t)| normalize(t)).collect();
                falses += false_names(reference, &own, &listed).iter().sum::<usize>();
            }
            let retries = |r: &&Value| r["retries"].as_u64().unwrap_or(0);
            all.push(Measured {
                name,
                config,
                // an engine that never started has no counts, but its list is known
                names: c["names"].as_u64().unwrap_or(given.names.len() as u64),
                said: c["said"].as_u64().unwrap_or(given.said.len() as u64),
                list: c["list"].clone(),
                about: c.clone(),
                error: error.map(|e| e["error"].as_str().unwrap_or("failed").to_string()),
                times: runs
                    .iter()
                    .map(|r| r.iter().filter_map(|x| x["ms"].as_f64()).collect())
                    .collect(),
                missing,
                changing: runs
                    .iter()
                    .filter(|r| r.iter().any(|x| x["text"] != r[0]["text"]))
                    .count(),
                texts,
                retries: runs.iter().flatten().map(retries).sum(),
                retried: runs.iter().flatten().filter(|r| retries(r) > 0).count(),
                score,
                false_names: falses,
                rows,
            });
        }
        let end = lines.iter().find(|l| l["event"] == "end").cloned();
        let is_load_gone = lines.iter().any(|l| l["event"] == "load" && l["lasted"] == false);
        Ok(Session { about, set, end, is_load_gone, phrases, refs, all })
    }

    /// One engine's result in the form of the older logs. It holds no text and no names.
    pub fn result(&self, m: &Measured) -> Value {
        if let Some(error) = &m.error {
            return json!({"error": error});
        }
        let Some(score) = m.score.as_ref().filter(|_| m.missing == 0) else {
            let error = m
                .rows
                .iter()
                .find_map(|r| r["error"].as_str())
                .unwrap_or("stopped after its time was up");
            return json!({"error": format!("{} timings are missing: {error}", m.missing)});
        };
        let ms = m.ms();
        let runs = self.about["repeats"].as_u64().unwrap_or(0) as usize;
        let total = |run| round(m.times.iter().map(|t| t[run]).sum::<f64>() / 1e3, 3);
        let (speech, sound) = self.set.seconds();
        let c = &m.config;
        let model = c.model.rsplit(['/', '\\']).next().unwrap_or_default();
        let mut out = json!({
            "set": self.set.name,
            "mode": "clips",
            "engine": c.engine,
            "model": model,
            "device": c.device,
            "precision": c.precision,
            "beam": c.beam,
            "options": c.options,
            "audio_s": sound,
            "speech_s": speech,
            "totals": (0..runs).map(total).collect::<Vec<f64>>(),
            "load_s": m.about["load_s"].as_f64().map(|x| round(x, 2)),
            "ms_median": round(median(&ms), 1),
            "ms_p95": round(percentile(&ms, 95.0), 1),
            "ms_max": round(largest(&ms), 1),
            "retried": format!("{}/{}", m.retried / runs.max(1), ms.len()),
            "wer": score.wer(),
            "words": score.words(),
            "names_false_by_phrase": m.false_names,
            "gpu_mb": m.about["card_mb"],
            "gpu_before_mb": m.about["card_before_mb"],
            "ram_peak_mb": self.end.as_ref().map(|e| e["memory_mb"][&m.name].clone()),
        });
        if let Some(n) = &score.names {
            for (key, x) in [
                ("names_right", n.names_right),
                ("names_total", n.names_total),
                ("names_false", n.names_false),
                ("rare_right", n.rare_right),
                ("rare_total", n.rare_total),
            ] {
                out[key] = x.into();
            }
        }
        out
    }

    /// The phrases of each speaker, or of each recording where the speaker is not known.
    fn groups(&self) -> Vec<Vec<usize>> {
        let mut out: Vec<(&str, Vec<usize>)> = vec![];
        for (i, p) in self.phrases.iter().enumerate() {
            let speaker = &self.set.recordings[p.0].speaker[..];
            match out.iter_mut().find(|g| g.0 == speaker) {
                Some(group) => group.1.push(i),
                None => out.push((speaker, vec![i])),
            }
        }
        out.into_iter().map(|g| g.1).collect()
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        let (speech, sound) = self.used_seconds();
        let text = |key: &str| self.about[key].as_str().unwrap_or("?").to_string();
        writeln!(
            out,
            "## {}\n\n{} phrases from {} recordings: {:.1} min of speech (the phrases alone, \
             without the pauses between them; the recordings last {:.1} min). {} runs, {} warm-up \
             calls for each engine, pause before each phrase: {}, other load: {}. From {} to {}, \
             UTC.",
            self.set.name,
            self.phrases.len(),
            self.refs.len(),
            speech / 60.0,
            sound / 60.0,
            self.about["repeats"],
            self.about["warm"],
            text("pause"),
            text("load"),
            text("started"),
            self.end.as_ref().and_then(|e| e["ended"].as_str()).unwrap_or("an early end")
        )
        .unwrap();
        for ours in self.all.iter().filter(|m| m.config.engine == "murmur-rust") {
            // against the same list, or at least as many names
            let same = |engine: &str| {
                let fits = |m: &&Measured| m.config.engine == engine && m.names == ours.names;
                let mut found: Vec<&Measured> = self.all.iter().filter(fits).collect();
                found.sort_by_key(|m| m.said != ours.said);
                found.first().copied()
            };
            if let Some(base) = same("fw") {
                self.goal(ours, base, same("murmur-nano"), &mut out);
            }
        }
        self.everyone(&mut out);
        self.notes(&mut out);
        out
    }

    fn used_seconds(&self) -> (f64, f64) {
        let of = |p: &(usize, usize)| self.set.recordings[p.0].phrases[p.1].len();
        let speech: usize = self.phrases.iter().map(of).sum();
        let sound: usize =
            self.set.recordings[..self.refs.len()].iter().map(|r| r.samples.len()).sum();
        (speech as f64 / crate::sets::RATE, sound as f64 / crate::sets::RATE)
    }

    /// The table for one Murmur against faster-whisper.
    fn goal(&self, ours: &Measured, base: &Measured, python: Option<&Measured>, out: &mut String) {
        let input = match (ours.names, ours.said) {
            (0, _) => "no names list".to_string(),
            (n, 0) => format!("equal input: both have the same list of {n} names"),
            (n, said) => format!(
                "both have the same list of {n} names, but only Murmur has pronunciations, for \
                 {said} of them"
            ),
        };
        writeln!(out, "\n### {} against {}, {input}\n", ours.name, base.name).unwrap();
        writeln!(
            out,
            "| Goal | faster-whisper | Rust Murmur | Times faster (95% range) | Met? | Python Murmur |\n\
             |---|---|---|---|---|---|"
        )
        .unwrap();
        let measured = ours.is_complete() && base.is_complete();
        let groups = self.groups();
        let (a, b) = (ours.ms(), base.ms());
        let score = ours.score.as_ref().zip(base.score.as_ref());
        let phrase_errors = |m: &Measured| m.score.as_ref().map(|s| s.by_recording.clone());
        let recordings: Vec<HashSet<usize>> =
            groups.iter().map(|g| g.iter().map(|&i| self.phrases[i].0).collect()).collect();
        let errors = phrase_errors(ours).zip(phrase_errors(base));
        let range = errors.filter(|_| measured).and_then(|(ea, eb)| {
            ranges(groups.len(), |picked| {
                let of = |ms: &[f64]| -> Vec<f64> {
                    picked.iter().flat_map(|&g| &groups[g]).map(|&i| ms[i]).collect()
                };
                let (x, y) = (of(&a), of(&b));
                let wer = |e: &[(usize, usize)]| {
                    let all = picked.iter().flat_map(|&g| &recordings[g]).map(|&r| e[r]);
                    let (wrong, words) = all.fold((0, 0), |s, e| (s.0 + e.0, s.1 + e.1));
                    100.0 * wrong as f64 / words.max(1) as f64
                };
                let p95 = |x: &[f64]| percentile(x, 95.0);
                [median(&y) / median(&x), p95(&y) / p95(&x), wer(&ea) - wer(&eb)]
            })
        });
        let shown = |i: usize, unit: &str| {
            range.map_or(String::new(), |r| format!(" ({:.1} to {:.1}{unit})", r[i].0, r[i].1))
        };
        let met = |is: bool| match (measured, is) {
            (false, _) => "not measured",
            (_, true) => "yes",
            _ => "no",
        };
        let ms = |x: f64| if x.is_nan() { "-".into() } else { format!("{x:.1} ms") };
        let of_python = |f: &dyn Fn(&Measured) -> f64| python.map_or("-".into(), |p| ms(f(p)));
        let mut row =
            |goal: &str, f: &dyn Fn(&Measured) -> f64, range: String, need: Option<f64>| {
                let (o, t) = (f(ours), f(base));
                let is_met = need.map_or("", |need| met(t / o >= need));
                let (o, t, gain) = (ms(o), ms(t), t / o);
                let python = of_python(f);
                writeln!(out, "| {goal} | {t} | {o} | {gain:.2}x{range} | {is_met} | {python} |")
                    .unwrap();
            };
        let typical = format!("Typical phrase, {GOAL}x");
        row(&typical, &|m| median(&m.ms()), shown(0, "x"), Some(GOAL));
        let slow = format!("Slowest 5 percent, {GOAL}x");
        row(&slow, &|m| percentile(&m.ms(), 95.0), shown(1, "x"), Some(GOAL));
        row("Worst phrase (middle run)", &|m| largest(&m.ms()), String::new(), None);
        row("Worst single run", &Measured::slowest_run, String::new(), None);
        let least = b.iter().zip(&a).map(|(t, o)| t / o).fold(f64::INFINITY, f64::min);
        writeln!(out, "| Least gain on one phrase | | | {least:.2}x | | |").unwrap();
        let errors = |m: &Measured| {
            let show =
                |s: &Score| format!("{:.2}% ({} of {})", s.wer(), s.errors.total(), s.words());
            m.score.as_ref().map_or("-".into(), show)
        };
        if let Some((o, t)) = score {
            writeln!(
                out,
                "| Fewer word errors | {} | {} | {:+.2} points{} | {} | {} |",
                errors(base),
                errors(ours),
                o.wer() - t.wer(),
                shown(2, ""),
                met(o.errors.total() < t.errors.total()),
                python.map_or("-".into(), errors)
            )
            .unwrap();
        }
        let names = |m: &Measured| match m.score.as_ref().and_then(|s| s.names.as_ref()) {
            Some(n) => format!("{} of {}, {} false", n.names_right, n.names_total, m.false_names),
            None => "-".into(),
        };
        writeln!(
            out,
            "| Names right | {} | {} | | | {} |",
            names(base),
            names(ours),
            python.map_or("-".into(), names)
        )
        .unwrap();
        if range.is_none() {
            writeln!(
                out,
                "\nNo 95% range: {}.",
                if measured {
                    format!("{} speakers or recordings are fewer than {FEW}", groups.len())
                } else {
                    "timings are missing".into()
                }
            )
            .unwrap();
        }
    }

    fn everyone(&self, out: &mut String) {
        writeln!(
            out,
            "\n### All engines\n\n\
             | Engine | Names, pronunciations | Typical | Slowest 5% | Worst run | Words wrong | \
             Names right | False names | Rare words | Tried again | Card MB | RAM MB |\n\
             |---|---|---|---|---|---|---|---|---|---|---|---|"
        )
        .unwrap();
        for m in &self.all {
            if let Some(error) = &m.error {
                writeln!(out, "| {} | failed: {error} | | | | | | | | | | |", m.name).unwrap();
                continue;
            }
            let ms = m.ms();
            let names = m.score.as_ref().and_then(|s| s.names.as_ref());
            let number = |x: Option<f64>| x.map_or("-".into(), |x| format!("{x:.0}"));
            let ram = self.end.as_ref().and_then(|e| e["memory_mb"][&m.name].as_f64());
            writeln!(
                out,
                "| {} | {}, {} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {} | {} | {} | {} |",
                m.name,
                m.names,
                m.said,
                median(&ms),
                percentile(&ms, 95.0),
                m.slowest_run(),
                m.score.as_ref().map_or("-".into(), |s| format!("{:.2}%", s.wer())),
                names.map_or("-".into(), |n| format!("{}/{}", n.names_right, n.names_total)),
                m.false_names,
                names.map_or("-".into(), |n| format!("{}/{}", n.rare_right, n.rare_total)),
                m.retried,
                number(m.about["card_mb"].as_f64()),
                number(ram),
            )
            .unwrap();
        }
    }

    fn notes(&self, out: &mut String) {
        out.push('\n');
        let mut note = |text: String| writeln!(out, "- {text}").unwrap();
        note(String::from(
            "Times run from the samples in memory to the finished text and are the middle run of \
             each phrase.",
        ));
        if self.all.iter().any(|m| m.names > 0) {
            note(String::from(
                "The names lists were built from the reference texts: every name of the set that \
                 is scored is in them, together with names that nobody says. A real list would \
                 miss some.",
            ));
        }
        note(String::from(
            "A false name is one that stands in a phrase where nobody said it. They are counted \
             phrase by phrase.",
        ));
        for m in &self.all {
            let list = |key: &str| m.list[key].as_u64();
            if let (Some(tokens), Some(kept)) = (list("tokens"), list("tokens_kept"))
                && kept < tokens
            {
                note(format!(
                    "{}: its list was CUT at its prompt limit, {kept} of {tokens} tokens and {} \
                     of {} names were used.",
                    m.name,
                    list("names_kept").unwrap_or(0),
                    m.names
                ));
            }
            if m.retries > 0 {
                note(format!(
                    "{}: {} calls were tried again at a higher temperature, {} times in all. \
                     That time counts.",
                    m.name, m.retried, m.retries
                ));
            }
            if m.changing > 0 {
                note(format!(
                    "{}: the text of {} phrases changed from run to run; the first run is scored.",
                    m.name, m.changing
                ));
            }
            if m.missing > 0 {
                note(format!("{}: {} timings are MISSING.", m.name, m.missing));
            }
            let card = m.about["card_mb"].as_f64();
            if m.config.device == "cuda" && card.is_some_and(|mb| mb < 200.0) {
                note(format!("{}: it hardly uses the card's memory. Is it on the card?", m.name));
            }
        }
        let all: Vec<&Value> = self.all.iter().flat_map(|m| &m.rows).collect();
        let mean = |key: &str| {
            let x: Vec<f64> = all.iter().filter_map(|r| r[key].as_f64()).collect();
            let largest = largest(&x);
            (!x.is_empty()).then(|| (x.iter().sum::<f64>() / x.len() as f64, largest))
        };
        if let Some(((cpu, _), (others, most))) = mean("cpu").zip(mean("cpu_others")) {
            note(format!(
                "Processor before each phrase: {cpu:.0}% busy on average, {others:.0}% with other \
                 programs, which took {most:.0}% at most."
            ));
        }
        let programs = |key: &str| {
            let end = self.end.as_ref().and_then(|e| e[key].as_array());
            let name = |x: &Value| match x.as_str() {
                Some(name) => name.to_string(),
                None => format!(
                    "{} ({:.0}%)",
                    x[0].as_str().unwrap_or("?"),
                    x[1].as_f64().unwrap_or(0.0)
                ),
            };
            end.into_iter().flatten().take(8).map(name).collect::<Vec<_>>().join(", ")
        };
        for (key, what) in [
            ("other_programs", "Other programs that were busy, with their highest share"),
            ("other_programs_on_card", "Other programs on the card"),
        ] {
            let names = programs(key);
            if !names.is_empty() {
                note(format!("{what}: {names}."));
            }
        }
        if self.is_load_gone {
            note("The load ended EARLY, so these times do not count.".into());
        }
        match &self.end {
            Some(end) if end["complete"] == true => {}
            _ => note("The session did NOT run to its end.".into()),
        }
    }

    /// What `new` fixed and broke in the texts of `old`. `show`: with the texts.
    pub fn changes(&self, old: &str, new: &str, show: bool) -> Fallible<String> {
        let find = |name: &str| {
            self.all
                .iter()
                .find(|m| m.name == name)
                .ok_or(format!("no engine {name} in {}", self.set.name))
        };
        let (old, new) = (find(old)?, find(new)?);
        let normal = |m: &Measured| m.texts.iter().map(|t| normalize(t)).collect::<Vec<_>>();
        let (a, b) = (normal(old), normal(new));
        let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        let edits = WordErrors::of(changed.iter().map(|&i| (&a[i][..], &b[i][..]))).total();
        let right = |m: &Measured| {
            right_words(&self.refs, &joined(&self.phrases, &m.texts, self.refs.len()))
        };
        let (was, is) = (right(old), right(new));
        let mut out = format!(
            "{}: {} changed {} of {} phrases of {}, {edits} words. Spoken words: {} fixed, {} \
             newly wrong.\n",
            self.set.name,
            new.name,
            changed.len(),
            a.len(),
            old.name,
            is.difference(&was).count(),
            was.difference(&is).count()
        );
        for i in changed.into_iter().filter(|_| show) {
            writeln!(out, "   {}\n     -> {}", old.texts[i], new.texts[i]).unwrap();
        }
        Ok(out)
    }

    /// Whether slow phrases began on a sleepy card or a busy processor.
    pub fn clock(&self) -> String {
        let mut out = String::new();
        for m in &self.all {
            let number = |r: &Value, key: &str| r[key].as_f64();
            let rows: Vec<&Value> = m
                .rows
                .iter()
                .filter(|r| number(r, "ms").is_some() && number(r, "card_mhz").is_some())
                .collect();
            if rows.is_empty() {
                writeln!(out, "{}: the card was not watched", m.name).unwrap();
                continue;
            }
            let of = |rows: &[&Value], key: &str| -> Vec<f64> {
                rows.iter().map(|r| number(r, key).unwrap_or(0.0)).collect()
            };
            let ms = of(&rows, "ms");
            writeln!(
                out,
                "{}, {}: {} timings, typical {:.0} ms. Link between time and clock {:.2} (-1 would \
                 be perfect), and processor use {:.2} (1 would be perfect)",
                self.set.name,
                m.name,
                rows.len(),
                median(&ms),
                link(&ms, &of(&rows, "card_mhz")),
                link(&ms, &of(&rows, "cpu"))
            )
            .unwrap();
            let slow = percentile(&ms, 90.0);
            for (what, is_slow) in [("slowest 10%", true), ("others", false)] {
                let part: Vec<&Value> = rows
                    .iter()
                    .filter(|r| (number(r, "ms").unwrap() >= slow) == is_slow)
                    .copied()
                    .collect();
                let mut states: Vec<&str> =
                    part.iter().filter_map(|r| r["card_state"].as_str()).collect();
                states.sort();
                let mut counts: Vec<(&str, usize)> = vec![];
                for state in states {
                    match counts.last_mut() {
                        Some(last) if last.0 == state => last.1 += 1,
                        _ => counts.push((state, 1)),
                    }
                }
                let counts: Vec<String> =
                    counts.iter().map(|c| format!("{} {}", c.1, c.0)).collect();
                writeln!(
                    out,
                    "  {what}: {:.0} ms, clock {:.0} MHz, {}, processor {:.0}% busy",
                    median(&of(&part, "ms")),
                    median(&of(&part, "card_mhz")),
                    counts.join(", "),
                    median(&of(&part, "cpu"))
                )
                .unwrap();
            }
        }
        out
    }
}
