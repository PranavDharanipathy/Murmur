//! Checks everything that Murmur needs. Downloads nothing and leaves the microphone alone. Its lines
//! may be put into a bug report: no names of people are in them.

use crate::cut::Rules;
use crate::end::{Code, Result, SCHEMA, Stop};
use crate::files::{List, State};
use crate::folders::{Folders, shown, without_names};
use crate::transcribe::{self, Segment};
use crate::{open, say, system};
use nano::gpu::Gpu;
use serde_json::json;
use std::time::Instant;
use words::errors::WordErrors;
use words::normalizer::normalize;

/// 11 s from President Kennedy's inaugural address of 1961: public domain, see
/// THIRD_PARTY_NOTICES.md.
pub const RECORDING: &[u8] = include_bytes!("../data/check.wav");
const SAID: &str = "And so, my fellow Americans, ask not what your country can do for you, ask what \
    you can do for your country.";

/// Words that may differ on another card. This sentence has 22.
const MOST_WRONG: usize = 1;

struct Report {
    json: bool,
    first: Option<Stop>,
}

impl Report {
    fn check(&mut self, name: &str, found: Result<String>) -> bool {
        let (ok, value, next) = match &found {
            Ok(value) => (true, without_names(value), None),
            Err(stop) => (false, without_names(&stop.what), Some(without_names(&stop.next))),
        };
        if self.json {
            let line = json!({
                "schema": SCHEMA, "type": "check", "name": name, "ok": ok, "value": value,
                "next": next,
            });
            say::out(say::json(&line));
        } else {
            say::out(format!("{} {name:<12} {value}", if ok { "ok    " } else { "WRONG " }));
            if let Some(next) = next {
                say::out(format!("{:<19} next: {next}", ""));
            }
        }
        if let Err(stop) = found {
            self.first.get_or_insert(stop);
        }
        ok
    }
}

fn windows() -> Result<String> {
    match system::version() {
        Some((major, _, build)) if major >= 10 => {
            let name = if build >= 22_000 { "Windows 11" } else { "Windows 10" };
            Ok(format!("{name}, build {build}"))
        }
        _ => Err(Stop::new(
            Code::Unexpected,
            "this system is not supported. Murmur is made for Windows 10 and 11",
            "use a computer with Windows 11",
        )),
    }
}

fn model(folders: &Folders, list: &List) -> Result<String> {
    open::model(folders, list)?;
    let place = &folders.model;
    let mut right = true;
    for file in &list.model {
        if file.check(&place.at)? != State::Right {
            right = false;
            if place.own {
                let what = format!("{} is missing or damaged", shown(&place.at.join(&file.name)));
                return Err(Stop::new(Code::Files, what, "murmur setup"));
            }
        }
    }
    let kind = if right { "all files are correct" } else { "not the model of this version" };
    Ok(format!("{kind}, in {}", shown(&place.at)))
}

fn compiler(folders: &Folders, list: &List) -> Result<String> {
    let place = &folders.compiler;
    if place.own {
        for file in &list.compiler {
            let how = match file.file.check(&place.at)? {
                State::Right => continue,
                State::Missing => "is missing",
                State::Wrong => "is damaged",
            };
            let what =
                format!("NVIDIA's compiler {how}: {}", shown(&place.at.join(&file.file.name)));
            return Err(Stop::new(Code::Files, what, "murmur setup"));
        }
        return Ok("NVRTC 12.9, all files are correct".into());
    }
    let is_one = |name: &str| name.starts_with("nvrtc64_") && name.ends_with(".dll");
    let mut names = std::fs::read_dir(&place.at).into_iter().flatten().flatten();
    if names.any(|e| e.file_name().to_str().is_some_and(is_one)) {
        return Ok(format!("your own, in {}", shown(&place.at)));
    }
    let what = format!("there is no nvrtc64_*.dll in {}", shown(&place.at));
    let next = "correct the variable MURMUR_NVRTC, or remove it and run `murmur setup`";
    Err(Stop::new(Code::Files, what, next))
}

