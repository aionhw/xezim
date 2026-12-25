use xezim::simulate;

#[test]
fn block_import_in_an_instance() {
    let sim = simulate(
        r#"
package p;
  class cfg #(type T = int);
    static function void hello(T v); $display("value %0d", v); endfunction
  endclass
endpackage
module child;
  initial begin
    import p::cfg;
    cfg #(int)::hello(17);
  end
endmodule
module top; child u(); endmodule
"#,
        100,
    )
    .expect("simulate");
    assert!(sim.output.iter().any(|l| l.message == "value 17"));
}

#[test]
fn edge_actuals_select_the_requested_ticks() {
    let sim = simulate(
        r#"
module top;
  bit c; always #5 c = !c;
  sequence q(event e); @(e) 1'b0; endsequence
  a: assert property (q(posedge c)) else $display("rise %0t", $time);
  b: assert property (q(.e(negedge c))) else $display("fall %0t", $time);
  initial #19 $finish;
endmodule
"#,
        100,
    )
    .expect("simulate");
    let lines: Vec<_> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert_eq!(lines, ["rise 5", "fall 10", "rise 15"]);
}

#[test]
fn generate_diagnostics_before_time_zero() {
    let sim = simulate(
        r#"
module child #(parameter N=3);
  if (N>0) begin : valid
    $warning("width=%0d %m", N+1);
  end else $fatal(1, "unused");
endmodule
module top; child u(); initial $display("started"); endmodule
"#,
        100,
    )
    .expect("simulate");
    let text = sim
        .output
        .iter()
        .map(|l| l.message.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("width=4 top.u.valid"), "{text}");
    assert!(text.find("width=") < text.find("started"), "{text}");
    for task in [r#"$error("invalid")"#, r#"$fatal(1, "invalid")"#] {
        let src = format!("module top; {task}; initial $finish; endmodule");
        let err = simulate(&src, 100).err().expect("must stop at elaboration");
        assert!(err.contains("invalid"), "{err}");
    }
}

#[test]
fn compile_only_rejects_elaboration_errors_before_writing_artifact() {
    let dir = std::env::temp_dir().join(format!("xezim-elab-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("top.sv"),
        r#"module top; $error("invalid"); endmodule"#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--compile", "-o", "top.bin", "top.sv"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success() && text.contains("invalid"), "{out:?}");
    assert!(!text.contains("Elaboration successful"), "{text}");
    assert!(!dir.join("top.bin").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
