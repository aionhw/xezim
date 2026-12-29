//! IEEE 1800 §21.3.2: any number of `$fmonitor` tasks can be
//! simultaneously active, beside the single `$monitor` (§21.2.3);
//! §21.3.1: `$fclose` implicitly cancels a descriptor's `$fmonitor`,
//! and no further output to a closed descriptor is allowed. A second
//! `$fmonitor` used to starve the first (one shared slot), and
//! `$fwrite` to a closed descriptor vanished silently.

use xezim::simulate;

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_fm_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn two_fmonitors_and_a_monitor_all_print() {
    let d = scratch("multi");
    let (a, b) = (d.join("a.dat"), d.join("b.dat"));
    let src = format!(
        r#"
module t;
  integer f1, f2;
  logic s = 0;
  initial begin
    f1 = $fopen("{}", "w");
    f2 = $fopen("{}", "w");
    $fmonitor(f1, "A %b", s);
    $fmonitor(f2, "B %b", s);
    $monitor("M %b", s);
    #5 s = 1;
    #5 $fclose(f1);
    s = 0;
    #5 $fclose(f2);
    $display("T|done");
    $finish;
  end
endmodule
"#,
        a.display(),
        b.display()
    );
    let out = simulate(&src, 100).expect("simulate");
    let lines: Vec<&str> = out
        .output
        .iter()
        .map(|o| o.message.trim_end())
        .filter(|l| l.starts_with("M ") || l.starts_with("T|"))
        .collect();
    assert_eq!(lines, ["M 0", "M 1", "M 0", "T|done"]);
    // f1 was cancelled by $fclose before s fell: no "A 0" second line.
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "A 0\nA 1\n");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "B 0\nB 1\nB 0\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn monitoroff_does_not_pause_fmonitor() {
    let d = scratch("off");
    let a = d.join("a.dat");
    let src = format!(
        r#"
module t;
  integer f1;
  logic s = 0;
  initial begin
    f1 = $fopen("{}", "w");
    $fmonitor(f1, "A %b", s);
    $monitor("M %b", s);
    #5 $monitoroff;
    s = 1;
    #5 $fclose(f1);
    $finish;
  end
endmodule
"#,
        a.display()
    );
    let out = simulate(&src, 100).expect("simulate");
    let lines: Vec<&str> = out
        .output
        .iter()
        .map(|o| o.message.trim_end())
        .filter(|l| l.starts_with("M "))
        .collect();
    assert_eq!(lines, ["M 0"]);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "A 0\nA 1\n");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn write_to_closed_descriptor_errors_and_writes_nothing() {
    let d = scratch("closed");
    let a = d.join("a.dat");
    let src = format!(
        r#"
module t;
  integer f, ec;
  string msg;
  initial begin
    f = $fopen("{}", "w");
    $fwrite(f, "hi\n");
    $display("T|open");
    $fclose(f);
    $fwrite(f, "after-close\n");
    ec = $ferror(f, msg);
    $display("T|closed ec=%0d", ec);
    $finish;
  end
endmodule
"#,
        a.display()
    );
    let out = simulate(&src, 100).expect("simulate");
    let lines: Vec<&str> = out
        .output
        .iter()
        .map(|o| o.message.trim_end())
        .filter(|l| l.starts_with("T|"))
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], "T|open");
    assert!(
        lines[1].starts_with("T|closed ec=") && !lines[1].ends_with("ec=0"),
        "{}",
        lines[1]
    );
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "hi\n");
    let _ = std::fs::remove_dir_all(&d);
}
