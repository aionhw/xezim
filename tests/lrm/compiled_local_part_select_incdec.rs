//! §11.5.1: an indexed part-select store with a signed run-time base into a
//! subroutine local writes only the bits inside the local, so a negative
//! base still writes the field's upper bits (`y[-4 +: 8]` sets `y[3:0]`)
//! and a base past the local writes nothing; §12.7.1: the same store in a
//! `for` loop whose variable starts at a run-time value; §11.4.2:
//! increments and decrements of locals and module variables in a module
//! process. All compile (#1699). Expected values from the reference
//! simulator.

const PART_INCDEC: &str = r#"
module part_incdec;
  logic clk;
  int base_q [$];
  bit [15:0] res [$];
  int cnt;
  logic [7:0] lc;
  task automatic place (input int b);
    bit [15:0] y;
    logic [15:0] z;
    int k;
    y = 16'h0000;
    z = 16'h0000;
    y[b +: 8] = 8'hA5;
    z[b +: 4] = 4'bx1z0;
    k = b;
    k++;
    k--;
    --k;
    res.push_back(y);
    res.push_back(z);
    cnt = cnt + k;
  endtask
  task automatic merge (input int first, input bit [31:0] w);
    bit [31:0] t;
    t = 32'hffff_ffff;
    for (int i = first; i < 4; i++)
      t[(i*8)+:8] = w[(i*8)+:8];
    res.push_back(t[31:16]);
    res.push_back(t[15:0]);
  endtask
  always @(posedge clk) begin
    place(base_q[0]);
    merge(base_q[0] / 4, 32'h1234_5678);
    void'(base_q.pop_front());
    lc++;
  end
  initial begin
    lc = 8'hfe;
    base_q = '{0, 4, -4, -8, 12, 20};
    repeat (6) begin #5 clk = 1; #5 clk = 0; end
    foreach (res[i]) $display("res[%0d]=%h", i, res[i]);
    $display("cnt=%0d lc=%h", cnt, lc);
    $finish;
  end
endmodule
"#;

#[test]
fn signed_base_part_select_and_incdec_in_module_process() {
    let sim = xezim::simulate(PART_INCDEC, 100_000).expect("simulate failed");
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    let want = [
        "res[0]=00a5",
        "res[1]=0004",
        "res[2]=1234",
        "res[3]=5678",
        "res[4]=0a50",
        "res[5]=0040",
        "res[6]=1234",
        "res[7]=56ff",
        "res[8]=000a",
        "res[9]=0000",
        "res[10]=1234",
        "res[11]=5678",
        "res[12]=0000",
        "res[13]=0000",
        "res[14]=1234",
        "res[15]=5678",
        "res[16]=5000",
        "res[17]=4000",
        "res[18]=12ff",
        "res[19]=ffff",
        "res[20]=0000",
        "res[21]=0000",
        "res[22]=ffff",
        "res[23]=ffff",
        "cnt=18 lc=04",
    ];
    for w in want {
        assert!(out.iter().any(|l| l == w), "missing {w:?} in {out:?}");
    }
}

#[test]
fn signed_base_part_select_and_incdec_compile() {
    let dir = std::env::temp_dir().join(format!("xezim_part_incdec_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.sv");
    std::fs::write(&path, PART_INCDEC).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "part_incdec"])
        .arg(&path)
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    for reason in [
        "reason=For_init_vardecl",
        "reason=blocking_frame_target",
        "reason=Expr_PreIncr",
        "reason=Expr_PreDecr",
    ] {
        assert!(!text.contains(reason), "{reason}:\n{text}");
    }
}
