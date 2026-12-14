//! IEEE 1800-2023 §7.4, §7.8, §8.9, §11.5.1, §13.5.2: selects and
//! part-selects on multidimensional packed elements stored inside
//! associative arrays, packed/unpacked structs/unions, nested collections,
//! static/instance class properties, `ref` formals, block-local associative
//! arrays, and two-level partial-OOB reads (2-state zero / 4-state `x`
//! padding with in-range bits intact). Expected outputs verified byte-for-byte
//! against reference simulators.

fn lines(src: &str) -> Vec<String> {
    xezim::simulate(src, 1000)
        .expect("simulate")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| !m.starts_with("[xezim]") && !m.starts_with("Simulation"))
        .collect()
}

/// Associative arrays of packed structs, multi-member/union/nested structs,
/// unpacked structs, and nested associative arrays.
#[test]
fn assoc_struct_union_unpacked_and_nested_selects() {
    let src = r#"
module t_assoc_structs;
  typedef bit [1:0][3:0][7:0] crumb_t;
  typedef struct packed { crumb_t v; } box_t;
  typedef struct packed { bit [7:0] tag; crumb_t v; } wtag_t;
  typedef union  packed { crumb_t v; bit [63:0] w; } wuni_t;
  typedef struct packed { box_t inner; } wouter_t;
  typedef struct { crumb_t v; } wuwrap_t;

  box_t    bx [int];
  wtag_t   y_tag [int];
  wuni_t   y_uni [int];
  wouter_t y_out [int];
  wuwrap_t z_us [int];
  crumb_t  z_nest [int][int];
  int      kneg = -1;

  initial begin
    bx[0] = 64'h1122334455667788;
    $display("G1_read=%h G1_s1=%h S11_r=%h", bx[0].v[1][2], bx[0].v[1], bx[0].v[1:0]);
    bx[1] = 64'h0; bx[1].v[1][2][7:0] = 8'hff;
    bx[2] = 64'h0; bx[2].v[1][2] = 8'hff;
    bx[3] = 64'h0; bx[3].v[1] = 32'hcafef00d;
    bx[4] = 64'h0; bx[4].v[1:0] = 64'hdeadbeef;
    bx[5] = 64'h0; bx[5].v[1][kneg][7:0] = 8'hff;
    $display("G3_w=%h G4_w=%h S4_w=%h S3_w=%h OOB=%h", bx[1], bx[2], bx[3], bx[4], bx[5]);

    y_tag[0] = 72'h0; y_tag[0].v[1][2][7:0] = 8'hff;
    y_tag[1] = 72'h0; y_tag[1].v[1] = 32'hcafef00d;
    y_tag[2] = 72'h0; y_tag[2].v[1][2] = 8'hff;
    y_tag[10] = 72'h1122334455667788aa;
    $display("Y1=%h Y2=%h Y3=%h Y12=%h Y13=%h Y14=%h",
      y_tag[0], y_tag[1], y_tag[2],
      y_tag[10].v[1][2], y_tag[10].v[1][kneg], y_tag[10].v[1]);

    y_uni[0] = 64'h0; y_uni[0].v[1][2][7:0] = 8'hff;
    y_uni[1] = 64'h0; y_uni[1].v[1] = 32'hcafef00d;
    $display("Y6=%h Y7=%h", y_uni[0], y_uni[1]);

    y_out[0] = 64'h0; y_out[0].inner.v[1][2][7:0] = 8'hff;
    y_out[1] = 64'h0; y_out[1].inner.v[1] = 32'hcafef00d;
    $display("Y9=%h Y10=%h", y_out[0], y_out[1]);

    z_us[0].v = 64'h0; z_us[0].v[1][2][7:0] = 8'hff;
    z_us[2].v = 64'h0; z_us[2].v[1] = 32'hcafef00d;
    $display("Z4=%h Z6=%h", z_us[0].v, z_us[2].v);

    z_nest[0][6] = 64'h0; z_nest[0][6][1][2][7:0] = 8'hff;
    z_nest[2][7] = 64'h0; z_nest[2][7][1] = 32'hcafef00d;
    z_nest[1][9][1][kneg][7:0] = 8'hff;
    $display("Z7=%h Z9=%h Zex=%0d", z_nest[0][6], z_nest[2][7], z_nest[1].exists(9));
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "G1_read=22 G1_s1=11223344 S11_r=1122334455667788",
            "G3_w=00ff000000000000 G4_w=00ff000000000000 S4_w=cafef00d00000000 S3_w=00000000deadbeef OOB=0000000000000000",
            "Y1=0000ff000000000000 Y2=00cafef00d00000000 Y3=0000ff000000000000 Y12=33 Y13=00 Y14=22334455",
            "Y6=00ff000000000000 Y7=cafef00d00000000",
            "Y9=00ff000000000000 Y10=cafef00d00000000",
            "Z4=00ff000000000000 Z6=cafef00d00000000",
            "Z7=00ff000000000000 Z9=cafef00d00000000 Zex=0",
        ]
    );
}

