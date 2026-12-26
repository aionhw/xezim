//! IEEE 1800-2017 §20.4.1: `$printtimescale(hierarchical_identifier)`
//! reports the time unit and precision of the module the path names. A
//! dotted path (`b_dat.c1`) was resolved to its last name only, matched no
//! instance, and the caller's own timescale was reported.

use xezim::simulate;

#[test]
fn printtimescale_of_a_hierarchical_path_reports_that_module() {
    let src = r#"
`timescale 1ms/1us
module a_dat;
  initial begin
    $printtimescale(b_dat.c1);
    $printtimescale(b_dat);
    $printtimescale;
  end
endmodule
`timescale 1ns/1ns
module c_dat;
endmodule
`timescale 10ns/1ns
module b_dat;
  c_dat c1();
endmodule
"#;
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("{e}"));
    let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        msgs,
        [
            "Time scale of (b_dat.c1) is 1ns / 1ns",
            "Time scale of (b_dat) is 10ns / 1ns",
            "Time scale of (a_dat) is 1ms / 1us",
        ]
    );
}

/// The path may select an element of an instance or generate array, name the
/// root module, and is looked up in the enclosing instances (§23.8). An
/// element reported the caller's timescale, and the root printed as
/// `top.top`.
#[test]
fn printtimescale_of_an_array_element_the_root_and_an_upward_path() {
    let src = r#"
`timescale 1ns/1ps
module leaf; timeunit 100ps; timeprecision 10ps; endmodule
module inner; timeunit 10ps; timeprecision 1ps; leaf q[1:0](); endmodule
module mid;
  timeunit 1us; timeprecision 1ns;
  inner g[3]();
  for (genvar i = 0; i < 2; i++) begin : gl inner n(); end
  initial begin #1; $printtimescale(g[2]); $printtimescale(gl[1].n); $printtimescale(top); $printtimescale(top.m); end
endmodule
module top;
  localparam K = 1;
  inner ia[2]();
  mid m();
  initial begin
    $printtimescale(ia[1]);
    $printtimescale(ia[K-1]);
    $printtimescale(top.ia[1]);
    $printtimescale(ia[1].q[0]);
    $printtimescale(m.g[1]);
    $printtimescale(m.gl[0].n);
    $printtimescale(top);
  end
endmodule
"#;
    let sim = simulate(src, 10_000_000).unwrap_or_else(|e| panic!("{e}"));
    let msgs: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        msgs,
        [
            "Time scale of (top.ia[1]) is 10ps / 1ps",
            "Time scale of (top.ia[0]) is 10ps / 1ps",
            "Time scale of (top.ia[1]) is 10ps / 1ps",
            "Time scale of (top.ia[1].q[0]) is 100ps / 10ps",
            "Time scale of (top.m.g[1]) is 10ps / 1ps",
            "Time scale of (top.m.gl[0].n) is 10ps / 1ps",
            "Time scale of (top) is 1ns / 1ps",
            "Time scale of (top.m.g[2]) is 10ps / 1ps",
            "Time scale of (top.m.gl[1].n) is 10ps / 1ps",
            "Time scale of (top) is 1ns / 1ps",
            "Time scale of (top.m) is 1us / 1ns",
        ]
    );
}
