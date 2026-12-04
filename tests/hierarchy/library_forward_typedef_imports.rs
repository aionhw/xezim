//! IEEE 1800-2023 §6.18, §3.12.1, §26.3: a forward typedef of the design
//! (`typedef fwd_t;`) filled from a `-y` or `-v` library file takes the
//! meaning the typedef has in its own file: the names in it resolve through
//! that file's compilation-unit imports and declarations. The two packages
//! both declare `flit_t` (73 and 11 bits), so reading the wrong one shows.
//! The fill never happened for a library file that holds only typedefs (the
//! forward typedef stayed unresolved), and was not qualified with its file's
//! imports (follow-up on aionhw/xezim#1779). Expected widths are the reference
//! simulator's on the same sources as one file.

use std::process::Command;

const PKGS: &str = r#"
package p1;
  typedef struct packed { logic [72:0] x; } flit_t;
endpackage
package p2;
  typedef struct packed { logic [10:0] x; } flit_t;
endpackage
"#;

const TB: &str = r#"
typedef fwd_t;
module top;
  fwd_t v;
  dut u();
  initial begin
    v = '1;
    #1;
    $display("T|bits=%0d ones=%0d", $bits(v), $countones(v));
  end
endmodule
"#;

const DUT: &str = "module dut; endmodule\n";

/// (library file text, width of `fwd_t`)
const CASES: &[(&str, &str, u32)] = &[
    (
        "wildcard import",
        "import p2::*;\ntypedef flit_t fwd_t;\n",
        11,
    ),
    (
        "explicit import",
        "import p1::flit_t;\ntypedef flit_t fwd_t;\n",
        73,
    ),
    (
        "unit-scope typedef",
        "import p2::*;\ntypedef flit_t [1:0] pair_t;\ntypedef pair_t fwd_t;\n",
        22,
    ),
];

fn run(dir: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "top"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run xezim");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn library_forward_typedef_reads_its_file_imports() {
    for (k, (label, lib_text, width)) in CASES.iter().enumerate() {
        let dir = std::env::temp_dir().join(format!(
            "xezim_lib_forward_typedef_{}_{k}",
            std::process::id()
        ));
        let libdir = dir.join("lib");
        std::fs::create_dir_all(&libdir).expect("mkdir");
        std::fs::write(dir.join("pkgs.sv"), PKGS).expect("write pkgs");
        std::fs::write(dir.join("tb.sv"), TB).expect("write tb");
        std::fs::write(libdir.join("dut.sv"), DUT).expect("write dut");
        std::fs::write(libdir.join("types.sv"), lib_text).expect("write types");
        // The typedef in the file of the adopted module.
        let joined = dir.join("joined");
        std::fs::create_dir_all(&joined).expect("mkdir");
        std::fs::write(joined.join("dut.sv"), format!("{lib_text}{DUT}")).expect("write");
        let expected = format!("T|bits={width} ones={width}");
        let modes: [(&str, &[&str]); 3] = [
            ("-y", &["pkgs.sv", "tb.sv", "-y", "lib"]),
            (
                "-v",
                &["pkgs.sv", "tb.sv", "-v", "lib/types.sv", "-y", "lib"],
            ),
            ("module file", &["pkgs.sv", "tb.sv", "-y", "joined"]),
        ];
        for (mode, args) in modes {
            let text = run(&dir, args);
            assert!(
                text.contains(&expected),
                "{label}, {mode}: expected {expected}\n{text}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
