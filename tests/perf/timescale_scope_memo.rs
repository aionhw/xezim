//! §3.14.3: a runtime `#delay` rounds to the time precision of the module
//! that contains it, so every evaluation of `assign #(d) y = a;` asks which
//! module encloses the running scope. The instances and their timescales are
//! fixed after elaboration, so the answer for a scope is memoized. The
//! `timescale_scope_walks` profile counter counts the scopes resolved to
//! their enclosing instance; the ceiling keeps each evaluation from walking
//! the instance table again. The design checks itself: copies of the same
//! real delay round to 1ps in one module and to 100ps in the other.
use std::process::Command;

const DESIGN: &str = r#"
`timescale 1ns / 1ps
module fine (input logic a, output wire y);
  real d = 1.2344;
  assign #(d) y = a;
endmodule

`timescale 1ns / 100ps
module coarse (input logic a, output wire y);
  real d = 1.2344;
  assign #(d) y = a;
endmodule

`timescale 1ns / 1ps
module top;
  localparam int N = 16;
  logic a = 0;
  wire [N-1:0] yf, yc;
  for (genvar i = 0; i < N; i++) begin : g
    if (1) begin : inner
      fine f (.a(a), .y(yf[i]));
      coarse c (.a(a), .y(yc[i]));
    end
  end
  int errors = 0;
  initial begin
    #5;
    for (int k = 0; k < 200; k++) begin
      a = ~a;
      // coarse: 1.2344ns rounds to 1.2ns; fine: to 1.234ns.
      #1.21;
      if (yc !== {N{a}} || yf !== {N{~a}}) errors++;
      #0.03;
      if (yc !== {N{a}} || yf !== {N{a}}) errors++;
      #2;
    end
    $display("T|errors=%0d", errors);
    $finish;
  end
endmodule
"#;

/// Distinct scopes that run a delay here: one per `fine`/`coarse` instance,
/// plus a few for the top. Without the memo every one of the 2 * 16 * 200
/// delay evaluations walks again.
const CEILING: u64 = 100;

fn run() -> (Vec<String>, u64) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_timescale_scope_memo_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), DESIGN).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", "--no-cache"])
        .arg(dir.join("design.sv"))
        .env("XEZIM_PROFILE_TIMING", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let walks = text
        .lines()
        .filter(|l| l.starts_with("[PROF]"))
        .flat_map(str::split_whitespace)
        .find_map(|w| w.strip_prefix("timescale_scope_walks=")?.parse().ok())
        .unwrap_or_else(|| panic!("missing timescale_scope_walks:\n{text}"));
    (lines, walks)
}

#[test]
fn runtime_delays_resolve_each_scope_timescale_once() {
    let (lines, walks) = run();
    assert_eq!(lines, ["T|errors=0"]);
    eprintln!("timescale_scope_walks={walks}");
    assert!(
        walks <= CEILING,
        "timescale_scope_walks={walks} exceeds {CEILING}: a runtime delay resolves its module's timescale again"
    );
}
