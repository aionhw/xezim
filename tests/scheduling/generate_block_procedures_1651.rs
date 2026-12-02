//! §9.2.3, §9.3.4, §23.6, §27.6, #1651: the procedures of a generate block
//! run in the block's scope. A final procedure keeps its locals per block
//! (and per instance) and prints the block in `%m`; a final procedure's
//! label names its block for `%m` and `disable`; a path through a
//! procedure's label (`blk.k`) names the local of the same block, from the
//! procedure itself and from the other procedures of the block; and a
//! rooted path into a generate block that holds only procedures resolves.
//! Expected values checked on the reference simulator.

fn lines(src: &str) -> Vec<String> {
    let out = xezim::simulate(src, 1000).expect("simulate");
    out.output.iter().map(|l| l.message.clone()).collect()
}

fn expect(src: &str, want: &[&str]) {
    let got = lines(src);
    for w in want {
        assert!(got.iter().any(|g| g == w), "missing {w:?} in {got:?}");
    }
}

#[test]
fn generate_final_procedures_keep_their_locals_and_scope() {
    expect(
        r#"
module tb;
  for (genvar g = 0; g < 3; g++) begin : gf
    final begin : fb
      int k;
      $display("FIN g=%0d k=%0d %m", g, k);
      k = 10 + g;
    end
  end
  for (genvar g = 0; g < 2; g++) begin : gu
    final begin
      int k;
      $display("FINU g=%0d k=%0d %m", g, k);
      k = 20 + g;
    end
  end
  initial #5 $finish;
endmodule
"#,
        &[
            "FIN g=0 k=0 tb.gf[0].fb",
            "FIN g=1 k=0 tb.gf[1].fb",
            "FIN g=2 k=0 tb.gf[2].fb",
            "FINU g=0 k=0 tb.gu[0]",
            "FINU g=1 k=0 tb.gu[1]",
        ],
    );
}

#[test]
fn instance_final_procedures_keep_their_locals_and_scope() {
    expect(
        r#"
module sub #(parameter int ID = 0);
  final begin : fb
    int k;
    $display("SUBFIN %0d k=%0d %m", ID, k);
    k = 10 + ID;
  end
  for (genvar g = 0; g < 2; g++) begin : gs
    final begin : gfb
      int k;
      $display("SUBGFIN %0d %0d k=%0d %m", ID, g, k);
      k = 20 + g;
    end
  end
endmodule
module tb;
  sub #(0) u0();
  sub #(1) u1();
  final begin : tf
    int k;
    $display("TOPFIN k=%0d %m", k);
  end
  initial #5 $finish;
endmodule
"#,
        &[
            "SUBFIN 0 k=0 tb.u0.fb",
            "SUBFIN 1 k=0 tb.u1.fb",
            "SUBGFIN 0 0 k=0 tb.u0.gs[0].gfb",
            "SUBGFIN 0 1 k=0 tb.u0.gs[1].gfb",
            "SUBGFIN 1 0 k=0 tb.u1.gs[0].gfb",
            "SUBGFIN 1 1 k=0 tb.u1.gs[1].gfb",
            "TOPFIN k=0 tb.tf",
        ],
    );
}

#[test]
fn final_procedure_label_names_its_block() {
    let got = lines(
        r#"
module tb;
  int n;
  final begin : fb
    for (int i = 0; i < 5; i++) begin
      n = i;
      if (i == 2) disable fb;
    end
    $display("FD not reached n=%0d", n);
  end
  final begin : fm
    $display("FD2 n=%0d %m", n);
  end
  initial #1 $finish;
endmodule
"#,
    );
    assert!(got.iter().any(|g| g == "FD2 n=2 tb.fm"), "{got:?}");
    assert!(!got.iter().any(|g| g.starts_with("FD not reached")), "{got:?}");
}

