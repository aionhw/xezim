//! §7.5, §7.10: blocking stores to an element of a design-scope dynamic array
//! or queue, and to a member of a packed-struct element, compile
//! (`Insn::StoreDynElem`) and behave as the interpreter's store: growth at
//! `size()`, ignored writes past it, x/z bits in a 4-state element, signed
//! elements, increments and decrements of elements and members, and
//! readers of the collection re-evaluated after the write (#1699).

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn fallback_sites(src: &str, top: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_dyn_store_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.sv");
    std::fs::write(&path, src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", top])
        .arg(&path)
        .env("XEZIM_FALLBACK_SITES", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const DYN_STORE: &str = r#"
module dyn_store;
  typedef struct packed { logic [3:0] tag; bit [7:0] cnt; longint unsigned addr; } E;
  E eq [$];
  int iq [$];
  int signed sq [$];
  logic [7:0] lq [$];
  int da [];
  int k, n;
  logic clk;
  task automatic bump (input int j);
    eq[j].cnt--;
    eq[j].addr = eq[j].addr + 64'h1_0000_0001;
    iq[j]++;
  endtask
  always @(posedge clk) begin
    n++;
    case (n)
      1: begin
        iq[0] = 11; iq[k] = 22; iq[2] = 33;          // in range, append at size
        iq[9] = 44;                                   // past size: ignored
        sq[0] = -5; sq[0]--; --sq[0];
        lq[0] = 8'bx1z0_1010; lq[1] = 8'h5a;          // x/z kept in 4-state element
        eq[0].tag = 4'bx01z; eq[k].cnt = 8'd200; eq[0].addr = 64'hfedc_ba98_7654_3210;
        da[1] = 7; da[k+5] = 9;                       // OOB dynamic array write ignored
      end
      2: begin
        for (int i = n - 2; i < 2; i++) bump(i);
        eq[3].cnt = 1;                                // past size: ignored
        eq[k].tag++;
        k = 'x;
      end
      3: begin
        iq[k] = 99;                                   // x index
        eq[k].cnt = 5;                                // x index member
        k = 1;
        eq[k - 1] = '0;
      end
    endcase
  end
  initial begin
    k = 1;
    iq.push_back(1); iq.push_back(2);
    sq.push_back(0);
    lq.push_back(0); lq.push_back(0);
    eq.push_back('{tag: 4'h3, cnt: 8'd1, addr: 64'd10});
    eq.push_back('{tag: 4'h4, cnt: 8'd2, addr: 64'd20});
    da = new[3];
    repeat (4) begin #5 clk = 1; #5 clk = 0; end
    $display("iq %0d %p", iq.size(), iq);
    $display("sq %p", sq);
    $display("lq %b %h", lq[0], lq[1]);
    $display("eq %0d %b %0d %h", eq.size(), eq[0].tag, eq[0].cnt, eq[0].addr);
    $display("eq1 %h %0d %h", eq[1].tag, eq[1].cnt, eq[1].addr);
    $display("da %p", da);
    $finish;
  end
endmodule
"#;

/// Expected values from the reference simulator.
#[test]
fn dynamic_element_and_member_stores_compile_and_match() {
    let out = lines(DYN_STORE);
    for want in [
        "iq 3 '{99, 23, 33}",
        "sq '{-7}",
        "lq x1z01010 5a",
        "eq 2 0000 0 0000000000000000",
        "eq1 5 199 0000000100000015",
        "da '{0, 7, 0}",
    ] {
        assert!(out.iter().any(|l| l == want), "missing {want:?} in {out:?}");
    }
    let sites = fallback_sites(DYN_STORE, "dyn_store", "a");
    for reason in [
        "reason=dynamic_collection_elem",
        "reason=blocking_target_collection",
        "reason=Expr_PreDecr",
        "reason=Expr_PreIncr",
    ] {
        assert!(!sites.contains(reason), "{reason}:\n{sites}");
    }
}

const COMB_WAKE: &str = r#"
module comb_wake;
  typedef struct packed { bit [7:0] a; bit [7:0] b; } S;
  S q [$];
  int d [];
  bit [7:0] rb;
  int rd;
  int k;
  logic clk;
  always @* rb = q[0].b;
  always @* rd = d[1];
  always @(posedge clk) begin
    q[k].b = q[k].b + 8'd3;
    q[k].a++;
    d[k + 1] = d[k + 1] + 10;
  end
  initial begin
    q.push_back('{a: 8'd1, b: 8'd2});
    d = new[2];
    k = 0;
    #1 clk = 1; #1 clk = 0; #1;
    $display("rb=%0d a=%0d rd=%0d", rb, q[0].a, rd);
    #1 clk = 1; #1 clk = 0; #1;
    $display("rb=%0d a=%0d rd=%0d", rb, q[0].a, rd);
    $finish;
  end
endmodule
"#;

/// §9.4.2.2: an `always @*` reader of the element re-evaluates after a
/// compiled element or member store. Expected values from the reference
/// simulator.
#[test]
fn compiled_element_store_wakes_collection_readers() {
    let out = lines(COMB_WAKE);
    assert!(out.iter().any(|l| l == "rb=5 a=2 rd=10"), "{out:?}");
    assert!(out.iter().any(|l| l == "rb=8 a=3 rd=20"), "{out:?}");
}

const WIDE_MEMBER: &str = r#"
module p4b;
  typedef struct packed { longint unsigned sheet_no; int drips; } J;
  J arr [0:3];
  J q [$];
  int k;
  logic clk;
  always @(posedge clk) begin
    arr[k].sheet_no = 64'h1234_5678_9abc_def0;
    arr[k].drips = -2;
    q[0].sheet_no = 64'h1234_5678_9abc_def1;
  end
  initial begin
    k = 1; q.push_back('0); q.push_back('0);
    #5 clk = 1; #5 clk = 0;
    $display("%h %0d %h", arr[1].sheet_no, arr[1].drips, q[0].sheet_no);
    $finish;
  end
endmodule
"#;

/// §7.2.1, §10.7: a store to a member of an indexed packed-struct element is
/// sized at the member's width. A 64-bit member of a fixed-array element with
/// a run-time index kept only its low 32 bits. Expected values from the
/// reference simulator.
#[test]
fn indexed_struct_member_store_keeps_its_full_width() {
    let out = lines(WIDE_MEMBER);
    assert!(
        out.iter()
            .any(|l| l == "123456789abcdef0 -2 123456789abcdef1"),
        "{out:?}"
    );
}
