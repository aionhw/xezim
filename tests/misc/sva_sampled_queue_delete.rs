//! IEEE 1800-2023 §16.6: elements of dynamic arrays, queues, and
//! associative arrays sampled for assertion expression evaluation "shall
//! continue to exist within the scope of the assertion until the assertion
//! expression evaluation completes", even if removed or resized first.

#[test]
fn sampled_collection_elements_survive_delete_before_evaluation() {
    let sim = xezim::simulate(
        r#"
module t; logic c=0,a=0; byte q[$]; byte d[]; byte m[int]; int pc=0,fc=0;
 always @(posedge c) begin q.delete(); d.delete(); m.delete(0); end
 a1: assert property(@(posedge c) a|->q[0]==1) pc++; else fc++;
 a2: assert property(@(posedge c) a|->d[0]==2) pc++; else fc++;
 a3: assert property(@(posedge c) a|->m[0]==3) pc++; else fc++;
 initial begin q.push_back(1); d=new[1]; d[0]=2; m[0]=3;
  #2 a=1; #3 c=1; #5 c=0; #6;
  $display("pc=%0d fc=%0d qsize=%0d msize=%0d",pc,fc,q.size(),m.size());
  $finish; end
endmodule
"#,
        1000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert_eq!(lines, ["pc=3 fc=0 qsize=0 msize=0"]);
}
