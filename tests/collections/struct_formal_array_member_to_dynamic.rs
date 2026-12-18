//! IEEE 1800-2017 §7.6, §7.5.1: assigning a fixed-size unpacked array to a
//! dynamic array sizes the target to the source and copies every element.
//! A fixed-size array MEMBER of an unpacked-struct formal (`i.sd`) as the
//! source left a local dynamic array with one element and a class
//! dynamic-array property empty; the same member of a variable was right.

use xezim::simulate;

#[test]
fn struct_formal_array_member_fills_a_dynamic_array() {
    let src = r#"
typedef struct { bit [7:0] sd[4]; bit [7:0] dn[3:0]; } pkt_s;
class txn; bit [7:0] d[]; endclass
function automatic void copy(input pkt_s i, txn o);
  bit [7:0] loc[];
  bit [7:0] dl[];
  loc = i.sd;
  o.d = i.sd;
  dl = i.dn;
  $display("T|%0d %p %0d %p %0d %p", loc.size(), loc, o.d.size(), o.d, dl.size(), dl);
endfunction
module top;
  initial begin
    pkt_s p; txn t = new();
    p.sd = '{8'h52, 8'h11, 8'h22, 8'h33};
    p.dn = '{8'h4, 8'h3, 8'h2, 8'h1};
    copy(p, t);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(
        lines,
        ["4 '{'h52, 'h11, 'h22, 'h33} 4 '{'h52, 'h11, 'h22, 'h33} 4 '{'h4, 'h3, 'h2, 'h1}"]
    );
}
