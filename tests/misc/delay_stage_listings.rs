//! §21.2: `$showvars` lists the variables and nets of a scope as the design
//! declares them. Elaboration adds nets to carry delays: a delayed driver's
//! own net among several drivers (`u$drv0`, with `u$drv0c` for the control
//! of a zero-delay tristate primitive), a delayed net's driver side
//! (`n$netdrv`) and a decaying trireg's `k$chargedrv` and `k$decay0`. They
//! are not design objects, so the listing leaves them out, as waveform
//! dumps and toggle coverage do. Nets the user names with a `$` stay.
use xezim::simulate;

#[test]
fn showvars_leaves_out_delay_stage_nets() {
    let src = r#"`timescale 1ns/1ns
module top;
  reg a, b, c, e;
  wire u, v, \p$q , s$t;
  wire #2 n;
  trireg #(0, 0, 9) k;
  bufif1 #0 (u, a, c);
  bufif1 #0 (u, b, e);
  bufif1 #1 (v, a, c);
  bufif1 #1 (v, b, e);
  assign n = a;
  assign n = b;
  nmos #0 (k, a, c);
  assign \p$q = a;
  assign s$t = c;
  initial begin
    a = 0; b = 0; c = 0; e = 0;
    #3 $showvars;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("{e}"));
    let vars: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|l| l.message.strip_prefix("top.")?.split_once(" ("))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        vars,
        ["a", "b", "c", "e", "k", "n", "p$q", "s$t", "u", "v"],
        "{:?}",
        sim.output.iter().map(|l| &l.message).collect::<Vec<_>>()
    );
}