/// Static class-property associative arrays and instance handle collections
/// (associative, dynamic, queue) with multi-level and two-level selects.
#[test]
fn class_static_and_instance_collection_packed_selects() {
    let src = r#"
module t_class_colls;
  typedef bit [1:0][3:0][7:0] crumb_t;
  class Jar;
    crumb_t handle_map [int];
    crumb_t handle_dyn [];
    crumb_t handle_queue [$];
    static crumb_t attic [int];
    function automatic void scribble_attic(int key, int i);
      attic[key][1][i][7:0] = 8'hff;
    endfunction
  endclass

  Jar jar = new;
  initial begin
    Jar::attic[0] = 64'h0;
    Jar::attic[0][1][2][7:0] = 8'h99;
    Jar::attic[1] = 64'h1122334455667788;
    Jar::attic[2] = 64'h0;
    jar.scribble_attic(2, -1);
    Jar::attic[3] = 64'h0;
    Jar::attic[3][1:0] = 64'hdeadbeef;
    Jar::attic[4] = 64'h0;
    Jar::attic[4][1 +: 2] = 64'hdeadbeef;
    $display("I1=%h I3=%h I4=%h I5=%h X4=%h X5=%h",
      Jar::attic[0], Jar::attic[1][1][2], Jar::attic[1][1],
      Jar::attic[2], Jar::attic[3], Jar::attic[4]);

    jar.handle_map[0] = 64'h1122334455667788;
    jar.handle_map[1] = 64'h0; jar.handle_map[1][1][2][7:0] = 8'h99;
    jar.handle_map[2] = 64'h0; jar.handle_map[2][1][2] = 8'h99;
    jar.handle_map[5] = 64'h0; jar.handle_map[5][1:0] = 64'hdeadbeef;
    $display("H2=%h H3=%h H4=%h H5=%h H6=%h R3=%h R11=%h R12=%h",
      jar.handle_map[0][1][2], jar.handle_map[0][1][2][7:0],
      jar.handle_map[0][1], jar.handle_map[1], jar.handle_map[2],
      jar.handle_map[5], jar.handle_map[0][1:0], jar.handle_map[0][1]);

    jar.handle_dyn = new[2];
    jar.handle_dyn[0] = 64'h1122334455667788;
    jar.handle_dyn[1] = 64'h0; jar.handle_dyn[1][1][2][7:0] = 8'h99;
    jar.handle_queue.push_back(64'h1122334455667788);
    jar.handle_queue.push_back(64'h0);
    jar.handle_queue[1][1][2][7:0] = 8'h99;
    $display("H11=%h H12=%h H13=%h H14=%h",
      jar.handle_dyn[0][1][2], jar.handle_dyn[1],
      jar.handle_queue[0][1][2], jar.handle_queue[1]);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "I1=0099000000000000 I3=22 I4=11223344 I5=0000000000000000 X4=00000000deadbeef X5=deadbeef00000000",
            "H2=22 H3=22 H4=11223344 H5=0099000000000000 H6=0099000000000000 R3=00000000deadbeef R11=1122334455667788 R12=11223344",
            "H11=22 H12=0099000000000000 H13=22 H14=0099000000000000",
        ]
    );
}

