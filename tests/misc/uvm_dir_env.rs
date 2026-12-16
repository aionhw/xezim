//! `-uvm` with `XEZIM_UVM_DIR` (src/uvm_dir.rs): the UVM library is added to
//! the design only when `-uvm` is given, in every mode. The path logic is
//! tested directly by including the binary's module source; the command line
//! is tested on a small stand-in UVM tree and once on the real library.

use std::path::{Path, PathBuf};
use std::process::Command;

#[allow(dead_code)]
#[path = "../../src/uvm_dir.rs"]
mod uvm_dir;

use uvm_dir::{UvmDirAction, apply_uvm_dir, resolve_uvm_src};

fn xezim() -> String {
    // Cargo names the binary it built for the integration tests.
    env!("CARGO_BIN_EXE_xezim").to_string()
}

/// A fresh scratch directory per test (tests run in parallel).
fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_uvm_dir_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A stand-in UVM `src` directory at `src`: a `uvm_pkg` with one function
/// and a `uvm_macros.svh` with one macro, enough to tell that both the
/// package and the include directory were added.
fn mini_uvm_src(src: &Path, tag: &str) {
    write(
        &src.join("uvm_pkg.sv"),
        &format!(
            "package uvm_pkg;\n  function automatic string uvm_hello();\n    return \"{}\";\n  endfunction\nendpackage\n",
            tag
        ),
    );
    write(&src.join("uvm_macros.svh"), "`define UVM_MINI_MACRO 7\n");
}

