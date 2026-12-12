//! §10.3: "the left-hand side of a continuous assignment to a net of a
//! user-defined nettype shall not contain any indexing or select operations
//! into the data type of the nettype". `assign p.V = v;` elaborated and gave
//! each member a driver of its own. Reading a member and driving the whole net
//! stay legal. Cross-checked against the reference simulator.

const TYPES: &str = "
typedef struct { real V; int code; } e_t;
nettype e_t enet;
";

fn sim(body: &str) -> Result<Vec<String>, String> {
    xezim::simulate(&format!("{TYPES}{body}"), 1_000_000).map(|r| {
        r.output
            .iter()
            .map(|o| o.message.trim().to_string())
            .collect()
    })
}

#[test]
fn member_select_on_the_left_is_rejected() {
    let cases = [
        (
            "n",
            "module top; real v = 1.0; enet n; assign n.V = v; endmodule",
        ),
        (
            "p",
            "module c(input real v, output enet p); assign p.V = v; assign p.code = 1; endmodule
             module top; real v; enet n; c u(.v(v), .p(n)); endmodule",
        ),
        (
            "p",
            "module c(input real v, inout enet p); assign p.code = 1; endmodule
             module top; real v; enet n; c u(.v(v), .p(n)); endmodule",
        ),
    ];
    for (net, body) in cases {
        match sim(body) {
            Ok(out) => panic!("accepted: {body}\n{out:?}"),
            Err(e) => assert!(
                e.contains(&format!(
                    "net '{net}' of a user-defined nettype selects part of it"
                )),
                "{body}\n{e}"
            ),
        }
    }
}

#[test]
fn member_reads_and_whole_drivers_stay_legal() {
    let out = sim("
module rd(input enet p, output real o); assign o = p.V; endmodule
module top;
  real v = 1.0, o, w;
  enet n;
  assign n = '{v, 2};
  assign w = n.V;
  rd r(.p(n), .o(o));
  initial #1 $display(\"R %.1f %.1f %0d\", o, w, n.code);
endmodule
")
    .expect("legal nettype use rejected");
    assert!(out.iter().any(|l| l == "R 1.0 1.0 2"), "{out:?}");
}

/// §10.3: an unpacked index selects an entire net, so both drivers resolve.
#[test]
fn whole_unpacked_nettype_element_accepts_continuous_drivers() {
    let sim = xezim::simulate(
        r#"
module top;
  function automatic real sum(input real drivers[]);
    real result = 0.0;
    foreach (drivers[i]) result += drivers[i];
    return result;
  endfunction
  nettype real resolved with sum;
  resolved a[2];
  assign a[0] = 1.5;
  assign a[0] = 2.5;
  initial #1 $display("resolved %0.1f", a[0]);
endmodule
"#,
        100,
    )
    .expect("whole net array element");
    assert_eq!(sim.output[0].message, "resolved 4.0");
}

/// §10.3 / §27.5: the partial-drive rule applies inside a `case` generate
/// block too (its arms are scopes where a UDN net may be declared).
#[test]
fn generate_case_partial_drive_is_rejected() {
    let e = sim("
module top;
  case (1)
    1: begin : g
      enet n;
      assign n.V = 1.0;
    end
    default: ;
  endcase
endmodule
")
    .expect_err("member-select inside case-generate accepted");
    assert!(e.contains("net 'n' of a user-defined nettype selects part of it"), "{e}");
}

/// §10.3: selecting into a UDN net that lives under an instantiated module
/// (`assign u.p.V = v;` from the parent scope) is a partial drive and is
/// rejected. Driving the whole hierarchical net stays legal.
#[test]
fn hierarchical_partial_drive_is_rejected() {
    let e = sim("
module sub(output enet p); endmodule
module top;
  enet n;
  sub u(.p(n));
  assign u.p.V = 1.0;
endmodule
")
    .expect_err("hierarchical member-select accepted");
    assert!(e.contains("net 'p' of a user-defined nettype selects part of it"), "{e}");

    // The whole-net hierarchical drive remains legal.
    let out = sim("\nmodule sub(output enet p); endmodule\nmodule top;\n  real v = 1.0;\n  enet n;\n  sub u(.p(n));\n  assign u.p = '{v, 3};\n  initial #1 $display(\"W %0.1f %0d\", n.V, n.code);\nendmodule\n")
    .expect("hierarchical whole-net drive rejected");
    assert!(out.iter().any(|l| l == "W 1.0 3"), "{out:?}");
}

/// §10.3: an assignment-pattern LHS that selects into a UDN net's members
/// (`assign '{n.V, m.code} = ...;`) drives each member separately and is a
/// partial drive.
#[test]
fn assignment_pattern_lhs_partial_drive_is_rejected() {
    let e = sim("
module top;
  real v;
  enet n, m;
  assign '{n.V, m.code} = '{v, 1};
endmodule
")
    .expect_err("assignment-pattern member-select accepted");
    assert!(e.contains("net 'n' of a user-defined nettype selects part of it"), "{e}");
}
