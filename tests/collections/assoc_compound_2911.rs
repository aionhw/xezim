//! IEEE 1800-2023 §§7.2–7.3, 7.8.4–7.8.7, 7.9.9–7.9.11 (#2911).
fn check(src: &str, expected: &[&str]) {
    let result = xezim::simulate(src, 100).unwrap();
    let lines: Vec<_> = result.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, expected);
}

#[test]
fn wide_keys_keep_high_bits_without_a_class_instance() {
    check(
        r#"
typedef struct { int x; int y; } pair_t;
module top;
  pair_t a[bit[64:0]], b[bit[127:0]], v = '{7,8};
  initial begin
    a[65'd1] = v;
    b[128'd1] = v;
    v.x = 42;
    a[65'h1_00000000_00000001] = v;
    b[128'h80000000_00000000_00000000_00000001] = v;
    $display("%0d %0d %0d", a.num(), a[1].x, a[65'h1_00000000_00000001].x);
    $display("%0d %0d %0d", b.num(), b[1].x, b[128'h80000000_00000000_00000000_00000001].x);
  end
endmodule"#,
        &["2 7 42", "2 7 42"],
    );
}

#[test]
fn convert_keys_before_checking_validity() {
    check(
        r#"
typedef struct { int x; int y; } pair_t;
module top;
  pair_t a[int], b[integer], c[logic[3:0]], v = '{7,8};
  logic [31:0] k = 32'h1x;
  initial begin
    b[0].x = 4;
    a[k] = v; b[k] = v;
    $display("%0d %0d %0d %0d", a.num(), a[16].x, a[k].y, a.exists(k));
    $display("%0d %0d %0d %0d", b.num(), b[0].x, b[k].x, b.exists(k));
    k = 32'h1z;
    a.delete(k); b.delete(k);
    $display("%0d %0d", a.num(), b.num());
    k = 32'hxxxxxxx3;
    c[k] = v;
    $display("%0d %0d", c.num(), c[3].x);
  end
endmodule"#,
        &["1 7 8 1", "1 4 0 0", "0 1", "1 7"],
    );
}

#[test]
fn struct_copy_replaces_associative_members_and_rows() {
    check(
        r#"
typedef struct { int m[int][int]; } row_t;
typedef struct { row_t r; } outer_t;
module top;
  outer_t a, b, empty;
  initial begin
    a.r.m[1][2] = 42;
    b.r.m[3][4] = 9;
    b = a;
    a.r.m[1][2] = 0;
    $display("%0d %0d %0d", b.r.m.num(), b.r.m[1][2], b.r.m.exists(3));
    b = empty;
    $display("%0d %0d", b.r.m.num(), b.r.m[1].num());
  end
endmodule"#,
        &["1 42 0", "0 0"],
    );
}

#[test]
fn unpacked_union_uses_one_store_per_key() {
    check(
        r#"
typedef union { int i; int j; } item_t;
module top;
  item_t u[int], whole;
  initial begin
    u[1].i = 5; u[2].j = 6;
    $display("%0d %0d %0d", u.num(), u[1].j, u[2].i);
    u[1].j = 9;
    $display("%0d %0d", u.num(), u[1].i);
    u.delete(1);
    $display("%0d %0d", u.num(), u[1].i);
    whole.j = 12;
    u[3] = whole;
    $display("%0d %0d", u.num(), u[3].i);
  end
endmodule"#,
        &["2 5 6", "2 9", "1 0", "2 12"],
    );
}

#[test]
fn defaults_are_snapshots_and_seed_partial_writes() {
    check(
        r#"
typedef struct { int x; int y; } pair_t;
typedef struct { int f; pair_t p; } item_t;
module top;
  item_t tmp, a[int], b[int], v = '{7, '{8,9}};
  item_t c[int] = '{default: '{3, '{4,5}}};
  initial begin
    a = '{default:v};
    v.f = 99;
    b = a;
    a = '{default:'{1,'{2,3}}};
    tmp = b[9];
    $display("%0d %0d", tmp.f, tmp.p.x);
    $display("%0d %0d %0d %0d", b[9].f, b[9].p.y, b.num(), c[9].p.x);
    b[1].f++;
    b[2].p.x = 3;
    b[3].f += 2;
    $display("%0d %0d %0d %0d %0d", b[1].f, b[1].p.x, b[2].f, b[2].p.y, b[3].f);
    b.delete();
    $display("%0d %0d %0d", b[1].f, b.num(), a[1].p.y);
  end
endmodule"#,
        &["7 8", "7 9 0 4", "8 8 7 9 9", "7 0 3"],
    );
}

#[test]
fn nested_key_conversion_uses_each_dimensions_type() {
    check(
        r#"
typedef struct { int x; int y; } item_t;
module top;
  item_t a[int][int], b[int][integer], c[integer][int], v = '{7,8};
  logic [31:0] k = 'x;
  initial begin
    a[1][0].x = 4;
    a[1][k] = v;
    b[1][k] = v;
    c[k][1] = v;
    $display("%0d %0d %0d", a[1][0].x, b[1].num(), c.num());
  end
endmodule"#,
        &["7 0 0"],
    );
}

#[test]
fn nested_member_default_survives_delete() {
    check(
        r#"
typedef struct { int x; int y; } item_t;
typedef struct { item_t m[int]; } outer_t;
module top;
  outer_t a[int];
  item_t v = '{7,8};
  initial begin
    a[1].m = '{default:v};
    a[1].m[2].x++;
    $display("%0d %0d %0d", a[1].m[2].x, a[1].m[2].y, a[1].m[9].x);
    a[1].m.delete(2);
    $display("%0d %0d", a[1].m[2].x, a[1].m.num());
  end
endmodule"#,
        &["8 8 7", "7 0"],
    );
}
