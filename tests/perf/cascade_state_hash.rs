//! §4.4: a cascade of nonblocking updates inside one time step is checked for
//! a cycle by comparing hashes of the whole simulation state. Such a hash
//! reads every signal, memories included, so a relay that is merely a few
//! stages deep must not take one; `state_hashes` counts them. A cascade that
//! does cycle is still found, and a long finite one still finishes.

fn run(sv: &str) -> (Vec<String>, u64) {
    let sim = xezim::simulate(sv, 1_000_000).expect("simulation failed");
    let lines = sim.output.iter().map(|o| o.message.clone()).collect();
    (lines, sim.state_hashes())
}

/// Each stage copies the one before it in an edge-triggered block, so a
/// clock edge needs one generation per stage.
fn relay(stages: usize, edges: usize) -> String {
    let mut s = String::from("module top;\n  bit clk;\n  logic [31:0] mem [0:4095];\n");
    for i in 0..stages {
        let from = if i == 0 { "clk".to_string() } else { format!("c{}", i - 1) };
        s += &format!("  bit c{i}; always @({from}) c{i} <= {from};\n");
    }
    s += &format!(
        "  initial begin\n    foreach (mem[i]) mem[i] = i;\n    repeat ({edges}) #5 clk = ~clk;\n    \
         #1 $display(\"last=%0d mem=%0d\", c{}, mem[77]);\n    $finish;\n  end\nendmodule\n",
        stages - 1
    );
    s
}

#[test]
fn a_relay_deeper_than_the_cascade_limit_takes_no_state_hash() {
    for stages in [4, 12, 200] {
        let (lines, hashes) = run(&relay(stages, 51));
        assert_eq!(lines, ["last=1 mem=77"], "{stages} stages");
        assert_eq!(hashes, 0, "{stages} stages");
    }
}

#[test]
fn a_finite_cascade_of_many_generations_finishes() {
    let (lines, hashes) = run(r#"
module top;
  int n;
  bit go;
  always @(n or go) if (go && n < 5000) n <= n + 1;
  initial begin
    #1 go = 1;
    #1 $display("n=%0d", n);
    $finish;
  end
endmodule
"#);
    assert_eq!(lines, ["n=5000"]);
    assert!(hashes < 10, "{hashes} state hashes");
}

/// The process toggles its own trigger for ever: the run stops with an error
/// at that time instead of hanging.
#[test]
fn a_cycling_cascade_is_still_found() {
    let path = std::env::temp_dir().join(format!("xezim_cascade_cycle_{}.sv", std::process::id()));
    std::fs::write(
        &path,
        r#"
module top;
  bit fb, go;
  always @(fb or go) if (go) fb <= ~fb;
  initial begin
    #1 go = 1;
    #1 $display("after");
    $finish;
  end
endmodule
"#,
    )
    .expect("write design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--simulate", "-s", "top"])
        .arg(&path)
        .env_remove("XEZIM_CASCADE_LIMIT")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("STALLED at time 1"), "{text}");
    assert!(!text.contains("after\n"), "{text}");
}
