//! IEEE 1800-2023 §23.9, §27.4: a name the running method declares is that
//! local, whatever else in the design ends in the same name. In a method of a
//! class declared in an instantiated module, comparing a local `i` searched
//! every signal named `i`, and each generate iteration has one: the genvar's
//! implicit localparam. The deterministic work counter `leaf_name_candidates`
//! must not grow with the method's loop count.

/// `n` generate iterations over `i` beside a method that loops over its own.
fn design(n: usize, loops: usize) -> String {
    format!(
        r#"
module leaf;
  for (genvar i = 0; i < {n}; i++) begin : g
    wire w;
  end
endmodule
module tb;
  class runner;
    int hits;
    task run;
      for (int i = 0; i < {loops}; i++) begin
        if (i == 7) hits++;
        #1;
      end
    endtask
  endclass
  initial begin
    automatic runner r = new;
    r.run;
    $display("LOCAL_NAME hits=%0d", r.hits);
  end
endmodule
module top;
  leaf u ();
  tb t ();
endmodule
"#
    )
}

/// The design's answer and the work counter at its end.
fn run(n: usize, loops: usize) -> (String, u64) {
    let sim = xezim::simulate(&design(n, loops), 1000).expect("simulate");
    let line = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .find(|m| m.contains("LOCAL_NAME"))
        .expect("the design reports its hits");
    (line.trim().to_string(), sim.leaf_name_candidates())
}

#[test]
fn a_method_local_is_not_searched_for_among_generate_iterations() {
    let (short, few) = run(200, 20);
    let (long, many) = run(200, 200);
    assert_eq!(short, "LOCAL_NAME hits=1");
    assert_eq!(long, short);
    assert_eq!(few, many, "the search grew with the loop count");
}
