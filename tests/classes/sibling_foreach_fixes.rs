//! Sibling `foreach` fixes (§6.16, §7.2, §12.7.3):
//! - #1813: two-variable `foreach (q[k, i])` and selected `foreach (q[k][i])`
//!   over string collections
//! - #1814: `foreach (r.txt[i])` over `string` members of unpacked structs
//! - #1815: `foreach (t.tag[i])` over non-string struct array members named
//!   like a class `string` property
//! - #1816: `foreach` over vector, descending, multi-D, and string-array
//!   members of unpacked structs
//! - #1817: `foreach (idx[i])` over a module vector named like a struct member

#[test]
fn foreach_struct_member_collision_and_shapes_1813_to_1817() {
    let sv = r#"
typedef struct {
  int tag[7];
} tag_rec_t;

typedef struct {
  string txt;
  logic [7:0] lanes;
  int d[3:1];
  int tile[2][3];
  string label[2];
} rich_t;

typedef struct {
  int idx[3];
} idx_t;

class Holder;
  string tag = "ab";
  tag_rec_t t;
  rich_t w;
  string q[$];
  string aa[string];
  string fa[2];

  function new();
    foreach (t.tag[i]) t.tag[i] = i + 10;
    w.txt = "hello";
    w.lanes = 8'hA5;
    w.label[0] = "abc";
    w.label[1] = "wxyz";
    q = '{"ab", "cde", ""};
    aa["k1"] = "xy";
    aa["k2"] = "z";
    fa[0] = "hi";
    fa[1] = "!";
  endfunction

  function void check_all(rich_t farg, output int fails);
    int c1 = 0, s1 = 0, c2 = 0, s2 = 0, cs = 0;
    int ct1 = 0, ct2 = 0, ct3 = 0;
    int cl = 0, lfirst = -1, llast = -1;
    int cd = 0, dseq = 0;
    int ctile = 0;
    int clab = 0;
    int cq = 0, caa = 0, cfa = 0, csel = 0;
    fails = 0;

    // #1815: int array member named `tag` next to `string tag`
    foreach (t.tag[i]) begin c1++; s1 += i; end
    foreach (this.t.tag[i]) begin c2++; s2 += i; end
    foreach (tag[i]) cs++;
    if (c1 != 7 || s1 != 21) begin $display("FAIL 1815_bare %0d %0d", c1, s1); fails++; end
    if (c2 != 7 || s2 != 21) begin $display("FAIL 1815_this %0d %0d", c2, s2); fails++; end
    if (cs != 2) begin $display("FAIL 1815_strprop %0d", cs); fails++; end

    // #1814: string member of unpacked struct (bare, this, formal)
    foreach (w.txt[i]) ct1++;
    foreach (this.w.txt[i]) ct2++;
    foreach (farg.txt[i]) ct3++;
    if (ct1 != 5 || ct2 != 5 || ct3 != 6) begin
      $display("FAIL 1814 %0d %0d %0d", ct1, ct2, ct3); fails++;
    end

    // #1816: vector descending, descending unpacked, 2D unpacked, string array member
    foreach (w.lanes[i]) begin
      if (cl == 0) lfirst = i;
      llast = i;
      cl++;
    end
    if (cl != 8 || lfirst != 7 || llast != 0) begin
      $display("FAIL 1816_lanes %0d %0d %0d", cl, lfirst, llast); fails++;
    end
    foreach (w.d[i]) begin cd++; dseq = dseq * 10 + i; end
    if (cd != 3 || dseq != 321) begin
      $display("FAIL 1816_desc %0d %0d", cd, dseq); fails++;
    end
    foreach (w.tile[i, j]) ctile++;
    if (ctile != 6) begin $display("FAIL 1816_tile %0d", ctile); fails++; end
    foreach (w.label[k, i]) clab++;
    if (clab != 7) begin $display("FAIL 1816_label %0d", clab); fails++; end

    // #1813: 2-var foreach over class string collections + selected elem
    foreach (q[k, i]) cq++;
    foreach (aa[k, i]) caa++;
    foreach (fa[k, i]) cfa++;
    foreach (q[1][i]) csel++;
    if (cq != 5 || caa != 3 || cfa != 3 || csel != 3) begin
      $display("FAIL 1813_cls %0d %0d %0d %0d", cq, caa, cfa, csel); fails++;
    end
  endfunction
endclass

module top;
  Holder h;
  rich_t mr[2];
  idx_t mi;
  logic [7:0] idx;
  string mq[$];
  string mfa[2];
  int fails;

  initial begin
    int c_ht = 0, c_mr = 0, c_idx = 0, c_mq = 0, c_mfa = 0, c_hl = 0;
    fails = 0;
    h = new;
    mr[1].txt = "world!";
    h.check_all(mr[1], fails);

    // #1815 via handle outside class
    foreach (h.t.tag[i]) c_ht++;
    if (c_ht != 7) begin $display("FAIL 1815_handle %0d", c_ht); fails++; end

    // #1814 via module struct array element
    foreach (mr[1].txt[i]) c_mr++;
    if (c_mr != 6) begin $display("FAIL 1814_marr %0d", c_mr); fails++; end

    // #1816 via handle outside class
    foreach (h.w.lanes[i]) c_hl++;
    if (c_hl != 8) begin $display("FAIL 1816_handle_lanes %0d", c_hl); fails++; end

    // #1817: module vector `idx` next to struct variable `mi` with member `int idx[3]`
    foreach (idx[i]) c_idx++;
    if (c_idx != 8) begin $display("FAIL 1817 %0d", c_idx); fails++; end

    // #1813: module string collections
    mq = '{"ab", "cde", ""};
    mfa[0] = "pq"; mfa[1] = "rst";
    foreach (mq[k, i]) c_mq++;
    foreach (mfa[k, i]) c_mfa++;
    if (c_mq != 5 || c_mfa != 5) begin $display("FAIL 1813_mod %0d %0d", c_mq, c_mfa); fails++; end

    $display("FAILS=%0d", fails);
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(sv, 1000).unwrap();
    let out: String = sim.output.iter().map(|o| o.message.as_str()).collect::<Vec<_>>().join("\n");
    assert!(out.contains("FAILS=0"), "output:\n{out}");
}
