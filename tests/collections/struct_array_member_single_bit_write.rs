//! Issue #2516: a single-bit write to an unpacked array member must persist
//! when the surrounding struct is itself a fixed array, queue or
//! associative-array element (§7.4.5, §11.5.1).

use xezim::simulate;

const DESIGN: &str = r#"
module top;
  typedef struct { logic [7:0] v[3]; } s_t;
  s_t s, f[2], q[$], aa[int];
  int i = 1;

  initial begin
    s.v = '{0, 0, 0};
    f[1] = s;
    q.push_back(s);
    aa[1] = s;

    s.v[2][0] = 1;
    f[1].v[2][0] = 1;
    q[0].v[2][0] = 1;
    aa[1].v[2][0] = 1;
    $display("T|bit   s=%0d f=%0d q=%0d aa=%0d", s.v[2], f[1].v[2], q[0].v[2], aa[1].v[2]);

    s.v[1][7:4] = 5;
    f[1].v[1][7:4] = 5;
    q[0].v[1][7:4] = 5;
    aa[1].v[1][7:4] = 5;
    $display("T|slice s=%0d f=%0d q=%0d aa=%0d", s.v[1], f[1].v[1], q[0].v[1], aa[1].v[1]);

    s.v[0][i +: 2] = 3;
    f[1].v[0][i +: 2] = 3;
    q[0].v[0][i +: 2] = 3;
    aa[1].v[0][i +: 2] = 3;
    $display("T|plus  s=%0d f=%0d q=%0d aa=%0d", s.v[0], f[1].v[0], q[0].v[0], aa[1].v[0]);
  end
endmodule
"#;

const ASCENDING_DESIGN: &str = r#"
module top;
  typedef struct { logic [0:7] w[3]; } a_t;
  a_t x, y[2], z[$], aa[int];

  initial begin
    x.w[2] = 0;
    y[1] = x;
    z.push_back(x);
    aa[1] = x;

    x.w[2][0] = 1;
    y[1].w[2][0] = 1;
    z[0].w[2][0] = 1;
    aa[1].w[2][0] = 1;
    $display("T|asc s=%h f=%h q=%h aa=%h", x.w[2], y[1].w[2], z[0].w[2], aa[1].w[2]);
  end
endmodule
"#;

#[test]
fn struct_array_member_ascending_bit_write_persists() {
    let result = simulate(ASCENDING_DESIGN, 100).expect("simulation failed");
    let lines: Vec<String> = result
        .output
        .iter()
        .map(|line| line.message.clone())
        .filter(|message| message.starts_with("T|"))
        .collect();
    assert_eq!(lines, ["T|asc s=80 f=80 q=80 aa=80"]);
}

#[test]
fn struct_array_member_single_bit_write_persists() {
    let result = simulate(DESIGN, 100).expect("simulation failed");
    let lines: Vec<String> = result
        .output
        .iter()
        .map(|line| line.message.clone())
        .filter(|message| message.starts_with("T|"))
        .collect();

    assert_eq!(
        lines,
        [
            "T|bit   s=1 f=1 q=1 aa=1",
            "T|slice s=80 f=80 q=80 aa=80",
            "T|plus  s=6 f=6 q=6 aa=6",
        ]
    );
}
