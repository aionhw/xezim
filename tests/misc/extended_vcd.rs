//! IEEE 1800-2023 §21.7.3, §21.7.4: extended VCD files of `$dumpports`.
use std::path::PathBuf;
use xezim::simulate;

fn path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("xezim_evcd_{}_{name}.vcd", std::process::id()))
}

/// Run `src`, in which `FILE` names the dump; the dump without `$date` and
/// `$version`, and the messages.
fn dump(name: &str, src: &str) -> (Vec<String>, Vec<String>) {
    xezim::compiler::simulator::set_wave_enabled(true);
    let file = path(name);
    let sim = simulate(&src.replace("FILE", file.to_str().unwrap()), 1000).expect("simulate");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    let start = text.find("$scope").unwrap_or(0);
    (
        text[start..].lines().map(str::to_string).collect(),
        sim.output.iter().map(|o| o.message.clone()).collect(),
    )
}

#[test]
fn ports_are_dumped_with_their_direction_and_strength() {
    let src = r#"
module dut(output logic [1:0] count, output carry, input [0:3] data, input reset);
  assign (pull1, weak0) carry = data[0];
  initial count = 0;
  always @(posedge reset) count = 2;
endmodule
module top;
  logic [0:3] d = 4'b01xz; logic r = 0;
  wire [1:0] c; wire cy;
  dut u(c, cy, d, r);
  initial begin
    $dumpports(u, "FILE");
    #5 r = 1;
    #5 d = 4'b1111;
    #5 ;
  end
endmodule"#;
    let want = [
        "$scope module top.u $end",
        "$var port [1:0] <0 count $end",
        "$var port 1 <1 carry $end",
        "$var port [0:3] <2 data $end",
        "$var port 1 <3 reset $end",
        "$upscope $end",
        "$enddefinitions $end",
        "#0",
        "$dumpports",
        "pLL 66 00 <0",
        "pL 3 0 <1",
        "pDUNZ 6060 0660 <2",
        "pD 6 0 <3",
        "$end",
        "#5",
        "pHL 06 60 <0",
        "pU 0 6 <3",
        "#10",
        "pH 0 5 <1",
        "pUUUU 0000 6666 <2",
        "$vcdclose #15 $end",
    ];
    assert_eq!(dump("ports", src).0, want);
}

/// Each side of an inout port alone, both, and neither.
#[test]
fn an_inout_port_shows_which_side_drives_it() {
    let src = r#"
module dut(inout io, input en, input v);
  assign io = en ? v : 1'bz;
endmodule
module top;
  logic oe = 0, o = 0, en = 0, v = 0;
  wire bus;
  assign bus = oe ? o : 1'bz;
  dut u(bus, en, v);
  wire bus2;
  assign bus2 = oe ? o : 1'bz;
  dut w(bus2, en, v);
  initial begin
    $dumpports(u, "FILE");
    #1 oe = 1;
    #1 o = 1;
    #1 oe = 0; en = 1;
    #1 oe = 1;
    #1 v = 1;
    #1 oe = 0; en = 0;
  end
endmodule"#;
    for (label, scope) in [("first", "u"), ("second", "w")] {
        // Both instances share source offsets, but each drives its own bus.
        let input = src.replace("$dumpports(u,", &format!("$dumpports({scope},"));
        let (lines, _) = dump(label, &input);
        let io: Vec<&str> = lines.iter().filter_map(|l| l.strip_suffix(" <0")).collect();
        assert_eq!(
            io,
            ["pf 0 0", "pD 6 0", "pU 0 6", "pL 6 0", "pB 6 6", "p1 0 6", "pf 0 0"],
            "{scope}"
        );
    }
}

#[test]
fn the_control_tasks_stop_resume_checkpoint_and_limit_the_dump() {
    let src = r#"
module dut(input a, output b);
  assign b = ~a;
endmodule
module top;
  logic a = 0; wire b;
  dut u(a, b);
  initial begin
    $dumpports(u, "FILE");
    #1 $dumpportsoff;
    #1 a = 1;
    #1 $dumpportsoff;
    #1 $dumpportson("no_such_file");
    #1 $dumpportson("FILE");
    #1 $dumpportsall;
    #1 $dumpportslimit(1);
    a = 0;
    #1 a = 1;
    #1 ;
  end
endmodule"#;
    let want = [
        "#0",
        "$dumpports",
        "pD 6 0 <0",
        "pH 0 6 <1",
        "$end",
        "#1",
        "$dumpportsoff",
        "pN 6 6 <0",
        "pX 6 6 <1",
        "$end",
        "#5",
        "$dumpportson",
        "pU 0 6 <0",
        "pL 6 0 <1",
        "$end",
        "#6",
        "$dumpportsall",
        "pU 0 6 <0",
        "pL 6 0 <1",
        "$end",
        "#7",
        "$comment $dumpportslimit of 1 bytes reached, dumping stopped $end",
        "$vcdclose #9 $end",
    ];
    let (lines, _) = dump("control", src);
    let start = lines.iter().position(|l| l == "#0").unwrap();
    assert_eq!(lines[start..], want);
}

/// The calling module is the default scope; a scope is dumped once.
#[test]
fn scopes_default_to_the_caller_and_are_unique() {
    let src = r#"
module dut(input a);
  initial begin
    $dumpports(, "FILE");
    $dumpports(top.u, "FILE.2");
  end
endmodule
module top;
  logic a = 1;
  dut u(a);
endmodule"#;
    let (lines, messages) = dump("scope", src);
    assert_eq!(lines[..2], ["$scope module top.u $end", "$var port 1 <0 a $end"]);
    assert!(
        messages.iter().any(|m| m.contains("already dumped")),
        "{messages:?}"
    );
}

/// §21.7.3. An idle interval before the time limit belongs to the old slot.
#[test]
fn time_limit_preserves_port_change_time() {
    xezim::compiler::simulator::set_wave_enabled(true);
    let file = path("stop_between");
    let source = r#"
`timescale 1ns/1ns
module dut(input a); endmodule
module top;
  reg a = 0;
  dut u(a);
  initial begin
    $dumpports(u, "FILE");
    #1 a = 1;
    #9 a = 0;
    #10 $finish;
  end
endmodule
"#;
    simulate(&source.replace("FILE", file.to_str().unwrap()), 5).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let _ = std::fs::remove_file(file);
    assert!(text.contains("#1\npU "), "{text}");
}
