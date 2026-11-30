//! §23.3.2 review guards for the omitted-port warning: it names the kind of
//! the instantiated design element (§23.3, §24.3, §25.3), makes no claim
//! about what an omitted input reads (an `unconnected_drive` pull, §22.9,
//! decides that), and a cached second run (§3.12.1) reports it again. The
//! program waits past the check because the end of every program's initial
//! blocks ends the simulation (§24.7).
use std::process::Command;

fn run(dir: &std::path::Path, cached: bool) -> (String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.current_dir(dir)
        .env("XEZIM_CACHE_DIR", dir.join("cache"));
    if cached {
        cmd.env("XEZIM_ENABLE_CACHE", "1").args(["tb.sv"]);
    } else {
        cmd.args(["--no-cache", "tb.sv"]);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn scratch(tag: &str, src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_omit_review_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    dir
}

const SRC: &str = r#"
interface ifx(input logic a, output logic b); endinterface
program pg(input logic i, output logic o); initial #2 o = i; endprogram
`unconnected_drive pull1
module pulled(input wire i, output wire o); assign o = i; endmodule
`nounconnected_drive
module tb;
  logic a = 1'b0, q;
  ifx x(.a(a));
  pg p(.i(a));
  pulled u(.o(q));
  initial #1 $display("q=%b", q);
endmodule
"#;

#[test]
fn the_warning_names_the_element_kind_and_not_a_read_value() {
    let dir = scratch("kind", SRC);
    let (out, err) = run(&dir, false);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(out.lines().any(|l| l.trim() == "q=1"), "{out}");
    for want in [
        "unconnected port: interface 'ifx' port 'b'",
        "unconnected port: program 'pg' port 'o'",
        "unconnected port: module 'pulled' port 'i'",
    ] {
        assert!(err.contains(want), "{want}: {err}");
    }
    assert!(!err.contains("reads z"), "{err}");
}

#[test]
fn a_cached_second_run_reports_the_warning_again() {
    let dir = scratch(
        "cache",
        "module sub(input logic i, output logic o); assign o = i; endmodule\n\
         module tb; logic a; sub u(.i(a)); initial $finish; endmodule\n",
    );
    let (_, first) = run(&dir, true);
    let (_, second) = run(&dir, true);
    std::fs::remove_dir_all(&dir).unwrap();
    for err in [&first, &second] {
        assert!(
            err.contains("unconnected port: module 'sub' port 'o'"),
            "{err}"
        );
    }
}
