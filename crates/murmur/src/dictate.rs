//! Live dictation, as in crates/live, with Murmur's folders and exit codes.

use crate::end::{Code, Result, Stop};
use crate::files::List;
use crate::folders::Folders;
use crate::open;
use crate::transcribe::names;
use live::dictate::{Args, Trouble, check, dictate};
use live::run::Open;
use live::work::Engine;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub fn run(options: Vec<String>) -> Result<()> {
    let wrong = |e: String| Stop::arguments(e, "dictate");
    let args = Args::read(options.into_iter()).map_err(wrong)?;
    if let Some(plain) = args.plain.first() {
        return Err(wrong(format!("dictate does not take the argument {plain}")));
    }
    let (names, keep_common) =
        (names(args.get("--names").map(Path::new))?, args.keep_common().map_err(wrong)?);
    let of = |trouble, why: Option<Stop>| match trouble {
        Trouble::Use(e) => wrong(e),
        Trouble::Engine(e) => why.unwrap_or_else(|| Stop::odd(e)),
        Trouble::Microphone(e) => {
            let next =
                "check Windows' settings: System, Sound, Input, and Privacy & security, Microphone";
            Stop::new(Code::Microphone, e, next)
        }
    };
    check(&args).map_err(|t| of(t, None))?;
    let (folders, list) = (Folders::find()?, List::own());
    open::card()?;
    open::model(&folders, &list)?;
    // The engine opens on its own thread, which can only tell a text. The rest is kept here
    let why: Arc<Mutex<Option<Stop>>> = Arc::default();
    let keep = why.clone();
    let open: Open = Box::new(move || {
        let opened = open::murmur(&folders, &list, &names, keep_common);
        let mut murmur = opened.map_err(|stop| {
            let text = stop.what.clone();
            if let Ok(mut keep) = keep.lock() {
                *keep = Some(stop);
            }
            text
        })?;
        murmur.warm()?;
        Ok(Box::new(murmur) as Box<dyn Engine>)
    });
    let done = dictate(&args, open);
    done.map_err(|t| of(t, why.lock().ok().and_then(|mut w| w.take())))
}
