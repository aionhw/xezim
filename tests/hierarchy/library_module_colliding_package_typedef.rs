//! §26.3 + §23.3.2 — a module adopted from a `-y`/`-v` library file that
//! wildcard-imports a package whose typedef name another package also declares.
//!
//! The colliding-name qualification pass (`qualify_colliding_package_types`)
//! ran on the explicit sources only, before library resolution. An adopted
//! module kept the bare typedef name; the design-wide hoisted type table
//! resolves that to whichever package hoisted last (or misses), so the port
//! silently fell back to 32 bits — a 73-bit struct port truncated without an
//! error. The identical module handed over as an ordinary source resolved
//! correctly, which is what made this look like a port bug rather than an
//! ordering one.
//!
//! Fixed by qualifying each adopted definition with the primary design's
//! collision info before `scope_tree::adopt`. A genuinely ambiguous reference
//! (wildcard imports of BOTH packages) must still error — pinned below, so a
//! fix that merely silenced the diagnostic would not pass.

use std::process::Command;

fn xezim_bin() -> std::path::PathBuf {
    // Cargo names the binary it built for the integration tests.
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_xezim"))
}

const PKGS: &str = r#"
package p1;
  typedef struct packed { logic [72:0] x; } flit_t;
endpackage
package p2;
  typedef struct packed { logic [72:0] x; } flit_t;
endpackage
"#;

const DUT: &str = r#"
module dut import p1::*;
  (output wire flit_t o);
  assign o = '1;
  initial begin
    if ($bits(o) != 73) $display("FAIL dut port width %0d", $bits(o));
    else $display("PASS dut port width");
  end
endmodule
"#;

const AMBIG: &str = r#"
module dut import p1::*; import p2::*;
  (output wire flit_t o);
  assign o = '1;
endmodule
"#;

const TB: &str = r#"
module top;
  wire [72:0] w;
  dut u(.o(w));
  initial begin
    #1;
    if (w !== {73{1'b1}}) $display("FAIL top readback %h", w);
    else $display("PASS top readback");
    $finish;
  end
endmodule
"#;

/// The port resolves to the importing package's 73-bit struct whether the
/// module arrives as a `-y` library directory hit, a `-v` library file, or an
/// ordinary source file (§26.3: a wildcard import binds the names of the
/// package it names; another package's same-named typedef is not in scope).
#[test]
fn library_module_colliding_package_typedef_resolves() {
    let dir = std::env::temp_dir().join("xezim_lib_colliding_pkg_typedef");
    let libdir = dir.join("lib");
    std::fs::create_dir_all(&libdir).expect("mkdir");
    let pkgs = dir.join("pkgs.sv");
    let tb = dir.join("top.sv");
    let dut_src = dir.join("dut.sv");
    let dut_lib = libdir.join("dut.sv");
    std::fs::write(&pkgs, PKGS).expect("write pkgs");
    std::fs::write(&tb, TB).expect("write tb");
    std::fs::write(&dut_src, DUT).expect("write dut source");
    std::fs::write(&dut_lib, DUT).expect("write dut library");

    for mode in ["y", "v", "src"] {
        let mut cmd = Command::new(xezim_bin());
        cmd.arg("--simulate").arg("-s").arg("top").arg(&pkgs).arg(&tb);
        match mode {
            "y" => {
                cmd.arg("-y").arg(&libdir);
            }
            "v" => {
                cmd.arg("-v").arg(&dut_lib);
            }
            _ => {
                cmd.arg(&dut_src);
            }
        }
        let out = cmd.output().expect("run xezim");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            combined.contains("PASS dut port width"),
            "mode {mode}: port width check missing:\n{combined}"
        );
        assert!(
            combined.contains("PASS top readback"),
            "mode {mode}: readback check missing:\n{combined}"
        );
        assert!(
            !combined.contains("FAIL"),
            "mode {mode}: self-check failed:\n{combined}"
        );
        assert!(
            !combined.contains("port width mismatch"),
            "mode {mode}: width mismatch warning:\n{combined}"
        );
    }
}

/// A wildcard import of BOTH colliding packages is genuinely ambiguous
/// (§26.3) and must still be reported when the module comes from a library.
#[test]
fn library_module_ambiguous_import_still_errors() {
    let dir = std::env::temp_dir().join("xezim_lib_colliding_pkg_ambig");
    let libdir = dir.join("lib");
    std::fs::create_dir_all(&libdir).expect("mkdir");
    let pkgs = dir.join("pkgs.sv");
    let tb = dir.join("top.sv");
    std::fs::write(&pkgs, PKGS).expect("write pkgs");
    std::fs::write(&tb, TB).expect("write tb");
    std::fs::write(libdir.join("dut.sv"), AMBIG).expect("write ambig dut");
    let out = Command::new(xezim_bin())
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(&pkgs)
        .arg(&tb)
        .arg("-y")
        .arg(&libdir)
        .output()
        .expect("run xezim");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        combined.contains("more than one wildcard-imported package"),
        "ambiguous import must still error:\n{combined}"
    );
}
