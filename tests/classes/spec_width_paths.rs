//! Runs a self-checking design through every way the CLI obtains the
//! elaborated design: a fresh run (`--no-cache`), a first and a second run on
//! a design cache (a miss and a hit) and a `--compile -o` artifact run with
//! `--simulate`, and through `xezim::simulate`. Each run's `T|` lines must
//! equal the expected ones (sorted, so lines printed from separate processes
//! compare in any order). The width of a type named through a class
//! specialization must not depend on how the design was obtained (§8.25,
//! §6.20.2).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new(source: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "xezim-spec-width-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("design.sv"), source).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> Vec<String> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xezim"));
        command.args(args).current_dir(&self.0);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("XEZIM_") {
                command.env_remove(name);
            }
        }
        command.envs(env.iter().copied());
        let out = command.output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "{args:?}\n{text}");
        let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|line| line.starts_with("T|"))
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sorted(expected: &[&str]) -> Vec<String> {
    let mut lines: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    lines.sort();
    lines
}

/// A fresh run, a cache miss, a cache hit and an artifact run, with `env`.
pub fn check_cli_paths(source: &str, env: &[(&str, &str)], expected: &[&str]) {
    let expected = sorted(expected);
    let fx = Fixture::new(source);
    let fresh = ["--simulate", "-s", "top", "--no-cache", "design.sv"];
    assert_eq!(fx.run(&fresh, env), expected, "fresh run");
    let cached = [
        "--simulate",
        "-s",
        "top",
        "--cache-dir",
        "cache",
        "design.sv",
    ];
    assert_eq!(fx.run(&cached, env), expected, "design-cache miss");
    assert_eq!(fx.run(&cached, env), expected, "design-cache hit");
    let compile = [
        "--compile",
        "-s",
        "top",
        "--no-cache",
        "-o",
        "design.xez",
        "design.sv",
    ];
    fx.run(&compile, env);
    assert!(Path::new(&fx.0.join("design.xez")).is_file());
    assert_eq!(
        fx.run(&["--simulate", "design.xez"], env),
        expected,
        "artifact run"
    );
}

/// The same design through the library entry point.
pub fn check_library(source: &str, expected: &[&str]) {
    let sim = xezim::simulate(source, 1000).expect("simulate");
    let mut got: Vec<String> = sim
        .output
        .iter()
        .filter(|o| o.message.starts_with("T|"))
        .map(|o| o.message.clone())
        .collect();
    got.sort();
    assert_eq!(got, sorted(expected));
}
