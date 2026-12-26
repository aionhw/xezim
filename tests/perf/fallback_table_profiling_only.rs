//! §10.6.2, §20.9: a statement or expression that compiled code hands to
//! the interpreter (here a `force` and a `$countones` call) keeps the
//! `[PROF] fallback_reason` table's time and count only when profiling
//! (`--profile`, `XEZIM_PROFILE_TIMING=1`). Every such statement read the
//! clock twice and hashed its reason into the table, at every execution,
//! which cost more than many of the statements themselves. `--verbose`
//! still counts them on the `[PROF] edge_detect` line (`fallbacks=`), and
//! the design prints the same values either way.
use std::process::Command;

const DESIGN: &str = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] a = 0, b = 0;
  int m = 0;
  always @(posedge clk) begin
    force b = a;
    m = m + $countones(a);
    a <= a + 1;
  end
  initial #100 begin $display("T| a=%0d b=%0d m=%0d", a, b, m); $finish; end
endmodule
"#;

fn run(flag: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_fallback_table_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--no-cache", flag, "-s", "top"])
        .arg(&path)
        .current_dir(&dir)
        .env_remove("XEZIM_PROFILE_TIMING")
        .env_remove("XEZIM_PROFILE_REPORT");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The `fallback_reason` lines as `reason count`.
fn reasons(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.strip_prefix("[PROF] fallback_reason"))
        .map(|l| {
            let reason = l.split_whitespace().next().unwrap_or("");
            let count = l
                .split("count=")
                .nth(1)
                .and_then(|c| c.split_whitespace().next())
                .unwrap_or("");
            format!("{} count={count}", reason.trim_end_matches(':'))
        })
        .collect()
}

/// `fallbacks=<n>` on the `[PROF] edge_detect` line.
fn fallbacks(text: &str) -> u64 {
    text.lines()
        .find(|l| l.starts_with("[PROF] edge_detect"))
        .and_then(|l| {
            l.split_whitespace()
                .find_map(|f| f.strip_prefix("fallbacks=")?.parse().ok())
        })
        .unwrap_or_else(|| panic!("no `fallbacks=` count:\n{text}"))
}

fn printed(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T|")).collect()
}

#[test]
fn fallback_table_is_kept_only_when_profiling() {
    let verbose = run("--verbose", &[]);
    assert_eq!(printed(&verbose), ["T| a=10 b=10 m=15"], "{verbose}");
    assert_eq!(fallbacks(&verbose), 20, "{verbose}");
    assert_eq!(reasons(&verbose), Vec::<String>::new(), "{verbose}");

    let expected = ["ProceduralContinuous count=10", "SystemCall_other count=10"];
    let profiled = run("--profile", &[]);
    assert_eq!(printed(&profiled), printed(&verbose), "{profiled}");
    assert_eq!(fallbacks(&profiled), 20, "{profiled}");
    let mut got = reasons(&profiled);
    got.sort();
    assert_eq!(got, expected, "{profiled}");

    let timed = run("--verbose", &[("XEZIM_PROFILE_TIMING", "1")]);
    assert_eq!(printed(&timed), printed(&verbose), "{timed}");
    let mut got = reasons(&timed);
    got.sort();
    assert_eq!(got, expected, "{timed}");
}
