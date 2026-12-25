//! IEEE 1800-2017 §11.4.14.1, §11.4.14.3: an unpacked struct streams member
//! by member, first member leftmost, as an operand, inside a streaming
//! target and as the target of a stream. Each of these gave zeros because
//! the stream read and wrote the struct's container signal, not its member
//! leaves.
use xezim::simulate;

#[test]
fn unpacked_struct_streams_member_by_member() {
    let out: Vec<String> = simulate(
        r#"module t;
  typedef struct {byte a; byte b;} s_t;
  typedef struct {bit [3:0] n; s_t in; byte arr[2];} n_t;
  s_t st, st2;
  n_t nt, nt2;
  byte d[];
  byte f[2];
  bit [15:0] v;
  bit [23:0] w;
  bit [43:0] x;
  byte q[$];
  task automatic ta();
    s_t ls, ls2;
    ls = '{8'h11, 8'h22};
    w = {>> {ls, 8'h33}}; $display("R %h", w);
    {>> {ls2}} = 16'hcafe; $display("R %h %h", ls2.a, ls2.b);
  endtask
  initial begin
    st = '{8'h12, 8'h34};
    d = {>> {st}};  $display("R %h %h %0d", d[0], d[1], d.size());
    f = {>> {st}};  $display("R %h %h", f[0], f[1]);
    v = {>> {st}};  $display("R %h", v);
    w = {<< 8 {st, 8'hcd}}; $display("R %h", w);
    v = 16'h5678;
    st2 = {>> {v}}; $display("R %h %h", st2.a, st2.b);
    f = '{8'h9a, 8'hbc};
    st2 = {>> {f}}; $display("R %h %h", st2.a, st2.b);
    {>> {st2}} = v; $display("R %h %h", st2.a, st2.b);
    {>> {st2, q}} = 32'h01020304; $display("R %h %h %p", st2.a, st2.b, q);
    nt.n = 4'h9; nt.in = '{8'h12, 8'h34}; nt.arr[0] = 8'h56; nt.arr[1] = 8'h78;
    x = {>> {nt}}; $display("R %h", x);
    nt2 = {>> {x}}; $display("R %h %h %h %h %h", nt2.n, nt2.in.a, nt2.in.b, nt2.arr[0], nt2.arr[1]);
    ta();
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate")
    .output
    .iter()
    .map(|l| l.message.clone())
    .filter(|m| m.starts_with("R "))
    .collect();
    assert_eq!(
        out,
        [
            "R 12 34 2",
            "R 12 34",
            "R 1234",
            "R cd3412",
            "R 56 78",
            "R 9a bc",
            "R 56 78",
            "R 01 02 '{3, 4}",
            "R 91234567800",
            "R 9 12 34 56 78",
            "R 112233",
            "R ca fe",
        ]
    );
}