const TB: &str = r#"`include "uvm_macros.svh"
module tb;
  import uvm_pkg::*;
  initial $display("T|%s|%0d", uvm_hello(), `UVM_MINI_MACRO);
endmodule
"#;

/// Run xezim in `dir` with `XEZIM_UVM_DIR` = `uvm_dir` (unset when None)
/// and no `XEZIM_UVM_VERSION`; returns (exit code, stdout, stderr).
fn run(dir: &Path, uvm_dir: Option<&Path>, args: &[&str]) -> (i32, String, String) {
    let mut c = Command::new(xezim());
    c.current_dir(dir)
        .args(args)
        .env_remove("XEZIM_UVM_VERSION");
    match uvm_dir {
        Some(u) => c.env("XEZIM_UVM_DIR", u),
        None => c.env_remove("XEZIM_UVM_DIR"),
    };
    let out = c.output().expect("run xezim");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn resolver_accepts_src_release_root_and_multi_release_checkout() {
    let d = scratch("resolve");
    // A `src` directory and a release root.
    mini_uvm_src(&d.join("rel/src"), "rel");
    assert_eq!(
        resolve_uvm_src(&d.join("rel/src"), None).unwrap(),
        d.join("rel/src")
    );
    assert_eq!(
        resolve_uvm_src(&d.join("rel"), None).unwrap(),
        d.join("rel/src")
    );
    // A multi-release checkout: newest present by default, or the one asked.
    mini_uvm_src(&d.join("multi/1.2/src"), "1.2");
    mini_uvm_src(&d.join("multi/1800.2-2017/src"), "2017");
    assert_eq!(
        resolve_uvm_src(&d.join("multi"), None).unwrap(),
        d.join("multi/1800.2-2017/src")
    );
    assert_eq!(
        resolve_uvm_src(&d.join("multi"), Some("1.2")).unwrap(),
        d.join("multi/1.2/src")
    );
    // Errors name where they looked.
    let e = resolve_uvm_src(&d.join("multi"), Some("1.1d")).unwrap_err();
    assert!(e.contains("1.1d"), "{}", e);
    let e = resolve_uvm_src(&d.join("nowhere"), None).unwrap_err();
    assert!(e.contains("no uvm_pkg.sv"), "{}", e);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn apply_adds_only_with_the_flag() {
    let d = scratch("apply");
    mini_uvm_src(&d.join("u/src"), "u");
    let u = d.join("u");
    let us = u.to_str().unwrap();
    let base = || (vec!["tb.sv".to_string()], vec!["inc".to_string()]);

    // No -uvm: nothing, even with the variable set.
    let (mut f, mut i) = base();
    assert_eq!(
        apply_uvm_dir(false, Some(us), None, &mut f, &mut i),
        UvmDirAction::NotRequested
    );
    assert_eq!((f, i), base());

    // -uvm: the package first, the include directory after the user's.
    let (mut f, mut i) = base();
    let src = u.join("src");
    assert_eq!(
        apply_uvm_dir(true, Some(us), None, &mut f, &mut i),
        UvmDirAction::Added(src.clone())
    );
    assert_eq!(
        f,
        vec![
            src.join("uvm_pkg.sv").to_string_lossy().into_owned(),
            "tb.sv".to_string()
        ]
    );
    assert_eq!(
        i,
        vec!["inc".to_string(), src.to_string_lossy().into_owned()]
    );

    // -uvm with uvm_pkg.sv already in the list: left alone.
    let mut f = vec!["/x/uvm_pkg.sv".to_string(), "tb.sv".to_string()];
    let mut i = Vec::new();
    assert_eq!(
        apply_uvm_dir(true, Some(us), None, &mut f, &mut i),
        UvmDirAction::AlreadySupplied
    );
    assert_eq!(f.len(), 2);
    assert!(i.is_empty());

    // -uvm without a usable variable: an error that says why.
    for v in [None, Some("")] {
        let (mut f, mut i) = base();
        match apply_uvm_dir(true, v, None, &mut f, &mut i) {
            UvmDirAction::Error(e) => assert!(e.contains("XEZIM_UVM_DIR"), "{}", e),
            other => panic!("expected an error, got {:?}", other),
        }
    }
    let (mut f, mut i) = base();
    match apply_uvm_dir(
        true,
        Some(d.join("nowhere").to_str().unwrap()),
        None,
        &mut f,
        &mut i,
    ) {
        UvmDirAction::Error(e) => assert!(e.contains("no uvm_pkg.sv"), "{}", e),
        other => panic!("expected an error, got {:?}", other),
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn uvm_flag_adds_the_library_for_compile_and_simulation() {
    let d = scratch("cli");
    mini_uvm_src(&d.join("uvm/src"), "mini");
    write(&d.join("tb.sv"), TB);
    let u = d.join("uvm");

    // Simulation, with -uvm on the command line and with --uvm.
    for flag in ["-uvm", "--uvm"] {
        let (rc, out, err) = run(&d, Some(&u), &[flag, "tb.sv"]);
        assert_eq!(rc, 0, "{}: stdout:\n{}\nstderr:\n{}", flag, out, err);
        assert!(
            out.contains("T|mini|7"),
            "{}: stdout:\n{}\nstderr:\n{}",
            flag,
            out,
            err
        );
    }
    // Compile only.
    let (rc, out, err) = run(&d, Some(&u), &["--compile", "-uvm", "tb.sv"]);
    assert_eq!(rc, 0, "stdout:\n{}\nstderr:\n{}", out, err);
    // -uvm inside an args file.
    write(&d.join("run.f"), "-uvm\ntb.sv\n");
    let (rc, out, err) = run(&d, Some(&u), &["-f", "run.f"]);
    assert_eq!(rc, 0, "stdout:\n{}\nstderr:\n{}", out, err);
    assert!(
        out.contains("T|mini|7"),
        "stdout:\n{}\nstderr:\n{}",
        out,
        err
    );
    // --dump-files-list shows the added package and include directory.
    let (_, out, _) = run(
        &d,
        Some(&u),
        &["--compile", "--dump-files-list", "-uvm", "tb.sv"],
    );
    let src = u.join("src");
    assert!(
        out.contains(&src.join("uvm_pkg.sv").to_string_lossy().into_owned()),
        "{}",
        out
    );
    assert!(out.contains("include dir(s)"), "{}", out);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn without_the_flag_or_the_variable_nothing_is_added() {
    let d = scratch("noflag");
    mini_uvm_src(&d.join("uvm/src"), "mini");
    write(&d.join("tb.sv"), TB);
    let u = d.join("uvm");

    // The variable alone does nothing: the include cannot be found.
    let (rc, out, err) = run(&d, Some(&u), &["tb.sv"]);
    assert_ne!(rc, 0, "stdout:\n{}\nstderr:\n{}", out, err);
    assert!(!out.contains("T|mini"), "stdout:\n{}", out);

    // -uvm without the variable is an error that names it.
    let (rc, _, err) = run(&d, None, &["-uvm", "tb.sv"]);
    assert_eq!(rc, 1, "stderr:\n{}", err);
    assert!(err.contains("-uvm needs XEZIM_UVM_DIR"), "stderr:\n{}", err);

    // -uvm with a directory that holds no UVM.
    let (rc, _, err) = run(&d, Some(&d.join("nowhere")), &["-uvm", "tb.sv"]);
    assert_eq!(rc, 1, "stderr:\n{}", err);
    assert!(err.contains("no uvm_pkg.sv"), "stderr:\n{}", err);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn uvm_flag_respects_a_user_supplied_package() {
    let d = scratch("own");
    mini_uvm_src(&d.join("uvm/src"), "from-env");
    mini_uvm_src(&d.join("own"), "own");
    write(&d.join("tb.sv"), TB);
    let (rc, out, err) = run(
        &d,
        Some(&d.join("uvm")),
        &["-uvm", "-I", "own", "own/uvm_pkg.sv", "tb.sv"],
    );
    assert_eq!(rc, 0, "stdout:\n{}\nstderr:\n{}", out, err);
    assert!(
        out.contains("T|own|7"),
        "stdout:\n{}\nstderr:\n{}",
        out,
        err
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The real UVM checkout, found as the UVM integration tests find it.
fn real_uvm_checkout() -> PathBuf {
    if let Ok(d) = std::env::var("XEZIM_UVM_DIR") {
        return PathBuf::from(d);
    }
    let sibling = Path::new("../UVM");
    if sibling.join("1.2/src/uvm_pkg.sv").exists() {
        return sibling.canonicalize().expect("canonicalize ../UVM");
    }
    let target = Path::new("target/uvm-checkout");
    if !target.join("1.2/src/uvm_pkg.sv").exists() {
        let ok = Command::new("git")
            .args(["clone", "--depth", "1", "https://github.com/nitronis/UVM"])
            .arg(target)
            .status()
            .is_ok_and(|s| s.success());
        assert!(
            ok,
            "cloning https://github.com/nitronis/UVM failed (set XEZIM_UVM_DIR)"
        );
    }
    target
        .canonicalize()
        .expect("canonicalize target/uvm-checkout")
}

#[test]
fn uvm_flag_runs_a_real_uvm_test() {
    let d = scratch("real");
    write(
        &d.join("tb.sv"),
        r#"`include "uvm_macros.svh"
import uvm_pkg::*;
class hello_test extends uvm_test;
  `uvm_component_utils(hello_test)
  function new(string name, uvm_component parent);
    super.new(name, parent);
  endfunction
  task run_phase(uvm_phase phase);
    phase.raise_objection(this);
    #10 `uvm_info("HELLO", "hello from -uvm", UVM_LOW)
    phase.drop_objection(this);
  endtask
endclass
module tb;
  initial run_test();
endmodule
"#,
    );
    let mut c = Command::new(xezim());
    c.current_dir(&d)
        .args([
            "-uvm",
            "-D",
            "UVM_NO_DPI",
            "tb.sv",
            "+UVM_TESTNAME=hello_test",
        ])
        .env("XEZIM_UVM_DIR", real_uvm_checkout())
        .env("XEZIM_UVM_VERSION", "1800.2-2017");
    let out = c.output().expect("run xezim");
    let (so, se) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout:\n{}\nstderr:\n{}",
        so,
        se
    );
    assert!(
        so.contains("hello from -uvm"),
        "stdout:\n{}\nstderr:\n{}",
        so,
        se
    );
    assert!(so.contains("UVM_ERROR :    0"), "stdout:\n{}", so);
    let _ = std::fs::remove_dir_all(&d);
}