/// Associative-of-fixed-array element chains, `ref` formals aliased to
/// associative elements, and block-local associative arrays with unsized init.
#[test]
fn assoc_fixed_ref_formal_and_block_local_writes() {
    let src = r#"
module t_assoc_ref_local;
  typedef bit [1:0][3:0][7:0] crumb_t;
  typedef crumb_t row_t [2];
  row_t mrow [int];
  crumb_t mref [int];
  int kneg = -1;

  task automatic poke(ref crumb_t e, input int i);
    e[1][i][7:0] = 8'hff;
  endtask

  initial begin
    mrow[0][0] = 64'h0; mrow[0][1] = 64'h0;
    mrow[0][1][1][2][7:0] = 8'hff;
    mrow[1][1] = 64'h0; mrow[1][1][7:0] = 64'hdeadbeef;
    mrow[2][1] = 64'h0; mrow[2][1][1:0] = 64'hdeadbeef;
    $display("M4=%h T8=%h T9=%h", mrow[0][1], mrow[1][1], mrow[2][1]);

    mref[0] = 64'h0; poke(mref[0], kneg);
    mref[1] = 64'h0; poke(mref[1], 2);
    $display("M20=%h M21=%h", mref[0], mref[1]);

    begin
      crumb_t k_loc [int];
      k_loc[1] = 0;
      $display("K2_bits=%0d", $bits(k_loc[1]));
      k_loc[1][1][2][7:0] = 8'haa;
      $display("K3=%h", k_loc[1]);
    end
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "M4=00ff000000000000 T8=00000000deadbeef T9=00000000deadbeef",
            "M20=0000000000000000 M21=00ff000000000000",
            "K2_bits=64",
            "K3=00aa000000000000",
        ]
    );
}

/// §11.5.1 two-level partial-OOB and OOB reads return in-range elements intact
/// and fill out-of-range slice elements with 0 (2-state) or x (4-state).
#[test]
fn two_level_partial_oob_reads_two_and_four_state() {
    let src = r#"
module t_vread;
  typedef bit [1:0][3:0][7:0] crumb_t;
  typedef logic [1:0][3:0][7:0] mud_t;
  typedef bit [1:0][1:0][3:0][7:0] pretzel_t;

  crumb_t   m [int];
  crumb_t   w [int];
  pretzel_t p [int];
  mud_t     l [int];
  logic [63:0] l_tmp;

  initial begin
    m[0] = 64'h1122334455667788;
    p[0] = 128'h112233445566778899aabbccddeeff00;
    l[0] = 64'h1122334455667788;
    w[10] = 64'h1122334455667788;
    l_tmp = l[0][7:0];
    $display("V1=%h", m[0][7:0]);
    $display("V2=%h", m[0][3:2]);
    $display("V3=%h", m[0][2:1]);
    $display("V4=%h", p[0][1][7:0]);
    $display("V5=%h", p[0][7:0]);
    $display("V6=%h:%h", l[0][7:0], l_tmp);
    $display("W11=%h", w[10][1 +: 2]);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "V1=0000000000000000000000000000000000000000000000001122334455667788",
            "V2=0000000000000000",
            "V3=0000000011223344",
            "V4=0000000000000000000000000000000000000000000000001122334455667788",
            "V5=000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000112233445566778899aabbccddeeff00",
            "V6=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx1122334455667788:1122334455667788",
            "W11=0000000011223344",
        ]
    );
}
