//! Opens the engine, and says what is missing if that fails.

use crate::end::{Code, Result, Stop};
use crate::files::{List, State};
use crate::folders::{Folders, shown, without_names};
use crate::made;
use live::real::Murmur;
use nano::engine::Engine;
use nano::gpu::{Card, Gpu};
use std::path::Path;

/// The oldest generation of cards whose processor has what the kernels use (products of numbers
/// with 16 bits, bfloat16): sm_80, NVIDIA's Ampere.
pub const OLDEST: i32 = 80;
/// The kernels are compiled by NVRTC 12, whose code drivers for CUDA 12 and newer load.
pub const DRIVER: i32 = 12_000;
/// Bytes of the card's memory that must be free.
pub const ROOM: usize = 1_300 << 20;

const CARDS: &str = "Murmur needs an NVIDIA card of the RTX 30 series or newer";

/// Whether this computer has a card for Murmur.
pub fn card() -> Result<Card> {
    let card = Card::look().map_err(|e| {
        let next = "if this computer has such a card, install the newest driver from \
            https://www.nvidia.com/drivers and restart it";
        Stop::new(Code::Card, format!("{e}. {CARDS} and NVIDIA's driver"), next)
    })?;
    suits(&card).map(|()| card)
}

pub fn suits(card: &Card) -> Result<()> {
    if card.sm < OLDEST {
        let what = format!("the {} is too old. {CARDS}", card.name);
        return Err(Stop::new(Code::Card, what, "use a computer with such a card"));
    }
    if card.driver < DRIVER {
        return Err(Stop::new(
            Code::Card,
            "the driver of the NVIDIA card is too old",
            "install the newest driver from https://www.nvidia.com/drivers",
        ));
    }
    Ok(())
}

/// What to do about a file that is missing or damaged.
fn remedy(own: bool, variable: &str) -> String {
    if own {
        return "murmur setup".into();
    }
    format!("correct the variable {variable}, or remove it and run `murmur setup`")
}

/// Whether the model seems to be there. Does not read all of it: `doctor` and `setup` do.
pub fn model(folders: &Folders, list: &List) -> Result<()> {
    let place = &folders.model;
    for file in &list.model {
        // A lost licence stops no work. A folder that the person chose may have another model of
        // the same kind
        let needed = !file.name.ends_with(".txt");
        let (state, own) = (file.glance(&place.at), place.own);
        let gone = state == State::Missing && (own || !is_extra(&file.name));
        if needed && (gone || (own && state == State::Wrong)) {
            let how = if gone { "is missing" } else { "is damaged" };
            let what = format!("the speech model {how}: {}", shown(&place.at.join(&file.name)));
            return Err(Stop::new(Code::Files, what, remedy(own, "MURMUR_MODEL")));
        }
    }
    Ok(())
}

/// The engine works without it, only slower.
fn is_extra(name: &str) -> bool {
    name == nano::model::GUESS_FILE
}

/// The engine with everything that it needs.
pub fn engine(folders: &Folders, list: &List) -> Result<Engine> {
    card()?;
    model(folders, list)?;
    made::ready_for_kernels(&folders.home, &folders.kernels)?;
    let of_card = |e: nano::gpu::Error| {
        Stop::new(
            Code::Card,
            format!("the graphics card does not work: {}", without_names(&e.0)),
            "murmur doctor",
        )
    };
    let gpu = Gpu::open().map_err(of_card)?;
    let files = folders.engine();
    let kernels = Engine::kernels(&gpu, &files).map_err(|e| {
        let what = format!("the card cannot be prepared: {}", without_names(&e.0));
        Stop::new(Code::Files, what, remedy(folders.compiler.own, "MURMUR_NVRTC"))
    })?;
    let room = gpu.room().unwrap_or(usize::MAX);
    Engine::with(gpu, kernels, &files).map_err(|e| {
        if e.0.contains("getting memory") || e.0.contains("shared memory") {
            let what = format!(
                "the graphics card has only {} MB of free memory, and Murmur needs {}",
                room >> 20,
                ROOM >> 20
            );
            return Stop::new(Code::Card, what, "close other programs that use the card");
        }
        let what = format!("the speech model cannot be used: {}", without_names(&e.0));
        Stop::new(Code::Files, what, remedy(folders.model.own, "MURMUR_MODEL"))
    })
}

/// The engine with its words.
pub fn murmur(
    folders: &Folders,
    list: &List,
    names: &[(String, Vec<String>)],
    keep_common: bool,
) -> Result<Murmur> {
    let engine = engine(folders, list)?;
    let model: &Path = &folders.model.at;
    Murmur::with(engine, model, names, keep_common).map_err(|e| {
        let what = format!("the speech model cannot be used: {}", without_names(&e));
        Stop::new(Code::Files, what, remedy(folders.model.own, "MURMUR_MODEL"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Place;
    use crate::made::tests::folder;

    #[test]
    fn old_cards_and_drivers_are_refused() {
        let card = |sm, driver| Card { name: "Card".into(), memory: 8 << 30, sm, driver };
        for (sm, driver, right) in [
            (86, 12_000, true),
            (120, 13_040, true),
            (80, 12_090, true),
            (75, 13_000, false),
            (89, 11_080, false),
        ] {
            let got = suits(&card(sm, driver));
            assert_eq!(got.is_ok(), right, "{sm} {driver}");
            assert!(got.is_ok_and(|()| true) || !right);
        }
    }

    #[test]
    fn a_model_that_is_missing_or_damaged() {
        let home = folder("model");
        let place = |name: &str, own| Place { at: home.join(name), own };
        let mut folders = Folders {
            home: home.to_path_buf(),
            model: place("model", true),
            compiler: place("compiler", true),
            kernels: place("kernels", true),
        };
        let mut list = List::own();
        list.model.iter_mut().for_each(|f| f.size = 3);
        let stop = model(&folders, &list).unwrap_err();
        assert_eq!((stop.code, &*stop.next), (Code::Files, "murmur setup"));
        std::fs::create_dir(&folders.model.at).unwrap();
        for file in &list.model {
            assert!(file.name.ends_with(".txt") || model(&folders, &list).is_err());
            std::fs::write(folders.model.at.join(&file.name), "abc").unwrap();
        }
        assert!(model(&folders, &list).is_ok());
        std::fs::write(folders.model.at.join("tokenizer.json"), "ab").unwrap();
        assert!(model(&folders, &list).unwrap_err().what.contains("damaged"));
        // somebody's own model may be another one
        folders.model.own = false;
        std::fs::remove_file(folders.model.at.join("NOTICE.txt")).unwrap();
        std::fs::remove_file(folders.model.at.join("guess.safetensors")).unwrap();
        assert!(model(&folders, &list).is_ok());
        std::fs::remove_file(folders.model.at.join("tokenizer.json")).unwrap();
        assert!(model(&folders, &list).unwrap_err().next.contains("MURMUR_MODEL"));
    }
}
