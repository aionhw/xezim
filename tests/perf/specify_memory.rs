//! Memory of the timing data of a gate-level design: 5,000 instances of a
//! cell with eight conditional module paths (§30.4.4) and eight timing checks
//! (§31.7). Each test compares the peak memory of two runs, so the limits
//! hold whatever the simulator itself needs.
#![cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
use std::process::Command;

const CELLS: usize = 5000;

fn conditions() -> Vec<String> {
    (0..8)
        .map(|x| format!("b==1'b{}&&c==1'b{}&&d==1'b{}", x & 1, x >> 1 & 1, x >> 2))
        .collect()
}

fn specify() -> String {
    let mut s = String::from("specify\n");
    for c in conditions() {
        s += &format!("if ({c}) (a => y) = (1, 1);\n");
    }
    for en in 0..2 {
        for t in ["a", "b", "c", "d"] {
            s += &format!("$setuphold(posedge ck &&& (b==1'b{en}), {t}, 0.1, 0.1, n);\n");
        }
    }
    s + "endspecify\n"
}

fn design(specify: &str, initial: &str) -> String {
    format!(
        "`timescale 1ns/1ps
module cell4(input a, b, c, d, ck, output y);
  reg n;
  and (y, a, b, c, d);
  {specify}
endmodule
module tb;
  reg [3:0] i = 0;
  reg ck = 0;
  wire [{}:0] y;
  for (genvar g = 0; g < {CELLS}; g = g + 1) begin : g_
    cell4 u(i[0], i[1], i[2], i[3], ck, y[g]);
  end
  initial begin {initial} $finish; end
endmodule
",
        CELLS - 1
    )
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("xezim_spec_mem_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    /// Peak memory of a run of `source`, in MB.
    fn peak_mb(&self, source: &str) -> i64 {
        std::fs::write(self.0.join("t.sv"), source).unwrap();
        peak_mb(&self.0)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn peak_mb(dir: &Path) -> i64 {
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "t.sv"])
        .env("XEZIM_REPORT_STATS", "1")
        // Return freed memory at once: by default a timer does it, and the
        // peak then depends on the load of the machine.
        .env("MIMALLOC_PURGE_DELAY", "0")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    let kb = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("peak_rss_kb")?.split(':').nth(1))
        .unwrap_or_else(|| panic!("no peak_rss_kb in:\n{text}"));
    kb.trim().parse::<i64>().unwrap() / 1024
}

const TOGGLE: &str = "repeat (40) begin #5 i = i + 1; #5 ck = ~ck; end";

/// §30.4, §31: the instances of a cell share its paths and checks.
#[test]
fn instances_share_the_timing_data_of_their_cell() {
    let dir = Dir::new("share");
    let plain = dir.peak_mb(&design("", TOGGLE));
    let timed = dir.peak_mb(&design(&specify(), TOGGLE));
    // About 160 MB with a copy for each instance, 134 MB shared, 67 MB with
    // the conditions kept as signals (§30.4.4, §31.7).
    assert!(
        timed - plain < 100,
        "{timed} MB with timing data, {plain} MB without"
    );
}

/// §32: an SDF file's entries are annotated without a second copy of them.
#[test]
fn annotating_keeps_no_copy_of_the_sdf_file() {
    let dir = Dir::new("sdf");
    let mut sdf = String::from(
        "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"tb\") (DIVIDER .) (TIMESCALE 1ns)\n",
    );
    for g in 0..CELLS {
        sdf += &format!("(CELL (CELLTYPE \"cell4\") (INSTANCE g_[{g}].u) (DELAY (ABSOLUTE\n");
        for c in conditions() {
            sdf += &format!("(COND {c} (IOPATH a y (2:2:2) (3:3:3)))\n");
        }
        sdf += "))\n(TIMINGCHECK\n";
        for en in 0..2 {
            for t in ["a", "b", "c", "d"] {
                sdf += &format!(
                    "(SETUPHOLD {t} (COND b==1'b{en} (posedge ck)) (0.2:0.2:0.2) (0.1:0.1:0.1))\n"
                );
            }
        }
        sdf += "))\n";
    }
    std::fs::write(dir.0.join("t.sdf"), sdf + ")\n").unwrap();
    let source = design(&specify(), "#1;");
    let plain = dir.peak_mb(&source);
    let annotated = dir.peak_mb(&source.replace(
        "initial begin",
        "initial $sdf_annotate(\"t.sdf\");\n  initial begin",
    ));
    // About 38 MB with the copy, 4 MB without.
    assert!(
        annotated - plain < 25,
        "{annotated} MB annotated, {plain} MB not"
    );
}