/// IEEE 1800-2023 §13.4 and §13.5.4: the declaration supplies the body and
/// binds named/default arguments, even when an unrelated library uses its name.
#[test]
fn user_function_names_do_not_select_library_implementations() {
    let sim = xezim::simulate(
        r#"
package p;
  function int unsigned uvm_oneway_hash(string text, int unsigned seed = 17);
    return text.len() + seed;
  endfunction
endpackage

module top;
  initial begin
    $display("T|%0d %0d %0d", p::uvm_oneway_hash("abc"),
      p::uvm_oneway_hash("abc", 10), p::uvm_oneway_hash(.seed(10), .text("abc")));
    $finish;
  end
endmodule
"#,
        10,
    )
    .expect("simulate");
    assert!(sim.output.iter().any(|out| out.message == "T|20 13 13"));
}

#[test]
fn user_signals_keep_their_declared_values_and_wait_dependencies() {
    let sim = xezim::simulate(
        r#"
module top;
  int UVM_ACTIVE = 0;
  localparam int UVM_PASSIVE = 7;
  initial #2 UVM_ACTIVE = 4;
  initial begin
    wait (UVM_ACTIVE == 4);
    $display("T|%0d %0d %0t", UVM_ACTIVE, UVM_PASSIVE, $time);
    $finish;
  end
endmodule
"#,
        10,
    )
    .expect("simulate");
    assert!(sim.output.iter().any(|out| out.message == "T|4 7 2"));
}

