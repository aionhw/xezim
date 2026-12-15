//! IEEE 1800-2023 §27.6, §10.3, §9.2.2.2: a continuous assignment or an
//! `always @*` block that reads a signal of a for-generate scope nested in
//! another (`outer[0].inner[0].temp`) depends on that signal. Only the
//! outer level was turned into the signal's name, so the reader depended on
//! `outer[0].inner`, never re-ran and stayed x (a procedural read of the same
//! name was right). One level (`inner[0].temp`) was already right.

#[test]
fn nested_generate_scope_reads_rerun_their_readers() {
    let src = r#"
module top;
  for (genvar i = 0; i < 2; i++) begin : outer
    for (genvar j = 0; j < 2; j++) begin : inner
      wire temp = (j == 0) ^ i;
      reg v = 0;
      if (j == 1) begin : rd
        wire via_outer = outer[0].inner[0].temp;
        wire via_inner = inner[0].temp;
      end
    end
  end
  wire e = outer[1].inner[0].temp;
  wire w = outer[0].inner[1].v;
  reg r;
  always @* r = outer[0].inner[0].v;
  initial begin
    #1 $display("T|%b %b %b %b %b", outer[0].inner[1].rd.via_outer,
                outer[0].inner[1].rd.via_inner, e, w, outer[0].inner[0].temp);
    outer[0].inner[0].v = 1;
    outer[0].inner[1].v = 1;
    #1 $display("T|%b %b", w, r);
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate nested generate reads");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(got, ["T|1 1 0 0 1", "T|1 1"]);
}
