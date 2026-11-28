//! IEEE 1800-2017 §23.3.2: a port left out of an instance's connection list
//! is unconnected (an input reads z, an output drives nothing). That is
//! legal but usually a wiring slip, and two commercial simulators warn about
//! it; xezim said nothing. It now warns once per (module, port). An explicit
//! `.p()`, an empty positional slot, `.*` and an omitted input with a
//! default (§23.2.2.4) are not reported.
use std::process::Command;

fn run(tag: &str, src: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("xezim_omitted_port_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "--simulate", "-s", "tb", "tb.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        out.status.success(),
        "{tag}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const SUB: &str = "module sub(input logic i, output logic o); assign o = i; endmodule\n";
const WARN: &str = "unconnected port: module 'sub'";

/// The issue's case: a named list that leaves out output `o`.
#[test]
fn a_port_left_out_of_a_named_list_is_reported() {
    let (_, err) = run(
        "named",
        &format!("{SUB}module tb; logic a; sub u(.i(a)); initial $finish; endmodule\n"),
    );
    assert_eq!(err.matches(WARN).count(), 1, "{err}");
    assert!(err.contains("port 'o'"), "{err}");
    assert!(err.contains("instance 'u'"), "{err}");
}

/// A short positional list leaves out its trailing ports; a second instance
/// leaving out the same port is not reported again.
#[test]
fn a_short_positional_list_is_reported_once_per_port() {
    let (_, err) = run(
        "ordered",
        &format!("{SUB}module tb; logic a, b; sub u0(a); sub u1(b); initial $finish; endmodule\n"),
    );
    assert_eq!(err.matches(WARN).count(), 1, "{err}");
    assert!(err.contains("port 'o'"), "{err}");
    assert!(err.contains("instance 'u0'"), "{err}");
}

/// Guard: ports left open on purpose, `.*`, full lists and an omitted input
/// with a default are not reported, and the design still simulates.
#[test]
fn ports_open_on_purpose_and_defaulted_inputs_are_not_reported() {
    let (out, err) = run(
        "guard",
        &format!(
            r#"{SUB}module dflt(input logic i = 1'b1, output logic o); assign o = i; endmodule
module tb;
  logic a = 1'b1, i = 1'b1, o, p, q;
  sub u0(.i(a), .o());
  sub u1(.*);
  sub u2(a, );
  sub u3(a, p);
  dflt u4(.o(q));
  initial #1 $display("o=%b p=%b q=%b", o, p, q);
endmodule
"#
        ),
    );
    assert!(!err.contains("unconnected port"), "{err}");
    assert!(out.lines().any(|l| l.trim() == "o=1 p=1 q=1"), "{out}");
}
