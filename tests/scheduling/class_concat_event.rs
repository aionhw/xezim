//! IEEE 1800-2023 §9.4.2, §11.4.12: an event control on a concatenation or
//! replication of class properties (`@({a, cfg.p})`, `@({2{cfg.p}})`) waits
//! for a change of its value, and an edge of one (`@(posedge {a, cfg.p})`)
//! is the edge of its LSB. Such an expression armed on no signal, so the wait
//! returned at once: in a class task and at module scope through handles.

const SRC: &str = r#"
class ccev_cfg; bit p, h1, h2; bit [3:0] v; endclass
class ccev_mon;
  ccev_cfg cfg = new;
  bit a;
  bit [1:0] b2;
  int n1, n2, n3, n4, n5, n6, n7, n8;
  task w1(); forever begin @({a, cfg.p}); n1++; if (n1 > 20) break; end endtask
  task w2(); forever begin @({a, a}); n2++; if (n2 > 20) break; end endtask
  task w3(); forever begin @({2{cfg.p}}); n3++; if (n3 > 20) break; end endtask
  task w4(); forever begin @(posedge {a, cfg.p}); n4++; if (n4 > 20) break; end endtask
  task w5(); forever begin @({cfg.v[1:0], b2}); n5++; if (n5 > 20) break; end endtask
  task w6(); forever begin @({a, ccev.x}); n6++; if (n6 > 20) break; end endtask
  task w7(); forever begin @({a, cfg.p} or cfg.h1); n7++; if (n7 > 20) break; end endtask
  task w8(); forever begin @(negedge {cfg.h1, cfg.h2}); n8++; if (n8 > 20) break; end endtask
endclass
module ccev;
  ccev_mon m;
  bit x;
  int k1, k2;
  initial begin
    m = new;
    fork m.w1(); m.w2(); m.w3(); m.w4(); m.w5(); m.w6(); m.w7(); m.w8(); join_none
    fork
      forever begin @({m.a, m.cfg.p}); k1++; if (k1 > 20) break; end
      forever begin @(posedge {m.a, m.cfg.p}); k2++; if (k2 > 20) break; end
    join_none
    #10 m.a = 1;
    #10 begin m.cfg.p = 1; m.a = 0; end
    #10 m.cfg.h1 = 1;
    #10 begin m.cfg.h1 = 0; m.cfg.h2 = 1; end
    #10 m.cfg.h2 = 0;
    #10 m.cfg.v = 4'b0110;
    #10 m.b2 = 2'b01;
    #10 x = 1;
    #10 m.cfg.p = 0;
    #10;
    $display("class n1=%0d n2=%0d n3=%0d n4=%0d n5=%0d n6=%0d n7=%0d n8=%0d",
             m.n1, m.n2, m.n3, m.n4, m.n5, m.n6, m.n7, m.n8);
    $display("module k1=%0d k2=%0d", k1, k2);
    $finish;
  end
endmodule
"#;

#[test]
fn concat_of_class_properties_waits_for_a_value_change() {
    let sim = xezim::simulate(SRC, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("class n1=3 n2=2 n3=2 n4=1 n5=2 n6=3 n7=5 n8=1")),
        "class-task waits: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("module k1=3 k2=1")),
        "module-scope waits through handles: {lines:?}"
    );
}
