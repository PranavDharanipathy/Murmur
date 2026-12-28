//! Whole sessions with invented speech and invented engines, through the real program.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SAID: [[&str; 2]; 6] = [
    ["I met Niamh.", "The road was closed."],
    ["We had coffee.", "It rained all day."],
    ["Please begin.", "The first prize."],
    ["Good morning.", "See you again."],
    ["A long walk.", "Turn left here."],
    ["The fire is out.", "That is all."],
];

/// A folder with a set, name lists, Whisper's vocabulary and two engines.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let folder = std::env::temp_dir().join(format!("bench-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("sets/x")).unwrap();
        let place = Place(folder);
        // every phrase is a tenth of a second and starts with its number
        let (mut audio, mut recordings) = (vec![], vec![]);
        for (r, texts) in SAID.iter().enumerate() {
            recordings.push(json!({
                "id": format!("r{r}"), "start": audio.len(), "samples": 4800,
                "text": texts.join(" "), "phrases": [[0, 1600], [3200, 4800]],
            }));
            for k in 0..2 {
                let mut phrase = vec![0f32; if k == 0 { 3200 } else { 1600 }];
                phrase[0] = (2 * r + k) as f32;
                audio.extend(phrase);
            }
        }
        let bytes: Vec<u8> = audio.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(place.file("sets/x/audio.bin"), bytes).unwrap();
        place.json("sets/x/set.json", json!({"set": "x", "recordings": recordings}));
        let names = json!({"decoys": ["Kasplo", "Quillbrix"], "said": {"Niamh": "neev"}});
        place.json("names.json", names);
        place.json("rare_words.json", json!({"x": "niamh"}));
        let words = SAID.concat().join(" ").to_lowercase().replace('.', "");
        let mut vocabulary = json!({});
        for word in words.split(' ').filter(|w| *w != "coffee") {
            vocabulary[format!("Ġ{word}")] = json!(1);
        }
        place.json("whisper.json", json!({"model": {"vocab": vocabulary}}));
        place.engine(
            "slow",
            json!({"ms": 40, "slow": {"3": 80}, "retry_at": 2}),
            &[(0, "I met Neve.")],
        );
        place.engine("quick", json!({"ms": 2}), &[]);
        place
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn json(&self, name: &str, value: Value) {
        std::fs::write(self.file(name), value.to_string()).unwrap();
    }

    /// An engine that writes the right texts, apart from the `wrong` ones.
    fn engine(&self, name: &str, mut about: Value, wrong: &[(usize, &str)]) {
        let mut texts: Vec<&str> = SAID.concat();
        for &(i, text) in wrong {
            texts[i] = text;
        }
        about["texts"] = json!(texts);
        self.json(&format!("{name}.json"), about);
    }

    fn config(&self, engine: &str, options: &str) -> String {
        let model = self.file(&format!("{engine}.json"));
        format!("{engine}=clips fake {} cpu float32 1 {options}", model.display())
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut bench = Command::new(env!("CARGO_BIN_EXE_bench"));
        bench.args(args).arg("--no-card");
        for (option, file) in [("--sets", "sets"), ("--lists", ""), ("--whisper", "whisper.json")] {
            bench.arg(option).arg(self.file(file));
        }
        bench.current_dir(&self.0).output().unwrap()
    }

    fn good(&self, args: &[&str]) -> String {
        let out = self.run(args);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {error}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn lines(&self, name: &str) -> Vec<Value> {
        bench::util::read_lines(&self.file(name)).unwrap()
    }

    /// The same results, as if the invented engines were the real ones.
    fn in_disguise(&self, from: &str, to: &str) {
        let mut out = String::new();
        for mut line in self.lines(from) {
            for c in line["contestants"].as_array_mut().into_iter().flatten() {
                let text = c["config"].as_str().unwrap();
                let options = text.rsplit(' ').next().unwrap();
                let engine = if text.contains("slow.json") {
                    "fw m cuda float16"
                } else {
                    "murmur-rust m cuda bfloat16"
                };
                c["config"] = json!(format!("clips {engine} 1 {options}"));
            }
            out += &format!("{line}\n");
        }
        std::fs::write(self.file(to), out).unwrap();
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn has(text: &str, part: &str) {
    assert!(text.contains(part), "'{part}' is missing in:\n{text}");
}

#[test]
fn times_and_scores_two_engines() {
    let place = Place::new("two");
    let (slow, quick) = (place.config("slow", "names=1"), place.config("quick", "names=1"));
    let args =
        ["run", "x", "--engine", &slow, "--engine", &quick, "--repeats", "2", "--out", "out"];
    let shown = place.good(&[&args[..], &["--warm", "3"]].concat());
    has(&shown, "12 phrases from 6 recordings: 0.0 min of speech");

    let lines = place.lines("out");
    let events = |event: &str| lines.iter().filter(|l| l["event"] == event).count();
    assert_eq!((events("session"), events("phrase"), events("end")), (1, 2 * 2 * 12, 1));
    let phrases: Vec<&Value> = lines.iter().filter(|l| l["event"] == "phrase").collect();
    let first = |engine| phrases.chunks(2).filter(|p| p[0]["name"] == engine).count();
    assert_eq!((first("slow"), first("quick")), (12, 12)); // they take turns
    for line in &phrases {
        assert!(line["at"].as_str().unwrap().ends_with("+00:00") && line["cpu"].is_number());
        assert!(line["trip_ms"].as_f64() > line["ms"].as_f64());
    }
    let engine = &lines[0]["contestants"][0];
    assert_eq!((&engine["names"], &engine["said"]), (&json!(3), &json!(0)));
    assert_eq!((&lines[0]["warm"], &lines.last().unwrap()["complete"]), (&json!(6), &json!(true)));

    place.in_disguise("out", "real");
    let report = place.good(&["report", "real"]);
    has(&report, "### quick against slow, equal input: both have the same list of 3 names");
    has(&report, "| Typical phrase | 4");
    has(&report, "| Slowest 5 percent begin at | ");
    has(&report, "| Worst phrase (middle run) | 8");
    has(&report, "2.70% (1 of 37) | 0.00% (0 of 37) | -2.70 points (");
    has(&report, "| Names right | 0 of 1, 0 false | 1 of 1, 0 false |");
    has(&report, "| 1/1 | 0 |"); // rare words, tried again
    has(&report, "slow: 2 calls were tried again at a higher temperature, 2 times in all");
    has(&report, "The names lists were built from the reference texts");
    has(&report, "the phrases alone");
    assert!(!report.contains("CUT") && !report.contains("MISSING"));

    let changes = place.good(&["changes", "out", "slow", "quick", "--show"]);
    has(&changes, "quick changed 1 of 12 phrases of slow, 1 words. Spoken words: 1 fixed, 0 newly");
    has(&changes, "I met Neve.\n     -> I met Niamh.");
    has(&place.good(&["clock", "out"]), "the card was not watched");

    // The same as CSV: a line for each phrase and run, a column for each engine, and no words
    let csv = place.good(&["csv", "real"]);
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!((rows.len(), rows[0]), (1 + 2 * 12, "set,phrase,run,slow_ms,quick_ms"));
    assert!(!csv.contains("Niamh") && !csv.contains("coffee"));
    // every time is the one that was measured for this phrase, run and engine
    let mut expected = vec![];
    for phrase in 0..12 {
        for run in 0..2 {
            let ms = |engine: &str| {
                let is_it = |l: &&&Value| {
                    l["name"] == engine
                        && l["run"] == run
                        && l["recording"] == format!("r{}", phrase / 2)
                        && l["phrase"] == phrase % 2
                };
                let found: Vec<_> = phrases.iter().filter(is_it).collect();
                assert_eq!(found.len(), 1, "{engine} {phrase} {run}");
                found[0]["ms"].as_f64().unwrap()
            };
            expected.push(format!("x,{phrase},{run},{:.2},{:.2}", ms("slow"), ms("quick")));
        }
    }
    assert_eq!(rows[1..], expected);
}

/// Several sets in one file make one table with one heading.
#[test]
fn a_csv_of_several_sessions_is_one_table() {
    let place = Place::new("csv");
    let (slow, quick) = (place.config("slow", "-"), place.config("quick", "-"));
    let both = ["run", "x", "x", "--engine", &slow, "--engine", &quick, "--repeats", "1"];
    place.good(&[&both[..], &["--out", "two"]].concat());
    let csv = place.good(&["csv", "two"]);
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!((rows.len(), rows[0]), (1 + 2 * 12, "set,phrase,run,slow_ms,quick_ms"));
    assert!(rows[1..].iter().all(|r| r.starts_with("x,")), "{csv}");

    // other engines would need other columns
    place.good(&["run", "x", "--engine", &quick, "--repeats", "1", "--out", "one"]);
    let mixed = ["two", "one"].map(|f| std::fs::read_to_string(place.file(f)).unwrap()).concat();
    std::fs::write(place.file("mixed"), mixed).unwrap();
    let out = place.run(&["csv", "mixed"]);
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && error.contains("the engines change"), "{error}");
}

/// A faster-whisper that does not start is shown, also with a list of names.
#[test]
fn a_missing_baseline_is_shown() {
    let place = Place::new("base");
    place.engine("slow", json!({"error_at": 0}), &[]);
    let (slow, quick) = (place.config("slow", "names=1"), place.config("quick", "names=1"));
    let args = ["run", "x", "--engine", &slow, "--engine", &quick, "--repeats", "1"];
    place.good(&[&args[..], &["--out", "out"]].concat());
    place.in_disguise("out", "real");
    let report = place.good(&["report", "real"]);
    has(&report, "### quick against slow, equal input");
    has(&report, "| Typical phrase | - |");
    has(&report, "| slow | failed: nothing understood |");
    assert!(place.good(&["csv", "real"]).lines().nth(1).unwrap().starts_with("x,0,0,,"));
}

/// Three configurations share a process. The second one ends it, and the third starts it again
/// without the first one's names: the first must not go on as if it had them.
#[test]
fn a_lost_list_is_an_error() {
    let place = Place::new("lost");
    place.engine("ends", json!({"end_at": 5, "end_in": "b"}), &[]);
    let config = place.config("ends", "names=1");
    let config = config.split_once('=').unwrap().1;
    let [a, b, c] = ["a", "b", "c"].map(|name| format!("{name}={config}"));
    place.good(&[
        "run",
        "x",
        "--engine",
        &a,
        "--engine",
        &b,
        "--engine",
        &c,
        "--warm",
        "3",
        "--repeats",
        "1",
        "--out",
        "out",
    ]);
    let lines = place.lines("out");
    let error = |name: &str| {
        let line = lines.iter().find(|l| l["event"] == "error" && l["name"] == name);
        line.map(|l| l["error"].as_str().unwrap().to_string())
    };
    has(&error("b").unwrap(), "the engine ended");
    has(&error("a").unwrap(), "never given");
    assert_eq!(error("c"), None);
}

#[test]
fn unequal_input_and_a_cut_list_are_told() {
    let place = Place::new("cut");
    let slow = place.config("slow", "names=1,extra=2");
    let quick = place.config("quick", "names=1,extra=2,said=1");
    place.good(&[
        "run",
        "x",
        "--engine",
        &slow,
        "--engine",
        &quick,
        "--repeats",
        "1",
        "--out",
        "out",
    ]);
    place.in_disguise("out", "real");
    let report = place.good(&["report", "real"]);
    has(&report, "both have the same list of 5 names, but only Murmur has pronunciations, for 1");
    has(&report, "slow: its list was CUT at its prompt limit, 300 of 500 tokens and 3 of 5 names");
}

#[test]
fn failures_are_shown_and_never_pass() {
    let place = Place::new("fail");
    place.engine("ends", json!({"end_at": 5}), &[]);
    place.engine("errs", json!({"error_at": 5}), &[]);
    let [slow, ends, errs, none] =
        ["slow", "ends", "errs", "none"].map(|engine| place.config(engine, "-"));
    let mut args = vec!["run", "x", "--repeats", "1", "--warm", "1", "--out", "out"];
    for engine in [&slow, &ends, &errs, &none] {
        args.extend(["--engine", engine]);
    }
    let shown = place.good(&args);
    has(&shown, "| none | failed:");
    has(&shown, "errs: 1 timings are MISSING");
    has(&shown, "ends: 7 timings are MISSING");
    let lines = place.lines("out");
    let error = |name: &str| {
        let line = lines.iter().find(|l| l["name"] == name && l["error"].is_string());
        line.unwrap()["error"].as_str().unwrap().to_string()
    };
    assert_eq!(error("errs"), "nothing understood");
    assert_eq!(error("ends"), "the engine ended: RuntimeError: out of memory");
    // the others were still measured
    let done = |name: &str| lines.iter().filter(|l| l["name"] == name && l["ms"].is_f64()).count();
    assert_eq!((done("slow"), done("errs"), done("ends")), (12, 11, 5));

    place.in_disguise("out", "real");
    let report = place.good(&["report", "real"]);
    let table = report.split("### errs against slow").nth(1).unwrap();
    has(table, "| not measured |");
    has(table, "No 95% range: timings are missing.");
    assert!(!table.split("### ").next().unwrap().contains("x |"));
}

#[test]
fn load_programs_end_by_themselves() {
    let place = Place::new("burn");
    let began = std::time::Instant::now();
    let mut burn = Command::new(env!("CARGO_BIN_EXE_bench"));
    assert!(burn.args(["burn", "0.2"]).current_dir(&place.0).status().unwrap().success());
    assert!(began.elapsed().as_secs_f64() > 0.2);
}

#[test]
fn a_load_that_ended_early_is_told() {
    let place = Place::new("load");
    let slow = place.config("slow", "-");
    place.good(&[
        "run",
        "x",
        "--engine",
        &slow,
        "--recordings",
        "2",
        "--pause",
        "real",
        "--out",
        "out",
    ]);
    has(&place.good(&["report", "out"]), "4 phrases from 2 recordings");
    let line = "{\"event\": \"load\", \"lasted\": false}\n";
    let text = std::fs::read_to_string(place.file("out")).unwrap() + line;
    std::fs::write(place.file("out"), text).unwrap();
    let report = place.good(&["report", "out"]);
    has(&report, "The load ended EARLY");
    has(&report, "pause before each phrase: as in the recordings");
}

#[test]
fn wrong_use_is_refused() {
    let place = Place::new("wrong");
    let slow = place.config("slow", "-");
    for (args, why) in [
        (vec!["dance"], "usage"),
        (vec!["run"], "name at least one set"),
        (vec!["run", "y", "--engine", &slow], "set.json"),
        (vec!["run", "x", "--names", "some"], "none, equal or full"),
        (vec!["run", "x", "--engine", &slow, "--repeats", "0"], "at least 1"),
        (vec!["run", "x", "--speed", "9"], "unknown option --speed"),
        (vec!["run", "x", "--engine", &slow, "--engine", &slow], "same name"),
        (vec!["report", "nothing"], "nothing"),
    ] {
        let args: Vec<&str> = [&args[..], &["--out", "out"]].concat();
        let out = place.run(&args);
        assert!(!out.status.success());
        has(&String::from_utf8_lossy(&out.stderr), why);
    }
    assert!(Path::new(&place.file("sets")).exists());
}
