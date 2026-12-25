//! IEEE 1800-2017 §8.4, §13.3.1: a write to a class property through an
//! element of a local array of handles (`a[0].addr = 5`) reaches the object
//! in a static task or function too. The local is declared under its scoped
//! name there, and the write was dropped (the read gave 0).
use xezim::simulate;

#[test]
fn member_write_through_static_local_handle_array() {
    let out: Vec<String> = simulate(
        r#"module t;
  class C; bit [31:0] addr; endclass
  task t_static();
    C a[2];
    C h;
    a[0] = new();
    a[0].addr = 5;
    $display("R %0d", a[0].addr);
    h = a[0];
    h.addr = 7;
    $display("R %0d", a[0].addr);
  endtask
  function void f_static();
    C a[2];
    a[1] = new();
    a[1].addr = 9;
    a[1].addr += 1;
    $display("R %0d", a[1].addr);
  endfunction
  task automatic t_auto();
    C a[2];
    a[0] = new();
    a[0].addr = 11;
    $display("R %0d", a[0].addr);
  endtask
  initial begin t_static(); f_static(); t_auto(); end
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
    assert_eq!(out, ["R 5", "R 7", "R 10", "R 11"]);
}
