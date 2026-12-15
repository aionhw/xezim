//! IEEE 1800-2023 §10.10: the forms around #1322 in which an unpacked array
//! concatenation item is itself an array — a slice of a fixed array or of one
//! of its rows (§7.4.5), a concatenation returned from a function (§13.4.1)
//! or initializing a class queue property (§8.7), a fixed-array declaration
//! initializer (§6.8) and a continuous assignment (§10.3). Each array item
//! contributes all of its elements, left to right.

fn check(source: &str, expected: &[&str]) {
    let sim = xezim::simulate(source, 100).expect("simulate");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn slices_of_fixed_arrays_and_rows() {
    // §7.4.5: `[b +: w]` and `[b -: w]` select in the array's direction, and
    // an element outside the declared range reads the element default.
    check(
        r#"
module top;
  int a1[4] = '{6, 7, 8, 9};
  int w[4] = '{1, 2, 3, 4};
  int dw[3:0] = '{4, 3, 2, 1};
  int s3[2][3] = '{'{1, 2, 3}, '{6, 7, 8}};
  logic [7:0] b4[4] = '{8'h11, 8'h22, 8'h33, 8'h44};
  string sw[3] = '{"a", "b", "c"};
  int dst[3], q[$], i, d4[4];
  logic [7:0] bd[3];
  string ss[3];
  class C;
    int m[4];
    function new(); m = '{10, 20, 30, 40}; endfunction
  endclass
  C c;
  initial begin
    dst = {a1[0+:2], 5};      $display("T|up %p", dst);
    dst = {w[3-:2], 9};       $display("T|down %p", dst);
    dst = {w[1:2], 9};        $display("T|range %p", dst);
    dst = {dw[2:1], 9};       $display("T|descending %p", dst);
    dst = {dw[1+:2], 9};      $display("T|descending up %p", dst);
    dst = {s3[1][0:1], 5};    $display("T|row %p", dst);
    dst = {s3[1][2-:2], 5};   $display("T|row down %p", dst);
    i = 1;
    dst = {s3[i][i+:2], 5};   $display("T|row variable %p", dst);
    i = 3;
    dst = {a1[i+:2], 5};      $display("T|past end %p", dst);
    bd = {b4[i+:2], 8'h05};   $display("T|four-state past end %h %h %h", bd[0], bd[1], bd[2]);
    q = {a1[1+:2], w[0:1]};   $display("T|queue %p", q);
    ss = {sw[1:2], "z"};      $display("T|string %p", ss);
    c = new;
    dst = {c.m[1+:2], 5};     $display("T|class %p", dst);
    d4 = {a1[0+:2], w[2:3]};  $display("T|two slices %p", d4);
    dst <= {w[3-:2], 7};
    #1 $display("T|nonblocking %p", dst);
  end
endmodule
"#,
        &[
            "T|up '{6, 7, 5}",
            "T|down '{3, 4, 9}",
            "T|range '{2, 3, 9}",
            "T|descending '{3, 2, 9}",
            "T|descending up '{3, 2, 9}",
            "T|row '{6, 7, 5}",
            "T|row down '{7, 8, 5}",
            "T|row variable '{7, 8, 5}",
            "T|past end '{9, 0, 5}",
            "T|four-state past end 44 xx 05",
            "T|queue '{7, 8, 1, 2}",
            r#"T|string '{"b", "c", "z"}"#,
            "T|class '{20, 30, 5}",
            "T|two slices '{6, 7, 3, 4}",
            "T|nonblocking '{3, 4, 7}",
        ],
    );
}

#[test]
fn returned_concatenation_and_queue_property_initializer() {
    // §13.4.1: the returned concatenation is a value of the return type;
    // §8.7: so is a class queue property's initializer.
    check(
        r#"
module top;
  int src[2][2] = '{'{4, 5}, '{6, 7}};
  int whole[2] = '{6, 7};
  typedef int arr3_t[3];
  typedef int q_t[$];
  int dst[3], q[$];
  function automatic arr3_t rf();  return {src[1], src[0][1]}; endfunction
  function automatic arr3_t rw();  return {whole, 9}; endfunction
  function automatic q_t rq();     return {src[1], src[0][1]}; endfunction
  function automatic q_t rqw();    return {whole, whole[0], 8}; endfunction
  function automatic q_t rsl();    int l[4] = '{1, 2, 3, 4}; return {l[1+:2], 9}; endfunction
  class K;
    int q[$] = {whole, 5};
    int e[$] = {1, 2};
  endclass
  K k;
  initial begin
    dst = rf();  $display("T|row %p", dst);
    dst = rw();  $display("T|whole %p", dst);
    q = rq();    $display("T|queue row %0d %p", q.size(), q);
    q = rqw();   $display("T|queue whole %0d %p", q.size(), q);
    q = rsl();   $display("T|local slice %p", q);
    $display("T|direct %p", rw());
    k = new;
    $display("T|property %p %p", k.q, k.e);
  end
endmodule
"#,
        &[
            "T|row '{6, 7, 5}",
            "T|whole '{6, 7, 9}",
            "T|queue row 3 '{6, 7, 5}",
            "T|queue whole 4 '{6, 7, 6, 8}",
            "T|local slice '{2, 3, 9}",
            "T|direct '{6, 7, 9}",
            "T|property '{6, 7, 5} '{1, 2}",
        ],
    );
}

#[test]
fn fixed_array_declaration_initializers() {
    // §6.8: the initializer is an assignment of the whole array, its first
    // element at the left bound (§7.6).
    check(
        r#"
package pk;
  int pw[2] = '{6, 7};
  int pd[3] = {pw, 5};
  int pdn[5:3] = {6, 7, 5};
endpackage
module child;
  int csrc[2][2] = '{'{4, 5}, '{6, 7}};
  int cd[3] = {csrc[1], csrc[0][1]};
endmodule
module top;
  int src[2][2] = '{'{4, 5}, '{6, 7}};
  int whole[2] = '{6, 7};
  int d1[3] = {6, 7, 5};
  int d2[3] = {whole, 5};
  int d3[3] = {src[1], src[0][1]};
  int dn[5:3] = {whole, 5};
  int off[1:3] = {src[1], 5};
  logic [7:0] lb[3] = {8'h1, 8'h2, 8'h3};
  string sd[2] = {"x", "y"};
  child u();
  for (genvar g = 0; g < 1; g++) begin : gb
    int gd[3] = {whole, 4};
  end
  initial begin
    $display("T|d1 %p d2 %p d3 %p", d1, d2, d3);
    $display("T|dn %0d %0d %0d off %0d %0d %0d", dn[5], dn[4], dn[3], off[1], off[2], off[3]);
    $display("T|lb %0d %0d %0d sd %p", lb[0], lb[1], lb[2], sd);
    $display("T|pkg %p %0d %0d %0d", pk::pd, pk::pdn[5], pk::pdn[4], pk::pdn[3]);
    $display("T|child %p gen %p", u.cd, gb[0].gd);
  end
endmodule
"#,
        &[
            "T|d1 '{6, 7, 5} d2 '{6, 7, 5} d3 '{6, 7, 5}",
            "T|dn 6 7 5 off 6 7 5",
            r#"T|lb 1 2 3 sd '{"x", "y"}"#,
            "T|pkg '{6, 7, 5} 6 7 5",
            "T|child '{6, 7, 5} gen '{6, 7, 4}",
        ],
    );
}

#[test]
fn continuous_assignment_of_a_concatenation() {
    // §10.3: each element follows its source.
    check(
        r#"
module top;
  int src[2][2] = '{'{4, 5}, '{6, 7}};
  int whole[2] = '{6, 7};
  int c1[3], c2[3], c3[3], c4[5:3], c5[3];
  int s5;
  assign c1 = {6, 7, 5};
  assign c2 = {whole, 5};
  assign c3 = {src[1], src[0][1]};
  assign c4 = {whole, 5};
  assign c5 = {whole[1], s5, 5};
  initial begin
    s5 = 3;
    #1 $display("T|c1 %p c2 %p c3 %p c4 %p c5 %p", c1, c2, c3, c4, c5);
    whole[0] = 9; src[1][1] = 8; s5 = 4;
    #1 $display("T|c1 %p c2 %p c3 %p c4 %p c5 %p", c1, c2, c3, c4, c5);
  end
endmodule
"#,
        &[
            "T|c1 '{6, 7, 5} c2 '{6, 7, 5} c3 '{6, 7, 5} c4 '{6, 7, 5} c5 '{7, 3, 5}",
            "T|c1 '{6, 7, 5} c2 '{9, 7, 5} c3 '{6, 8, 5} c4 '{9, 7, 5} c5 '{7, 4, 5}",
        ],
    );
}

#[test]
fn typed_unpacked_array_pattern_inside_concat() {
    // §10.10.1: a typed unpacked-array assignment pattern as an unpacked
    // concatenation item contributes its element VALUES in order, like an
    // array operand — not its packed scalar value (#1875). Both in a
    // procedural assignment and in continuous-assignment elaboration.
    check(
        r#"
module top;
  typedef int AI3_t[3];
  int A3[3] = '{1, 2, 3};
  int A9[9];
  int CA9[9];
  assign CA9 = {A3, 4, AI3_t'{5, 6, 7}, 8, 9};
  initial begin
    A9 = {A3, 4, AI3_t'{5, 6, 7}, 8, 9};
    #1 $display("T|rt %p ca %p", A9, CA9);
    #1 $display("T|rt %p ca %p", A9, CA9);
  end
endmodule
"#,
        &[
            "T|rt '{1, 2, 3, 4, 5, 6, 7, 8, 9} ca '{1, 2, 3, 4, 5, 6, 7, 8, 9}",
            "T|rt '{1, 2, 3, 4, 5, 6, 7, 8, 9} ca '{1, 2, 3, 4, 5, 6, 7, 8, 9}",
        ],
    );
}

#[test]
fn nested_concat_inside_nba_is_one_self_determined_element() {
    // §10.10.3: in an unpacked-array concatenation the OUTER `{}` delimits
    // elements; a nested `{...}` is a self-determined packed or string
    // concatenation that is a SINGLE element. Recursively re-flattening the
    // nested braces split a packed `{4'h1, 4'h2}` into two bytes and a string
    // `{"e3=", s}` into two elements (#1875).
    check(
        r#"
module top;
  logic [7:0] b0 = 8'hAA;
  logic [7:0] BA [2];
  string S1 = "in1";
  string SQ [2];
  string S2 = "x";
  initial begin
    BA <= {b0, {4'h1, 4'h2}};
    SQ <= {S1, {"e3=", S2}};
    #1 $display("T|ba=%h%h sq=%p", BA[0], BA[1], SQ);
  end
endmodule
"#,
        &["T|ba=aa12 sq='{\"in1\", \"e3=x\"}"],
    );
}

#[test]
fn concat_row_item_inside_multi_dim_pattern() {
    // §10.9.1/§10.10.1: an unpacked-array concatenation as a non-default
    // item of an assignment pattern fills its matched sub-array's elements
    // in order (`'{ {1, 2, 3}, {4, 5, 6} }` on `int m[2][3]`). It was treated
    // as a packed scalar and broadcast into every element of the row
    // (#1875).
    check(
        r#"
module top;
  int m[2][3];
  int qq[$][$];
  initial begin
    m = '{ {1, 2, 3}, {4, 5, 6} };
    qq = '{ '{1, 2}, '{3, 4} };
    $display("T|m=%0d,%0d,%0d/%0d,%0d,%0d qq=%p",
             m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], qq);
  end
endmodule
"#,
        &[r"T|m=1,2,3/4,5,6 qq='{'{1, 2}, '{3, 4}}"]
    );
}

#[test]
fn event_array_unpacked_concat_binds_aliases() {
    // §15.5.5: `eq = {e1, e2}` on an event array re-binds each element's
    // HANDLE, exactly like `eq[0] = e1` — the trigger `-> e1` must wake
    // `@(eq[0])`. The concatenation wrote only numeric values and left the
    // aliases unset, so `@(eq[i])` stayed silent (#1875).
    check(
        r#"
module top;
  event e1, e2;
  event eq[2];
  int hit0, hit1;
  initial begin
    eq = {e1, e2};
    fork
      begin @(eq[0]); hit0 = 1; end
      begin @(eq[1]); hit1 = 1; end
      begin #2 -> e1; end
      begin #4 -> e2; end
    join
    $display("T| hit0=%0d hit1=%0d", hit0, hit1);
  end
endmodule
"#,
        &["T| hit0=1 hit1=1"]
    );
}

#[test]
fn virtual_iface_array_unpacked_concat_binds_tokens() {
    // §25.10: `vq = {i1, null, i2}` on a virtual-interface array stores each
    // element's interface-handle token (0 = null), the same as `vq[0] = i1`.
    // The concatenation wrote no tokens at all, so every element read as
    // null (#1875).
    check(
        r#"
interface I;
  logic a;
endinterface
module top;
  I i1(), i2();
  virtual I vq[3];
  int o0, o1, o2;
  initial begin
    vq = {i1, null, i2};
    o0 = vq[0] == null ? 0 : 1;
    o1 = vq[1] == null ? 0 : 1;
    o2 = vq[2] == null ? 0 : 1;
    $display("T| v=%0d,%0d,%0d", o0, o1, o2);
  end
endmodule
"#,
        &["T| v=1,0,1"]
    );
}

#[test]
fn uac_assigned_to_unpacked_slice_fills_declaration_order() {
    // §10.10/7.4.6: `dst[1:2] = {77, 88}` supplies one UAC element per
    // selected cell in declaration order, not reversed by the packed
    // bit-range fallthrough the slice previously took (#1875).
    check(
        r#"
module top;
  int dst[4];
  int a2[2] = '{7, 9};
  int dst2[4];
  int dstn[4];
  int ddesc[3:0];
  initial begin
    dst[0:2] = {11, 22, 33};
    dst2[1:2] = {a2[0], a2[1]};
    dstn[1:2] <= {55, 66};
    ddesc[3:1] = {5, 6, 7};
    #1;
    $display("T| dst=%0d,%0d,%0d,%0d dst2=%0d,%0d,%0d,%0d dstn=%0d,%0d,%0d,%0d dd=%0d,%0d,%0d,%0d",
             dst[0],dst[1],dst[2],dst[3], dst2[0],dst2[1],dst2[2],dst2[3],
             dstn[0],dstn[1],dstn[2],dstn[3], ddesc[3],ddesc[2],ddesc[1],ddesc[0]);
  end
endmodule
"#,
        &["T| dst=11,22,33,0 dst2=0,7,9,0 dstn=0,55,66,0 dd=5,6,7,0"]
    );
}

#[test]
fn uac_param_initializer_expands_array_operands() {
    // §10.10/6.20.2: an unpacked-array parameter used as a `{}` operand in
    // another parameter's initializer contributes its elements in
    // declaration order (`A3` in `{A3, 4, 5}`). It was placed as a single
    // item, dropping two elements (#1875, xezim-core array_params.rs).
    check(
        r#"
package pk;
  localparam int PA[2] = '{8, 9};
endpackage
module top;
  localparam int A3[3] = '{1, 2, 3};
  localparam int B5[5] = {A3, 4, 5};
  localparam int AD[2:0] = '{4, 5, 6};
  localparam int C5[5] = {AD, 7, 8};
  localparam int D4[4] = {pk::PA, 3, 4};
  localparam int E6[6] = {A3, A3};
  initial $display("T| B5=%0d,%0d,%0d,%0d,%0d C5=%0d,%0d,%0d,%0d,%0d D4=%0d,%0d,%0d,%0d E6=%0d,%0d,%0d,%0d,%0d,%0d",
    B5[0],B5[1],B5[2],B5[3],B5[4], C5[0],C5[1],C5[2],C5[3],C5[4], D4[0],D4[1],D4[2],D4[3], E6[0],E6[1],E6[2],E6[3],E6[4],E6[5]);
endmodule
"#,
        &["T| B5=1,2,3,4,5 C5=4,5,6,7,8 D4=8,9,3,4 E6=1,2,3,1,2,3"]
    );
}

#[test]
fn uac_struct_queue_return_assembles_elements() {
    // §13.4.1/§10.10: `return {x, y}` where the return type is a queue (or
    // fixed array) of unpacked structs assembles each element member-by-
    // member into the reserved return store; the caller copies them back.
    // Struct elements have no packed transport, so a scalar Value return
    // read zeros (#1875).
    check(
        r#"
module top;
  typedef struct { int a; int b; } st;
  typedef st stq[$];
  typedef st sta[2];
  stq qq;
  sta aa;
  stq src;
  function automatic stq f();
    return {src[1], src[0]};
  endfunction
  function automatic sta g();
    st x, y;
    x.a = 7; x.b = 8;
    y.a = 9; y.b = 10;
    return {x, y};
  endfunction
  function automatic stq h();
    st x;
    x.a = 3; x.b = 4;
    return {x, x, x};
  endfunction
  initial begin
    st x, y;
    x.a = 3; x.b = 4;
    y.a = 5; y.b = 6;
    qq = {x, y};
    $display("T| initq a0=%0d b0=%0d a1=%0d b1=%0d size=%0d", qq[0].a,qq[0].b,qq[1].a,qq[1].b,qq.size());
    src.push_back('{1, 2});
    src.push_back('{3, 4});
    qq = f();
    $display("T| f a0=%0d b0=%0d a1=%0d b1=%0d size=%0d", qq[0].a,qq[0].b,qq[1].a,qq[1].b,qq.size());
    aa = g();
    $display("T| g a0=%0d b0=%0d a1=%0d b1=%0d", aa[0].a,aa[0].b,aa[1].a,aa[1].b);
    qq = h();
    $display("T| h a0=%0d b0=%0d a1=%0d b1=%0d a2=%0d b2=%0d size=%0d", qq[0].a,qq[0].b,qq[1].a,qq[1].b,qq[2].a,qq[2].b,qq.size());
  end
endmodule
"#,
        &[
            "T| initq a0=3 b0=4 a1=5 b1=6 size=2",
            "T| f a0=3 b0=4 a1=1 b1=2 size=2",
            "T| g a0=7 b0=8 a1=9 b1=10",
            "T| h a0=3 b0=4 a1=3 b1=4 a2=3 b2=4 size=3",
        ],
    );
}

#[test]
fn bounded_queue_overflow_truncates_at_value_boundary() {
    // §7.10.5: a bounding queue's overflow is trimmed at the value boundary,
    // both for whole-queue assignment (via assignment pattern / concat) and
    // for a function returning the bounded queue, where `f().size()` must
    // see the declared bound, not the raw element count (#1875 item 6).
    check(
        r#"
module top;
  typedef int bq[$:1];
  bq r;
  function automatic bq f();
    return {1, 2, 3, 4, 5};
  endfunction
  initial begin
    bq q;
    q = '{1, 2, 3, 4, 5};
    $display("T| pat size=%0d v0=%0d v1=%0d v2=%0d cell3=%0d", q.size(), q[0], q[1], q[2], q[3]);
    q = {7, 8, 9, 10};
    $display("T| concat size=%0d v0=%0d v1=%0d v2=%0d", q.size(), q[0], q[1], q[2]);
    r = f();
    $display("T| f-assign size=%0d v0=%0d v1=%0d v2=%0d", r.size(), r[0], r[1], r[2]);
    $display("T| f-size size=%0d", f().size());
    $display("T| f-dir0=%0d f-dir1=%0d", f()[0], f()[1]);
  end
endmodule
"#,
        &[
            "T| pat size=2 v0=1 v1=2 v2=0 cell3=0",
            "T| concat size=2 v0=7 v1=8 v2=0",
            "T| f-assign size=2 v0=1 v1=2 v2=0",
            "T| f-size size=2",
            "T| f-dir0=1 f-dir1=2",
        ],
    );
}




#[test]
fn short_bounded_queue_returns_keep_their_length() {
    // §7.10.5, §13.4.1: the bound caps a returned bounded queue; a shorter
    // return, through the function-name variable or a `return`, keeps its
    // own length, and an empty one stays empty.
    check(
        r#"
module top;
  typedef int q_t[$:3];
  function automatic q_t fall(); fall.push_back(7); endfunction
  function automatic q_t none(); endfunction
  function automatic q_t one(); return {7}; endfunction
  function automatic q_t empty(); return {}; endfunction
  function automatic q_t over(); return {1, 2, 3, 4, 5}; endfunction
  initial begin
    q_t r;
    r = fall();
    $display("T| fall size=%0d v0=%0d", r.size(), r[0]);
    r = none();
    $display("T| none size=%0d", r.size());
    r = one();
    $display("T| one size=%0d v0=%0d direct=%0d", r.size(), r[0], one().size());
    r = empty();
    $display("T| empty size=%0d", r.size());
    r = over();
    $display("T| over size=%0d v3=%0d", r.size(), r[3]);
  end
endmodule
"#,
        &[
            "T| fall size=1 v0=7",
            "T| none size=0",
            "T| one size=1 v0=7 direct=1",
            "T| empty size=0",
            "T| over size=4 v3=4",
        ],
    );
}
