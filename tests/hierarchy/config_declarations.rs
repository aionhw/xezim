//! IEEE 1800-2023 §33.4: `-s cfg` elaborates the design of the configuration
//! `cfg` with its rules: instance and cell clauses rebind instances, a
//! nested configuration binds a subtree, and `use #(...)` sets parameters
//! (§33.4.3). Expected values follow the §33.4.3 examples.

use std::process::Command;

fn run(name: &str, top: &str, files: &[(&str, &str)]) -> (bool, Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_config_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut args = vec![
        "--simulate".to_string(),
        "-s".into(),
        top.into(),
        "--no-cache".into(),
    ];
    for (file, text) in files {
        let path = dir.join(file);
        std::fs::write(&path, text).unwrap();
        args.push(path.to_string_lossy().into_owned());
    }
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(&args)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<String> = stdout
        .lines()
        .filter_map(|l| l.strip_prefix("T|"))
        .map(str::to_string)
        .collect();
    lines.sort();
    let text = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
    (out.status.success(), lines, text)
}

/// The fork issue's case: the configuration lives in its own file.
#[test]
fn an_instance_clause_selects_another_module() {
    let files = [
        (
            "top.sv",
            "module sub; initial $display(\"T|default %m\"); endmodule\n\
             module top; sub u1(); endmodule\n",
        ),
        (
            "alt.sv",
            "module alt; initial $display(\"T|alt %m\"); endmodule\n",
        ),
        (
            "cfg.sv",
            "config cfg;\n  design work.top;\n  instance top.u1 use work.alt;\nendconfig\n",
        ),
    ];
    let (ok, lines, text) = run("issue", "cfg", &files);
    assert!(ok, "{text}");
    assert_eq!(lines, ["alt top.u1"], "{text}");
    let (ok, lines, text) = run("issue_top", "top", &files);
    assert!(ok, "{text}");
    assert_eq!(lines, ["default top.u1"], "{text}");
    assert!(text.contains("configuration 'cfg' is not applied"), "{text}");
}

const DESIGN: &str = r#"
module sub; initial $display("T|sub %m"); endmodule
module alt; initial $display("T|alt %m"); endmodule
module adder #(parameter ID = 0, W = 8); initial $display("T|adder %m ID=%0d W=%0d", ID, W); endmodule
module mid; sub u(); endmodule
module leaf; initial $display("T|leaf %m"); endmodule
module bot; leaf l(); endmodule
module top;
  parameter WIDTH = 16;
  mid m0(); mid m1();
  sub s1(), s2();
  adder #(.ID(1)) a1(); adder #(.ID(2)) a2(); adder #(.ID(3), .W(4)) a3();
  bot b();
endmodule
module other; initial $display("T|other %m"); endmodule
config inner; design bot; instance bot.l use alt; endconfig
config cfg;
  localparam S = 24;
  design work.top;
  default liblist work;
  instance top use #(.WIDTH(32));
  instance top.m0.u use alt;
  instance top.s2 use alt;
  instance top.a1 use #(.W(top.WIDTH));
  instance top.a2 use #(.W(S));
  instance top.a3 use #(.W());
  instance top.b use inner:config;
endconfig
config two; design top other; cell sub use alt; endconfig
"#;

/// Instance names stay as written while the definitions under them change:
/// `mid` is bound two ways, the two instances of one instantiation split,
/// and the nested configuration `inner` binds `top.b.l`.
#[test]
fn rules_rebind_instances_and_set_parameters() {
    let (ok, lines, text) = run("rules", "cfg", &[("d.sv", DESIGN)]);
    assert!(ok, "{text}");
    assert_eq!(
        lines,
        [
            "adder top.a1 ID=1 W=32",
            "adder top.a2 ID=2 W=24",
            "adder top.a3 ID=3 W=8",
            "alt top.b.l",
            "alt top.m0.u",
            "alt top.s2",
            "sub top.m1.u",
            "sub top.s1",
        ],
        "{text}"
    );
}

/// §33.4.1.1: several design cells are several tops; a cell clause binds
/// every instance of that cell.
#[test]
fn several_design_cells_and_a_cell_clause() {
    let (ok, lines, text) = run("two", "two", &[("d.sv", DESIGN)]);
    assert!(ok, "{text}");
    assert_eq!(
        lines,
        [
            "adder top.a1 ID=1 W=8",
            "adder top.a2 ID=2 W=8",
            "adder top.a3 ID=3 W=4",
            "alt top.m0.u",
            "alt top.m1.u",
            "alt top.s1",
            "alt top.s2",
            "leaf top.b.l",
            "other other",
        ],
        "{text}"
    );
}

/// Only the library `work` exists (no library map, §33.3).
#[test]
fn another_library_is_an_error() {
    let src = "module top; endmodule config cfg; design lib1.top; endconfig";
    let (ok, _, text) = run("lib", "cfg", &[("d.sv", src)]);
    assert!(!ok, "{text}");
    assert!(text.contains("library 'lib1' is not known"), "{text}");
}

/// §33.4.1.6 (core #734).
#[test]
fn instance_rule_preserves_sibling_descendants() {
    let source = r#"
module leaf; initial $display("T|%m leaf"); endmodule
module leaf2; initial $display("T|%m leaf2"); endmodule
module mid; leaf l(); endmodule
module wrap; mid u(); endmodule
module top; wrap a(); wrap b(); endmodule
config cfg; design top; instance top.a.u.l use leaf2; endconfig
"#;
    let (ok, lines, text) = run("instance_rule_preserves_sibling_descendants", "cfg", &[("top.sv", source)]);
    assert!(ok, "{text}");
    assert_eq!(lines, ["top.a.u.l leaf2", "top.b.u.l leaf"]);
}

/// §33.4.1.6 (core #735).
#[test]
fn use_clause_supplies_missing_definition() {
    let source = r#"
module alt; initial $display("T|%m alt"); endmodule
module top; absent u(); endmodule
config cfg; design top; instance top.u use alt; endconfig
"#;
    let (ok, lines, text) = run("use_clause_supplies_missing_definition", "cfg", &[("top.sv", source)]);
    assert!(ok, "{text}");
    assert_eq!(lines, ["top.u alt"]);
}

/// §33.4.1.1. Invalid libraries are diagnosed in stable name order.
#[test]
fn deterministic_config_error() {
    let source = r#"
module top; endmodule
config cfg; design top; endconfig
config c1; design l1.top; endconfig
config c2; design l2.top; endconfig
config c3; design l3.top; endconfig
"#;
    let (ok, _, text) = run("ordered", "cfg", &[("cfg.sv", source)]);
    assert!(!ok && text.contains("configuration 'c1': library 'l1'"), "{text}");
}
