//! Runs an issue's self-checking reproducer through the `xezim` command line
//! and compares its check lines (`PASS ...`, `FAIL ...`, `SUMMARY ...`,
//! `TEST_...`) with the reference simulator's transcript of the same design.
//! Method shapes run on the default path, on the interpreter
//! (`XEZIM_COMPILE_METHODS=0`) and with every method compiled on its first
//! call (`XEZIM_METHOD_TIER=0`); the default tier compiles a method only after
//! a thousand calls, so a reproducer's methods otherwise stay interpreted.
//! Elaboration shapes run fresh, on a design-cache miss and hit, and from a
//! `--compile -o` artifact.
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// The three ways a class method runs.
pub const METHOD_PATHS: &[(&str, &[(&str, &str)])] = &[
    ("default", &[]),
    ("interpreter", &[("XEZIM_COMPILE_METHODS", "0")]),
    ("compiled on first call", &[("XEZIM_METHOD_TIER", "0")]),
];

struct Fixture(PathBuf);

impl Fixture {
    fn new(source: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "xezim-reproducer-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("design.sv"), source).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)], what: &str) -> Vec<String> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xezim"));
        command.args(args).current_dir(&self.0);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("XEZIM_") {
                command.env_remove(name);
            }
        }
        command.envs(env.iter().copied());
        let out = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{what}: {args:?}\n{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        stdout
            .lines()
            .map(str::trim_end)
            .filter(|line| {
                ["PASS", "FAIL", "SUMMARY", "TEST_"]
                    .iter()
                    .any(|tag| line.starts_with(tag))
            })
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `source` with top module `top` on each method path.
pub fn check_method_paths(source: &str, top: &str, expected: &[&str]) {
    let fx = Fixture::new(source);
    for (what, env) in METHOD_PATHS {
        let args = ["--simulate", "-s", top, "--no-cache", "design.sv"];
        assert_eq!(fx.run(&args, env, what), expected, "{what}");
    }
}

/// Runs `source` with top module `top` fresh, on a design-cache miss and hit,
/// and from a compiled artifact.
pub fn check_design_paths(source: &str, top: &str, expected: &[&str]) {
    let fx = Fixture::new(source);
    let fresh = ["--simulate", "-s", top, "--no-cache", "design.sv"];
    assert_eq!(fx.run(&fresh, &[], "fresh"), expected, "fresh run");
    let cached = ["--simulate", "-s", top, "--cache-dir", "cache", "design.sv"];
    assert_eq!(fx.run(&cached, &[], "miss"), expected, "design-cache miss");
    assert_eq!(fx.run(&cached, &[], "hit"), expected, "design-cache hit");
    let compile = [
        "--compile",
        "-s",
        top,
        "--no-cache",
        "-o",
        "design.xez",
        "design.sv",
    ];
    fx.run(&compile, &[], "compile");
    assert!(fx.0.join("design.xez").is_file());
    let artifact = ["--simulate", "design.xez"];
    assert_eq!(fx.run(&artifact, &[], "artifact"), expected, "artifact run");
}
