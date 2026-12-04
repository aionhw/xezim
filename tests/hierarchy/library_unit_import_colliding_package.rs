//! §3.12.1, §26.3: a `-y`/`-v` library file is a compilation unit of its own,
//! and an import at its top makes a package's names visible in the
//! definitions that follow it. When two packages declare the name, an adopted
//! definition must still read the package its file imports, as the same
//! definition does as an ordinary source file (#1779).
//!
//! The colliding-name qualification of an adopted definition did not see its
//! file's unit-scope imports: a file with just `import p1::*;` before its
//! module kept the bare name and the port took a 32-bit fallback, and with a
//! unit-scope typedef as well the name was reported as undeclared. The two
//! packages here give the name different widths, so reading the wrong
//! package shows as well.
//! Expected values are those of the reference simulator on the same sources
//! as one file.

const PKGS: &str = "\
package p1;
  typedef struct packed { logic [72:0] x; } flit_t;
  typedef enum logic [2:0] {RED=1, GRN=2} col_t;
  parameter int W = 9;
endpackage
package p2;
  typedef struct packed { logic [10:0] x; } flit_t;
  typedef enum logic [5:0] {RED=7, BLU=8} col_t;
  parameter int W = 17;
endpackage
";

const TB: &str = "\
module top;
  wire [72:0] w;
  dut u(.o(w));
  initial begin #1; $display(\"T|top w=%h\", w); $finish; end
endmodule
";

/// Run `top` with `dut` from `lib_file` delivered by `flag` (`-y` takes the
/// file's directory, `-v` the file itself).
fn run(case: &str, flag: &str, lib_src: &str) -> String {
    let dir =
        std::env::temp_dir().join(format!("xz_lib_unit_import_{case}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("pkgs.sv"), PKGS).unwrap();
    std::fs::write(dir.join("top.sv"), TB).unwrap();
    let lib_file = dir.join("lib/dut.sv");
    std::fs::write(&lib_file, lib_src).unwrap();
    let lib_arg = if flag == "-y" {
        dir.join("lib")
    } else {
        lib_file
    };
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--simulate")
        .arg("--no-cache")
        .args(["-s", "top"])
        .arg(dir.join("pkgs.sv"))
        .arg(dir.join("top.sv"))
        .arg(flag)
        .arg(lib_arg)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T|")).collect()
}

/// `import p1::*;` alone at the top of the library file.
#[test]
fn library_unit_wildcard_import_types_the_port() {
    let src = "\
import p1::*;
module dut (output wire flit_t o);
  assign o = '1;
  initial $display(\"T|h bits=%0d\", $bits(o));
endmodule
";
    for flag in ["-y", "-v"] {
        let text = run("h", flag, src);
        assert_eq!(
            t_lines(&text),
            ["T|h bits=73", "T|top w=1ffffffffffffffffff"],
            "{flag}:\n{text}"
        );
        assert!(!text.contains("port width mismatch"), "{flag}:\n{text}");
    }
}

/// The import followed by a unit-scope typedef built from the imported type.
#[test]
fn library_unit_import_with_unit_typedef() {
    let src = "\
import p1::*;
typedef flit_t [1:0] pair_t;
module dut (output wire [72:0] o);
  pair_t pp;
  flit_t f;
  assign o = f;
  initial begin f = '1; $display(\"T|c bits=%0d pair=%0d\", $bits(f), $bits(pp)); end
endmodule
";
    let text = run("c", "-y", src);
    assert_eq!(
        t_lines(&text),
        ["T|c bits=73 pair=146", "T|top w=1ffffffffffffffffff"],
        "{text}"
    );
}

/// An explicit import of the other package's declaration.
#[test]
fn library_unit_explicit_import() {
    let src = "\
import p2::flit_t;
module dut (output wire [72:0] o);
  flit_t f;
  assign o = 73'(f);
  initial begin f = '1; $display(\"T|j bits=%0d\", $bits(f)); end
endmodule
";
    let text = run("j", "-y", src);
    assert_eq!(
        t_lines(&text),
        ["T|j bits=11", "T|top w=00000000000000007ff"],
        "{text}"
    );
}

/// A module-local typedef shadows the unit's import (§26.3).
#[test]
fn library_unit_import_shadowed_by_local_typedef() {
    let src = "\
import p1::*;
module dut (output wire [72:0] o);
  typedef logic [5:0] flit_t;
  flit_t f;
  assign o = 73'(f);
  initial begin f = '1; $display(\"T|i bits=%0d\", $bits(f)); end
endmodule
";
    let text = run("i", "-y", src);
    assert_eq!(
        t_lines(&text),
        ["T|i bits=6", "T|top w=000000000000000003f"],
        "{text}"
    );
}

/// In a `-v` file the import applies from where it appears: the first module
/// reads `p2` through its own header import, the second `p1` (types, enum
/// members and parameters) through the file's import between them.
#[test]
fn library_unit_import_applies_from_its_position() {
    let src = "\
module dut import p2::*; (output wire [72:0] o);
  flit_t f;
  sub s();
  assign o = 73'(f);
  initial begin f = '1; $display(\"T|n bits=%0d\", $bits(f)); end
endmodule
import p1::*;
module sub;
  flit_t g;
  col_t c;
  initial begin
    g = '1; c = RED;
    $display(\"T|n sub bits=%0d c=%0d cb=%0d W=%0d\", $bits(g), c, $bits(c), W);
  end
endmodule
";
    let text = run("n", "-v", src);
    assert_eq!(
        t_lines(&text),
        [
            "T|n sub bits=73 c=1 cb=3 W=9",
            "T|n bits=11",
            "T|top w=00000000000000007ff"
        ],
        "{text}"
    );
}

/// Wildcard imports of both packages at the top of the library file leave
/// the name ambiguous where the port uses it (§26.3).
#[test]
fn library_unit_ambiguous_imports_still_error() {
    let src = "\
import p1::*;
import p2::*;
module dut (output wire flit_t o);
  assign o = '1;
endmodule
";
    let text = run("m", "-y", src);
    assert!(
        text.contains("more than one wildcard-imported package"),
        "{text}"
    );
    assert!(t_lines(&text).is_empty(), "{text}");
}