/// IEEE 1800-2023 §8.10 and §13.5. The method body controls recursion, and
/// each invocation evaluates its input argument once.
#[test]
fn register_method_uses_regular_argument_binding_and_recursion() {
    let sim = xezim::simulate(
        r#"
module top;
  int evaluations;
  function automatic int actual_value();
    evaluations++;
    return 5;
  endfunction
  class recorder;
    int calls;
    function int register(int value);
      calls++;
      if (calls == 1) return this.register(value) + 1;
      return value;
    endfunction
  endclass
  initial begin
    recorder r = new();
    int result = r.register(actual_value());
    $display("T|register %0d %0d %0d", result, r.calls, evaluations);
  end
endmodule
"#,
        10,
    )
    .expect("simulate");
    assert!(
        sim.output
            .iter()
            .any(|out| out.message == "T|register 6 2 1")
    );
}

/// IEEE 1800-2023 §6.18 and §8.25. A class-local typedef used as a type
/// argument resolves to its declared target with the enclosing parameters.
#[test]
fn this_type_typedef_resolves_to_its_declared_specialization() {
    let sim = xezim::simulate(
        r#"
class packet #(int N = 2);
  static function int width(); return N; endfunction
endclass
class endpoint #(type T = packet#(2));
  static function int read(); return T::width(); endfunction
endclass
class driver #(int N = 3);
  typedef packet#(N) this_type;
  typedef endpoint#(this_type) route;
  static function int width(); return 99; endfunction
  static function int read(); return route::read(); endfunction
endclass
typedef driver#(17) active_driver;
class caller;
  typedef packet#(5) this_type;
  static function int read(); return active_driver::route::read(); endfunction
endclass
module top;
  initial $display("T|typedef %0d %0d", active_driver::read(), caller::read());
endmodule
"#,
        10,
    )
    .expect("simulate");
    assert!(
        sim.output
            .iter()
            .any(|out| out.message == "T|typedef 17 17")
    );
}

