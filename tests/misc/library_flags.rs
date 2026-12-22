//! Commercial-style library flags: `-v <file>`, `-y <dir>`, `+libext+<ext>`.
//!
//! `-v` was previously a no-op "verbose" flag (nothing consumed it); it now
//! carries its traditional meaning: a library FILE whose modules are
//! compiled only to satisfy unresolved instantiations and are never
//! top-module candidates. `+libext+` REPLACES the `-y` extension list
//! (default .v/.sv/.V), matching commercial tools. Both also work inside
//! `-f` filelists with filelist-relative paths.

use std::path::PathBuf;
use std::process::Command;

fn xezim_bin() -> PathBuf {
    // Cargo names the binary it built for the integration tests.
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_xezim"))
}

fn setup(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(
        dir.join("lib/dut.sv"),
        "module dut(output logic [3:0] y); assign y = 4'h7; endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib/dut3.vlib"),
        "module dut3(output logic [3:0] y); assign y = 4'h1; endmodule\n",
    )
    .unwrap();
    // Vendor-style lib file: the needed module plus an UNUSED one that
    // instantiates a missing cell (must not error, must not become a top).
    std::fs::write(
        dir.join("cells.v"),
        "module dutv(output logic o); assign o = 1; endmodule\n\
         module unused_vendor(output logic o); missing_cell u(.o(o)); endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top.sv"),
        "module top; wire [3:0] a; wire o;\n\
         dut u1(.y(a)); dutv u2(.o(o));\n\
         initial begin #1; if (a == 7 && o) $display(\"LIB_PASS\"); \
         else $display(\"LIB_FAIL\"); $finish; end endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top3.sv"),
        "module top3; wire [3:0] c; dut3 u(.y(c));\n\
         initial begin #1; if (c == 1) $display(\"EXT_PASS\"); $finish; end endmodule\n",
    )
    .unwrap();
}

fn run(dir: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new(xezim_bin())
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run xezim");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// `-v cells.v` + `-y lib`: dir module and lib-file module both resolve; the
/// unused vendor module referencing a missing cell must not break the run.
#[test]
fn v_file_and_y_dir_resolve_on_demand() {
    let dir = std::env::temp_dir().join("xezim_libflags_a");
    setup(&dir);
    let out = run(&dir, &["-v", "cells.v", "-y", "lib", "top.sv"]);
    assert!(out.contains("LIB_PASS"), "got:\n{}", out);
}

/// `+libext+.vlib` finds `.vlib` files — and REPLACES the default list, so a
/// `.sv` library file is then invisible (commercial semantics).
#[test]
fn libext_extends_and_replaces() {
    let dir = std::env::temp_dir().join("xezim_libflags_b");
    setup(&dir);
    let found = run(&dir, &["-y", "lib", "+libext+.vlib", "top3.sv"]);
    assert!(found.contains("EXT_PASS"), "got:\n{}", found);
    // .sv no longer searched when the list is replaced:
    let miss = run(
        &dir,
        &["-y", "lib", "+libext+.vlib", "-v", "cells.v", "top.sv"],
    );
    assert!(
        miss.contains("instantiated but not found"),
        "+libext must REPLACE the default extension list, got:\n{}",
        miss
    );
    // both extensions listed -> both resolve:
    let both = run(
        &dir,
        &["-y", "lib", "+libext+.vlib+.sv", "-v", "cells.v", "top.sv"],
    );
    assert!(both.contains("LIB_PASS"), "got:\n{}", both);
}

/// `-v` and `+libext+` inside a `-f` filelist, with filelist-relative paths.
#[test]
fn library_flags_inside_filelist() {
    let dir = std::env::temp_dir().join("xezim_libflags_c");
    setup(&dir);
    std::fs::write(
        dir.join("run.f"),
        "-v cells.v\n+libext+.sv\n-y lib\ntop.sv\n",
    )
    .unwrap();
    let out = run(&dir, &["-f", "run.f"]);
    assert!(out.contains("LIB_PASS"), "got:\n{}", out);
}

#[test]
fn incdir_does_not_enable_library_search() {
    let dir = std::env::temp_dir().join("xezim_incdir_not_libdir");
    let inc = dir.join("inc");
    std::fs::create_dir_all(&inc).unwrap();
    std::fs::write(inc.join("defs.svh"), "`define INCLUDED_VALUE 1'b1\n").unwrap();
    std::fs::write(
        inc.join("bad_syntax.v"),
        "module unreferenced_bad; THIS_IS_ILLEGAL !!! endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top.sv"),
        "`include \"defs.svh\"\nmodule top; initial if (`INCLUDED_VALUE) $finish; endmodule\n",
    )
    .unwrap();
    std::fs::write(dir.join("run.f"), "+incdir+inc\ntop.sv\n").unwrap();

    for args in [
        vec!["--compile", "+incdir+inc", "top.sv"],
        vec!["--compile", "-f", "run.f"],
    ] {
        let out = run(&dir, &args);
        assert!(
            out.contains("Elaboration successful"),
            "include lookup failed:\n{}",
            out
        );
        assert!(
            !out.contains("library file") && !out.contains("parse error"),
            "+incdir must not scan unreferenced source files:\n{}",
            out
        );
    }
}

