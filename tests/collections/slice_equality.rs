//! IEEE 1800-2017 §7.4.3 lists equality operations on an array or a slice
//! of an array (`A[i:j] != B[i:j]`) among the operations on all arrays;
//! §7.4.6 makes a slice name of an unpacked array an unpacked array, and
//! §7.10/§7.10.1 give queues the slicing and equality operators, with
//! `Q[a:b]` yielding a queue of `b-a+1` elements. The equality operators
//! themselves are §11.4.5 (with §11.4.6 for `==?`), and an assignment
//! pattern operand takes the other operand's type (§10.9). A slice
//! resolved to no storage name in the whole-array comparators, so
//! `out[0:7] == '{0,0,0,0,0,0,0,1}` read 0, a slice against a queue read
//! x, and a slice against another slice always read equal.

use xezim::simulate;

fn t_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|m| m.starts_with("T|"))
        .collect()
}

const SLICE_EQ: &str = r#"
typedef struct { int x; int y; } st_t;
class C;
  int q[$] = {1, 2, 3, 4};
  st_t sq[$] = '{'{1,2},'{3,4},'{5,6}};
  function bit check();
    return q[0:2] == '{1, 2, 3};
  endfunction
endclass
typedef int iq_t[$];
function iq_t geta();
  automatic iq_t t = '{7, 8, 9};
  return t;
endfunction
function iq_t getb();
  automatic iq_t t = '{7, 8, 10};
  return t;
endfunction
module top;
  int out[$] = {0,0,0,0,0,0,0,1,1,0,1,1};
  int syncq[$] = {0,0,0,0,0,0,0,1};
  int dyn[] = new[4]('{5,6,7,8});
  int dyn2[] = new[2]('{6,7});
  int fixed[4] = '{5,6,7,8};
  int fixed2[2] = '{6,7};
  int desc[3:0] = '{10,20,30,40};
  string strq[$] = {"ab","cd","ef"};
  string strq2[$] = {"ab","cd"};
  st_t stq[$] = '{'{1,2},'{3,4},'{5,6}};
  logic [3:0] lq[$] = {4'b10x1, 4'b0011};
  bit eq_cont;
  assign eq_cont = (out[0:7] == syncq);
  initial begin
    C c = new;
    $display("T|pat %0d%0d%0d%0d%0d%0d", out[0:7] == '{0,0,0,0,0,0,0,1},
      out[0:7] != '{0,0,0,0,0,0,0,1}, '{0,0,0,0,0,0,0,1} == out[0:7],
      out[0:7] == '{0,0,0,0,0,0,0,2}, out[0:7] == '{0,0,0,0,0,0,0},
      out[8:$] == '{1,0,1,1});
    $display("T|ops %0d%0d%0d%0d%b", out[0:7] === '{0,0,0,0,0,0,0,1},
      out[0:7] !== '{0,0,0,0,0,0,0,1}, out[0:7] ==? '{0,0,0,0,0,0,0,1},
      lq[0:1] === '{4'b10x1,4'b0011}, lq[0:1] == '{4'b10x1,4'b0011});
    $display("T|seq %0d%0d%0d%0d%0d%0d", out[0:7] == syncq, syncq == out[0:7],
      out[0:7] == out[0:7], out[0:7] == out[1:8], out[0:7] == out[0:6],
      out[0+:8] == syncq);
    $display("T|paren %b%b%b%b", (dyn[1:2]) == dyn2, dyn2 == (dyn[1:2]),
      (dyn[1:2]) == (dyn[0:1]), ((dyn[1:2])) == '{6,7});
    $display("T|kinds %0d%0d%0d%0d%0d%0d", dyn[1:2] == '{6,7}, dyn[1:2] == dyn2,
      fixed[1:2] == '{6,7}, fixed[1:2] == fixed2, desc[3:2] == '{10,20},
      out[5:2] == '{});
    $display("T|elem %0d%0d%0d%0d", strq[0:1] == '{"ab","cd"}, strq[0:1] == strq2,
      stq[0:1] == '{'{1,2},'{3,4}}, stq[0:1] == stq[0:1]);
    if (out[0:7] == '{0,0,0,0,0,0,0,1}) $display("T|if yes"); else $display("T|if no");
    $display("T|class %0d%0d cont=%0d", c.q[0:2] == '{1,2,3}, c.check(), eq_cont);
    $display("T|ret %0d%0d%0d%0d", geta()[0:2] == getb()[0:2],
      geta()[0:1] == getb()[0:1], geta() == getb()[0:2], geta()[0:2] == getb());
    $display("T|clsstruct %0d%0d", c.sq[0:1] == '{'{1,2},'{3,4}},
      c.sq[0:1] == c.sq[0:1]);
  end
endmodule
"#;

#[test]
fn unpacked_slice_equality_compares_element_by_element() {
    let _ = super::compiled_method_test_env::eager();
    let want = [
        "T|pat 101001",
        "T|ops 1011x",
        "T|seq 111001",
        "T|paren 1101",
        "T|kinds 111111",
        "T|elem 1111",
        "T|if yes",
        "T|class 11 cont=1",
        "T|ret 0100",
        "T|clsstruct 11",
    ];
    assert_eq!(t_lines(SLICE_EQ), want);
}
