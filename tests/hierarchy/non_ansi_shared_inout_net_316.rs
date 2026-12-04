//! IEEE 1800-2023 §23.2.2.1 (xezim-core#316): a non-ANSI module header whose
//! explicit port expressions alias two external ports onto one internal inout
//! net (`module bridge(.plus(w), .minus(w)); inout [15:0] w;`) bridges drivers
//! bidirectionally across both external nets.

#[test]
fn non_ansi_two_ports_sharing_one_inout_net() {
    let src = r#"
module bridge(.plus(w), .minus(w));
  inout [15:0] w;
endmodule
module top;
  wire [15:0] a, b;
  logic [15:0] da = 'z, db = 'z;
  assign a = da;
  assign b = db;
  bridge u(.plus(a), .minus(b));
  initial begin
    da = 16'hc35a;          #1 $display("left: a=%h b=%h", a, b);
    da = 'z; db = 16'h3ca5; #1 $display("right: a=%h b=%h", a, b);
    db = 'z;                #1 $display("released: a=%h b=%h", a, b);
    da = 16'hc35a; db = 16'h3ca5; #1 $display("opposed: a=%h b=%h", a, b);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 20).expect("simulate shared inout bridge");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        lines,
        vec![
            "left: a=c35a b=c35a",
            "right: a=3ca5 b=3ca5",
            "released: a=zzzz b=zzzz",
            "opposed: a=xxxx b=xxxx",
        ]
    );
}
