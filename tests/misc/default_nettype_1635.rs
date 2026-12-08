//! IEEE 1800-2023 §6.10, §22.8 and §23.2.2.3.

fn run(src: &str) -> Result<Vec<String>, String> {
    xezim::simulate(src, 100).map(|sim| {
        sim.output
            .iter()
            .map(|entry| entry.message.clone())
            .collect()
    })
}

#[test]
fn wire_and_resetall_restore_implicit_nets_without_retroactive_effects() {
    let lines = run(r#"
module early; assign n = 1'b1; endmodule
`default_nettype none
module strict_child(input wire a); endmodule
`default_nettype wire
module restored; assign n = 1'b1; endmodule
`default_nettype none
`resetall
module top;
  early u();
  restored r();
  strict_child s(n);
  assign n = 1'b1;
  initial #1 $display("restore %b %b %b", n, u.n, r.n);
endmodule
"#)
    .unwrap();
    assert_eq!(lines, ["restore 1 1 1"]);
}

#[test]
fn macro_and_same_line_directive_are_applied() {
    let src = r#"
`define STRICT none
module early; endmodule `default_nettype `STRICT module top;
  early u();
  assign ghost = 1'b1;
endmodule
"#;
    assert!(run(src).unwrap_err().contains("Implicit net 'ghost'"));
}

#[test]
fn declared_port_kinds_and_nonansi_redeclarations_are_accepted() {
    run(r#"
`default_nettype none
module top(a, b); input a; wire a; output var b; endmodule
"#)
    .unwrap();
}

#[test]
fn inferred_nonansi_port_kinds_warn_under_none() {
    let dir = std::env::temp_dir().join(format!("xezim_nonansi_nettype_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tb.sv"),
        "`default_nettype none\nmodule top(a); input a; endmodule\n",
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "tb.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.lines().any(|line| line.contains("warning:")
            && line.contains("port 'a'")
            && line.contains("default_nettype none")),
        "{stderr}"
    );
}