/// Free memory, asked on the way to opening the card.
fn memory() -> Result<String> {
    let wrong = |e: nano::gpu::Error| {
        Stop::new(Code::Card, format!("the card does not work: {e}"), "restart the computer")
    };
    let room = Gpu::open().and_then(|g| g.room()).map_err(wrong)?;
    if room < open::ROOM {
        let what = format!("{} MB free, Murmur needs {}", room >> 20, open::ROOM >> 20);
        return Err(Stop::new(Code::Card, what, "close other programs that use the card"));
    }
    Ok(format!("{} MB free, Murmur needs {}", room >> 20, open::ROOM >> 20))
}

/// Writes the recording, and compares its words. Returns what happened.
pub fn writes_right(folders: &Folders) -> Result<String> {
    let began = Instant::now();
    let mut murmur = open::murmur(folders, &List::own(), &[], false)?;
    let loaded = began.elapsed();
    // through a file, like any other
    let name = format!("murmur-check-{}.wav", std::process::id());
    let path = std::env::temp_dir().join(name);
    let file = system::Unfinished { path: path.clone(), worth: false, json: false };
    system::unfinished(Some(file)); // Ctrl-C deletes it too
    let write = std::fs::write(&path, RECORDING);
    write.map_err(|e| crate::end::of_file("writing", &path, &e))?;
    let mut segments: Vec<Segment> = vec![];
    let began = Instant::now();
    let done =
        transcribe::transcribe(&path, &Rules::default(), &mut |s| murmur.phrase(s), &mut |s| {
            segments.push(s);
            Ok(())
        });
    let took = began.elapsed();
    let _ = std::fs::remove_file(&path);
    system::unfinished(None);
    done?;
    let text = segments.iter().map(|s| &*s.text).collect::<Vec<_>>().join(" ");
    let wrong = differs(&text);
    if wrong > MOST_WRONG {
        let what = format!("{wrong} words of the built-in recording were wrong: {text}");
        let next = "please report it, with this output: https://github.com/PranavDharanipathy/Murmur/issues";
        return Err(Stop::new(Code::Unexpected, what, next));
    }
    Ok(format!(
        "transcribed 11 s of speech in {} ms, after loading for {:.1} s",
        took.as_millis(),
        loaded.as_secs_f64()
    ))
}

/// Wrong words, whatever their marks and capitals.
fn differs(text: &str) -> usize {
    let (said, text) = (normalize(SAID), normalize(text));
    WordErrors::of([(&said[..], &text[..])]).total()
}

/// Prints its report, and returns the exit code.
pub fn run(json: bool) -> Result<u8> {
    let (folders, list) = (Folders::find()?, List::own());
    let mut report = Report { json, first: None };
    let version = env!("CARGO_PKG_VERSION");
    report.check("murmur", Ok(version.into()));
    report.check("windows", windows());
    let card = open::card();
    let about = card.as_ref().map(|c| {
        let driver = system::driver().unwrap_or_else(|| "unknown".into());
        let (major, minor) = (c.driver / 1000, c.driver % 1000 / 10);
        format!(
            "{}, {} MB, sm_{}, driver {driver} (CUDA {major}.{minor})",
            c.name,
            c.memory >> 20,
            c.sm
        )
    });
    let mut able = report.check("card", about.map_err(Clone::clone));
    if able {
        able &= report.check("card memory", memory());
    }
    able &= report.check("model", model(&folders, &list));
    // without it the engine still works as long as its kernels are kept
    report.check("compiler", compiler(&folders, &list));
    let writes = able && report.check("test", writes_right(&folders));
    let code = report.first.as_ref().map_or(0, |s| s.code as u8);
    if json {
        let line = json!({"schema": SCHEMA, "type": "result", "ok": code == 0, "code": code});
        say::out(say::json(&line));
    } else {
        let all = match (code, writes) {
            (0, _) => "Murmur works.",
            (_, true) => "Murmur works, but there is a problem (see above).",
            _ => "Murmur is not working yet.",
        };
        say::out(all);
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_count() {
        assert_eq!(differs(SAID), 0);
        let other = "and so my fellow americans ask not what your country can do for you. Ask what \
            you can do for your country";
        assert_eq!(differs(other), 0);
        assert!(differs("And so my fellow Americans.") > MOST_WRONG);
        assert!(differs("") > MOST_WRONG);
    }
}
