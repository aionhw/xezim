//! IEEE 1800-2023 §28.16.2: the third delay of a trireg is its charge decay
//! time. The stored charge turns to x that long after the drivers turn off,
//! unless a driver drives the net again first. The charge never decayed.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn the_charge_of_the_standards_example_decays_after_fifty_units() {
    // §28.16.2.2 Example 2: the release at 10 is cut short by the drive at
    // 40; the one at 50 runs out at 100.
    let out = lines(
        r#"
module capacitor;
  logic data, gate;
  trireg (large) #(0, 0, 50) cap1;
  nmos nmos1 (cap1, data, gate);
  initial begin
    $monitor("R %0d data=%v gate=%v cap1=%v", $time, data, gate, cap1);
    data = 1;
    gate = 1;
    #10 gate = 0;
    #30 gate = 1;
    #10 gate = 0;
    #100 $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R 0 data=St1 gate=St1 cap1=St1",
            "R 10 data=St1 gate=St0 cap1=La1",
            "R 40 data=St1 gate=St1 cap1=St1",
            "R 50 data=St1 gate=St0 cap1=La1",
            "R 100 data=St1 gate=St0 cap1=LaX",
        ]
    );
}

#[test]
fn decay_starts_when_the_drivers_turn_off() {
    // `b` delays a rise by 2 and a fall by 3, but its charge decays 5 after
    // the driver turns off; the third delay is no turn-off delay. Only the
    // released bit of `v` decays, and a decayed bit stays x until it is
    // driven again. `$monitor` prints value changes, not strength changes.
    let out = lines(
        r#"
module t;
  reg d = 1, en = 1, e1 = 1;
  trireg (small) #(0, 0, 5) a;
  trireg #(2, 3, 5) b;
  trireg [1:0] #(0, 0, 5) v;
  bufif1 (a, d, en);
  bufif1 (b, d, en);
  assign v = {e1 ? d : 1'bz, d};
  initial begin
    $monitor("R %0t a=%v b=%b v=%b", $time, a, b, v);
    #10 en = 0; e1 = 0;
    #10 d = 0; en = 1;
    #10 en = 0;
    #10 $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R 0 a=St1 b=x v=11",
            "R 2 a=St1 b=1 v=11",
            "R 15 a=SmX b=x v=x1",
            "R 20 a=St0 b=x v=x0",
            "R 23 a=St0 b=0 v=x0",
            "R 35 a=SmX b=x v=x0",
        ]
    );
}