#[test]
fn inferred_ansi_port_kinds_warn_and_default_to_wire_under_none() {
    struct TempFile(std::path::PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let path = std::env::temp_dir().join(format!("xezim_ansi_nettype_{}.sv", std::process::id()));
    let _guard = TempFile(path.clone());
    std::fs::write(
        &path,
        r#"
`default_nettype none

module dut_missing_port_type (
   input        clk,
   input  logic rst_n,
   output logic q
);
   always_ff @(posedge clk or negedge rst_n) begin
      if (!rst_n)
         q <= 1'b0;
      else
         q <= ~q;
   end
endmodule

module dut_defaults (
   input           a,
   input wire      explicit_wire,
   input var logic explicit_var,
   inout           b,
   output          y
);
endmodule

`default_nettype wire

module tb_top;
   logic clk = 1'b0;
   logic rst_n = 1'b0;
   logic q;

   dut_missing_port_type u_dut (
      .clk   (clk),
      .rst_n (rst_n),
      .q     (q)
   );

   dut_defaults u_def();

   initial begin
      #1;
      $display("rst=%b open=%b", q, u_def.a);
      rst_n = 1'b1;
      #1 clk = 1'b1;
      #1;
      $display("clk=%b", q);
      $finish;
   end
endmodule
"#,
    )
    .unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .arg(&path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("rst=0 open=z"), "{stdout}");
    assert!(stdout.contains("clk=1"), "{stdout}");
    assert!(!stderr.contains("error:"), "{stderr}");
    for port in ["clk", "rst_n", "a", "b", "y"] {
        let needle = format!("port '{port}'");
        assert!(
            stderr.lines().any(|line| line.contains("warning:")
                && line.contains(&needle)
                && line.contains("`default_nettype none")
                && line.contains("wire")),
            "missing warning for {port} in:\n{stderr}"
        );
    }
    // `u_def()` leaves every port out, so the §23.3.2 omitted-port warning
    // names these ports too; only the port-kind warning must not.
    for explicit in ["'q'", "'explicit_wire'", "'explicit_var'"] {
        let kind_warning = format!("port {explicit} omits an explicit net or variable kind");
        assert!(
            !stderr.contains(&kind_warning),
            "unexpected warning for {explicit}:\n{stderr}"
        );
    }

    // Genuine implicit nets inside a module with an ANSI port warning still error.
    let error = run(r#"
`default_nettype none
module top(input clk);
   assign ghost = clk;
endmodule
"#)
    .unwrap_err();
    assert!(
        error.contains("ghost") && error.contains("default_nettype none"),
        "{error}"
    );
}

#[test]
fn child_assign_gate_udp_and_switch_use_the_child_default() {
    for body in [
        "assign ghost = 1'b1;",
        "buf (ghost, known);",
        "tran (ghost, known);",
        "pbuf p(ghost, known);",
        "leaf l(ghost);",
        "if (1) begin : g assign ghost = 1'b1; end",
    ] {
        let src = format!(
            r#"
primitive pbuf(o, i); output o; input i; table 0:0; 1:1; endtable endprimitive
module leaf(input wire i); endmodule
`default_nettype none
module child;
  wire known = 1'b1;
  {body}
endmodule
`default_nettype wire
module top; child c(); endmodule
"#
        );
        let error = run(&src).unwrap_err();
        assert!(
            error.contains("ghost") && error.contains("default_nettype none"),
            "{body}: {error}"
        );
    }
}

#[test]
fn nonwire_defaults_apply_to_implicit_nets_and_ports() {
    let lines = run(r#"
`default_nettype wand
module wired;
  assign n=1'b0; assign n=1'b1;
endmodule
`default_nettype tri1
module nonansi(p); input p; endmodule
module ansi(input p); endmodule
`default_nettype wor
module top;
  assign n=1'b0; assign n=1'b1;
  wired u(); nonansi a(); ansi b();
  initial #1 $display("kinds %b %b %b %b", n, u.n, a.p, b.p);
endmodule
"#)
    .unwrap();
    assert_eq!(lines, ["kinds 1 0 1 1"]);
}

#[test]
fn invalid_directive_value_is_diagnosed() {
    for operand in ["none_bogus", "", "foo"] {
        let error = run(&format!(
            "`default_nettype {operand}\nmodule top; endmodule"
        ))
        .unwrap_err();
        assert!(error.contains("invalid `default_nettype value"), "{error}");
    }
}

#[test]
fn an_independent_simulation_starts_with_wire() {
    run("`default_nettype none\nmodule top; endmodule").unwrap();
    run("module top; assign n=1'b0; endmodule").unwrap();
}

#[test]
fn a_directive_inside_a_design_element_is_rejected() {
    let error = run("module top;\n`default_nettype wire\nendmodule").unwrap_err();
    assert!(error.contains("illegal inside a design element"), "{error}");
}

#[test]
fn separate_source_files_preserve_directive_order() {
    let dir = std::env::temp_dir().join(format!("xezim_nettype_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths: Vec<_> = [
        "`default_nettype none\nmodule strict; endmodule",
        "`resetall\nmodule top; strict u(); assign n=1'b1; initial #1 $display(\"restored %b\", n); endmodule",
    ].iter().enumerate().map(|(index, src)| {
        let path = dir.join(format!("file_{index}.sv"));
        std::fs::write(&path, src).unwrap();
        path
    }).collect();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .args(paths)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("restored 1"));
}

#[test]
fn a_bound_connection_inherits_the_targets_default() {
    let error = run(r#"
module probe(input wire i); endmodule
`default_nettype none
module target; endmodule
`default_nettype wire
bind target probe b(.i(ghost));
module top; target u(); endmodule
"#)
    .unwrap_err();
    assert!(
        error.contains("ghost") && error.contains("default_nettype none"),
        "{error}"
    );
}

/// §23.2.2.3: a first ANSI port with only a data type (`logic x`, `[3:0] x`)
/// is an inout net of the default net type, and interface and program ports
/// follow the module rules; under `default_nettype none` each is warned
/// about and becomes a wire. A port that names an interface is not a net.
#[test]
fn data_type_only_interface_and_program_ports_warn_under_none() {
    let dir = std::env::temp_dir().join(format!("xezim_dnt_dtonly_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tb.sv"),
        r#"
interface ifc; logic s; endinterface
`default_nettype none
module m1(logic x1);
endmodule
module m2([3:0] x2);
endmodule
module m3(ifc p3);
endmodule
interface i4(input c4);
endinterface
program p5(input c5);
endprogram
`default_nettype wire
module tb;
  wire w1; wire [3:0] w2; logic c = 1'b1;
  ifc f();
  m1 u1(.x1(w1)); m2 u2(.x2(w2)); m3 u3(.p3(f)); i4 u4(.c4(c)); p5 u5(.c5(c));
  initial #1 $display("done %b", u4.c4);
endmodule
"#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "tb.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("done 1"), "{stdout}");
    for port in ["x1", "x2", "c4", "c5"] {
        let needle = format!("warning: port '{port}' omits an explicit net or variable kind");
        assert!(
            stderr.contains(&needle),
            "missing warning for {port} in:\n{stderr}"
        );
    }
    assert!(!stderr.contains("port 'p3'"), "{stderr}");
}

/// A design-cache hit skips parsing, so the ANSI port warning under
/// `default_nettype none` is recorded and printed again on a cached rerun.
#[test]
fn a_cached_rerun_repeats_the_ansi_port_warning() {
    let dir = std::env::temp_dir().join(format!("xezim_dnt_cache_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("tb.sv"),
        "`default_nettype none\nmodule m(input a); endmodule\n`default_nettype wire\n\
         module tb; logic a = 1'b1; m u(.a(a)); initial #1 $display(\"done\"); endmodule\n",
    )
    .unwrap();
    let mut errs = Vec::new();
    for _ in 0..2 {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&dir)
            .env("XEZIM_CACHE_DIR", dir.join("cache"))
            .env("XEZIM_ENABLE_CACHE", "1")
            .arg("tb.sv")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("done"));
        errs.push(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    std::fs::remove_dir_all(&dir).unwrap();
    for err in &errs {
        assert_eq!(err.matches("warning: port 'a' omits").count(), 1, "{err}");
    }
}
