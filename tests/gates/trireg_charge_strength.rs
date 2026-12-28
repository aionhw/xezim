//! IEEE 1800-2023 §6.3.2.1, §6.6.4: a trireg holds its charge at the size it
//! is declared with, `small`, `medium` (the default) or `large`. Every charge
//! was shown as medium (`%v` `Me`).

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn a_trireg_holds_its_charge_at_its_declared_size() {
    let out = lines(
        r#"
module m(input d, en);
  trireg (small) s;
  bufif1 (s, d, en);
endmodule
module t;
  reg d = 1, en = 1, c = 0;
  always #1 c = ~c;
  trireg (small) s;
  trireg (medium) m;
  trireg (large) l;
  trireg n;
  bufif1 (s, d, en);
  bufif1 (m, d, en);
  bufif1 (l, d, en);
  bufif1 (n, d, en);
  m u(d, en);
  if (1) begin : g
    trireg (large) l;
    bufif1 (l, d, en);
  end
  always @(posedge c) $display("R s=%v m=%v l=%v n=%v u.s=%v g.l=%v", s, m, l, n, u.s, g.l);
  initial begin
    #2 en = 0;
    #2 d = 0; en = 1;
    #2 en = 0;
    #2 $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R s=St1 m=St1 l=St1 n=St1 u.s=St1 g.l=St1",
            "R s=Sm1 m=Me1 l=La1 n=Me1 u.s=Sm1 g.l=La1",
            "R s=St0 m=St0 l=St0 n=St0 u.s=St0 g.l=St0",
            "R s=Sm0 m=Me0 l=La0 n=Me0 u.s=Sm0 g.l=La0",
        ]
    );
}

#[test]
fn a_weak_driver_overrides_a_large_charge() {
    // A large charge is stronger than a weak drive on the §28.12 scale, but a
    // driven trireg takes its driver's value.
    let out = lines(
        r#"
module t;
  reg d = 1, en = 1;
  trireg (large) w, p;
  assign (weak0, weak1) w = en ? d : 1'bz;
  assign (pull0, pull1) p = en ? d : 1'bz;
  initial begin
    #1 $display("R w=%v p=%v", w, p);
    en = 0; #1 $display("R w=%v p=%v", w, p);
    d = 0; en = 1; #1 $display("R w=%v p=%v", w, p);
    en = 0; #1 $display("R w=%v p=%v", w, p);
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R w=We1 p=Pu1",
            "R w=La1 p=La1",
            "R w=We0 p=Pu0",
            "R w=La0 p=La0"
        ]
    );
}

/// §6.6.4.1: larger charge wins, equal conflicting charges yield X.
/// Disconnecting restores the strength of the receiving capacitor.
#[test]
fn trireg_charge_sharing_through_a_switch() {
    let out = lines(
        r#"
module top;
  reg en=0, drive=1;
  trireg (large) a;
  trireg (small) b;
  trireg (medium) c, d;
  assign a=drive?1'b1:1'bz;
  assign b=drive?1'b0:1'bz;
  assign c=drive?1'b1:1'bz;
  assign d=drive?1'b0:1'bz;
  tranif1 g(a,b,en), h(c,d,en);
  initial begin
    #1 drive=0; #1 $display("R %b%b %b%b",a,b,c,d);
    en=1; #1 $display("R %v %v %v %v",a,b,c,d);
    en=0; #1 $display("R %v %v",a,b);
  end
endmodule
"#,
    );
    assert_eq!(out, ["R 10 10", "R La1 La1 MeX MeX", "R La1 Sm1"]);
}
