//! The tokenizer against answers of the original one, in `tokenizer_cases.json` or in the file
//! that NANO_TOKENIZER_CASES names.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use nano::tokenizer::Tokenizer;
use serde_json::{Value, json};

fn model_file() -> Option<PathBuf> {
    let beside = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../models/nano");
    let model = std::env::var_os("MURMUR_MODEL").map_or(beside, PathBuf::from);
    let path = model.join("tokenizer.json");
    if path.exists() {
        return Some(path);
    }
    // Past the captured output, so that it is seen
    let _ = writeln!(
        std::io::stderr(),
        "\nskipped: no tokenizer.json in ../models/nano or MURMUR_MODEL"
    );
    None
}

fn cases() -> Value {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tokenizer_cases.json");
    let path = std::env::var_os("NANO_TOKENIZER_CASES").map_or(own, PathBuf::from);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn ids(value: &Value) -> Vec<u32> {
    value.as_array().unwrap().iter().map(|id| id.as_u64().unwrap() as u32).collect()
}

/// Checks every case and shows the first few that differ.
fn compare(kind: &str, cases: &Value, differs: impl Fn(&Value) -> Option<String>) {
    let cases = cases[kind].as_array().unwrap();
    let wrong: Vec<_> = cases.iter().filter_map(differs).collect();
    println!("{kind}: {} cases, {} differ", cases.len(), wrong.len());
    assert!(!cases.is_empty() && wrong.is_empty(), "{}", wrong[..wrong.len().min(10)].join("\n"));
}

#[test]
fn same_as_the_original() {
    let Some(path) = model_file() else { return };
    let tokenizer = Tokenizer::load(&path).unwrap();
    let cases = cases();
    compare("encode", &cases, |case| {
        let (text, want) = (case[0].as_str().unwrap(), ids(&case[1]));
        let got = tokenizer.encode(text);
        (got != want).then(|| format!("{text:?}: {got:?}, not {want:?}"))
    });
    compare("decode", &cases, |case| {
        let list = ids(&case[0]);
        let got = json!([tokenizer.decode(&list, false), tokenizer.decode(&list, true)]);
        let same = got[0] == case[1] && got[1] == case[2];
        (!same).then(|| format!("{list:?}: {got}, not {} {}", case[1], case[2]))
    });
    compare("special", &cases, |case| {
        let got = tokenizer.special(case[0].as_str().unwrap());
        (json!(got) != case[1]).then(|| format!("{case}: {got:?}"))
    });
}

#[test]
fn words_and_special_tokens() {
    let Some(path) = model_file() else { return };
    let tokenizer = Tokenizer::load(&path).unwrap();
    // The space before the word and the one the tokenizer adds stay two pieces.
    assert_eq!(tokenizer.encode("the").len(), 1);
    assert_eq!(tokenizer.encode(" the").len(), 2);
    assert!(!tokenizer.is_one_piece("the"));
    assert!(tokenizer.encode("lighthousekeeping").len() > 1);
    assert_eq!(tokenizer.special("the"), None);
    assert_eq!(tokenizer.special("<|nothing|>"), None);
}

/// A made-up tokenizer, so that the main paths are tested without the model.
fn tiny() -> Value {
    let mut vocab = json!({"<unk>": 0, "<|en|>": 1, "▁": 2, "a": 3, "b": 4, "ab": 5, "▁ab": 6});
    for byte in 0..256 {
        vocab[format!("<0x{byte:02X}>")] = json!(7 + byte);
    }
    let added = |id, content| {
        json!({"id": id, "content": content, "single_word": false, "lstrip": false,
            "rstrip": false, "normalized": false, "special": true})
    };
    json!({
        "added_tokens": [added(0, "<unk>"), added(1, "<|en|>")],
        "normalizer": {"type": "Sequence", "normalizers": [
            {"type": "Precompiled", "precompiled_charsmap": "BAAAAAAAAAA="},
            {"type": "Prepend", "prepend": "▁"},
            {"type": "Replace", "pattern": {"String": " "}, "content": "▁"},
        ]},
        "pre_tokenizer": null,
        "decoder": {"type": "Sequence", "decoders": [
            {"type": "Replace", "pattern": {"String": "▁"}, "content": " "},
            {"type": "ByteFallback"},
            {"type": "Fuse"},
            {"type": "Strip", "content": " ", "start": 1, "stop": 0},
        ]},
        "model": {"type": "BPE", "byte_fallback": true, "vocab": vocab,
            "merges": [["a", "b"], ["▁", "ab"]]},
    })
}

#[test]
fn tiny_model() {
    let tokenizer = Tokenizer::from_json(tiny().to_string().as_bytes()).unwrap();
    let bytes = |text: &str| text.bytes().map(|b| 7 + b as u32).collect::<Vec<_>>();
    assert!(tokenizer.encode("").is_empty());
    assert_eq!(tokenizer.encode("ab"), [6]);
    assert_eq!(tokenizer.encode(" ab"), [2, 6]);
    assert_eq!(tokenizer.encode("<|en|>ab<|en"), [vec![1, 6], bytes("<|en")].concat());
    assert_eq!(tokenizer.encode("é"), [vec![2], bytes("é")].concat());
    assert_eq!(tokenizer.decode(&[vec![1, 6], bytes("é"), vec![6]].concat(), true), "abé ab");
    assert_eq!(tokenizer.decode(&[1, 6, 9999], false), "<|en|> ab");
    assert_eq!(tokenizer.decode(&[7 + 0xc3, 7 + 65, 3], false), "\u{fffd}\u{fffd}a");
}

#[test]
fn refuses_what_it_does_not_know() {
    let fails = |change: fn(&mut Value)| {
        let mut file = tiny();
        change(&mut file);
        Tokenizer::from_json(file.to_string().as_bytes()).is_err()
    };
    assert!(!fails(|_| ()));
    assert!(fails(|file| file["model"]["type"] = json!("Unigram")));
    assert!(fails(|file| file["pre_tokenizer"] = json!({"type": "Whitespace"})));
    assert!(fails(|file| file["decoder"]["decoders"][3]["start"] = json!(0)));
    assert!(fails(|file| file["added_tokens"][1]["lstrip"] = json!(true)));
    assert!(fails(|file| file["model"]["merges"][0][0] = json!("x")));
    assert!(fails(|file| file["model"]["vocab"]["ab"] = json!(9999)));
    assert!(fails(|file| file["model"]["vocab"]["ab"] = json!(3)));
    assert!(fails(|file| {
        file["added_tokens"][1]["content"] = json!("ab");
        file["added_tokens"][1]["id"] = json!(5);
    }));
    assert!(Tokenizer::from_json(b"{").is_err());
}

#[test]
#[ignore = "measures time; run it in release"]
fn speed() {
    let Some(path) = model_file() else { return };
    // Sorted times of many runs, in milliseconds.
    let time = |count: usize, work: &dyn Fn() -> usize| {
        let mut runs: Vec<f64> = (0..count)
            .map(|_| {
                let start = Instant::now();
                std::hint::black_box(work());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        runs.sort_by(f64::total_cmp);
        format!("median {:.4} ms, 95% under {:.4} ms", runs[count / 2], runs[count * 95 / 100])
    };
    let first = time(1, &|| Tokenizer::load(&path).is_ok() as usize);
    println!("load, first: {first}");
    println!("load: {}", time(20, &|| Tokenizer::load(&path).is_ok() as usize));

    let tokenizer = Tokenizer::load(&path).unwrap();
    let text = "The ferry leaves at seven, but nobody on the old bridge has ever seen it arrive.";
    let list = tokenizer.encode(text);
    println!("sentence: {} characters, {} pieces", text.len(), list.len());
    println!("encode: {}", time(5000, &|| tokenizer.encode(text).len()));
    println!("decode: {}", time(5000, &|| tokenizer.decode(&list, true).len()));
    println!("is_one_piece: {}", time(5000, &|| tokenizer.is_one_piece("bridge") as usize));
}
