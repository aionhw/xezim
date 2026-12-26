//! §7.4.2, §20.6.1: `$typename` prints the declared range of each unpacked
//! dimension. A descending one of a class property (`int d[7:4]`) was printed
//! low bound first, as `int$[4:7]`; a module variable's was right.
use xezim::simulate;

#[test]
fn typename_keeps_the_direction_of_a_class_property_dimension() {
    let sim = simulate(
        r#"
module t;
  class B; int bd[7:4]; endclass
  class C extends B;
    int d[7:4]; int u[4:7]; int z[3]; string s[2:0];
    logic [7:0] m[3:1][0:1]; logic [7:0] n[0:1][3:1]; int c3[1:0][2:0][0:1];
    static int sd[7:4]; static int su[4:7]; static int sm[3:1][0:1];
    function void show(); $display("%s %s", $typename(d), $typename(sd)); endfunction
  endclass
  C c; int md[7:4];
  initial begin
    c = new;
    $display("%s %s %s", $typename(c.d), $typename(c.u), $typename(c.z));
    $display("%s %s", $typename(c.s), $typename(c.bd));
    $display("%s %s", $typename(c.m), $typename(c.n));
    $display("%s %s", $typename(c.m[2]), $typename(c.n[1]));
    $display("%s", $typename(c.c3));
    $display("%s %s %s", $typename(c.sd), $typename(c.su), $typename(c.sm));
    c.show();
    $display("%s %s", $typename(md), $typename(c.d[5]));
  end
endmodule
"#,
        1_000,
    )
    .expect("simulate failed");
    let msgs: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        msgs,
        [
            "int$[7:4] int$[4:7] int$[0:2]",
            "string[2:0] int$[7:4]",
            "logic[7:0]$[3:1][0:1] logic[7:0]$[0:1][3:1]",
            "reg[7:0]$[0:1] reg[7:0]$[3:1]",
            "int$[1:0][2:0][0:1]",
            "int$[7:4] int$[4:7] int$[3:1][0:1]",
            "int$[7:4] int$[7:4]",
            "int$[7:4] int",
        ]
    );
}