/// A missing `-v` file is a clear error, not a silent ignore.
#[test]
fn missing_v_file_errors() {
    let dir = std::env::temp_dir().join("xezim_libflags_d");
    setup(&dir);
    let out = run(&dir, &["-v", "no_such_lib.v", "top.sv"]);
    assert!(out.contains("library file not found"), "got:\n{}", out);
}

/// `--module-timescale` must apply to modules loaded from a `-v` library file,
/// same as a primary-source module. Before this, a `-v` module kept raw
/// tick-unit delays (adopted after the primary delay-rewrite), so the same
/// module scaled differently depending on how it was loaded.
#[test]
fn module_timescale_applies_to_v_library_modules() {
    let dir = std::env::temp_dir().join("xezim_libflags_ts");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("libc.v"),
        "module libcell;\n  initial #100 $display(\"CT=%0t\", $time);\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("t.sv"),
        "module top; libcell u(); initial #100000 $finish; endmodule\n",
    )
    .unwrap();
    // #100 in a 1ns/1ps module = 100000 ps.
    let via_v = run(
        &dir,
        &["-v", "libc.v", "--module-timescale", "1ns/1ps", "t.sv"],
    );
    assert!(
        via_v.contains("CT=100000"),
        "-v module must get --module-timescale:\n{}",
        via_v
    );
    // Same module as a primary source — must agree.
    let reg = run(&dir, &["--module-timescale", "1ns/1ps", "t.sv", "libc.v"]);
    assert!(
        reg.contains("CT=100000"),
        "regular source baseline:\n{}",
        reg
    );
}

/// §3.14, §22.7: library definitions retain their own directive, and their
/// finer precision must be known before scaling the primary design's delays.
#[test]
fn library_timescale_sets_delays_and_global_precision() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("library_timescale_1632");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("child.v"), r#"`timescale 1ps/1fs
module child(input clk, output reg constant_nba, variable_nba, blocking);
  integer d = 218;
  always @(posedge clk) constant_nba <= #218 1'b1;
  always @(posedge clk) variable_nba <= #(d) 1'b1;
  always @(posedge clk) #218.25 blocking = 1;
endmodule
"#).unwrap();
    std::fs::write(dir.join("top.v"), r#"`timescale 1ns/1ns
module top;
  reg clk = 0;
  wire a,b,c;
  child u(clk,a,b,c);
  initial begin #1 clk=1; #1 $printtimescale(top.u); $finish; end
  always @(posedge a) $display("constant %.2f", $realtime*1000);
  always @(posedge b) $display("variable %.2f", $realtime*1000);
  always @(posedge c) $display("blocking %.2f", $realtime*1000);
endmodule
"#).unwrap();
    for args in [
        &["-v", "child.v", "top.v"][..],
        &["-y", ".", "top.v"][..],
        &["child.v", "top.v"][..],
    ] {
        let output = run(&dir, args);
        for line in ["constant 1218.00", "variable 1218.00", "blocking 1218.25", "1ps / 1fs"] {
            assert!(output.contains(line), "{args:?}: {output}");
        }
    }
}

