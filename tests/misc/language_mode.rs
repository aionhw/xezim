//! §22.14 language mode by file name: a `.v`/`.vh` file is read with the
//! Verilog-2005 keyword set, so a name SystemVerilog later reserved
//! (`int`, `logic`, `typedef`, ...) is an ordinary identifier there
//! while `uwire` stays the net type 1364-2005 added; a `.sv`/`.svh`
//! file is SystemVerilog. `-sv`/`--sv` forces SystemVerilog for every
//! file, `--v2001`/`-v2001` forces Verilog-2001; an explicit
//! `--keywords` wins over the extension and over `-sv`, and an
//! `` `include ``d file takes its includer's mode.

use std::process::Command;

struct Case {
    dir: std::path::PathBuf,
}

impl Case {
    fn new(tag: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "xezim_lang_mode_{}_{}_{}",
            tag,
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Case { dir }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).unwrap();
    }

    /// Run xezim in the case directory; returns (success, stdout+stderr).
    fn run(&self, args: &[&str]) -> (bool, String) {
        self.run_env(args, &[])
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
        cmd.current_dir(&self.dir)
            .args(["--simulate", "--no-cache"])
            .args(args);
        for (name, value) in env {
            cmd.env(name, value);
        }
        let out = cmd.output().expect("run xezim");
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        (out.status.success(), text)
    }

    /// Run with the design cache on, in a cache directory inside the
    /// case directory, so successive runs share it.
    fn run_cached(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&self.dir)
            .args(["--simulate", "--cache-dir", "cache"])
            .args(args)
            .output()
            .expect("run xezim");
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        (out.status.success(), text)
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The reported case: a `.v` port named `int`, beside other names
/// SystemVerilog reserved (`logic`, `bit`, `typedef`, `static`), driven
/// from a SystemVerilog top that uses `logic` and `always_ff` — a mixed
/// list works per file.
#[test]
fn verilog_file_sv_keywords_are_names() {
    let case = Case::new("mixed");
    case.write(
        "dut.v",
        "module dut(input wire int, output wire o);\n\
           reg logic; reg bit; reg typedef; reg static;\n\
           initial begin logic = 1; bit = 0; typedef = 1; static = 0; end\n\
           assign o = int & logic & typedef;\n\
         endmodule\n",
    );
    case.write(
        "top.sv",
        "module top;\n\
           logic i; logic o; logic q;\n\
           dut u(.int(i), .o(o));\n\
           always_ff @(posedge i) q <= o;\n\
           initial begin i = 1; #1; \
             if (o === 1'b1 && u.int === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL o=%b\", o); end\n\
         endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.v", "top.sv"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// The same `.v` file under `-sv` is SystemVerilog again, so `int` is a
/// type and the port list no longer parses.
#[test]
fn sv_flag_forces_systemverilog() {
    let case = Case::new("forcesv");
    case.write(
        "dut.v",
        "module dut(input wire int, output wire o); assign o = int; endmodule\n\
         module top; reg i; wire o; dut u(.int(i), .o(o));\n\
           initial begin i = 1; #1 $display(\"o=%b\", o); end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.v"]);
    assert!(ok && text.contains("o=1"), "{text}");
    for flag in ["-sv", "--sv"] {
        let (ok, text) = case.run(&["-s", "top", flag, "dut.v"]);
        assert!(!ok && text.contains("error"), "{flag}:\n{text}");
    }
}

/// A `.sv` file keeps the SystemVerilog keywords (the `int` port is an
/// error) until `--v2001` forces the Verilog-2001 set; the flag also
/// works inside an args file, and the last mode flag given wins.
#[test]
fn v2001_flag_forces_verilog() {
    let case = Case::new("forcev");
    case.write(
        "dut.sv",
        "module dut(input wire int, output wire o); assign o = int; endmodule\n\
         module top; reg i; wire o; dut u(.int(i), .o(o));\n\
           initial begin i = 1; #1 $display(\"ALL PASS o=%b\", o); end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.sv"]);
    assert!(!ok && text.contains("error"), "{text}");
    for flag in ["--v2001", "-v2001", "--verilog-2001"] {
        let (ok, text) = case.run(&["-s", "top", flag, "dut.sv"]);
        assert!(ok && text.contains("ALL PASS o=1"), "{flag}:\n{text}");
    }
    // Last mode flag wins, either way round.
    let (ok, text) = case.run(&["-s", "top", "-sv", "--v2001", "dut.sv"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
    let (ok, text) = case.run(&["-s", "top", "--v2001", "-sv", "dut.sv"]);
    assert!(!ok && text.contains("error"), "{text}");
    // Inside an args file.
    case.write("files.f", "-v2001\n-s top\ndut.sv\n");
    let (ok, text) = case.run(&["-f", "files.f"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// A SystemVerilog construct in a `.v` file is a parse error that names
/// the way back (`-sv`), and passes with it.
#[test]
fn sv_construct_in_verilog_file_hints_sv() {
    let case = Case::new("hint");
    case.write(
        "dut.v",
        "module top; reg clk; reg q; always_ff @(posedge clk) q <= 1;\n\
           initial begin clk = 0; #1 clk = 1; #1 \
             if (q === 1'b1) $display(\"ALL PASS\"); else $display(\"FAIL\"); end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.v"]);
    assert!(!ok && text.contains("pass -sv"), "{text}");
    let (ok, text) = case.run(&["-s", "top", "-sv", "dut.v"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// An included file takes its includer's mode, whichever extension it
/// carries: a `.v` fragment with a `logic` declaration included from a
/// `.sv` file is SystemVerilog, and a `.svh` fragment naming `int`
/// included from a `.v` file is Verilog-2001.
#[test]
fn include_takes_includer_mode() {
    let case = Case::new("include");
    case.write("frag.v", "logic q;\ninitial q = 1;\n");
    case.write(
        "top.sv",
        "module top;\n`include \"frag.v\"\n\
           initial #1 if (q === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL\");\nendmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "top.sv"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");

    case.write("frag.svh", "assign o = int;\n");
    case.write(
        "dut.v",
        "module dut(input wire int, output wire o);\n`include \"frag.svh\"\nendmodule\n\
         module top; reg i; wire o; dut u(.int(i), .o(o));\n\
           initial begin i = 1; #1 if (o === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL\"); end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.v"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// A `-v` library file is read in its own mode too: a legacy library
/// module with an `int` port is adopted for a SystemVerilog top.
#[test]
fn library_file_uses_its_mode() {
    let case = Case::new("library");
    case.write(
        "lib.v",
        "module dut(input wire int, output wire o); assign o = int; endmodule\n",
    );
    case.write(
        "top.sv",
        "module top; logic i; logic o; dut u(.int(i), .o(o));\n\
           initial begin i = 1; #1 if (o === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL\"); end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "top.sv", "-v", "lib.v"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// `--dump-merged-sv` wraps a Verilog-2005 file's section in a
/// `begin_keywords` region, so the merged `.sv` re-compiles standalone.
#[test]
fn dump_merged_wraps_verilog_sections() {
    let case = Case::new("merged");
    case.write(
        "dut.v",
        "module dut(input wire int, output wire o); assign o = int; endmodule\n",
    );
    case.write(
        "top.sv",
        "module top; logic i; logic o; dut u(.int(i), .o(o));\n\
           initial begin i = 1; #1 if (o === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL\"); end endmodule\n",
    );
    let (ok, text) = case.run(&[
        "-s",
        "top",
        "--dump-merged-sv",
        "merged.sv",
        "dut.v",
        "top.sv",
    ]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
    let merged = std::fs::read_to_string(case.dir.join("merged.sv")).unwrap();
    assert!(merged.contains("`begin_keywords \"1364-2005\""), "{merged}");
    let (ok, text) = case.run(&["-s", "top", "merged.sv"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// An explicit `--keywords` choice wins over the extension: under
/// `1364-1995` even `generate` (a 1364-2001 keyword) is a name in a
/// `.v` file, and under `1800-2023` the `int` port is an error again.
#[test]
fn explicit_keywords_win_over_extension() {
    let case = Case::new("keywords");
    case.write(
        "dut.v",
        "module top; reg generate; reg int;\n\
           initial begin generate = 1; int = 1; \
             if (generate && int) $display(\"ALL PASS\"); else $display(\"FAIL\"); end\n\
         endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "--keywords", "1364-1995", "dut.v"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
    let (ok, text) = case.run(&["-s", "top", "--keywords", "1800-2023", "dut.v"]);
    assert!(!ok && text.contains("error"), "{text}");
    // Without --keywords the extension decides: `generate` (1364-2001)
    // is reserved in the 1364-2005 set a `.v` file defaults to.
    let (ok, text) = case.run(&["-s", "top", "dut.v"]);
    assert!(!ok && text.contains("error"), "{text}");
}

/// The `--dump-merged-sv -s` closure scan lexes each file in its own
/// mode: a `.v` file declaring a module named `logic` (beside an ordinary
/// module, so the file is not kept merely for declaring nothing) is kept
/// because the `.v` top references `logic`, and an unrelated file is
/// still pruned.
#[test]
fn dump_merged_closure_scans_in_file_mode() {
    let case = Case::new("closure");
    case.write(
        "dut.v",
        "module helper; endmodule\n\
         module logic(input wire int, output wire o); assign o = int; endmodule\n",
    );
    case.write(
        "top.v",
        "module top; reg i; wire o; logic u(.int(i), .o(o));\n\
           initial begin i = 1; #1 if (o === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL\"); end endmodule\n",
    );
    case.write("other.sv", "module other; endmodule\n");
    let (ok, text) = case.run(&[
        "-s",
        "top",
        "--dump-merged-sv",
        "merged.sv",
        "top.v",
        "dut.v",
        "other.sv",
    ]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
    let merged = std::fs::read_to_string(case.dir.join("merged.sv")).unwrap();
    assert!(merged.contains("module logic"), "{merged}");
    assert!(!merged.contains("module other"), "{merged}");
    let (ok, text) = case.run(&["-s", "top", "merged.sv"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// An explicit `--keywords` choice is wrapped into the merged dump too,
/// so the merged `.sv` re-compiles without repeating the flag.
#[test]
fn dump_merged_wraps_explicit_keywords() {
    let case = Case::new("mergedkw");
    case.write(
        "dut.sv",
        "module top; reg generate; reg int;\n\
           initial begin generate = 1; int = 1; \
             if (generate && int) $display(\"ALL PASS\"); else $display(\"FAIL\"); end\n\
         endmodule\n",
    );
    let (ok, text) = case.run(&[
        "-s",
        "top",
        "--keywords",
        "1364-1995",
        "--dump-merged-sv",
        "merged.sv",
        "dut.sv",
    ]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
    let merged = std::fs::read_to_string(case.dir.join("merged.sv")).unwrap();
    assert!(merged.contains("`begin_keywords \"1364-1995\""), "{merged}");
    let (ok, text) = case.run(&["-s", "top", "merged.sv"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// A `.v` file is Verilog-2005, not 2001: `uwire` is the net type
/// 1364-2005 added, and only `--v2001` makes it a name again.
#[test]
fn verilog_file_is_2005_uwire_is_a_net_type() {
    let case = Case::new("uwire");
    case.write(
        "dut.v",
        "module top; uwire w; assign w = 1'b1;\n\
           initial #1 if (w === 1'b1) $display(\"ALL PASS\"); \
             else $display(\"FAIL w=%b\", w); endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.v"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");

    case.write(
        "named.v",
        "module top; reg uwire;\n\
           initial begin uwire = 1; if (uwire) $display(\"ALL PASS\"); \
             else $display(\"FAIL\"); end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "named.v"]);
    assert!(!ok && text.contains("error"), "{text}");
    let (ok, text) = case.run(&["-s", "top", "--v2001", "named.v"]);
    assert!(ok && text.contains("ALL PASS"), "{text}");
}

/// `-sv` only lifts the `.v` default; it never beats an explicit
/// `--keywords`/`XEZIM_KEYWORDS` choice. A flow passing both keeps the
/// keyword set it named (`checker`/`let` are 1800-2009 words, names
/// under 1800-2005).
#[test]
fn sv_flag_does_not_beat_explicit_keywords() {
    let case = Case::new("svkeywords");
    case.write(
        "dut.sv",
        "module top; reg checker; reg let;\n\
           initial begin checker = 1; let = 1; \
             if (checker && let) $display(\"ALL PASS\"); else $display(\"FAIL\"); end\n\
         endmodule\n",
    );
    for args in [
        vec!["-s", "top", "-sv", "--keywords", "1800-2005", "dut.sv"],
        vec!["-s", "top", "--keywords", "1800-2005", "-sv", "dut.sv"],
    ] {
        let (ok, text) = case.run(&args);
        assert!(ok && text.contains("ALL PASS"), "{args:?}:\n{text}");
    }
    let (ok, text) = case.run_env(
        &["-s", "top", "-sv", "dut.sv"],
        &[("XEZIM_KEYWORDS", "1800-2005")],
    );
    assert!(ok && text.contains("ALL PASS"), "{text}");
    // Without the explicit choice, `-sv` is SystemVerilog as before.
    let (ok, text) = case.run(&["-s", "top", "-sv", "dut.sv"]);
    assert!(!ok && text.contains("error"), "{text}");
}

/// The design cache keys the explicit `--keywords` choice: a plain run
/// (`.v` as Verilog-2005, `int` a port name) must not serve a
/// `--keywords 1800-2023` run (where `int` is a type and the file does
/// not parse), nor a `-sv` run, from the same cache directory.
#[test]
fn cache_distinguishes_explicit_keywords() {
    let case = Case::new("cachekw");
    case.write(
        "dut.v",
        "module dut(input wire int, output wire o); assign o = int; endmodule\n\
         module top; reg i; wire o; dut u(.int(i), .o(o));\n\
           initial begin i = 1; #1 $display(\"o=%b\", o); end endmodule\n",
    );
    let (ok, text) = case.run_cached(&["-s", "top", "dut.v"]);
    assert!(ok && text.contains("o=1"), "{text}");
    let (ok, text) = case.run_cached(&["-s", "top", "--keywords", "1800-2023", "dut.v"]);
    assert!(!ok && text.contains("error"), "{text}");
    let (ok, text) = case.run_cached(&["-s", "top", "-sv", "dut.v"]);
    assert!(!ok && text.contains("error"), "{text}");
    // The plain entry still serves the plain run.
    let (ok, text) = case.run_cached(&["-s", "top", "dut.v"]);
    assert!(ok && text.contains("o=1"), "{text}");
}

/// An `include`d file takes its includer's mode, and the parse-error
/// hint names that mode: a `.svh` fragment with a SystemVerilog
/// construct included from a `.v` file fails with the `-sv` hint.
#[test]
fn include_parse_error_hints_sv() {
    let case = Case::new("includehint");
    case.write("frag.svh", "always_ff @(posedge clk) q <= 1;\n");
    case.write(
        "dut.v",
        "module top; reg clk; reg q;\n`include \"frag.svh\"\n\
           initial begin clk = 0; #1 clk = 1; end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.v"]);
    assert!(
        !ok && text.contains("1364-2005") && text.contains("pass -sv"),
        "{text}"
    );
    let (ok, text) = case.run(&["-s", "top", "-sv", "dut.v"]);
    assert!(ok, "{text}");
}

/// After a `.`, only a word a Verilog-1364 set frees is a name (§23.3.2,
/// §23.6): `u.int`/`.int(i)` name the legacy port, but `u.end` and
/// `.end(i)` are the "expected identifier" error, not a member named
/// `end` eating the enclosing construct.
#[test]
fn binding_name_rejects_always_reserved_words() {
    let case = Case::new("dotend");
    case.write(
        "dut.sv",
        "module dut(input wire i); endmodule\n\
         module top; reg i; dut u(.end(i)); endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "dut.sv"]);
    assert!(!ok && text.contains("expected identifier"), "{text}");
    case.write(
        "hier.sv",
        "module top; reg a; initial begin a = u.end; end endmodule\n",
    );
    let (ok, text) = case.run(&["-s", "top", "hier.sv"]);
    assert!(!ok && text.contains("expected identifier"), "{text}");
}
