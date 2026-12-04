//! IEEE 1800-2023 §20.2: `$stop` ends a batch run with a `$stop` message and a
//! non-zero exit status rather than looking identical to `$finish` (#1735).

use std::process::Command;

fn run_cli(tag: &str, sv: &str) -> (String, std::process::ExitStatus) {
    let dir = std::env::temp_dir().join(format!("xezim_stop_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join("top.sv");
    std::fs::write(&sv_path, sv).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&sv_path)
        .current_dir(&dir)
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    (text, out.status)
}

#[test]
fn stop_prints_stop_message_and_exits_nonzero() {
    let (stop_out, stop_status) = run_cli(
        "stop0",
        r#"module top;
  initial begin
    $display("before stop");
    $stop;
    $display("after stop");
  end
endmodule
"#,
    );
    assert!(
        !stop_status.success(),
        "expected non-zero exit on $stop:\n{stop_out}"
    );
    assert!(stop_out.contains("before stop"), "{stop_out}");
    assert!(!stop_out.contains("after stop"), "{stop_out}");
    assert!(
        stop_out.contains("Simulation stopped at time 0 ($stop called)"),
        "{stop_out}"
    );
    assert!(!stop_out.contains("$finish called"), "{stop_out}");

    let (stop_delayed_out, stop_delayed_status) = run_cli(
        "stop_delay",
        r#"module top;
  initial begin
    #5 $stop(2);
    $display("unreachable");
  end
endmodule
"#,
    );
    assert!(
        !stop_delayed_status.success(),
        "expected non-zero exit on $stop(2):\n{stop_delayed_out}"
    );
    assert!(!stop_delayed_out.contains("unreachable"), "{stop_delayed_out}");
    assert!(
        stop_delayed_out.contains("Simulation stopped at time 5 ($stop called)"),
        "{stop_delayed_out}"
    );

    let (fin_out, fin_status) = run_cli(
        "finish0",
        r#"module top;
  initial begin
    $display("before finish");
    $finish;
    $display("after finish");
  end
endmodule
"#,
    );
    assert!(
        fin_status.success(),
        "expected zero exit on $finish:\n{fin_out}"
    );
    assert!(
        fin_out.contains("Simulation finished at time 0 ($finish called)"),
        "{fin_out}"
    );
}
