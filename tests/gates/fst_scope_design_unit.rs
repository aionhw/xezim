//! An FST scope carries the module it instantiates (its "component", or design
//! unit), so a viewer can show `u1  leaf` beside the instance name.
//!
//! IEEE 1800-2023 §23.3.2–§23.3.3: an instance is an instance *of* a module
//! definition, and the two names differ. The dump used to write an empty component
//! for every scope, so the definition name was lost: two instances of `leaf` and one
//! of `inner` were indistinguishable from the dump alone.
//!
//! The dump is decoded with `fst-reader`, as `fst_roundtrip` does.

use std::io::BufReader;
use std::process::Command;

use fst_reader::{FstHierarchyEntry, FstReader};

/// Run `src` with `--fst` and return `(dotted scope path, component)` for every scope.
fn scopes(tag: &str, src: &str) -> Vec<(String, String)> {
    let dir = std::env::temp_dir().join(format!("xezim_fst_unit_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (sv, fst) = (dir.join("d.sv"), dir.join("d.fst"));
    std::fs::write(&sv, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "--fst"])
        .arg(&fst)
        .arg(&sv)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut r = FstReader::open(BufReader::new(std::fs::File::open(&fst).unwrap())).unwrap();
    let (mut stack, mut found) = (Vec::<String>::new(), Vec::new());
    r.read_hierarchy(|e| match e {
        FstHierarchyEntry::Scope {
            name, component, ..
        } => {
            stack.push(name);
            found.push((stack.join("."), component));
        }
        FstHierarchyEntry::UpScope => {
            stack.pop();
        }
        _ => {}
    })
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    found
}

fn component<'a>(found: &'a [(String, String)], path: &str) -> &'a str {
    found
        .iter()
        .find(|(p, _)| p == path)
        .unwrap_or_else(|| panic!("no scope {path}; have {found:?}"))
        .1
        .as_str()
}

#[test]
fn a_scope_names_the_module_it_instantiates() {
    let found = scopes(
        "inst",
        "module inner(input logic clk); logic [1:0] q = 0; always @(posedge clk) q <= q + 1; endmodule\n\
         module leaf(input logic clk); logic r = 0; inner sub(.clk(clk)); endmodule\n\
         module tb; logic clk = 0; always #5 clk = ~clk;\n\
           leaf u1(.clk(clk)); leaf u2(.clk(clk)); initial #30 $finish; endmodule\n",
    );
    assert_eq!(component(&found, "tb"), "tb", "a top is its own definition");
    assert_eq!(component(&found, "tb.u1"), "leaf");
    assert_eq!(
        component(&found, "tb.u2"),
        "leaf",
        "two instances of one module"
    );
    assert_eq!(component(&found, "tb.u1.sub"), "inner", "a nested instance");
}

#[test]
fn every_top_of_a_multi_top_design_names_itself() {
    let found = scopes(
        "tops",
        "module other; logic y = 0; endmodule\n\
         module leaf(input logic clk); logic r = 0; endmodule\n\
         module main_top; logic clk = 0; leaf u(.clk(clk)); initial #10 $finish; endmodule\n",
    );
    assert_eq!(component(&found, "main_top"), "main_top");
    assert_eq!(component(&found, "other"), "other");
    assert_eq!(component(&found, "main_top.u"), "leaf");
}
