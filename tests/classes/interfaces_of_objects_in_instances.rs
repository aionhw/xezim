//! Virtual interfaces of objects that an instance holds, named from outside
//! (§23.6, §25.9).

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// `u.c.v.d`, an element of an array of objects and a chain of handles reach
/// the interface.
#[test]
fn read_and_written_by_hierarchical_name() {
    let got = lines(
        r#"
interface ifc; logic [7:0] d; int n; endinterface
class leaf; virtual ifc v; virtual ifc w[2]; endclass
class C; virtual ifc v; leaf l = new; endclass
module sub(ifc x, ifc y); C c = new; C a[2]; initial begin a[0] = new; a[1] = new; c.v = x; c.l.v = y; c.l.w[1] = x; a[1].v = y; end endmodule
module top;
  ifc i1(), i2(); sub u(i1, i2);
  initial begin
    #1 i1.d = 1; i2.d = 2;
    $display("T|%0d %0d %0d %0d", u.c.v.d, u.c.l.v.d, u.c.l.w[1].d, u.a[1].v.d);
    u.c.v.d = 11; u.c.l.v.d = 12; #1 $display("T|%0d %0d", i1.d, i2.d);
    u.a[1].v.d <= 13; u.c.l.w[1].n = 4; #1 $display("T|%0d %0d", i2.d, i1.n);
    $display("T|%0d %0d", u.c.v == i1, u.a[1].v == i1);
  end
endmodule
"#,
    );
    assert_eq!(got, ["1 2 1 2", "11 12", "13 4", "1 0",]);
}