#[test]
fn path_through_a_procedure_label_in_a_generate_block() {
    expect(
        r#"
module tb;
  logic clk = 0;
  always #5 clk = ~clk;
  for (genvar g = 0; g < 3; g++) begin : gh
    initial begin : blk
      int k;
      k = 10 + g;
      @(posedge clk);
      $display("SELF g=%0d k=%0d blk.k=%0d", g, k, blk.k);
      blk.k = blk.k + 100;
      $display("SELF2 g=%0d k=%0d", g, k);
    end
    initial begin
      #1 $display("SIB g=%0d blk.k=%0d", g, blk.k);
    end
  end
  initial begin
    #1 $display("HIER %0d %0d %0d", gh[0].blk.k, gh[1].blk.k, gh[2].blk.k);
    gh[1].blk.k = 55;
    #20 $finish;
  end
endmodule
"#,
        &[
            "HIER 10 11 12",
            "SIB g=0 blk.k=10",
            "SIB g=1 blk.k=11",
            "SIB g=2 blk.k=12",
            "SELF g=0 k=10 blk.k=10",
            "SELF g=1 k=55 blk.k=55",
            "SELF g=2 k=12 blk.k=12",
            "SELF2 g=0 k=110",
            "SELF2 g=1 k=155",
            "SELF2 g=2 k=112",
        ],
    );
}

#[test]
fn path_through_a_procedure_label_in_instances_and_nested_blocks() {
    expect(
        r#"
module sub #(parameter int ID = 0);
  logic clk = 0;
  for (genvar g = 0; g < 2; g++) begin : gs
    initial begin : blk
      int k;
      k = 100 * ID + g;
      #1 $display("SUBLP %0d %0d blk.k=%0d", ID, g, blk.k);
    end
    always @(posedge clk) begin : ab
      int c;
      c = c + 1 + g;
      $display("SUBAB %0d %0d ab.c=%0d", ID, g, ab.c);
    end
  end
  initial begin #2 clk = 1; #1 clk = 0; #1 clk = 1; end
endmodule
module tb;
  sub #(0) u0();
  sub #(1) u1();
  if (1) begin : gif
    initial begin : blk
      int k;
      k = 7;
      blk.k = blk.k + 1;
      #1 $display("GIF blk.k=%0d k=%0d", blk.k, k);
    end
  end
  for (genvar g = 0; g < 2; g++) begin : go
    for (genvar h = 0; h < 2; h++) begin : gi
      initial begin : blk
        int k;
        k = 10 * g + h;
        #2 $display("NESTGEN %0d %0d blk.k=%0d", g, h, blk.k);
      end
    end
  end
  initial #10 $finish;
endmodule
"#,
        &[
            "SUBLP 0 0 blk.k=0",
            "SUBLP 0 1 blk.k=1",
            "SUBLP 1 0 blk.k=100",
            "SUBLP 1 1 blk.k=101",
            "SUBAB 0 0 ab.c=1",
            "SUBAB 0 1 ab.c=2",
            "SUBAB 1 0 ab.c=1",
            "SUBAB 1 1 ab.c=2",
            "SUBAB 0 0 ab.c=2",
            "SUBAB 0 1 ab.c=4",
            "SUBAB 1 0 ab.c=2",
            "SUBAB 1 1 ab.c=4",
            "GIF blk.k=8 k=8",
            "NESTGEN 0 0 blk.k=0",
            "NESTGEN 0 1 blk.k=1",
            "NESTGEN 1 0 blk.k=10",
            "NESTGEN 1 1 blk.k=11",
        ],
    );
}

/// §23.6, §27.6: the hierarchical-name check knows a generate block that
/// holds only procedures (the CLI runs it).
#[test]
fn rooted_path_into_a_generate_block_of_procedures() {
    let dir = std::env::temp_dir().join(format!("xezim_1651_rooted_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.sv");
    std::fs::write(
        &file,
        r#"
module tb;
  logic clk = 0;
  always #5 clk = ~clk;
  for (genvar g = 0; g < 2; g++) begin : gh
    initial begin : blk
      int k;
      k = 10 + g;
      @(posedge clk);
      $display("T2SELF g=%0d blk.k=%0d gh_blk=%0d tbk=%0d", g, blk.k, gh[g].blk.k, tb.gh[g].blk.k);
    end
  end
  initial begin
    #1 $display("T2HIER %0d %0d", tb.gh[0].blk.k, tb.gh[1].blk.k);
    #20 $finish;
  end
endmodule
"#,
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--no-cache")
        .arg(&file)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).to_string()
        + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    for want in [
        "T2HIER 10 11",
        "T2SELF g=0 blk.k=10 gh_blk=10 tbk=10",
        "T2SELF g=1 blk.k=11 gh_blk=11 tbk=11",
    ] {
        assert!(text.lines().any(|l| l == want), "missing {want:?} in {text}");
    }
}
