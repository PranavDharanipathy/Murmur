//! The whole program in made-up repositories. All secrets are put together at run time.
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use privacy::cache::{Cache, key};
use privacy::git::{Git, parse_changes, read_objects};
use privacy::install::samples;
use privacy::rules::KINDS;

/// Made-up personal settings, without the public commit
const SETTINGS: &str = "email=quill@example.org
name=|zorblatt|quux
name=zorblatt|quux|
computer=fakebook
folder=SecretLab
accept=assigned secret|any|old/k.py
accept=my real name|1|names.txt
";

struct Repo(PathBuf, String);

impl Drop for Repo {
    fn drop(&mut self) {
        // a virus scanner may still hold something in it for a moment
        for _ in 0..40 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// What the hooks go by: 42 and nothing else
fn all_clean(output: &Output) -> bool {
    assert!(matches!(output.status.code(), Some(1 | 42)), "{:?}", output.status);
    output.status.code() == Some(42)
}

impl Repo {
    /// A main branch with one commit, and a branch `work` on top of it
    fn new() -> Repo {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("privacy-{}-{n}", std::process::id()));
        let mut repo = Repo(folder, String::new());
        fs::create_dir_all(&repo.0).unwrap();
        repo.git(&["init", "-q", "-b", "main"]);
        repo.1 = repo.commit("start", &[("readme", b"hello\n")]);
        repo.settings(SETTINGS);
        repo.git(&["checkout", "-q", "-b", "work"]);
        repo
    }

    fn settings(&self, lines: &str) {
        fs::create_dir_all(self.file("")).unwrap();
        let text = format!("public={}\n{lines}lines={}\n", self.1, lines.lines().count() + 1);
        fs::write(self.file("settings"), text).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(".git/privacy").join(name)
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.0).env("GIT_CONFIG_GLOBAL", self.0.join("none"));
        command.env("GIT_CONFIG_NOSYSTEM", "1");
        for who in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{who}_NAME"), "Some One");
            command.env(format!("GIT_{who}_EMAIL"), "one@example.com");
        }
        command
    }

    fn try_git(&self, args: &[&str]) -> Output {
        self.command("git").args(args).output().unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self.try_git(args);
        assert!(output.status.success(), "{args:?} {}", String::from_utf8_lossy(&output.stderr));
        text(&output).trim().to_string()
    }

    fn write(&self, files: &[(&str, &[u8])]) {
        for (path, content) in files {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        self.git(&["add", "-A"]);
    }

    fn commit(&self, message: &str, files: &[(&str, &[u8])]) -> String {
        self.write(files);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn run(&self, args: &[&str], input: &str) -> Output {
        let mut command = self.command(env!("CARGO_BIN_EXE_privacy"));
        command.args(args).args(["--threads", "2"]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    /// The lines with findings
    fn scan(&self) -> Vec<String> {
        let output = text(&self.run(&["scan", "main..work"], ""));
        assert!(output.starts_with("blobs/files checked"), "{output}");
        let clean = |l: &&str| l.starts_with("  ") && *l != "  CLEAN";
        output.lines().filter(clean).map(str::to_string).collect()
    }

    /// Whether the hook lets this through, and what it says
    fn push(&self, local: &str, remote_id: &str) -> (bool, String) {
        let id = self.git(&["rev-parse", local]);
        let line = format!("refs/heads/x {id} refs/heads/x {remote_id}\n");
        let output = self.run(&["pre-push", "origin", "somewhere"], &line);
        (all_clean(&output), text(&output))
    }

    fn cache(&self) -> String {
        fs::read_to_string(self.file("cache")).unwrap()
    }
}

fn zero() -> String {
    "0".repeat(40)
}

/// The number of a kind at a place
fn count(lines: &[String], kind: &str, place: &str) -> u32 {
    let start = format!("  {kind:26} ");
    let line = lines.iter().find(|l| l.starts_with(&start) && l.ends_with(&format!("  {place}")));
    line.map_or(0, |l| l[start.len()..].split_whitespace().next().unwrap().parse().unwrap())
}

/// One sample per rule, with the personal ones of SETTINGS
fn all_samples() -> Vec<(usize, String)> {
    let mut all = samples();
    all.push((0, "Quill@Example.org".into()));
    all.push((2, privacy::who::who().unwrap().users[0].clone()));
    all.push((3, "FakeBook".into()));
    all.push((4, "Zorblatt".into()));
    all.push((5, "secretlab".into()));
    all
}

#[test]
fn every_kind_is_found_everywhere() {
    let repo = Repo::new();
    let samples = all_samples();
    let mut files = Vec::new();
    for (i, (_, sample)) in samples.iter().enumerate() {
        let twice = format!("one {sample}\r\ntwo\t{sample}\n");
        let little: Vec<u8> = twice.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let big: Vec<u8> = twice.encode_utf16().flat_map(u16::to_be_bytes).collect();
        files.push((format!("{i}.marked"), [&[0xfe, 0xff], &big[..]].concat()));
        files.push((format!("{i}.bin"), [&[0xff, 0, 1, 2, 0xfe], twice.as_bytes()].concat()));
        files.push((format!("{i}.txt"), twice.into_bytes()));
        files.push((format!("{i}.le"), little));
        files.push((format!("{i}.be"), big));
    }
    let message: String =
        samples.iter().map(|(_, sample)| format!("about {sample} here\n")).collect();
    let borrowed: Vec<(&str, &[u8])> = files.iter().map(|(n, c)| (&n[..], &c[..])).collect();
    let id = repo.commit(&message, &borrowed)[..7].to_string();
    let lines = repo.scan();
    for (i, (kind, sample)) in samples.iter().enumerate() {
        let same = samples.iter().filter(|s| s.0 == *kind).count() as u32;
        let kind = KINDS[*kind];
        assert!(count(&lines, kind, &format!("commit {id} metadata")) >= same, "{kind} {sample}");
        for end in ["txt", "le", "be", "marked", "bin"] {
            assert_eq!(count(&lines, kind, &format!("{id}:{i}.{end}")), 2, "{sample} {end}");
        }
    }
    assert!(!repo.push("work", &zero()).0);
    // the second time the cache helps, and nothing is lost
    assert_eq!(repo.scan(), lines);
}

#[test]
fn file_names_authors_tags_and_refs() {
    let repo = Repo::new();
    let id = repo.commit("a", &[("Zorblatt \u{e9}/x", b"fine")]);
    let lines = repo.scan();
    assert_eq!(count(&lines, "my real name", &format!("{}: filename", &id[..7])), 1);

    let repo = Repo::new();
    let mut commit = repo.command("git");
    commit.args(["commit", "-q", "--allow-empty", "-m", "x"]).env("GIT_AUTHOR_NAME", "Zorblatt");
    assert!(commit.status().unwrap().success());
    assert_eq!(repo.scan().len(), 1);

    let repo = Repo::new();
    repo.commit("fine", &[]);
    assert!(repo.push("work", &zero()).0);
    repo.git(&["tag", "-a", "-m", "fine", "v0"]);
    repo.git(&["tag", "-a", "-m", "by zorblatt", "v1"]);
    repo.git(&["tag", "-a", "-m", "outer", "v2", "v1"]);
    assert!(repo.push("v0", &zero()).0);
    assert!(!repo.push("v1", &zero()).0);
    assert!(!repo.push("v2", &zero()).0);
    let id = repo.git(&["rev-parse", "work"]);
    let line = format!("refs/heads/work {id} refs/heads/zorblatt {}\n", zero());
    assert!(!all_clean(&repo.run(&["pre-push", "origin", "u"], &line)));
}

#[test]
fn exceptions_are_exact() {
    let repo = Repo::new();
    let once = b"a zorblatt b".as_slice();
    let secret = format!("password{}abcdefgh1 ", '=');
    repo.commit("a", &[("names.txt", once), ("old/k.py", secret.repeat(3).as_bytes())]);
    let (ok, said) = repo.push("work", &zero());
    assert!(ok, "{said}");
    for (path, content) in [
        ("names.txt", b"zorblatt zorblatt".as_slice()),
        ("x/names.txt", once),
        ("names.txt.bak", once),
        ("CLEAN", once), // the old hook let any line with this word pass
        ("new/old/k.py", secret.as_bytes()),
        ("old/k.py", once),
    ] {
        repo.git(&["checkout", "-q", "-B", "work", "main"]);
        repo.commit("a", &[(path, content)]);
        assert!(!repo.push("work", &zero()).0, "{path}");
    }
}

#[test]
fn merges_deletions_renames_and_odd_objects() {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.commit("side", &[("side.txt", b"zorblatt")]);
    repo.git(&["checkout", "-q", "work"]);
    let big = [vec![b'a'; 30_000_000], b" zorblatt".to_vec()].concat();
    repo.commit("work", &[("big", &big), ("empty", b"")]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "both", "side"]);
    let merge = repo.git(&["rev-parse", "HEAD"])[..7].to_string();
    repo.git(&["mv", "side.txt", "renamed.txt"]);
    let renamed = repo.commit("rename", &[])[..7].to_string();
    repo.git(&["rm", "-q", "big", "renamed.txt"]);
    repo.commit("gone again", &[]);
    // a submodule: its commit is not in this repository
    let entry = format!("160000,{},sub", "12".repeat(20));
    repo.git(&["update-index", "--add", "--cacheinfo", &entry]);
    repo.git(&["commit", "-q", "-m", "submodule"]);
    let lines = repo.scan();
    assert_eq!(lines.len(), 5, "{lines:?}"); // side, work, the merge against both, the rename
    assert_eq!(count(&lines, "my real name", &format!("{merge}:side.txt")), 1);
    assert_eq!(count(&lines, "my real name", &format!("{merge}:big")), 1);
    assert_eq!(count(&lines, "my real name", &format!("{renamed}:renamed.txt")), 1);
}

#[test]
fn no_setting_hides_a_submodule() {
    let repo = Repo::new();
    let entry = format!("160000,{},zorblatt", "12".repeat(20));
    repo.git(&["update-index", "--add", "--cacheinfo", &entry]);
    let ignore = "[submodule \"s\"]\n\tpath = zorblatt\n\turl = x\n\tignore = all\n";
    fs::write(repo.0.join(".gitmodules"), ignore).unwrap();
    repo.git(&["config", "diff.ignoreSubmodules", "all"]);
    assert!(!repo.run(&["staged"], "").status.success());
    let tree = repo.git(&["write-tree"]);
    let id = repo.git(&["commit-tree", "-p", "main", "-m", "x", &tree]);
    repo.git(&["update-ref", "refs/heads/work", &id]);
    let place = format!("{}: filename", &id[..7]);
    assert_eq!(count(&repo.scan(), "my real name", &place), 1);
    // and the cache did not take it for clean
    fs::remove_file(repo.0.join(".gitmodules")).unwrap();
    assert_eq!(count(&repo.scan(), "my real name", &place), 1);
}

#[test]
fn names_of_empty_folders() {
    let repo = Repo::new();
    let make = |entries: &str| {
        let mut command = repo.command("git");
        command.arg("mktree").stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child.stdin.take().unwrap().write_all(entries.as_bytes()).unwrap();
        text(&child.wait_with_output().unwrap()).trim().to_string()
    };
    let folder = |tree: &str, name: &str| format!("040000 tree {tree}\t{name}\n");
    let empty = make("");
    for (tree, times) in [
        (make(&folder(&empty, "zorblatt")), 1),
        (make(&folder(&make(&folder(&empty, "zorblatt")), "a")), 1),
        (make(&folder(&make(&folder(&empty, "a")), "zorblatt")), 1),
    ] {
        let id = repo.git(&["commit-tree", "-p", "main", "-m", "x", &tree]);
        repo.git(&["update-ref", "refs/heads/work", &id]);
        assert_eq!(count(&repo.scan(), "my real name", &format!("{}: filename", &id[..7])), times);
        assert!(!repo.push("work", &zero()).0);
    }
    // the folder of a file is not counted twice, neither with a new file nor a deleted one
    repo.git(&["checkout", "-q", "-f", "-B", "work", "main"]);
    let id = repo.commit("a", &[("zorblatt/a", b"1"), ("zorblatt/b", b"1")]);
    repo.git(&["rm", "-q", "zorblatt/a"]);
    repo.commit("b", &[]);
    let lines = repo.scan();
    assert_eq!(lines.len(), 1);
    assert_eq!(count(&lines, "my real name", &format!("{}: filename", &id[..7])), 2);
}

#[test]
fn what_a_push_covers() {
    let repo = Repo::new();
    let clean = repo.commit("clean", &[("a", b"1")]);
    assert!(repo.push("work", &zero()).0);
    // several refs at once, one of them deleted and one bad
    repo.git(&["checkout", "-q", "-b", "bad"]);
    let bad = repo.commit("bad", &[("b", b"zorblatt")]);
    let line = |id: &str| format!("refs/heads/x {id} refs/heads/x {}\n", zero());
    let gone = format!("(delete) {} refs/heads/gone {clean}\n", zero());
    let hook = |input: &str| all_clean(&repo.run(&["pre-push", "origin", "u"], input));
    assert!(hook(&gone));
    assert!(hook(""));
    assert!(hook(&(line(&clean) + &gone)));
    assert!(!hook(&(line(&clean) + &gone + &line(&bad))));
    // the local name may be an expression with spaces
    assert!(hook(&format!(":/a b {clean} refs/heads/x {}\n", zero())));
    // a remote id that is not known here
    assert!(repo.push("work", &"12".repeat(20)).0);
    // what can't be understood
    let short = format!("a {clean} b\n");
    for input in ["x", "a b c d\n", &short, &line(&"12".repeat(20))] {
        assert!(!hook(input), "{input}");
    }
    let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
    assert!(!hook(&line(&tree)));
    // commits on the main branch itself, which the old hook never looked at
    let before = repo.git(&["rev-parse", "main"]);
    repo.git(&["branch", "-f", "main", "bad"]);
    assert!(!repo.push("main", &before).0);
    assert!(!repo.push("main", &zero()).0);
    repo.git(&["update-ref", "refs/remotes/origin/main", "bad"]);
    // neither a tracking branch nor a remote id makes them pass
    assert!(!repo.push("main", &before).0);
    assert!(!repo.push("main", &zero()).0);
    assert!(!repo.push("main", &bad).0);
    // the public commit is not here
    assert!(repo.push("work", &zero()).0);
    repo.settings(SETTINGS);
    let text = fs::read_to_string(repo.file("settings")).unwrap();
    fs::write(repo.file("settings"), text.replace(&before, &"12".repeat(20))).unwrap();
    assert!(!repo.push("work", &zero()).0);
}

#[test]
fn a_shallow_repository() {
    let repo = Repo::new();
    repo.commit("one", &[("a", b"zorblatt")]);
    repo.commit("two", &[("b", b"2")]);
    let copy = Repo::new();
    let url = format!("file://{}", repo.0.display().to_string().replace('\\', "/"));
    copy.git(&["fetch", "-q", "--depth", "1", &url, "work:shallow"]);
    // its first commit counts with all its files
    let id = copy.git(&["rev-parse", "shallow"]);
    let lines = text(&copy.run(&["scan", "main..shallow"], ""));
    assert!(lines.contains(&format!("{}:a", &id[..7])), "{lines}");
}

#[test]
fn a_bad_cache_never_passes() {
    let repo = Repo::new();
    let clean = repo.commit("clean", &[("a", b"1")]);
    repo.scan();
    let good = repo.cache();
    assert!(good.contains(&clean));
    let bad = repo.commit("bad", &[("b", b"zorblatt")]);
    let blob = repo.git(&["rev-parse", "HEAD:b"]);
    assert_eq!(repo.scan().len(), 1);
    assert!(!repo.cache().contains(&bad) && !repo.cache().contains(&blob));

    // entries added by hand, one changed, a cut file, nonsense, no file
    let entry = format!("{bad} 1");
    let mut lines: Vec<&str> = good.lines().collect();
    lines.splice(1..1, [&blob[..], &entry]);
    let added = lines.join("\n") + "\n";
    let other = good.replace(&clean, &bad);
    for text in [&added[..], &other, &good[..good.len() / 2], &good[..good.len() - 1], "", "\n\n"] {
        fs::write(repo.file("cache"), text).unwrap();
        assert_eq!(repo.scan().len(), 1);
        fs::write(repo.file("cache"), text).unwrap();
        assert!(!repo.push("work", &zero()).0);
    }
    fs::write(repo.file("cache"), [0xff, 0xfe, 0]).unwrap();
    assert_eq!(repo.scan().len(), 1);
    fs::remove_file(repo.file("cache")).unwrap();
    fs::create_dir(repo.file("cache")).unwrap();
    assert_eq!(repo.scan().len(), 1);
}

#[test]
fn other_rules_or_settings_scan_again() {
    let repo = Repo::new();
    let id = repo.commit("a", &[("a", b"the wumpus")]);
    assert!(repo.push("work", &zero()).0);
    assert!(repo.push("work", &zero()).1.contains("1 commits (1 known"));
    // another user, with the cache that says "clean"
    let mut command = repo.command(env!("CARGO_BIN_EXE_privacy"));
    let output = command.args(["scan", "main..work"]).env("USER", "wumpus").output().unwrap();
    assert!(!output.status.success());
    assert!(repo.push("work", &zero()).0);
    repo.settings(&SETTINGS.replace("zorblatt", "wumpus"));
    assert!(!repo.push("work", &zero()).0);
    // the same file with another key, as after a change of the program
    repo.settings(SETTINGS);
    assert!(repo.push("work", &zero()).0);
    let real = repo.cache().lines().next().unwrap().to_string();
    assert_eq!(Cache::open(repo.file("cache"), real).commit(&id), Some(1));
    assert_eq!(Cache::open(repo.file("cache"), key(&["other rules"])).commit(&id), None);
    assert_ne!(key(&["ab", "c"]), key(&["a", "bc"]));
}

#[test]
fn bad_settings_block() {
    let repo = Repo::new();
    repo.commit("a", &[]);
    let good = fs::read_to_string(repo.file("settings")).unwrap();
    let cut = good.lines().skip(1).collect::<Vec<_>>().join("\n");
    let wrong = good.replace("email=", "mail=");
    for text in [&good[..good.len() / 2], &cut, &wrong, "", "lines=0\n"] {
        fs::write(repo.file("settings"), text).unwrap();
        let (ok, said) = repo.push("work", &zero());
        assert!(!ok && said.contains("Push blocked") && !said.contains("zorblatt"), "{said}");
    }
    fs::remove_file(repo.file("settings")).unwrap();
    assert!(!repo.push("work", &zero()).0);
}

#[test]
fn a_missing_or_damaged_object_blocks() {
    for damaged in [true, false] {
        let repo = Repo::new();
        repo.commit("a", &[("a", b"something of its own")]);
        let blob = repo.git(&["rev-parse", "HEAD:a"]);
        let file = repo.0.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
        let content = fs::read(&file).unwrap();
        // git makes these files read-only, so it is moved away instead of deleted
        fs::rename(&file, file.with_extension("away")).unwrap();
        if damaged {
            fs::write(&file, &content[..content.len() / 2]).unwrap();
        }
        let (ok, said) = repo.push("work", &zero());
        assert!(!ok && said.contains("Push blocked"), "{said}");
        assert!(!repo.file("cache").exists());
    }
}

#[test]
fn a_killed_git_is_an_error() {
    let repo = Repo::new();
    let content = vec![b'x'; 3_000_000];
    repo.commit("a", &[("a", &content)]);
    let blob = repo.git(&["rev-parse", "HEAD:a"]);
    let git = Git::open(&repo.0).unwrap();
    let objects = vec![(&blob[..], "blob"); 20];
    let mut seen = 0;
    git.read(&objects, |_, c| seen += c.len()).unwrap();
    assert_eq!(seen, 60_000_000);

    // git has far more to say than fits in the pipe, so it is still running when it dies
    let mut reading = git.start_reading(&objects).unwrap();
    reading.child.kill().unwrap();
    assert!(reading.objects(&objects, |_, _| {}).is_err());
    assert!(!reading.child.wait().unwrap().success());
}

#[test]
fn half_answers_are_errors() {
    let (one, two) = ("12".repeat(20), "34".repeat(20));
    let objects = [(&one[..], "blob"), (&two[..], "commit")];
    let answer = format!("{one} blob 3\na\nb\n{two} commit 0\n\n");
    let read = |text: &[u8]| {
        let mut all = Vec::new();
        read_objects(&mut &text[..], &objects, |_, c| all.push(c.to_vec())).map(|()| all)
    };
    assert_eq!(read(answer.as_bytes()).unwrap(), [b"a\nb".to_vec(), vec![]]);
    for end in 0..answer.len() {
        assert!(read(&answer.as_bytes()[..end]).is_err(), "{end}");
    }
    assert!(read(format!("{answer}x").as_bytes()).is_err());
    assert!(read(answer.replace("blob", "tree").as_bytes()).is_err());
    assert!(read(format!("{one} missing\n{two} missing\n").as_bytes()).is_err());

    let entry = format!(":100644 100644 {one} {two} M\0a\0");
    let good = format!("{one}\0{entry}{two}\0");
    let changes = parse_changes(good.as_bytes()).unwrap();
    assert_eq!((changes.len(), changes[0].1.len()), (2, 1));
    for bad in [&good[..good.len() - 1], &good[..60], &entry, &good.replace(" M", "")] {
        assert!(parse_changes(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn before_a_commit() {
    let repo = Repo::new();
    let staged = |message: &str| {
        fs::write(repo.0.join(".git/message"), message).unwrap();
        repo.run(&["staged", ".git/message"], "").status.success()
    };
    repo.write(&[("a", b"fine"), ("names.txt", b"zorblatt")]);
    assert!(staged("fine"));
    assert!(!staged("by zorblatt"));
    assert!(staged("fine\n# ------------------------ >8 ------------------------\nzorblatt"));
    repo.write(&[("b", b"zorblatt")]);
    assert!(!staged("fine"));
    assert!(!repo.run(&["tree", "b"], "").status.success());
    assert!(repo.run(&["tree", "a"], "").status.success());
    // before the first commit
    repo.git(&["checkout", "-q", "--orphan", "fresh"]);
    assert!(!staged("fine"));
    repo.git(&["rm", "-q", "--cached", "b"]);
    assert!(staged("fine"));
}

const OLD_HOOK: &str = concat!(
    "#!/bin/bash\nexport MY_EMAILS=\"quill@example.org\" X=1\n",
    "out=$(python scan_personal.py . \"main..$lsha\") || exit 1\n",
    "bad=$(echo \"$out\" | grep -vE \"files checked|CLEAN|assigned secret .*:old/k.py\" ",
    "| grep -vE '^  my real name +1  [0-9a-f]{7}:names\\.txt[[:space:]]*$')\n"
);

/// A repository with the old hook and scan, and the folder of the hooks
fn with_old_hook() -> (Repo, PathBuf) {
    let repo = Repo::new();
    let hooks = repo.0.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let scan = [
        " \"computer name\": re.escape(host) + r\"|fakebook\",",
        " \"my real name\": r\"zorblatt(?!quux)|(?<!zorblatt)quux\",",
        " \"user folder path\": r\"a:/|/b/|/c/|SecretLab\",\n",
    ];
    fs::write(hooks.join("pre-push"), OLD_HOOK).unwrap();
    fs::write(hooks.join("scan_personal.py"), scan.join("\n")).unwrap();
    (repo, hooks)
}

impl Repo {
    /// Whether a command for a person ends well, and what it says
    fn ask(&self, args: &[&str]) -> (bool, String) {
        let output = self.run(args, "");
        assert!(matches!(output.status.code(), Some(0 | 1)));
        (output.status.success(), text(&output))
    }

    fn ok(&self, args: &[&str]) {
        let (ok, said) = self.ask(args);
        assert!(ok, "{args:?} {said}");
    }
}

#[test]
fn install_and_back() {
    let (repo, hooks) = with_old_hook();
    fs::remove_file(repo.file("settings")).unwrap();
    assert!(!repo.ask(&["install"]).0);
    let (ok, said) = repo.ask(&["settings"]);
    assert!(ok && !said.contains("zorblatt") && said.contains(&repo.1[..7]), "{said}");
    let written = fs::read_to_string(repo.file("settings")).unwrap();
    assert_eq!(written, format!("public={}\n{SETTINGS}lines=8\n", repo.1));
    assert!(!repo.ask(&["settings"]).0);
    assert!(!repo.ask(&["settings", "--replace", "--public", "nowhere"]).0);
    let other = repo.commit("fine", &[("a", b"1")]);
    repo.ok(&["settings", "--replace", "--public", "work"]);
    assert!(fs::read_to_string(repo.file("settings")).unwrap().contains(&other));
    repo.ok(&["settings", "--replace"]);
    assert!(!repo.ask(&["verify"]).0);
    repo.ok(&["install", "--commit"]);
    repo.ok(&["verify"]);
    repo.ok(&["install"]);
    repo.ok(&["settings", "--replace"]); // now from the copy of the old hook

    // real pushes and commits
    let remote = Repo::new();
    let url = remote.0.to_str().unwrap();
    let git = |args: &[&str]| repo.try_git(args).status.success();
    assert!(git(&["push", "-q", url, "work:one"]));
    fs::write(repo.0.join("b"), "zorblatt").unwrap();
    repo.git(&["add", "b"]);
    assert!(!git(&["commit", "-q", "-m", "x"]));
    assert!(git(&["commit", "-q", "--no-verify", "-m", "x"]));
    assert!(!git(&["push", "-q", url, "work:two"]));

    repo.ok(&["uninstall"]);
    assert_eq!(fs::read_to_string(hooks.join("pre-push")).unwrap(), OLD_HOOK);
    assert!(!hooks.join("commit-msg").exists());
    assert_eq!(repo.ask(&["uninstall"]), (true, "nothing was installed\n".into()));
}

#[test]
fn a_broken_program_blocks() {
    let (repo, _) = with_old_hook();
    repo.ok(&["install", "--commit"]);
    let remote = Repo::new();
    let url = remote.0.to_str().unwrap();
    let git = |args: &[&str]| repo.try_git(args).status.success();
    assert!(git(&["commit", "-q", "--allow-empty", "-m", "fine"]));
    assert!(git(&["push", "-q", url, "work:one"]));
    let program = repo.file(&format!("privacy{}", std::env::consts::EXE_SUFFIX));
    let good = fs::read(&program).unwrap();
    // the shell takes an empty file for a script that ends well
    let cases = [Some(&b""[..]), Some(b"#!/bin/sh\nexit 0\n"), Some(&good[..good.len() / 2]), None];
    for (i, content) in cases.into_iter().enumerate() {
        fs::remove_file(&program).unwrap();
        if let Some(content) = content {
            fs::write(&program, content).unwrap();
        }
        assert!(!git(&["push", "-q", url, &format!("work:bad{i}")]), "{i}");
        assert!(!git(&["commit", "-q", "--allow-empty", "-m", "fine"]), "{i}");
    }
}

#[test]
fn edited_hooks_are_kept() {
    let (repo, hooks) = with_old_hook();
    let (hook, before) = (hooks.join("pre-push"), repo.file("before/pre-push"));
    repo.ok(&["install"]);
    let ours = fs::read_to_string(&hook).unwrap();
    let edited = ours.replace("exit 1", "echo more\nexit 1");
    // installing over it: it is ours, so it never becomes "the old hook"
    fs::write(&hook, &edited).unwrap();
    let (ok, said) = repo.ask(&["install"]);
    assert!(ok && said.contains("edited"), "{said}");
    assert_eq!(fs::read_to_string(&before).unwrap(), OLD_HOOK);
    assert_eq!(fs::read_to_string(repo.file("edited/pre-push.1")).unwrap(), edited);
    assert_eq!(fs::read_to_string(&hook).unwrap(), ours);
    // taking it out
    fs::write(&hook, &edited).unwrap();
    let (ok, said) = repo.ask(&["uninstall"]);
    assert!(ok && said.contains("edited"), "{said}");
    assert_eq!(fs::read_to_string(repo.file("edited/pre-push.2")).unwrap(), edited);
    assert_eq!(fs::read_to_string(&hook).unwrap(), OLD_HOOK);

    // somebody else's hook in the place of ours
    repo.ok(&["install"]);
    fs::write(&hook, "#!/bin/sh\n# mine\n").unwrap();
    for command in ["install", "uninstall"] {
        let (ok, said) = repo.ask(&[command]);
        assert!(!ok && said.contains("not ours"), "{said}");
        assert_eq!(fs::read_to_string(&hook).unwrap(), "#!/bin/sh\n# mine\n");
        assert_eq!(fs::read_to_string(&before).unwrap(), OLD_HOOK);
    }
}

#[test]
fn our_hook_is_known_without_a_backup() {
    let (repo, hooks) = with_old_hook();
    let (hook, before) = (hooks.join("pre-push"), repo.file("before/pre-push"));
    fs::remove_file(&hook).unwrap();
    repo.ok(&["install"]);
    let ours = fs::read_to_string(&hook).unwrap();
    // edited, and once also without the line that names us
    for edited in [format!("{ours}# more\n"), ours.replace("# Installed by crates/privacy\n", "")] {
        fs::write(&hook, &edited).unwrap();
        repo.ok(&["install"]);
        assert!(!before.exists());
        fs::write(&hook, &edited).unwrap();
        let (ok, said) = repo.ask(&["uninstall"]);
        assert!(ok && said.contains("removed") && !said.contains("nothing"), "{said}");
        assert!(!hook.exists());
    }
}

#[test]
fn too_slow_is_blocked() {
    let repo = Repo::new();
    let mut command = repo.command(env!("CARGO_BIN_EXE_privacy"));
    command.args(["pre-push", "origin", "u", "--timeout", "1"]);
    // its input never ends
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let _input = child.stdin.take();
    assert!(!child.wait().unwrap().success());
}
