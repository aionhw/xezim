//! IEEE 1800-2023 §8.6, §23.8, §23.9: module-scoped class methods admit
//! bytecode compilation with their declaring instance scope baked into the
//! specialization key, and method-local / `this`-property names shadow
//! same-named hierarchical signals on both compiled and interpreted paths.

use std::process::Command;

fn xezim_bin() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_xezim"))
}

#[test]
fn module_scoped_class_loop_compiles_to_bytecode() {
    let dir = std::env::temp_dir().join(format!(
        "xezim_p2_compile_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("p2.sv");
    std::fs::write(
        &sv,
        r#"
module sub;
  class worker;
    int sum = 0;
    function int run(int n);
      for (int i = 0; i < n; i++) sum += i;
      return sum;
    endfunction
  endclass
  worker w = new;
  initial $display("sum=%0d", w.run(50000));
endmodule
module top;
  sub u();
endmodule
"#,
    )
    .unwrap();

    let out = Command::new(xezim_bin())
        .args(["--simulate", "--no-cache", "-s", "top"])
        .arg(&sv)
        .env("XEZIM_COMPILE_METHODS", "1")
        .env("XEZIM_METHOD_TIER", "0")
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(out.status.success(), "xezim failed: {:?}", out);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains("sum=1249975000"),
        "unexpected stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("[FALLBACK] runs-compiled scope=u.worker.run"),
        "expected u.worker.run to compile to bytecode:\n{combined}"
    );
    assert!(
        !combined.contains("plan-decline reason=module-class"),
        "unexpected module-class decline:\n{combined}"
    );
}

#[test]
fn module_scoped_class_instances_and_local_shadowing_match() {
    let dir = std::env::temp_dir().join(format!(
        "xezim_p2_shadow_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("p2_multi.sv");
    std::fs::write(
        &sv,
        r#"
module sub #(int B = 10);
  int base = B;
  class worker;
    int sum = 0;
    function int run(int n);
      for (int i = 0; i < n; i++) sum += i;
      return sum + base;
    endfunction
    function int shadow_local();
      int base = 7;
      return base;
    endfunction
    function int read_hier();
      return base;
    endfunction
  endclass
  worker w = new;
  initial begin
    $display("%m: run=%0d shadow=%0d hier=%0d", w.run(10), w.shadow_local(), w.read_hier());
  end
endmodule
module top;
  sub #(100) u1();
  sub #(200) u2();
endmodule
"#,
    )
    .unwrap();

    for compile in ["1", "0"] {
        let out = Command::new(xezim_bin())
            .args(["--simulate", "--no-cache", "-s", "top"])
            .arg(&sv)
            .env("XEZIM_COMPILE_METHODS", compile)
            .env("XEZIM_METHOD_TIER", "0")
            .output()
            .expect("run xezim");
        assert!(out.status.success(), "XEZIM_COMPILE_METHODS={compile} failed");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("top.u1: run=145 shadow=7 hier=100"),
            "XEZIM_COMPILE_METHODS={compile} missing u1:\n{stdout}"
        );
        assert!(
            stdout.contains("top.u2: run=245 shadow=7 hier=200"),
            "XEZIM_COMPILE_METHODS={compile} missing u2:\n{stdout}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