/// IEEE 1800.2-2020 §9.8 and Annex B.3.2. Compile Accellera's released
/// SystemVerilog sources with their normal DPI imports and run their bodies.
#[test]
#[ignore = "requires the Accellera 2020.3.2 release in XEZIM_UVM_DIR"]
fn accellera_2020_3_2_runs_its_systemverilog() {
    let release = PathBuf::from(std::env::var_os("XEZIM_UVM_DIR").expect("set XEZIM_UVM_DIR"));
    let src = resolve_uvm_src(&release, None)
        .expect("find Accellera 2020.3.2 src")
        .canonicalize()
        .expect("canonicalize source directory");
    let compat = src.parent().expect("release root").join("compat");
    let work = scratch("accellera_2020_3_2");
    write(
        &work.join("top.sv"),
        r#"
`timescale 1ns/1ns
package tb;
  import uvm_pkg::*;
  `include "uvm_macros.svh"

  class packet extends uvm_sequence_item;
    `uvm_object_utils(packet)
    function new(string name="packet"); super.new(name); endfunction
  endclass

  typedef uvm_sequencer #(packet) packet_sequencer_t;

  class seq_lib extends uvm_sequence_library #(packet);
    `uvm_object_utils(seq_lib)
    `uvm_sequence_library_utils(seq_lib)
    function new(string name="seq_lib");
      super.new(name);
      init_sequence_library();
    endfunction
  endclass

  class seq extends uvm_sequence #(packet);
    `uvm_object_utils(seq)
    `uvm_add_to_seq_lib(seq, seq_lib)
    function new(string name="seq"); super.new(name); endfunction
    task body();
      `uvm_info("SEQ", "sequence body ran", UVM_NONE)
    endtask
  endclass

  class smoke extends uvm_test;
    `uvm_component_utils(smoke)
    packet_sequencer_t q;
    function new(string name, uvm_component parent); super.new(name, parent); endfunction
    function void build_phase(uvm_phase phase);
      super.build_phase(phase);
      q = packet_sequencer_t::type_id::create("q", this);
    endfunction
    task run_phase(uvm_phase phase);
      seq_lib lib = seq_lib::type_id::create("lib", this);
      seq s = seq::type_id::create("s", this);
      uvm_object_wrapper types[$];
      phase.raise_objection(this);
      lib.get_sequences(types);
      $display("T|sequences=%0d", types.size());
      $display("T|sequencer=%b", q != null && q.seq_item_export != null);
      s.start(q);
      #1;
      phase.drop_objection(this);
    endtask
  endclass
endpackage

module top;
  import uvm_pkg::*;
  import tb::*;
  initial begin
    uvm_compat_pkg::uvm_compat_packer legacy = new();
    uvm_packer packer = legacy;
    bit stream[];
    packer.flush();
    packer.pack_field_int(8'ha6, 8);
    packer.get_packed_bits(stream);
    $display("T|packed=%0d %b%b", stream.size(), stream[0], stream[1]);
    $display("T|hash=%08h %08h", uvm_oneway_hash("abc", 10),
      uvm_oneway_hash(.seed(10), .string_in("abc")));
    run_test("smoke");
  end
endmodule
"#,
    );
    let out = Command::new(xezim())
        .current_dir(&work)
        .args([
            "--no-cache",
            "--error-exit",
            "--max-time",
            "100",
            "-s",
            "top",
            "-I",
        ])
        .arg(&src)
        .arg("-I")
        .arg(&compat)
        .arg(src.join("uvm_pkg.sv"))
        .arg(compat.join("uvm_compat_pkg.sv"))
        .args(["top.sv", "+seed=1"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&work);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    for expected in [
        "Accellera:1800.2:UVM:2020.3.2",
        "T|packed=8 10",
        "T|hash=ac24824d ac24824d",
        "T|sequences=1",
        "T|sequencer=1",
        "[SEQ] sequence body ran",
        "UVM_ERROR :    0",
        "UVM_FATAL :    0",
        "Simulation finished at time 1 ($finish called)",
    ] {
        assert!(
            stdout.contains(expected),
            "missing {expected}\n{stdout}\n{stderr}"
        );
    }
}
