//! The results file and exit status, end to end: assertion entries carry
//! their file and line (they were keyed by byte offset alone, so two files'
//! statements at the same offset merged into one entry), and an
//! `illegal_bins` hit fails a `--error-exit` run, and a labelled assertion
//! or cover site carries its label, and an assertion in an instance's
//! edge or `always_comb` block, or in a package subroutine or class
//! method, reports its own file and line.
use std::process::Command;

fn xezim() -> String {
    // Cargo names the binary it built for the integration tests.
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_cov_db_{}_{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Two files whose `assert` keywords sit at the same byte offset.
#[test]
fn assertion_entries_carry_file_and_line() {
    let d = scratch("assert");
    let a = d.join("m1.sv");
    let b = d.join("m2.sv");
    std::fs::write(&a, "module m1;\n  initial assert (1);\nendmodule\n").unwrap();
    std::fs::write(
        &b,
        "module m2;\n  initial assert (0);\nendmodule\nmodule top; m1 u1 (); m2 u2 (); endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .arg(&a)
        .arg(&b)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    let entry = |f: &std::path::Path, pass: u32, fail: u32| {
        format!(
            "{{\"file\": \"{}\", \"line\": 2, \"span_start\": 21, \"kind\": \"assert\", \"pass\": {}, \"fail\": {}}}",
            f.display(),
            pass,
            fail
        )
    };
    assert!(json.contains(&entry(&a, 1, 0)), "{json}");
    assert!(json.contains(&entry(&b, 0, 1)), "{json}");
    assert!(json.contains("\"assertion_sites\": 2"), "{json}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn illegal_bin_hit_fails_error_exit() {
    let d = scratch("illegal");
    let f = d.join("t.sv");
    std::fs::write(
        &f,
        "module t;\n  bit [1:0] s;\n  covergroup cg; cp : coverpoint s { bins ok = {[0:2]}; \
         illegal_bins bad = {3}; } endgroup\n  cg c = new();\n  initial begin s = 3; c.sample(); end\n\
         endmodule\n",
    )
    .unwrap();
    let run = |extra: &[&str]| {
        Command::new(xezim())
            .env("XEZIM_COV_DB", "/dev/null")
            .args(extra)
            .arg(&f)
            .output()
            .expect("run xezim")
    };
    let plain = run(&[]);
    assert_eq!(plain.status.code(), Some(0));
    let strict = run(&["--error-exit"]);
    assert_eq!(strict.status.code(), Some(1));
    let text = String::from_utf8_lossy(&strict.stdout);
    assert!(
        text.contains("Illegal bin hit at value 3: cg.cp.bad"),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// §16.5 / §16.14: `c_hit: cover property (...)` names the site. The
/// results file gives a labelled site's label as `name`, so a tool can match
/// cover points to a verification plan; an unlabelled site has no `name`.
#[test]
fn labelled_assertion_entries_carry_name() {
    let d = scratch("label");
    let f = d.join("tb_cov.sv");
    std::fs::write(
        &f,
        "module tb_cov;\n\
         \x20 logic clk=0; always #5 clk=~clk;\n\
         \x20 logic [1:0] s=0;\n\
         \x20 always @(posedge clk) s <= s+1;\n\
         \x20 c_hit: cover property (@(posedge clk) s==2);\n\
         \x20 c_miss: cover property (@(posedge clk) s==7);\n\
         \x20 a_lbl: assert property (@(posedge clk) s < 4);\n\
         \x20 cover property (@(posedge clk) s==1);\n\
         \x20 initial begin #60 $finish; end\n\
         endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .arg(&f)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    // Clock edges at 5..55 sample s = 0, 1, 2, 3, 0, 1. The span offset is
    // not pinned: an entry is matched by what precedes and follows it.
    let has = |name: &str, line: u32, kind: &str, pass: u32| {
        let head = format!(
            "{{{}\"file\": \"{}\", \"line\": {}, \"span_start\": ",
            name,
            f.display(),
            line
        );
        let tail = format!("\"kind\": \"{}\", \"pass\": {}, \"fail\": 0}}", kind, pass);
        json.lines()
            .map(|l| l.trim().trim_end_matches(','))
            .any(|l| l.starts_with(&head) && l.ends_with(&tail))
    };
    assert!(has("\"name\": \"c_hit\", ", 5, "cover", 1), "{json}");
    assert!(has("\"name\": \"c_miss\", ", 6, "cover", 0), "{json}");
    assert!(has("\"name\": \"a_lbl\", ", 7, "assert", 6), "{json}");
    assert!(has("", 8, "cover", 2), "{json}");
    assert_eq!(json.matches("\"name\": ").count(), 3, "{json}");
    assert!(json.contains("\"assertion_sites\": 4"), "{json}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Every labelled form names its site, not only a clocked concurrent item:
/// a module-level deferred assertion (`assert #0`, `assert final`, §16.4),
/// an unclocked `assert property`, and a labelled procedural statement
/// (§9.3.1), immediate or concurrent, which the parser hosts in a named
/// block. The unclocked property's entry also carries its file, line and
/// kind: it was keyed by a hash of a synthetic name and tagged `cover`.
#[test]
fn every_labelled_assertion_form_carries_name() {
    let d = scratch("forms");
    let f = d.join("tb_cov.sv");
    std::fs::write(
        &f,
        "module tb_cov;\n\
         \x20 logic clk=0; always #5 clk=~clk;\n\
         \x20 logic [1:0] s=0;\n\
         \x20 always @(posedge clk) s <= s+1;\n\
         \x20 c_hit:  cover  property (@(posedge clk) s==2);\n\
         \x20 a_def:  assert #0 (s < 4);\n\
         \x20 a_fin:  assert final (s < 4);\n\
         \x20 a_nck:  assert property (s < 4);\n\
         \x20 always @(posedge clk) begin\n\
         \x20   a_imm: assert (s < 4);\n\
         \x20   c_imm: cover (s == 1);\n\
         \x20   p_lbl: assert property (@(posedge clk) s < 4);\n\
         \x20 end\n\
         \x20 initial begin #60 $finish; end\n\
         endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .arg(&f)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    // Clock edges at 5..55 sample s = 0, 1, 2, 3, 0, 1.
    let has = |name: &str, line: u32, kind: &str, pass: u32, fail: u32| {
        let head = format!(
            "{{\"name\": \"{}\", \"file\": \"{}\", \"line\": {}, \"span_start\": ",
            name,
            f.display(),
            line
        );
        let tail = format!(
            "\"kind\": \"{}\", \"pass\": {}, \"fail\": {}}}",
            kind, pass, fail
        );
        json.lines()
            .map(|l| l.trim().trim_end_matches(','))
            .any(|l| l.starts_with(&head) && l.ends_with(&tail))
    };
    assert!(has("c_hit", 5, "cover", 1, 0), "{json}");
    // §16.4.3: module-level deferred assertions behave like always_comb and
    // re-evaluate at every change of `s` (7 sampling points here), unlike a
    // concurrent `assert property` (a_nck) which fires once per clock site.
    assert!(has("a_def", 6, "assert", 7, 0), "{json}");
    assert!(has("a_fin", 7, "assert", 7, 0), "{json}");
    assert!(has("a_nck", 8, "assert", 1, 0), "{json}");
    assert!(has("a_imm", 10, "assert", 6, 0), "{json}");
    assert!(has("c_imm", 11, "cover", 2, 4), "{json}");
    assert!(has("p_lbl", 12, "assert", 6, 0), "{json}");
    assert_eq!(json.matches("\"name\": ").count(), 7, "{json}");
    assert!(json.contains("\"assertion_sites\": 7"), "{json}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A labelled immediate assertion in an `initial` block keeps its label
/// under `--code-coverage` (§9.3.1, §16.3): the statement marker the
/// instrumentation adds beside it made the label's block look like two
/// statements, so the label was dropped (#586, reported by hernloh).
#[test]
fn labelled_assertions_keep_their_label_under_code_coverage() {
    let d = scratch("initial_lbl");
    let f = d.join("tb3.sv");
    std::fs::write(
        &f,
        "module tb3;\n\
         \x20 logic clk=0; always #5 clk=~clk;\n\
         \x20 logic [1:0] s=0, t=0;\n\
         \x20 always @(posedge clk) s <= s+1;\n\
         \x20 always @(posedge clk) begin m_lbl: assert (s<4); t <= s; end\n\
         \x20 initial begin one_lbl: assert (1); end\n\
         \x20 initial begin #1 after_lbl: assert (1); end\n\
         \x20 initial begin two_lbl: assert (1); #60 $finish; end\n\
         endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .args(["--code-coverage", "-s", "tb3"])
        .arg(&f)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    for (name, line) in [
        ("m_lbl", 5),
        ("one_lbl", 6),
        ("after_lbl", 7),
        ("two_lbl", 8),
    ] {
        let head = format!(
            "{{\"name\": \"{}\", \"file\": \"{}\", \"line\": {}, ",
            name,
            f.display(),
            line
        );
        assert!(
            json.lines().any(|l| l.trim().starts_with(&head)),
            "{name}: {json}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// Immediate, deferred and `always_comb` assertions of an instance whose
/// module sits in another file report that file and line (§16.3, §16.4,
/// §9.2.2.2). An edge block and a settled `always_comb` run outside any
/// process of their own, so they took the source file of whichever
/// process ran last (the clock generator, in another file again) and
/// mapped their byte offset into it. A top block keeps the top's file
/// while a submodule's process drives its clock.
#[test]
fn instance_assertions_in_another_file_carry_its_file_and_line() {
    let d = scratch("inst_file");
    let chk = d.join("chk.sv");
    let gen_f = d.join("gen.sv");
    let top = d.join("top.sv");
    std::fs::write(
        &chk,
        "module chk(input logic clk, input logic [3:0] q);\n\
        \x20 // line 2\n\
        \x20 // line 3\n\
        \x20 always @(posedge clk) a_imm : assert (q < 16);\n\
        \x20 always @(posedge clk) c_imm : cover (q == 2);\n\
        \x20 always @(posedge clk) a_def : assert #0 (q < 16);\n\
        \x20 always_comb c_comb : cover (q == 5);\n\
        endmodule\n",
    )
    .unwrap();
    std::fs::write(
        &gen_f,
        "module gen(output logic clk);\n\
        \x20 initial clk = 0;\n\
        \x20 always #5 clk = ~clk;\n\
        endmodule\n",
    )
    .unwrap();
    std::fs::write(
        &top,
        "module tb;\n\
        \x20 wire clk; logic [3:0] q = 0;\n\
        \x20 gen u_gen(.clk);\n\
        \x20 always @(posedge clk) q <= q + 1;\n\
        \x20 chk u_chk(.clk, .q);\n\
        \x20 always @(posedge clk) t_imm : assert (q < 16);\n\
        \x20 initial begin #100 $finish; end\n\
        endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .arg("--no-cache")
        .arg(&top)
        .arg(&chk)
        .arg(&gen_f)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    // Posedges at 5..95 sample q = 0..9; `always_comb` also runs at time 0.
    let has = |name: &str, f: &std::path::Path, line: u32, kind: &str, pass: u32, fail: u32| {
        let head = format!(
            "{{\"name\": \"{}\", \"file\": \"{}\", \"line\": {}, \"span_start\": ",
            name,
            f.display(),
            line
        );
        let tail = format!(
            "\"kind\": \"{}\", \"pass\": {}, \"fail\": {}}}",
            kind, pass, fail
        );
        json.lines()
            .map(|l| l.trim().trim_end_matches(','))
            .any(|l| l.starts_with(&head) && l.ends_with(&tail))
    };
    assert!(has("a_imm", &chk, 4, "assert", 10, 0), "{json}");
    assert!(has("c_imm", &chk, 5, "cover", 1, 9), "{json}");
    assert!(has("a_def", &chk, 6, "assert", 10, 0), "{json}");
    assert!(has("c_comb", &chk, 7, "cover", 1, 10), "{json}");
    assert!(has("t_imm", &top, 6, "assert", 10, 0), "{json}");
    assert_eq!(json.matches("\"name\": ").count(), 5, "{json}");
    assert!(json.contains("\"assertion_sites\": 5"), "{json}");
    let _ = std::fs::remove_dir_all(&d);
}

/// An `always_comb` cover of an instance whose module sits in another file
/// reports that file and line (§9.2.2.2, §16.3). The settle runs the block
/// as a comb entry outside any process, so every evaluation took the
/// testbench process's file and the cover's offset mapped into `top.sv`.
#[test]
fn instance_always_comb_cover_in_another_file_carries_its_file_and_line() {
    let d = scratch("comb_file");
    let cmb = d.join("cmb.sv");
    let top = d.join("top.sv");
    std::fs::write(
        &cmb,
        "module cmb(input logic [3:0] q);\n\
        \x20 // line 2\n\
        \x20 always_comb c_comb : cover (q == 5);\n\
        endmodule\n",
    )
    .unwrap();
    std::fs::write(
        &top,
        "module tb;\n\
        \x20 logic clk = 0; logic [3:0] q = 0;\n\
        \x20 always #5 clk = ~clk;\n\
        \x20 always @(posedge clk) q <= q + 1;\n\
        \x20 cmb u_cmb(.q);\n\
        \x20 initial begin #100 $finish; end\n\
        endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .arg("--no-cache")
        .arg(&top)
        .arg(&cmb)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    // Time 0 and the posedges at 5..95 evaluate q = 0..10; only q == 5 hits.
    let head = format!(
        "{{\"name\": \"c_comb\", \"file\": \"{}\", \"line\": 3, \"span_start\": ",
        cmb.display()
    );
    let tail = "\"kind\": \"cover\", \"pass\": 1, \"fail\": 10}";
    assert!(
        json.lines()
            .map(|l| l.trim().trim_end_matches(','))
            .any(|l| l.starts_with(&head) && l.ends_with(tail)),
        "{json}"
    );
    assert!(json.contains("\"assertion_sites\": 1"), "{json}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Immediate and deferred assertions in a package task, a package function
/// and a package class method report the package's file and line (§16.3,
/// §16.4, §26.2, #2034). They ran under the calling process, so they took
/// the caller's file and mapped their byte offset into it, a line of
/// `top.sv` that holds no assertion. `top.sv` is the longer file here, so
/// every package offset fits inside it.
#[test]
fn package_subroutine_assertions_carry_the_package_file_and_line() {
    let d = scratch("pkg_file");
    let pkg = d.join("pkg.sv");
    let top = d.join("top.sv");
    std::fs::write(
        &pkg,
        "package tp;\n\
        \x20 // line 2\n\
        \x20 task automatic chk(input int v); a_task : assert (v >= 0); endtask\n\
        \x20 function automatic void fn(int v); a_fn : assert #0 (v >= 0); endfunction\n\
        \x20 class C;\n\
        \x20   function void m(int v); a_cls : assert (v >= 0); endfunction\n\
        \x20 endclass\n\
        endpackage\n",
    )
    .unwrap();
    std::fs::write(
        &top,
        "module top;\n\
        \x20 import tp::*;\n\
        \x20 initial begin\n\
        \x20   C c = new;\n\
        \x20   chk(1);\n\
        \x20   fn(2);\n\
        \x20   c.m(3);\n\
        \x20 end\n\
        \x20 // padding so that every offset of pkg.sv falls inside this file\n\
        \x20 // padding so that every offset of pkg.sv falls inside this file\n\
        \x20 // padding so that every offset of pkg.sv falls inside this file\n\
        \x20 // padding so that every offset of pkg.sv falls inside this file\n\
        \x20 // padding so that every offset of pkg.sv falls inside this file\n\
        endmodule\n",
    )
    .unwrap();
    let db = d.join("cov.json");
    let out = Command::new(xezim())
        .env("XEZIM_COV_DB", &db)
        .arg("--no-cache")
        .arg(&pkg)
        .arg(&top)
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = std::fs::read_to_string(&db).expect("coverage file");
    let has = |name: &str, line: u32| {
        let head = format!(
            "{{\"name\": \"{}\", \"file\": \"{}\", \"line\": {}, \"span_start\": ",
            name,
            pkg.display(),
            line
        );
        let tail = "\"kind\": \"assert\", \"pass\": 1, \"fail\": 0}";
        json.lines()
            .map(|l| l.trim().trim_end_matches(','))
            .any(|l| l.starts_with(&head) && l.ends_with(tail))
    };
    assert!(has("a_task", 3), "{json}");
    assert!(has("a_fn", 4), "{json}");
    assert!(has("a_cls", 6), "{json}");
    assert!(json.contains("\"assertion_sites\": 3"), "{json}");
    let _ = std::fs::remove_dir_all(&d);
}