/// #937: a library file supplies modules, not packages. A package the `-v`
/// file declares (here through an `include`) is not compiled, so the adopted
/// module's `import` of it is an error at that import, in the library file,
/// with a note saying where the package was declared. It was an undeclared
/// name inside the module, reported at a line of the primary file.
#[test]
fn v_file_package_is_not_compiled_and_its_import_says_so() {
    let dir = std::env::temp_dir().join("xezim_libflags_pkg937");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib_pkg.h"),
        "package LIB_PKG;\n  localparam int P_ADD = 4;\nendpackage\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.v"),
        "`include \"lib_pkg.h\"\n\
         module child(input wire [3:0] din, output reg [3:0] dout);\n\
         \x20 import LIB_PKG::*;\n\
         \x20 always @* dout = din + P_ADD;\n\
         endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top.v"),
        "module top;\n  reg [3:0] din = 1;\n  wire [3:0] dout;\n\
         \x20 child u(.din(din), .dout(dout));\n\
         \x20 initial begin #1 $display(\"dout=%0d\", dout); $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top_import.v"),
        "module top;\n  import LIB_PKG::*;\n\
         \x20 initial begin $display(\"P=%0d\", P_ADD); $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::write(dir.join("pkg.sv"), "`include \"lib_pkg.h\"\n").unwrap();

    let out = run(&dir, &["-sv", "+incdir+.", "-v", "lib.v", "top.v"]);
    assert!(out.contains("Package 'LIB_PKG' not found"), "got:\n{}", out);
    assert!(
        out.contains("lib.v:3:"),
        "the error names the import:\n{}",
        out
    );
    assert!(
        out.contains("declared at lib_pkg.h:1:") && out.contains("library file"),
        "the note names the declaration:\n{}",
        out
    );
    assert!(!out.contains("Undeclared identifier"), "got:\n{}", out);
    assert!(!out.contains("dout="), "got:\n{}", out);

    // The top module's own import of it gets the same note.
    let out = run(&dir, &["-sv", "+incdir+.", "-v", "lib.v", "top_import.v"]);
    assert!(out.contains("Package 'LIB_PKG' not found"), "got:\n{}", out);
    assert!(out.contains("declared at lib_pkg.h:1:"), "got:\n{}", out);

    // Compiled as a source file, the package serves the adopted module.
    let out = run(&dir, &["-sv", "+incdir+.", "-v", "lib.v", "pkg.sv", "top.v"]);
    assert!(out.contains("dout=5"), "got:\n{}", out);
}

/// #937: an error inside a module adopted from a `-v` file names a line of
/// that file, not of the primary file the byte offset also fits.
#[test]
fn v_file_module_error_names_the_library_file() {
    let dir = std::env::temp_dir().join("xezim_libflags_loc937");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("cells.v"),
        "// cell library\n\n\
         module lcell(output reg [3:0] q);\n\
         \x20 initial q = no_such_name;\n\
         endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top.v"),
        "module top;\n  wire [3:0] q;\n  lcell u(.q(q));\n\
         \x20 initial begin #1 $display(\"q=%0d\", q); $finish; end\nendmodule\n",
    )
    .unwrap();
    let out = run(&dir, &["-v", "cells.v", "top.v"]);
    assert!(
        out.contains("Undeclared identifier 'no_such_name'"),
        "got:\n{}",
        out
    );
    assert!(out.contains("cells.v:4:"), "got:\n{}", out);
    assert!(!out.contains("top.v:"), "got:\n{}", out);
}

/// #937: `--relax-library-packages` compiles the packages a `-v` file
/// declares, as if the file were also a source file, so an adopted module's
/// import of one and the top module's import both resolve. A package a source
/// file declares wins over a library file's of the same name. Without the
/// switch the import stays an error (see above).
#[test]
fn relax_library_packages_compiles_v_file_packages() {
    let dir = std::env::temp_dir().join("xezim_libflags_relax937");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.v"),
        "package LIB_PKG;\n  localparam int P_ADD = 4;\n\
         \x20 class C #(int W = 2); static function int f(); return W * 10; endfunction endclass\n\
         endpackage\n\
         module child(input wire [3:0] din, output reg [3:0] dout);\n\
         \x20 import LIB_PKG::*;\n\
         \x20 always @* dout = din + P_ADD;\n\
         endmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("top.v"),
        "module top;\n  reg [3:0] din = 1;\n  wire [3:0] dout;\n\
         \x20 child u(.din(din), .dout(dout));\n\
         \x20 initial begin #1 $display(\"dout=%0d f=%0d\", dout, LIB_PKG::C#(3)::f()); \
         $finish; end\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("own_pkg.sv"),
        "package LIB_PKG;\n  localparam int P_ADD = 7;\n\
         \x20 class C #(int W = 2); static function int f(); return W; endfunction endclass\n\
         endpackage\n",
    )
    .unwrap();

    let out = run(
        &dir,
        &["-sv", "--relax-library-packages", "-v", "lib.v", "top.v"],
    );
    assert!(out.contains("dout=5 f=30"), "got:\n{}", out);
    assert!(!out.contains("not found"), "got:\n{}", out);

    let out = run(
        &dir,
        &[
            "-sv",
            "--relax-library-packages",
            "-v",
            "lib.v",
            "own_pkg.sv",
            "top.v",
        ],
    );
    assert!(out.contains("dout=8 f=3"), "got:\n{}", out);

    let out = run(&dir, &["-sv", "-v", "lib.v", "top.v"]);
    assert!(out.contains("Package 'LIB_PKG' not found"), "got:\n{}", out);
    assert!(out.contains("--relax-library-packages"), "got:\n{}", out);
}
